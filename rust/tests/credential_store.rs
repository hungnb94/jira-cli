use std::fs;
use std::path::{Path, PathBuf};

use jat::credential_store::account::assert_safe;
use jat::credential_store::file::FileStore;
use jat::credential_store::json_file::AccountFile;
use jat::credential_store::{CredentialStore, StoreError};

const ACCOUNT: &str = "me@example.com";

/// Written by `createFileStore` in `src/credential-store/file.ts`: `zed@example.com` stored
/// first, then `me@example.com`, then both replaced.
const NODE_FIXTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/token.json");

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("jat-store-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&self.0, fs::Permissions::from_mode(0o700));
        }
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn failed(message: &str) -> StoreError {
    StoreError::Failed(message.to_string())
}

#[test]
fn assert_safe_accepts_the_node_character_set_only() {
    assert_eq!(assert_safe("account", "a.b_c@d+e=f/g-h9"), Ok(()));
    for bad in ["", "a b", "a\"b", "a\nb", "tök"] {
        assert_eq!(
            assert_safe("token", bad),
            Err(failed("token contains unsupported characters")),
            "{bad:?}"
        );
    }
}

#[test]
fn reads_a_file_written_by_node() {
    let file = AccountFile::new(Path::new(NODE_FIXTURE));
    assert_eq!(file.get(ACCOUNT), Ok(Some("secret-token".to_string())));
    assert_eq!(
        file.get("zed@example.com"),
        Ok(Some("zed-token-2".to_string()))
    );
    assert_eq!(file.get("nobody@example.com"), Ok(None));
}

#[test]
fn writes_the_same_bytes_as_node_for_the_same_calls() {
    let dir = TempDir::new("bytes");
    let store = FileStore::new(&dir.0);
    store.store("zed@example.com", "zed-token", true).unwrap();
    store.store(ACCOUNT, "old-token", true).unwrap();
    store.store("zed@example.com", "zed-token-2", true).unwrap();
    store.store(ACCOUNT, "secret-token", true).unwrap();
    assert_eq!(
        fs::read(dir.0.join("token.json")).unwrap(),
        fs::read(NODE_FIXTURE).unwrap()
    );
    assert!(
        !dir.0
            .join(format!("token.json.{}.tmp", std::process::id()))
            .exists()
    );
}

#[test]
fn keeps_node_key_order_when_rewriting_a_node_file() {
    let dir = TempDir::new("order");
    let path = dir.0.join("token.json");
    fs::copy(NODE_FIXTURE, &path).unwrap();
    let file = AccountFile::new(&path);
    file.set("new@example.com", "n").unwrap();
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "{\"accounts\":{\"zed@example.com\":\"zed-token-2\",\"me@example.com\":\"secret-token\",\"new@example.com\":\"n\"}}\n"
    );
}

#[test]
fn ignores_non_string_values_and_missing_accounts_like_node() {
    let dir = TempDir::new("shapes");
    let path = dir.0.join("token.json");
    let file = AccountFile::new(&path);
    for text in [
        "null",
        "{}",
        "5",
        "{\"accounts\":null}",
        "{\"accounts\":{\"me@example.com\":1}}",
    ] {
        fs::write(&path, text).unwrap();
        assert_eq!(file.get(ACCOUNT), Ok(None), "{text}");
    }
}

#[cfg(unix)]
#[test]
fn stores_the_token_in_a_0600_file_inside_a_0700_directory() {
    use std::os::unix::fs::PermissionsExt;
    let root = TempDir::new("modes");
    let dir = root.0.join("jat");
    FileStore::new(&dir)
        .store(ACCOUNT, "secret-token", true)
        .unwrap();
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&dir.join("token.json")), 0o600);
    assert_eq!(mode(&dir), 0o700);
}

#[cfg(unix)]
#[test]
fn replacing_a_token_tightens_a_loosened_file_mode() {
    use std::os::unix::fs::PermissionsExt;
    let dir = TempDir::new("loose");
    let path = dir.0.join("token.json");
    fs::write(&path, "{}").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    FileStore::new(&dir.0)
        .store(ACCOUNT, "secret-token", true)
        .unwrap();
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
}

#[test]
fn tokens_for_several_accounts_live_side_by_side() {
    let dir = TempDir::new("several");
    let store = FileStore::new(&dir.0);
    let path = dir.0.join("token.json");
    store
        .store("other@example.com", "other-token", true)
        .unwrap();
    assert_eq!(store.has(ACCOUNT), Ok(false));
    assert_eq!(
        store.read(ACCOUNT),
        Err(StoreError::Failed(format!(
            "No token in {}. Run: jat auth login",
            path.display()
        )))
    );
    store.store(ACCOUNT, "secret-token", true).unwrap();
    assert_eq!(
        store.read("other@example.com"),
        Ok("other-token".to_string())
    );
    assert_eq!(store.delete(ACCOUNT), Ok(true));
    assert_eq!(store.delete(ACCOUNT), Ok(false));
    assert_eq!(
        store.read("other@example.com"),
        Ok("other-token".to_string())
    );
}

#[test]
fn deleting_the_last_account_removes_the_file() {
    let dir = TempDir::new("delete");
    let store = FileStore::new(&dir.0);
    store.store(ACCOUNT, "secret-token", true).unwrap();
    assert_eq!(store.delete(ACCOUNT), Ok(true));
    assert_eq!(store.has(ACCOUNT), Ok(false));
    assert!(!dir.0.join("token.json").exists());
}

#[test]
fn a_corrupt_file_is_reported_on_read_but_does_not_block_logout_or_a_new_login() {
    let dir = TempDir::new("corrupt");
    let path = dir.0.join("token.json");
    let store = FileStore::new(&dir.0);
    fs::write(&path, "not json").unwrap();
    let Err(StoreError::Failed(message)) = store.read(ACCOUNT) else {
        panic!("a corrupt file must fail the read");
    };
    let prefix = format!("Could not read {} (", path.display());
    assert!(message.starts_with(&prefix), "{message}");
    assert!(
        message.ends_with("). Run: jat auth logout, then jat auth login"),
        "{message}"
    );
    assert_eq!(store.delete(ACCOUNT), Ok(true));
    assert!(!path.exists());
    fs::write(&path, "not json").unwrap();
    store.store(ACCOUNT, "secret-token", true).unwrap();
    assert_eq!(store.read(ACCOUNT), Ok("secret-token".to_string()));
}

#[cfg(unix)]
#[test]
fn a_failed_write_keeps_the_previous_token() {
    use std::os::unix::fs::PermissionsExt;
    let dir = TempDir::new("readonly");
    let store = FileStore::new(&dir.0);
    store.store(ACCOUNT, "old-token", true).unwrap();
    fs::set_permissions(&dir.0, fs::Permissions::from_mode(0o500)).unwrap();
    let result = store.store(ACCOUNT, "new-token", true);
    fs::set_permissions(&dir.0, fs::Permissions::from_mode(0o700)).unwrap();
    assert!(matches!(result, Err(StoreError::Failed(_))));
    assert_eq!(store.read(ACCOUNT), Ok("old-token".to_string()));
}

#[test]
fn unsafe_values_are_rejected_before_touching_the_file() {
    let dir = TempDir::new("unsafe");
    let store = FileStore::new(&dir.0);
    assert_eq!(
        store.store(ACCOUNT, "bad token", true),
        Err(failed("token contains unsupported characters"))
    );
    assert_eq!(
        store.has("bad account"),
        Err(failed("account contains unsupported characters"))
    );
    assert!(!dir.0.join("token.json").exists());
}

#[test]
fn the_file_store_is_labelled_and_always_silent() {
    let store = FileStore::new(Path::new("/cfg/jat"));
    assert_eq!(store.id(), "file");
    assert_eq!(
        store.label(),
        format!(
            "plaintext file {}",
            Path::new("/cfg/jat").join("token.json").display()
        )
    );
    assert!(store.silent_read(true));
}
