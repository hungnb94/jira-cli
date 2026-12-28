use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use jira::jira_client::{HttpError, RequestError};
use jira::upload::{MAX_FILES_PER_REQUEST, explain_upload_error, open_upload_files};

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "jat-upload-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self, name: &str) -> String {
        self.0.join(name).display().to_string()
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn message<T>(result: Result<T, String>) -> String {
    result.err().expect("expected an error")
}

#[test]
fn opens_each_path_with_its_name_and_size() {
    let dir = TempDir::new();
    fs::write(dir.path("crash.log"), "boom").unwrap();
    fs::write(dir.path("screen.png"), "png!!").unwrap();
    let files = open_upload_files(&[dir.path("crash.log"), dir.path("screen.png")]).unwrap();
    let seen: Vec<(String, u64, String)> = files
        .iter()
        .map(|f| (f.name.clone(), f.size, fs::read_to_string(&f.path).unwrap()))
        .collect();
    assert_eq!(
        seen,
        vec![
            ("crash.log".to_string(), 4, "boom".to_string()),
            ("screen.png".to_string(), 5, "png!!".to_string()),
        ]
    );
}

#[test]
fn rejects_an_empty_file_list() {
    assert_eq!(message(open_upload_files(&[])), "No files to upload");
}

#[test]
fn rejects_more_files_than_one_jira_request_accepts_before_any_stat() {
    let dir = TempDir::new();
    let missing = vec![dir.path("missing"); MAX_FILES_PER_REQUEST + 1];
    assert_eq!(
        message(open_upload_files(&missing)),
        "Too many files: 61. Jira accepts at most 60 per upload."
    );
}

#[test]
fn names_a_path_that_does_not_exist() {
    let dir = TempDir::new();
    let missing = dir.path("missing.log");
    assert_eq!(
        message(open_upload_files(std::slice::from_ref(&missing))),
        format!("File not found: {missing}")
    );
}

#[test]
fn a_file_used_as_a_directory_is_not_found() {
    let dir = TempDir::new();
    fs::write(dir.path("a.txt"), "a").unwrap();
    let below = dir.0.join("a.txt").join("b").display().to_string();
    assert_eq!(
        message(open_upload_files(std::slice::from_ref(&below))),
        format!("File not found: {below}")
    );
}

#[test]
fn names_a_path_that_is_not_a_regular_file() {
    let dir = TempDir::new();
    let sub = dir.path("sub");
    fs::create_dir(&sub).unwrap();
    assert_eq!(
        message(open_upload_files(std::slice::from_ref(&sub))),
        format!("Not a regular file: {sub}")
    );
}

#[test]
fn checks_paths_in_order() {
    let dir = TempDir::new();
    let sub = dir.path("sub");
    fs::create_dir(&sub).unwrap();
    let missing = dir.path("missing");
    assert_eq!(
        message(open_upload_files(&[sub.clone(), missing])),
        format!("Not a regular file: {sub}")
    );
}

#[cfg(unix)]
#[test]
fn follows_symlinks_to_regular_files() {
    let dir = TempDir::new();
    fs::write(dir.path("target.log"), "abc").unwrap();
    std::os::unix::fs::symlink(dir.path("target.log"), dir.path("link.log")).unwrap();
    let files = open_upload_files(&[dir.path("link.log")]).unwrap();
    assert_eq!((files[0].name.as_str(), files[0].size), ("link.log", 3));
}

fn http_error(status: u16, detail: Option<&str>) -> RequestError {
    RequestError::Http(HttpError {
        method: "POST".to_string(),
        status,
        url: "https://acme.atlassian.net/rest/api/3/issue/PROJ-1/attachments".to_string(),
        detail: detail.map(str::to_string),
    })
}

const URL: &str = "https://acme.atlassian.net/rest/api/3/issue/PROJ-1/attachments";

#[test]
fn explains_the_documented_upload_failures() {
    let cases = [
        (
            403,
            "no permission to attach files to PROJ-1. The account needs the Browse Projects and Create attachments permissions, and a scoped API token needs write:jira-work (or write:attachment:jira).",
        ),
        (404, "PROJ-1 was not found, or this account cannot see it."),
        (
            413,
            "a file is larger than the site's attachment size limit, or PROJ-1 has reached its attachment limit.",
        ),
    ];
    for (status, cause) in cases {
        assert_eq!(
            explain_upload_error(http_error(status, None), "PROJ-1"),
            format!("Upload failed: {cause} (POST {URL} -> HTTP {status})")
        );
    }
}

#[test]
fn explains_a_401_caused_by_a_token_without_the_write_scope() {
    assert_eq!(
        explain_upload_error(
            http_error(401, Some("Unauthorized; SCOPE does not match")),
            "PROJ-1"
        ),
        format!(
            "Upload failed: the API token lacks the write:jira-work scope needed to attach files to PROJ-1. Create a token with it and run jira auth login. (POST {URL} -> HTTP 401: Unauthorized; SCOPE does not match)"
        )
    );
}

#[test]
fn explains_a_401_without_a_scope_hint_as_a_rejected_token() {
    assert_eq!(
        explain_upload_error(http_error(401, None), "PROJ-1"),
        format!(
            "Upload failed: the API token was rejected (expired, revoked, or missing write:jira-work). Create a new token and run jira auth login. (POST {URL} -> HTTP 401)"
        )
    );
}

#[test]
fn passes_other_errors_through_unchanged() {
    assert_eq!(
        explain_upload_error(http_error(500, Some("boom")), "PROJ-1"),
        format!("POST {URL} -> HTTP 500: boom")
    );
    assert_eq!(
        explain_upload_error(RequestError::Other("socket hang up".to_string()), "PROJ-1"),
        "socket hang up"
    );
}

#[cfg(unix)]
#[test]
fn names_a_stat_failure_by_its_errno_code() {
    let dir = TempDir::new();
    std::os::unix::fs::symlink(dir.path("loop.log"), dir.path("loop.log")).unwrap();
    let path = dir.path("loop.log");
    assert_eq!(
        message(open_upload_files(std::slice::from_ref(&path))),
        format!("Cannot read {path}: ELOOP")
    );
}
