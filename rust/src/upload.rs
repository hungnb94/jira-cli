use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use crate::jira_client::RequestError;

pub const MAX_FILES_PER_REQUEST: usize = 60;

pub struct UploadFile {
    pub path: PathBuf,
    pub name: String,
    pub size: u64,
}

/// Port of `openUploadFiles` in `src/upload.ts`: every path is checked before anything is sent.
pub fn open_upload_files(paths: &[String]) -> Result<Vec<UploadFile>, String> {
    if paths.is_empty() {
        return Err("No files to upload".to_string());
    }
    if paths.len() > MAX_FILES_PER_REQUEST {
        return Err(format!(
            "Too many files: {}. Jira accepts at most {MAX_FILES_PER_REQUEST} per upload.",
            paths.len()
        ));
    }
    paths
        .iter()
        .map(|path| {
            let info = fs::metadata(path).map_err(|error| match error.kind() {
                ErrorKind::NotFound | ErrorKind::NotADirectory => {
                    format!("File not found: {path}")
                }
                ErrorKind::PermissionDenied => format!("Cannot read {path}: EACCES"),
                _ => match error.raw_os_error().and_then(errno_name) {
                    Some(code) => format!("Cannot read {path}: {code}"),
                    None => format!("Cannot read {path}: {error}"),
                },
            })?;
            if !info.is_file() {
                return Err(format!("Not a regular file: {path}"));
            }
            Ok(UploadFile {
                path: PathBuf::from(path),
                name: Path::new(path)
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                size: info.len(),
            })
        })
        .collect()
}

/// Node reports stat failures by errno name (`error.code`), so name the codes stat can return.
#[cfg(unix)]
fn errno_name(code: i32) -> Option<&'static str> {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    const TABLE: &[(i32, &str)] = &[
        (1, "EPERM"),
        (5, "EIO"),
        (12, "ENOMEM"),
        (13, "EACCES"),
        (36, "ENAMETOOLONG"),
        (40, "ELOOP"),
        (75, "EOVERFLOW"),
    ];
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    const TABLE: &[(i32, &str)] = &[
        (1, "EPERM"),
        (5, "EIO"),
        (12, "ENOMEM"),
        (13, "EACCES"),
        (62, "ELOOP"),
        (63, "ENAMETOOLONG"),
        (84, "EOVERFLOW"),
    ];
    TABLE
        .iter()
        .find(|(raw, _)| *raw == code)
        .map(|(_, name)| *name)
}

#[cfg(not(unix))]
fn errno_name(_code: i32) -> Option<&'static str> {
    None
}

fn upload_error_cause(status: u16, key: &str, detail: Option<&str>) -> Option<String> {
    Some(match status {
        401 if detail.is_some_and(|detail| detail.to_lowercase().contains("scope")) => format!(
            "the API token lacks the write:jira-work scope needed to attach files to {key}. \
             Create a token with it and run jira auth login."
        ),
        401 => "the API token was rejected (expired, revoked, or missing write:jira-work). \
                Create a new token and run jira auth login."
            .to_string(),
        403 => format!(
            "no permission to attach files to {key}. The account needs the Browse Projects and \
             Create attachments permissions, and a scoped API token needs write:jira-work (or \
             write:attachment:jira)."
        ),
        404 => format!("{key} was not found, or this account cannot see it."),
        413 => format!(
            "a file is larger than the site's attachment size limit, or {key} has reached its \
             attachment limit."
        ),
        _ => return None,
    })
}

pub fn explain_upload_error(error: RequestError, key: &str) -> String {
    match &error {
        RequestError::Http(http) => {
            match upload_error_cause(http.status, key, http.detail.as_deref()) {
                Some(cause) => format!("Upload failed: {cause} ({http})"),
                None => error.to_string(),
            }
        }
        RequestError::Other(message) => message.clone(),
    }
}
