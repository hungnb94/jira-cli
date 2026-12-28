use serde_json::Value;

use super::input::{limit, start_at};
use super::shared::connect;
use crate::api::request::ApiRequest;
use crate::args::ParsedArgs;
use crate::cli_error::CliError;
use crate::ctx::Ctx;
use crate::render;

const ACTIONS: [&str; 4] = ["view", "browse", "edit", "create"];

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_string()
}

fn array(value: &Value) -> &[Value] {
    value.as_array().map(Vec::as_slice).unwrap_or_default()
}

/// `<id>:<name>` of each item, for one column.
fn id_names(items: &Value) -> String {
    let pairs: Vec<String> = array(items)
        .iter()
        .map(|item| {
            let name = item["name"].as_str().or_else(|| item["value"].as_str());
            format!("{}:{}", text(&item["id"]), name.unwrap_or_default())
        })
        .collect();
    pairs.join(", ")
}

/// Says where the next page starts when Jira has more than the `count` items after `start`.
fn print_more(ctx: &mut Ctx, page: &Value, start: u64, count: usize) {
    let next = start + count as u64;
    let more = page["isLast"] == false || page["total"].as_u64().is_some_and(|total| total > next);
    if count > 0 && more {
        render::line(ctx, &format!("more: --start-at {next}"));
    }
}

pub fn list(args: &ParsedArgs, ctx: &mut Ctx) -> Result<i32, CliError> {
    let action = args.value("action");
    if action.is_some_and(|action| !ACTIONS.contains(&action)) {
        return Err(CliError::Usage(
            "--action must be view, browse, edit or create".to_string(),
        ));
    }
    let limit = limit(args)?;
    let start = start_at(args)?;
    let mut request = ApiRequest::get("/rest/api/3/project/search");
    if let Some(search) = args.value("search") {
        request = request.with("query", search);
    }
    if let Some(action) = action {
        request = request.with("action", action);
    }
    request = request
        .with("startAt", start.to_string())
        .with("maxResults", limit.to_string());
    if args.has("issue-types") {
        request = request.with("expand", "issueTypes");
    }
    let page = connect(ctx)?.transport.get_json(&request)?;
    if args.has("json") {
        render::json(ctx, &page, false);
        return Ok(0);
    }
    let projects = array(&page["values"]);
    if projects.is_empty() {
        render::line(ctx, "No projects match.");
    }
    for project in projects {
        let mut cells = vec![
            text(&project["key"]),
            text(&project["id"]),
            text(&project["name"]),
        ];
        if args.has("issue-types") {
            cells.push(id_names(&project["issueTypes"]));
        }
        render::row(ctx, &cells);
    }
    print_more(ctx, &page, start, projects.len());
    Ok(0)
}
