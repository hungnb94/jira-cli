use std::cell::RefCell;
use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use jat::ctx::{Ctx, Http, HttpResponse, Invocation, Platform, RunResult, Runner};

const ACCOUNT: &str = "me@example.com";

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("jat-auth-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn jat_dir(&self) -> PathBuf {
        self.0.join("jat")
    }

    fn write_config(&self, store: Option<&str>, silent_read: Option<bool>) {
        let mut config = serde_json::json!({
            "site": "acme.atlassian.net",
            "email": ACCOUNT,
            "apiBase": "https://acme.atlassian.net",
        });
        if let Some(store) = store {
            config["store"] = store.into();
        }
        if let Some(silent_read) = silent_read {
            config["silentRead"] = silent_read.into();
        }
        fs::create_dir_all(self.jat_dir()).unwrap();
        fs::write(self.jat_dir().join("config.json"), config.to_string()).unwrap();
    }

    fn write_token(&self) {
        fs::write(
            self.jat_dir().join("token.json"),
            format!("{{\"accounts\":{{\"{ACCOUNT}\":\"secret-token\"}}}}\n"),
        )
        .unwrap();
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[derive(Default)]
struct FakeRunner {
    codes: RefCell<Vec<i32>>,
    calls: RefCell<Vec<Invocation>>,
}

impl Runner for FakeRunner {
    fn run(&self, invocation: &Invocation) -> io::Result<RunResult> {
        self.calls.borrow_mut().push(invocation.clone());
        Ok(RunResult {
            code: Some(self.codes.borrow_mut().remove(0)),
            stdout: String::new(),
            stderr: String::new(),
        })
    }
}

struct NoHttp;

impl Http for NoHttp {
    fn get(&self, _url: &str, _basic: Option<(&str, &str)>) -> Result<HttpResponse, String> {
        unreachable!("status and logout must not call HTTP")
    }
}

fn run_in(dir: &Path, runner: &FakeRunner, args: &[&str]) -> (i32, String, String) {
    let vars: HashMap<String, String> = HashMap::from([
        ("HOME".to_string(), "/nonexistent-home".to_string()),
        ("USERPROFILE".to_string(), "/nonexistent-home".to_string()),
        ("XDG_CONFIG_HOME".to_string(), dir.display().to_string()),
    ]);
    let env = move |name: &str| vars.get(name).cloned();
    let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
    let mut out = Vec::new();
    let mut err = Vec::new();
    let mut input = io::empty();
    let mut ctx = Ctx {
        out: &mut out,
        err: &mut err,
        env: &env,
        input: &mut input,
        stdin_is_tty: false,
        runner,
        http: &NoHttp,
        platform: Platform::Linux,
    };
    let code = jat::run_with(&args, &mut ctx);
    (
        code,
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap(),
    )
}

fn run(dir: &TempDir, args: &[&str]) -> (i32, String, String) {
    run_in(&dir.0, &FakeRunner::default(), args)
}

fn outcome(code: i32, out: &str, err: &str) -> (i32, String, String) {
    (code, out.to_string(), err.to_string())
}

#[test]
fn without_a_config_status_fails_and_logout_succeeds() {
    let dir = TempDir::new("none");
    assert_eq!(
        run(&dir, &["auth", "status"]),
        outcome(1, "Not logged in.\n", "")
    );
    assert_eq!(
        run(&dir, &["auth", "logout"]),
        outcome(0, "Not logged in.\n", "")
    );
}

#[test]
fn an_unknown_store_exits_1() {
    let dir = TempDir::new("unknown");
    dir.write_config(Some("nope"), None);
    let expected = outcome(1, "", "jat: Unknown credential store: nope\n");
    assert_eq!(run(&dir, &["auth", "status"]), expected);
    assert_eq!(run(&dir, &["auth", "logout"]), expected);
}

#[test]
fn status_and_logout_use_the_file_store_recorded_at_login() {
    let dir = TempDir::new("file");
    dir.write_config(Some("file"), Some(true));
    dir.write_token();
    let token_path = dir.jat_dir().join("token.json");
    let status = |stored: &str| {
        format!(
            "site: acme.atlassian.net\nemail: {ACCOUNT}\napi: https://acme.atlassian.net\n\
             token store: plaintext file {}\nsilent read: yes\ntoken stored: {stored}\n",
            token_path.display()
        )
    };
    assert_eq!(
        run(&dir, &["auth", "status"]),
        outcome(0, &status("yes"), "")
    );
    assert_eq!(
        run(&dir, &["auth", "logout"]),
        outcome(
            0,
            &format!(
                "Token removed from plaintext file {}.\n",
                token_path.display()
            ),
            ""
        )
    );
    assert!(!token_path.exists());
    assert_eq!(
        run(&dir, &["auth", "status"]),
        outcome(1, &status("no"), "")
    );
    assert_eq!(
        run(&dir, &["auth", "logout"]),
        outcome(0, "No token was stored.\n", "")
    );
}

#[test]
fn a_config_without_a_store_uses_the_keychain_and_omits_silent_read() {
    let dir = TempDir::new("legacy");
    dir.write_config(None, None);
    let runner = FakeRunner {
        codes: RefCell::new(vec![0, 44]),
        ..FakeRunner::default()
    };
    assert_eq!(
        run_in(&dir.0, &runner, &["auth", "status"]),
        outcome(
            0,
            &format!(
                "site: acme.atlassian.net\nemail: {ACCOUNT}\napi: https://acme.atlassian.net\n\
                 token store: macOS Keychain\ntoken stored: yes\n"
            ),
            ""
        )
    );
    assert_eq!(
        run_in(&dir.0, &runner, &["auth", "logout"]),
        outcome(0, "No token was stored.\n", "")
    );
    let programs: Vec<_> = runner
        .calls
        .borrow()
        .iter()
        .map(|call| call.args[0].clone())
        .collect();
    assert_eq!(
        programs,
        ["find-generic-password", "delete-generic-password"]
    );
}

#[test]
fn jat_config_moves_the_config_but_not_the_token_file() {
    let dir = TempDir::new("jatconfig");
    dir.write_config(Some("file"), None);
    dir.write_token();
    let elsewhere = dir.0.join("elsewhere.json");
    fs::rename(dir.jat_dir().join("config.json"), &elsewhere).unwrap();
    let vars: HashMap<&str, String> = HashMap::from([
        ("XDG_CONFIG_HOME", dir.0.display().to_string()),
        ("JAT_CONFIG", elsewhere.display().to_string()),
    ]);
    let env = move |name: &str| vars.get(name).cloned();
    let mut out = Vec::new();
    let mut err = Vec::new();
    let mut input = io::empty();
    let runner = FakeRunner::default();
    let mut ctx = Ctx {
        out: &mut out,
        err: &mut err,
        env: &env,
        input: &mut input,
        stdin_is_tty: false,
        runner: &runner,
        http: &NoHttp,
        platform: Platform::Linux,
    };
    let args = ["auth".to_string(), "status".to_string()];
    assert_eq!(jat::run_with(&args, &mut ctx), 0);
    assert!(
        String::from_utf8(out)
            .unwrap()
            .ends_with("token stored: yes\n")
    );
}
