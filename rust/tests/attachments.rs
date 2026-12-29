use std::cell::RefCell;
use std::collections::HashMap;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use jira::ctx::{
    Ctx, Http, Invocation, Platform, RawResponse, Request, RunResult, Runner, SendError,
};
use serde_json::{Value, json};

const ACCOUNT: &str = "me@example.com";
const API: &str = "https://acme.atlassian.net";
const MEDIA: &str = "https://api.media.atlassian.com/file";

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "jat-attachments-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn logged_in() -> Self {
        let dir = Self::new();
        let jira = dir.0.join("jira");
        fs::create_dir_all(&jira).unwrap();
        let config = json!({
            "site": "acme.atlassian.net",
            "email": ACCOUNT,
            "apiBase": API,
            "store": "file",
        });
        fs::write(jira.join("config.json"), config.to_string()).unwrap();
        fs::write(
            jira.join("token.json"),
            format!("{{\"accounts\":{{\"{ACCOUNT}\":\"secret-token\"}}}}\n"),
        )
        .unwrap();
        dir
    }

    fn out(&self) -> PathBuf {
        self.0.join("out")
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct NoRunner;

impl Runner for NoRunner {
    fn run(&self, _invocation: &Invocation) -> io::Result<RunResult> {
        unreachable!("the file store runs no process")
    }
}

/// Stands in for Jira like `stubJira` in test/cli-attachments.test.ts.
struct FakeJira {
    attachments: Value,
    bodies: HashMap<&'static str, &'static str>,
    urls: RefCell<Vec<String>>,
}

fn jira(attachments: Value) -> FakeJira {
    FakeJira {
        attachments,
        bodies: HashMap::from([("10", "log body"), ("11", "png body")]),
        urls: RefCell::default(),
    }
}

fn reply(status: u16, headers: &[(&str, &str)], body: String) -> RawResponse {
    RawResponse {
        status,
        headers: headers
            .iter()
            .map(|(name, value)| (name.to_string(), value.to_string()))
            .collect(),
        body: Box::new(io::Cursor::new(body.into_bytes())),
    }
}

impl Http for FakeJira {
    fn send(&self, request: Request) -> Result<RawResponse, SendError> {
        let url = request.url;
        self.urls.borrow_mut().push(url.to_string());
        if url == format!("{API}/rest/api/3/issue/PROJ-1?fields=attachment") {
            let body = json!({"fields": {"attachment": self.attachments}}).to_string();
            return Ok(reply(200, &[("content-type", "application/json")], body));
        }
        if let Some(id) = url.strip_prefix(&format!("{API}/rest/api/3/attachment/content/")) {
            let location = format!("{MEDIA}/{id}");
            return Ok(reply(302, &[("location", &location)], String::new()));
        }
        if let Some(body) = url
            .strip_prefix(&format!("{MEDIA}/"))
            .and_then(|id| self.bodies.get(id))
        {
            return Ok(reply(200, &[], body.to_string()));
        }
        Ok(reply(404, &[], String::new()))
    }
}

fn attachments() -> Value {
    json!([
        {"id": 10, "filename": "crash.log", "size": 512, "mimeType": "text/plain", "created": "2026-01-01T00:00:00.000Z"},
        {"id": 11, "filename": "screen.png", "size": 2048, "mimeType": "image/png", "created": "2026-01-02T00:00:00.000Z"},
    ])
}

fn run(dir: &TempDir, http: &dyn Http, args: &[&str]) -> (i32, String, String) {
    let config_home = dir.0.display().to_string();
    let env = move |name: &str| match name {
        "XDG_CONFIG_HOME" => Some(config_home.clone()),
        "HOME" | "USERPROFILE" => Some("/nonexistent-home".to_string()),
        _ => None,
    };
    let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
    let mut out = Vec::new();
    let mut err = Vec::new();
    let mut input = io::Cursor::new(Vec::new());
    let mut ctx = Ctx {
        out: &mut out,
        err: &mut err,
        env: &env,
        input: &mut input,
        stdin_is_tty: false,
        runner: &NoRunner,
        http,
        platform: Platform::Linux,
    };
    let code = jira::run_with(&args, &mut ctx);
    (
        code,
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap(),
    )
}

fn outcome(code: i32, out: &str, err: &str) -> (i32, String, String) {
    (code, out.to_string(), err.to_string())
}

fn path_text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

#[test]
fn list_prints_one_row_per_attachment() {
    let dir = TempDir::logged_in();
    assert_eq!(
        run(
            &dir,
            &jira(attachments()),
            &["attachment", "list", "proj-1"]
        ),
        outcome(
            0,
            "10\t512 B\ttext/plain\tcrash.log\n11\t2.0 KB\timage/png\tscreen.png\n",
            ""
        )
    );
}

#[test]
fn list_json_prints_the_attachments_as_json() {
    let dir = TempDir::logged_in();
    let expected = "[\n  {\n    \"id\": \"11\",\n    \"filename\": \"screen.png\",\n    \"size\": 2048,\n    \"mimeType\": \"image/png\",\n    \"created\": \"2026-01-02T00:00:00.000Z\"\n  }\n]\n";
    assert_eq!(
        run(
            &dir,
            &jira(attachments()),
            &["attachment", "list", "PROJ-1", "--json", "--filter", "png"]
        ),
        outcome(0, expected, "")
    );
}

#[test]
fn list_json_prints_an_empty_array() {
    let dir = TempDir::logged_in();
    assert_eq!(
        run(
            &dir,
            &jira(json!([])),
            &["attachment", "list", "PROJ-1", "--json"]
        ),
        outcome(0, "[]\n", "")
    );
}

#[test]
fn list_reports_an_issue_without_attachments() {
    let dir = TempDir::logged_in();
    assert_eq!(
        run(&dir, &jira(json!([])), &["attachment", "list", "PROJ-1"]),
        outcome(0, "PROJ-1 has no attachments.\n", "")
    );
}

#[test]
fn list_reports_when_the_filter_matches_nothing() {
    let dir = TempDir::logged_in();
    assert_eq!(
        run(
            &dir,
            &jira(attachments()),
            &["attachment", "list", "PROJ-1", "--filter", "mp4"]
        ),
        outcome(0, "PROJ-1: no matching attachments.\n", "")
    );
}

#[test]
fn list_rejects_an_invalid_issue_key_before_reading_the_config() {
    let dir = TempDir::new();
    assert_eq!(
        run(&dir, &jira(json!([])), &["attachment", "list", "not-a-key"]),
        outcome(1, "", "jira: Invalid Jira key: NOT-A-KEY\n")
    );
}

#[test]
fn list_reports_http_errors() {
    let dir = TempDir::logged_in();
    let (code, out, err) = run(&dir, &jira(json!([])), &["attachment", "list", "PROJ-2"]);
    assert_eq!((code, out.as_str()), (1, ""));
    assert_eq!(
        err,
        format!("jira: GET {API}/rest/api/3/issue/PROJ-2 -> HTTP 404\n")
    );
}

#[test]
fn get_downloads_the_attachments_into_out() {
    let dir = TempDir::logged_in();
    let out_dir = dir.out();
    let expected = format!(
        "downloaded  {}\ndownloaded  {}\n",
        path_text(&out_dir.join("10_crash.log")),
        path_text(&out_dir.join("11_screen.png"))
    );
    assert_eq!(
        run(
            &dir,
            &jira(attachments()),
            &["attachment", "get", "PROJ-1", "--out", &path_text(&out_dir)]
        ),
        outcome(0, &expected, "")
    );
    assert_eq!(
        fs::read_to_string(out_dir.join("10_crash.log")).unwrap(),
        "log body"
    );
}

#[test]
fn get_json_prints_the_download_results_as_json() {
    let dir = TempDir::logged_in();
    let out_dir = dir.out();
    let (code, out, err) = run(
        &dir,
        &jira(attachments()),
        &[
            "attachment",
            "get",
            "PROJ-1",
            "--out",
            &path_text(&out_dir),
            "--filter",
            "log",
            "--json",
        ],
    );
    assert_eq!((code, err.as_str()), (0, ""));
    let expected = format!(
        "[\n  {{\n    \"id\": \"10\",\n    \"filename\": \"crash.log\",\n    \"size\": 512,\n    \"mimeType\": \"text/plain\",\n    \"created\": \"2026-01-01T00:00:00.000Z\",\n    \"status\": \"downloaded\",\n    \"path\": {}\n  }}\n]\n",
        serde_json::to_string(&path_text(&out_dir.join("10_crash.log"))).unwrap()
    );
    assert_eq!(out, expected);
}

#[test]
fn get_reports_when_no_attachment_matches() {
    let dir = TempDir::logged_in();
    let out_dir = path_text(&dir.out());
    assert_eq!(
        run(
            &dir,
            &jira(attachments()),
            &[
                "attachment",
                "get",
                "PROJ-1",
                "--out",
                &out_dir,
                "--filter",
                "mp4"
            ]
        ),
        outcome(0, "PROJ-1: no matching attachments.\n", "")
    );
    assert!(!dir.out().exists());
}

#[test]
fn get_skips_attachments_above_max_size_and_exits_0() {
    let dir = TempDir::logged_in();
    let out_dir = dir.out();
    assert_eq!(
        run(
            &dir,
            &jira(attachments()),
            &[
                "attachment",
                "get",
                "PROJ-1",
                "--out",
                &path_text(&out_dir),
                "--max-size",
                "0.001"
            ]
        ),
        outcome(
            0,
            &format!("downloaded  {}\n", path_text(&out_dir.join("10_crash.log"))),
            "skipped     screen.png: size 2048 exceeds limit 1048\n"
        )
    );
}

#[test]
fn get_exits_1_when_a_download_fails() {
    let dir = TempDir::logged_in();
    let mut listed = attachments();
    listed
        .as_array_mut()
        .unwrap()
        .push(json!({"id": 12, "filename": "gone.txt", "size": 1}));
    let (code, _out, err) = run(
        &dir,
        &jira(listed),
        &[
            "attachment",
            "get",
            "PROJ-1",
            "--out",
            &path_text(&dir.out()),
        ],
    );
    assert_eq!(code, 1);
    assert_eq!(
        err,
        format!("failed      gone.txt: GET {MEDIA}/12 -> HTTP 404\n")
    );
}

#[test]
fn get_defaults_to_an_absolute_directory_named_after_the_key() {
    let dir = TempDir::logged_in();
    let out = run(
        &dir,
        &jira(json!([])),
        &["attachment", "get", "proj-1", "--json"],
    );
    assert_eq!(out, outcome(0, "[]\n", ""));
    let cwd = std::env::current_dir().unwrap();
    assert!(!cwd.join("PROJ-1").exists());
}

#[test]
fn get_rejects_an_invalid_issue_key_before_reading_the_config() {
    let dir = TempDir::new();
    assert_eq!(
        run(&dir, &jira(json!([])), &["attachment", "get", "bad"]),
        outcome(1, "", "jira: Invalid Jira key: BAD\n")
    );
}

#[test]
fn get_rejects_a_bad_max_size_before_reading_the_config() {
    let dir = TempDir::new();
    for max_size in ["0", "-1", "abc", "", "Infinity", "NaN"] {
        let flag = format!("--max-size={max_size}");
        assert_eq!(
            run(
                &dir,
                &jira(json!([])),
                &["attachment", "get", "PROJ-1", &flag]
            ),
            outcome(1, "", "jira: --max-size must be a positive number of MB\n"),
            "{max_size}"
        );
    }
}

#[test]
fn get_reads_max_size_like_javascript_number() {
    let dir = TempDir::logged_in();
    for max_size in [" 1e3 ", "0x10", "5"] {
        let flag = format!("--max-size={max_size}");
        let out_dir = path_text(&dir.out());
        assert_eq!(
            run(
                &dir,
                &jira(json!([])),
                &["attachment", "get", "PROJ-1", "--out", &out_dir, &flag]
            ),
            outcome(0, "PROJ-1: no matching attachments.\n", ""),
            "{max_size}"
        );
    }
}

#[test]
fn list_and_get_need_a_login() {
    let dir = TempDir::new();
    for command in ["list", "get"] {
        assert_eq!(
            run(&dir, &jira(json!([])), &["attachment", command, "PROJ-1"]),
            outcome(
                1,
                "",
                "jira: Not logged in. Run: jira auth login --site <name>.atlassian.net --email <email>\n"
            )
        );
    }
}

const CREATED: &str = r#"[
  {"id": "20", "filename": "a.log", "size": 3, "mimeType": "text/plain", "created": "2026-01-03T00:00:00.000Z", "self": "x"},
  {"id": "21", "filename": "b.png", "size": 4, "mimeType": "image/png", "created": "2026-01-03T00:00:00.000Z", "self": "y"}
]"#;

struct UploadSeen {
    method: String,
    url: String,
    body: String,
}

/// Stands in for Jira like `stubUpload` in test/cli-attachments.test.ts.
struct FakeUpload {
    status: u16,
    error_body: Option<&'static str>,
    requests: RefCell<Vec<UploadSeen>>,
}

fn upload_replying(status: u16, error_body: Option<&'static str>) -> FakeUpload {
    FakeUpload {
        status,
        error_body,
        requests: RefCell::default(),
    }
}

impl Http for FakeUpload {
    fn send(&self, request: Request) -> Result<RawResponse, SendError> {
        let mut body = String::new();
        if let Some(mut sent) = request.body {
            sent.reader.read_to_string(&mut body).unwrap();
        }
        self.requests.borrow_mut().push(UploadSeen {
            method: request.method.to_string(),
            url: request.url.to_string(),
            body,
        });
        Ok(match (self.status, self.error_body) {
            (200, _) => reply(
                200,
                &[("content-type", "application/json")],
                CREATED.to_string(),
            ),
            (status, Some(body)) => reply(
                status,
                &[("content-type", "application/json")],
                body.to_string(),
            ),
            (status, None) => reply(status, &[], String::new()),
        })
    }
}

fn upload_files(dir: &TempDir) -> [String; 2] {
    let paths = [dir.0.join("a.log"), dir.0.join("b.png")];
    fs::write(&paths[0], "aaa").unwrap();
    fs::write(&paths[1], "bbbb").unwrap();
    paths.map(|path| path_text(&path))
}

fn upload_args<'a>(key: &'a str, files: &'a [String], extra: &[&'a str]) -> Vec<&'a str> {
    let mut args = vec!["attachment", "upload", key];
    args.extend(files.iter().map(String::as_str));
    args.extend(extra);
    args
}

#[test]
fn upload_sends_every_file_in_one_request_and_prints_one_row_each() {
    let dir = TempDir::logged_in();
    let files = upload_files(&dir);
    let http = upload_replying(200, None);
    assert_eq!(
        run(&dir, &http, &upload_args("proj-1", &files, &[])),
        outcome(
            0,
            "20\t3 B\ttext/plain\ta.log\n21\t4 B\timage/png\tb.png\n",
            ""
        )
    );
    let requests = http.requests.borrow();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "POST");
    assert_eq!(
        requests[0].url,
        format!("{API}/rest/api/3/issue/PROJ-1/attachments")
    );
    let names: Vec<&str> = requests[0]
        .body
        .match_indices("filename=\"")
        .map(|(at, found)| {
            let rest = &requests[0].body[at + found.len()..];
            &rest[..rest.find('"').unwrap()]
        })
        .collect();
    assert_eq!(names, ["a.log", "b.png"]);
}

#[test]
fn upload_json_prints_the_created_attachments_in_the_list_shape() {
    let dir = TempDir::logged_in();
    let files = upload_files(&dir);
    let (code, out, err) = run(
        &dir,
        &upload_replying(200, None),
        &upload_args("PROJ-1", &files, &["--json"]),
    );
    assert_eq!((code, err.as_str()), (0, ""));
    let mut expected: Value = serde_json::from_str(CREATED).unwrap();
    for attachment in expected.as_array_mut().unwrap() {
        attachment.as_object_mut().unwrap().remove("self");
    }
    assert_eq!(serde_json::from_str::<Value>(&out).unwrap(), expected);
}

#[test]
fn upload_checks_every_path_before_sending_anything() {
    let dir = TempDir::logged_in();
    let [good, _] = upload_files(&dir);
    let missing = path_text(&dir.0.join("missing.log"));
    let http = upload_replying(200, None);
    assert_eq!(
        run(
            &dir,
            &http,
            &["attachment", "upload", "PROJ-1", &good, &missing]
        ),
        outcome(1, "", &format!("jira: File not found: {missing}\n"))
    );
    assert!(http.requests.borrow().is_empty());
}

#[test]
fn upload_explains_a_403_from_jira() {
    let dir = TempDir::logged_in();
    let files = upload_files(&dir);
    let (code, out, err) = run(
        &dir,
        &upload_replying(403, None),
        &upload_args("PROJ-1", &files, &[]),
    );
    assert_eq!((code, out.as_str()), (1, ""));
    assert!(err.starts_with("jira: Upload failed: no permission to attach files to PROJ-1. "));
    assert!(err.ends_with("HTTP 403)\n"));
}

#[test]
fn upload_explains_a_gateway_401_caused_by_a_read_only_token() {
    let dir = TempDir::logged_in();
    let files = upload_files(&dir);
    let http = upload_replying(
        401,
        Some(r#"{"code":401,"message":"Unauthorized; scope does not match"}"#),
    );
    let (code, _, err) = run(&dir, &http, &upload_args("PROJ-1", &files, &[]));
    assert_eq!(code, 1);
    assert!(err.starts_with(
        "jira: Upload failed: the API token lacks the write:jira-work scope needed to attach files to PROJ-1."
    ));
    assert!(err.ends_with("HTTP 401: Unauthorized; scope does not match)\n"));
}

#[test]
fn upload_needs_files_and_a_valid_key() {
    let dir = TempDir::logged_in();
    let http = upload_replying(200, None);
    assert_eq!(
        run(&dir, &http, &["attachment", "upload", "PROJ-1"]),
        outcome(1, "", "jira: No files to upload\n")
    );
    assert_eq!(
        run(&dir, &http, &["attachment", "upload", "nope", "a.log"]),
        outcome(1, "", "jira: Invalid Jira key: NOPE\n")
    );
    assert!(http.requests.borrow().is_empty());
}

#[test]
fn upload_checks_files_before_the_login() {
    let dir = TempDir::new();
    let missing = path_text(&dir.0.join("missing.log"));
    assert_eq!(
        run(
            &dir,
            &upload_replying(200, None),
            &["attachment", "upload", "PROJ-1", &missing]
        ),
        outcome(1, "", &format!("jira: File not found: {missing}\n"))
    );
    let [good, _] = upload_files(&dir);
    assert_eq!(
        run(
            &dir,
            &upload_replying(200, None),
            &["attachment", "upload", "PROJ-1", &good]
        ),
        outcome(
            1,
            "",
            "jira: Not logged in. Run: jira auth login --site <name>.atlassian.net --email <email>\n"
        )
    );
}

#[test]
fn upload_dry_run_lists_the_files_without_a_login_or_a_request() {
    let dir = TempDir::new();
    let files = upload_files(&dir);
    let http = upload_replying(200, None);
    let size = |path: &String| fs::metadata(path).unwrap().len();
    let name = |path: &String| path_text(Path::new(Path::new(path).file_name().unwrap()));
    let expected = format!(
        "POST /rest/api/3/issue/PROJ-1/attachments\nfile: {} ({} bytes)\nfile: {} ({} bytes)\n",
        name(&files[0]),
        size(&files[0]),
        name(&files[1]),
        size(&files[1]),
    );
    assert_eq!(
        run(&dir, &http, &upload_args("proj-1", &files, &["--dry-run"])),
        outcome(0, &expected, "")
    );
}
