//! `review.json`: a structured record that a code review actually happened,
//! so `provespec lock update` can hard-refuse without one instead of trusting
//! that review took place.
//!
//! Like [`crate::judge::VerdictStore`], this is an honesty gate, not proof:
//! nothing stops an agent from writing `--status clean` without a genuine
//! review. What it *does* guarantee mechanically is staleness detection —
//! `is_fresh` ties the record to a hash of the exact code it covered, so
//! editing anything afterward invalidates it until re-recorded.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{Result, ProveSpecError};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ReviewStatus {
    Clean,
    Open,
    /// Findings that aren't a clear "fix it" — genuinely ambiguous calls
    /// (e.g. a tradeoff the reviewer can't resolve alone). Gates `lock
    /// update` the same as `Open`, but names the remedy as a human decision
    /// rather than "go resolve the findings."
    Escalate,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReviewRecord {
    pub status: ReviewStatus,
    /// Free-form — mirrors the code-review skill's effort levels
    /// (low/medium/high/xhigh/max), but not validated against a fixed set.
    pub level: String,
    pub reviewed_at: String,
    pub findings: Vec<String>,
    /// `lockfile::combined_hash` over the same file set traceability
    /// resolved for this spec at the moment of review.
    pub source_hash: String,
}

impl ReviewRecord {
    /// A record only counts as usable evidence if it reported no open
    /// findings AND the code hasn't changed since — an `open` or stale
    /// record is treated the same as no record at all for scoring/gating.
    pub fn is_fresh(&self, current_hash: &str) -> bool {
        self.status == ReviewStatus::Clean && self.source_hash == current_hash
    }

    pub fn load(path: &Path) -> Result<Option<ReviewRecord>> {
        if !path.exists() {
            return Ok(None);
        }
        let raw = std::fs::read_to_string(path).map_err(|e| ProveSpecError::Io {
            path: path.to_path_buf(),
            source: e,
        })?;
        serde_json::from_str(&raw)
            .map(Some)
            .map_err(|e| ProveSpecError::ReviewRecordParse {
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
        let json = serde_json::to_string_pretty(self).expect("ReviewRecord always serializes");
        std::fs::write(path, json).map_err(|e| ProveSpecError::Io {
            path: path.to_path_buf(),
            source: e,
        })
    }
}

pub fn default_review_path(spec_dir: &Path) -> PathBuf {
    spec_dir.join("review.json")
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn record(status: ReviewStatus, hash: &str) -> ReviewRecord {
        ReviewRecord {
            status,
            level: "high".to_string(),
            reviewed_at: "2026-01-01T00:00:00Z".to_string(),
            findings: Vec::new(),
            source_hash: hash.to_string(),
        }
    }

    #[test]
    fn clean_matching_hash_is_fresh() {
        assert!(record(ReviewStatus::Clean, "abc").is_fresh("abc"));
    }

    #[test]
    fn open_status_is_never_fresh() {
        assert!(!record(ReviewStatus::Open, "abc").is_fresh("abc"));
    }

    #[test]
    fn escalate_status_is_never_fresh() {
        assert!(!record(ReviewStatus::Escalate, "abc").is_fresh("abc"));
    }

    #[test]
    fn mismatched_hash_is_stale() {
        assert!(!record(ReviewStatus::Clean, "abc").is_fresh("xyz"));
    }

    #[test]
    fn save_and_load_roundtrips() {
        let dir = tempdir().unwrap();
        let path = default_review_path(dir.path());
        let r = record(ReviewStatus::Clean, "abc123");
        r.save(&path).unwrap();

        let reloaded = ReviewRecord::load(&path).unwrap().expect("should exist");
        assert_eq!(reloaded.status, ReviewStatus::Clean);
        assert_eq!(reloaded.source_hash, "abc123");
    }

    #[test]
    fn load_missing_file_returns_none() {
        let dir = tempdir().unwrap();
        let path = default_review_path(dir.path());
        assert!(ReviewRecord::load(&path).unwrap().is_none());
    }
}
