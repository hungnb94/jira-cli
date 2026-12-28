use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use jira::ctx::{
    Ctx, Http, HttpResponse, Invocation, Platform, RawResponse, Request, RunResult, Runner,
    SendError,
};

const ACCOUNT: &str = "me@example.com";

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("jat-auth-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn jira_dir(&self) -> PathBuf {
        self.0.join("jira")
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
        fs::create_dir_all(self.jira_dir()).unwrap();
        fs::write(self.jira_dir().join("config.json"), config.to_string()).unwrap();
    }

    fn write_token(&self) {
        fs::write(
            self.jira_dir().join("token.json"),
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
    fn send(&self, _request: Request) -> Result<RawResponse, SendError> {
        unreachable!("status and logout must not call HTTP")
    }
}

fn run_in(dir: &Path, runner: &dyn Runner, args: &[&str]) -> (i32, String, String) {
    run_full(dir, runner, &NoHttp, Platform::Linux, "", args)
}

fn run_full(
    dir: &Path,
    runner: &dyn Runner,
    http: &dyn Http,
    platform: Platform,
    stdin: &str,
    args: &[&str],
) -> (i32, String, String) {
    let vars: HashMap<String, String> = HashMap::from([
        ("HOME".to_string(), "/nonexistent-home".to_string()),
        ("USERPROFILE".to_string(), "/nonexistent-home".to_string()),
        ("XDG_CONFIG_HOME".to_string(), dir.display().to_string()),
    ]);
    let env = move |name: &str| vars.get(name).cloned();
    let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
    let mut out = Vec::new();
    let mut err = Vec::new();
    let mut input = io::Cursor::new(stdin.as_bytes().to_vec());
    let mut ctx = Ctx {
        out: &mut out,
        err: &mut err,
        env: &env,
        input: &mut input,
        stdin_is_tty: false,
        runner,
        http,
        platform,
    };
    let code = jira::run_with(&args, &mut ctx);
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
    let expected = outcome(1, "", "jira: Unknown credential store: nope\n");
    assert_eq!(run(&dir, &["auth", "status"]), expected);
    assert_eq!(run(&dir, &["auth", "logout"]), expected);
}

#[test]
fn status_and_logout_use_the_file_store_recorded_at_login() {
    let dir = TempDir::new("file");
    dir.write_config(Some("file"), Some(true));
    dir.write_token();
    let token_path = dir.jira_dir().join("token.json");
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
fn jira_config_moves_the_config_but_not_the_token_file() {
    let dir = TempDir::new("jatconfig");
    dir.write_config(Some("file"), None);
    dir.write_token();
    let elsewhere = dir.0.join("elsewhere.json");
    fs::rename(dir.jira_dir().join("config.json"), &elsewhere).unwrap();
    let vars: HashMap<&str, String> = HashMap::from([
        ("XDG_CONFIG_HOME", dir.0.display().to_string()),
        ("JIRA_CONFIG", elsewhere.display().to_string()),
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
    assert_eq!(jira::run_with(&args, &mut ctx), 0);
    assert!(
        String::from_utf8(out)
            .unwrap()
            .ends_with("token stored: yes\n")
    );
}

const TOKEN: &str = "tok-123";
const DIRECT: &str = "https://acme.atlassian.net/rest/api/3/myself";
const TENANT: &str = "https://acme.atlassian.net/_edge/tenant_info";
const NOT_A_TERMINAL: &str =
    "stdin is not a terminal; reading the token from the first line of stdin\n";
const TIP: &str =
    "Tip: add the agent skill with: npx skills add hungnb94/jira-cli --skill jira-attachments\n";
const LOGIN: [&str; 6] = [
    "auth",
    "login",
    "--site",
    "acme.atlassian.net",
    "--email",
    ACCOUNT,
];

type HttpCall = (String, Option<(String, String)>);

#[derive(Default)]
struct FakeHttp {
    responses: HashMap<String, Result<HttpResponse, String>>,
    calls: RefCell<Vec<HttpCall>>,
}

impl FakeHttp {
    fn with(mut self, url: &str, status: u16, body: &str) -> Self {
        self.responses.insert(
            url.to_string(),
            Ok(HttpResponse {
                status,
                body: body.to_string(),
            }),
        );
        self
    }

    fn urls(&self) -> Vec<String> {
        self.calls
            .borrow()
            .iter()
            .map(|(url, _)| url.clone())
            .collect()
    }
}

impl Http for FakeHttp {
    fn send(&self, request: Request) -> Result<RawResponse, SendError> {
        let url = request.url;
        assert_eq!(request.accept, "application/json");
        self.calls.borrow_mut().push((
            url.to_string(),
            request
                .basic
                .map(|(user, pass)| (user.to_string(), pass.to_string())),
        ));
        let response = self
            .responses
            .get(url)
            .cloned()
            .unwrap_or_else(|| Err(format!("unexpected GET {url}")))?;
        Ok(RawResponse {
            status: response.status,
            headers: Vec::new(),
            body: Box::new(io::Cursor::new(response.body.into_bytes())),
        })
    }
}

/// Answers each call with the next scripted result; `Err` is the kind of the spawn error.
#[derive(Default)]
struct ScriptedRunner {
    results: RefCell<VecDeque<Result<RunResult, io::ErrorKind>>>,
    calls: RefCell<Vec<Invocation>>,
}

impl ScriptedRunner {
    fn new(results: Vec<Result<RunResult, io::ErrorKind>>) -> Self {
        Self {
            results: RefCell::new(results.into()),
            calls: RefCell::default(),
        }
    }
}

fn exited(code: i32) -> Result<RunResult, io::ErrorKind> {
    Ok(RunResult {
        code: Some(code),
        stdout: String::new(),
        stderr: String::new(),
    })
}

impl Runner for ScriptedRunner {
    fn run(&self, invocation: &Invocation) -> io::Result<RunResult> {
        self.calls.borrow_mut().push(invocation.clone());
        let next = self
            .results
            .borrow_mut()
            .pop_front()
            .expect("unexpected run");
        next.map_err(io::Error::from)
    }
}

fn myself_ok() -> FakeHttp {
    FakeHttp::default().with(DIRECT, 200, r#"{"displayName":"Ann\u0007 Lee"}"#)
}

fn linux_login(dir: &TempDir, http: &FakeHttp, args: &[&str]) -> (i32, String, String) {
    let runner = ScriptedRunner::new(vec![Err(io::ErrorKind::NotFound)]);
    run_full(
        &dir.0,
        &runner,
        http,
        Platform::Linux,
        &format!("{TOKEN}\nsecond line\n"),
        args,
    )
}

fn read(path: PathBuf) -> String {
    fs::read_to_string(path).unwrap()
}

#[test]
fn login_on_linux_without_secret_tool_falls_back_to_the_file_store() {
    let dir = TempDir::new("login-linux");
    let http = myself_ok();
    let token_path = dir.jira_dir().join("token.json");
    let label = format!("plaintext file {}", token_path.display());
    assert_eq!(
        linux_login(&dir, &http, &LOGIN),
        outcome(
            0,
            &format!(
                "Logged in as Ann? Lee via https://acme.atlassian.net\nToken stored in {label}.\n{TIP}"
            ),
            &format!(
                "{NOT_A_TERMINAL}warning: Secret Service keyring is not available \
                 (secret-tool is not installed (package libsecret-tools)); stored the token in {label} instead.\n\
                 warning: any program running as your user can read the token from {label} without asking you.\n"
            ),
        )
    );
    assert_eq!(
        *http.calls.borrow(),
        [(
            DIRECT.to_string(),
            Some((ACCOUNT.to_string(), TOKEN.to_string()))
        )]
    );
    assert_eq!(
        read(token_path),
        format!("{{\"accounts\":{{\"{ACCOUNT}\":\"{TOKEN}\"}}}}\n")
    );
    assert_eq!(
        read(dir.jira_dir().join("config.json")),
        format!(
            "{{\n  \"site\": \"acme.atlassian.net\",\n  \"email\": \"{ACCOUNT}\",\n  \
             \"apiBase\": \"https://acme.atlassian.net\",\n  \"store\": \"file\",\n  \
             \"silentRead\": true\n}}\n"
        )
    );
}

#[test]
fn login_on_mac_stores_in_the_keychain_and_only_trusts_no_app_by_default() {
    for (extra, trust, silent_read) in [
        (None, " -T \"\"", false),
        (Some("--allow-silent-read"), "", true),
    ] {
        let dir = TempDir::new("login-mac");
        let runner = ScriptedRunner::new(vec![exited(44), exited(0), exited(0)]);
        let mut args = LOGIN.to_vec();
        args.extend(extra);
        let (code, out, err) = run_full(
            &dir.0,
            &runner,
            &myself_ok(),
            Platform::Mac,
            &format!("{TOKEN}\n"),
            &args,
        );
        assert_eq!(code, 0);
        assert_eq!(
            out,
            format!(
                "Logged in as Ann? Lee via https://acme.atlassian.net\nToken stored in macOS Keychain.\n{TIP}"
            )
        );
        let warning = if silent_read {
            "warning: any program running as your user can read the token from macOS Keychain without asking you.\n"
        } else {
            ""
        };
        assert_eq!(err, format!("{NOT_A_TERMINAL}{warning}"));
        let calls = runner.calls.borrow();
        assert_eq!(
            calls[1].stdin.as_deref(),
            Some(
                format!(
                    "add-generic-password -s \"jira-api-token\" -a \"{ACCOUNT}\"{trust} -w \"{TOKEN}\"\n"
                )
                .as_str()
            )
        );
        let config = read(dir.jira_dir().join("config.json"));
        assert!(config.contains("\"store\": \"keychain\""), "{config}");
        assert!(
            config.contains(&format!("\"silentRead\": {silent_read}")),
            "{config}"
        );
    }
}

#[test]
fn login_falls_back_to_the_gateway_when_the_site_rejects_the_token() {
    let dir = TempDir::new("login-gateway");
    let gateway = "https://api.atlassian.com/ex/jira/abc%2F1%20x";
    let http = FakeHttp::default()
        .with(DIRECT, 401, "")
        .with(TENANT, 200, r#"{"cloudId":"abc/1 x"}"#)
        .with(&format!("{gateway}/rest/api/3/myself"), 200, "{}");
    let (code, out, _) = linux_login(&dir, &http, &LOGIN);
    assert_eq!(code, 0);
    assert!(
        out.starts_with(&format!("Logged in as {ACCOUNT} via {gateway}\n")),
        "{out}"
    );
    let calls = http.calls.borrow();
    assert_eq!(calls[1], (TENANT.to_string(), None));
    assert_eq!(calls[2].1, Some((ACCOUNT.to_string(), TOKEN.to_string())));
    assert!(
        read(dir.jira_dir().join("config.json")).contains(&format!("\"apiBase\": \"{gateway}\""))
    );
}

#[test]
fn login_http_failures_exit_1_without_storing_anything() {
    let gateway = "https://api.atlassian.com/ex/jira/c1/rest/api/3/myself";
    let cases = [
        (
            FakeHttp::default().with(DIRECT, 500, "{}"),
            "jira: GET https://acme.atlassian.net/rest/api/3/myself -> HTTP 500\n".to_string(),
        ),
        (
            FakeHttp::default()
                .with(DIRECT, 403, "")
                .with(TENANT, 404, ""),
            "jira: Could not resolve cloudId for acme.atlassian.net (HTTP 404)\n".to_string(),
        ),
        (
            FakeHttp::default()
                .with(DIRECT, 403, "")
                .with(TENANT, 200, r#"{"cloudId":""}"#),
            "jira: Could not resolve cloudId for acme.atlassian.net\n".to_string(),
        ),
        (
            FakeHttp::default()
                .with(DIRECT, 401, "")
                .with(TENANT, 200, r#"{"cloudId":"c1"}"#)
                .with(gateway, 403, ""),
            "jira: Token rejected. Check the email, the token, and that it has scopes \
             read:jira-work and read:jira-user\n"
                .to_string(),
        ),
        (
            FakeHttp::default(),
            format!("jira: unexpected GET {DIRECT}\n"),
        ),
    ];
    for (http, expected) in cases {
        let dir = TempDir::new("login-http-fail");
        let runner = ScriptedRunner::default();
        let result = run_full(
            &dir.0,
            &runner,
            &http,
            Platform::Linux,
            &format!("{TOKEN}\n"),
            &LOGIN,
        );
        assert_eq!(
            result,
            outcome(1, "", &format!("{NOT_A_TERMINAL}{expected}"))
        );
        assert!(runner.calls.borrow().is_empty());
        assert!(!dir.jira_dir().exists());
    }
}

#[test]
fn login_checks_site_email_and_token_like_node() {
    let dir = TempDir::new("login-input");
    let http = myself_ok();
    let site_error = "jira: --site must look like <name>.atlassian.net\n";
    for args in [
        &["auth", "login", "--site", "example.com", "--email", ACCOUNT][..],
        &["auth", "login", "--email", ACCOUNT],
        &[
            "auth",
            "login",
            "--site",
            "a_b.atlassian.net",
            "--email",
            ACCOUNT,
        ],
    ] {
        assert_eq!(linux_login(&dir, &http, args), outcome(1, "", site_error));
    }
    for email in [
        "",
        "me",
        "me@example",
        "me@ex ample.com",
        "a@b@c.com",
        "\"me\"@x.com",
        "me@.com.",
    ] {
        let args = [
            "auth",
            "login",
            "--site",
            "acme.atlassian.net",
            "--email",
            email,
        ];
        assert_eq!(
            linux_login(&dir, &http, &args),
            outcome(1, "", "jira: --email is required\n"),
            "{email}"
        );
    }
    let runner = ScriptedRunner::default();
    assert_eq!(
        run_full(&dir.0, &runner, &http, Platform::Linux, "  \nx\n", &LOGIN),
        outcome(1, "", &format!("{NOT_A_TERMINAL}jira: Empty token\n"))
    );
    assert!(http.calls.borrow().is_empty());
}

#[test]
fn login_normalises_the_site_and_trims_the_email() {
    let dir = TempDir::new("login-normalise");
    let http = myself_ok();
    let args = [
        "auth",
        "login",
        "--site",
        "https://Acme.Atlassian.net/jira/software",
        "--email",
        "  me@example.com ",
    ];
    assert_eq!(linux_login(&dir, &http, &args).0, 0);
    assert_eq!(http.urls(), [DIRECT]);
    assert!(read(dir.jira_dir().join("config.json")).contains("\"email\": \"me@example.com\""));
}

#[test]
fn login_removes_the_previous_token_when_the_account_changes() {
    let dir = TempDir::new("login-previous");
    fs::create_dir_all(dir.jira_dir()).unwrap();
    fs::write(
        dir.jira_dir().join("config.json"),
        r#"{"site":"acme.atlassian.net","email":"old@example.com","apiBase":"https://acme.atlassian.net","store":"file"}"#,
    )
    .unwrap();
    fs::write(
        dir.jira_dir().join("token.json"),
        "{\"accounts\":{\"old@example.com\":\"old-token\"}}\n",
    )
    .unwrap();
    assert_eq!(linux_login(&dir, &myself_ok(), &LOGIN).0, 0);
    assert_eq!(
        read(dir.jira_dir().join("token.json")),
        format!("{{\"accounts\":{{\"{ACCOUNT}\":\"{TOKEN}\"}}}}\n")
    );
}

#[test]
fn login_ignores_a_previous_store_it_cannot_clean() {
    let dir = TempDir::new("login-previous-unknown");
    dir.write_config(Some("nope"), None);
    let (code, _, err) = linux_login(&dir, &myself_ok(), &LOGIN);
    assert_eq!(code, 0, "{err}");
    assert!(read(dir.jira_dir().join("config.json")).contains("\"store\": \"file\""));
}

#[test]
fn login_on_windows_accepts_allow_silent_read_and_always_warns() {
    let dir = TempDir::new("login-windows");
    let runner = ScriptedRunner::default();
    for extra in [None, Some("--allow-silent-read")] {
        let mut args = LOGIN.to_vec();
        args.extend(extra);
        *runner.results.borrow_mut() = VecDeque::from([Ok(RunResult {
            code: Some(0),
            stdout: "0a0b\n".to_string(),
            stderr: String::new(),
        })]);
        let (code, _, err) = run_full(
            &dir.0,
            &runner,
            &myself_ok(),
            Platform::Windows,
            &format!("{TOKEN}\n"),
            &args,
        );
        assert_eq!(code, 0, "{err}");
        assert!(err.ends_with("without asking you.\n"), "{err}");
        assert!(read(dir.jira_dir().join("config.json")).contains("\"store\": \"dpapi\""));
    }
}

const SECRET: &str = "Zx9-SECRET-token-4471";

type Scripted = Result<RunResult, io::ErrorKind>;

fn assert_hidden(what: &str, text: &str) {
    assert!(!text.contains(SECRET), "token leaked into {what}: {text}");
}

fn assert_no_leak(runner: &ScriptedRunner, (_, out, err): &(i32, String, String)) {
    assert_hidden("stdout", out);
    assert_hidden("stderr", err);
    for call in runner.calls.borrow().iter() {
        assert_hidden("a child program", &call.program);
        for arg in &call.args {
            assert_hidden("a child argument", arg);
        }
    }
}

fn login_with(
    dir: &TempDir,
    runner: &ScriptedRunner,
    http: &FakeHttp,
    platform: Platform,
    token: &str,
) -> (i32, String, String) {
    run_full(
        &dir.0,
        runner,
        http,
        platform,
        &format!("{token}\n"),
        &LOGIN,
    )
}

#[test]
fn the_token_never_reaches_argv_output_or_errors() {
    let dir = TempDir::new("leak-login-mac");
    let runner = ScriptedRunner::new(vec![exited(44), exited(0), exited(0)]);
    let result = login_with(&dir, &runner, &myself_ok(), Platform::Mac, SECRET);
    assert_eq!(result.0, 0);
    assert!(
        runner.calls.borrow()[1]
            .stdin
            .as_deref()
            .unwrap()
            .contains(SECRET)
    );
    assert_no_leak(&runner, &result);

    let dir = TempDir::new("leak-login-linux");
    let lookup = Ok(RunResult {
        code: Some(0),
        stdout: format!("{SECRET}\n"),
        stderr: String::new(),
    });
    let runner = ScriptedRunner::new(vec![exited(0), lookup]);
    let result = login_with(&dir, &runner, &myself_ok(), Platform::Linux, SECRET);
    assert_eq!(result.0, 0);
    assert_eq!(runner.calls.borrow()[0].stdin.as_deref(), Some(SECRET));
    assert_no_leak(&runner, &result);

    let store_failures: [(Platform, Vec<Scripted>, &str); 4] = [
        (Platform::Mac, vec![exited(44), exited(1)], SECRET),
        (
            Platform::Mac,
            vec![Err(io::ErrorKind::PermissionDenied)],
            SECRET,
        ),
        (Platform::Windows, vec![exited(1)], SECRET),
        (Platform::Linux, vec![], "Zx9-SECRET-token-4471 \"; rm"),
    ];
    for (platform, results, token) in store_failures {
        let dir = TempDir::new("leak-store-fail");
        let runner = ScriptedRunner::new(results);
        let result = login_with(&dir, &runner, &myself_ok(), platform, token);
        assert_eq!(result.0, 1, "{result:?}");
        assert_no_leak(&runner, &result);
    }

    for http in [
        FakeHttp::default().with(DIRECT, 500, &format!("{{\"message\":\"{SECRET}\"}}")),
        FakeHttp::default()
            .with(DIRECT, 401, "")
            .with(TENANT, 200, r#"{"cloudId":"c1"}"#),
        FakeHttp::default().with(DIRECT, 200, "not json"),
    ] {
        let dir = TempDir::new("leak-http-fail");
        let runner = ScriptedRunner::default();
        let result = login_with(&dir, &runner, &http, Platform::Linux, SECRET);
        assert_eq!(result.0, 1, "{result:?}");
        assert_no_leak(&runner, &result);
    }

    let dir = TempDir::new("leak-status");
    dir.write_config(Some("file"), Some(true));
    fs::write(
        dir.jira_dir().join("token.json"),
        format!("{{\"accounts\":{{\"{ACCOUNT}\":\"{SECRET}\"}}}}\n"),
    )
    .unwrap();
    for command in ["status", "logout"] {
        let runner = ScriptedRunner::default();
        let result = run_in(&dir.0, &runner, &["auth", command]);
        assert_eq!(result.0, 0, "{result:?}");
        assert_no_leak(&runner, &result);
    }

    let dir = TempDir::new("leak-status-keychain");
    dir.write_config(None, None);
    for command in ["status", "logout"] {
        let runner = ScriptedRunner::new(vec![exited(0)]);
        let result = run_in(&dir.0, &runner, &["auth", command]);
        assert_no_leak(&runner, &result);
    }
}

#[test]
fn without_a_home_directory_auth_fails_instead_of_using_the_cwd() {
    let env = |_: &str| None;
    for command in ["status", "logout"] {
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
        let args = ["auth".to_string(), command.to_string()];
        assert_eq!(jira::run_with(&args, &mut ctx), 1);
        let err = String::from_utf8(err).unwrap();
        assert!(err.contains("cannot find the home directory"), "{err}");
        assert!(out.is_empty());
    }
}
