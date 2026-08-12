//! `spec.lock`: records what the spec looked like and which generated files
//! resulted the last time an agent ran an `implement` pass, so `verify` can
//! detect drift (spec edited without regenerating, or generated files
//! touched by hand after the fact) without re-running the agent.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::error::{ProveSpecError, Result};
use crate::spec::Spec;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Lockfile {
    pub spec_id: String,
    pub spec_content_hash: String,
    pub prompt_template_version: String,
    #[serde(default)]
    pub model: Option<String>,
    pub generated_at: String,
    /// generated file path (relative to repo root) -> sha256 of its contents
    pub generated_files: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DriftReport {
    pub spec_changed: bool,
    pub changed_files: Vec<PathBuf>,
    pub missing_files: Vec<PathBuf>,
}

impl DriftReport {
    pub fn is_clean(&self) -> bool {
        !self.spec_changed && self.changed_files.is_empty() && self.missing_files.is_empty()
    }
}

impl Lockfile {
    pub fn new(
        spec: &Spec,
        prompt_template_version: impl Into<String>,
        model: Option<String>,
        generated_at: impl Into<String>,
        repo_root: &Path,
        generated_files: &[PathBuf],
    ) -> std::io::Result<Lockfile> {
        let mut files = BTreeMap::new();
        for path in generated_files {
            let hash = hash_file(path)?;
            let rel = path.strip_prefix(repo_root).unwrap_or(path);
            files.insert(rel.to_string_lossy().to_string(), hash);
        }
        Ok(Lockfile {
            spec_id: spec.id.clone(),
            spec_content_hash: spec.content_hash(),
            prompt_template_version: prompt_template_version.into(),
            model,
            generated_at: generated_at.into(),
            generated_files: files,
        })
    }

    pub fn load(path: &Path) -> Result<Lockfile> {
        let raw = std::fs::read_to_string(path).map_err(|e| ProveSpecError::Io {
            path: path.to_path_buf(),
            source: e,
        })?;
        serde_json::from_str(&raw).map_err(|e| ProveSpecError::LockfileParse {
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
        let json = serde_json::to_string_pretty(self).expect("Lockfile always serializes");
        std::fs::write(path, json).map_err(|e| ProveSpecError::Io {
            path: path.to_path_buf(),
            source: e,
        })
    }

    /// Compares the lockfile against the current spec and current file
    /// contents on disk to detect drift.
    pub fn check_drift(&self, spec: &Spec, repo_root: &Path) -> DriftReport {
        let spec_changed = self.spec_content_hash != spec.content_hash();
        let mut changed_files = Vec::new();
        let mut missing_files = Vec::new();

        for (rel_path, recorded_hash) in &self.generated_files {
            let full_path = repo_root.join(rel_path);
            match hash_file(&full_path) {
                Ok(current_hash) => {
                    if &current_hash != recorded_hash {
                        changed_files.push(full_path);
                    }
                }
                Err(_) => missing_files.push(full_path),
            }
        }

        DriftReport {
            spec_changed,
            changed_files,
            missing_files,
        }
    }
}

pub fn hash_file(path: &Path) -> std::io::Result<String> {
    let bytes = std::fs::read(path)?;
    let mut hasher = Sha256::new();
    hasher.update(&bytes);
    Ok(format!("{:x}", hasher.finalize()))
}

/// A single hash over a whole set of files — sorted (relative path, content
/// hash) pairs hashed together, so it changes if any file's content changes
/// OR the file set itself changes (a file added or removed). Used by
/// `review::ReviewRecord` to fingerprint "the code this spec covers, at the
/// moment it was reviewed."
pub fn combined_hash(repo_root: &Path, files: &[PathBuf]) -> std::io::Result<String> {
    let mut entries = Vec::with_capacity(files.len());
    for path in files {
        let hash = hash_file(path)?;
        let rel = path
            .strip_prefix(repo_root)
            .unwrap_or(path)
            .to_string_lossy()
            .to_string();
        entries.push((rel, hash));
    }
    entries.sort();

    let mut hasher = Sha256::new();
    for (rel, hash) in &entries {
        hasher.update(rel.as_bytes());
        hasher.update(b"\0");
        hasher.update(hash.as_bytes());
        hasher.update(b"\n");
    }
    Ok(format!("{:x}", hasher.finalize()))
}

pub fn default_lockfile_path(spec_dir: &Path) -> PathBuf {
    spec_dir.join("spec.lock")
}
