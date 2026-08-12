use std::path::Path;

use provespec_core::eval;

#[test]
fn checked_in_eval_fixtures_all_pass() {
    let eval_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../eval");
    let results = eval::run(&eval_root).expect("eval::run should not error");

    assert_eq!(
        results.len(),
        3,
        "expected 3 golden cases, found: {:?}",
        results
    );
    for r in &results {
        assert!(r.passed, "case `{}` failed: {}", r.case, r.detail);
    }
}
