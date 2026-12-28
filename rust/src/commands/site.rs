use std::thread;

use serde_json::json;

use super::shared::{not_logged_in, session};
use crate::api::site::cloud_id;
use crate::args::ParsedArgs;
use crate::cli_error::CliError;
use crate::ctx::Ctx;
use crate::render;

/// The site of the login; asking for its cloud id does not use the token.
pub fn list(args: &ParsedArgs, ctx: &mut Ctx) -> Result<i32, CliError> {
    let config = session(ctx)?.ok_or_else(not_logged_in)?.config;
    let site = config.site;
    let id = cloud_id(ctx.http, &site, &thread::sleep)?;
    if args.has("json") {
        let name = site.trim_end_matches(".atlassian.net");
        let sites = json!([{"id": id, "name": name, "url": format!("https://{site}")}]);
        render::json(ctx, &sites, false);
    } else {
        render::row(ctx, &[site, id]);
    }
    Ok(0)
}
