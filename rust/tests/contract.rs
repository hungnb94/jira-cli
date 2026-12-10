use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const USAGE: &str = "Usage:
  jat auth login --site <name>.atlassian.net --email <email> [--allow-silent-read]
  jat auth status
  jat auth logout
  jat list <KEY> [--json]
  jat get <KEY> [--out <dir>] [--filter <text>] [--max-size <MB>] [--json]
  jat upload <KEY> <file>... [--json]
  jat update [--check] [<version>] [--force]
  jat --version

The API token is read from a hidden prompt (or the first line of stdin) and stored only in the OS credential
store: macOS Keychain, a DPAPI-encrypted file on Windows, or the Secret Service keyring on Linux (with a 0600
file as the fallback when no keyring is running).

Add the agent skill (Claude Code, Cursor, Codex …): npx skills add hungnb94/jira-cli --skill jira-attachments
";

const NOT_LOGGED_IN: &str =
    "jat: Not logged in. Run: jat auth login --site <name>.atlassian.net --email <email>\n";
const LOGIN_EMAIL: &str = "me@example.com";

struct Outcome {
    code: Option<i32>,
    out: String,
    err: String,
}

fn temp_home(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("jat-contract-{}-{name}", std::process::id()))
}

fn jat(args: &[&str], config_home: &Path) -> Outcome {
    let output = Command::new(env!("CARGO_BIN_EXE_jat"))
        .args(args)
        .env("XDG_CONFIG_HOME", config_home)
        .env("JAT_CONFIG", config_home.join("jat").join("config.json"))
        .output()
        .unwrap();
    Outcome {
        code: output.status.code(),
        out: String::from_utf8(output.stdout).unwrap(),
        err: String::from_utf8(output.stderr).unwrap(),
    }
}

fn run(args: &[&str]) -> Outcome {
    jat(args, &temp_home("missing-config"))
}

fn assert_outcome(result: &Outcome, code: i32, out: &str, err: &str) {
    assert_eq!(
        (result.code, result.out.as_str(), result.err.as_str()),
        (Some(code), out, err)
    );
}

fn token_file(home: &Path) -> PathBuf {
    home.join("jat").join("token.json")
}

fn logged_in(name: &str, store: &str, token: bool) -> PathBuf {
    let home = temp_home(name);
    let dir = home.join("jat");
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
        &["list", "PROJ-1", "--version"],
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
    assert!(run(&["--help"]).out.contains("jat --version"));
}

#[test]
fn unknown_commands_print_the_usage_to_stderr_and_exit_2() {
    for args in [&["nope"][..], &["auth"], &["auth", "nope"]] {
        assert_outcome(&run(args), 2, "", USAGE);
    }
}

#[test]
fn an_unknown_option_exits_1() {
    let result = run(&["list", "PROJ-1", "--nope"]);
    assert_eq!(result.code, Some(1));
    assert!(result.err.starts_with("jat: Unknown option '--nope'"));
}

#[test]
fn check_and_force_are_unknown_outside_jat_update() {
    for option in ["--check", "--force"] {
        let result = run(&["list", "PROJ-1", option]);
        assert_eq!(result.code, Some(1));
        assert_eq!(result.out, "");
        assert!(
            result
                .err
                .starts_with(&format!("jat: Unknown option '{option}'")),
            "{option}"
        );
    }
}

#[test]
fn invalid_input_exits_1_with_a_message() {
    let cases: [(&[&str], &str); 8] = [
        (&["list", "bad"], "jat: Invalid Jira key: BAD\n"),
        (&["get", "bad"], "jat: Invalid Jira key: BAD\n"),
        (
            &["get", "PROJ-1", "--max-size", "0"],
            "jat: --max-size must be a positive number of MB\n",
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
            "jat: --site must look like <name>.atlassian.net\n",
        ),
        (
            &["auth", "login", "--site", "acme.atlassian.net"],
            "jat: --email is required\n",
        ),
        (&["upload", "PROJ-1"], "jat: No files to upload\n"),
        (
            &["upload", "nope", "a.log"],
            "jat: Invalid Jira key: NOPE\n",
        ),
        (
            &["upload", "PROJ-1", "missing-upload.log"],
            "jat: File not found: missing-upload.log\n",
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
        &["list", "PROJ-1"][..],
        &["get", "PROJ-1"],
        &["upload", "PROJ-1", file],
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
            &jat(&["auth", sub], &home),
            1,
            "",
            "jat: Unknown credential store: nope\n",
        );
    }
}

#[test]
fn auth_status_reports_a_token_in_the_file_store() {
    let home = logged_in("file-status-yes", "file", true);
    assert_outcome(
        &jat(&["auth", "status"], &home),
        0,
        &file_status(&home, "yes"),
        "",
    );
}

#[test]
fn auth_status_without_a_token_in_the_file_store_exits_1() {
    let home = logged_in("file-status-no", "file", false);
    assert_outcome(
        &jat(&["auth", "status"], &home),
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
    assert_outcome(&jat(&["auth", "logout"], &home), 0, &out, "");
}

#[test]
fn auth_logout_without_a_token_in_the_file_store() {
    let home = logged_in("file-logout-no", "file", false);
    assert_outcome(
        &jat(&["auth", "logout"], &home),
        0,
        "No token was stored.\n",
        "",
    );
}
