use std::cell::RefCell;
use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use jat::ctx::{Ctx, Http, Invocation, Platform, RawResponse, Request, RunResult, Runner};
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
        let jat = dir.0.join("jat");
        fs::create_dir_all(&jat).unwrap();
        let config = json!({
            "site": "acme.atlassian.net",
            "email": ACCOUNT,
            "apiBase": API,
            "store": "file",
        });
        fs::write(jat.join("config.json"), config.to_string()).unwrap();
        fs::write(
            jat.join("token.json"),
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
    fn send(&self, request: &Request) -> Result<RawResponse, String> {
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
    let code = jat::run_with(&args, &mut ctx);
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
        run(&dir, &jira(attachments()), &["list", "proj-1"]),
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
            &["list", "PROJ-1", "--json", "--filter", "png"]
        ),
        outcome(0, expected, "")
    );
}

#[test]
fn list_json_prints_an_empty_array() {
    let dir = TempDir::logged_in();
    assert_eq!(
        run(&dir, &jira(json!([])), &["list", "PROJ-1", "--json"]),
        outcome(0, "[]\n", "")
    );
}

#[test]
fn list_reports_an_issue_without_attachments() {
    let dir = TempDir::logged_in();
    assert_eq!(
        run(&dir, &jira(json!([])), &["list", "PROJ-1"]),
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
            &["list", "PROJ-1", "--filter", "mp4"]
        ),
        outcome(0, "PROJ-1: no matching attachments.\n", "")
    );
}

#[test]
fn list_rejects_an_invalid_issue_key_before_reading_the_config() {
    let dir = TempDir::new();
    assert_eq!(
        run(&dir, &jira(json!([])), &["list", "not-a-key"]),
        outcome(1, "", "jat: Invalid Jira key: NOT-A-KEY\n")
    );
}

#[test]
fn list_reports_http_errors() {
    let dir = TempDir::logged_in();
    let (code, out, err) = run(&dir, &jira(json!([])), &["list", "PROJ-2"]);
    assert_eq!((code, out.as_str()), (1, ""));
    assert_eq!(
        err,
        format!("jat: GET {API}/rest/api/3/issue/PROJ-2 -> HTTP 404\n")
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
            &["get", "PROJ-1", "--out", &path_text(&out_dir)]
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
            &["get", "PROJ-1", "--out", &out_dir, "--filter", "mp4"]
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
        &["get", "PROJ-1", "--out", &path_text(&dir.out())],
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
    let out = run(&dir, &jira(json!([])), &["get", "proj-1", "--json"]);
    assert_eq!(out, outcome(0, "[]\n", ""));
    let cwd = std::env::current_dir().unwrap();
    assert!(!cwd.join("PROJ-1").exists());
}

#[test]
fn get_rejects_an_invalid_issue_key_before_reading_the_config() {
    let dir = TempDir::new();
    assert_eq!(
        run(&dir, &jira(json!([])), &["get", "bad"]),
        outcome(1, "", "jat: Invalid Jira key: BAD\n")
    );
}

#[test]
fn get_rejects_a_bad_max_size_before_reading_the_config() {
    let dir = TempDir::new();
    for max_size in ["0", "-1", "abc", "", "Infinity", "NaN"] {
        let flag = format!("--max-size={max_size}");
        assert_eq!(
            run(&dir, &jira(json!([])), &["get", "PROJ-1", &flag]),
            outcome(1, "", "jat: --max-size must be a positive number of MB\n"),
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
                &["get", "PROJ-1", "--out", &out_dir, &flag]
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
            run(&dir, &jira(json!([])), &[command, "PROJ-1"]),
            outcome(
                1,
                "",
                "jat: Not logged in. Run: jat auth login --site <name>.atlassian.net --email <email>\n"
            )
        );
    }
}
