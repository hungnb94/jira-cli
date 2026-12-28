use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, mpsc};
use std::thread;
use std::time::Duration;

use jira::ctx::{
    Ctx, Http, Invocation, Platform, RawResponse, Request, RunResult, Runner, SendError,
};
use serde_json::{Value, json};

const ACCOUNT: &str = "me@example.com";
const TOKEN: &str = "old-token";
const OLD_SERVICE: &str = "jat-jira-token";
const NEW_SERVICE: &str = "jira-api-token";
const MOVED: &str = "moved your jat login to jira\n";

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "jira-legacy-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn with_jat_login(store: &str, silent_read: bool) -> Self {
        let dir = Self::new();
        let config = json!({
            "site": "acme.atlassian.net",
            "email": ACCOUNT,
            "apiBase": "https://acme.atlassian.net",
            "store": store,
            "silentRead": silent_read,
        });
        fs::create_dir_all(dir.0.join("jat")).unwrap();
        fs::write(dir.old_config(), config.to_string()).unwrap();
        dir
    }

    fn old_config(&self) -> PathBuf {
        self.0.join("jat").join("config.json")
    }

    fn new_config(&self) -> PathBuf {
        self.0.join("jira").join("config.json")
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// `security`, `secret-tool` and PowerShell over an in-memory keyring keyed by service name.
#[derive(Default)]
struct Keyring {
    tokens: RefCell<BTreeMap<String, String>>,
    reads: Cell<usize>,
    /// A service whose `store` or `delete` exits with an error.
    refuses_store: Option<&'static str>,
    refuses_delete: Option<&'static str>,
}

impl Keyring {
    fn holding_the_old_token() -> Self {
        let keyring = Self::default();
        keyring
            .tokens
            .borrow_mut()
            .insert(OLD_SERVICE.to_string(), TOKEN.to_string());
        keyring
    }

    fn services(&self) -> Vec<String> {
        self.tokens.borrow().keys().cloned().collect()
    }

    fn lookup(&self, service: &str) -> (i32, String) {
        self.reads.set(self.reads.get() + 1);
        match self.tokens.borrow().get(service) {
            Some(token) => (0, token.clone()),
            None => (44, String::new()),
        }
    }

    fn put(&self, service: &str, token: &str) -> i32 {
        if self.refuses_store == Some(service) {
            return 1;
        }
        self.tokens
            .borrow_mut()
            .insert(service.to_string(), token.to_string());
        0
    }

    fn remove(&self, service: &str) -> i32 {
        if self.refuses_delete == Some(service) {
            return 1;
        }
        match self.tokens.borrow_mut().remove(service) {
            Some(_) => 0,
            None => 44,
        }
    }
}

impl Runner for Keyring {
    fn run(&self, invocation: &Invocation) -> io::Result<RunResult> {
        let args: Vec<&str> = invocation.args.iter().map(String::as_str).collect();
        let stdin = invocation.stdin.as_deref().unwrap_or_default();
        let (code, stdout) = match args.as_slice() {
            ["find-generic-password", "-s", service, "-a", _, "-w"] => self.lookup(service),
            ["find-generic-password", "-s", service, ..] => {
                let found = self.tokens.borrow().contains_key(*service);
                (if found { 0 } else { 44 }, String::new())
            }
            ["delete-generic-password", "-s", service, ..] => (self.remove(service), String::new()),
            ["-i"] => {
                let quoted: Vec<&str> = stdin.split('"').collect();
                (self.put(quoted[1], quoted[quoted.len() - 2]), String::new())
            }
            ["lookup", "service", service, ..] => self.lookup(service),
            ["store", _, "service", service, ..] => (self.put(service, stdin), String::new()),
            ["clear", "service", service, ..] => (self.remove(service), String::new()),
            // The fake DPAPI blob is the hex of the token.
            [.., script] if script.contains("-AsPlainText") => {
                (0, stdin.bytes().map(|byte| format!("{byte:02x}")).collect())
            }
            [.., _] => {
                let bytes = (0..stdin.len())
                    .step_by(2)
                    .map(|at| u8::from_str_radix(&stdin[at..at + 2], 16).unwrap())
                    .collect();
                (0, String::from_utf8(bytes).unwrap())
            }
            [] => panic!("unexpected {}", invocation.program),
        };
        Ok(RunResult {
            code: Some(code),
            stdout,
            stderr: String::new(),
        })
    }
}

/// Answers the attachment list and remembers the token it was asked with.
#[derive(Default)]
struct Jira {
    tokens: RefCell<Vec<String>>,
}

impl Http for Jira {
    fn send(&self, request: Request) -> Result<RawResponse, SendError> {
        let (_, token) = request.basic.expect("the request is authorized");
        self.tokens.borrow_mut().push(token.to_string());
        Ok(RawResponse {
            status: 200,
            headers: Vec::new(),
            body: Box::new(io::Cursor::new(br#"{"fields":{}}"#.to_vec())),
        })
    }
}

fn run(dir: &TempDir, runner: &dyn Runner, http: &Jira, args: &[&str]) -> (i32, String, String) {
    let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
    let home = dir.0.display().to_string();
    let env = move |name: &str| (name == "XDG_CONFIG_HOME").then(|| home.clone());
    let mut out = Vec::new();
    let mut err = Vec::new();
    let mut input = io::empty();
    let code = {
        let mut ctx = Ctx {
            out: &mut out,
            err: &mut err,
            env: &env,
            input: &mut input,
            stdin_is_tty: false,
            runner,
            http,
            platform: Platform::Linux,
        };
        jira::run_with(&args, &mut ctx)
    };
    (
        code,
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap(),
    )
}

fn status(dir: &TempDir, runner: &dyn Runner) -> (i32, String, String) {
    run(dir, runner, &Jira::default(), &["auth", "status"])
}

fn assert_moved(dir: &TempDir, result: &(i32, String, String)) {
    let (code, out, err) = result;
    assert_eq!((*code, err.as_str()), (0, MOVED), "{out}");
    assert!(out.contains("token stored: yes"), "{out}");
    assert!(!dir.old_config().exists());
    assert!(!dir.0.join("jat").join("config.json.moving").exists());
    let config: Value =
        serde_json::from_str(&fs::read_to_string(dir.new_config()).unwrap()).unwrap();
    assert_eq!(config["email"], ACCOUNT);
}

fn assert_unchanged(dir: &TempDir, result: &(i32, String, String)) {
    let (code, out, err) = result;
    assert_eq!((*code, out.as_str()), (1, ""), "{err}");
    assert!(
        err.starts_with("jira: could not move your jat login to jira: "),
        "{err}"
    );
    assert!(
        err.ends_with(
            "The jat login is unchanged. Run: jira auth login --site acme.atlassian.net --email me@example.com\n"
        ),
        "{err}"
    );
    assert!(dir.old_config().exists());
    assert!(!dir.new_config().exists());
}

#[test]
fn moves_a_keyring_token_to_the_new_service() {
    for (store, silent_read) in [
        ("keychain", true),
        ("keychain", false),
        ("secret-service", true),
    ] {
        let dir = TempDir::with_jat_login(store, silent_read);
        let keyring = Keyring::holding_the_old_token();
        assert_moved(&dir, &status(&dir, &keyring));
        assert_eq!(keyring.services(), [NEW_SERVICE], "{store}");
    }
}

#[test]
fn moves_a_token_file_to_the_new_directory() {
    let dir = TempDir::with_jat_login("file", true);
    let old_token = dir.0.join("jat").join("token.json");
    fs::write(
        &old_token,
        format!("{{\"accounts\":{{\"{ACCOUNT}\":\"{TOKEN}\"}}}}\n"),
    )
    .unwrap();
    assert_moved(&dir, &status(&dir, &Keyring::default()));
    assert!(!old_token.exists());
    let new_token = fs::read_to_string(dir.0.join("jira").join("token.json")).unwrap();
    assert!(new_token.contains(TOKEN));
}

#[test]
fn moves_a_dpapi_blob_to_the_new_directory() {
    let dir = TempDir::with_jat_login("dpapi", true);
    let old_blob = dir.0.join("jat").join("token.dpapi.json");
    fs::write(
        &old_blob,
        format!("{{\"accounts\":{{\"{ACCOUNT}\":\"6f6c64\"}}}}\n"),
    )
    .unwrap();
    assert_moved(&dir, &status(&dir, &Keyring::default()));
    assert!(!old_blob.exists());
    assert!(dir.0.join("jira").join("token.dpapi.json").exists());
}

#[test]
fn a_command_uses_the_moved_token_without_reading_it_again() {
    let dir = TempDir::with_jat_login("keychain", false);
    let keyring = Keyring::holding_the_old_token();
    let http = Jira::default();
    let (code, _, err) = run(&dir, &keyring, &http, &["attachment", "list", "PROJ-1"]);
    assert_eq!((code, err.as_str()), (0, MOVED));
    assert_eq!(*http.tokens.borrow(), [TOKEN]);
    // One read is one dialog for a Keychain item that prompts.
    assert_eq!(keyring.reads.get(), 1);
}

#[test]
fn a_failed_store_leaves_the_jat_login() {
    let dir = TempDir::with_jat_login("keychain", true);
    let keyring = Keyring {
        refuses_store: Some(NEW_SERVICE),
        ..Keyring::holding_the_old_token()
    };
    assert_unchanged(&dir, &status(&dir, &keyring));
    assert_eq!(keyring.services(), [OLD_SERVICE]);
}

#[test]
fn a_denied_read_leaves_the_jat_login() {
    let dir = TempDir::with_jat_login("keychain", true);
    let keyring = Keyring::default();
    assert_unchanged(&dir, &status(&dir, &keyring));
    assert!(keyring.services().is_empty());
}

#[test]
fn a_failed_removal_of_the_old_token_undoes_the_move() {
    let dir = TempDir::with_jat_login("keychain", true);
    let keyring = Keyring {
        refuses_delete: Some(OLD_SERVICE),
        ..Keyring::holding_the_old_token()
    };
    assert_unchanged(&dir, &status(&dir, &keyring));
    assert_eq!(keyring.services(), [OLD_SERVICE]);
}

/// The other run finishes while this one is asking for the old token.
struct OtherRunWins<'a> {
    dir: &'a TempDir,
    keyring: Keyring,
}

impl Runner for OtherRunWins<'_> {
    fn run(&self, invocation: &Invocation) -> io::Result<RunResult> {
        if self.dir.old_config().exists() {
            fs::create_dir_all(self.dir.0.join("jira"))?;
            fs::rename(self.dir.old_config(), self.dir.new_config())?;
            self.keyring.put(NEW_SERVICE, TOKEN);
            return Ok(RunResult {
                code: Some(44),
                stdout: String::new(),
                stderr: String::new(),
            });
        }
        self.keyring.run(invocation)
    }
}

#[test]
fn a_move_finished_by_another_run_is_not_undone() {
    let dir = TempDir::with_jat_login("keychain", true);
    let runner = OtherRunWins {
        dir: &dir,
        keyring: Keyring::default(),
    };
    let (code, out, err) = status(&dir, &runner);
    assert_eq!((code, err.as_str()), (0, ""), "{out}");
    assert!(dir.new_config().exists());
    assert_eq!(runner.keyring.services(), [NEW_SERVICE]);
}

/// Starts a second run while the first one is reading the old token.
struct SecondRunMidway<'a> {
    keyring: &'a Mutex<Keyring>,
    start: mpsc::Sender<()>,
    finished: &'a mpsc::Receiver<(i32, String, String)>,
    started: Cell<bool>,
}

impl Runner for SecondRunMidway<'_> {
    fn run(&self, invocation: &Invocation) -> io::Result<RunResult> {
        if !self.started.replace(true) {
            self.start.send(()).unwrap();
            let early = self.finished.recv_timeout(Duration::from_millis(300));
            assert!(early.is_err(), "the second run must wait: {early:?}");
        }
        self.keyring.lock().unwrap().run(invocation)
    }
}

struct SharedKeyring<'a>(&'a Mutex<Keyring>);

impl Runner for SharedKeyring<'_> {
    fn run(&self, invocation: &Invocation) -> io::Result<RunResult> {
        self.0.lock().unwrap().run(invocation)
    }
}

#[test]
fn a_second_run_waits_for_the_move_and_then_uses_the_new_login() {
    let dir = TempDir::with_jat_login("keychain", true);
    let keyring = Mutex::new(Keyring::holding_the_old_token());
    let (start, started) = mpsc::channel();
    let (finish, finished) = mpsc::channel();
    thread::scope(|scope| {
        let (dir, keyring) = (&dir, &keyring);
        scope.spawn(move || {
            started.recv().unwrap();
            finish.send(status(dir, &SharedKeyring(keyring))).unwrap();
        });
        let first = SecondRunMidway {
            keyring,
            start,
            finished: &finished,
            started: Cell::new(false),
        };
        assert_moved(dir, &status(dir, &first));
        let (code, out, err) = finished.recv().unwrap();
        assert_eq!((code, err.as_str()), (0, ""), "{out}");
        assert!(out.contains("token stored: yes"), "{out}");
    });
    assert_eq!(keyring.lock().unwrap().services(), [NEW_SERVICE]);
}

#[test]
fn without_a_jat_login_nothing_is_created() {
    let dir = TempDir::new();
    let (code, out, err) = status(&dir, &Keyring::default());
    assert_eq!(
        (code, out.as_str(), err.as_str()),
        (1, "Not logged in.\n", "")
    );
    assert!(!dir.0.join("jira").exists());
}
