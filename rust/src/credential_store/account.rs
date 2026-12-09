use super::StoreError;

/// `SAFE_VALUE` in `src/credential-store/account.ts`: `/^[A-Za-z0-9._@+=/-]+$/`. Values reach
/// `security -i`, which parses its stdin as a command line.
fn is_safe(value: &str) -> bool {
    !value.is_empty()
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._@+=/-".contains(&byte))
}

pub fn assert_safe(label: &str, value: &str) -> Result<(), StoreError> {
    if is_safe(value) {
        Ok(())
    } else {
        Err(StoreError::Failed(format!(
            "{label} contains unsupported characters"
        )))
    }
}
