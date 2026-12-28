use std::ffi::OsString;
use std::path::{Path, PathBuf};

use jira::config::{Config, config_dir, config_path, home_dir, load_config, save_config};

fn env(vars: &[(&str, &str)]) -> impl Fn(&str) -> Option<OsString> {
    let vars: Vec<(String, OsString)> = vars
        .iter()
        .map(|(name, value)| (name.to_string(), OsString::from(value)))
        .collect();
    move |name| {
        vars.iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.clone())
    }
}

fn home() -> PathBuf {
    PathBuf::from("/home/me")
}

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

#[test]
fn config_dir_uses_xdg_config_home_when_set() {
    let dir = config_dir(env(&[("XDG_CONFIG_HOME", "/xdg")]), &home());
    assert_eq!(dir, Path::new("/xdg").join("jira"));
}

#[test]
fn config_dir_falls_back_to_home_when_xdg_config_home_is_empty_or_unset() {
    let expected = home().join(".config").join("jira");
    assert_eq!(
        config_dir(env(&[("XDG_CONFIG_HOME", "")]), &home()),
        expected
    );
    assert_eq!(config_dir(env(&[]), &home()), expected);
}

#[test]
fn config_path_uses_jira_config_when_set() {
    let path = config_path(
        env(&[
            ("JIRA_CONFIG", "/tmp/jira.json"),
            ("XDG_CONFIG_HOME", "/xdg"),
        ]),
        &home(),
    );
    assert_eq!(path, PathBuf::from("/tmp/jira.json"));
}

#[test]
fn config_path_defaults_to_config_json_in_the_config_dir() {
    assert_eq!(
        config_path(
            env(&[("JIRA_CONFIG", ""), ("XDG_CONFIG_HOME", "/xdg")]),
            &home()
        ),
        Path::new("/xdg").join("jira").join("config.json")
    );
    assert_eq!(
        config_path(env(&[]), &home()),
        home().join(".config").join("jira").join("config.json")
    );
}

#[test]
fn a_missing_config_file_means_no_config() {
    let missing = fixture("does-not-exist.json");
    assert_eq!(load_config(&missing).unwrap(), None);
}

#[test]
fn reads_a_config_written_by_node_with_every_field() {
    assert_eq!(
        load_config(&fixture("config-full.json")).unwrap(),
        Some(Config {
            site: "acme.atlassian.net".to_string(),
            email: "me@example.com".to_string(),
            api_base: "https://api.atlassian.com/ex/jira/abc-123".to_string(),
            store: Some("keychain".to_string()),
            silent_read: Some(true),
        })
    );
}

#[test]
fn reads_a_config_written_by_node_without_store_and_silent_read() {
    assert_eq!(
        load_config(&fixture("config-minimal.json")).unwrap(),
        Some(Config {
            site: "acme.atlassian.net".to_string(),
            email: "me@example.com".to_string(),
            api_base: "https://acme.atlassian.net".to_string(),
            store: None,
            silent_read: None,
        })
    );
}

#[test]
fn ignores_keys_it_does_not_know() {
    assert_eq!(
        load_config(&fixture("config-extra-keys.json")).unwrap(),
        Some(Config {
            site: "acme.atlassian.net".to_string(),
            email: "me@example.com".to_string(),
            api_base: "https://acme.atlassian.net".to_string(),
            store: Some("dpapi-file".to_string()),
            silent_read: Some(false),
        })
    );
}

#[test]
fn broken_json_is_an_error() {
    let error = load_config(&fixture("config-broken.json")).unwrap_err();
    assert!(error.to_string().contains("config-broken.json"), "{error}");
}

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("jat-config-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn full_config() -> Config {
    Config {
        site: "acme.atlassian.net".to_string(),
        email: "me@example.com".to_string(),
        api_base: "https://acme.atlassian.net".to_string(),
        store: Some("file".to_string()),
        silent_read: Some(false),
    }
}

#[test]
fn save_config_writes_json_stringify_with_two_spaces_in_node_key_order() {
    let dir = temp_dir("full");
    let path = dir.join("nested").join("config.json");
    save_config(&path, &full_config()).unwrap();
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "{\n  \"site\": \"acme.atlassian.net\",\n  \"email\": \"me@example.com\",\n  \"apiBase\": \"https://acme.atlassian.net\",\n  \"store\": \"file\",\n  \"silentRead\": false\n}\n"
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn save_config_leaves_out_unset_optional_keys_like_node() {
    let dir = temp_dir("minimal");
    let path = dir.join("config.json");
    let config = Config {
        store: None,
        silent_read: None,
        ..full_config()
    };
    save_config(&path, &config).unwrap();
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "{\n  \"site\": \"acme.atlassian.net\",\n  \"email\": \"me@example.com\",\n  \"apiBase\": \"https://acme.atlassian.net\"\n}\n"
    );
    assert_eq!(load_config(&path).unwrap(), Some(config));
    std::fs::remove_dir_all(dir).unwrap();
}

#[cfg(unix)]
#[test]
fn save_config_makes_a_private_dir_and_a_private_new_file() {
    use std::os::unix::fs::PermissionsExt;
    let dir = temp_dir("modes");
    let path = dir.join("jira").join("config.json");
    save_config(&path, &full_config()).unwrap();
    let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&dir.join("jira")), 0o700);
    assert_eq!(mode(&path), 0o600);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn home_dir_reads_the_platform_home_variable() {
    let name = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    assert_eq!(home_dir(env(&[(name, "/home/me")])), Some(home()));
    assert_eq!(home_dir(env(&[(name, "")])), None);
    assert_eq!(home_dir(env(&[])), None);
}
