use std::ffi::OsString;
use std::path::{Path, PathBuf};

use jat::config::{Config, config_dir, config_path, load_config};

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
    assert_eq!(dir, Path::new("/xdg").join("jat"));
}

#[test]
fn config_dir_falls_back_to_home_when_xdg_config_home_is_empty_or_unset() {
    let expected = home().join(".config").join("jat");
    assert_eq!(
        config_dir(env(&[("XDG_CONFIG_HOME", "")]), &home()),
        expected
    );
    assert_eq!(config_dir(env(&[]), &home()), expected);
}

#[test]
fn config_path_uses_jat_config_when_set() {
    let path = config_path(
        env(&[("JAT_CONFIG", "/tmp/jat.json"), ("XDG_CONFIG_HOME", "/xdg")]),
        &home(),
    );
    assert_eq!(path, PathBuf::from("/tmp/jat.json"));
}

#[test]
fn config_path_defaults_to_config_json_in_the_config_dir() {
    assert_eq!(
        config_path(
            env(&[("JAT_CONFIG", ""), ("XDG_CONFIG_HOME", "/xdg")]),
            &home()
        ),
        Path::new("/xdg").join("jat").join("config.json")
    );
    assert_eq!(
        config_path(env(&[]), &home()),
        home().join(".config").join("jat").join("config.json")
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
