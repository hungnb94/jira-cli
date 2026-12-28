use serde_json::Value;

use super::input::{limit, operand, start_at};
use super::shared::connect;
use crate::api::request::ApiRequest;
use crate::args::ParsedArgs;
use crate::cli_error::CliError;
use crate::ctx::Ctx;
use crate::render;

fn user_cells(user: &Value) -> Vec<String> {
    let mut cells: Vec<String> = ["accountId", "displayName", "emailAddress"]
        .iter()
        .map(|name| user[*name].as_str().unwrap_or_default().to_string())
        .collect();
    if user["active"] == false {
        cells.push("inactive".to_string());
    }
    cells
}

pub fn me(args: &ParsedArgs, ctx: &mut Ctx) -> Result<i32, CliError> {
    let request = ApiRequest::get("/rest/api/3/myself");
    let user = connect(ctx)?.transport.get_json(&request)?;
    if args.has("json") {
        render::json(ctx, &user, false);
    } else {
        render::row(ctx, &user_cells(&user));
    }
    Ok(0)
}

pub fn search(args: &ParsedArgs, ctx: &mut Ctx) -> Result<i32, CliError> {
    let query = operand(args, 0, "<text>")?;
    let limit = limit(args)?;
    let start = start_at(args)?;
    let request = ApiRequest::get("/rest/api/3/user/search")
        .with("query", query)
        .with("maxResults", limit.to_string())
        .with("startAt", start.to_string());
    let found = connect(ctx)?.transport.get_json(&request)?;
    if args.has("json") {
        render::json(ctx, &found, false);
        return Ok(0);
    }
    let users = found.as_array().map(Vec::as_slice).unwrap_or_default();
    if users.is_empty() {
        render::line(ctx, "No users match.");
    }
    for user in users {
        render::row(ctx, &user_cells(user));
    }
    // Jira gives no total here; a full page is the only sign of more.
    if users.len() == limit as usize {
        render::line(
            ctx,
            &format!("more: --start-at {}", start + users.len() as u64),
        );
    }
    Ok(0)
}
