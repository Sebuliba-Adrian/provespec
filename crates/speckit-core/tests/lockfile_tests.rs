use std::fs;
use std::path::Path;

use provespec_core::lockfile::Lockfile;
use provespec_core::spec::Spec;
use tempfile::tempdir;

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
---
"#;

#[test]
fn clean_lockfile_reports_no_drift() {
    let dir = tempdir().unwrap();
    let generated = dir.path().join("src/export.rs");
    fs::create_dir_all(generated.parent().unwrap()).unwrap();
    fs::write(&generated, "fn export() {} // @spec:REQ-001\n").unwrap();

    let spec = Spec::parse(VALID, Path::new("spec.md")).unwrap();
    let lockfile = Lockfile::new(&spec, "v1", None, "2026-01-01T00:00:00Z", dir.path(), std::slice::from_ref(&generated)).unwrap();

    let lock_path = dir.path().join("specs/widget-export/spec.lock");
    lockfile.save(&lock_path).unwrap();
    let reloaded = Lockfile::load(&lock_path).unwrap();

    let drift = reloaded.check_drift(&spec, dir.path());
    assert!(drift.is_clean(), "{:?}", drift);
}

#[test]
fn detects_spec_change() {
    let dir = tempdir().unwrap();
    let generated = dir.path().join("src/export.rs");
    fs::create_dir_all(generated.parent().unwrap()).unwrap();
    fs::write(&generated, "fn export() {}\n").unwrap();

    let spec = Spec::parse(VALID, Path::new("spec.md")).unwrap();
    let lockfile = Lockfile::new(&spec, "v1", None, "2026-01-01T00:00:00Z", dir.path(), std::slice::from_ref(&generated)).unwrap();

    let changed_spec_src = VALID.replace("0.1.0", "0.2.0");
    let changed_spec = Spec::parse(&changed_spec_src, Path::new("spec.md")).unwrap();

    let drift = lockfile.check_drift(&changed_spec, dir.path());
    assert!(drift.spec_changed);
}

#[test]
fn detects_changed_and_missing_generated_files() {
    let dir = tempdir().unwrap();
    let generated = dir.path().join("src/export.rs");
    fs::create_dir_all(generated.parent().unwrap()).unwrap();
    fs::write(&generated, "fn export() {}\n").unwrap();

    let spec = Spec::parse(VALID, Path::new("spec.md")).unwrap();
    let lockfile = Lockfile::new(&spec, "v1", None, "2026-01-01T00:00:00Z", dir.path(), std::slice::from_ref(&generated)).unwrap();

    fs::write(&generated, "fn export() { /* hand-edited */ }\n").unwrap();
    let drift = lockfile.check_drift(&spec, dir.path());
    assert_eq!(drift.changed_files.len(), 1);

    fs::remove_file(&generated).unwrap();
    let drift = lockfile.check_drift(&spec, dir.path());
    assert_eq!(drift.missing_files.len(), 1);
}
