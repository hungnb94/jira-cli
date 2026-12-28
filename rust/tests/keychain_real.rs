//! Smoke tests against the real login Keychain. Run by hand on macOS:
//! `cargo test --test keychain_real -- --ignored`.
#![cfg(target_os = "macos")]

use std::io::Write as _;
use std::process::{Command, Stdio};

use jira::credential_store::CredentialStore;
use jira::credential_store::keychain::KeychainStore;
use jira::ctx::ProcessRunner;

const SECURITY: &str = "/usr/bin/security";
const SERVICE: &str = "jira-api-token";

/// Deletes the test item even when an assertion fails.
struct SmokeAccount(String);

impl SmokeAccount {
    fn new(name: &str) -> Self {
        let account = Self(format!(
            "jat-smoke-{name}-{}@example.com",
            std::process::id()
        ));
        account.remove();
        account
    }

    fn remove(&self) {
        let _ = Command::new(SECURITY)
            .args(["delete-generic-password", "-s", SERVICE, "-a", &self.0])
            .output();
    }
}

impl Drop for SmokeAccount {
    fn drop(&mut self) {
        self.remove();
    }
}

fn token() -> String {
    format!("smoke-token-{}", std::process::id())
}

#[test]
#[ignore = "touches the real login Keychain"]
fn node_reads_a_token_rust_stored() {
    let account = SmokeAccount::new("rust-to-node");
    let token = token();
    // Silent read keeps the test free of the macOS prompt; the prompting item is checked by hand.
    KeychainStore::new(&ProcessRunner)
        .store(&account.0, &token, false)
        .unwrap();
    let output = Command::new(SECURITY)
        .args([
            "find-generic-password",
            "-s",
            SERVICE,
            "-a",
            &account.0,
            "-w",
        ])
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_eq!(String::from_utf8(output.stdout).unwrap().trim(), token);
}

#[test]
#[ignore = "touches the real login Keychain"]
fn rust_reads_a_token_node_stored() {
    let account = SmokeAccount::new("node-to-rust");
    let token = token();
    let mut child = Command::new(SECURITY)
        .arg("-i")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    writeln!(
        child.stdin.take().unwrap(),
        "add-generic-password -s \"{SERVICE}\" -a \"{}\" -w \"{token}\"",
        account.0
    )
    .unwrap();
    assert!(child.wait().unwrap().success());
    let store = KeychainStore::new(&ProcessRunner);
    assert!(store.has(&account.0).unwrap());
    assert_eq!(store.read(&account.0).unwrap(), token);
    assert!(store.delete(&account.0).unwrap());
    assert!(!store.has(&account.0).unwrap());
}
