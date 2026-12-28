use std::cell::RefCell;
use std::collections::VecDeque;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use jira::config::Config;
use jira::credential_store::account::assert_safe;
use jira::credential_store::dpapi::DpapiStore;
use jira::credential_store::file::FileStore;
use jira::credential_store::json_file::AccountFile;
use jira::credential_store::keychain::KeychainStore;
use jira::credential_store::secret_service::SecretServiceStore;
use jira::credential_store::{
    CredentialStore, LEGACY_STORE, SkippedStore, StoreDeps, StoreError, by_id, candidates,
    configured_store, store_with_fallback,
};
use jira::ctx::{Invocation, Platform, RunResult, Runner};

const ACCOUNT: &str = "me@example.com";

/// Written by `createFileStore` in `src/credential-store/file.ts`: `zed@example.com` stored
/// first, then `me@example.com`, then both replaced.
const NODE_FIXTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/token.json");

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("jat-store-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&self.0, fs::Permissions::from_mode(0o700));
        }
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn failed(message: &str) -> StoreError {
    StoreError::Failed(message.to_string())
}

#[test]
fn assert_safe_accepts_the_node_character_set_only() {
    assert_eq!(assert_safe("account", "a.b_c@d+e=f/g-h9"), Ok(()));
    for bad in ["", "a b", "a\"b", "a\nb", "tök"] {
        assert_eq!(
            assert_safe("token", bad),
            Err(failed("token contains unsupported characters")),
            "{bad:?}"
        );
    }
}

#[test]
fn reads_a_file_written_by_node() {
    let file = AccountFile::new(Path::new(NODE_FIXTURE));
    assert_eq!(file.get(ACCOUNT), Ok(Some("secret-token".to_string())));
    assert_eq!(
        file.get("zed@example.com"),
        Ok(Some("zed-token-2".to_string()))
    );
    assert_eq!(file.get("nobody@example.com"), Ok(None));
}

#[test]
fn writes_the_same_bytes_as_node_for_the_same_calls() {
    let dir = TempDir::new("bytes");
    let store = FileStore::new(&dir.0);
    store.store("zed@example.com", "zed-token", true).unwrap();
    store.store(ACCOUNT, "old-token", true).unwrap();
    store.store("zed@example.com", "zed-token-2", true).unwrap();
    store.store(ACCOUNT, "secret-token", true).unwrap();
    assert_eq!(
        fs::read(dir.0.join("token.json")).unwrap(),
        fs::read(NODE_FIXTURE).unwrap()
    );
    assert!(
        !dir.0
            .join(format!("token.json.{}.tmp", std::process::id()))
            .exists()
    );
}

#[test]
fn keeps_node_key_order_when_rewriting_a_node_file() {
    let dir = TempDir::new("order");
    let path = dir.0.join("token.json");
    fs::copy(NODE_FIXTURE, &path).unwrap();
    let file = AccountFile::new(&path);
    file.set("new@example.com", "n").unwrap();
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "{\"accounts\":{\"zed@example.com\":\"zed-token-2\",\"me@example.com\":\"secret-token\",\"new@example.com\":\"n\"}}\n"
    );
}

#[test]
fn ignores_non_string_values_and_missing_accounts_like_node() {
    let dir = TempDir::new("shapes");
    let path = dir.0.join("token.json");
    let file = AccountFile::new(&path);
    for text in [
        "null",
        "{}",
        "5",
        "{\"accounts\":null}",
        "{\"accounts\":{\"me@example.com\":1}}",
    ] {
        fs::write(&path, text).unwrap();
        assert_eq!(file.get(ACCOUNT), Ok(None), "{text}");
    }
}

#[test]
fn array_and_string_accounts_use_index_keys_like_node_object_entries() {
    let dir = TempDir::new("indexed");
    let path = dir.0.join("token.json");
    let file = AccountFile::new(&path);
    fs::write(&path, "{\"accounts\":[\"first\",1,\"third\"]}").unwrap();
    assert_eq!(file.get("0"), Ok(Some("first".to_string())));
    assert_eq!(file.get("1"), Ok(None));
    assert_eq!(file.get("2"), Ok(Some("third".to_string())));
    fs::write(&path, "{\"accounts\":\"ab\"}").unwrap();
    assert_eq!(file.get("0"), Ok(Some("a".to_string())));
    assert_eq!(file.get("1"), Ok(Some("b".to_string())));
    assert_eq!(file.get(ACCOUNT), Ok(None));
}

#[cfg(unix)]
#[test]
fn stores_the_token_in_a_0600_file_inside_a_0700_directory() {
    use std::os::unix::fs::PermissionsExt;
    let root = TempDir::new("modes");
    let dir = root.0.join("jira");
    FileStore::new(&dir)
        .store(ACCOUNT, "secret-token", true)
        .unwrap();
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&dir.join("token.json")), 0o600);
    assert_eq!(mode(&dir), 0o700);
}

#[cfg(unix)]
#[test]
fn replacing_a_token_tightens_a_loosened_file_mode() {
    use std::os::unix::fs::PermissionsExt;
    let dir = TempDir::new("loose");
    let path = dir.0.join("token.json");
    fs::write(&path, "{}").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    FileStore::new(&dir.0)
        .store(ACCOUNT, "secret-token", true)
        .unwrap();
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
}

#[test]
fn tokens_for_several_accounts_live_side_by_side() {
    let dir = TempDir::new("several");
    let store = FileStore::new(&dir.0);
    let path = dir.0.join("token.json");
    store
        .store("other@example.com", "other-token", true)
        .unwrap();
    assert_eq!(store.has(ACCOUNT), Ok(false));
    assert_eq!(
        store.read(ACCOUNT),
        Err(StoreError::Failed(format!(
            "No token in {}. Run: jira auth login",
            path.display()
        )))
    );
    store.store(ACCOUNT, "secret-token", true).unwrap();
    assert_eq!(
        store.read("other@example.com"),
        Ok("other-token".to_string())
    );
    assert_eq!(store.delete(ACCOUNT), Ok(true));
    assert_eq!(store.delete(ACCOUNT), Ok(false));
    assert_eq!(
        store.read("other@example.com"),
        Ok("other-token".to_string())
    );
}

#[test]
fn deleting_the_last_account_removes_the_file() {
    let dir = TempDir::new("delete");
    let store = FileStore::new(&dir.0);
    store.store(ACCOUNT, "secret-token", true).unwrap();
    assert_eq!(store.delete(ACCOUNT), Ok(true));
    assert_eq!(store.has(ACCOUNT), Ok(false));
    assert!(!dir.0.join("token.json").exists());
}

#[test]
fn a_corrupt_file_is_reported_on_read_but_does_not_block_logout_or_a_new_login() {
    let dir = TempDir::new("corrupt");
    let path = dir.0.join("token.json");
    let store = FileStore::new(&dir.0);
    fs::write(&path, "not json").unwrap();
    let Err(StoreError::Failed(message)) = store.read(ACCOUNT) else {
        panic!("a corrupt file must fail the read");
    };
    let prefix = format!("Could not read {} (", path.display());
    assert!(message.starts_with(&prefix), "{message}");
    assert!(
        message.ends_with("). Run: jira auth logout, then jira auth login"),
        "{message}"
    );
    assert_eq!(store.delete(ACCOUNT), Ok(true));
    assert!(!path.exists());
    fs::write(&path, "not json").unwrap();
    store.store(ACCOUNT, "secret-token", true).unwrap();
    assert_eq!(store.read(ACCOUNT), Ok("secret-token".to_string()));
}

#[cfg(unix)]
#[test]
fn a_failed_write_keeps_the_previous_token() {
    use std::os::unix::fs::PermissionsExt;
    let dir = TempDir::new("readonly");
    let store = FileStore::new(&dir.0);
    store.store(ACCOUNT, "old-token", true).unwrap();
    fs::set_permissions(&dir.0, fs::Permissions::from_mode(0o500)).unwrap();
    let result = store.store(ACCOUNT, "new-token", true);
    fs::set_permissions(&dir.0, fs::Permissions::from_mode(0o700)).unwrap();
    assert!(matches!(result, Err(StoreError::Failed(_))));
    assert_eq!(store.read(ACCOUNT), Ok("old-token".to_string()));
}

#[test]
fn unsafe_values_are_rejected_before_touching_the_file() {
    let dir = TempDir::new("unsafe");
    let store = FileStore::new(&dir.0);
    assert_eq!(
        store.store(ACCOUNT, "bad token", true),
        Err(failed("token contains unsupported characters"))
    );
    assert_eq!(
        store.has("bad account"),
        Err(failed("account contains unsupported characters"))
    );
    assert!(!dir.0.join("token.json").exists());
}

#[test]
fn the_file_store_is_labelled_and_always_silent() {
    let store = FileStore::new(Path::new("/cfg/jira"));
    assert_eq!(store.id(), "file");
    assert_eq!(
        store.label(),
        format!(
            "plaintext file {}",
            Path::new("/cfg/jira").join("token.json").display()
        )
    );
    assert!(store.silent_read(true));
}

struct FakeRunner {
    calls: RefCell<Vec<Invocation>>,
    results: RefCell<VecDeque<io::Result<RunResult>>>,
}

impl FakeRunner {
    fn new(results: Vec<io::Result<RunResult>>) -> Self {
        Self {
            calls: RefCell::new(Vec::new()),
            results: RefCell::new(results.into()),
        }
    }

    fn calls(&self) -> Vec<Invocation> {
        self.calls.borrow().clone()
    }
}

impl Runner for FakeRunner {
    fn run(&self, invocation: &Invocation) -> io::Result<RunResult> {
        self.calls.borrow_mut().push(invocation.clone());
        self.results
            .borrow_mut()
            .pop_front()
            .expect("an unexpected tool call")
    }
}

fn exit(code: Option<i32>, stdout: &str, stderr: &str) -> io::Result<RunResult> {
    Ok(RunResult {
        code,
        stdout: stdout.to_string(),
        stderr: stderr.to_string(),
    })
}

fn ok(stdout: &str) -> io::Result<RunResult> {
    exit(Some(0), stdout, "")
}

fn code(code: i32) -> io::Result<RunResult> {
    exit(Some(code), "", "")
}

fn call(program: &str, args: &[&str], stdin: Option<&str>, timeout_ms: Option<u64>) -> Invocation {
    Invocation {
        program: program.to_string(),
        args: args.iter().map(|arg| arg.to_string()).collect(),
        stdin: stdin.map(str::to_string),
        timeout_ms,
    }
}

const SECURITY: &str = "/usr/bin/security";

fn find(extra: &[&str], timeout_ms: Option<u64>) -> Invocation {
    let mut args = vec![
        "find-generic-password",
        "-s",
        "jira-api-token",
        "-a",
        ACCOUNT,
    ];
    args.extend_from_slice(extra);
    call(SECURITY, &args, None, timeout_ms)
}

fn keychain_delete() -> Invocation {
    call(
        SECURITY,
        &[
            "delete-generic-password",
            "-s",
            "jira-api-token",
            "-a",
            ACCOUNT,
        ],
        None,
        None,
    )
}

#[test]
fn keychain_reads_with_a_user_prompt_timeout() {
    let runner = FakeRunner::new(vec![ok("secret-token\n"), code(44), code(51)]);
    let store = KeychainStore::new(&runner);
    assert_eq!(store.read(ACCOUNT), Ok("secret-token".to_string()));
    assert_eq!(
        store.read(ACCOUNT),
        Err(failed("No token in Keychain. Run: jira auth login"))
    );
    assert_eq!(
        store.read(ACCOUNT),
        Err(failed(
            "Could not read the token from Keychain (denied or timed out)"
        ))
    );
    assert_eq!(runner.calls(), vec![find(&["-w"], Some(120_000)); 3]);
}

#[test]
fn keychain_has_and_delete_map_exit_codes_like_node() {
    let runner = FakeRunner::new(vec![
        ok(""),
        code(44),
        ok(""),
        code(44),
        code(1),
        exit(None, "", ""),
    ]);
    let store = KeychainStore::new(&runner);
    assert_eq!(store.has(ACCOUNT), Ok(true));
    assert_eq!(store.has(ACCOUNT), Ok(false));
    assert_eq!(store.delete(ACCOUNT), Ok(true));
    assert_eq!(store.delete(ACCOUNT), Ok(false));
    assert_eq!(
        store.delete(ACCOUNT),
        Err(failed(
            "Could not remove the token from Keychain (security exited with 1)"
        ))
    );
    assert_eq!(
        store.delete(ACCOUNT),
        Err(failed(
            "Could not remove the token from Keychain (security exited with null)"
        ))
    );
    let calls = runner.calls();
    assert_eq!(calls[..2], vec![find(&[], None); 2]);
    assert_eq!(calls[2..], vec![keychain_delete(); 4]);
}

#[test]
fn keychain_stores_through_security_stdin_and_trusts_no_app_by_default() {
    let runner = FakeRunner::new(vec![code(44), ok(""), ok("")]);
    let store = KeychainStore::new(&runner);
    assert_eq!(store.store(ACCOUNT, "secret-token", true), Ok(()));
    let script = "add-generic-password -s \"jira-api-token\" -a \"me@example.com\" -T \"\" -w \"secret-token\"\n";
    assert_eq!(
        runner.calls(),
        vec![
            keychain_delete(),
            call(SECURITY, &["-i"], Some(script), None),
            find(&[], None),
        ]
    );
}

#[test]
fn keychain_allow_silent_read_drops_the_empty_trust_list() {
    let runner = FakeRunner::new(vec![ok(""), ok(""), ok("")]);
    let store = KeychainStore::new(&runner);
    assert_eq!(store.store(ACCOUNT, "secret-token", false), Ok(()));
    assert_eq!(
        runner.calls()[1].stdin.as_deref(),
        Some(
            "add-generic-password -s \"jira-api-token\" -a \"me@example.com\" -w \"secret-token\"\n"
        )
    );
    assert!(store.silent_read(false));
    assert!(!store.silent_read(true));
    assert_eq!(store.id(), "keychain");
    assert_eq!(store.label(), "macOS Keychain");
}

#[test]
fn keychain_store_reports_security_failures_like_node() {
    let runner = FakeRunner::new(vec![code(44), code(2)]);
    let store = KeychainStore::new(&runner);
    assert_eq!(
        store.store(ACCOUNT, "secret-token", true),
        Err(failed("security exited with 2"))
    );
    let runner = FakeRunner::new(vec![code(44), ok(""), code(44)]);
    let store = KeychainStore::new(&runner);
    assert_eq!(
        store.store(ACCOUNT, "secret-token", true),
        Err(failed("Keychain did not store the token"))
    );
}

#[test]
fn keychain_rejects_unsafe_values_before_running_security() {
    let runner = FakeRunner::new(vec![]);
    let store = KeychainStore::new(&runner);
    assert_eq!(
        store.store(ACCOUNT, "a\" -w \"b", true),
        Err(failed("token contains unsupported characters"))
    );
    assert_eq!(
        store.read("a b"),
        Err(failed("account contains unsupported characters"))
    );
    assert!(runner.calls().is_empty());
}

const POWERSHELL: &str = r"D:\Win\System32\WindowsPowerShell\v1.0\powershell.exe";
const PROTECT: &str = "$plain = [Console]::In.ReadToEnd().Trim(); $secure = ConvertTo-SecureString -String $plain -AsPlainText -Force; ConvertFrom-SecureString -SecureString $secure";
const UNPROTECT: &str = "$blob = [Console]::In.ReadToEnd().Trim(); $secure = ConvertTo-SecureString -String $blob; [System.Net.NetworkCredential]::new(\"\", $secure).Password";

fn powershell(script: &str, stdin: &str) -> Invocation {
    call(
        POWERSHELL,
        &[
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            script,
        ],
        Some(stdin),
        Some(30_000),
    )
}

#[test]
fn dpapi_encrypts_through_powershell_stdin_into_token_dpapi_json() {
    let dir = TempDir::new("dpapi-store");
    let runner = FakeRunner::new(vec![ok("01aBc\r\n"), ok("secret-token\r\n")]);
    let store = DpapiStore::new(&runner, &dir.0, Some(r"D:\Win"));
    assert_eq!(store.store(ACCOUNT, "secret-token", true), Ok(()));
    assert_eq!(
        fs::read_to_string(dir.0.join("token.dpapi.json")).unwrap(),
        "{\"accounts\":{\"me@example.com\":\"01aBc\"}}\n"
    );
    assert_eq!(store.has(ACCOUNT), Ok(true));
    assert_eq!(store.read(ACCOUNT), Ok("secret-token".to_string()));
    assert_eq!(
        runner.calls(),
        vec![
            powershell(PROTECT, "secret-token"),
            powershell(UNPROTECT, "01aBc")
        ]
    );
    assert_eq!(store.delete(ACCOUNT), Ok(true));
    assert!(!dir.0.join("token.dpapi.json").exists());
}

#[test]
fn dpapi_defaults_system_root_and_labels_the_file() {
    let dir = TempDir::new("dpapi-default");
    let runner = FakeRunner::new(vec![ok("00")]);
    let store = DpapiStore::new(&runner, &dir.0, None);
    assert_eq!(store.store(ACCOUNT, "secret-token", true), Ok(()));
    assert_eq!(
        runner.calls()[0].program,
        r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe"
    );
    assert_eq!(store.id(), "dpapi");
    assert_eq!(
        store.label(),
        format!(
            "DPAPI-encrypted file {}",
            dir.0.join("token.dpapi.json").display()
        )
    );
    assert!(store.silent_read(true));
}

#[test]
fn dpapi_treats_a_non_hex_blob_as_missing_without_running_powershell() {
    let dir = TempDir::new("dpapi-bad-blob");
    let path = dir.0.join("token.dpapi.json");
    fs::write(&path, "{\"accounts\":{\"me@example.com\":\"zz; rm\"}}\n").unwrap();
    let runner = FakeRunner::new(vec![]);
    let store = DpapiStore::new(&runner, &dir.0, None);
    assert_eq!(store.has(ACCOUNT), Ok(false));
    assert_eq!(
        store.read(ACCOUNT),
        Err(failed(&format!(
            "No token in {}. Run: jira auth login",
            path.display()
        )))
    );
    assert!(runner.calls().is_empty());
}

#[test]
fn dpapi_reports_powershell_failures_like_node() {
    let dir = TempDir::new("dpapi-fail");
    let runner = FakeRunner::new(vec![ok("not hex"), exit(None, "", ""), ok("ab"), code(1)]);
    let store = DpapiStore::new(&runner, &dir.0, None);
    assert_eq!(
        store.store(ACCOUNT, "secret-token", true),
        Err(failed("PowerShell could not encrypt the token (exit 0)"))
    );
    assert_eq!(
        store.store(ACCOUNT, "secret-token", true),
        Err(failed("PowerShell could not encrypt the token (exit null)"))
    );
    assert_eq!(store.store(ACCOUNT, "secret-token", true), Ok(()));
    assert_eq!(
        store.read(ACCOUNT),
        Err(failed(
            "Could not decrypt the token (PowerShell exit 1); it only works for the Windows user who ran jira auth login. Run: jira auth login"
        ))
    );
}

fn not_found() -> io::Result<RunResult> {
    Err(io::Error::new(io::ErrorKind::NotFound, "not found"))
}

fn unavailable(message: &str) -> StoreError {
    StoreError::Unavailable(message.to_string())
}

fn lookup() -> Invocation {
    call(
        "secret-tool",
        &["lookup", "service", "jira-api-token", "account", ACCOUNT],
        None,
        Some(120_000),
    )
}

#[test]
fn secret_service_stores_the_token_on_stdin_and_checks_it_back() {
    let runner = FakeRunner::new(vec![ok(""), ok("secret-token\n")]);
    let store = SecretServiceStore::new(&runner);
    assert_eq!(store.store(ACCOUNT, "secret-token", true), Ok(()));
    assert_eq!(
        runner.calls(),
        vec![
            call(
                "secret-tool",
                &[
                    "store",
                    "--label=Jira API token",
                    "service",
                    "jira-api-token",
                    "account",
                    ACCOUNT
                ],
                Some("secret-token"),
                Some(120_000)
            ),
            lookup(),
        ]
    );
    assert_eq!(store.id(), "secret-service");
    assert_eq!(store.label(), "Secret Service keyring");
    assert!(store.silent_read(true));
}

#[test]
fn secret_service_reads_has_and_clears_like_node() {
    let runner = FakeRunner::new(vec![
        ok("secret-token\n"),
        code(1),
        ok(""),
        code(1),
        ok("secret-token"),
        ok(""),
        ok("secret-token"),
        code(3),
    ]);
    let store = SecretServiceStore::new(&runner);
    assert_eq!(store.read(ACCOUNT), Ok("secret-token".to_string()));
    let missing = failed(
        "No token in the Secret Service keyring, or the keyring is locked or not running. Run: jira auth login",
    );
    assert_eq!(store.read(ACCOUNT), Err(missing));
    assert_eq!(store.has(ACCOUNT), Ok(false));
    assert_eq!(store.delete(ACCOUNT), Ok(false));
    assert_eq!(store.delete(ACCOUNT), Ok(true));
    assert_eq!(
        store.delete(ACCOUNT),
        Err(failed("secret-tool clear failed (exit 3)"))
    );
    let clear = call(
        "secret-tool",
        &["clear", "service", "jira-api-token", "account", ACCOUNT],
        None,
        None,
    );
    assert_eq!(runner.calls()[5], clear);
}

#[test]
fn secret_service_without_a_keyring_or_binary_is_unavailable() {
    for stderr in [
        "Cannot autolaunch D-Bus without X11 $DISPLAY",
        "The name org.freedesktop.secrets was not provided by any .service files",
        "COULD NOT CONNECT: no such file or directory",
    ] {
        let runner = FakeRunner::new(vec![exit(Some(1), "", stderr)]);
        assert_eq!(
            SecretServiceStore::new(&runner).store(ACCOUNT, "secret-token", true),
            Err(unavailable("no keyring daemon is running")),
            "{stderr}"
        );
    }
    let runner = FakeRunner::new(vec![not_found()]);
    assert_eq!(
        SecretServiceStore::new(&runner).has(ACCOUNT),
        Err(unavailable(
            "secret-tool is not installed (package libsecret-tools)"
        ))
    );
}

#[test]
fn secret_service_other_store_failures_ask_to_unlock_the_keyring() {
    let runner = FakeRunner::new(vec![exit(Some(1), "", "Cancelled by user")]);
    assert_eq!(
        SecretServiceStore::new(&runner).store(ACCOUNT, "secret-token", true),
        Err(failed(
            "secret-tool store failed (exit 1); unlock the keyring and accept its prompt, then log in again"
        ))
    );
    let runner = FakeRunner::new(vec![ok(""), ok("other")]);
    assert_eq!(
        SecretServiceStore::new(&runner).store(ACCOUNT, "secret-token", true),
        Err(failed("the keyring did not store the token"))
    );
}

struct FakeStore {
    id: &'static str,
    result: Result<(), StoreError>,
    stored: RefCell<Vec<String>>,
}

impl FakeStore {
    fn boxed(id: &'static str, result: Result<(), StoreError>) -> Box<dyn CredentialStore> {
        Box::new(Self {
            id,
            result,
            stored: RefCell::new(Vec::new()),
        })
    }
}

impl CredentialStore for FakeStore {
    fn id(&self) -> &'static str {
        self.id
    }
    fn label(&self) -> String {
        format!("Fake {}", self.id)
    }
    fn silent_read(&self, _prompt_on_read: bool) -> bool {
        false
    }
    fn read(&self, _account: &str) -> Result<String, StoreError> {
        unreachable!()
    }
    fn has(&self, _account: &str) -> Result<bool, StoreError> {
        unreachable!()
    }
    fn store(&self, _account: &str, token: &str, _prompt_on_read: bool) -> Result<(), StoreError> {
        self.stored.borrow_mut().push(token.to_string());
        self.result.clone()
    }
    fn delete(&self, _account: &str) -> Result<bool, StoreError> {
        unreachable!()
    }
}

fn deps(runner: &dyn Runner) -> StoreDeps<'_> {
    StoreDeps {
        runner,
        dir: PathBuf::from("/tmp/jira"),
        system_root: None,
    }
}

#[test]
fn candidates_follow_the_platform_like_node() {
    let runner = FakeRunner::new(Vec::new());
    let ids = |platform| {
        candidates(platform, &deps(&runner))
            .iter()
            .map(|store| store.id())
            .collect::<Vec<_>>()
    };
    assert_eq!(ids(Platform::Mac), ["keychain"]);
    assert_eq!(ids(Platform::Linux), ["secret-service", "file"]);
    assert_eq!(ids(Platform::Windows), ["dpapi"]);
}

#[test]
fn by_id_knows_every_store_and_rejects_others() {
    let runner = FakeRunner::new(Vec::new());
    let deps = deps(&runner);
    for id in ["keychain", "secret-service", "file", "dpapi"] {
        assert_eq!(by_id(id, &deps).unwrap().id(), id);
    }
    assert_eq!(
        by_id("toString", &deps).err(),
        Some("Unknown credential store: toString".to_string())
    );
    assert_eq!(
        by_id("file", &deps).unwrap().label(),
        format!(
            "plaintext file {}",
            Path::new("/tmp/jira").join("token.json").display()
        )
    );
}

#[test]
fn a_config_without_a_store_uses_the_legacy_keychain() {
    let runner = FakeRunner::new(Vec::new());
    let mut config = Config {
        site: "x.atlassian.net".to_string(),
        email: ACCOUNT.to_string(),
        api_base: "https://x.atlassian.net".to_string(),
        store: None,
        silent_read: None,
    };
    assert_eq!(LEGACY_STORE, "keychain");
    assert_eq!(
        configured_store(&config, &deps(&runner)).unwrap().id(),
        "keychain"
    );
    config.store = Some("file".to_string());
    assert_eq!(
        configured_store(&config, &deps(&runner)).unwrap().id(),
        "file"
    );
}

#[test]
fn stores_in_the_first_candidate_that_works() {
    let (store, skipped) = store_with_fallback(
        vec![FakeStore::boxed("a", Ok(())), FakeStore::boxed("b", Ok(()))],
        ACCOUNT,
        "tok",
        true,
    )
    .unwrap();
    assert_eq!(store.id(), "a");
    assert!(skipped.is_empty());
}

#[test]
fn falls_back_past_unavailable_stores_and_reports_why() {
    let (store, skipped) = store_with_fallback(
        vec![
            FakeStore::boxed("a", Err(unavailable("a is not available"))),
            FakeStore::boxed("b", Ok(())),
        ],
        ACCOUNT,
        "tok",
        true,
    )
    .unwrap();
    assert_eq!(store.id(), "b");
    assert_eq!(
        skipped,
        [SkippedStore {
            label: "Fake a".to_string(),
            reason: "a is not available".to_string()
        }]
    );
}

#[test]
fn fails_when_no_candidate_works_without_echoing_the_token() {
    let error = store_with_fallback(
        vec![
            FakeStore::boxed("a", Err(unavailable("a is not available"))),
            FakeStore::boxed("b", Err(unavailable("b is not available"))),
        ],
        ACCOUNT,
        "tok-secret",
        true,
    )
    .err()
    .unwrap();
    assert_eq!(
        error,
        "Could not store the token (Fake a: a is not available; Fake b: b is not available)"
    );
}

#[test]
fn a_store_that_fails_does_not_fall_back() {
    let error = store_with_fallback(
        vec![
            FakeStore::boxed("a", Err(failed("a rejected the token"))),
            FakeStore::boxed("b", Ok(())),
        ],
        ACCOUNT,
        "tok",
        true,
    )
    .err()
    .unwrap();
    assert_eq!(
        error,
        "Could not store the token in Fake a: a rejected the token"
    );
}
