//! Judge round-trip: recording independent verdicts on an acceptance
//! criterion that can't be resolved by a real test, and resolving them by
//! N-of-M consensus rather than trusting a single opinion.
//!
//! This only accepts verdicts for criteria explicitly marked
//! `verification: judge` in the spec — see [`crate::spec::VerificationMode`].
//! A criterion left at the default `test` mode rejects `submit` outright,
//! which is the actual TDD enforcement mechanism: the only way to make a
//! `test`-mode criterion pass is to make a real test pass, not to argue it
//! into a judge verdict.
//!
//! A single submission is never enough by itself — see
//! [`VerdictStore::consensus`] and [`crate::config::JudgeConsensusConfig`].
//! Getting genuine independence out of that requires the caller to actually
//! gather distinct opinions (e.g. separate subagents that don't see each
//! other's reasoning); nothing here can verify that the `judge_id`s passed
//! in reflect real independence rather than one agent submitting three
//! times under different names.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::config::JudgeConsensusConfig;
use crate::error::{ProveSpecError, Result};
use crate::spec::{Spec, VerificationMode};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Verdict {
    Pass,
    Fail,
    /// Scored as not-passing, same as Fail — deliberately no partial credit,
    /// so an inconclusive judgment can't quietly look like a pass.
    Uncertain,
}

impl Verdict {
    pub fn parse(s: &str) -> Option<Verdict> {
        match s.to_ascii_lowercase().as_str() {
            "pass" => Some(Verdict::Pass),
            "fail" => Some(Verdict::Fail),
            "uncertain" => Some(Verdict::Uncertain),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JudgeVerdict {
    pub judge_id: String,
    pub verdict: Verdict,
    pub justification: String,
    pub judged_at: String,
}

/// What a resolved consensus actually decided — see [`Consensus::Resolved`].
/// This is deliberately three-way, not a binary pass/fail: a clean majority
/// either way is a confident answer, but a genuine split (or a vote nobody
/// could agree on) is a different situation and shouldn't be silently
/// flattened into "fail." Mirrors the BLOCKER (known-broken, no ambiguity)
/// vs WARNING (ambiguous, a human should decide) split used by other
/// verification tooling for exactly this reason.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Resolution {
    Pass,
    Fail,
    /// Neither Pass nor Fail reached `required` agreement — a split vote or
    /// an Uncertain-heavy one. Not a pass, but not a confident rejection
    /// either; surfaced separately so a human decides rather than the
    /// criterion quietly scoring the same as a clean Fail.
    Escalate,
}

/// The outcome of resolving every submission recorded for one criterion
/// against a [`JudgeConsensusConfig`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Consensus {
    /// Fewer than `of` submissions exist yet — still ungraded.
    NotEnough { received: usize, of: usize },
    /// `of` (or more) submissions exist. `resolution` is `Pass` iff
    /// `pass_count >= required`, `Fail` iff `fail_count >= required`
    /// (a symmetric threshold — a confident rejection needs the same
    /// agreement a confident pass does), otherwise `Escalate`.
    Resolved {
        resolution: Resolution,
        pass_count: usize,
        fail_count: usize,
        of: usize,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(transparent)]
pub struct VerdictStore(BTreeMap<String, BTreeMap<usize, Vec<JudgeVerdict>>>);

impl VerdictStore {
    pub fn load(path: &Path) -> Result<VerdictStore> {
        if !path.exists() {
            return Ok(VerdictStore::default());
        }
        let raw = std::fs::read_to_string(path).map_err(|e| ProveSpecError::Io {
            path: path.to_path_buf(),
            source: e,
        })?;
        serde_json::from_str(&raw).map_err(|e| ProveSpecError::VerdictStoreParse {
            path: path.to_path_buf(),
            source: e,
        })
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| ProveSpecError::Io {
                path: parent.to_path_buf(),
                source: e,
            })?;
        }
        let json = serde_json::to_string_pretty(self).expect("VerdictStore always serializes");
        std::fs::write(path, json).map_err(|e| ProveSpecError::Io {
            path: path.to_path_buf(),
            source: e,
        })
    }

    pub fn submissions(&self, req_id: &str, criterion_index: usize) -> &[JudgeVerdict] {
        self.0
            .get(req_id)
            .and_then(|c| c.get(&criterion_index))
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    /// Resolves every submission recorded for (req_id, criterion_index)
    /// against `cfg`. `None` if there are zero submissions at all.
    pub fn consensus(
        &self,
        req_id: &str,
        criterion_index: usize,
        cfg: &JudgeConsensusConfig,
    ) -> Option<Consensus> {
        let submissions = self.submissions(req_id, criterion_index);
        if submissions.is_empty() {
            return None;
        }
        if submissions.len() < cfg.of {
            return Some(Consensus::NotEnough {
                received: submissions.len(),
                of: cfg.of,
            });
        }
        // Consensus is frozen to the first configured panel. Additional
        // submissions remain auditable but cannot retry an Escalate into a
        // preferred outcome.
        let panel = &submissions[..cfg.of];
        let pass_count = panel.iter().filter(|v| v.verdict == Verdict::Pass).count();
        let fail_count = panel.iter().filter(|v| v.verdict == Verdict::Fail).count();
        let resolution = if pass_count >= cfg.required {
            Resolution::Pass
        } else if fail_count >= cfg.required {
            Resolution::Fail
        } else {
            Resolution::Escalate
        };
        Some(Consensus::Resolved {
            resolution,
            pass_count,
            fail_count,
            of: cfg.of,
        })
    }

    /// Records a verdict, after validating the (requirement, criterion)
    /// exists and is actually opted into judge-based resolution.
    /// Resubmitting the same `judge_id` overwrites — a correction, not a
    /// new independent vote — a fresh `judge_id` accumulates instead.
    #[allow(clippy::too_many_arguments)]
    pub fn submit(
        &mut self,
        spec: &Spec,
        req_id: &str,
        criterion_index: usize,
        judge_id: String,
        verdict: Verdict,
        justification: String,
        now: String,
    ) -> Result<()> {
        let criterion = match spec.criterion(req_id, criterion_index) {
            Some(c) => c,
            None if spec.requirement(req_id).is_none() => {
                return Err(ProveSpecError::UnknownRequirement {
                    spec_id: spec.id.clone(),
                    req_id: req_id.to_string(),
                })
            }
            None => {
                return Err(ProveSpecError::UnknownCriterionIndex {
                    req_id: req_id.to_string(),
                    criterion_index,
                })
            }
        };

        if criterion.verification == VerificationMode::Test {
            return Err(ProveSpecError::JudgeNotAllowedForTestCriterion {
                req_id: req_id.to_string(),
                criterion_index,
            });
        }

        if judge_id.trim().is_empty() {
            return Err(ProveSpecError::Other(anyhow::anyhow!(
                "judge id cannot be empty"
            )));
        }

        let entry = JudgeVerdict {
            judge_id: judge_id.clone(),
            verdict,
            justification,
            judged_at: now,
        };
        let list = self
            .0
            .entry(req_id.to_string())
            .or_default()
            .entry(criterion_index)
            .or_default();
        match list.iter_mut().find(|v| v.judge_id == judge_id) {
            Some(existing) => *existing = entry,
            None => list.push(entry),
        }
        Ok(())
    }
}

pub fn default_verdict_store_path(spec_dir: &Path) -> PathBuf {
    spec_dir.join("judge").join("verdicts.json")
}

pub fn next_judge_id(store: &VerdictStore, req_id: &str, criterion_index: usize) -> String {
    format!(
        "judge-{}",
        store.submissions(req_id, criterion_index).len() + 1
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spec::Spec;
    use std::path::Path;
    use tempfile::tempdir;

    const SPEC_WITH_JUDGE_CRITERION: &str = r#"---
id: widget-export
title: Widget Export
version: 0.1.0
status: draft
requirements:
  - id: REQ-001
    description: Export widgets as CSV.
    priority: must
    acceptance_criteria:
      - given: A list of widgets exists.
        when: CSV export is requested.
        then: A CSV file with one row per widget is produced.
      - given: The export completes.
        when: The user views the result.
        then: It feels intuitive.
        verification: judge
---
"#;

    fn cfg_2_of_3() -> JudgeConsensusConfig {
        JudgeConsensusConfig { required: 2, of: 3 }
    }

    #[test]
    fn submit_and_reload_roundtrips() {
        let spec = Spec::parse(SPEC_WITH_JUDGE_CRITERION, Path::new("spec.md")).unwrap();
        let dir = tempdir().unwrap();
        let path = default_verdict_store_path(dir.path());

        let mut store = VerdictStore::default();
        store
            .submit(
                &spec,
                "REQ-001",
                1,
                "judge-1".into(),
                Verdict::Pass,
                "looks fine".into(),
                "2026-01-01T00:00:00Z".into(),
            )
            .unwrap();
        store.save(&path).unwrap();

        let reloaded = VerdictStore::load(&path).unwrap();
        let subs = reloaded.submissions("REQ-001", 1);
        assert_eq!(subs.len(), 1);
        assert_eq!(subs[0].verdict, Verdict::Pass);
        assert_eq!(subs[0].justification, "looks fine");
    }

    #[test]
    fn rejects_verdict_for_test_mode_criterion() {
        let spec = Spec::parse(SPEC_WITH_JUDGE_CRITERION, Path::new("spec.md")).unwrap();
        let mut store = VerdictStore::default();
        let err = store
            .submit(
                &spec,
                "REQ-001",
                0,
                "judge-1".into(),
                Verdict::Pass,
                "nope".into(),
                "2026-01-01T00:00:00Z".into(),
            )
            .unwrap_err();
        assert!(matches!(
            err,
            ProveSpecError::JudgeNotAllowedForTestCriterion { .. }
        ));
    }

    #[test]
    fn rejects_unknown_requirement_and_criterion_index() {
        let spec = Spec::parse(SPEC_WITH_JUDGE_CRITERION, Path::new("spec.md")).unwrap();
        let mut store = VerdictStore::default();

        let err = store
            .submit(
                &spec,
                "REQ-999",
                0,
                "judge-1".into(),
                Verdict::Pass,
                "x".into(),
                "now".into(),
            )
            .unwrap_err();
        assert!(matches!(err, ProveSpecError::UnknownRequirement { .. }));

        let err = store
            .submit(
                &spec,
                "REQ-001",
                99,
                "judge-1".into(),
                Verdict::Pass,
                "x".into(),
                "now".into(),
            )
            .unwrap_err();
        assert!(matches!(err, ProveSpecError::UnknownCriterionIndex { .. }));
    }

    #[test]
    fn consensus_none_with_zero_submissions() {
        let spec = Spec::parse(SPEC_WITH_JUDGE_CRITERION, Path::new("spec.md")).unwrap();
        let store = VerdictStore::default();
        let _ = &spec;
        assert_eq!(store.consensus("REQ-001", 1, &cfg_2_of_3()), None);
    }

    #[test]
    fn consensus_not_enough_below_of() {
        let spec = Spec::parse(SPEC_WITH_JUDGE_CRITERION, Path::new("spec.md")).unwrap();
        let mut store = VerdictStore::default();
        store
            .submit(
                &spec,
                "REQ-001",
                1,
                "judge-1".into(),
                Verdict::Pass,
                "x".into(),
                "now".into(),
            )
            .unwrap();
        assert_eq!(
            store.consensus("REQ-001", 1, &cfg_2_of_3()),
            Some(Consensus::NotEnough { received: 1, of: 3 })
        );
    }

    #[test]
    fn consensus_resolves_pass_at_required_agreement() {
        let spec = Spec::parse(SPEC_WITH_JUDGE_CRITERION, Path::new("spec.md")).unwrap();
        let mut store = VerdictStore::default();
        store
            .submit(
                &spec,
                "REQ-001",
                1,
                "judge-1".into(),
                Verdict::Pass,
                "x".into(),
                "now".into(),
            )
            .unwrap();
        store
            .submit(
                &spec,
                "REQ-001",
                1,
                "judge-2".into(),
                Verdict::Fail,
                "x".into(),
                "now".into(),
            )
            .unwrap();
        store
            .submit(
                &spec,
                "REQ-001",
                1,
                "judge-3".into(),
                Verdict::Pass,
                "x".into(),
                "now".into(),
            )
            .unwrap();

        assert_eq!(
            store.consensus("REQ-001", 1, &cfg_2_of_3()),
            Some(Consensus::Resolved {
                resolution: Resolution::Pass,
                pass_count: 2,
                fail_count: 1,
                of: 3
            })
        );
    }

    #[test]
    fn consensus_resolves_fail_at_required_agreement() {
        let spec = Spec::parse(SPEC_WITH_JUDGE_CRITERION, Path::new("spec.md")).unwrap();
        let mut store = VerdictStore::default();
        store
            .submit(
                &spec,
                "REQ-001",
                1,
                "judge-1".into(),
                Verdict::Fail,
                "x".into(),
                "now".into(),
            )
            .unwrap();
        store
            .submit(
                &spec,
                "REQ-001",
                1,
                "judge-2".into(),
                Verdict::Fail,
                "x".into(),
                "now".into(),
            )
            .unwrap();
        store
            .submit(
                &spec,
                "REQ-001",
                1,
                "judge-3".into(),
                Verdict::Pass,
                "x".into(),
                "now".into(),
            )
            .unwrap();

        assert_eq!(
            store.consensus("REQ-001", 1, &cfg_2_of_3()),
            Some(Consensus::Resolved {
                resolution: Resolution::Fail,
                pass_count: 1,
                fail_count: 2,
                of: 3
            })
        );
    }

    #[test]
    fn consensus_escalates_on_split_vote() {
        let spec = Spec::parse(SPEC_WITH_JUDGE_CRITERION, Path::new("spec.md")).unwrap();
        let mut store = VerdictStore::default();
        store
            .submit(
                &spec,
                "REQ-001",
                1,
                "judge-1".into(),
                Verdict::Pass,
                "x".into(),
                "now".into(),
            )
            .unwrap();
        store
            .submit(
                &spec,
                "REQ-001",
                1,
                "judge-2".into(),
                Verdict::Fail,
                "x".into(),
                "now".into(),
            )
            .unwrap();
        store
            .submit(
                &spec,
                "REQ-001",
                1,
                "judge-3".into(),
                Verdict::Uncertain,
                "x".into(),
                "now".into(),
            )
            .unwrap();

        assert_eq!(
            store.consensus("REQ-001", 1, &cfg_2_of_3()),
            Some(Consensus::Resolved {
                resolution: Resolution::Escalate,
                pass_count: 1,
                fail_count: 1,
                of: 3
            })
        );
    }

    #[test]
    fn consensus_escalates_when_all_uncertain() {
        let spec = Spec::parse(SPEC_WITH_JUDGE_CRITERION, Path::new("spec.md")).unwrap();
        let mut store = VerdictStore::default();
        store
            .submit(
                &spec,
                "REQ-001",
                1,
                "judge-1".into(),
                Verdict::Uncertain,
                "x".into(),
                "now".into(),
            )
            .unwrap();
        store
            .submit(
                &spec,
                "REQ-001",
                1,
                "judge-2".into(),
                Verdict::Uncertain,
                "x".into(),
                "now".into(),
            )
            .unwrap();
        store
            .submit(
                &spec,
                "REQ-001",
                1,
                "judge-3".into(),
                Verdict::Uncertain,
                "x".into(),
                "now".into(),
            )
            .unwrap();

        assert_eq!(
            store.consensus("REQ-001", 1, &cfg_2_of_3()),
            Some(Consensus::Resolved {
                resolution: Resolution::Escalate,
                pass_count: 0,
                fail_count: 0,
                of: 3
            })
        );
    }

    #[test]
    fn resubmitting_same_judge_id_overwrites_not_accumulates() {
        let spec = Spec::parse(SPEC_WITH_JUDGE_CRITERION, Path::new("spec.md")).unwrap();
        let mut store = VerdictStore::default();
        store
            .submit(
                &spec,
                "REQ-001",
                1,
                "judge-1".into(),
                Verdict::Fail,
                "first take".into(),
                "now".into(),
            )
            .unwrap();
        store
            .submit(
                &spec,
                "REQ-001",
                1,
                "judge-1".into(),
                Verdict::Pass,
                "corrected".into(),
                "later".into(),
            )
            .unwrap();

        let subs = store.submissions("REQ-001", 1);
        assert_eq!(subs.len(), 1);
        assert_eq!(subs[0].verdict, Verdict::Pass);
        assert_eq!(subs[0].justification, "corrected");
    }

    #[test]
    fn next_judge_id_increments() {
        let spec = Spec::parse(SPEC_WITH_JUDGE_CRITERION, Path::new("spec.md")).unwrap();
        let mut store = VerdictStore::default();
        assert_eq!(next_judge_id(&store, "REQ-001", 1), "judge-1");
        store
            .submit(
                &spec,
                "REQ-001",
                1,
                "judge-1".into(),
                Verdict::Pass,
                "x".into(),
                "now".into(),
            )
            .unwrap();
        assert_eq!(next_judge_id(&store, "REQ-001", 1), "judge-2");
    }
}
