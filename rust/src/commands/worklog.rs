use serde_json::{Map, Value};

use super::comment::send_entry;
use super::input::{body, operand, required, started, visibility};
use crate::api::keys::issue_key_or_id;
use crate::api::request::{ApiRequest, Method, encode_uri_component};
use crate::args::ParsedArgs;
use crate::cli_error::CliError;
use crate::ctx::Ctx;

/// The parts of a worklog that the flags name.
fn entry(args: &ParsedArgs, ctx: &mut Ctx) -> Result<Map<String, Value>, CliError> {
    let mut worklog = Map::new();
    if let Some(time) = args.value("time") {
        worklog.insert("timeSpent".to_string(), time.into());
    }
    if let Some(text) = args.value("started") {
        worklog.insert("started".to_string(), started(text)?.into());
    }
    if let Some(visibility) = visibility(args)? {
        worklog.insert("visibility".to_string(), visibility);
    }
    if let Some(comment) = body(args, ctx)? {
        worklog.insert("comment".to_string(), comment);
    }
    Ok(worklog)
}

pub fn add(args: &ParsedArgs, ctx: &mut Ctx) -> Result<i32, CliError> {
    let issue = issue_key_or_id(operand(args, 0, "<KEY>")?)?;
    required(args, "time")?;
    let worklog = Value::Object(entry(args, ctx)?);
    let path = format!("/rest/api/3/issue/{issue}/worklog");
    let request = ApiRequest::write(Method::Post, path, worklog);
    send_entry(args, ctx, &request, &issue, "worklog")
}

pub fn edit(args: &ParsedArgs, ctx: &mut Ctx) -> Result<i32, CliError> {
    let issue = issue_key_or_id(operand(args, 0, "<KEY>")?)?;
    let id = encode_uri_component(operand(args, 1, "<ID>")?);
    let worklog = entry(args, ctx)?;
    if worklog.is_empty() {
        return Err(CliError::Usage("nothing to change".to_string()));
    }
    let path = format!("/rest/api/3/issue/{issue}/worklog/{id}");
    let request = ApiRequest::write(Method::Put, path, Value::Object(worklog));
    send_entry(args, ctx, &request, &issue, "worklog")
}
