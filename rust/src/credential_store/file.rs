use std::path::Path;

use super::account::assert_safe;
use super::json_file::AccountFile;
use super::{CredentialStore, StoreError};

pub struct FileStore {
    file: AccountFile,
}

impl FileStore {
    pub fn new(dir: &Path) -> Self {
        Self {
            file: AccountFile::new(&dir.join("token.json")),
        }
    }

    fn token_for(&self, account: &str) -> Result<Option<String>, StoreError> {
        assert_safe("account", account)?;
        Ok(self.file.get(account)?.filter(|token| !token.is_empty()))
    }
}

impl CredentialStore for FileStore {
    fn id(&self) -> &'static str {
        "file"
    }

    fn label(&self) -> String {
        format!("plaintext file {}", self.file.path().display())
    }

    fn silent_read(&self, _prompt_on_read: bool) -> bool {
        true
    }

    fn read(&self, account: &str) -> Result<String, StoreError> {
        self.token_for(account)?.ok_or_else(|| {
            StoreError::Failed(format!(
                "No token in {}. Run: jira auth login",
                self.file.path().display()
            ))
        })
    }

    fn has(&self, account: &str) -> Result<bool, StoreError> {
        Ok(self.token_for(account)?.is_some())
    }

    fn store(&self, account: &str, token: &str, _prompt_on_read: bool) -> Result<(), StoreError> {
        assert_safe("account", account)?;
        assert_safe("token", token)?;
        self.file.set(account, token)
    }

    fn delete(&self, account: &str) -> Result<bool, StoreError> {
        assert_safe("account", account)?;
        self.file.remove(account)
    }
}
