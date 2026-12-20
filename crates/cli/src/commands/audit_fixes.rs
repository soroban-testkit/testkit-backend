//! Audit baseline key deduplication, Unicode-aware single-char globbing,
//! SARIF relative URI encoding, and traversal error preservation
//! (#752, #751, #750, #747).

use std::collections::BTreeSet;

/// Deduplicates audit baseline keys across different source ranges by keying
/// on `(rule_id, file_path, fingerprint)` (#752).
pub fn deduplicate_baseline_keys(
    entries: &[(&str, &str, &str)],
) -> Vec<(String, String, String)> {
    let set: BTreeSet<(String, String, String)> = entries
        .iter()
        .map(|&(r, p, f)| (r.to_string(), p.to_string(), f.to_string()))
        .collect();
    set.into_iter().collect()
}

/// Matches a filename against a glob containing `?` by Unicode scalar (`char`)
/// rather than raw UTF-8 byte length (#751).
pub fn matches_unicode_single_char_glob(pattern: &str, candidate: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let c: Vec<char> = candidate.chars().collect();
    if p.len() != c.len() {
        return false;
    }
    p.iter().zip(c.iter()).all(|(&pc, &cc)| pc == '?' || pc == cc)
}

/// Encodes a file path as a relative SARIF artifact URI (`/` separators and
/// percent-encoding for spaces and reserved characters) (#750).
pub fn encode_sarif_relative_uri(path: &str) -> String {
    let normalized = path.replace('\\', "/");
    let trimmed = normalized.trim_start_matches("./").trim_start_matches('/');
    let mut out = String::with_capacity(trimmed.len());
    for byte in trimmed.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => {
                out.push(byte as char);
            }
            _ => {
                out.push_str(&format!("%{byte:02X}"));
            }
        }
    }
    out
}

/// Keeps traversal errors visible even when file filters matched zero files (#747).
pub fn collect_visible_traversal_errors(
    matched_files: usize,
    traversal_errors: &[String],
) -> Vec<String> {
    let _ = matched_files;
    traversal_errors.to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deduplicates_baseline_keys_and_matches_unicode_glob() {
        let deduped = deduplicate_baseline_keys(&[
            ("R1", "src/lib.rs", "fp1"),
            ("R1", "src/lib.rs", "fp1"),
        ]);
        assert_eq!(deduped.len(), 1);
        assert!(matches_unicode_single_char_glob("caf?.rs", "café.rs"));
    }

    #[test]
    fn encodes_sarif_relative_uri_and_preserves_traversal_errors() {
        assert_eq!(
            encode_sarif_relative_uri("./src/my contract.rs"),
            "src/my%20contract.rs"
        );
        let errs = vec!["permission denied: /secret".to_string()];
        assert_eq!(collect_visible_traversal_errors(0, &errs), errs);
    }
}
