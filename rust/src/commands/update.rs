use std::path::Path;

use super::shared::fail;
use crate::args::{OptionSpec, ParsedArgs, flag};
use crate::cli_error::CliError;
use crate::ctx::Ctx;
use crate::update::install::{Replace, replace_binary};
use crate::update::version::Version;
use crate::update::{archive, release, target};

pub const USAGE: &str = "jira update [--check] [<version>] [--force]";
const EXIT_UPDATE_AVAILABLE: i32 = 10;

pub const OPTIONS: &[OptionSpec] = &[flag("check"), flag("force")];

pub struct UpdateEnv<'a> {
    pub current: &'a str,
    pub target: &'a str,
    pub exe: &'a Path,
    pub replace: Replace,
}

pub fn update(args: &ParsedArgs, ctx: &mut Ctx) -> Result<i32, CliError> {
    let target =
        target::current().ok_or_else(|| "No prebuilt jira for this OS and CPU".to_string())?;
    let exe = std::env::current_exe()
        .map_err(|error| format!("Cannot locate the jira binary: {error}"))?;
    let exe = exe.canonicalize().unwrap_or(exe);
    let env = UpdateEnv {
        current: env!("CARGO_PKG_VERSION"),
        target,
        exe: &exe,
        replace: Replace::current(),
    };
    Ok(run(args, ctx, &env))
}

pub fn run(args: &ParsedArgs, ctx: &mut Ctx, env: &UpdateEnv) -> i32 {
    match try_run(args, ctx, env) {
        Ok(code) => code,
        Err(message) => fail(ctx, &message),
    }
}

fn say(ctx: &mut Ctx, message: &str) {
    let _ = writeln!(ctx.out, "{message}");
}

fn requested_version(args: &ParsedArgs) -> Result<Option<Version>, String> {
    if args.positionals.len() > 2 {
        return Err(format!("Usage: {USAGE}"));
    }
    args.positionals
        .get(1)
        .map(|text| Version::parse(text))
        .transpose()
}

fn try_run(args: &ParsedArgs, ctx: &mut Ctx, env: &UpdateEnv) -> Result<i32, String> {
    let current = Version::parse(env.current)?;
    let requested = requested_version(args)?;
    if args.has("check") {
        if requested.is_some() {
            return Err("--check does not take a version".to_string());
        }
        return check(ctx, current);
    }
    let desired = match requested {
        Some(version) => version,
        None => release::latest_version(ctx.http)?,
    };
    if desired == current {
        say(ctx, &format!("already up to date ({current})"));
        return Ok(0);
    }
    if requested.is_none() && desired < current {
        say(
            ctx,
            &format!("jira {current} is newer than the latest release {desired}; nothing to do"),
        );
        return Ok(0);
    }
    if desired < current {
        if !args.has("force") {
            return Err(format!(
                "Refusing to downgrade {current} → {desired}; pass --force to install it"
            ));
        }
        say(ctx, &format!("downgrading {current} → {desired}"));
    }
    install(ctx, env, desired)?;
    say(ctx, &format!("updated {current} → {desired}"));
    Ok(0)
}

fn check(ctx: &mut Ctx, current: Version) -> Result<i32, String> {
    let latest = release::latest_version(ctx.http)?;
    say(ctx, &format!("installed: {current}"));
    say(ctx, &format!("latest: {latest}"));
    Ok(if latest > current {
        EXIT_UPDATE_AVAILABLE
    } else {
        0
    })
}

fn install(ctx: &mut Ctx, env: &UpdateEnv, version: Version) -> Result<(), String> {
    let tag = version.to_string();
    let asset = target::asset_name(env.target);
    let sums = release::download_sums(ctx.http, &tag)?;
    let data = release::download(ctx.http, &release::asset_url(&tag, &asset))?;
    archive::verify_sha256(&data, &sums, &asset)?;
    let binary = archive::extract_single(&data, &asset, target::binary_name(env.target))?;
    replace_binary(env.exe, &binary, env.replace)
}
