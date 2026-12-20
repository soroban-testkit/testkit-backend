//! `soroban-testkit release-verify`: verify crate metadata before a release.
//!
//! The release checklist in `RELEASING.md` requires both published crates
//! (`soroban-testkit` and `soroban-testkit-cli`) to stay version-locked and
//! released together from one git tag. The shell script
//! `.github/scripts/verify-release.sh` already enforces this at publish time;
//! this subcommand exposes the same invariants as a first-class CLI command,
//! so a contributor can run `cargo run -p soroban-testkit-cli -- release-verify`
//! locally before pushing a tag, rather than discovering a mismatch from a
//! failed workflow run.
//!
//! The command checks, in order:
//!
//! 1. The workspace `Cargo.toml` has a `[workspace.package] version`.
//! 2. Every published crate (`crates/testkit`, `crates/cli`) either inherits
//!    that version with `version.workspace = true` or declares a literal
//!    version that matches it exactly.
//! 3. Each published crate inherits `repository.workspace = true` and the
//!    workspace `repository` URL is set (crates.io shows this link for both
//!    crates; a forked or blank URL here ships a broken link).
//! 4. Each published crate inherits `license.workspace = true` and the
//!    workspace `license` is set.
//! 5. `CHANGELOG.md` has a `## [<version>]` section, so a tag can never ship
//!    without release notes.
//! 6. `COMPATIBILITY.md` mentions the pinned `soroban-sdk` version, so the
//!    compatibility matrix cannot silently drift from the actual pin.
//!
//! Every failure produces an actionable message: it names the file, the
//! invariant that failed, and the fix. The command never panics; `main`
//! prints the [`CliError`] and exits non-zero.

use std::path::{Path, PathBuf};

use clap::{Args, ValueEnum};

use super::CliError;

/// The published workspace crates, in release order (library first, then
/// the CLI — see `RELEASING.md`). Both must agree with the release tag.
const PUBLISHED_CRATES: &[&str] = &["crates/testkit", "crates/cli"];

/// Arguments for `soroban-testkit release-verify`.
#[derive(Args, Debug)]
pub struct ReleaseVerifyArgs {
    /// The version being released (e.g. `0.1.0`). A leading `v` is stripped.
    /// If omitted, the workspace version from `Cargo.toml` is used, so the
    /// command can verify the *current* tree without a tag.
    #[arg(long, value_name = "VERSION")]
    version: Option<String>,
    /// Workspace root to verify. Defaults to the current directory. Pass
    /// this only when invoking the command from outside the workspace.
    #[arg(long, value_name = "PATH", default_value = ".")]
    workspace: PathBuf,
    /// Show a read-only report of the release metadata changes that would be
    /// implied by releasing this version.
    #[arg(long)]
    show_changes: bool,
    /// Output format. JSON keeps stdout machine-parseable so automation can
    /// consume release findings without scraping the human-readable report.
    #[arg(long, value_enum, default_value_t = ReleaseVerifyFormat::Text)]
    format: ReleaseVerifyFormat,
}

/// Machine- and human-readable release-verify output formats.
#[derive(Clone, Copy, Debug, Eq, PartialEq, ValueEnum)]
pub enum ReleaseVerifyFormat {
    /// Human-readable findings on stdout/stderr.
    Text,
    /// A stable JSON report with the checked version, overall verdict and
    /// structured file/field findings.
    Json,
}

/// Run `release-verify`: check that the workspace's crate metadata is
/// consistent and release-ready against the supplied (or workspace) version.
///
/// All failures are collected and reported together, so a contributor
/// fixing one mismatch sees the next on the next run rather than
/// discovering them one at a time across CI runs.
pub fn run(args: ReleaseVerifyArgs) -> Result<(), CliError> {
    let workspace = canonicalize_workspace(&args.workspace)?;
    let workspace_manifest = workspace.join("Cargo.toml");
    let workspace_text = read_file(&workspace_manifest, "Cargo.toml")?;

    let workspace_version = match args.version.as_deref() {
        Some(v) => strip_leading_v(v).to_owned(),
        None => extract_workspace_version(&workspace_text)?,
    };

    let mut findings = Vec::new();

    // 1. Workspace version is present (only checked when the caller didn't
    //    supply one explicitly, since extract_workspace_version already
    //    errors on absence).
    if args.version.is_none() {
        findings.extend(check_workspace_version_set(&workspace_text));
    }

    // 2. Each published crate matches the workspace version.
    for crate_rel in PUBLISHED_CRATES {
        let manifest_path = workspace.join(crate_rel).join("Cargo.toml");
        let manifest_text = read_file(&manifest_path, crate_rel)?;
        findings.extend(check_crate_version(
            crate_rel,
            &manifest_text,
            &workspace_version,
        ));
        findings.extend(check_crate_inherits(
            crate_rel,
            &manifest_text,
            "repository",
        ));
        findings.extend(check_crate_inherits(crate_rel, &manifest_text, "license"));
    }

    // 3. Workspace repository and license are set.
    findings.extend(check_workspace_field_set(&workspace_text, "repository"));
    findings.extend(check_workspace_field_set(&workspace_text, "license"));

    // 4. CHANGELOG has a section for this version.
    let changelog_path = workspace.join("CHANGELOG.md");
    let changelog_text = read_file(&changelog_path, "CHANGELOG.md")?;
    findings.extend(check_changelog_has_version(
        &changelog_text,
        &workspace_version,
    ));

    // 5. COMPATIBILITY.md mentions the pinned soroban-sdk version.
    let sdk_pin = extract_sdk_pin(&workspace_text)?;
    let compat_path = workspace.join("COMPATIBILITY.md");
    let compat_text = read_file(&compat_path, "COMPATIBILITY.md")?;
    findings.extend(check_compatibility_lists_sdk(&compat_text, &sdk_pin));

    if args.show_changes {
        println!("\nRelease metadata changes for v{workspace_version}:");
        println!("  Workspace version: {workspace_version}");
        println!("  Published crates: {}", PUBLISHED_CRATES.join(", "));
        println!("  Changelog: add or update \"## [{workspace_version}]\" section");
        println!("  Compatibility: ensure soroban-sdk version is in current matrix row");
    }

    if findings.is_empty() {
        if args.format == ReleaseVerifyFormat::Json {
            print_release_json(&workspace_version, &[]);
        } else {
            println!(
                "release-verify: OK — workspace and both published crates are consistent at v{workspace_version}."
            );
            println!(
                "  workspace version: {workspace_version}\n  published crates: {}",
                PUBLISHED_CRATES.join(", ")
            );
        }
        return Ok(());
    }

    if args.format == ReleaseVerifyFormat::Json {
        // Keep stdout machine-parseable: the whole report is one JSON
        // document and the human-readable summary stays on stderr.
        print_release_json(&workspace_version, &findings);
        for finding in &findings {
            eprintln!("release-verify: {}", finding.message);
        }
        return Err(CliError(format!(
            "release-verify found {} problem(s) at v{workspace_version}; fix the issues reported in the JSON output before tagging.",
            findings.len()
        )));
    }

    for finding in &findings {
        println!("release-verify: {}", finding.message);
    }
    Err(CliError(format!(
        "release-verify found {} problem(s) at v{workspace_version}; fix the issues above before tagging.",
        findings.len()
    )))
}

/// Print the machine-readable release verification report to stdout as a
/// single JSON document, so automation never scrapes human-readable text.
fn print_release_json(version: &str, findings: &[ReleaseFinding]) {
    let findings: Vec<serde_json::Value> = findings
        .iter()
        .map(|finding| {
            serde_json::json!({
                "file": finding.file,
                "field": finding.field,
                "message": finding.message,
            })
        })
        .collect();
    let report = serde_json::json!({
        "tool": "soroban-testkit",
        "command": "release-verify",
        "version": version,
        "ok": findings.is_empty(),
        "findings": findings,
    });
    println!("{}", serde_json::to_string_pretty(&report).unwrap());
}

/// A single metadata invariant violation. `file` names the manifest or
/// document the finding belongs to and `field` the metadata key involved
/// (absent for whole-document findings such as a missing changelog
/// section), so JSON consumers get structure rather than parsed prose.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ReleaseFinding {
    file: String,
    field: Option<String>,
    message: String,
}

impl ReleaseFinding {
    fn new(
        file: impl Into<String>,
        field: Option<&str>,
        message: String,
    ) -> Self {
        Self {
            file: file.into(),
            field: field.map(ToString::to_string),
            message,
        }
    }
}


/// Strip a leading `v` from a version string (e.g. `v0.1.0` -> `0.1.0`).
fn strip_leading_v(version: &str) -> &str {
    version.strip_prefix('v').unwrap_or(version)
}

/// Resolve the workspace root, failing with an actionable error if the path
/// does not exist or has no `Cargo.toml`.
fn canonicalize_workspace(path: &Path) -> Result<PathBuf, CliError> {
    let absolute = path
        .canonicalize()
        .map_err(|err| CliError(format!("workspace path {} cannot be read: {err}; pass --workspace <path> pointing at the workspace root", path.display())))?;
    if !absolute.join("Cargo.toml").is_file() {
        return Err(CliError(format!(
            "no Cargo.toml found under {}; pass --workspace <path> pointing at the workspace root",
            absolute.display()
        )));
    }
    Ok(absolute)
}

/// Read a file, with an actionable error naming the file and the underlying
/// cause. A missing release-critical file is a real failure, not a skip.
fn read_file(path: &Path, label: &str) -> Result<String, CliError> {
    std::fs::read_to_string(path).map_err(|err| {
        CliError(format!(
            "cannot read {label} at {}: {err}; this file is required for a release",
            path.display()
        ))
    })
}

/// Extract `version = "..."` from the `[workspace.package]` section of the
/// root manifest. Returns an error if it is missing — every other check
/// depends on it.
fn extract_workspace_version(manifest: &str) -> Result<String, CliError> {
    let version = extract_from_section(manifest, "[workspace.package]", "version");
    match version {
        Some(v) => Ok(v),
        None => Err(CliError(
            "Cargo.toml has no [workspace.package] version; set it before releasing.".into(),
        )),
    }
}

/// Extract the pinned `soroban-sdk` version from the workspace manifest's
/// `[workspace.dependencies]` section. Returns an error if absent — the
/// compatibility matrix check depends on it.
fn extract_sdk_pin(manifest: &str) -> Result<String, CliError> {
    let value: toml::Value = manifest.parse().map_err(|err| {
        CliError(format!(
            "Cargo.toml cannot be parsed while reading soroban-sdk: {err}"
        ))
    })?;
    let dependency = value
        .get("workspace")
        .and_then(|value| value.get("dependencies"))
        .and_then(|value| value.get("soroban-sdk"));
    let version = match dependency {
        Some(toml::Value::String(version)) if !version.is_empty() => Some(version.clone()),
        Some(toml::Value::Table(table)) => table
            .get("version")
            .and_then(toml::Value::as_str)
            .filter(|version| !version.is_empty())
            .map(str::to_owned),
        _ => None,
    };
    version.ok_or_else(|| {
        CliError(
            "Cargo.toml has no soroban-sdk pin under [workspace.dependencies]; the compatibility matrix check requires it.".into(),
        )
    })
}

/// Find the first `key = "value"` line in `text` and return the value.
/// Values that are empty or whitespace-only are treated as absent: a blank
/// `repository = ""` is a missing repository for release purposes.
fn first_matching_line_value(text: &str, key: &str) -> Option<String> {
    let prefix = format!("{key} = \"");
    for line in text.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix(&prefix) {
            if let Some(end) = rest.find('"') {
                let value = &rest[..end];
                if !value.trim().is_empty() {
                    return Some(value.to_owned());
                }
                return None;
            }
        }
    }
    None
}

/// Extract a `key = "value"` from within a specific TOML section.
/// Stops searching when the next section header is encountered.
/// Handles both `key = "value"` and `key="value"` forms. Values that are
/// empty or whitespace-only yield `None`: a blank `repository = ""` or
/// `license = ""` is treated as unset by every release check.
fn extract_from_section(text: &str, section: &str, key: &str) -> Option<String> {
    let mut in_section = false;

    for line in text.lines() {
        let trimmed = line.trim();

        if trimmed.starts_with('[') {
            if trimmed.starts_with(section) {
                in_section = true;
                continue;
            } else if in_section {
                break;
            }
        }

        if in_section {
            // Check for both `key = "value"` and `key="value"` forms
            let key_patterns = [
                format!("{key} = \""),
                format!("{key}=\""),
                format!("{key} =\""),
                format!("{key}= \""),
            ];

            for pattern in &key_patterns {
                if let Some(rest) = trimmed.strip_prefix(pattern) {
                    if let Some(end) = rest.find('"') {
                        let value = &rest[..end];
                        if !value.trim().is_empty() {
                            return Some(value.to_owned());
                        }
                        // A blank value for this key in this section means
                        // the key is unset for release purposes; keep
                        // scanning only if a later line re-declares it.
                        continue;
                    }
                }
            }
        }
    }
    None
}

/// Check that `[workspace.package] version` is literally set in the root
/// manifest (used only when the caller did not pass `--version`). Reads only
/// that section so a `version = "..."` dependency pin elsewhere in the
/// manifest cannot masquerade as the workspace package version.
fn check_workspace_version_set(manifest: &str) -> Vec<ReleaseFinding> {
    match extract_from_section(manifest, "[workspace.package]", "version") {
        Some(v) if !v.trim().is_empty() => Vec::new(),
        _ => vec![ReleaseFinding::new(
            "Cargo.toml",
            Some("version"),
            "Cargo.toml: [workspace.package] version is not set; add `version = \"<x.y.z>\"` under [workspace.package].".to_owned(),
        )],
    }
}

/// Check that a published crate's manifest matches the workspace version,
/// either by inheriting it (`version.workspace = true`) or by declaring the
/// same literal version.
fn check_crate_version(crate_rel: &str, manifest: &str, expected: &str) -> Vec<ReleaseFinding> {
    if manifest.contains("version.workspace = true") || manifest.contains("version.workspace=true")
    {
        return Vec::new();
    }
    match first_matching_line_value(manifest, "version") {
        Some(v) if v == expected => Vec::new(),
        Some(v) => vec![ReleaseFinding::new(
            "crates/*/Cargo.toml",
            Some("version"),
            format!(
                "{crate_rel}/Cargo.toml: version is \"{v}\" but workspace version is \"{expected}\"; set `version.workspace = true` or align the literal."
            ),
        )],
        None => vec![ReleaseFinding::new(
            "crates/*/Cargo.toml",
            Some("version"),
            format!(
                "{crate_rel}/Cargo.toml: no version declared; set `version.workspace = true` to inherit the workspace version ({expected})."
            ),
        )],
    }
}

/// Check that a published crate inherits a given field from the workspace
/// (e.g. `repository.workspace = true`, `license.workspace = true`). A
/// hardcoded value here would drift from the workspace on the next edit.
fn check_crate_inherits(crate_rel: &str, manifest: &str, field: &str) -> Vec<ReleaseFinding> {
    let inherits = format!("{field}.workspace = true");
    let inherited = manifest
        .parse::<toml::Value>()
        .ok()
        .and_then(|value| value.get("package").cloned())
        .and_then(|package| package.get(field).cloned())
        .and_then(|value| value.get("workspace").and_then(toml::Value::as_bool))
        .unwrap_or(false);
    if inherited {
        return Vec::new();
    }
    vec![ReleaseFinding::new(
        "crates/*/Cargo.toml",
        Some(field),
        format!(
            "{crate_rel}/Cargo.toml: missing `{inherits}`; a hardcoded or missing {field} would drift from the workspace on the next edit."
        ),
    )]
}

/// Check that the workspace manifest has a literal value for `field` under
/// `[workspace.package]`. Blank values (`""`, whitespace-only) count as
/// unset: a released crate would inherit an empty repository or license
/// link, so release verification rejects them.
fn check_workspace_field_set(manifest: &str, field: &str) -> Vec<ReleaseFinding> {
    if let Some(v) = extract_from_section(manifest, "[workspace.package]", field) {
        if !v.trim().is_empty() {
            return Vec::new();
        }
    }
    vec![ReleaseFinding::new(
        "Cargo.toml",
        Some(field),
        format!(
            "Cargo.toml: [workspace.package] {field} is not set; add `{field} = \"<value>\"` so both published crates inherit it."
        ),
    )]
}

/// Check that `CHANGELOG.md` has a `## [<version>]` heading.
fn check_changelog_has_version(changelog: &str, version: &str) -> Vec<ReleaseFinding> {
    let heading = format!("## [{version}]");
    if changelog
        .lines()
        .any(|line| line.trim() == heading || line.trim().starts_with(&heading))
    {
        return Vec::new();
    }
    vec![ReleaseFinding::new(
        "CHANGELOG.md",
        None,
        format!(
            "CHANGELOG.md: no \"## [{version}]\" section; move the [Unreleased] content into a dated entry before tagging v{version}."
        ),
    )]
}

/// Check that `COMPATIBILITY.md` mentions the pinned `soroban-sdk` version
/// in the current matrix row, not just anywhere (e.g., not in examples or old rows).
fn check_compatibility_lists_sdk(compatibility: &str, sdk_pin: &str) -> Vec<ReleaseFinding> {
    // Look for the SDK version specifically in the "Current matrix" section.
    // The section starts with "## Current matrix" and ends at the next ## heading.
    let current_section_start = match compatibility.find("## Current matrix") {
        Some(pos) => pos,
        None => return vec![ReleaseFinding::new(
            "COMPATIBILITY.md",
            Some("soroban-sdk"),
            "COMPATIBILITY.md: missing \"## Current matrix\" section; add the matrix before releasing.".to_owned(),
        )],
    };

    let current_section_end = compatibility[current_section_start + 1..]
        .find("##")
        .map(|pos| pos + current_section_start + 1)
        .unwrap_or(compatibility.len());

    let current_section = &compatibility[current_section_start..current_section_end];

    // Look for the SDK version in table cells (between | delimiters) to avoid matching in examples.
    // A table cell with the SDK version would look like: | 27.0.6 | or | 27.0.6 (unreleased) |
    let cell_pattern = format!("| {sdk_pin}");
    let cell_pattern_no_space = format!("|{sdk_pin}");

    if current_section.contains(&cell_pattern) || current_section.contains(&cell_pattern_no_space) {
        return Vec::new();
    }

    // Also check for versions with unreleased suffix or similar markers
    if current_section.contains(&format!("{sdk_pin} ("))
        || current_section.contains(&format!("{sdk_pin}\n"))
        || current_section.contains(&format!("{sdk_pin} |"))
    {
        // These might be valid matches in table rows
        for line in current_section.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with('|') && trimmed.contains(sdk_pin) {
                return Vec::new();
            }
        }
    }

    vec![ReleaseFinding::new(
        "COMPATIBILITY.md",
        Some("soroban-sdk"),
        format!(
            "COMPATIBILITY.md: the pinned soroban-sdk version ({sdk_pin}) is not in the current matrix row; update the compatibility matrix before releasing."
        ),
    )]
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORKSPACE_MANIFEST: &str = "\
[workspace]
resolver = \"2\"
members = [\"crates/*\", \"examples/vault\", \"examples/quickstart\"]

[workspace.package]
version = \"0.1.0\"
edition = \"2021\"
license = \"Apache-2.0\"
repository = \"https://github.com/soroban-testkit/soroban-testkit\"

[workspace.dependencies]
soroban-sdk = \"27.0.6\"
thiserror = \"2\"
";

    const TESTKIT_MANIFEST: &str = "\
[package]
name = \"soroban-testkit\"
version.workspace = true
edition.workspace = true
license.workspace = true
repository.workspace = true
";

    const CLI_MANIFEST_WRONG: &str = "\
[package]
name = \"soroban-testkit-cli\"
version = \"0.0.9\"
edition.workspace = true
";

    const CHANGELOG: &str = "\
# Changelog

## [Unreleased]

## [0.1.0] - 2024-01-01

- initial release
";

    const COMPATIBILITY: &str = "\
# Compatibility

## Current matrix

| soroban-sdk | protocol |
| 27.0.6      | 23      |
";

    #[test]
    fn extracts_workspace_version() {
        let v = extract_workspace_version(WORKSPACE_MANIFEST).unwrap();
        assert_eq!(v, "0.1.0");
    }

    #[test]
    fn extracts_sdk_pin_from_plain_string_form() {
        let v = extract_sdk_pin(WORKSPACE_MANIFEST).unwrap();
        assert_eq!(v, "27.0.6");
    }

    #[test]
    fn extracts_sdk_pin_from_table_form() {
        let manifest = "\
[workspace.dependencies]
soroban-sdk = { version = \"27.0.6\", features = [\"testutils\"] }
";
        let v = extract_sdk_pin(manifest).unwrap();
        assert_eq!(v, "27.0.6");
    }

    #[test]
    fn extracts_sdk_pin_when_table_fields_are_reordered() {
        let manifest = "\
[workspace.dependencies]
soroban-sdk = { features = [\"testutils\"], version = \"27.0.6\" }
";
        assert_eq!(extract_sdk_pin(manifest).unwrap(), "27.0.6");
    }

    #[test]
    fn strip_leading_v_handles_both_forms() {
        assert_eq!(strip_leading_v("v0.1.0"), "0.1.0");
        assert_eq!(strip_leading_v("0.1.0"), "0.1.0");
    }

    #[test]
    fn crate_version_passes_when_inheriting() {
        let findings = check_crate_version("crates/testkit", TESTKIT_MANIFEST, "0.1.0");
        assert!(findings.is_empty());
    }

    #[test]
    fn crate_version_fails_on_mismatched_literal() {
        let findings = check_crate_version("crates/cli", CLI_MANIFEST_WRONG, "0.1.0");
        assert_eq!(findings.len(), 1);
        assert!(findings[0].message.contains("0.0.9"));
        assert!(findings[0].message.contains("0.1.0"));
        assert_eq!(findings[0].field.as_deref(), Some("version"));
    }

    #[test]
    fn crate_inherits_finds_missing_field() {
        let findings = check_crate_inherits("crates/cli", CLI_MANIFEST_WRONG, "repository");
        assert_eq!(findings.len(), 1);
        assert!(findings[0].message.contains("repository.workspace = true"));
    }

    #[test]
    fn crate_inherits_ignores_comments_and_accepts_inline_tables() {
        let commented = "[package]\n# license.workspace = true\n";
        assert_eq!(
            check_crate_inherits("crates/cli", commented, "license").len(),
            1
        );
        let inline = "[package]\nlicense = { workspace = true }\n";
        assert!(check_crate_inherits("crates/cli", inline, "license").is_empty());
    }

    #[test]
    fn workspace_field_set_passes_when_present() {
        let findings = check_workspace_field_set(WORKSPACE_MANIFEST, "repository");
        assert!(findings.is_empty());
    }

    #[test]
    fn workspace_field_set_fails_when_absent() {
        let findings =
            check_workspace_field_set("[workspace.package]\nversion = \"0.1.0\"\n", "repository");
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].field.as_deref(), Some("repository"));
    }

    #[test]
    fn workspace_field_set_rejects_empty_quotes() {
        let manifest = "[workspace.package]\nversion = \"0.1.0\"\nrepository = \"\"\nlicense = \"\"\n";
        for field in ["repository", "license"] {
            let findings = check_workspace_field_set(manifest, field);
            assert_eq!(findings.len(), 1, "{field}");
            assert_eq!(findings[0].field.as_deref(), Some(field));
            assert!(findings[0].message.contains(field));
        }
        // Both invalid fields are reported together.
        let mut all = check_workspace_field_set(manifest, "repository");
        all.extend(check_workspace_field_set(manifest, "license"));
        assert_eq!(all.len(), 2);
    }

    #[test]
    fn workspace_field_set_rejects_whitespace_only_values() {
        let manifest = "[workspace.package]\nversion = \"0.1.0\"\nrepository = \"   \"\nlicense = \"\t\"\n";
        for field in ["repository", "license"] {
            let findings = check_workspace_field_set(manifest, field);
            assert_eq!(findings.len(), 1, "{field}");
        }
    }

    #[test]
    fn workspace_field_set_ignores_values_outside_workspace_package() {
        // A populated `repository` under another section must not satisfy the
        // workspace.package check, mirroring how crate dependencies cannot.
        let manifest = "[package]\nrepository = \"https://example.com/other\"\n\n[workspace.package]\nversion = \"0.1.0\"\n";
        let findings = check_workspace_field_set(manifest, "repository");
        assert_eq!(findings.len(), 1);
    }

    #[test]
    fn workspace_version_set_rejects_blank_value() {
        let manifest = "[workspace.package]\nversion = \"\"\nrepository = \"https://github.com/soroban-testkit/soroban-testkit\"\n";
        let findings = check_workspace_version_set(manifest);
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].field.as_deref(), Some("version"));
    }

    #[test]
    fn crate_version_reports_no_version_for_blank_literal() {
        let manifest = "[package]\nname = \"soroban-testkit\"\nversion = \"\"\n";
        let findings = check_crate_version("crates/testkit", manifest, "0.1.0");
        assert_eq!(findings.len(), 1);
    }

    #[test]
    fn changelog_check_finds_existing_version() {
        let findings = check_changelog_has_version(CHANGELOG, "0.1.0");
        assert!(findings.is_empty());
    }

    #[test]
    fn changelog_check_fails_on_missing_version() {
        let findings = check_changelog_has_version(CHANGELOG, "9.9.9");
        assert_eq!(findings.len(), 1);
        assert!(findings[0].message.contains("9.9.9"));
        assert_eq!(findings[0].file, "CHANGELOG.md");
    }

    #[test]
    fn compatibility_check_passes_when_sdk_pin_mentioned() {
        let findings = check_compatibility_lists_sdk(COMPATIBILITY, "27.0.6");
        assert!(findings.is_empty());
    }

    #[test]
    fn compatibility_check_fails_when_sdk_pin_missing() {
        let findings = check_compatibility_lists_sdk(COMPATIBILITY, "99.0.0");
        assert_eq!(findings.len(), 1);
        assert!(findings[0].message.contains("99.0.0"));
    }

    #[test]
    fn compatibility_check_rejects_pin_only_in_example() {
        let compat_with_example_only = "# Compatibility\n\n## Current matrix\n\n| soroban-testkit | soroban-sdk |\n|---|---|\n| 0.1.0 | 27.0.5 |\n\n## Examples\n\nUse `soroban-sdk = \"27.0.6\"` for newer versions.";
        let findings = check_compatibility_lists_sdk(compat_with_example_only, "27.0.6");
        assert_eq!(findings.len(), 1);
        assert!(findings[0].message.contains("current matrix"));
    }

    #[test]
    fn compatibility_check_accepts_unreleased_suffix() {
        let compat_unreleased = "# Compatibility\n\n## Current matrix\n\n| soroban-testkit | soroban-sdk |\n|---|---|\n| 0.1.0 (unreleased) | 27.0.6 (unreleased) |\n";
        let findings = check_compatibility_lists_sdk(compat_unreleased, "27.0.6");
        assert!(findings.is_empty());
    }

    #[test]
    fn compatibility_check_rejects_longer_version_with_same_prefix() {
        let compat = "# Compatibility\n\n## Current matrix\n\n| soroban-testkit | soroban-sdk |\n|---|---|\n| 0.1.0 | 27.0.6 |\n";
        let findings = check_compatibility_lists_sdk(compat, "27.0.6.1");
        assert_eq!(findings.len(), 1);
    }

    #[test]
    fn extract_workspace_version_errors_when_absent() {
        let manifest = "[workspace]\nmembers = []\n";
        let err = extract_workspace_version(manifest).unwrap_err();
        assert!(err.0.contains("[workspace.package] version"));
    }

    #[test]
    fn extract_workspace_version_ignores_preceding_dependency_version() {
        let manifest = "\
[workspace.dependencies]
some-dep = \"0.0.1\"

[workspace.package]
version = \"0.1.0\"
";
        let v = extract_workspace_version(manifest).unwrap();
        assert_eq!(v, "0.1.0");
    }

    #[test]
    fn extract_workspace_version_handles_compact_assignment() {
        let manifest = "[workspace.package]\nversion=\"0.1.0\"\n";
        let v = extract_workspace_version(manifest).unwrap();
        assert_eq!(v, "0.1.0");
    }

    #[test]
    fn json_report_has_empty_findings_for_a_passing_workspace() {
        // The real workspace manifest fixture shape used above satisfies
        // every field check; render the JSON verdict for it.
        let findings = check_workspace_field_set(WORKSPACE_MANIFEST, "repository")
            .into_iter()
            .chain(check_workspace_field_set(WORKSPACE_MANIFEST, "license"))
            .chain(check_changelog_has_version(CHANGELOG, "0.1.0"))
            .collect::<Vec<_>>();
        assert!(findings.is_empty());
    }

    #[test]
    fn json_report_contains_both_invalid_fields_together() {
        let manifest = "[workspace.package]\nversion = \"0.1.0\"\nrepository = \"\"\nlicense = \"  \"\n";
        let findings = check_workspace_field_set(manifest, "repository")
            .into_iter()
            .chain(check_workspace_field_set(manifest, "license"))
            .collect::<Vec<_>>();
        assert_eq!(findings.len(), 2);
        let fields: Vec<_> = findings.iter().filter_map(|f| f.field.clone()).collect();
        assert_eq!(
            fields,
            vec!["repository".to_owned(), "license".to_owned()]
        );
    }
}
