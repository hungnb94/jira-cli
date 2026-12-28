use serde_json::{Value, json};

use super::input::{body, operand, required};
use super::shared::{Performed, connect, perform};
use crate::api::keys::{check_issue_key, issue_key_or_id};
use crate::api::request::{ApiRequest, Method};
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

fn link_end(args: &ParsedArgs, option: &str) -> Result<String, CliError> {
    let key = required(args, option)?.to_uppercase();
    check_issue_key(&key)?;
    Ok(key)
}

/// The inward issue is the blocker: "A is blocked by B" has inward B and outward A.
pub fn add(args: &ParsedArgs, ctx: &mut Ctx) -> Result<i32, CliError> {
    let link_type = required(args, "type")?;
    let inward = link_end(args, "inward")?;
    let outward = link_end(args, "outward")?;
    let mut link = json!({
        "type": {"name": link_type},
        "inwardIssue": {"key": inward},
        "outwardIssue": {"key": outward},
    });
    if let Some(comment) = body(args, ctx)? {
        link["comment"] = json!({"body": comment});
    }
    let request = ApiRequest::write(Method::Post, "/rest/api/3/issueLink", link);
    if let Performed::DryRun = perform(args, ctx, &request)? {
        return Ok(0);
    }
    if args.has("json") {
        let done = json!({"type": link_type, "inward": inward, "outward": outward});
        render::json(ctx, &done, false);
    } else {
        render::line(ctx, &format!("linked {inward} and {outward} ({link_type})"));
    }
    Ok(0)
}
