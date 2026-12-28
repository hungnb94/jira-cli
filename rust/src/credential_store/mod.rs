pub mod account;
pub mod dpapi;
pub mod file;
pub mod json_file;
pub mod keychain;
pub mod secret_service;

use std::fmt;
use std::path::PathBuf;

use crate::config::Config;
use crate::ctx::{Invocation, Platform, RunResult, Runner};

use dpapi::DpapiStore;
use file::FileStore;
use keychain::KeychainStore;
use secret_service::SecretServiceStore;

/// Under which the keyring stores file the token.
pub(crate) const SERVICE: &str = "jira-api-token";

/// The store a config written before stores were configurable used.
pub const LEGACY_STORE: &str = "keychain";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreError {
    /// The store cannot be used on this machine, so login may fall back to the next candidate.
    Unavailable(String),
    Failed(String),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable(message) | Self::Failed(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for StoreError {}

pub trait CredentialStore {
    fn id(&self) -> &'static str;
    fn label(&self) -> String;
    fn silent_read(&self, prompt_on_read: bool) -> bool;
    fn read(&self, account: &str) -> Result<String, StoreError>;
    fn has(&self, account: &str) -> Result<bool, StoreError>;
    fn store(&self, account: &str, token: &str, prompt_on_read: bool) -> Result<(), StoreError>;
    fn delete(&self, account: &str) -> Result<bool, StoreError>;
}

/// Node prints a killed child's exit code as `null`.
pub(crate) fn exit_code(code: Option<i32>) -> String {
    code.map_or_else(|| "null".to_string(), |code| code.to_string())
}

pub(crate) fn run_tool(
    runner: &dyn Runner,
    invocation: &Invocation,
) -> Result<RunResult, StoreError> {
    runner
        .run(invocation)
        .map_err(|error| StoreError::Failed(error.to_string()))
}

pub type BoxedStore<'a> = Box<dyn CredentialStore + 'a>;

pub struct StoreDeps<'a> {
    pub runner: &'a dyn Runner,
    /// Token files live in the per-user config directory, never next to `JIRA_CONFIG`.
    pub dir: PathBuf,
    pub system_root: Option<String>,
}

pub fn by_id<'a>(id: &str, deps: &StoreDeps<'a>) -> Result<BoxedStore<'a>, String> {
    by_id_for_service(SERVICE, id, deps)
}

/// `service` names the keyring entry; the file stores are told apart by `deps.dir` instead.
pub fn by_id_for_service<'a>(
    service: &'static str,
    id: &str,
    deps: &StoreDeps<'a>,
) -> Result<BoxedStore<'a>, String> {
    let store: BoxedStore<'a> = match id {
        "keychain" => Box::new(KeychainStore::for_service(deps.runner, service)),
        "secret-service" => Box::new(SecretServiceStore::for_service(deps.runner, service)),
        "file" => Box::new(FileStore::new(&deps.dir)),
        "dpapi" => Box::new(DpapiStore::new(
            deps.runner,
            &deps.dir,
            deps.system_root.as_deref(),
        )),
        _ => return Err(format!("Unknown credential store: {id}")),
    };
    Ok(store)
}

pub fn candidate_ids(platform: Platform) -> &'static [&'static str] {
    match platform {
        Platform::Mac => &["keychain"],
        Platform::Linux => &["secret-service", "file"],
        Platform::Windows => &["dpapi"],
    }
}

pub fn candidates<'a>(platform: Platform, deps: &StoreDeps<'a>) -> Vec<BoxedStore<'a>> {
    candidate_ids(platform)
        .iter()
        .map(|id| by_id(id, deps).expect("candidate ids are known stores"))
        .collect()
}

pub fn configured_store<'a>(
    config: &Config,
    deps: &StoreDeps<'a>,
) -> Result<BoxedStore<'a>, String> {
    by_id(config.store.as_deref().unwrap_or(LEGACY_STORE), deps)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkippedStore {
    pub label: String,
    pub reason: String,
}

/// Only an unavailable store falls through to the next candidate; any other failure stops login.
pub fn store_with_fallback<'a>(
    candidates: Vec<BoxedStore<'a>>,
    account: &str,
    token: &str,
    prompt_on_read: bool,
) -> Result<(BoxedStore<'a>, Vec<SkippedStore>), String> {
    let mut skipped = Vec::new();
    for store in candidates {
        match store.store(account, token, prompt_on_read) {
            Ok(()) => return Ok((store, skipped)),
            Err(StoreError::Unavailable(reason)) => skipped.push(SkippedStore {
                label: store.label(),
                reason,
            }),
            Err(StoreError::Failed(reason)) => {
                return Err(format!(
                    "Could not store the token in {}: {reason}",
                    store.label()
                ));
            }
        }
    }
    let reasons = skipped
        .iter()
        .map(|skip| format!("{}: {}", skip.label, skip.reason))
        .collect::<Vec<_>>()
        .join("; ");
    Err(format!("Could not store the token ({reasons})"))
}
