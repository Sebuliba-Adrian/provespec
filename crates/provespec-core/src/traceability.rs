//! Traceability scanning: find `@spec:REQ-NNN` markers anywhere in a target
//! repo's source (comments, docstrings — any plain text) so coverage can be
//! computed without needing a language-specific parser for every ecosystem
//! a spec might be implemented in.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use regex::Regex;
use serde::{Deserialize, Serialize};
use walkdir::WalkDir;

const DEFAULT_IGNORE_DIRS: &[&str] = &[
    ".git",
    ".github",
    ".provespec",
    "node_modules",
    "target",
    "dist",
    "build",
    ".venv",
    "venv",
    "vendor",
    "specs",
    "docs",
    "eval",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Marker {
    pub requirement_id: String,
    pub file: PathBuf,
    pub line: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TraceabilityMatrix {
    /// requirement id -> files/lines that reference it
    pub covered: BTreeMap<String, Vec<Marker>>,
    /// requirement ids from the spec with no marker anywhere in the scan
    pub uncovered: BTreeSet<String>,
}

impl TraceabilityMatrix {
    pub fn coverage_ratio(&self, total_requirements: usize) -> f64 {
        if total_requirements == 0 {
            return 1.0;
        }
        let covered = total_requirements - self.uncovered.len();
        covered as f64 / total_requirements as f64
    }
}

/// Every distinct file referenced by any marker in the matrix — "the code
/// this spec covers." Shared by `lock update`'s `--file` fallback,
/// `review record`'s source_hash, and `verify`'s review-freshness check, so
/// all three agree on the same file set instead of resolving it separately.
pub fn covered_files(matrix: &TraceabilityMatrix) -> Vec<PathBuf> {
    matrix
        .covered
        .values()
        .flatten()
        .map(|m| m.file.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

/// Scans `root` for `@spec:REQ-NNN` markers and cross-references them
/// against `requirement_ids` from the spec under verification.
pub fn scan(
    root: &Path,
    requirement_ids: &BTreeSet<String>,
) -> std::io::Result<TraceabilityMatrix> {
    let marker_re = Regex::new(r"@spec:(REQ-[0-9]{3,})").expect("valid regex");
    let mut covered: BTreeMap<String, Vec<Marker>> = BTreeMap::new();

    for entry in WalkDir::new(root)
        .into_iter()
        .filter_entry(|e| !is_ignored(e.path()))
    {
        let entry = entry.map_err(|e| {
            e.into_io_error()
                .unwrap_or_else(|| std::io::Error::other("walkdir error"))
        })?;
        if !entry.file_type().is_file() {
            continue;
        }
        let Ok(content) = std::fs::read_to_string(entry.path()) else {
            continue; // binary or unreadable file; skip rather than fail the whole scan
        };
        for (idx, line) in content.lines().enumerate() {
            for caps in marker_re.captures_iter(line) {
                let req_id = caps[1].to_string();
                if !requirement_ids.contains(&req_id) {
                    continue;
                }
                covered.entry(req_id.clone()).or_default().push(Marker {
                    requirement_id: req_id,
                    file: entry.path().to_path_buf(),
                    line: idx + 1,
                });
            }
        }
    }

    let uncovered = requirement_ids
        .iter()
        .filter(|id| !covered.contains_key(*id))
        .cloned()
        .collect();

    Ok(TraceabilityMatrix { covered, uncovered })
}

fn is_ignored(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .map(|n| DEFAULT_IGNORE_DIRS.contains(&n))
        .unwrap_or(false)
}
