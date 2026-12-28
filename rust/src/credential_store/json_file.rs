use std::fmt;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde::de::{self, MapAccess, Visitor};
use serde_json::Value;

use super::StoreError;
use crate::config::create_private_dir;

/// Insertion-ordered like a JS object, so a rewrite keeps the bytes Node would write.
#[derive(Debug, Default)]
struct Accounts(Vec<(String, String)>);

impl Accounts {
    fn get(&self, account: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(key, _)| key == account)
            .map(|(_, value)| value.as_str())
    }

    fn set(&mut self, account: &str, value: &str) {
        match self.0.iter_mut().find(|(key, _)| key == account) {
            Some(entry) => entry.1 = value.to_string(),
            None => self.0.push((account.to_string(), value.to_string())),
        }
    }

    fn remove(&mut self, account: &str) -> bool {
        let before = self.0.len();
        self.0.retain(|(key, _)| key != account);
        self.0.len() != before
    }

    fn to_json(&self) -> String {
        let entries: Vec<String> = self
            .0
            .iter()
            .map(|(key, value)| {
                format!(
                    "{}:{}",
                    Value::from(key.as_str()),
                    Value::from(value.as_str())
                )
            })
            .collect();
        format!("{{\"accounts\":{{{}}}}}\n", entries.join(","))
    }
}

impl<'de> Deserialize<'de> for Accounts {
    fn deserialize<D: de::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct AccountsVisitor;

        impl<'de> Visitor<'de> for AccountsVisitor {
            type Value = Accounts;

            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("an object")
            }

            fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Accounts, M::Error> {
                let mut accounts = Accounts::default();
                while let Some(key) = map.next_key::<String>()? {
                    match map.next_value::<Value>()? {
                        Value::String(value) => accounts.set(&key, &value),
                        // JSON.parse keeps the last duplicate, so a later non-string drops the key.
                        _ => {
                            accounts.remove(&key);
                        }
                    }
                }
                Ok(accounts)
            }
        }

        deserializer.deserialize_map(AccountsVisitor)
    }
}

#[derive(Deserialize)]
struct Document {
    accounts: Accounts,
}

fn parse(text: &str) -> Result<Accounts, serde_json::Error> {
    // Node runs `Object.entries(data?.accounts ?? {})`: arrays and strings give index keys,
    // anything else that is not an object gives no entries.
    let value: Value = serde_json::from_str(text)?;
    let mut accounts = Accounts::default();
    match value.get("accounts") {
        Some(Value::Object(_)) => {
            return serde_json::from_str::<Document>(text).map(|document| document.accounts);
        }
        Some(Value::Array(items)) => {
            for (index, item) in items.iter().enumerate() {
                if let Value::String(item) = item {
                    accounts.set(&index.to_string(), item);
                }
            }
        }
        // Splits by UTF-16 unit like JS; a lone surrogate half becomes U+FFFD.
        Some(Value::String(text)) => {
            for (index, unit) in text.encode_utf16().enumerate() {
                accounts.set(&index.to_string(), &String::from_utf16_lossy(&[unit]));
            }
        }
        _ => {}
    }
    Ok(accounts)
}

fn remove_if_present(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

fn write_new_private_file(path: &Path, text: &str) -> io::Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)?.write_all(text.as_bytes())
}

/// A fresh file renamed over the old one, so the 0600 mode always applies and a failed write
/// never leaves the old token deleted with no new one stored.
fn replace_private_file(path: &Path, text: &str) -> io::Result<()> {
    if let Some(dir) = path.parent().filter(|dir| !dir.as_os_str().is_empty()) {
        create_private_dir(dir)?;
    }
    let mut temp = path.as_os_str().to_owned();
    temp.push(format!(".{}.tmp", std::process::id()));
    let temp = PathBuf::from(temp);
    remove_if_present(&temp)?;
    let result = write_new_private_file(&temp, text).and_then(|()| fs::rename(&temp, path));
    if result.is_err() {
        let _ = remove_if_present(&temp);
    }
    result
}

/// The `{"accounts":{...}}` file shared by the `file` and `dpapi` stores
/// (`src/credential-store/json-file.ts`).
pub struct AccountFile {
    path: PathBuf,
}

impl AccountFile {
    pub fn new(path: &Path) -> Self {
        Self {
            path: path.to_path_buf(),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn read_text(&self) -> io::Result<Option<String>> {
        match fs::read_to_string(&self.path) {
            Ok(text) => Ok(Some(text)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn load(&self) -> Result<Accounts, StoreError> {
        let loaded = self
            .read_text()
            .map_err(|error| error.to_string())
            .and_then(|text| {
                text.map_or_else(
                    || Ok(Accounts::default()),
                    |text| parse(&text).map_err(|error| error.to_string()),
                )
            });
        loaded.map_err(|reason| {
            StoreError::Failed(format!(
                "Could not read {} ({reason}). Run: jira auth logout, then jira auth login",
                self.path.display()
            ))
        })
    }

    /// `None` when the file is unreadable or corrupt, so logout and a new login still work.
    fn load_tolerant(&self) -> Option<Accounts> {
        match self.read_text() {
            Ok(None) => Some(Accounts::default()),
            Ok(Some(text)) => parse(&text).ok(),
            Err(_) => None,
        }
    }

    fn save(&self, accounts: &Accounts) -> Result<(), StoreError> {
        let result = if accounts.0.is_empty() {
            remove_if_present(&self.path)
        } else {
            replace_private_file(&self.path, &accounts.to_json())
        };
        result.map_err(|error| StoreError::Failed(error.to_string()))
    }

    pub fn get(&self, account: &str) -> Result<Option<String>, StoreError> {
        Ok(self.load()?.get(account).map(str::to_string))
    }

    pub fn set(&self, account: &str, value: &str) -> Result<(), StoreError> {
        let mut accounts = self.load_tolerant().unwrap_or_default();
        accounts.set(account, value);
        self.save(&accounts)
    }

    pub fn remove(&self, account: &str) -> Result<bool, StoreError> {
        let Some(mut accounts) = self.load_tolerant() else {
            remove_if_present(&self.path).map_err(|error| StoreError::Failed(error.to_string()))?;
            return Ok(true);
        };
        if !accounts.remove(account) {
            return Ok(false);
        }
        self.save(&accounts)?;
        Ok(true)
    }
}
