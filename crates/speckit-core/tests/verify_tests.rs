use std::fs;
use std::path::Path;

use provespec_core::config::Config;
use provespec_core::judge::{Verdict, VerdictStore};
use provespec_core::spec::Spec;
use provespec_core::verify::{self, VerifiedBy};
use tempfile::tempdir;

const SPEC: &str = r#"---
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
  - id: REQ-002
    description: Notify the user on failure.
    priority: should
    acceptance_criteria:
      - given: The export fails.
        when: The failure is surfaced.
        then: An error message is shown.
  - id: REQ-003
    description: The export feels fast.
    priority: could
    acceptance_criteria:
      - given: A large widget list.
        when: Export is requested.
        then: It completes without noticeable lag.
        verification: judge
      - given: The export finishes.
        when: The user is not looking.
        then: Nothing needs judging here, this one has no evidence at all.
        verification: judge
---
"#;

fn junit_fixture(dir: &Path) {
    fs::write(
        dir.join("junit.xml"),
        r#"<?xml version="1.0"?>
<testsuites>
  <testsuite name="export">
    <testcase name="test_REQ_001_exports_csv" classname="tests"></testcase>
    <testcase name="test_REQ_002_error_message" classname="tests">
      <failure message="boom">nope</failure>
    </testcase>
  </testsuite>
</testsuites>
"#,
    )
    .unwrap();
}

fn config_with_junit() -> Config {
    Config {
        test_command: None,
        scan_root: ".".to_string(),
        junit_report_path: Some("junit.xml".to_string()),
    }
}

#[test]
fn junit_evidence_resolves_test_mode_criteria() {
    let dir = tempdir().unwrap();
    junit_fixture(dir.path());
    let spec = Spec::parse(SPEC, Path::new("spec.md")).unwrap();
    let config = config_with_junit();
    let verdicts = VerdictStore::default();

    let report = verify::run(&spec, dir.path(), &config, None, &verdicts).unwrap();

    let req1 = report.criteria.iter().find(|c| c.requirement_id == "REQ-001").unwrap();
    assert!(matches!(req1.verified_by, Some(VerifiedBy::Test { passed: true })));

    let req2 = report.criteria.iter().find(|c| c.requirement_id == "REQ-002").unwrap();
    assert!(matches!(req2.verified_by, Some(VerifiedBy::Test { passed: false })));

    assert!(report.needs_test.is_empty());
}

#[test]
fn judge_verdicts_resolve_judge_mode_criteria_when_no_junit_match() {
    let dir = tempdir().unwrap();
    junit_fixture(dir.path()); // has no REQ-003 cases, so falls through to judge
    let spec = Spec::parse(SPEC, Path::new("spec.md")).unwrap();
    let config = config_with_junit();

    let mut verdicts = VerdictStore::default();
    verdicts
        .submit(&spec, "REQ-003", 0, Verdict::Pass, "measured, fine".into(), "2026-01-01T00:00:00Z".into())
        .unwrap();
    verdicts
        .submit(&spec, "REQ-003", 1, Verdict::Uncertain, "can't tell".into(), "2026-01-01T00:00:00Z".into())
        .unwrap();

    let report = verify::run(&spec, dir.path(), &config, None, &verdicts).unwrap();

    let c0 = report
        .criteria
        .iter()
        .find(|c| c.requirement_id == "REQ-003" && c.criterion_index == 0)
        .unwrap();
    assert!(matches!(&c0.verified_by, Some(VerifiedBy::Judge { verdict: Verdict::Pass, .. })));
    assert_eq!(c0.score(), 1.0);

    let c1 = report
        .criteria
        .iter()
        .find(|c| c.requirement_id == "REQ-003" && c.criterion_index == 1)
        .unwrap();
    assert!(matches!(&c1.verified_by, Some(VerifiedBy::Judge { verdict: Verdict::Uncertain, .. })));
    assert_eq!(c1.score(), 0.0);

    assert!(report.needs_judge.is_empty());
}

#[test]
fn ungraded_criteria_are_reported_separately_by_mode() {
    let dir = tempdir().unwrap();
    // no junit file at all, no config
    let spec = Spec::parse(SPEC, Path::new("spec.md")).unwrap();
    let config = Config::default();
    let verdicts = VerdictStore::default();

    let report = verify::run(&spec, dir.path(), &config, None, &verdicts).unwrap();

    // REQ-001 and REQ-002 are `test` mode with no evidence at all -> needs_test
    assert!(report.needs_test.iter().any(|c| c.requirement_id == "REQ-001"));
    assert!(report.needs_test.iter().any(|c| c.requirement_id == "REQ-002"));
    // REQ-003's two `judge` mode criteria have no verdict -> needs_judge
    assert_eq!(report.needs_judge.iter().filter(|c| c.requirement_id == "REQ-003").count(), 2);

    // every criterion in this report is ungraded, so verification_ratio is 0
    assert_eq!(report.verification_ratio, 0.0);
}

#[test]
fn design_coverage_only_counted_when_system_design_present() {
    let dir = tempdir().unwrap();
    let spec = Spec::parse(SPEC, Path::new("spec.md")).unwrap();
    let config = Config::default();
    let verdicts = VerdictStore::default();

    let report = verify::run(&spec, dir.path(), &config, None, &verdicts).unwrap();
    assert!(report.design_coverage_ratio.is_none());
    assert_eq!(report.score_breakdown.design_coverage_weight, 0.0);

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
        when: CSV export is requested.
        then: A CSV file with one row per widget is produced.
    design_refs: [COMP-export]
system_design:
  components:
    - id: COMP-export
      description: Handles CSV serialization.
---
"#;
    let spec2 = Spec::parse(WITH_DESIGN, Path::new("spec.md")).unwrap();
    let report2 = verify::run(&spec2, dir.path(), &config, None, &verdicts).unwrap();
    assert_eq!(report2.design_coverage_ratio, Some(1.0));
    assert!(report2.score_breakdown.design_coverage_weight > 0.0);
}
