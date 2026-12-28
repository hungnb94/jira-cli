//! Moves the login of the old `jat` binary to `jira`.

use std::fs::{self, File};
use std::path::{Path, PathBuf};

use crate::commands::shared::{home_unless_overridden, os_env, printable, store_deps};
use crate::config::{self, Config};
use crate::credential_store::{self, BoxedStore, LEGACY_STORE, StoreDeps, StoreError};
use crate::ctx::Ctx;

const OLD_DIR: &str = "jat";
const OLD_SERVICE: &str = "jat-jira-token";
const LOCK_FILE: &str = "move.lock";

pub struct Moved {
    pub config: Config,
    pub token: String,
}

/// `Ok(None)`: there is no `jat` login to move. `Err`: the `jat` login is as it was before.
pub fn move_login(ctx: &mut Ctx, new_config: &Path) -> Result<Option<Moved>, String> {
    let Ok(home) = home_unless_overridden(ctx, &["XDG_CONFIG_HOME"]) else {
        return Ok(None);
    };
    let old_dir = config::config_dir(os_env(ctx), &home).with_file_name(OLD_DIR);
    let old_config = os_env(ctx)("JAT_CONFIG")
        .filter(|path| !path.is_empty())
        .map_or_else(|| old_dir.join("config.json"), PathBuf::from);
    let config = match config::load_config(&old_config) {
        Ok(Some(config)) => config,
        Ok(None) => return Ok(None),
        Err(error) => {
            return Err(failure(
                &error.to_string(),
                "<name>.atlassian.net",
                "<email>",
            ));
        }
    };
    let failed = |reason: &str| failure(reason, &config.site, &config.email);
    let id = config.store.as_deref().unwrap_or(LEGACY_STORE);
    let new_deps = store_deps(ctx).map_err(|reason| failed(&reason))?;
    let _lock = lock_move(&new_deps.dir).map_err(|reason| failed(&reason))?;
    // Another run may have moved the login while this one waited for the lock.
    if new_config.exists() || !old_config.exists() {
        return Ok(None);
    }
    let old_deps = StoreDeps {
        runner: new_deps.runner,
        dir: old_dir,
        system_root: new_deps.system_root.clone(),
    };
    let mut transfer = Transfer {
        old: credential_store::by_id_for_service(OLD_SERVICE, id, &old_deps)
            .map_err(|reason| failed(&reason))?,
        new: credential_store::by_id(id, &new_deps).map_err(|reason| failed(&reason))?,
        config: &config,
        old_config: &old_config,
        new_config,
        created_token: false,
        wrote_config: false,
        set_aside: false,
    };
    let token = match transfer.run() {
        Ok(token) => token,
        // Another run finished the move first, so there is nothing to undo.
        Err(_) if transfer.was_done_elsewhere() => return Ok(None),
        Err(reason) => {
            transfer.undo();
            return Err(failed(&reason));
        }
    };
    let aside = set_aside_path(&old_config);
    if let Err(error) = fs::remove_file(&aside) {
        let _ = writeln!(
            ctx.err,
            "warning: cannot remove {}: {error}",
            aside.display()
        );
    }
    let _ = writeln!(ctx.err, "moved your jat login to jira");
    Ok(Some(Moved {
        config: config.clone(),
        token,
    }))
}

/// Held until dropped; the OS also releases it when the process dies, so a crash blocks nobody.
fn lock_move(dir: &Path) -> Result<File, String> {
    let path = dir.join(LOCK_FILE);
    config::create_private_dir(dir)
        .and_then(|()| {
            let mut options = File::options();
            options.write(true).create(true).truncate(false).open(&path)
        })
        .and_then(|file| file.lock().map(|()| file))
        .map_err(|error| format!("cannot lock {}: {error}", path.display()))
}

fn failure(reason: &str, site: &str, email: &str) -> String {
    format!(
        "could not move your jat login to jira: {reason}. The jat login is unchanged. \
         Run: jira auth login --site {} --email {}",
        printable(site),
        printable(email)
    )
}

fn set_aside_path(old_config: &Path) -> PathBuf {
    let mut path = old_config.as_os_str().to_owned();
    path.push(".moving");
    PathBuf::from(path)
}

fn text(error: StoreError) -> String {
    error.to_string()
}

struct Transfer<'a> {
    old: BoxedStore<'a>,
    new: BoxedStore<'a>,
    config: &'a Config,
    old_config: &'a Path,
    new_config: &'a Path,
    created_token: bool,
    wrote_config: bool,
    set_aside: bool,
}

impl<'a> Transfer<'a> {
    /// The old token is removed last, after the new login has been read back.
    fn run(&mut self) -> Result<String, String> {
        let config: &'a Config = self.config;
        let email = &config.email;
        let token = self.old.read(email).map_err(text)?;
        let prompt_on_read = !config.silent_read.unwrap_or(false);
        self.created_token = !self.new.has(email).map_err(text)?;
        self.new
            .store(email, &token, prompt_on_read)
            .map_err(text)?;
        self.check_new_token(&token, prompt_on_read)?;
        self.write_new_config()?;
        fs::rename(self.old_config, set_aside_path(self.old_config))
            .map_err(|error| format!("cannot rename {}: {error}", self.old_config.display()))?;
        self.set_aside = true;
        self.old.delete(email).map_err(text)?;
        Ok(token)
    }

    /// Reading a Keychain item that prompts would show the user one more dialog.
    fn check_new_token(&self, token: &str, prompt_on_read: bool) -> Result<(), String> {
        let email = &self.config.email;
        let stored = self.new.has(email).map_err(text)?
            && (!self.new.silent_read(prompt_on_read)
                || self.new.read(email).map_err(text)? == token);
        if stored {
            Ok(())
        } else {
            Err(format!("{} did not keep the token", self.new.label()))
        }
    }

    fn write_new_config(&mut self) -> Result<(), String> {
        self.wrote_config = true;
        let failed = |error: &dyn std::fmt::Display| {
            format!("cannot write {}: {error}", self.new_config.display())
        };
        config::save_config(self.new_config, self.config).map_err(|error| failed(&error))?;
        let written = config::load_config(self.new_config).map_err(|error| failed(&error))?;
        if written.as_ref() != Some(self.config) {
            return Err(failed(&"the file reads back differently"));
        }
        Ok(())
    }

    fn was_done_elsewhere(&self) -> bool {
        !self.set_aside && !self.old_config.exists() && self.new_config.exists()
    }

    fn undo(&self) {
        if self.set_aside {
            let _ = fs::rename(set_aside_path(self.old_config), self.old_config);
        }
        if self.wrote_config {
            let _ = fs::remove_file(self.new_config);
        }
        if self.created_token {
            let _ = self.new.delete(&self.config.email);
        }
    }
}
