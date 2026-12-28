use serde_json::json;

use super::input::{body, operand, visibility};
use super::shared::{Performed, perform};
use crate::api::keys::issue_key_or_id;
use crate::api::request::{ApiRequest, Method, encode_uri_component};
use crate::args::ParsedArgs;
use crate::cli_error::CliError;
use crate::ctx::Ctx;
use crate::render::{self, string_of};

/// Sends a comment or a worklog and says which one Jira added or updated.
pub fn send_entry(
    args: &ParsedArgs,
    ctx: &mut Ctx,
    request: &ApiRequest,
    issue: &str,
    noun: &str,
) -> Result<i32, CliError> {
    let Performed::Sent { response, .. } = perform(args, ctx, request)? else {
        return Ok(0);
    };
    if args.has("json") {
        render::json(ctx, &response, args.has("adf"));
    } else {
        let id = string_of(&response["id"]);
        let done = if request.method == Method::Put {
            "updated"
        } else {
            "added"
        };
        render::line(ctx, &format!("{issue} {noun} {id} {done}"));
    }
    Ok(0)
}

/// Adds a comment to `issue`, or replaces the one with `id`.
fn write(args: &ParsedArgs, ctx: &mut Ctx, issue: &str, id: Option<&str>) -> Result<i32, CliError> {
    let visibility = visibility(args)?;
    let text = body(args, ctx)?
        .ok_or_else(|| CliError::Usage("Missing --body or --body-file".to_string()))?;
    let mut comment = json!({"body": text});
    if let Some(visibility) = visibility {
        comment["visibility"] = visibility;
    }
    let path = format!("/rest/api/3/issue/{issue}/comment");
    let request = match id {
        Some(id) => {
            let path = format!("{path}/{}", encode_uri_component(id));
            ApiRequest::write(Method::Put, path, comment)
        }
        None => ApiRequest::write(Method::Post, path, comment),
    };
    send_entry(args, ctx, &request, issue, "comment")
}

pub fn add(args: &ParsedArgs, ctx: &mut Ctx) -> Result<i32, CliError> {
    let issue = issue_key_or_id(operand(args, 0, "<KEY>")?)?;
    write(args, ctx, &issue, None)
}

pub fn edit(args: &ParsedArgs, ctx: &mut Ctx) -> Result<i32, CliError> {
    let issue = issue_key_or_id(operand(args, 0, "<KEY>")?)?;
    let id = operand(args, 1, "<ID>")?;
    write(args, ctx, &issue, Some(id))
}
