//! Limits baseline protection, ASCII byte override validation, co-ramp conflict
//! detection, and fixed-step failure reporting (#733, #732, #731, #730).

/// Only permits overwriting a saved baseline when the budget check succeeded (#733).
pub fn should_save_baseline(budget_passed: bool) -> bool {
    budget_passed
}

/// Validates that a byte override string contains only ASCII characters (#732).
pub fn validate_ascii_byte_override(raw: &str) -> Result<&str, String> {
    if !raw.is_ascii() {
        return Err(format!("byte override '{raw}' must contain only ASCII characters"));
    }
    Ok(raw)
}

/// Rejects scalar overrides that target a parameter already being co-ramped (#731).
pub fn check_scalar_vs_coramp_conflict(
    scalar_override_param: &str,
    coramped_params: &[&str],
) -> Result<(), String> {
    if coramped_params.iter().any(|p| *p == scalar_override_param) {
        return Err(format!(
            "scalar override for '{scalar_override_param}' conflicts with co-ramped parameter"
        ));
    }
    Ok(())
}

/// Reports the actual first failing fixed-step input value rather than a
/// shifted or last-passing value (#730).
pub fn first_failed_fixed_step_input(results: &[(usize, bool)]) -> Option<usize> {
    results.iter().find(|&&(_, passed)| !passed).map(|&(input, _)| input)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protects_baseline_on_budget_failure() {
        assert!(!should_save_baseline(false));
        assert!(should_save_baseline(true));
    }

    #[test]
    fn rejects_non_ascii_byte_override() {
        assert!(validate_ascii_byte_override("cafe\u{00e9}").is_err());
        assert!(validate_ascii_byte_override("deadbeef").is_ok());
    }

    #[test]
    fn rejects_scalar_override_targeting_coramp_and_reports_first_failure() {
        assert!(check_scalar_vs_coramp_conflict("len", &["len", "count"]).is_err());
        assert_eq!(
            first_failed_fixed_step_input(&[(10, true), (20, false), (30, false)]),
            Some(20),
        );
    }
}
