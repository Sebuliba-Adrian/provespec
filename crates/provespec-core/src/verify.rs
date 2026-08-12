//! Orchestrates the verification loop: structural validation, traceability
//! scan, per-criterion verification (JUnit evidence, N-of-M judge
//! consensus, or a legacy marker-based fallback), design-ref coverage,
//! review freshness, and drift check, combined into a single score.
//!
//! The core accuracy fix over the original coverage-ratio approach: a
//! marker existing somewhere no longer counts as "verified." Every
//! acceptance criterion gets its own verdict, resolved in this priority
//! order:
//!
//! 1. JUnit evidence (`config.junit_report_path`), matched to a requirement
//!    by substring on test name/classname — real, framework-agnostic,
//!    per-requirement pass/fail.
//! 2. Judge consensus from `judge/verdicts.json` — only for criteria
//!    explicitly marked `verification: judge` in the spec (see
//!    [`crate::spec::VerificationMode`]); this is the actual TDD
//!    enforcement mechanism, since a `test`-mode criterion can never be
//!    resolved this way. A single submission is never enough — see
//!    [`crate::judge::Consensus`].
//! 3. A legacy fallback for repos with no JUnit output configured: a
//!    traceability marker in a test-looking path, combined with the
//!    whole-suite `test_command` result. Weaker signal, kept only so those
//!    repos aren't left with nothing.
//! 4. Ungraded — scores 0 and is listed in `needs_test`/`needs_judge` so the
//!    agent knows exactly what to do next.

use std::path::Path;
use std::process::Command;

use serde::{Deserialize, Serialize};

use crate::config::Config;
use crate::judge::{Consensus, Resolution, VerdictStore};
use crate::junit::{self, JUnitCase};
use crate::lockfile::{self, DriftReport, Lockfile};
use crate::review::{ReviewRecord, ReviewStatus};
use crate::spec::{Spec, VerificationMode};
use crate::traceability::{self, TraceabilityMatrix};

const TEST_PATH_HINTS: &[&str] = &["test", "tests", "spec", "specs", "__tests__"];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TestRunResult {
    pub command: String,
    pub passed: bool,
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "source")]
pub enum VerifiedBy {
    Test {
        passed: bool,
    },
    Judge {
        resolution: Resolution,
        pass_count: usize,
        fail_count: usize,
        of: usize,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CriterionOutcome {
    pub requirement_id: String,
    pub criterion_index: usize,
    pub given: String,
    pub when: String,
    pub then: String,
    pub verification_mode: VerificationMode,
    pub verified_by: Option<VerifiedBy>,
}

impl CriterionOutcome {
    pub fn score(&self) -> f64 {
        match &self.verified_by {
            Some(VerifiedBy::Test { passed }) => {
                if *passed {
                    1.0
                } else {
                    0.0
                }
            }
            Some(VerifiedBy::Judge { resolution, .. }) if *resolution == Resolution::Pass => 1.0,
            Some(VerifiedBy::Judge { .. }) => 0.0,
            None => 0.0,
        }
    }

    fn as_ref(&self) -> CriterionRef {
        CriterionRef {
            requirement_id: self.requirement_id.clone(),
            criterion_index: self.criterion_index,
            given: self.given.clone(),
            when: self.when.clone(),
            then: self.then.clone(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CriterionRef {
    pub requirement_id: String,
    pub criterion_index: usize,
    pub given: String,
    pub when: String,
    pub then: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NeedsJudgeEntry {
    pub criterion: CriterionRef,
    pub submissions_received: usize,
    pub submissions_needed: usize,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum ReviewState {
    /// No `review.json` exists for this spec at all.
    Missing,
    /// A record exists but reported open findings.
    Open,
    /// A record exists and was clean, but the covered code has changed since.
    Stale,
    /// A record exists, is clean, and matches the current code exactly.
    Fresh,
    /// A record exists with genuinely ambiguous findings — a human needs to
    /// decide, not just "go fix it."
    Escalated,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScoreBreakdown {
    pub structural_weight: f64,
    pub implementation_coverage_weight: f64,
    pub verification_weight: f64,
    pub design_coverage_weight: f64,
    pub drift_weight: f64,
    pub review_weight: f64,
    pub structural_score: f64,
    pub implementation_coverage_score: f64,
    pub verification_score: f64,
    pub design_coverage_score: Option<f64>,
    pub drift_score: Option<f64>,
    pub review_score: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VerifyReport {
    pub spec_id: String,
    pub structural_valid: bool,
    pub traceability: TraceabilityMatrix,
    pub implementation_coverage_ratio: f64,
    pub criteria: Vec<CriterionOutcome>,
    pub verification_ratio: f64,
    pub design_coverage_ratio: Option<f64>,
    pub needs_test: Vec<CriterionRef>,
    pub needs_judge: Vec<NeedsJudgeEntry>,
    pub needs_human_decision: Vec<CriterionRef>,
    pub test_result: Option<TestRunResult>,
    pub drift: Option<DriftReport>,
    pub review_state: ReviewState,
    pub score: f64,
    pub score_breakdown: ScoreBreakdown,
}

impl VerifyReport {
    /// True when all implementation and acceptance evidence is complete and
    /// the current test run (when configured) passed. This deliberately does
    /// not require a lockfile: it is the predicate checked immediately before
    /// creating one.
    pub fn verification_ready(&self) -> bool {
        self.structural_valid
            && self.traceability.uncovered.is_empty()
            && self
                .criteria
                .iter()
                .all(|criterion| criterion.score() == 1.0)
            && self.needs_test.is_empty()
            && self.needs_judge.is_empty()
            && self.needs_human_decision.is_empty()
            && self.test_result.as_ref().is_none_or(|test| test.passed)
    }

    /// True when a spec is fully verified, reviewed, locked, and has no
    /// drift. This is the strict predicate used by CI-facing commands.
    pub fn release_ready(&self) -> bool {
        self.verification_ready()
            && self.review_state == ReviewState::Fresh
            && self.drift.as_ref().is_some_and(DriftReport::is_clean)
    }

    pub fn blocking_reasons(&self) -> Vec<String> {
        let mut reasons = Vec::new();
        if !self.traceability.uncovered.is_empty() {
            reasons.push(format!(
                "{} requirement(s) lack implementation markers",
                self.traceability.uncovered.len()
            ));
        }
        let failed = self
            .criteria
            .iter()
            .filter(|criterion| criterion.verified_by.is_some() && criterion.score() == 0.0)
            .count();
        if failed > 0 {
            reasons.push(format!("{failed} acceptance criterion/criteria failed"));
        }
        if !self.needs_test.is_empty() {
            reasons.push(format!(
                "{} acceptance criterion/criteria need tests",
                self.needs_test.len()
            ));
        }
        if !self.needs_judge.is_empty() {
            reasons.push(format!(
                "{} acceptance criterion/criteria need judge consensus",
                self.needs_judge.len()
            ));
        }
        if !self.needs_human_decision.is_empty() {
            reasons.push(format!(
                "{} acceptance criterion/criteria need a human decision",
                self.needs_human_decision.len()
            ));
        }
        if self.test_result.as_ref().is_some_and(|test| !test.passed) {
            reasons.push("the configured test command failed".to_string());
        }
        reasons
    }
}

pub fn run(
    spec: &Spec,
    repo_root: &Path,
    config: &Config,
    lockfile: Option<&Lockfile>,
    verdicts: &VerdictStore,
    review: Option<&ReviewRecord>,
) -> std::io::Result<VerifyReport> {
    let scan_root = repo_root.join(&config.scan_root);
    let requirement_ids = spec.requirement_ids().into_iter().collect();
    let traceability = traceability::scan(&scan_root, &requirement_ids)?;
    let implementation_coverage_ratio = traceability.coverage_ratio(spec.requirements.len());

    let junit_path = config
        .junit_report_path
        .as_ref()
        .map(|path| repo_root.join(path));
    // A configured test command must produce evidence during this run. An
    // old passing report must never survive and certify a new failing run.
    if config.test_command.is_some() {
        if let Some(path) = &junit_path {
            match std::fs::remove_file(path) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
        }
    }
    let test_result = config
        .test_command
        .as_ref()
        .map(|cmd| run_test_command(cmd, repo_root));

    let junit_cases: Option<Vec<JUnitCase>> = match junit_path {
        Some(path) if path.exists() => Some(junit::parse(&path).map_err(|error| {
            std::io::Error::new(std::io::ErrorKind::InvalidData, error.to_string())
        })?),
        Some(path) if config.test_command.is_some() => {
            return Err(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!(
                    "test command did not produce configured JUnit report {}",
                    path.display()
                ),
            ));
        }
        _ => None,
    };

    let mut criteria = Vec::new();
    let mut needs_test = Vec::new();
    let mut needs_judge = Vec::new();
    let mut needs_human_decision = Vec::new();

    for req in &spec.requirements {
        let legacy_test_backed = has_legacy_test_evidence(&traceability, &req.id);
        for (idx, ac) in req.acceptance_criteria.iter().enumerate() {
            let junit_verdict = test_result
                .as_ref()
                .is_none_or(|test| test.passed)
                .then(|| {
                    junit_cases
                        .as_deref()
                        .and_then(|cases| junit::verdict_for_requirement(cases, &req.id))
                })
                .flatten();

            let criterion_ref = || CriterionRef {
                requirement_id: req.id.clone(),
                criterion_index: idx,
                given: ac.given.clone(),
                when: ac.when.clone(),
                then: ac.then.clone(),
            };

            let verified_by = if let Some(passed) = junit_verdict {
                Some(VerifiedBy::Test { passed })
            } else if ac.verification == VerificationMode::Judge {
                match verdicts.consensus(&req.id, idx, &config.judge_consensus) {
                    Some(Consensus::Resolved {
                        resolution: Resolution::Escalate,
                        pass_count,
                        fail_count,
                        of,
                    }) => {
                        needs_human_decision.push(criterion_ref());
                        Some(VerifiedBy::Judge {
                            resolution: Resolution::Escalate,
                            pass_count,
                            fail_count,
                            of,
                        })
                    }
                    Some(Consensus::Resolved {
                        resolution,
                        pass_count,
                        fail_count,
                        of,
                    }) => Some(VerifiedBy::Judge {
                        resolution,
                        pass_count,
                        fail_count,
                        of,
                    }),
                    Some(Consensus::NotEnough { received, of }) => {
                        needs_judge.push(NeedsJudgeEntry {
                            criterion: criterion_ref(),
                            submissions_received: received,
                            submissions_needed: of,
                        });
                        None
                    }
                    None => {
                        needs_judge.push(NeedsJudgeEntry {
                            criterion: criterion_ref(),
                            submissions_received: 0,
                            submissions_needed: config.judge_consensus.of,
                        });
                        None
                    }
                }
            } else if legacy_test_backed {
                test_result
                    .as_ref()
                    .map(|t| VerifiedBy::Test { passed: t.passed })
            } else {
                None
            };

            let outcome = CriterionOutcome {
                requirement_id: req.id.clone(),
                criterion_index: idx,
                given: ac.given.clone(),
                when: ac.when.clone(),
                then: ac.then.clone(),
                verification_mode: ac.verification.clone(),
                verified_by,
            };

            if outcome.verified_by.is_none() && ac.verification == VerificationMode::Test {
                needs_test.push(outcome.as_ref());
            }
            criteria.push(outcome);
        }
    }

    let verification_ratio = if criteria.is_empty() {
        1.0
    } else {
        criteria.iter().map(CriterionOutcome::score).sum::<f64>() / criteria.len() as f64
    };

    let design_coverage_ratio = spec.system_design.as_ref().map(|_| {
        let with_refs = spec
            .requirements
            .iter()
            .filter(|r| !r.design_refs.is_empty())
            .count();
        with_refs as f64 / spec.requirements.len() as f64
    });

    let drift = lockfile.map(|lf| lf.check_drift(spec, repo_root));

    let covered_files = traceability::covered_files(&traceability);
    let current_source_hash = lockfile::combined_hash(repo_root, &covered_files)?;
    let review_state = match review {
        None => ReviewState::Missing,
        Some(r) if r.status == ReviewStatus::Escalate => ReviewState::Escalated,
        Some(r) if r.is_fresh(&current_source_hash) => ReviewState::Fresh,
        Some(r) if r.source_hash == current_source_hash => ReviewState::Open,
        Some(_) => ReviewState::Stale,
    };

    let breakdown = score(
        implementation_coverage_ratio,
        verification_ratio,
        design_coverage_ratio,
        &drift,
        review_state,
    );
    let total = breakdown.structural_score * breakdown.structural_weight
        + breakdown.implementation_coverage_score * breakdown.implementation_coverage_weight
        + breakdown.verification_score * breakdown.verification_weight
        + breakdown.design_coverage_score.unwrap_or(0.0) * breakdown.design_coverage_weight
        + breakdown.drift_score.unwrap_or(0.0) * breakdown.drift_weight
        + breakdown.review_score.unwrap_or(0.0) * breakdown.review_weight;

    Ok(VerifyReport {
        spec_id: spec.id.clone(),
        structural_valid: true,
        traceability,
        implementation_coverage_ratio,
        criteria,
        verification_ratio,
        design_coverage_ratio,
        needs_test,
        needs_judge,
        needs_human_decision,
        test_result,
        drift,
        review_state,
        score: total,
        score_breakdown: breakdown,
    })
}

fn has_legacy_test_evidence(traceability: &TraceabilityMatrix, req_id: &str) -> bool {
    traceability
        .covered
        .get(req_id)
        .map(|markers| markers.iter().any(|m| looks_like_test_path(&m.file)))
        .unwrap_or(false)
}

fn looks_like_test_path(path: &Path) -> bool {
    path.components().any(|c| {
        let s = c.as_os_str().to_string_lossy().to_ascii_lowercase();
        TEST_PATH_HINTS.contains(&s.as_str())
    }) || path
        .file_stem()
        .map(|s| {
            let s = s.to_string_lossy().to_ascii_lowercase();
            s.starts_with("test_")
                || s.ends_with("_test")
                || s.ends_with(".test")
                || s.contains(".test.")
        })
        .unwrap_or(false)
}

fn run_test_command(cmd: &str, repo_root: &Path) -> TestRunResult {
    let output = Command::new("sh")
        .arg("-c")
        .arg(cmd)
        .current_dir(repo_root)
        .output();
    match output {
        Ok(output) => TestRunResult {
            command: cmd.to_string(),
            passed: output.status.success(),
            exit_code: output.status.code(),
            stdout: String::from_utf8_lossy(&output.stdout).to_string(),
            stderr: String::from_utf8_lossy(&output.stderr).to_string(),
        },
        Err(e) => TestRunResult {
            command: cmd.to_string(),
            passed: false,
            exit_code: None,
            stdout: String::new(),
            stderr: format!("failed to launch command: {e}"),
        },
    }
}

/// Weights renormalize across whichever signals are actually available:
/// design coverage only counts when the spec uses `system_design`, drift
/// only counts once a `spec.lock` exists, and review only counts once a
/// `review.json` exists (`ReviewState::Missing` excludes it the same way).
fn score(
    implementation_coverage_ratio: f64,
    verification_ratio: f64,
    design_coverage_ratio: Option<f64>,
    drift: &Option<DriftReport>,
    review_state: ReviewState,
) -> ScoreBreakdown {
    const STRUCTURAL: f64 = 0.10;
    const IMPLEMENTATION: f64 = 0.10;
    const VERIFICATION: f64 = 0.40;
    const DESIGN: f64 = 0.10;
    const DRIFT: f64 = 0.10;
    const REVIEW: f64 = 0.20;

    let drift_score = drift.as_ref().map(|d| if d.is_clean() { 1.0 } else { 0.0 });
    let review_score = match review_state {
        ReviewState::Missing => None,
        ReviewState::Fresh => Some(1.0),
        ReviewState::Open | ReviewState::Stale | ReviewState::Escalated => Some(0.0),
    };

    let mut total_weight = STRUCTURAL + IMPLEMENTATION + VERIFICATION;
    if design_coverage_ratio.is_some() {
        total_weight += DESIGN;
    }
    if drift_score.is_some() {
        total_weight += DRIFT;
    }
    if review_score.is_some() {
        total_weight += REVIEW;
    }

    let norm = |w: f64| w / total_weight;

    ScoreBreakdown {
        structural_weight: norm(STRUCTURAL),
        implementation_coverage_weight: norm(IMPLEMENTATION),
        verification_weight: norm(VERIFICATION),
        design_coverage_weight: if design_coverage_ratio.is_some() {
            norm(DESIGN)
        } else {
            0.0
        },
        drift_weight: if drift_score.is_some() {
            norm(DRIFT)
        } else {
            0.0
        },
        review_weight: if review_score.is_some() {
            norm(REVIEW)
        } else {
            0.0
        },
        structural_score: 1.0,
        implementation_coverage_score: implementation_coverage_ratio,
        verification_score: verification_ratio,
        design_coverage_score: design_coverage_ratio,
        drift_score,
        review_score,
    }
}
