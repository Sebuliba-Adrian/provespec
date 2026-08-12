//! Spec parsing and validation.
//!
//! A spec is authored as `specs/<slug>/spec.md`: a YAML frontmatter block
//! (delimited by `---` lines) holding every structured field, followed by
//! free-form Markdown prose. Only the frontmatter is parsed into data — the
//! prose body is never structurally interpreted, so parsing stays fully
//! deterministic instead of relying on heuristics over Markdown headings.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use jsonschema::JSONSchema;
use serde::{Deserialize, Serialize};

use crate::error::{ProveSpecError, Result};

pub const SCHEMA_JSON: &str = include_str!("../../../schema/spec-v1.schema.json");

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Draft,
    Approved,
    Implemented,
    Verified,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Priority {
    Must,
    Should,
    Could,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum VerificationMode {
    /// Only real test evidence (JUnit result or the legacy test-marker
    /// heuristic) can resolve this criterion — a judge verdict is rejected.
    #[default]
    Test,
    /// Explicitly opted out of test-only resolution: a judge verdict is
    /// accepted when no test evidence exists. For criteria that genuinely
    /// aren't mechanically testable (subjective UX, "feels intuitive", ...).
    Judge,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AcceptanceCriterion {
    pub given: String,
    pub when: String,
    pub then: String,
    #[serde(default)]
    pub verification: VerificationMode,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Requirement {
    pub id: String,
    pub description: String,
    pub priority: Priority,
    pub acceptance_criteria: Vec<AcceptanceCriterion>,
    #[serde(default)]
    pub depends_on: Vec<String>,
    #[serde(default)]
    pub design_refs: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ConstraintCategory {
    Performance,
    Security,
    Compliance,
    Other,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Constraint {
    pub id: String,
    pub description: String,
    pub category: ConstraintCategory,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Example {
    pub id: String,
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DesignElement {
    pub id: String,
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DesignDecision {
    pub id: String,
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rationale: Option<String>,
    #[serde(default)]
    pub alternatives_considered: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SystemDesign {
    #[serde(default)]
    pub components: Vec<DesignElement>,
    #[serde(default)]
    pub data_model: Vec<DesignElement>,
    #[serde(default)]
    pub interfaces: Vec<DesignElement>,
    #[serde(default)]
    pub decisions: Vec<DesignDecision>,
}

impl SystemDesign {
    /// All ids a requirement's `design_refs` may point at.
    pub fn all_ids(&self) -> HashSet<&str> {
        self.components
            .iter()
            .map(|e| e.id.as_str())
            .chain(self.data_model.iter().map(|e| e.id.as_str()))
            .chain(self.interfaces.iter().map(|e| e.id.as_str()))
            .chain(self.decisions.iter().map(|e| e.id.as_str()))
            .collect()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Spec {
    pub id: String,
    pub title: String,
    pub version: String,
    pub status: Status,
    pub requirements: Vec<Requirement>,
    #[serde(default)]
    pub constraints: Vec<Constraint>,
    #[serde(default)]
    pub examples: Vec<Example>,
    #[serde(default)]
    pub out_of_scope: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system_design: Option<SystemDesign>,

    /// Free-form Markdown prose found after the frontmatter block. Not
    /// schema-validated; kept only so tooling can round-trip the file.
    #[serde(skip)]
    pub body: String,
}

impl Spec {
    /// Parse a `spec.md` file: split frontmatter from body, deserialize the
    /// frontmatter as YAML, then run schema + semantic validation.
    pub fn load(path: &Path) -> Result<Spec> {
        let raw = std::fs::read_to_string(path).map_err(|e| ProveSpecError::Io {
            path: path.to_path_buf(),
            source: e,
        })?;
        let spec = Spec::parse(&raw, path)?;
        let is_standard_layout = path
            .parent()
            .and_then(Path::parent)
            .and_then(Path::file_name)
            .is_some_and(|name| name == "specs");
        if is_standard_layout {
            let directory = path
                .parent()
                .and_then(Path::file_name)
                .and_then(|name| name.to_str());
            if directory != Some(spec.id.as_str()) {
                return Err(ProveSpecError::Other(anyhow::anyhow!(
                    "spec id '{}' must match its directory name '{}'",
                    spec.id,
                    directory.unwrap_or_default()
                )));
            }
        }
        Ok(spec)
    }

    pub fn parse(raw: &str, path: &Path) -> Result<Spec> {
        let (frontmatter, body) =
            split_frontmatter(raw).ok_or_else(|| ProveSpecError::MissingFrontmatter {
                path: path.to_path_buf(),
            })?;

        let mut spec: Spec =
            serde_yaml::from_str(frontmatter).map_err(|e| ProveSpecError::FrontmatterParse {
                path: path.to_path_buf(),
                source: e,
            })?;
        spec.body = body.to_string();

        spec.validate_schema()?;
        spec.validate_semantics()?;
        Ok(spec)
    }

    /// Canonical JSON form used for schema validation and by any external
    /// (non-Rust) tooling that wants to consume a compiled spec.
    pub fn to_canonical_json(&self) -> serde_json::Value {
        serde_json::to_value(self).expect("Spec always serializes")
    }

    fn validate_schema(&self) -> Result<()> {
        let schema: serde_json::Value =
            serde_json::from_str(SCHEMA_JSON).expect("embedded schema is valid JSON");
        let compiled = JSONSchema::compile(&schema).expect("embedded schema is valid JSON Schema");

        let instance = self.to_canonical_json();
        if let Err(errors) = compiled.validate(&instance) {
            let joined = errors
                .map(|e| format!("- {} (at {})", e, e.instance_path))
                .collect::<Vec<_>>()
                .join("\n");
            return Err(ProveSpecError::SchemaValidation {
                id: self.id.clone(),
                errors: joined,
            });
        }
        Ok(())
    }

    /// Checks beyond what JSON Schema can express: unique requirement IDs,
    /// dependencies that resolve to requirements that actually exist, and
    /// design_refs that resolve to real system_design elements.
    fn validate_semantics(&self) -> Result<()> {
        let mut seen: HashSet<&str> = HashSet::new();
        for req in &self.requirements {
            if !seen.insert(req.id.as_str()) {
                return Err(ProveSpecError::DuplicateRequirementId {
                    spec_id: self.id.clone(),
                    id: req.id.clone(),
                });
            }
        }

        fn ensure_unique<'a>(kind: &str, ids: impl Iterator<Item = &'a str>) -> Result<()> {
            let mut seen = HashSet::new();
            for id in ids {
                if !seen.insert(id) {
                    return Err(ProveSpecError::Other(anyhow::anyhow!(
                        "duplicate {kind} id {id}"
                    )));
                }
            }
            Ok(())
        }
        ensure_unique(
            "constraint",
            self.constraints.iter().map(|item| item.id.as_str()),
        )?;
        ensure_unique("example", self.examples.iter().map(|item| item.id.as_str()))?;
        if let Some(design) = &self.system_design {
            ensure_unique(
                "system_design",
                design
                    .components
                    .iter()
                    .map(|item| item.id.as_str())
                    .chain(design.data_model.iter().map(|item| item.id.as_str()))
                    .chain(design.interfaces.iter().map(|item| item.id.as_str()))
                    .chain(design.decisions.iter().map(|item| item.id.as_str())),
            )?;
        }
        for req in &self.requirements {
            for dep in &req.depends_on {
                if !seen.contains(dep.as_str()) {
                    return Err(ProveSpecError::UnknownDependency {
                        spec_id: self.id.clone(),
                        req_id: req.id.clone(),
                        dep_id: dep.clone(),
                    });
                }
            }
        }

        let design_ids = self
            .system_design
            .as_ref()
            .map(SystemDesign::all_ids)
            .unwrap_or_default();
        for req in &self.requirements {
            for design_ref in &req.design_refs {
                if !design_ids.contains(design_ref.as_str()) {
                    return Err(ProveSpecError::UnknownDesignRef {
                        spec_id: self.id.clone(),
                        req_id: req.id.clone(),
                        design_ref: design_ref.clone(),
                    });
                }
            }
        }

        fn visit<'a>(
            id: &'a str,
            requirements: &HashMap<&'a str, &'a Requirement>,
            visiting: &mut HashSet<&'a str>,
            visited: &mut HashSet<&'a str>,
        ) -> Result<()> {
            if visited.contains(id) {
                return Ok(());
            }
            if !visiting.insert(id) {
                return Err(ProveSpecError::Other(anyhow::anyhow!(
                    "requirement dependency cycle includes {id}"
                )));
            }
            if let Some(requirement) = requirements.get(id) {
                for dependency in &requirement.depends_on {
                    visit(dependency, requirements, visiting, visited)?;
                }
            }
            visiting.remove(id);
            visited.insert(id);
            Ok(())
        }
        let requirements = self
            .requirements
            .iter()
            .map(|requirement| (requirement.id.as_str(), requirement))
            .collect::<HashMap<_, _>>();
        let mut visiting = HashSet::new();
        let mut visited = HashSet::new();
        for id in requirements.keys() {
            visit(id, &requirements, &mut visiting, &mut visited)?;
        }

        Ok(())
    }

    /// sha256 of the canonical JSON, used by the lockfile to detect when a
    /// spec has changed since the last generation pass.
    pub fn content_hash(&self) -> String {
        use sha2::{Digest, Sha256};
        let canonical = serde_json::to_string(&self.to_canonical_json()).expect("serializes");
        let mut hasher = Sha256::new();
        hasher.update(canonical.as_bytes());
        format!("{:x}", hasher.finalize())
    }

    pub fn requirement_ids(&self) -> HashSet<String> {
        self.requirements.iter().map(|r| r.id.clone()).collect()
    }

    pub fn requirements_by_id(&self) -> HashMap<String, &Requirement> {
        self.requirements
            .iter()
            .map(|r| (r.id.clone(), r))
            .collect()
    }

    pub fn requirement(&self, req_id: &str) -> Option<&Requirement> {
        self.requirements.iter().find(|r| r.id == req_id)
    }

    pub fn criterion(&self, req_id: &str, criterion_index: usize) -> Option<&AcceptanceCriterion> {
        self.requirement(req_id)?
            .acceptance_criteria
            .get(criterion_index)
    }
}

/// Splits a `---\n<yaml>\n---\n<body>` document. Returns `None` if the file
/// doesn't open with a frontmatter delimiter.
fn split_frontmatter(raw: &str) -> Option<(&str, &str)> {
    let raw = raw.strip_prefix('\u{feff}').unwrap_or(raw); // tolerate BOM
    let rest = raw.strip_prefix("---")?;
    let rest = rest
        .strip_prefix('\n')
        .or_else(|| rest.strip_prefix("\r\n"))?;
    let end = rest.find("\n---")?;
    let frontmatter = &rest[..end];
    let after = &rest[end + 4..];
    let body = after
        .strip_prefix('\n')
        .or_else(|| after.strip_prefix("\r\n"))
        .unwrap_or(after);
    Some((frontmatter, body))
}

/// Locates `specs/<slug>/spec.md` relative to a repo root, given either a
/// bare slug or a direct path to the file.
pub fn resolve_spec_path(repo_root: &Path, spec: &str) -> PathBuf {
    let candidate = Path::new(spec);
    if candidate.is_file() {
        return candidate.to_path_buf();
    }
    repo_root.join("specs").join(spec).join("spec.md")
}

#[cfg(test)]
mod tests {
    use super::*;

    const VALID: &str = r#"---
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
        when: The user requests CSV export.
        then: A CSV file with one row per widget is produced.
  - id: REQ-002
    description: Depends on REQ-001.
    priority: should
    acceptance_criteria:
      - given: REQ-001 is implemented.
        when: The export completes.
        then: A success toast is shown.
    depends_on: [REQ-001]
---

## Context

Some prose that should not be parsed.
"#;

    #[test]
    fn parses_valid_spec() {
        let spec = Spec::parse(VALID, Path::new("spec.md")).expect("should parse");
        assert_eq!(spec.id, "widget-export");
        assert_eq!(spec.requirements.len(), 2);
        assert!(spec.body.contains("Some prose"));
    }

    #[test]
    fn rejects_missing_frontmatter() {
        let err = Spec::parse("# just markdown, no frontmatter", Path::new("spec.md")).unwrap_err();
        assert!(matches!(err, ProveSpecError::MissingFrontmatter { .. }));
    }

    #[test]
    fn rejects_duplicate_requirement_ids() {
        let dup = VALID.replace("REQ-002", "REQ-001");
        let err = Spec::parse(&dup, Path::new("spec.md")).unwrap_err();
        assert!(matches!(err, ProveSpecError::DuplicateRequirementId { .. }));
    }

    #[test]
    fn rejects_unknown_dependency() {
        let bad = VALID.replace("depends_on: [REQ-001]", "depends_on: [REQ-999]");
        let err = Spec::parse(&bad, Path::new("spec.md")).unwrap_err();
        assert!(matches!(err, ProveSpecError::UnknownDependency { .. }));
    }

    #[test]
    fn rejects_schema_violation_bad_id_pattern() {
        // Valid YAML/types, but violates the schema's slug pattern for `id` —
        // exercises the JSON Schema check, distinct from serde's own
        // required-field/type checking.
        let bad = VALID.replace("id: widget-export", "id: Widget_Export");
        let err = Spec::parse(&bad, Path::new("spec.md")).unwrap_err();
        assert!(matches!(err, ProveSpecError::SchemaValidation { .. }));
    }

    #[test]
    fn rejects_missing_required_field() {
        // Missing `priority` fails at the serde_yaml layer since it's a
        // non-Option field — required-ness is enforced by the Rust type,
        // not deferred to JSON Schema.
        let bad = VALID.replace("    priority: must\n", "");
        let err = Spec::parse(&bad, Path::new("spec.md")).unwrap_err();
        assert!(matches!(err, ProveSpecError::FrontmatterParse { .. }));
    }

    #[test]
    fn content_hash_changes_when_spec_changes() {
        let spec_a = Spec::parse(VALID, Path::new("spec.md")).unwrap();
        let modified = VALID.replace("0.1.0", "0.2.0");
        let spec_b = Spec::parse(&modified, Path::new("spec.md")).unwrap();
        assert_ne!(spec_a.content_hash(), spec_b.content_hash());
    }

    #[test]
    fn verification_defaults_to_test() {
        let spec = Spec::parse(VALID, Path::new("spec.md")).unwrap();
        assert_eq!(
            spec.criterion("REQ-001", 0).unwrap().verification,
            VerificationMode::Test
        );
    }

    #[test]
    fn verification_judge_parses() {
        let with_judge = VALID.replacen(
            "then: A CSV file with one row per widget is produced.",
            "then: A CSV file with one row per widget is produced.\n        verification: judge",
            1,
        );
        let spec = Spec::parse(&with_judge, Path::new("spec.md")).unwrap();
        assert_eq!(
            spec.criterion("REQ-001", 0).unwrap().verification,
            VerificationMode::Judge
        );
    }

    const WITH_DESIGN: &str = r#"---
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
        when: The user requests CSV export.
        then: A CSV file with one row per widget is produced.
    design_refs: [COMP-export-service]
system_design:
  components:
    - id: COMP-export-service
      description: Handles CSV serialization of widget lists.
---
"#;

    #[test]
    fn design_refs_resolve_against_system_design() {
        let spec = Spec::parse(WITH_DESIGN, Path::new("spec.md")).expect("should parse");
        assert_eq!(
            spec.requirement("REQ-001").unwrap().design_refs,
            vec!["COMP-export-service"]
        );
    }

    #[test]
    fn rejects_unknown_design_ref() {
        let bad = WITH_DESIGN.replace(
            "COMP-export-service]\nsystem_design:",
            "COMP-nonexistent]\nsystem_design:",
        );
        let err = Spec::parse(&bad, Path::new("spec.md")).unwrap_err();
        assert!(matches!(err, ProveSpecError::UnknownDesignRef { .. }));
    }

    #[test]
    fn rejects_design_ref_with_no_system_design_at_all() {
        let bad = VALID.replace(
            "  - id: REQ-002",
            "    design_refs: [COMP-nonexistent]\n  - id: REQ-002",
        );
        let err = Spec::parse(&bad, Path::new("spec.md")).unwrap_err();
        assert!(matches!(err, ProveSpecError::UnknownDesignRef { .. }));
    }
}
