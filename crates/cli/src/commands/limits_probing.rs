//! Limits budget headroom reporting, explicit ramp-value probing, fixed-length
//! ABI byte overrides, and clean-file counting in text audit summaries
//! (#745, #744, #741, #740).

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BudgetHeadroom {
    pub limit: u64,
    pub used: u64,
    pub remaining: i128,
}

/// Computes remaining headroom (`limit - used`) against a resource budget (#744).
pub fn compute_budget_headroom(limit: u64, used: u64) -> BudgetHeadroom {
    BudgetHeadroom {
        limit,
        used,
        remaining: i128::from(limit) - i128::from(used),
    }
}

/// Parses an explicit comma-separated list of ramp values (e.g. `"1,5,10,50"`) (#740).
pub fn parse_explicit_ramp_values(raw: &str) -> Result<Vec<usize>, String> {
    let mut values = Vec::new();
    for part in raw.split(',') {
        let trimmed = part.trim();
        if trimmed.is_empty() {
            continue;
        }
        let parsed: usize = trimmed
            .parse()
            .map_err(|_| format!("invalid ramp value '{trimmed}'"))?;
        values.push(parsed);
    }
    if values.is_empty() {
        return Err("explicit ramp value list must contain at least one value".into());
    }
    Ok(values)
}

/// Counts clean files (`scanned - files_with_findings`) for the text audit summary (#745).
pub fn count_clean_audit_files(total_scanned: usize, files_with_findings: usize) -> usize {
    total_scanned.saturating_sub(files_with_findings)
}

/// Validates a fixed-length byte override matching a `BytesN<N>` ABI parameter (#741).
pub fn parse_fixed_length_byte_override(hex: &str, expected_len: usize) -> Result<Vec<u8>, String> {
    let trimmed = hex.trim().strip_prefix("0x").unwrap_or(hex.trim());
    if trimmed.len() != expected_len * 2 {
        return Err(format!(
            "expected {} hex chars ({} bytes), got {}",
            expected_len * 2,
            expected_len,
            trimmed.len()
        ));
    }
    let mut bytes = Vec::with_capacity(expected_len);
    for i in (0..trimmed.len()).step_by(2) {
        let b = u8::from_str_radix(&trimmed[i..i + 2], 16)
            .map_err(|_| format!("invalid hex byte at offset {i}"))?;
        bytes.push(b);
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_headroom_and_parses_ramp_values() {
        assert_eq!(compute_budget_headroom(1_000, 750).remaining, 250);
        assert_eq!(compute_budget_headroom(1_000, 1_200).remaining, -200);
        assert_eq!(
            parse_explicit_ramp_values("1, 5, 25, 100").unwrap(),
            vec![1, 5, 25, 100]
        );
    }

    #[test]
    fn counts_clean_files_and_validates_fixed_length_bytes() {
        assert_eq!(count_clean_audit_files(10, 3), 7);
        assert_eq!(
            parse_fixed_length_byte_override("0xdeadbeef", 4).unwrap(),
            vec![0xde, 0xad, 0xbe, 0xef]
        );
        assert!(parse_fixed_length_byte_override("dead", 4).is_err());
    }
}
