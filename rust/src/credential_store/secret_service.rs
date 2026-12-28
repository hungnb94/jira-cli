use std::io;

use super::account::assert_safe;
use super::{CredentialStore, SERVICE, StoreError, exit_code};
use crate::ctx::{Invocation, RunResult, Runner};

const SECRET_TOOL: &str = "secret-tool";
const LABEL: &str = "Jira API token";
const UNLOCK_PROMPT_TIMEOUT_MS: u64 = 120_000;

/// `NO_KEYRING` in `src/credential-store/secret-service.ts`, matched case-insensitively.
const NO_KEYRING: [&str; 7] = [
    "org.freedesktop.secrets",
    "not provided by any .service files",
    "autolaunch",
    "dbus_session_bus_address",
    "could not connect",
    "failed to connect",
    "no such file or directory",
];

fn no_keyring(stderr: &str) -> bool {
    let stderr = stderr.to_lowercase();
    NO_KEYRING.iter().any(|pattern| stderr.contains(pattern))
}

/// The Linux keyring through `secret-tool`.
pub struct SecretServiceStore<'a> {
    runner: &'a dyn Runner,
    service: &'static str,
}

impl<'a> SecretServiceStore<'a> {
    pub fn new(runner: &'a dyn Runner) -> Self {
        Self::for_service(runner, SERVICE)
    }

    pub fn for_service(runner: &'a dyn Runner, service: &'static str) -> Self {
        Self { runner, service }
    }

    fn secret_tool(
        &self,
        args: &[&str],
        stdin: Option<&str>,
        timeout_ms: Option<u64>,
    ) -> Result<RunResult, StoreError> {
        let invocation = Invocation {
            program: SECRET_TOOL.to_string(),
            args: args.iter().map(|arg| arg.to_string()).collect(),
            stdin: stdin.map(str::to_string),
            timeout_ms,
        };
        self.runner.run(&invocation).map_err(|error| {
            if error.kind() == io::ErrorKind::NotFound {
                StoreError::Unavailable(
                    "secret-tool is not installed (package libsecret-tools)".to_string(),
                )
            } else {
                StoreError::Failed(error.to_string())
            }
        })
    }

    fn lookup(&self, account: &str) -> Result<String, StoreError> {
        assert_safe("account", account)?;
        let result = self.secret_tool(
            &["lookup", "service", self.service, "account", account],
            None,
            Some(UNLOCK_PROMPT_TIMEOUT_MS),
        )?;
        Ok(if result.code == Some(0) {
            result.stdout.trim().to_string()
        } else {
            String::new()
        })
    }
}

impl CredentialStore for SecretServiceStore<'_> {
    fn id(&self) -> &'static str {
        "secret-service"
    }

    fn label(&self) -> String {
        "Secret Service keyring".to_string()
    }

    fn silent_read(&self, _prompt_on_read: bool) -> bool {
        true
    }

    fn read(&self, account: &str) -> Result<String, StoreError> {
        let token = self.lookup(account)?;
        if token.is_empty() {
            return Err(StoreError::Failed(
                "No token in the Secret Service keyring, or the keyring is locked or not running. Run: jira auth login".to_string(),
            ));
        }
        Ok(token)
    }

    fn has(&self, account: &str) -> Result<bool, StoreError> {
        Ok(!self.lookup(account)?.is_empty())
    }

    fn store(&self, account: &str, token: &str, _prompt_on_read: bool) -> Result<(), StoreError> {
        assert_safe("account", account)?;
        assert_safe("token", token)?;
        let label = format!("--label={LABEL}");
        let result = self.secret_tool(
            &["store", &label, "service", self.service, "account", account],
            Some(token),
            Some(UNLOCK_PROMPT_TIMEOUT_MS),
        )?;
        if result.code != Some(0) && no_keyring(&result.stderr) {
            return Err(StoreError::Unavailable(
                "no keyring daemon is running".to_string(),
            ));
        }
        if result.code != Some(0) {
            return Err(StoreError::Failed(format!(
                "secret-tool store failed (exit {}); unlock the keyring and accept its prompt, then log in again",
                exit_code(result.code)
            )));
        }
        if self.lookup(account)? != token {
            return Err(StoreError::Failed(
                "the keyring did not store the token".to_string(),
            ));
        }
        Ok(())
    }

    fn delete(&self, account: &str) -> Result<bool, StoreError> {
        if self.lookup(account)?.is_empty() {
            return Ok(false);
        }
        let result = self.secret_tool(
            &["clear", "service", self.service, "account", account],
            None,
            None,
        )?;
        if result.code != Some(0) {
            return Err(StoreError::Failed(format!(
                "secret-tool clear failed (exit {})",
                exit_code(result.code)
            )));
        }
        Ok(true)
    }
}
