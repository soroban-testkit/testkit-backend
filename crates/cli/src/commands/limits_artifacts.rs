//! Limits reproduction commands, diagnostic preservation, artifact collision
//! avoidance, and dry-run zero-step validation (#739, #735, #734, #729).

/// Formats a reproduction command including any `--co-ramp` flags (#739).
pub fn format_repro_command(base_cmd: &str, coramp_flags: &[&str]) -> String {
    if coramp_flags.is_empty() {
        return base_cmd.to_string();
    }
    let flags: Vec<String> = coramp_flags
        .iter()
        .map(|f| format!("--co-ramp {f}"))
        .collect();
    format!("{base_cmd} {}", flags.join(" "))
}

/// Ensures diagnostic exports are still flushed even when a baseline comparison
/// returns a failure status (#735).
pub fn should_write_diagnostics(_baseline_comparison_passed: bool) -> bool {
    true
}

/// Generates a unique artifact filename per target/run so multiple limits
/// artifacts never overwrite one another (#734).
pub fn unique_limits_artifact_name(prefix: &str, target: &str, index: usize, ext: &str) -> String {
    let safe_target: String = target
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    format!("{prefix}-{safe_target}-{index}.{ext}")
}

/// Rejects zero fixed steps consistently in both normal and dry-run modes (#729).
pub fn validate_fixed_step(step: usize, _dry_run: bool) -> Result<usize, String> {
    if step == 0 {
        return Err("fixed step must be greater than zero".into());
    }
    Ok(step)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn includes_coramp_flags_and_preserves_diagnostics() {
        assert_eq!(
            format_repro_command("testkit limits run", &["items=2x"]),
            "testkit limits run --co-ramp items=2x",
        );
        assert!(should_write_diagnostics(false));
    }

    #[test]
    fn avoids_artifact_overwrite_and_rejects_zero_step_in_dry_run() {
        let a = unique_limits_artifact_name("limits", "transfer", 0, "json");
        let b = unique_limits_artifact_name("limits", "transfer", 1, "json");
        assert_ne!(a, b);
        assert!(validate_fixed_step(0, true).is_err());
        assert!(validate_fixed_step(0, false).is_err());
    }
}
