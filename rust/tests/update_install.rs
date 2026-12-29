use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use jira::update::install::{Replace, old_path, remove_old_binary, replace_binary};

fn temp_dir() -> PathBuf {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "jat-install-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn replaces_the_binary_and_leaves_no_temp_file() {
    let dir = temp_dir();
    let exe = dir.join("jira");
    fs::write(&exe, "old").unwrap();
    replace_binary(&exe, b"new", Replace::InPlace).unwrap();
    assert_eq!(fs::read(&exe).unwrap(), b"new");
    assert_eq!(names(&dir), ["jira"]);
}

#[cfg(unix)]
#[test]
fn the_new_binary_is_executable() {
    use std::os::unix::fs::PermissionsExt;
    let dir = temp_dir();
    let exe = dir.join("jira");
    fs::write(&exe, "old").unwrap();
    replace_binary(&exe, b"new", Replace::InPlace).unwrap();
    assert_eq!(
        fs::metadata(&exe).unwrap().permissions().mode() & 0o777,
        0o755
    );
}

#[test]
fn windows_mode_moves_the_running_exe_to_jira_old_exe_first() {
    let dir = temp_dir();
    let exe = dir.join("jira.exe");
    fs::write(&exe, "old").unwrap();
    fs::write(old_path(&exe), "older").unwrap();
    replace_binary(&exe, b"new", Replace::MoveRunningAside).unwrap();
    assert_eq!(fs::read(&exe).unwrap(), b"new");
    assert_eq!(fs::read(dir.join("jira.old.exe")).unwrap(), b"old");
    assert_eq!(names(&dir), ["jira.exe", "jira.old.exe"]);
}

#[test]
fn removing_the_old_binary_is_quiet_when_it_is_absent() {
    let dir = temp_dir();
    let exe = dir.join("jira.exe");
    fs::write(&exe, "new").unwrap();
    remove_old_binary(&exe);
    fs::write(old_path(&exe), "old").unwrap();
    remove_old_binary(&exe);
    assert_eq!(names(&dir), ["jira.exe"]);
}

#[test]
fn a_missing_directory_fails_with_its_path_and_keeps_nothing() {
    let dir = temp_dir().join("gone");
    let exe = dir.join("jira");
    let error = replace_binary(&exe, b"new", Replace::InPlace).unwrap_err();
    assert!(error.contains(&dir.display().to_string()), "{error}");
    assert!(error.contains("does not use sudo"), "{error}");
    assert!(!dir.exists());
}

#[cfg(unix)]
#[test]
fn a_read_only_directory_fails_naming_it_and_keeps_the_old_binary() {
    use std::os::unix::fs::PermissionsExt;
    let dir = temp_dir();
    let exe = dir.join("jira");
    fs::write(&exe, "old").unwrap();
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o555)).unwrap();
    let writable = fs::File::create(dir.join("probe")).is_ok();
    let result = replace_binary(&exe, b"new", Replace::InPlace);
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
    if writable {
        return;
    }
    let error = result.unwrap_err();
    assert!(error.contains(&dir.display().to_string()), "{error}");
    assert_eq!(fs::read(&exe).unwrap(), b"old");
    assert_eq!(names(&dir), ["jira"]);
}

#[test]
fn a_failed_swap_removes_the_temp_file_and_restores_the_exe() {
    let dir = temp_dir();
    let exe = dir.join("jira.exe");
    fs::create_dir(&exe).unwrap();
    let error = replace_binary(&exe, b"new", Replace::InPlace).unwrap_err();
    assert!(error.contains("Could not replace"), "{error}");
    assert_eq!(names(&dir), ["jira.exe"]);
}
