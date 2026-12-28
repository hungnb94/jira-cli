use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Replace {
    InPlace,
    MoveRunningAside,
}

impl Replace {
    pub fn current() -> Self {
        if cfg!(windows) {
            Self::MoveRunningAside
        } else {
            Self::InPlace
        }
    }
}

fn sibling(exe: &Path, name: String) -> PathBuf {
    exe.with_file_name(name)
}

fn stem(exe: &Path) -> String {
    exe.file_stem().map_or_else(
        || "jira".to_string(),
        |stem| stem.to_string_lossy().into_owned(),
    )
}

pub fn temp_path(exe: &Path) -> PathBuf {
    sibling(exe, format!("{}.new.tmp", stem(exe)))
}

pub fn old_path(exe: &Path) -> PathBuf {
    sibling(exe, format!("{}.old.exe", stem(exe)))
}

fn dir_of(exe: &Path) -> &Path {
    exe.parent().unwrap_or_else(|| Path::new("."))
}

fn write_temp(exe: &Path, tmp: &Path, bytes: &[u8]) -> Result<(), String> {
    let failed = |error: std::io::Error| {
        format!(
            "Cannot write to {}: {error}. Reinstall jira into a writable directory or fix its permissions; jira does not use sudo.",
            dir_of(exe).display()
        )
    };
    let mut file = File::create(tmp).map_err(failed)?;
    file.write_all(bytes)
        .and_then(|()| file.flush())
        .map_err(failed)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(tmp, fs::Permissions::from_mode(0o755)).map_err(failed)?;
    }
    Ok(())
}

fn swap(exe: &Path, tmp: &Path, replace: Replace) -> Result<(), String> {
    let failed = |error: std::io::Error| format!("Could not replace {}: {error}", exe.display());
    match replace {
        Replace::InPlace => fs::rename(tmp, exe).map_err(failed),
        Replace::MoveRunningAside => {
            let old = old_path(exe);
            let _ = fs::remove_file(&old);
            fs::rename(exe, &old).map_err(failed)?;
            fs::rename(tmp, exe).map_err(|error| {
                let _ = fs::rename(&old, exe);
                failed(error)
            })
        }
    }
}

/// Writes next to `exe` and renames over it, so a failure leaves the previous binary in place and
/// no temp file behind.
pub fn replace_binary(exe: &Path, bytes: &[u8], replace: Replace) -> Result<(), String> {
    let tmp = temp_path(exe);
    let result = write_temp(exe, &tmp, bytes).and_then(|()| swap(exe, &tmp, replace));
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

pub fn remove_old_binary(exe: &Path) {
    let _ = fs::remove_file(old_path(exe));
}

pub fn cleanup_at_startup() {
    if cfg!(windows)
        && let Ok(exe) = std::env::current_exe()
    {
        remove_old_binary(&exe);
    }
}
