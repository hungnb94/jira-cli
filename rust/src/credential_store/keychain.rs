use super::account::assert_safe;
use super::{CredentialStore, SERVICE, StoreError, exit_code, run_tool};
use crate::ctx::{Invocation, RunResult, Runner};

const SECURITY: &str = "/usr/bin/security";
const ITEM_NOT_FOUND: i32 = 44;
const USER_PROMPT_TIMEOUT_MS: u64 = 120_000;

/// The macOS Keychain through `security`.
pub struct KeychainStore<'a> {
    runner: &'a dyn Runner,
    service: &'static str,
}

impl<'a> KeychainStore<'a> {
    pub fn new(runner: &'a dyn Runner) -> Self {
        Self::for_service(runner, SERVICE)
    }

    pub fn for_service(runner: &'a dyn Runner, service: &'static str) -> Self {
        Self { runner, service }
    }

    fn security(
        &self,
        args: &[&str],
        stdin: Option<String>,
        timeout_ms: Option<u64>,
    ) -> Result<RunResult, StoreError> {
        run_tool(
            self.runner,
            &Invocation {
                program: SECURITY.to_string(),
                args: args.iter().map(|arg| arg.to_string()).collect(),
                stdin,
                timeout_ms,
            },
        )
    }
}

impl CredentialStore for KeychainStore<'_> {
    fn id(&self) -> &'static str {
        "keychain"
    }

    fn label(&self) -> String {
        "macOS Keychain".to_string()
    }

    fn silent_read(&self, prompt_on_read: bool) -> bool {
        !prompt_on_read
    }

    fn read(&self, account: &str) -> Result<String, StoreError> {
        assert_safe("account", account)?;
        let result = self.security(
            &[
                "find-generic-password",
                "-s",
                self.service,
                "-a",
                account,
                "-w",
            ],
            None,
            Some(USER_PROMPT_TIMEOUT_MS),
        )?;
        match result.code {
            Some(0) => Ok(result.stdout.trim().to_string()),
            Some(ITEM_NOT_FOUND) => Err(StoreError::Failed(
                "No token in Keychain. Run: jira auth login".to_string(),
            )),
            _ => Err(StoreError::Failed(
                "Could not read the token from Keychain (denied or timed out)".to_string(),
            )),
        }
    }

    fn has(&self, account: &str) -> Result<bool, StoreError> {
        assert_safe("account", account)?;
        let result = self.security(
            &["find-generic-password", "-s", self.service, "-a", account],
            None,
            None,
        )?;
        Ok(result.code == Some(0))
    }

    // The token goes through stdin of `security -i` so it never appears in argv (visible to `ps`).
    // `-T ""` trusts no application, so every read shows a macOS dialog the user must approve.
    fn store(&self, account: &str, token: &str, prompt_on_read: bool) -> Result<(), StoreError> {
        assert_safe("account", account)?;
        assert_safe("token", token)?;
        // `-U` would keep the old item's access list, so the old item is deleted first.
        self.delete(account)?;
        let trust = if prompt_on_read { " -T \"\"" } else { "" };
        let command = format!(
            "add-generic-password -s \"{}\" -a \"{account}\"{trust} -w \"{token}\"\n",
            self.service
        );
        let result = self.security(&["-i"], Some(command), None)?;
        if result.code != Some(0) {
            return Err(StoreError::Failed(format!(
                "security exited with {}",
                exit_code(result.code)
            )));
        }
        if !self.has(account)? {
            return Err(StoreError::Failed(
                "Keychain did not store the token".to_string(),
            ));
        }
        Ok(())
    }

    fn delete(&self, account: &str) -> Result<bool, StoreError> {
        assert_safe("account", account)?;
        let result = self.security(
            &["delete-generic-password", "-s", self.service, "-a", account],
            None,
            None,
        )?;
        match result.code {
            Some(0) => Ok(true),
            Some(ITEM_NOT_FOUND) => Ok(false),
            code => Err(StoreError::Failed(format!(
                "Could not remove the token from Keychain (security exited with {})",
                exit_code(code)
            ))),
        }
    }
}
