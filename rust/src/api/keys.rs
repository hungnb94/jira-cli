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
pub(crate) fn is_id(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}

/// Transitions are never looked up by name; the error says where the id comes from.
pub fn check_transition_id(id: &str, issue: &str) -> Result<(), String> {
    if is_id(id) {
        Ok(())
    } else {
        Err(format!(
            "transition must be an ID; run: jira transition list {issue}"
        ))
    }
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

/// What `issue get` accepts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IssueRef {
    KeyOrId(String),
    /// The ARI names the cloud, which must be the one of the login.
    Ari {
        cloud_id: String,
        issue_id: String,
    },
}

impl IssueRef {
    pub fn parse(text: &str) -> Result<Self, String> {
        if !text.starts_with("ari:") {
            return issue_key_or_id(text).map(Self::KeyOrId);
        }
        text.strip_prefix("ari:cloud:jira:")
            .and_then(|rest| rest.split_once(":issue/"))
            .filter(|(cloud_id, issue_id)| {
                !cloud_id.is_empty() && !cloud_id.contains([':', '/']) && is_id(issue_id)
            })
            .map(|(cloud_id, issue_id)| Self::Ari {
                cloud_id: cloud_id.to_string(),
                issue_id: issue_id.to_string(),
            })
            .ok_or_else(|| format!("Unsupported ARI: {text}"))
    }

    /// The issue as it goes into a request path.
    pub fn id_or_key(&self) -> &str {
        match self {
            Self::KeyOrId(id_or_key) => id_or_key,
            Self::Ari { issue_id, .. } => issue_id,
        }
    }
}
