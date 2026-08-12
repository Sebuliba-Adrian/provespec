use std::collections::BTreeSet;
use std::fs;

use provespec_core::traceability::scan;
use tempfile::tempdir;

#[test]
fn finds_markers_and_reports_uncovered() {
    let dir = tempdir().unwrap();
    fs::write(
        dir.path().join("export.rs"),
        "// @spec:REQ-001 exports widgets as csv\nfn export() {}\n",
    )
    .unwrap();
    fs::create_dir_all(dir.path().join("node_modules")).unwrap();
    fs::write(
        dir.path().join("node_modules/ignored.js"),
        "// @spec:REQ-002 should be ignored inside node_modules\n",
    )
    .unwrap();

    let ids: BTreeSet<String> = ["REQ-001", "REQ-002"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let matrix = scan(dir.path(), &ids).unwrap();

    assert!(matrix.covered.contains_key("REQ-001"));
    assert_eq!(matrix.covered["REQ-001"].len(), 1);
    assert!(matrix.uncovered.contains("REQ-002"));
    assert_eq!(matrix.coverage_ratio(2), 0.5);
}

#[test]
fn full_coverage_ratio_is_one() {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join("a.py"), "# @spec:REQ-001\n").unwrap();
    fs::write(dir.path().join("b.py"), "# @spec:REQ-002\n").unwrap();

    let ids: BTreeSet<String> = ["REQ-001", "REQ-002"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let matrix = scan(dir.path(), &ids).unwrap();

    assert!(matrix.uncovered.is_empty());
    assert_eq!(matrix.coverage_ratio(2), 1.0);
}
