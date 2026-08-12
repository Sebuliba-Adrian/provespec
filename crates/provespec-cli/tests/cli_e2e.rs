use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use tempfile::tempdir;

const SPEC: &str = r#"---
id: hello
title: Hello
version: 0.1.0
status: approved
requirements:
  - id: REQ-001
    description: Return a greeting.
    priority: must
    acceptance_criteria:
      - given: A caller.
        when: A greeting is requested.
        then: Hello is returned.
        verification: test
---
"#;

fn run(repo: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_provespec"))
        .arg("--repo-root")
        .arg(repo)
        .args(args)
        .output()
        .unwrap()
}

fn ready_fixture(repo: &Path) {
    fs::create_dir_all(repo.join("specs/hello")).unwrap();
    fs::create_dir_all(repo.join("tests")).unwrap();
    fs::write(repo.join("specs/hello/spec.md"), SPEC).unwrap();
    fs::write(
        repo.join("tests/test_hello.py"),
        "# @spec:REQ-001\ndef test_REQ_001_hello(): pass\n",
    )
    .unwrap();
    fs::write(
        repo.join(".provespec.yml"),
        "test_command: \"true\"\nscan_root: \".\"\nrequire_review_before_lock: true\n",
    )
    .unwrap();
}

#[test]
fn strict_check_fails_until_reviewed_and_locked_then_passes() {
    let dir = tempdir().unwrap();
    ready_fixture(dir.path());

    let blocked = run(dir.path(), &["check", "hello"]);
    assert!(!blocked.status.success());
    assert!(String::from_utf8_lossy(&blocked.stdout).contains("FAIL"));

    let review = run(
        dir.path(),
        &[
            "review", "record", "hello", "--status", "clean", "--level", "high",
        ],
    );
    assert!(
        review.status.success(),
        "{}",
        String::from_utf8_lossy(&review.stderr)
    );

    let lock = run(dir.path(), &["lock", "update", "hello"]);
    assert!(
        lock.status.success(),
        "{}",
        String::from_utf8_lossy(&lock.stderr)
    );

    let check = run(dir.path(), &["check"]);
    assert!(
        check.status.success(),
        "{}",
        String::from_utf8_lossy(&check.stderr)
    );
    assert!(String::from_utf8_lossy(&check.stdout).contains("release-ready"));

    let verify = run(dir.path(), &["verify"]);
    assert!(
        verify.status.success(),
        "{}",
        String::from_utf8_lossy(&verify.stderr)
    );
    assert!(String::from_utf8_lossy(&verify.stdout).contains("READY"));
}

#[test]
fn lock_refuses_unverified_work_even_with_clean_review() {
    let dir = tempdir().unwrap();
    ready_fixture(dir.path());
    fs::write(
        dir.path().join("tests/test_hello.py"),
        "def test_without_marker(): pass\n",
    )
    .unwrap();

    let review = run(
        dir.path(),
        &[
            "review", "record", "hello", "--status", "clean", "--level", "high",
        ],
    );
    assert!(review.status.success());
    let lock = run(dir.path(), &["lock", "update", "hello"]);
    assert!(!lock.status.success());
    assert!(String::from_utf8_lossy(&lock.stderr).contains("refusing to lock unverified work"));
}

#[test]
fn completions_and_embedded_installation_work() {
    let dir = tempdir().unwrap();
    let completions = run(dir.path(), &["completions", "zsh"]);
    assert!(completions.status.success());
    assert!(String::from_utf8_lossy(&completions.stdout).contains("provespec"));

    let skills = dir.path().join("skills");
    let install = Command::new(env!("CARGO_BIN_EXE_provespec"))
        .args(["integrations", "install", "codex", "--directory"])
        .arg(&skills)
        .output()
        .unwrap();
    assert!(install.status.success());
    assert!(skills.join("provespec-workflow/SKILL.md").is_file());
}

#[cfg(unix)]
#[test]
fn shell_installer_places_an_executable_from_an_offline_archive() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempdir().unwrap();
    let package = dir.path().join("package");
    let install = dir.path().join("bin");
    fs::create_dir_all(&package).unwrap();
    let fake_binary = package.join("provespec");
    fs::write(&fake_binary, "#!/bin/sh\necho smoke-ok\n").unwrap();
    fs::set_permissions(&fake_binary, fs::Permissions::from_mode(0o755)).unwrap();
    let archive = dir.path().join("provespec.tar.gz");
    let tar = Command::new("tar")
        .args(["-C", package.to_str().unwrap(), "-czf"])
        .arg(&archive)
        .arg("provespec")
        .status()
        .unwrap();
    assert!(tar.success());

    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../install.sh");
    let result = Command::new("sh")
        .arg(script)
        .env("PROVESPEC_ARCHIVE", &archive)
        .env("PROVESPEC_INSTALL_DIR", &install)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let smoke = Command::new(install.join("provespec")).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&smoke.stdout).trim(), "smoke-ok");
}
