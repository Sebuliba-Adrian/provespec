//! JUnit XML parsing: gives `verify` a real per-requirement test result
//! instead of one coarse whole-suite pass/fail. JUnit XML was picked
//! because virtually every mainstream test framework can emit it (pytest
//! `--junitxml`, `jest-junit`, `karma-junit-reporter`, Maven Surefire /
//! Gradle test reports, `cargo-nextest`, ...), so this one parser covers
//! any target language without a per-framework integration.
//!
//! Matching a requirement to test cases is convention-based: a test's
//! `name` or `classname` should contain its requirement id
//! (e.g. `test_REQ_001_exports_csv`). There's no way to enforce that
//! convention mechanically — it's documented in `skills/provespec-workflow/SKILL.md`.

use std::path::Path;

use crate::error::{ProveSpecError, Result};

#[derive(Debug, Clone)]
pub struct JUnitCase {
    pub name: String,
    pub classname: String,
    /// `None` means skipped — no evidence either way, distinct from a
    /// definitive pass or fail.
    pub passed: Option<bool>,
}

pub fn parse(path: &Path) -> Result<Vec<JUnitCase>> {
    let raw = std::fs::read_to_string(path).map_err(|e| ProveSpecError::Io {
        path: path.to_path_buf(),
        source: e,
    })?;
    let doc = roxmltree::Document::parse(&raw).map_err(|e| {
        ProveSpecError::Other(anyhow::anyhow!(
            "failed to parse JUnit XML at {}: {e}",
            path.display()
        ))
    })?;

    let mut cases = Vec::new();
    for node in doc.descendants().filter(|n| n.has_tag_name("testcase")) {
        let name = node.attribute("name").unwrap_or_default().to_string();
        let classname = node.attribute("classname").unwrap_or_default().to_string();
        let has_failure_or_error = node
            .children()
            .any(|c| c.has_tag_name("failure") || c.has_tag_name("error"));
        let has_skipped = node.children().any(|c| c.has_tag_name("skipped"));
        let passed = if has_skipped {
            None
        } else {
            Some(!has_failure_or_error)
        };
        cases.push(JUnitCase {
            name,
            classname,
            passed,
        });
    }
    Ok(cases)
}

/// `None` if no test case's name/classname references `req_id` (or every
/// matching case was skipped) — the caller should fall through to another
/// verification source. `Some(true)` only if every matching, non-skipped
/// case passed.
///
/// Matching is case-insensitive and hyphen/underscore-insensitive, since
/// requirement ids are written `REQ-001` but most languages don't allow
/// hyphens in test/function identifiers — real test names will say
/// `REQ_001` or `req_001` instead.
pub fn verdict_for_requirement(cases: &[JUnitCase], req_id: &str) -> Option<bool> {
    let normalized_req = normalize(req_id);
    let matched: Vec<&JUnitCase> = cases
        .iter()
        .filter(|c| {
            normalize(&c.name).contains(&normalized_req)
                || normalize(&c.classname).contains(&normalized_req)
        })
        .filter(|c| c.passed.is_some())
        .collect();
    if matched.is_empty() {
        return None;
    }
    Some(matched.iter().all(|c| c.passed == Some(true)))
}

fn normalize(s: &str) -> String {
    s.to_ascii_lowercase().replace('-', "_")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tempfile::NamedTempFile;

    const FIXTURE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<testsuites>
  <testsuite name="export tests">
    <testcase name="test_REQ_001_exports_csv" classname="tests.test_export"></testcase>
    <testcase name="test_REQ_002_success_toast" classname="tests.test_export">
      <failure message="assertion failed">expected toast, got nothing</failure>
    </testcase>
    <testcase name="test_REQ_003_skipped_thing" classname="tests.test_export">
      <skipped/>
    </testcase>
    <testcase name="test_unrelated" classname="tests.test_other"></testcase>
  </testsuite>
</testsuites>
"#;

    fn fixture_path() -> NamedTempFile {
        let mut f = NamedTempFile::new().unwrap();
        f.write_all(FIXTURE.as_bytes()).unwrap();
        f
    }

    #[test]
    fn parses_cases_with_pass_fail_skip() {
        let f = fixture_path();
        let cases = parse(f.path()).unwrap();
        assert_eq!(cases.len(), 4);
        assert_eq!(cases[0].passed, Some(true));
        assert_eq!(cases[1].passed, Some(false));
        assert_eq!(cases[2].passed, None);
    }

    #[test]
    fn matches_requirement_by_id_ignoring_hyphen_vs_underscore() {
        let f = fixture_path();
        let cases = parse(f.path()).unwrap();
        // Requirement ids are written "REQ-001"; test names can't contain
        // hyphens, so they say "REQ_001" instead — matching must bridge that.
        assert_eq!(verdict_for_requirement(&cases, "REQ-001"), Some(true));
        assert_eq!(verdict_for_requirement(&cases, "REQ-002"), Some(false));
    }

    #[test]
    fn skipped_only_match_yields_no_verdict() {
        let f = fixture_path();
        let cases = parse(f.path()).unwrap();
        assert_eq!(verdict_for_requirement(&cases, "REQ-003"), None);
    }

    #[test]
    fn no_match_yields_none() {
        let f = fixture_path();
        let cases = parse(f.path()).unwrap();
        assert_eq!(verdict_for_requirement(&cases, "REQ-999"), None);
    }
}
