//! Orchestrates the verification loop: structural validation, traceability
//! scan, test execution, and drift check, combined into a single score.
//!
//! Test execution deliberately does NOT try to parse arbitrary test-runner
//! output into a per-requirement pass/fail — every ecosystem (jest, pytest,
//! cargo test, go test, JUnit...) formats results differently, and a fragile
//! parser would undermine the "accuracy" goal rather than serve it. Instead:
//! requirements are linked to test coverage via the same `@spec:REQ-NNN`
//! marker convention traceability uses, and the test command's overall
//! pass/fail is applied to every requirement that has such coverage. A global
//! failure means "at least one covered requirement may be broken", not a
//! per-requirement verdict — that precision requires a framework-specific
//! result parser (JUnit XML, `cargo test --format json`, ...), left for v2.

use std::path::Path;
use std::process::Command;

use serde::{Deserialize, Serialize};

use crate::config::Config;
use crate::lockfile::{DriftReport, Lockfile};
use crate::spec::Spec;
use crate::traceability::{self, TraceabilityMatrix};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TestRunResult {
    pub command: String,
    pub passed: bool,
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScoreBreakdown {
    pub structural_weight: f64,
    pub traceability_weight: f64,
    pub test_weight: f64,
    pub drift_weight: f64,
    pub structural_score: f64,
    pub traceability_score: f64,
    pub test_score: Option<f64>,
    pub drift_score: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VerifyReport {
    pub spec_id: String,
    pub structural_valid: bool,
    pub traceability: TraceabilityMatrix,
    pub requirement_coverage_ratio: f64,
    pub test_result: Option<TestRunResult>,
    pub drift: Option<DriftReport>,
    pub score: f64,
    pub score_breakdown: ScoreBreakdown,
}

/// Runs every mechanical check against an already-loaded (and therefore
/// already schema+semantically valid) spec. `structural_valid` is always
/// `true` here — callers that need to report a structural failure should
/// catch the `Spec::load` error before calling this, since an invalid spec
/// can't produce the rest of the checks meaningfully.
pub fn run(spec: &Spec, repo_root: &Path, config: &Config, lockfile: Option<&Lockfile>) -> std::io::Result<VerifyReport> {
    let scan_root = repo_root.join(&config.scan_root);
    let requirement_ids = spec.requirement_ids().into_iter().collect();
    let traceability = traceability::scan(&scan_root, &requirement_ids)?;
    let coverage_ratio = traceability.coverage_ratio(spec.requirements.len());

    let test_result = config.test_command.as_ref().map(|cmd| run_test_command(cmd, repo_root));

    let drift = lockfile.map(|lf| lf.check_drift(spec, repo_root));

    let breakdown = score(coverage_ratio, &test_result, &drift);
    let total = breakdown.structural_score * breakdown.structural_weight
        + breakdown.traceability_score * breakdown.traceability_weight
        + breakdown.test_score.unwrap_or(0.0) * breakdown.test_weight
        + breakdown.drift_score.unwrap_or(0.0) * breakdown.drift_weight;

    Ok(VerifyReport {
        spec_id: spec.id.clone(),
        structural_valid: true,
        traceability,
        requirement_coverage_ratio: coverage_ratio,
        test_result,
        drift,
        score: total,
        score_breakdown: breakdown,
    })
}

fn run_test_command(cmd: &str, repo_root: &Path) -> TestRunResult {
    let output = Command::new("sh").arg("-c").arg(cmd).current_dir(repo_root).output();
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

/// Weights renormalize across whichever signals are actually available: a
/// repo with no `test_command` configured and no prior `spec.lock` is scored
/// on structural validity + traceability alone, rather than being penalized
/// for signals it was never asked to produce.
fn score(coverage_ratio: f64, test_result: &Option<TestRunResult>, drift: &Option<DriftReport>) -> ScoreBreakdown {
    const STRUCTURAL: f64 = 0.25;
    const TRACEABILITY: f64 = 0.40;
    const TEST: f64 = 0.25;
    const DRIFT: f64 = 0.10;

    let test_score = test_result.as_ref().map(|r| if r.passed { 1.0 } else { 0.0 });
    let drift_score = drift.as_ref().map(|d| if d.is_clean() { 1.0 } else { 0.0 });

    let mut total_weight = STRUCTURAL + TRACEABILITY;
    if test_score.is_some() {
        total_weight += TEST;
    }
    if drift_score.is_some() {
        total_weight += DRIFT;
    }

    let norm = |w: f64| w / total_weight;

    ScoreBreakdown {
        structural_weight: norm(STRUCTURAL),
        traceability_weight: norm(TRACEABILITY),
        test_weight: if test_score.is_some() { norm(TEST) } else { 0.0 },
        drift_weight: if drift_score.is_some() { norm(DRIFT) } else { 0.0 },
        structural_score: 1.0,
        traceability_score: coverage_ratio,
        test_score,
        drift_score,
    }
}
