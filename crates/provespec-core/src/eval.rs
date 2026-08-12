//! `provespec eval run`: regression-tests the tool itself against golden
//! cases under `/eval/`, so changes to scoring/validation logic can't
//! silently break what the tool is supposed to catch (or stop catching).
//!
//! Each case is `eval/<name>/repo/` (a self-contained fixture repo) plus
//! `eval/<name>/expected.json` describing what should happen.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::config::Config;
use crate::judge::{self, VerdictStore};
use crate::lockfile::{self, Lockfile};
use crate::review::ReviewRecord;
use crate::spec::Spec;
use crate::verify;

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ExpectedValidate {
    Ok,
    Error,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Expected {
    pub validate: ExpectedValidate,
    #[serde(default)]
    pub min_score: Option<f64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CaseResult {
    pub case: String,
    pub passed: bool,
    pub detail: String,
}

/// Runs every case directory under `eval_root`. Returns an empty vec
/// (not an error) if `eval_root` doesn't exist, so repos that haven't
/// adopted the eval harness yet aren't penalized.
pub fn run(eval_root: &Path) -> std::io::Result<Vec<CaseResult>> {
    if !eval_root.exists() {
        return Ok(Vec::new());
    }
    let mut case_dirs: Vec<PathBuf> = std::fs::read_dir(eval_root)?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    case_dirs.sort();

    Ok(case_dirs
        .iter()
        .map(|dir| {
            let name = dir.file_name().unwrap().to_string_lossy().to_string();
            run_case(&name, dir)
        })
        .collect())
}

fn run_case(name: &str, case_dir: &Path) -> CaseResult {
    let expected: Expected = match std::fs::read_to_string(case_dir.join("expected.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
    {
        Some(e) => e,
        None => {
            return CaseResult {
                case: name.to_string(),
                passed: false,
                detail: "missing or invalid expected.json".to_string(),
            }
        }
    };

    let repo_dir = case_dir.join("repo");
    let spec_path = match find_spec_file(&repo_dir) {
        Some(p) => p,
        None => {
            return CaseResult {
                case: name.to_string(),
                passed: false,
                detail: "no specs/*/spec.md found in fixture repo".to_string(),
            }
        }
    };

    match Spec::load(&spec_path) {
        Err(e) => {
            if expected.validate == ExpectedValidate::Error {
                CaseResult {
                    case: name.to_string(),
                    passed: true,
                    detail: format!("correctly rejected: {e}"),
                }
            } else {
                CaseResult {
                    case: name.to_string(),
                    passed: false,
                    detail: format!("expected validate: ok but got: {e}"),
                }
            }
        }
        Ok(spec) => {
            if expected.validate == ExpectedValidate::Error {
                return CaseResult {
                    case: name.to_string(),
                    passed: false,
                    detail: "expected validate: error but the spec loaded successfully".to_string(),
                };
            }
            match expected.min_score {
                None => CaseResult {
                    case: name.to_string(),
                    passed: true,
                    detail: "validated ok".to_string(),
                },
                Some(min_score) => score_case(name, &spec, &repo_dir, &spec_path, min_score),
            }
        }
    }
}

fn score_case(
    name: &str,
    spec: &Spec,
    repo_dir: &Path,
    spec_path: &Path,
    min_score: f64,
) -> CaseResult {
    let config = Config::load(&Config::default_path(repo_dir)).unwrap_or_default();
    let spec_dir = spec_path.parent().unwrap_or(repo_dir);
    let verdicts =
        VerdictStore::load(&judge::default_verdict_store_path(spec_dir)).unwrap_or_default();
    let lockfile_path = lockfile::default_lockfile_path(spec_dir);
    let lockfile = if lockfile_path.exists() {
        Lockfile::load(&lockfile_path).ok()
    } else {
        None
    };
    let review = ReviewRecord::load(&crate::review::default_review_path(spec_dir)).unwrap_or(None);

    match verify::run(
        spec,
        repo_dir,
        &config,
        lockfile.as_ref(),
        &verdicts,
        review.as_ref(),
    ) {
        Ok(report) if report.score + 1e-9 >= min_score => CaseResult {
            case: name.to_string(),
            passed: true,
            detail: format!("score {:.3} >= min_score {:.3}", report.score, min_score),
        },
        Ok(report) => CaseResult {
            case: name.to_string(),
            passed: false,
            detail: format!("score {:.3} below min_score {:.3}", report.score, min_score),
        },
        Err(e) => CaseResult {
            case: name.to_string(),
            passed: false,
            detail: format!("verify failed: {e}"),
        },
    }
}

fn find_spec_file(repo_dir: &Path) -> Option<PathBuf> {
    let specs_dir = repo_dir.join("specs");
    std::fs::read_dir(&specs_dir)
        .ok()?
        .filter_map(|e| e.ok())
        .map(|e| e.path().join("spec.md"))
        .find(|p| p.exists())
}
