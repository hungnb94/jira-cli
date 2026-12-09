pub mod account;
pub mod dpapi;
pub mod file;
pub mod json_file;
pub mod keychain;
pub mod secret_service;

use std::fmt;

use crate::ctx::{Invocation, RunResult, Runner};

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
