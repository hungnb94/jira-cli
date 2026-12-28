/// `^[A-Z][A-Z0-9_]+-\d+$`.
pub fn check_issue_key(key: &str) -> Result<(), String> {
    let valid = key.split_once('-').is_some_and(|(project, number)| {
        let mut project = project.bytes();
        project
            .next()
            .is_some_and(|first| first.is_ascii_uppercase())
            && project.len() > 0
            && project
                .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit() || byte == b'_')
            && !number.is_empty()
            && number.bytes().all(|byte| byte.is_ascii_digit())
    });
    if valid {
        Ok(())
    } else {
        Err(format!("Invalid Jira key: {key}"))
    }
}

/// Whether `text` is a numeric id.
fn is_id(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}

pub fn check_attachment_id(id: &str) -> Result<(), String> {
    if is_id(id) {
        Ok(())
    } else {
        Err(format!("Invalid attachment id: {id}"))
    }
}

/// A numeric id, or a key, which is written in capitals.
pub fn issue_key_or_id(text: &str) -> Result<String, String> {
    if is_id(text) {
        return Ok(text.to_string());
    }
    let key = text.to_uppercase();
    check_issue_key(&key)?;
    Ok(key)
}
