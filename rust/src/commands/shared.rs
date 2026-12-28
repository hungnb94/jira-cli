use std::ffi::OsString;
use std::path::PathBuf;

use serde_json::Value;

use crate::api::request::ApiRequest;
use crate::api::transport::Transport;
use crate::args::ParsedArgs;
use crate::cli_error::CliError;
use crate::config::{self, Config};
use crate::credential_store::{self, BoxedStore, StoreDeps};
use crate::ctx::Ctx;
use crate::legacy_jat;
use crate::render;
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

pub fn not_logged_in() -> String {
    "Not logged in. Run: jira auth login --site <name>.atlassian.net --email <email>".to_string()
}

pub struct Connection<'a> {
    pub transport: Transport<'a>,
    pub site: String,
}

/// The transport of the logged in account.
pub fn connect<'a>(ctx: &mut Ctx<'a>) -> Result<Connection<'a>, CliError> {
    let session = session(ctx)?.ok_or_else(not_logged_in)?;
    connect_session(ctx, session)
}

/// Like `connect`, for a caller that had to look at the session first.
pub fn connect_session<'a>(
    ctx: &Ctx<'a>,
    session: Session<'a>,
) -> Result<Connection<'a>, CliError> {
    let token = session.token()?;
    let transport = Transport::new(
        ctx.http,
        &session.config.api_base,
        &session.config.email,
        &token,
    )?;
    Ok(Connection {
        transport,
        site: session.config.site,
    })
}

pub enum Performed {
    DryRun,
    Sent { response: Value, site: String },
}

/// Sends a write, or only shows it under `--dry-run`, which needs no login and no network.
pub fn perform(
    args: &ParsedArgs,
    ctx: &mut Ctx,
    request: &ApiRequest,
) -> Result<Performed, CliError> {
    if args.has("dry-run") {
        render::dry_run(ctx, request);
        return Ok(Performed::DryRun);
    }
    let Connection { transport, site } = connect(ctx)?;
    let response = transport
        .send(request)
        .map_err(|error| CliError::Failed(error.to_string()))?;
    Ok(Performed::Sent { response, site })
}

pub fn fail(ctx: &mut Ctx, message: &str) -> i32 {
    let _ = writeln!(ctx.err, "jira: {message}");
    1
}
