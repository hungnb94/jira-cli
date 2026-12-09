const MAX_NAME_LENGTH: usize = 120;

/// Port of `safeFileName` in `src/safe-name.ts`. Node replaces per UTF-16 unit, so a character
/// outside the BMP becomes two underscores.
pub fn safe_file_name(id: &str, filename: &str) -> String {
    let base = filename.rsplit(['/', '\\']).next().unwrap_or_default();
    let replaced: String = base
        .chars()
        .flat_map(|c| {
            let safe = c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-');
            let replacement = if safe { c } else { '_' };
            std::iter::repeat_n(replacement, if safe { 1 } else { c.len_utf16() })
        })
        .collect();
    let trimmed = replaced.trim_start_matches('.');
    let cleaned = &trimmed[trimmed.len().saturating_sub(MAX_NAME_LENGTH)..];
    let name = if cleaned.is_empty() {
        "attachment"
    } else {
        cleaned
    };
    format!("{id}_{name}")
}

/// Replaces control characters as `printable` does in `src/safe-name.ts`.
pub fn printable(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { '?' } else { c })
        .collect()
}
