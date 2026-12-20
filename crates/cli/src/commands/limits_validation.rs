//! Limits fixture, sample phase, baseline key, and budget validation helpers
//! (#742, #738, #737, #736).

use std::collections::HashSet;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum OptionalScalarArg {
    None,
    Some(String),
}

/// Parses an explicit optional scalar argument (`none` or `some:<value>`) (#742).
pub fn parse_optional_scalar_arg(raw: &str) -> Result<OptionalScalarArg, String> {
    let trimmed = raw.trim();
    if trimmed.eq_ignore_ascii_case("none") {
        return Ok(OptionalScalarArg::None);
    }
    if let Some(val) = trimmed.strip_prefix("some:") {
        if val.is_empty() {
            return Err("explicit some: scalar value must not be empty".into());
        }
        return Ok(OptionalScalarArg::Some(val.to_string()));
    }
    Err(format!("invalid optional scalar argument '{raw}': expected 'none' or 'some:<value>'"))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProbePhase {
    Exponential,
    BinarySearch,
    FixedStep,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ExportedSample {
    pub input_size: usize,
    pub phase: ProbePhase,
    pub passed: bool,
}

/// Rejects repeated keys in a JSON/TOML-like limits baseline file (#737).
pub fn validate_unique_baseline_keys(lines: &[&str]) -> Result<(), String> {
    let mut seen: HashSet<String> = HashSet::new();
    for line in lines {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some((key, _)) = trimmed.split_once('=').or_else(|| trimmed.split_once(':')) {
            let norm = key.trim().trim_matches('"').to_string();
            if !seen.insert(norm.clone()) {
                return Err(format!("duplicate key '{norm}' in limits baseline file"));
            }
        }
    }
    Ok(())
}

/// Rejects empty or comments-only resource budget files (#736).
pub fn validate_non_empty_budget_file(contents: &str) -> Result<(), String> {
    let has_entry = contents.lines().any(|line| {
        let t = line.trim();
        !t.is_empty() && !t.starts_with('#') && !t.starts_with("//")
    });
    if !has_entry {
        return Err("resource budget file is empty or contains only comments".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_optional_scalar_fixture_args() {
        assert_eq!(parse_optional_scalar_arg("none").unwrap(), OptionalScalarArg::None);
        assert_eq!(
            parse_optional_scalar_arg("some:42").unwrap(),
            OptionalScalarArg::Some("42".into()),
        );
        assert!(parse_optional_scalar_arg("invalid").is_err());
    }

    #[test]
    fn tags_probe_phase_on_exported_samples() {
        let s = ExportedSample {
            input_size: 64,
            phase: ProbePhase::BinarySearch,
            passed: true,
        };
        assert_eq!(s.phase, ProbePhase::BinarySearch);
    }

    #[test]
    fn rejects_duplicate_baseline_keys_and_empty_budgets() {
        assert!(validate_unique_baseline_keys(&["cpu = 100", "cpu = 200"]).is_err());
        assert!(validate_non_empty_budget_file("# comment only\n   \n").is_err());
        assert!(validate_non_empty_budget_file("cpu = 1000\n").is_ok());
    }
}
