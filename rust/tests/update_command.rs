use std::cell::RefCell;
use std::collections::HashMap;
use std::fs;
use std::io::{self, Cursor, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use jira::args;
use jira::commands::update::{OPTIONS, UpdateEnv, run};
use jira::ctx::{
    Ctx, Http, Invocation, Platform, RawResponse, Request, RunResult, Runner, SendError,
};
use jira::update::install::Replace;
use jira::update::release::{REPO, asset_url};
use sha2::{Digest, Sha256};

const TARGET: &str = "x86_64-unknown-linux-musl";
const ASSET: &str = "jira-x86_64-unknown-linux-musl.tar.gz";
const LATEST: &str = "https://github.com/hungnb94/jira-cli/releases/latest";

type Sent = (String, bool, Vec<(String, String)>);
type Reply = Result<(u16, Vec<(String, String)>, Vec<u8>), String>;

#[derive(Default)]
struct FakeHttp {
    replies: HashMap<String, Reply>,
    sent: RefCell<Vec<Sent>>,
}

impl FakeHttp {
    fn reply(mut self, url: &str, status: u16, location: Option<&str>, body: &[u8]) -> Self {
        let headers = location
            .map(|value| vec![("Location".to_string(), value.to_string())])
            .unwrap_or_default();
        self.replies
            .insert(url.to_string(), Ok((status, headers, body.to_vec())));
        self
    }

    fn fail(mut self, url: &str) -> Self {
        self.replies
            .insert(url.to_string(), Err(format!("GET {url} failed: offline")));
        self
    }

    fn latest(self, tag: &str) -> Self {
        let tag_url = format!("https://github.com/{REPO}/releases/tag/{tag}");
        self.reply(LATEST, 302, Some(&tag_url), b"")
            .reply(&tag_url, 200, None, b"<html>")
    }

    fn release(self, tag: &str, binary: &[u8]) -> Self {
        let archive = tar_gz(binary);
        let sums = format!("{}  {ASSET}\n", hex(&Sha256::digest(&archive)));
        self.release_with(tag, &archive, &sums)
    }

    fn release_with(self, tag: &str, archive: &[u8], sums: &str) -> Self {
        let redirected = format!("https://release-assets.githubusercontent.com/{tag}/asset?sig=1");
        self.reply(&asset_url(tag, ASSET), 302, Some(&redirected), b"")
            .reply(&redirected, 200, None, archive)
            .reply(&asset_url(tag, "SHA256SUMS"), 200, None, sums.as_bytes())
    }
}

impl Http for FakeHttp {
    fn send(&self, request: Request) -> Result<RawResponse, SendError> {
        let headers = request
            .headers
            .iter()
            .map(|(name, value)| (name.to_string(), value.to_string()))
            .collect();
        self.sent
            .borrow_mut()
            .push((request.url.to_string(), request.basic.is_some(), headers));
        match self.replies.get(request.url) {
            None => Ok(RawResponse {
                status: 404,
                headers: Vec::new(),
                body: Box::new(io::empty()),
            }),
            Some(Err(message)) => Err(message.clone().into()),
            Some(Ok((status, headers, body))) => Ok(RawResponse {
                status: *status,
                headers: headers.clone(),
                body: Box::new(Cursor::new(body.clone())),
            }),
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn tar_gz(binary: &[u8]) -> Vec<u8> {
    let mut builder = tar::Builder::new(Vec::new());
    let mut header = tar::Header::new_gnu();
    header.set_size(binary.len() as u64);
    header.set_mode(0o755);
    header.set_cksum();
    builder.append_data(&mut header, "jira", binary).unwrap();
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    gz.write_all(&builder.into_inner().unwrap()).unwrap();
    gz.finish().unwrap()
}

struct NoRunner;

impl Runner for NoRunner {
    fn run(&self, _invocation: &Invocation) -> io::Result<RunResult> {
        panic!("update must not run child processes");
    }
}

fn temp_dir() -> PathBuf {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "jat-update-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

struct Outcome {
    code: i32,
    out: String,
    err: String,
}

fn run_update(http: &FakeHttp, exe: &Path, current: &str, argv: &[&str]) -> Outcome {
    let argv: Vec<String> = argv.iter().map(|arg| arg.to_string()).collect();
    let parsed = args::parse(&argv, OPTIONS).unwrap();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let mut input = io::empty();
    let code = {
        let mut ctx = Ctx {
            out: &mut out,
            err: &mut err,
            env: &|name| panic!("update must not read the environment ({name})"),
            input: &mut input,
            stdin_is_tty: false,
            runner: &NoRunner,
            http,
            platform: Platform::Linux,
        };
        let env = UpdateEnv {
            current,
            target: TARGET,
            exe,
            replace: Replace::InPlace,
        };
        run(&parsed, &mut ctx, &env)
    };
    Outcome {
        code,
        out: String::from_utf8(out).unwrap(),
        err: String::from_utf8(err).unwrap(),
    }
}

fn exe_in(dir: &Path) -> PathBuf {
    let exe = dir.join("jira");
    fs::write(&exe, "old").unwrap();
    exe
}

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn assert_only_github_without_credentials(http: &FakeHttp) {
    for (url, basic, headers) in http.sent.borrow().iter() {
        let host = url
            .strip_prefix("https://")
            .unwrap_or("")
            .split('/')
            .next()
            .unwrap();
        assert!(
            host == "github.com" || host.ends_with(".githubusercontent.com"),
            "{url}"
        );
        assert!(!basic, "{url} carried basic auth");
        assert!(
            headers
                .iter()
                .all(|(name, _)| !name.eq_ignore_ascii_case("authorization")),
            "{url}"
        );
    }
}

fn assert_kept(dir: &Path, exe: &Path, outcome: &Outcome) {
    assert_ne!(outcome.code, 0, "{}", outcome.err);
    assert_eq!(fs::read(exe).unwrap(), b"old");
    assert_eq!(names(dir), ["jira"]);
}

#[test]
fn installs_the_latest_version_from_github_without_credentials() {
    let dir = temp_dir();
    let exe = exe_in(&dir);
    let http = FakeHttp::default()
        .latest("0.7.0")
        .release("0.7.0", b"new-binary");
    let outcome = run_update(&http, &exe, "0.6.0", &["update"]);
    assert_eq!(
        (outcome.code, outcome.out.as_str()),
        (0, "updated 0.6.0 → 0.7.0\n")
    );
    assert_eq!(fs::read(&exe).unwrap(), b"new-binary");
    assert_eq!(names(&dir), ["jira"]);
    assert_only_github_without_credentials(&http);
}

#[test]
fn already_up_to_date_changes_nothing_and_downloads_nothing() {
    let dir = temp_dir();
    let exe = exe_in(&dir);
    let http = FakeHttp::default().latest("0.6.0");
    let outcome = run_update(&http, &exe, "0.6.0", &["update"]);
    assert_eq!(
        (outcome.code, outcome.out.as_str()),
        (0, "already up to date (0.6.0)\n")
    );
    assert_eq!(fs::read(&exe).unwrap(), b"old");
    assert_eq!(http.sent.borrow().len(), 2);
}

#[test]
fn a_build_newer_than_the_latest_release_says_so_and_changes_nothing() {
    let dir = temp_dir();
    let exe = exe_in(&dir);
    let http = FakeHttp::default().latest("0.5.0");
    let outcome = run_update(&http, &exe, "0.6.0", &["update"]);
    assert_eq!(
        (outcome.code, outcome.out.as_str()),
        (
            0,
            "jira 0.6.0 is newer than the latest release 0.5.0; nothing to do\n"
        )
    );
    assert_eq!(fs::read(&exe).unwrap(), b"old");
    assert_eq!(http.sent.borrow().len(), 2);
}

#[test]
fn check_with_a_version_is_rejected_without_any_request() {
    let dir = temp_dir();
    let exe = exe_in(&dir);
    let http = FakeHttp::default();
    let outcome = run_update(&http, &exe, "0.6.0", &["update", "1.2.0", "--check"]);
    assert_eq!(
        (outcome.code, outcome.err.as_str()),
        (1, "jira: --check does not take a version\n")
    );
    assert!(http.sent.borrow().is_empty());
}

#[test]
fn check_exits_10_when_a_newer_version_exists_and_changes_nothing() {
    let dir = temp_dir();
    let exe = exe_in(&dir);
    let http = FakeHttp::default().latest("0.7.0");
    let outcome = run_update(&http, &exe, "0.6.0", &["update", "--check"]);
    assert_eq!(
        (outcome.code, outcome.out.as_str()),
        (10, "installed: 0.6.0\nlatest: 0.7.0\n")
    );
    assert_eq!(fs::read(&exe).unwrap(), b"old");
    assert_only_github_without_credentials(&http);
}

#[test]
fn check_exits_0_when_current_and_1_on_a_network_error() {
    let dir = temp_dir();
    let exe = exe_in(&dir);
    let current = run_update(
        &FakeHttp::default().latest("0.6.0"),
        &exe,
        "0.6.0",
        &["update", "--check"],
    );
    assert_eq!(
        (current.code, current.out.as_str()),
        (0, "installed: 0.6.0\nlatest: 0.6.0\n")
    );
    let offline = FakeHttp::default().fail(LATEST);
    let failed = run_update(&offline, &exe, "0.6.0", &["update", "--check"]);
    assert_eq!(failed.code, 1);
    assert!(failed.err.contains("offline"), "{}", failed.err);
}

#[test]
fn installs_an_exact_newer_version() {
    let dir = temp_dir();
    let exe = exe_in(&dir);
    let http = FakeHttp::default().release("1.2.0", b"v120");
    let outcome = run_update(&http, &exe, "0.6.0", &["update", "1.2.0"]);
    assert_eq!(
        (outcome.code, outcome.out.as_str()),
        (0, "updated 0.6.0 → 1.2.0\n")
    );
    assert_eq!(fs::read(&exe).unwrap(), b"v120");
}

#[test]
fn a_version_that_does_not_exist_fails_and_keeps_the_binary() {
    let dir = temp_dir();
    let exe = exe_in(&dir);
    let outcome = run_update(&FakeHttp::default(), &exe, "0.6.0", &["update", "9.9.9"]);
    assert_kept(&dir, &exe, &outcome);
    assert!(outcome.err.contains("HTTP 404"), "{}", outcome.err);
}

#[test]
fn an_invalid_version_is_rejected() {
    let dir = temp_dir();
    let exe = exe_in(&dir);
    let outcome = run_update(&FakeHttp::default(), &exe, "0.6.0", &["update", "latest"]);
    assert_kept(&dir, &exe, &outcome);
}

#[test]
fn an_older_version_needs_force() {
    let dir = temp_dir();
    let exe = exe_in(&dir);
    let http = FakeHttp::default().release("0.5.0", b"v050");
    let refused = run_update(&http, &exe, "0.6.0", &["update", "0.5.0"]);
    assert_kept(&dir, &exe, &refused);
    assert!(refused.err.contains("--force"), "{}", refused.err);
    assert!(http.sent.borrow().is_empty());

    let forced = run_update(&http, &exe, "0.6.0", &["update", "0.5.0", "--force"]);
    assert_eq!(forced.code, 0, "{}", forced.err);
    assert!(
        forced.out.contains("downgrading 0.6.0 → 0.5.0"),
        "{}",
        forced.out
    );
    assert_eq!(fs::read(&exe).unwrap(), b"v050");
}

#[test]
fn a_checksum_mismatch_keeps_the_binary() {
    let dir = temp_dir();
    let exe = exe_in(&dir);
    let sums = format!("{}  {ASSET}\n", "0".repeat(64));
    let http = FakeHttp::default()
        .latest("0.7.0")
        .release_with("0.7.0", &tar_gz(b"new"), &sums);
    let outcome = run_update(&http, &exe, "0.6.0", &["update"]);
    assert_kept(&dir, &exe, &outcome);
    assert!(outcome.err.contains("checksum mismatch"), "{}", outcome.err);
}

#[test]
fn a_missing_sums_line_keeps_the_binary() {
    let dir = temp_dir();
    let exe = exe_in(&dir);
    let http = FakeHttp::default().latest("0.7.0").release_with(
        "0.7.0",
        &tar_gz(b"new"),
        &format!("{}  other.zip\n", "0".repeat(64)),
    );
    let outcome = run_update(&http, &exe, "0.6.0", &["update"]);
    assert_kept(&dir, &exe, &outcome);
    assert!(outcome.err.contains("no line for"), "{}", outcome.err);
}

#[test]
fn a_failed_download_keeps_the_binary() {
    let dir = temp_dir();
    let exe = exe_in(&dir);
    let http = FakeHttp::default()
        .latest("0.7.0")
        .reply(&asset_url("0.7.0", "SHA256SUMS"), 200, None, b"")
        .fail(&asset_url("0.7.0", ASSET));
    let outcome = run_update(&http, &exe, "0.6.0", &["update"]);
    assert_kept(&dir, &exe, &outcome);
    assert!(outcome.err.contains("offline"), "{}", outcome.err);
}

#[test]
fn a_redirect_to_another_host_is_refused() {
    let dir = temp_dir();
    let exe = exe_in(&dir);
    let http = FakeHttp::default()
        .latest("0.7.0")
        .reply(&asset_url("0.7.0", "SHA256SUMS"), 200, None, b"")
        .reply(
            &asset_url("0.7.0", ASSET),
            302,
            Some("https://evil.com/jat"),
            b"",
        );
    let outcome = run_update(&http, &exe, "0.6.0", &["update"]);
    assert_kept(&dir, &exe, &outcome);
    assert!(outcome.err.contains("evil.com"), "{}", outcome.err);
    assert!(
        http.sent
            .borrow()
            .iter()
            .all(|(url, _, _)| !url.contains("evil.com"))
    );
}

#[cfg(unix)]
#[test]
fn an_unwritable_directory_fails_naming_the_path() {
    use std::os::unix::fs::PermissionsExt;
    let dir = temp_dir();
    let exe = exe_in(&dir);
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o555)).unwrap();
    let probe_writable = fs::File::create(dir.join("probe")).is_ok();
    let http = FakeHttp::default().latest("0.7.0").release("0.7.0", b"new");
    let outcome = run_update(&http, &exe, "0.6.0", &["update"]);
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
    if probe_writable {
        return;
    }
    assert_ne!(outcome.code, 0);
    assert!(
        outcome.err.contains(&dir.display().to_string()),
        "{}",
        outcome.err
    );
    assert_eq!(fs::read(&exe).unwrap(), b"old");
}
