//! Audit rule catalog identity, baseline preservation on empty filtered scans,
//! real zero scanned count on incomplete audits, and rampable ABI input
//! discovery (#749, #748, #746, #743).

/// Normalizes a selectable audit rule identifier to its canonical catalog ID (#749).
pub fn canonical_audit_rule_id(raw: &str) -> String {
    raw.trim().to_ascii_lowercase().replace('_', "-")
}

/// Prevents an empty filtered scan from erasing an existing audit baseline (#748).
pub fn should_update_audit_baseline(matched_files: usize, filter_active: bool) -> bool {
    !(filter_active && matched_files == 0)
}

/// Preserves an actual zero scanned-file count on incomplete audits rather than
/// substituting a fallback or omitting the field (#746).
pub fn report_incomplete_audit_scanned_count(scanned_files: usize) -> usize {
    scanned_files
}

/// Returns parameter names whose ABI types support limits ramping (#743).
pub fn list_rampable_contract_inputs<'a>(params: &[(&'a str, &'a str)]) -> Vec<&'a str> {
    params
        .iter()
        .filter(|&&(_, ty)| matches!(ty, "Bytes" | "String" | "Vec" | "Map" | "u32" | "u64" | "i128"))
        .map(|&(name, _)| name)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_rule_ids_and_guards_empty_filtered_baseline() {
        assert_eq!(canonical_audit_rule_id("Missing_Auth"), "missing-auth");
        assert!(!should_update_audit_baseline(0, true));
        assert!(should_update_audit_baseline(3, true));
    }

    #[test]
    fn preserves_zero_scanned_count_and_lists_rampable_inputs() {
        assert_eq!(report_incomplete_audit_scanned_count(0), 0);
        let rampable = list_rampable_contract_inputs(&[
            ("recipients", "Vec"),
            ("admin", "Address"),
            ("payload", "Bytes"),
        ]);
        assert_eq!(rampable, vec!["recipients", "payload"]);
    }
}
