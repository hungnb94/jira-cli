use serde_json::Value;

use super::input::operand;
use super::shared::connect;
use crate::api::keys::issue_key_or_id;
use crate::api::request::ApiRequest;
use crate::args::ParsedArgs;
use crate::cli_error::CliError;
use crate::ctx::Ctx;
use crate::render::{self, array_of, string_of};

pub fn types(args: &ParsedArgs, ctx: &mut Ctx) -> Result<i32, CliError> {
    let request = ApiRequest::get("/rest/api/3/issueLinkType");
    let found = connect(ctx)?.transport.get_json(&request)?;
    if args.has("json") {
        render::json(ctx, &found, false);
        return Ok(0);
    }
    let types = array_of(&found["issueLinkTypes"]);
    if types.is_empty() {
        render::line(ctx, "No link types.");
    }
    for link_type in types {
        let cells = ["id", "name", "inward", "outward"].map(|name| string_of(&link_type[name]));
        render::row(ctx, &cells);
    }
    Ok(0)
}

pub fn remote(args: &ParsedArgs, ctx: &mut Ctx) -> Result<i32, CliError> {
    let issue = issue_key_or_id(operand(args, 0, "<KEY>")?)?;
    let mut request = ApiRequest::get(format!("/rest/api/3/issue/{issue}/remotelink"));
    if let Some(global_id) = args.value("global-id") {
        request = request.with("globalId", global_id);
    }
    let mut found = connect(ctx)?.transport.get_json(&request)?;
    // Asked for one global id, Jira answers with the link itself.
    if found.is_object() {
        found = Value::Array(vec![found]);
    }
    if args.has("json") {
        render::json(ctx, &found, args.has("adf"));
        return Ok(0);
    }
    let links = array_of(&found);
    if links.is_empty() {
        render::line(ctx, &format!("{issue} has no remote links."));
    }
    for link in links {
        let id = link["id"].as_u64().map(|id| id.to_string());
        render::row(
            ctx,
            &[
                id.unwrap_or_default(),
                string_of(&link["globalId"]),
                string_of(&link["object"]["title"]),
                string_of(&link["object"]["url"]),
            ],
        );
    }
    Ok(0)
}
