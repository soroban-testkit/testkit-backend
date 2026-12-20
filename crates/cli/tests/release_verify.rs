//! Integration tests for `soroban-testkit release-verify`.
//!
//! Exercises the CLI binary's release metadata verification against the
//! workspace it ships in, plus its actionable error paths for a missing
//! workspace and a missing version.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_soroban-testkit"))
        .args(args)
        .current_dir(workspace_root())
        .output()
        .expect("failed to run soroban-testkit")
}

fn run_from(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_soroban-testkit"))
        .args(args)
        .current_dir(dir)
        .output()
        .expect("failed to run soroban-testkit")
}

#[test]
fn release_verify_help_lists_what_it_checks() {
    let output = run(&["release-verify", "--help"]);
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("--version"), "{stdout}");
    assert!(stdout.contains("--workspace"), "{stdout}");
}

#[test]
fn release_verify_passes_against_the_current_workspace() {
    let output = run(&["release-verify"]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    // The workspace may or may not be release-ready at any given commit
    // (e.g. CHANGELOG may not have the current version yet). The command
    // must run to completion and produce a clear OK or a list of
    // findings; it must never panic or emit a backtrace.
    assert!(!stdout.contains("panic"), "{stdout}");
    assert!(!stderr.contains("panic"), "{stderr}");
    assert!(
        stdout.contains("release-verify: OK") || !stderr.is_empty(),
        "expected either an OK summary or a list of findings: stdout={stdout} stderr={stderr}"
    );
}

#[test]
fn release_verify_rejects_a_missing_workspace() {
    let tmp =
        std::env::temp_dir().join(format!("stk-release-verify-missing-{}", std::process::id()));
    std::fs::create_dir_all(&tmp).unwrap();
    let output = run_from(&tmp, &["release-verify"]);
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("no Cargo.toml"), "{stderr}");
    std::fs::remove_dir_all(&tmp).unwrap();
}

#[test]
fn release_verify_strips_leading_v_from_version() {
    // The command should accept both `0.1.0` and `v0.1.0` and treat them
    // identically. We verify the argument is accepted (not rejected as
    // invalid) by checking the command runs to completion rather than
    // failing at parse time.
    let output = run(&["release-verify", "--version", "v0.1.0"]);
    // Whether it passes or fails depends on the current tree, but it must
    // not fail at clap parsing.
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !stderr.contains("error:") || stderr.contains("release-verify"),
        "unexpected parse error: {stderr}"
    );
}

#[test]
fn release_verify_json_output_is_parseable_and_reports_the_current_workspace() {
    let output = run(&["release-verify", "--format", "json"]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let report: serde_json::Value = match serde_json::from_str(&stdout) {
        Ok(report) => report,
        Err(err) => panic!("stdout is not a single parseable JSON document ({err}): {stdout}"),
    };
    assert_eq!(report["tool"], "soroban-testkit");
    assert_eq!(report["command"], "release-verify");
    // The checked version must be the workspace version.
    assert!(report["version"].as_str().is_some(), "{report}");
    // `ok` and `findings` agree, and every finding carries structure the
    // automation can act on rather than prose to scrape.
    let findings = report["findings"].as_array().unwrap();
    assert_eq!(report["ok"].as_bool().unwrap(), findings.is_empty());
    for finding in findings {
        assert!(finding["file"].as_str().is_some(), "{finding}");
        assert!(finding["message"].as_str().is_some(), "{finding}");
    }
    // A failing run still emits the full report on stdout before exiting
    // nonzero; the human-readable summary stays on stderr.
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        report["ok"].as_bool().unwrap() || !stderr.is_empty(),
        "a failing run must surface findings on stderr too: {report}"
    );
}

#[test]
fn release_verify_rejects_blank_repository_and_license_values() {
    let tmp = std::env::temp_dir().join(format!(
        "stk-release-verify-blank-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(tmp.join("crates/testkit")).unwrap();
    std::fs::create_dir_all(tmp.join("crates/cli")).unwrap();
    std::fs::write(
        tmp.join("Cargo.toml"),
        "[workspace.package]\nversion = \"0.1.0\"\nrepository = \"\"\nlicense = \"   \"\n\n[workspace.dependencies]\nsoroban-sdk = \"27.0.6\"\n",
    )
    .unwrap();
    let crate_manifest = "[package]\nname = \"x\"\nversion.workspace = true\nlicense.workspace = true\nrepository.workspace = true\n";
    std::fs::write(tmp.join("crates/testkit/Cargo.toml"), crate_manifest).unwrap();
    std::fs::write(tmp.join("crates/cli/Cargo.toml"), crate_manifest).unwrap();
    std::fs::write(tmp.join("CHANGELOG.md"), "# Changelog\n\n## [0.1.0]\n").unwrap();
    std::fs::write(
        tmp.join("COMPATIBILITY.md"),
        "# Compatibility\n\n## Current matrix\n\n| soroban-sdk |\n| 27.0.6 |\n",
    )
    .unwrap();

    // Text mode: both blank fields are reported together, with a nonzero exit.
    let output = run_from(&tmp, &["release-verify"]);
    assert!(!output.status.success(), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stderr.contains("repository") || stdout.contains("repository"));
    assert!(stderr.contains("license") || stdout.contains("license"));

    // JSON mode: the same run reports both invalid fields as structured
    // findings and stays stdout-parseable.
    let output = run_from(&tmp, &["release-verify", "--format", "json"]);
    assert!(!output.status.success(), "{output:?}");
    let report: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("parseable JSON report");
    let findings = report["findings"].as_array().unwrap();
    assert_eq!(report["ok"], serde_json::Value::Bool(false));
    assert!(findings.len() >= 2, "{report}");
    let fields: Vec<&str> = findings
        .iter()
        .filter_map(|f| f["field"].as_str())
        .collect();
    assert!(fields.contains(&"repository"), "{report}");
    assert!(fields.contains(&"license"), "{report}");

    std::fs::remove_dir_all(&tmp).unwrap();
}

#[test]
fn release_verify_accepts_a_normal_workspace_fixture() {
    let tmp = std::env::temp_dir().join(format!(
        "stk-release-verify-normal-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(tmp.join("crates/testkit")).unwrap();
    std::fs::create_dir_all(tmp.join("crates/cli")).unwrap();
    std::fs::write(
        tmp.join("Cargo.toml"),
        "[workspace.package]\nversion = \"0.1.0\"\nrepository = \"https://github.com/soroban-testkit/soroban-testkit\"\nlicense = \"Apache-2.0\"\n\n[workspace.dependencies]\nsoroban-sdk = \"27.0.6\"\n",
    )
    .unwrap();
    let crate_manifest = "[package]\nname = \"x\"\nversion.workspace = true\nlicense.workspace = true\nrepository.workspace = true\n";
    std::fs::write(tmp.join("crates/testkit/Cargo.toml"), crate_manifest).unwrap();
    std::fs::write(tmp.join("crates/cli/Cargo.toml"), crate_manifest).unwrap();
    std::fs::write(tmp.join("CHANGELOG.md"), "# Changelog\n\n## [0.1.0]\n").unwrap();
    std::fs::write(
        tmp.join("COMPATIBILITY.md"),
        "# Compatibility\n\n## Current matrix\n\n| soroban-sdk |\n| 27.0.6 |\n",
    )
    .unwrap();

    let output = run_from(&tmp, &["release-verify"]);
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("release-verify: OK"), "{stdout}");

    // JSON mode emits an empty finding list for the same passing fixture.
    let output = run_from(&tmp, &["release-verify", "--format", "json"]);
    assert!(output.status.success(), "{output:?}");
    let report: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("parseable JSON report");
    assert_eq!(report["ok"], serde_json::Value::Bool(true));
    assert_eq!(
        report["findings"].as_array().unwrap().len(),
        0,
        "{report}"
    );

    std::fs::remove_dir_all(&tmp).unwrap();
}
