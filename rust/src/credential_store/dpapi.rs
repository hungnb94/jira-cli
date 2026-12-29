use std::path::{Path, PathBuf};

use super::account::assert_safe;
use super::json_file::AccountFile;
use super::{CredentialStore, StoreError, exit_code, run_tool};
use crate::ctx::{Invocation, RunResult, Runner};

const POWERSHELL_TIMEOUT_MS: u64 = 30_000;

const PROTECT: &str = "$plain = [Console]::In.ReadToEnd().Trim(); \
    $secure = ConvertTo-SecureString -String $plain -AsPlainText -Force; \
    ConvertFrom-SecureString -SecureString $secure";

const UNPROTECT: &str = "$blob = [Console]::In.ReadToEnd().Trim(); \
    $secure = ConvertTo-SecureString -String $blob; \
    [System.Net.NetworkCredential]::new(\"\", $secure).Password";

/// Only hex reaches PowerShell, so a tampered file cannot inject script.
fn is_blob(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// `src/credential-store/dpapi.ts`: a DPAPI blob per account in `token.dpapi.json`.
pub struct DpapiStore<'a> {
    runner: &'a dyn Runner,
    file: AccountFile,
    powershell: String,
}

impl<'a> DpapiStore<'a> {
    pub fn new(runner: &'a dyn Runner, dir: &Path, system_root: Option<&str>) -> Self {
        let root = system_root.unwrap_or(r"C:\Windows").replace('/', "\\");
        Self {
            runner,
            file: AccountFile::new(&dir.join("token.dpapi.json")),
            powershell: format!(
                r"{}\System32\WindowsPowerShell\v1.0\powershell.exe",
                root.trim_end_matches('\\')
            ),
        }
    }

    fn path(&self) -> PathBuf {
        self.file.path().to_path_buf()
    }

    fn run_script(&self, script: &str, input: &str) -> Result<RunResult, StoreError> {
        let args = [
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            script,
        ];
        run_tool(
            self.runner,
            &Invocation {
                program: self.powershell.clone(),
                args: args.iter().map(|arg| arg.to_string()).collect(),
                stdin: Some(input.to_string()),
                timeout_ms: Some(POWERSHELL_TIMEOUT_MS),
            },
        )
    }

    fn blob_for(&self, account: &str) -> Result<Option<String>, StoreError> {
        assert_safe("account", account)?;
        Ok(self.file.get(account)?.filter(|blob| is_blob(blob)))
    }
}

impl CredentialStore for DpapiStore<'_> {
    fn id(&self) -> &'static str {
        "dpapi"
    }

    fn label(&self) -> String {
        format!("DPAPI-encrypted file {}", self.path().display())
    }

    fn silent_read(&self, _prompt_on_read: bool) -> bool {
        true
    }

    fn read(&self, account: &str) -> Result<String, StoreError> {
        let Some(blob) = self.blob_for(account)? else {
            return Err(StoreError::Failed(format!(
                "No token in {}. Run: jira auth login",
                self.path().display()
            )));
        };
        let result = self.run_script(UNPROTECT, &blob)?;
        let token = result.stdout.trim();
        if result.code != Some(0) || token.is_empty() {
            return Err(StoreError::Failed(format!(
                "Could not decrypt the token (PowerShell exit {}); it only works for the Windows user who ran jira auth login. Run: jira auth login",
                exit_code(result.code)
            )));
        }
        Ok(token.to_string())
    }

    fn has(&self, account: &str) -> Result<bool, StoreError> {
        Ok(self.blob_for(account)?.is_some())
    }

    fn store(&self, account: &str, token: &str, _prompt_on_read: bool) -> Result<(), StoreError> {
        assert_safe("account", account)?;
        assert_safe("token", token)?;
        let result = self.run_script(PROTECT, token)?;
        let blob = result.stdout.trim();
        if result.code != Some(0) || !is_blob(blob) {
            return Err(StoreError::Failed(format!(
                "PowerShell could not encrypt the token (exit {})",
                exit_code(result.code)
            )));
        }
        self.file.set(account, blob)
    }

    fn delete(&self, account: &str) -> Result<bool, StoreError> {
        assert_safe("account", account)?;
        self.file.remove(account)
    }
}
