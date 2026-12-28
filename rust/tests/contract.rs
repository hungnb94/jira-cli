use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const USAGE: &str = "Usage: jira <group> <command> [options]
  auth  login, status, logout
  attachment  list, get, upload
  issue  get, search, create, edit
  transition  list, run
  comment  add, edit
  worklog  add, edit
  link  add, types, remote
  project  list, types, fields
  user  search, me
  site  list
  update
  jira --version

Run jira <group> --help for the syntax of each command.

The API token is read from a hidden prompt (or the first line of stdin) and stored only in the OS credential
store: macOS Keychain, a DPAPI-encrypted file on Windows, or the Secret Service keyring on Linux (with a 0600
file as the fallback when no keyring is running).

Add the agent skill (Claude Code, Cursor, Codex …): npx skills add hungnb94/jira-cli --skill jira-attachments
";

const NOT_LOGGED_IN: &str =
    "jira: Not logged in. Run: jira auth login --site <name>.atlassian.net --email <email>\n";
const LOGIN_EMAIL: &str = "me@example.com";

struct Outcome {
    code: Option<i32>,
    out: String,
    err: String,
}

fn temp_home(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("jat-contract-{}-{name}", std::process::id()))
}

fn jira(args: &[&str], config_home: &Path) -> Outcome {
    let output = Command::new(env!("CARGO_BIN_EXE_jira"))
        .args(args)
        .env_remove("JAT_CONFIG")
        .env("XDG_CONFIG_HOME", config_home)
        .env("JIRA_CONFIG", config_home.join("jira").join("config.json"))
        .output()
        .unwrap();
    Outcome {
        code: output.status.code(),
        out: String::from_utf8(output.stdout).unwrap(),
        err: String::from_utf8(output.stderr).unwrap(),
    }
}

fn run(args: &[&str]) -> Outcome {
    jira(args, &temp_home("missing-config"))
}

fn assert_outcome(result: &Outcome, code: i32, out: &str, err: &str) {
    assert_eq!(
        (result.code, result.out.as_str(), result.err.as_str()),
        (Some(code), out, err)
    );
}

fn token_file(home: &Path) -> PathBuf {
    home.join("jira").join("token.json")
}

fn logged_in(name: &str, store: &str, token: bool) -> PathBuf {
    let home = temp_home(name);
    let dir = home.join("jira");
    let _ = fs::remove_dir_all(&home);
    fs::create_dir_all(&dir).unwrap();
    let config = format!(
        "{{\"site\":\"acme.atlassian.net\",\"email\":\"{LOGIN_EMAIL}\",\"apiBase\":\"https://acme.atlassian.net\",\"store\":\"{store}\",\"silentRead\":true}}\n"
    );
    fs::write(dir.join("config.json"), config).unwrap();
    if token {
        fs::write(
            token_file(&home),
            format!("{{\"accounts\":{{\"{LOGIN_EMAIL}\":\"contract-token\"}}}}\n"),
        )
        .unwrap();
    }
    home
}

fn file_status(home: &Path, stored: &str) -> String {
    format!(
        "site: acme.atlassian.net\nemail: {LOGIN_EMAIL}\napi: https://acme.atlassian.net\ntoken store: plaintext file {}\nsilent read: yes\ntoken stored: {stored}\n",
        token_file(home).display()
    )
}

#[test]
fn version_flags_print_the_cargo_version() {
    let version = format!("{}\n", env!("CARGO_PKG_VERSION"));
    for args in [
        &["--version"][..],
        &["-V"],
        &["attachment", "list", "PROJ-1", "--version"],
    ] {
        assert_outcome(&run(args), 0, &version, "");
    }
}

#[test]
fn help_flags_and_no_arguments_print_the_usage() {
    for args in [&["--help"][..], &["-h"], &[]] {
        assert_outcome(&run(args), 0, USAGE, "");
    }
}

#[test]
fn help_lists_the_version_flag() {
    assert!(run(&["--help"]).out.contains("jira --version"));
}

#[test]
fn unknown_commands_print_the_usage_to_stderr_and_exit_2() {
    for args in [&["nope"][..], &["auth"], &["auth", "nope"]] {
        assert_outcome(&run(args), 2, "", USAGE);
    }
}

#[test]
fn an_unknown_option_exits_1() {
    let result = run(&["attachment", "list", "PROJ-1", "--nope"]);
    assert_eq!(result.code, Some(1));
    assert!(result.err.starts_with("jira: Unknown option '--nope'"));
}

#[test]
fn check_and_force_are_unknown_outside_jira_update() {
    for option in ["--check", "--force"] {
        let result = run(&["attachment", "list", "PROJ-1", option]);
        assert_eq!(result.code, Some(1));
        assert_eq!(result.out, "");
        assert!(
            result
                .err
                .starts_with(&format!("jira: Unknown option '{option}'")),
            "{option}"
        );
    }
}

#[test]
fn invalid_input_exits_1_with_a_message() {
    let cases: [(&[&str], &str); 8] = [
        (
            &["attachment", "list", "bad"],
            "jira: Invalid Jira key: BAD\n",
        ),
        (
            &["attachment", "get", "bad"],
            "jira: Invalid Jira key: BAD\n",
        ),
        (
            &["attachment", "get", "PROJ-1", "--max-size", "0"],
            "jira: --max-size must be a positive number of MB\n",
        ),
        (
            &[
                "auth",
                "login",
                "--site",
                "example.com",
                "--email",
                "me@example.com",
            ],
            "jira: --site must look like <name>.atlassian.net\n",
        ),
        (
            &["auth", "login", "--site", "acme.atlassian.net"],
            "jira: --email is required\n",
        ),
        (
            &["attachment", "upload", "PROJ-1"],
            "jira: No files to upload\n",
        ),
        (
            &["attachment", "upload", "nope", "a.log"],
            "jira: Invalid Jira key: NOPE\n",
        ),
        (
            &["attachment", "upload", "PROJ-1", "missing-upload.log"],
            "jira: File not found: missing-upload.log\n",
        ),
    ];
    for (args, err) in cases {
        assert_outcome(&run(args), 1, "", err);
    }
}

#[test]
fn list_get_and_upload_exit_1_when_not_logged_in() {
    let file = temp_home("upload-file").with_extension("json");
    fs::write(&file, "{}\n").unwrap();
    let file = file.to_str().unwrap();
    for args in [
        &["attachment", "list", "PROJ-1"][..],
        &["attachment", "get", "PROJ-1"],
        &["attachment", "upload", "PROJ-1", file],
    ] {
        assert_outcome(&run(args), 1, "", NOT_LOGGED_IN);
    }
    let _ = fs::remove_file(file);
}

#[test]
fn auth_status_not_logged_in_exits_1() {
    assert_outcome(&run(&["auth", "status"]), 1, "Not logged in.\n", "");
}

#[test]
fn auth_logout_not_logged_in_exits_0() {
    assert_outcome(&run(&["auth", "logout"]), 0, "Not logged in.\n", "");
}

#[test]
fn auth_status_and_logout_with_an_unknown_store_exit_1() {
    for sub in ["status", "logout"] {
        let home = logged_in(&format!("unknown-store-{sub}"), "nope", false);
        assert_outcome(
            &jira(&["auth", sub], &home),
            1,
            "",
            "jira: Unknown credential store: nope\n",
        );
    }
}

#[test]
fn auth_status_reports_a_token_in_the_file_store() {
    let home = logged_in("file-status-yes", "file", true);
    assert_outcome(
        &jira(&["auth", "status"], &home),
        0,
        &file_status(&home, "yes"),
        "",
    );
}

#[test]
fn auth_status_without_a_token_in_the_file_store_exits_1() {
    let home = logged_in("file-status-no", "file", false);
    assert_outcome(
        &jira(&["auth", "status"], &home),
        1,
        &file_status(&home, "no"),
        "",
    );
}

#[test]
fn auth_logout_removes_the_token_from_the_file_store() {
    let home = logged_in("file-logout-yes", "file", true);
    let out = format!(
        "Token removed from plaintext file {}.\n",
        token_file(&home).display()
    );
    assert_outcome(&jira(&["auth", "logout"], &home), 0, &out, "");
}

#[test]
fn auth_logout_without_a_token_in_the_file_store() {
    let home = logged_in("file-logout-no", "file", false);
    assert_outcome(
        &jira(&["auth", "logout"], &home),
        0,
        "No token was stored.\n",
        "",
    );
}
