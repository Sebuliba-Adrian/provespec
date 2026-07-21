//! Judge round-trip: recording an agent's verdict on an acceptance criterion
//! that can't be resolved by a real test.
//!
//! This only accepts verdicts for criteria explicitly marked
//! `verification: judge` in the spec — see [`crate::spec::VerificationMode`].
//! A criterion left at the default `test` mode rejects `submit` outright,
//! which is the actual TDD enforcement mechanism: the only way to make a
//! `test`-mode criterion pass is to make a real test pass, not to argue it
//! into a judge verdict.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{Result, ProveSpecError};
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
    pub verdict: Verdict,
    pub justification: String,
    pub judged_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(transparent)]
pub struct VerdictStore(BTreeMap<String, BTreeMap<usize, JudgeVerdict>>);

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

    pub fn get(&self, req_id: &str, criterion_index: usize) -> Option<&JudgeVerdict> {
        self.0.get(req_id)?.get(&criterion_index)
    }

    /// Records a verdict, after validating the (requirement, criterion)
    /// exists and is actually opted into judge-based resolution.
    pub fn submit(
        &mut self,
        spec: &Spec,
        req_id: &str,
        criterion_index: usize,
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

        self.0.entry(req_id.to_string()).or_default().insert(
            criterion_index,
            JudgeVerdict {
                verdict,
                justification,
                judged_at: now,
            },
        );
        Ok(())
    }
}

pub fn default_verdict_store_path(spec_dir: &Path) -> PathBuf {
    spec_dir.join("judge").join("verdicts.json")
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

    #[test]
    fn submit_and_reload_roundtrips() {
        let spec = Spec::parse(SPEC_WITH_JUDGE_CRITERION, Path::new("spec.md")).unwrap();
        let dir = tempdir().unwrap();
        let path = default_verdict_store_path(dir.path());

        let mut store = VerdictStore::default();
        store
            .submit(&spec, "REQ-001", 1, Verdict::Pass, "looks fine".into(), "2026-01-01T00:00:00Z".into())
            .unwrap();
        store.save(&path).unwrap();

        let reloaded = VerdictStore::load(&path).unwrap();
        let v = reloaded.get("REQ-001", 1).unwrap();
        assert_eq!(v.verdict, Verdict::Pass);
        assert_eq!(v.justification, "looks fine");
    }

    #[test]
    fn rejects_verdict_for_test_mode_criterion() {
        let spec = Spec::parse(SPEC_WITH_JUDGE_CRITERION, Path::new("spec.md")).unwrap();
        let mut store = VerdictStore::default();
        let err = store
            .submit(&spec, "REQ-001", 0, Verdict::Pass, "nope".into(), "2026-01-01T00:00:00Z".into())
            .unwrap_err();
        assert!(matches!(err, ProveSpecError::JudgeNotAllowedForTestCriterion { .. }));
    }

    #[test]
    fn rejects_unknown_requirement_and_criterion_index() {
        let spec = Spec::parse(SPEC_WITH_JUDGE_CRITERION, Path::new("spec.md")).unwrap();
        let mut store = VerdictStore::default();

        let err = store
            .submit(&spec, "REQ-999", 0, Verdict::Pass, "x".into(), "now".into())
            .unwrap_err();
        assert!(matches!(err, ProveSpecError::UnknownRequirement { .. }));

        let err = store
            .submit(&spec, "REQ-001", 99, Verdict::Pass, "x".into(), "now".into())
            .unwrap_err();
        assert!(matches!(err, ProveSpecError::UnknownCriterionIndex { .. }));
    }
}
