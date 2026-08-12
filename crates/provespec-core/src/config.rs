//! `.provespec.yml`: per-repo configuration for the verification loop.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::{ProveSpecError, Result};

fn default_scan_root() -> String {
    ".".to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_invalid_consensus_thresholds() {
        let config = Config {
            judge_consensus: JudgeConsensusConfig { required: 3, of: 2 },
            ..Config::default()
        };
        assert!(config.validate().is_err());
    }

    #[test]
    fn rejects_paths_that_escape_repository() {
        let config = Config {
            junit_report_path: Some("../junit.xml".to_string()),
            ..Config::default()
        };
        assert!(config.validate().is_err());
    }
}

fn default_true() -> bool {
    true
}

fn default_consensus_required() -> usize {
    2
}

fn default_consensus_of() -> usize {
    3
}

/// How many independent `provespec judge submit` calls a `verification: judge`
/// criterion needs before it resolves, and how many of them must agree
/// (Pass) for that resolution to be a pass. Defaults to 2-of-3 — a single
/// submission is no longer enough on its own.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct JudgeConsensusConfig {
    #[serde(default = "default_consensus_required")]
    pub required: usize,
    #[serde(default = "default_consensus_of")]
    pub of: usize,
}

impl Default for JudgeConsensusConfig {
    fn default() -> Self {
        JudgeConsensusConfig {
            required: default_consensus_required(),
            of: default_consensus_of(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    /// Shell command (run via `sh -c`) that executes the target repo's test
    /// suite. Optional — if absent, `verify` skips the test-execution step.
    #[serde(default)]
    pub test_command: Option<String>,

    /// Directory (relative to repo root) the traceability scan walks.
    #[serde(default = "default_scan_root")]
    pub scan_root: String,

    /// Path (relative to repo root) to the JUnit XML report `test_command`
    /// produces. When set, `verify` reads it after running tests to get a
    /// real per-requirement pass/fail instead of one whole-suite result.
    #[serde(default)]
    pub junit_report_path: Option<String>,

    #[serde(default)]
    pub judge_consensus: JudgeConsensusConfig,

    /// When true (the default), `provespec lock update` hard-refuses unless a
    /// clean, fresh `provespec review record` exists for the spec.
    #[serde(default = "default_true")]
    pub require_review_before_lock: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            test_command: None,
            scan_root: default_scan_root(),
            junit_report_path: None,
            judge_consensus: JudgeConsensusConfig::default(),
            require_review_before_lock: true,
        }
    }
}

impl Config {
    pub fn load(path: &Path) -> Result<Config> {
        if !path.exists() {
            return Ok(Config::default());
        }
        let raw = std::fs::read_to_string(path).map_err(|e| ProveSpecError::Io {
            path: path.to_path_buf(),
            source: e,
        })?;
        let config: Config =
            serde_yaml::from_str(&raw).map_err(|e| ProveSpecError::FrontmatterParse {
                path: path.to_path_buf(),
                source: e,
            })?;
        config.validate()?;
        Ok(config)
    }

    pub fn validate(&self) -> Result<()> {
        if self.judge_consensus.of == 0
            || self.judge_consensus.required == 0
            || self.judge_consensus.required > self.judge_consensus.of
        {
            return Err(ProveSpecError::Other(anyhow::anyhow!(
                "invalid judge_consensus: require 1 <= required <= of"
            )));
        }
        for (name, value) in [
            ("scan_root", Some(self.scan_root.as_str())),
            ("junit_report_path", self.junit_report_path.as_deref()),
        ] {
            if let Some(value) = value {
                let path = Path::new(value);
                if path.is_absolute()
                    || path
                        .components()
                        .any(|part| part == std::path::Component::ParentDir)
                {
                    return Err(ProveSpecError::Other(anyhow::anyhow!(
                        "{name} must stay within the repository: {value}"
                    )));
                }
            }
        }
        Ok(())
    }

    pub fn default_path(repo_root: &Path) -> std::path::PathBuf {
        repo_root.join(".provespec.yml")
    }
}
