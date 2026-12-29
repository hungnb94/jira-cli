use std::collections::HashMap;
use std::fs;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use jira::api::attachments::Attachment;
use jira::download::{
    AttachmentSource, DownloadOptions, DownloadStatus, download_attachments, select_attachments,
};
use serde_json::json;

struct FakeSource {
    attachments: Vec<Attachment>,
    bodies: HashMap<String, String>,
}

impl AttachmentSource for FakeSource {
    fn list_attachments(&self, _key: &str) -> Result<Vec<Attachment>, String> {
        Ok(self.attachments.clone())
    }

    fn open_attachment(&self, id: &str) -> Result<Box<dyn Read>, String> {
        match self.bodies.get(id) {
            Some(body) => Ok(Box::new(Cursor::new(body.clone().into_bytes()))),
            None => Err(format!("HTTP 404 for {id}")),
        }
    }
}

fn attachment(id: &str, filename: &str, size: u64) -> Attachment {
    serde_json::from_value(json!({"id": id, "filename": filename, "size": size})).unwrap()
}

fn source(attachments: Vec<Attachment>, bodies: &[(&str, &str)]) -> FakeSource {
    FakeSource {
        attachments,
        bodies: bodies
            .iter()
            .map(|(id, body)| (id.to_string(), body.to_string()))
            .collect(),
    }
}

fn temp_dir() -> PathBuf {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "jat-download-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn entries(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn options<'a>(
    out_dir: &'a Path,
    filter: Option<&'static str>,
    max_bytes: f64,
) -> DownloadOptions<'a> {
    DownloadOptions {
        out_dir,
        filter,
        max_bytes,
    }
}

#[test]
fn downloads_matching_attachments_with_private_permissions() {
    let out_dir = temp_dir().join("PROJ-1");
    let client = source(
        vec![
            attachment("1", "crash.log", 5),
            attachment("2", "screen.png", 3),
        ],
        &[("1", "hello"), ("2", "png")],
    );
    let results =
        download_attachments(&client, "PROJ-1", &options(&out_dir, Some("LOG"), 100.0)).unwrap();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].status, DownloadStatus::Downloaded);
    let path = results[0].path.clone().unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "hello");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(
            fs::metadata(&out_dir).unwrap().permissions().mode() & 0o777,
            0o700
        );
    }
}

#[test]
fn creates_no_directory_when_nothing_matches() {
    let out_dir = temp_dir().join("PROJ-1");
    let client = source(vec![attachment("1", "a.txt", 1)], &[("1", "a")]);
    let results =
        download_attachments(&client, "PROJ-1", &options(&out_dir, Some("zip"), 10.0)).unwrap();
    assert!(results.is_empty());
    assert!(!out_dir.exists());
}

#[cfg(unix)]
#[test]
fn keeps_the_permissions_of_an_existing_directory() {
    use std::os::unix::fs::PermissionsExt;
    let out_dir = temp_dir();
    fs::set_permissions(&out_dir, fs::Permissions::from_mode(0o755)).unwrap();
    let client = source(vec![attachment("1", "a.txt", 1)], &[("1", "a")]);
    download_attachments(&client, "PROJ-1", &options(&out_dir, None, 10.0)).unwrap();
    assert_eq!(
        fs::metadata(&out_dir).unwrap().permissions().mode() & 0o777,
        0o755
    );
}

#[test]
fn filter_matches_substrings_without_case() {
    let all = vec![attachment("1", "Crash.LOG", 1), attachment("2", "b.png", 1)];
    let ids: Vec<String> = select_attachments(all.clone(), Some("h.l"))
        .into_iter()
        .map(|a| a.id)
        .collect();
    assert_eq!(ids, ["1"]);
    assert_eq!(select_attachments(all, None).len(), 2);
}

#[test]
fn skips_attachments_whose_declared_size_exceeds_the_limit() {
    let out_dir = temp_dir();
    let client = source(vec![attachment("1", "big.mp4", 1000)], &[("1", "x")]);
    let results = download_attachments(&client, "PROJ-1", &options(&out_dir, None, 10.0)).unwrap();
    assert_eq!(results[0].status, DownloadStatus::Skipped);
    assert_eq!(
        results[0].reason.as_deref(),
        Some("size 1000 exceeds limit 10")
    );
    assert!(entries(&out_dir).is_empty());
}

#[test]
fn compares_a_numeric_string_size_like_javascript() {
    let out_dir = temp_dir();
    let big: Attachment =
        serde_json::from_value(json!({"id": "1", "filename": "big.mp4", "size": "5000"})).unwrap();
    let client = source(vec![big], &[("1", "x")]);
    let results = download_attachments(&client, "PROJ-1", &options(&out_dir, None, 10.0)).unwrap();
    assert_eq!(results[0].status, DownloadStatus::Skipped);
    assert_eq!(
        results[0].reason.as_deref(),
        Some("size 5000 exceeds limit 10")
    );
}

#[test]
fn prints_a_float_size_like_javascript() {
    let out_dir = temp_dir();
    let big: Attachment =
        serde_json::from_value(json!({"id": "1", "filename": "big.mp4", "size": 1.5e9})).unwrap();
    let client = source(vec![big], &[("1", "x")]);
    let results = download_attachments(&client, "PROJ-1", &options(&out_dir, None, 10.0)).unwrap();
    assert_eq!(
        results[0].reason.as_deref(),
        Some("size 1500000000 exceeds limit 10")
    );
}

#[test]
fn aborts_and_removes_the_file_when_the_body_is_larger_than_declared() {
    let out_dir = temp_dir();
    let body = "x".repeat(50);
    let client = source(vec![attachment("1", "lie.bin", 1)], &[("1", &body)]);
    let results = download_attachments(&client, "PROJ-1", &options(&out_dir, None, 10.0)).unwrap();
    assert_eq!(results[0].status, DownloadStatus::Failed);
    assert_eq!(
        results[0].reason.as_deref(),
        Some("download exceeds limit 10 bytes")
    );
    assert!(entries(&out_dir).is_empty());
}

#[test]
fn accepts_a_body_exactly_at_the_limit() {
    let out_dir = temp_dir();
    let client = source(vec![attachment("1", "a.bin", 4)], &[("1", "four")]);
    let results = download_attachments(&client, "PROJ-1", &options(&out_dir, None, 4.0)).unwrap();
    assert_eq!(results[0].status, DownloadStatus::Downloaded);
}

#[test]
fn does_not_overwrite_an_existing_file() {
    let out_dir = temp_dir();
    fs::write(out_dir.join("1_a.txt"), "old").unwrap();
    let client = source(vec![attachment("1", "a.txt", 3)], &[("1", "new")]);
    let results = download_attachments(&client, "PROJ-1", &options(&out_dir, None, 10.0)).unwrap();
    assert_eq!(results[0].status, DownloadStatus::Exists);
    assert_eq!(fs::read_to_string(out_dir.join("1_a.txt")).unwrap(), "old");
}

#[test]
fn reports_a_failed_download_without_leaving_a_partial_file() {
    let out_dir = temp_dir();
    let client = source(vec![attachment("9", "gone.txt", 3)], &[]);
    let results = download_attachments(&client, "PROJ-1", &options(&out_dir, None, 10.0)).unwrap();
    assert_eq!(results[0].status, DownloadStatus::Failed);
    assert_eq!(results[0].reason.as_deref(), Some("HTTP 404 for 9"));
    assert!(entries(&out_dir).is_empty());
}

#[test]
fn writes_traversal_names_inside_the_output_directory_only() {
    let out_dir = temp_dir();
    let client = source(vec![attachment("1", "../../escape.sh", 2)], &[("1", "hi")]);
    let results = download_attachments(&client, "PROJ-1", &options(&out_dir, None, 10.0)).unwrap();
    assert_eq!(
        results[0].path.as_deref(),
        Some(out_dir.join("1_escape.sh").to_string_lossy().as_ref())
    );
}

#[test]
fn replaces_a_stale_part_file_left_by_an_interrupted_run() {
    let out_dir = temp_dir();
    fs::write(out_dir.join("1_a.txt.part"), "trunc").unwrap();
    let client = source(vec![attachment("1", "a.txt", 4)], &[("1", "full")]);
    let results = download_attachments(&client, "PROJ-1", &options(&out_dir, None, 10.0)).unwrap();
    assert_eq!(results[0].status, DownloadStatus::Downloaded);
    assert_eq!(
        fs::read_to_string(results[0].path.as_ref().unwrap()).unwrap(),
        "full"
    );
    assert_eq!(entries(&out_dir), ["1_a.txt"]);
}

#[cfg(unix)]
#[test]
fn keeps_going_and_reports_failed_when_a_file_cannot_be_created() {
    use std::os::unix::fs::PermissionsExt;
    let out_dir = temp_dir();
    fs::set_permissions(&out_dir, fs::Permissions::from_mode(0o500)).unwrap();
    let client = source(
        vec![attachment("1", "a.txt", 1), attachment("2", "b.txt", 1)],
        &[("1", "a"), ("2", "b")],
    );
    let results = download_attachments(&client, "PROJ-1", &options(&out_dir, None, 10.0));
    fs::set_permissions(&out_dir, fs::Permissions::from_mode(0o700)).unwrap();
    let results = results.unwrap();
    let statuses: Vec<DownloadStatus> = results.iter().map(|r| r.status).collect();
    assert_eq!(statuses, [DownloadStatus::Failed, DownloadStatus::Failed]);
    assert!(
        results[0]
            .reason
            .as_deref()
            .unwrap()
            .contains("Permission denied")
    );
}

#[test]
fn results_serialize_with_node_key_order() {
    let out_dir = temp_dir();
    let listed: Attachment = serde_json::from_value(json!({
        "id": 7, "created": "c", "mimeType": "text/plain", "size": 2, "filename": "a.txt"
    }))
    .unwrap();
    let skipped = attachment("8", "b.txt", 99);
    let client = source(vec![listed, skipped], &[("7", "hi")]);
    let results = download_attachments(&client, "PROJ-1", &options(&out_dir, None, 10.0)).unwrap();
    let path = out_dir.join("7_a.txt").to_string_lossy().into_owned();
    let expected = format!(
        "[{{\"id\":\"7\",\"filename\":\"a.txt\",\"size\":2,\"mimeType\":\"text/plain\",\"created\":\"c\",\"status\":\"downloaded\",\"path\":{}}},{{\"id\":\"8\",\"filename\":\"b.txt\",\"size\":99,\"status\":\"skipped\",\"reason\":\"size 99 exceeds limit 10\"}}]",
        serde_json::to_string(&path).unwrap()
    );
    assert_eq!(serde_json::to_string(&results).unwrap(), expected);
}
