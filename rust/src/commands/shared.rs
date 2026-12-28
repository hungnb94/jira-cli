use std::ffi::OsString;
use std::path::PathBuf;

use crate::config::{self, Config};
use crate::credential_store::{self, BoxedStore, StoreDeps};
use crate::ctx::Ctx;
use crate::legacy_jat;
pub use crate::safe_name::printable;

pub struct Session<'a> {
    pub config: Config,
    pub store: BoxedStore<'a>,
    /// Set when this run moved the login, so the token is not read a second time.
    moved_token: Option<String>,
}

impl Session<'_> {
    pub fn token(&self) -> Result<String, String> {
        match &self.moved_token {
            Some(token) => Ok(token.clone()),
            None => self
                .store
                .read(&self.config.email)
                .map_err(|error| error.to_string()),
        }
    }
}

pub fn os_env<'a>(ctx: &'a Ctx) -> impl Fn(&str) -> Option<OsString> + 'a {
    move |name| (ctx.env)(name).map(OsString::from)
}

/// Never falls back to an empty home: that would put the config and token under the cwd.
pub fn home_unless_overridden(ctx: &Ctx, overrides: &[&str]) -> Result<PathBuf, String> {
    if overrides
        .iter()
        .any(|name| (ctx.env)(name).is_some_and(|value| !value.is_empty()))
    {
        return Ok(PathBuf::new());
    }
    let name = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    config::home_dir(os_env(ctx))
        .ok_or_else(|| format!("cannot find the home directory; set {name}"))
}

pub fn store_deps<'a>(ctx: &Ctx<'a>) -> Result<StoreDeps<'a>, String> {
    let home = home_unless_overridden(ctx, &["XDG_CONFIG_HOME"])?;
    Ok(StoreDeps {
        runner: ctx.runner,
        dir: config::config_dir(os_env(ctx), &home),
        system_root: (ctx.env)("SystemRoot"),
    })
}

pub fn config_path(ctx: &Ctx) -> Result<PathBuf, String> {
    let home = home_unless_overridden(ctx, &["JIRA_CONFIG", "XDG_CONFIG_HOME"])?;
    Ok(config::config_path(os_env(ctx), &home))
}

/// `Ok(None)` means not logged in. Without a config of its own, moves the `jat` login over.
pub fn session<'a>(ctx: &mut Ctx<'a>) -> Result<Option<Session<'a>>, String> {
    let path = config_path(ctx)?;
    let load = || config::load_config(&path).map_err(|error| error.to_string());
    let (config, moved_token) = match load()? {
        Some(config) => (config, None),
        None => match legacy_jat::move_login(ctx, &path)? {
            Some(moved) => (moved.config, Some(moved.token)),
            // Another run may have finished the move in the meantime.
            None => match load()? {
                Some(config) => (config, None),
                None => return Ok(None),
            },
        },
    };
    let store = credential_store::configured_store(&config, &store_deps(ctx)?)?;
    Ok(Some(Session {
        config,
        store,
        moved_token,
    }))
}

pub fn fail(ctx: &mut Ctx, message: &str) -> i32 {
    let _ = writeln!(ctx.err, "jira: {message}");
    1
}
