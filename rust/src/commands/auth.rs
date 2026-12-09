use std::ffi::OsString;
use std::path::PathBuf;

use crate::args::ParsedArgs;
use crate::config::{self, Config};
use crate::credential_store::{self, BoxedStore, StoreDeps};
use crate::ctx::Ctx;

struct Session<'a> {
    config: Config,
    store: BoxedStore<'a>,
}

fn os_env<'a>(ctx: &'a Ctx) -> impl Fn(&str) -> Option<OsString> + 'a {
    move |name| (ctx.env)(name).map(OsString::from)
}

fn store_deps<'a>(ctx: &Ctx<'a>) -> StoreDeps<'a> {
    let home = config::home_dir(os_env(ctx)).unwrap_or_default();
    StoreDeps {
        runner: ctx.runner,
        dir: config::config_dir(os_env(ctx), &home),
        system_root: (ctx.env)("SystemRoot"),
    }
}

fn config_path(ctx: &Ctx) -> PathBuf {
    let home = config::home_dir(os_env(ctx)).unwrap_or_default();
    config::config_path(os_env(ctx), &home)
}

/// `Ok(None)` means not logged in.
fn session<'a>(ctx: &Ctx<'a>) -> Result<Option<Session<'a>>, String> {
    let Some(config) = config::load_config(&config_path(ctx)).map_err(|error| error.to_string())?
    else {
        return Ok(None);
    };
    let store = credential_store::configured_store(&config, &store_deps(ctx))?;
    Ok(Some(Session { config, store }))
}

fn fail(ctx: &mut Ctx, message: &str) -> i32 {
    let _ = writeln!(ctx.err, "jat: {message}");
    1
}

pub fn status(_args: &ParsedArgs, ctx: &mut Ctx) -> i32 {
    let Session { config, store } = match session(ctx) {
        Ok(Some(session)) => session,
        Ok(None) => {
            let _ = writeln!(ctx.out, "Not logged in.");
            return 1;
        }
        Err(message) => return fail(ctx, &message),
    };
    let stored = match store.has(&config.email) {
        Ok(stored) => stored,
        Err(error) => return fail(ctx, &error.to_string()),
    };
    let _ = writeln!(
        ctx.out,
        "{}",
        render_status(&config, &store.label(), stored)
    );
    if stored { 0 } else { 1 }
}

pub fn render_status(config: &Config, label: &str, stored: bool) -> String {
    let yes_no = |flag: bool| if flag { "yes" } else { "no" };
    let mut lines = vec![
        format!("site: {}", config.site),
        format!("email: {}", config.email),
        format!("api: {}", config.api_base),
        format!("token store: {label}"),
    ];
    if let Some(silent_read) = config.silent_read {
        lines.push(format!("silent read: {}", yes_no(silent_read)));
    }
    lines.push(format!("token stored: {}", yes_no(stored)));
    lines.join("\n")
}

pub fn logout(_args: &ParsedArgs, ctx: &mut Ctx) -> i32 {
    let Session { config, store } = match session(ctx) {
        Ok(Some(session)) => session,
        Ok(None) => {
            let _ = writeln!(ctx.out, "Not logged in.");
            return 0;
        }
        Err(message) => return fail(ctx, &message),
    };
    match store.delete(&config.email) {
        Ok(true) => {
            let _ = writeln!(ctx.out, "Token removed from {}.", store.label());
        }
        Ok(false) => {
            let _ = writeln!(ctx.out, "No token was stored.");
        }
        Err(error) => return fail(ctx, &error.to_string()),
    }
    0
}
