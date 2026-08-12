use std::fs;
use std::path::Path;

use provespec_core::config::{Config, JudgeConsensusConfig};
use provespec_core::judge::{Resolution, Verdict, VerdictStore};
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
        junit_report_path: Some("junit.xml".to_string()),
        ..Config::default()
    }
}

/// A single submission resolves a criterion — isolates "does a judge verdict
/// propagate into VerifiedBy::Judge correctly" from the N-of-M counting
/// logic itself, which has its own dedicated coverage in `judge.rs` and in
/// `judge_consensus_requires_multiple_agreeing_submissions` below.
fn config_with_junit_and_single_shot_judge() -> Config {
    Config {
        judge_consensus: JudgeConsensusConfig { required: 1, of: 1 },
        ..config_with_junit()
    }
}

#[test]
fn junit_evidence_resolves_test_mode_criteria() {
    let dir = tempdir().unwrap();
    junit_fixture(dir.path());
    let spec = Spec::parse(SPEC, Path::new("spec.md")).unwrap();
    let config = config_with_junit();
    let verdicts = VerdictStore::default();

    let report = verify::run(&spec, dir.path(), &config, None, &verdicts, None).unwrap();

    let req1 = report
        .criteria
        .iter()
        .find(|c| c.requirement_id == "REQ-001")
        .unwrap();
    assert!(matches!(
        req1.verified_by,
        Some(VerifiedBy::Test { passed: true })
    ));

    let req2 = report
        .criteria
        .iter()
        .find(|c| c.requirement_id == "REQ-002")
        .unwrap();
    assert!(matches!(
        req2.verified_by,
        Some(VerifiedBy::Test { passed: false })
    ));

    assert!(report.needs_test.is_empty());
}

#[test]
fn stale_junit_cannot_survive_a_failing_test_run() {
    let dir = tempdir().unwrap();
    junit_fixture(dir.path());
    let spec = Spec::parse(SPEC, Path::new("spec.md")).unwrap();
    let config = Config {
        test_command: Some("false".to_string()),
        ..config_with_junit()
    };
    let error = verify::run(
        &spec,
        dir.path(),
        &config,
        None,
        &VerdictStore::default(),
        None,
    )
    .unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::NotFound);
    assert!(!dir.path().join("junit.xml").exists());
}

#[test]
fn malformed_configured_junit_is_a_verification_error() {
    let dir = tempdir().unwrap();
    let spec = Spec::parse(SPEC, Path::new("spec.md")).unwrap();
    let config = Config {
        test_command: Some("printf broken > junit.xml".to_string()),
        ..config_with_junit()
    };
    let error = verify::run(
        &spec,
        dir.path(),
        &config,
        None,
        &VerdictStore::default(),
        None,
    )
    .unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
}

#[test]
fn judge_verdicts_resolve_judge_mode_criteria_when_no_junit_match() {
    let dir = tempdir().unwrap();
    junit_fixture(dir.path()); // has no REQ-003 cases, so falls through to judge
    let spec = Spec::parse(SPEC, Path::new("spec.md")).unwrap();
    let config = config_with_junit_and_single_shot_judge();

    let mut verdicts = VerdictStore::default();
    verdicts
        .submit(
            &spec,
            "REQ-003",
            0,
            "judge-1".into(),
            Verdict::Pass,
            "measured, fine".into(),
            "2026-01-01T00:00:00Z".into(),
        )
        .unwrap();
    verdicts
        .submit(
            &spec,
            "REQ-003",
            1,
            "judge-1".into(),
            Verdict::Uncertain,
            "can't tell".into(),
            "2026-01-01T00:00:00Z".into(),
        )
        .unwrap();

    let report = verify::run(&spec, dir.path(), &config, None, &verdicts, None).unwrap();

    let c0 = report
        .criteria
        .iter()
        .find(|c| c.requirement_id == "REQ-003" && c.criterion_index == 0)
        .unwrap();
    assert!(matches!(
        &c0.verified_by,
        Some(VerifiedBy::Judge {
            resolution: Resolution::Pass,
            ..
        })
    ));
    assert_eq!(c0.score(), 1.0);

    let c1 = report
        .criteria
        .iter()
        .find(|c| c.requirement_id == "REQ-003" && c.criterion_index == 1)
        .unwrap();
    // single-shot config (required=1, of=1): one Uncertain vote alone can't
    // reach a Pass or Fail majority, so it escalates rather than failing.
    assert!(matches!(
        &c1.verified_by,
        Some(VerifiedBy::Judge {
            resolution: Resolution::Escalate,
            ..
        })
    ));
    assert_eq!(c1.score(), 0.0);
    assert!(report
        .needs_human_decision
        .iter()
        .any(|c| c.requirement_id == "REQ-003" && c.criterion_index == 1));

    assert!(report.needs_judge.is_empty());
}

#[test]
fn judge_consensus_requires_multiple_agreeing_submissions() {
    let dir = tempdir().unwrap();
    let spec = Spec::parse(SPEC, Path::new("spec.md")).unwrap();
    let config = Config::default(); // default judge_consensus: 2-of-3
    let mut verdicts = VerdictStore::default();

    // 1 of 3: not enough yet
    verdicts
        .submit(
            &spec,
            "REQ-003",
            0,
            "judge-1".into(),
            Verdict::Pass,
            "x".into(),
            "now".into(),
        )
        .unwrap();
    let report = verify::run(&spec, dir.path(), &config, None, &verdicts, None).unwrap();
    let entry = report
        .needs_judge
        .iter()
        .find(|e| e.criterion.requirement_id == "REQ-003" && e.criterion.criterion_index == 0)
        .unwrap();
    assert_eq!(entry.submissions_received, 1);
    assert_eq!(entry.submissions_needed, 3);

    // 2 of 3, disagreeing: still not enough
    verdicts
        .submit(
            &spec,
            "REQ-003",
            0,
            "judge-2".into(),
            Verdict::Fail,
            "x".into(),
            "now".into(),
        )
        .unwrap();
    let report = verify::run(&spec, dir.path(), &config, None, &verdicts, None).unwrap();
    assert!(report
        .needs_judge
        .iter()
        .any(|e| e.criterion.requirement_id == "REQ-003" && e.criterion.criterion_index == 0));

    // 3 of 3, 2 agreeing Pass: resolves as Pass
    verdicts
        .submit(
            &spec,
            "REQ-003",
            0,
            "judge-3".into(),
            Verdict::Pass,
            "x".into(),
            "now".into(),
        )
        .unwrap();
    let report = verify::run(&spec, dir.path(), &config, None, &verdicts, None).unwrap();
    let c0 = report
        .criteria
        .iter()
        .find(|c| c.requirement_id == "REQ-003" && c.criterion_index == 0)
        .unwrap();
    assert!(matches!(
        &c0.verified_by,
        Some(VerifiedBy::Judge {
            resolution: Resolution::Pass,
            pass_count: 2,
            of: 3,
            ..
        })
    ));
}

#[test]
fn judge_consensus_escalates_on_genuine_split_vote() {
    let dir = tempdir().unwrap();
    let spec = Spec::parse(SPEC, Path::new("spec.md")).unwrap();
    let config = Config::default(); // default judge_consensus: 2-of-3
    let mut verdicts = VerdictStore::default();

    verdicts
        .submit(
            &spec,
            "REQ-003",
            0,
            "judge-1".into(),
            Verdict::Pass,
            "x".into(),
            "now".into(),
        )
        .unwrap();
    verdicts
        .submit(
            &spec,
            "REQ-003",
            0,
            "judge-2".into(),
            Verdict::Fail,
            "x".into(),
            "now".into(),
        )
        .unwrap();
    verdicts
        .submit(
            &spec,
            "REQ-003",
            0,
            "judge-3".into(),
            Verdict::Uncertain,
            "x".into(),
            "now".into(),
        )
        .unwrap();

    let report = verify::run(&spec, dir.path(), &config, None, &verdicts, None).unwrap();
    let c0 = report
        .criteria
        .iter()
        .find(|c| c.requirement_id == "REQ-003" && c.criterion_index == 0)
        .unwrap();
    assert!(matches!(
        &c0.verified_by,
        Some(VerifiedBy::Judge {
            resolution: Resolution::Escalate,
            ..
        })
    ));
    assert_eq!(c0.score(), 0.0);
    // escalated, not a plain fail — reported separately so a human decides,
    // and NOT in needs_judge (that's for "not enough submissions yet", which
    // isn't the case here — REQ-003's other criterion, with zero submissions,
    // legitimately still shows up there).
    assert!(report
        .needs_human_decision
        .iter()
        .any(|c| c.requirement_id == "REQ-003" && c.criterion_index == 0));
    assert!(!report
        .needs_judge
        .iter()
        .any(|e| e.criterion.requirement_id == "REQ-003" && e.criterion.criterion_index == 0));
}

#[test]
fn ungraded_criteria_are_reported_separately_by_mode() {
    let dir = tempdir().unwrap();
    // no junit file at all, no config
    let spec = Spec::parse(SPEC, Path::new("spec.md")).unwrap();
    let config = Config::default();
    let verdicts = VerdictStore::default();

    let report = verify::run(&spec, dir.path(), &config, None, &verdicts, None).unwrap();

    // REQ-001 and REQ-002 are `test` mode with no evidence at all -> needs_test
    assert!(report
        .needs_test
        .iter()
        .any(|c| c.requirement_id == "REQ-001"));
    assert!(report
        .needs_test
        .iter()
        .any(|c| c.requirement_id == "REQ-002"));
    // REQ-003's two `judge` mode criteria have no verdict -> needs_judge
    assert_eq!(
        report
            .needs_judge
            .iter()
            .filter(|e| e.criterion.requirement_id == "REQ-003")
            .count(),
        2
    );

    // every criterion in this report is ungraded, so verification_ratio is 0
    assert_eq!(report.verification_ratio, 0.0);
}

#[test]
fn design_coverage_only_counted_when_system_design_present() {
    let dir = tempdir().unwrap();
    let spec = Spec::parse(SPEC, Path::new("spec.md")).unwrap();
    let config = Config::default();
    let verdicts = VerdictStore::default();

    let report = verify::run(&spec, dir.path(), &config, None, &verdicts, None).unwrap();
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
    let report2 = verify::run(&spec2, dir.path(), &config, None, &verdicts, None).unwrap();
    assert_eq!(report2.design_coverage_ratio, Some(1.0));
    assert!(report2.score_breakdown.design_coverage_weight > 0.0);
}

#[test]
fn review_score_only_counted_when_review_record_present_and_tracks_freshness() {
    use provespec_core::lockfile::combined_hash;
    use provespec_core::review::{ReviewRecord, ReviewStatus};
    use provespec_core::traceability;

    let dir = tempdir().unwrap();
    fs::write(dir.path().join("export.py"), "# @spec:REQ-001\n").unwrap();
    let spec = Spec::parse(SPEC, Path::new("spec.md")).unwrap();
    let config = Config::default();
    let verdicts = VerdictStore::default();

    // no review record at all
    let report = verify::run(&spec, dir.path(), &config, None, &verdicts, None).unwrap();
    assert_eq!(report.score_breakdown.review_weight, 0.0);
    assert!(report.score_breakdown.review_score.is_none());

    // compute the real current hash the same way verify does, so the fresh case is genuinely fresh
    let ids = spec.requirement_ids().into_iter().collect();
    let matrix = traceability::scan(dir.path(), &ids).unwrap();
    let files = traceability::covered_files(&matrix);
    let hash = combined_hash(dir.path(), &files).unwrap();

    let fresh = ReviewRecord {
        status: ReviewStatus::Clean,
        level: "high".to_string(),
        reviewed_at: "now".to_string(),
        findings: vec![],
        source_hash: hash,
    };
    let report = verify::run(&spec, dir.path(), &config, None, &verdicts, Some(&fresh)).unwrap();
    assert_eq!(report.score_breakdown.review_score, Some(1.0));
    assert!(report.score_breakdown.review_weight > 0.0);

    let stale = ReviewRecord {
        status: ReviewStatus::Clean,
        level: "high".to_string(),
        reviewed_at: "now".to_string(),
        findings: vec![],
        source_hash: "not-the-real-hash".to_string(),
    };
    let report = verify::run(&spec, dir.path(), &config, None, &verdicts, Some(&stale)).unwrap();
    assert_eq!(report.score_breakdown.review_score, Some(0.0));
}
