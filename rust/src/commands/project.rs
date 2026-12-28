use serde_json::Value;

use super::input::{limit, operand, start_at};
use super::shared::connect;
use crate::api::request::{ApiRequest, encode_uri_component};
use crate::args::ParsedArgs;
use crate::cli_error::CliError;
use crate::ctx::Ctx;
use crate::render::{self, array_of, string_of};

const ACTIONS: [&str; 4] = ["view", "browse", "edit", "create"];

/// `<id>:<name>` of each item, for one column.
fn id_names(items: &Value) -> String {
    let pairs: Vec<String> = array_of(items)
        .iter()
        .map(|item| {
            let name = item["name"].as_str().or_else(|| item["value"].as_str());
            format!("{}:{}", string_of(&item["id"]), name.unwrap_or_default())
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
    let projects = array_of(&page["values"]);
    if projects.is_empty() {
        render::line(ctx, "No projects match.");
    }
    for project in projects {
        let mut cells = vec![
            string_of(&project["key"]),
            string_of(&project["id"]),
            string_of(&project["name"]),
        ];
        if args.has("issue-types") {
            cells.push(id_names(&project["issueTypes"]));
        }
        render::row(ctx, &cells);
    }
    print_more(ctx, &page, start, projects.len());
    Ok(0)
}

/// The list of a createmeta page is named after its content, or after the generic page shapes.
fn list_name<'a>(page: &Value, name: &'a str) -> &'a str {
    [name, "values", "results"]
        .into_iter()
        .find(|name| page[*name].is_array())
        .unwrap_or(name)
}

/// The create metadata of a project, one page of it.
fn createmeta(args: &ParsedArgs, ctx: &mut Ctx, path: String) -> Result<(Value, u64), CliError> {
    let limit = limit(args)?;
    let start = start_at(args)?;
    let request = ApiRequest::get(path)
        .with("startAt", start.to_string())
        .with("maxResults", limit.to_string());
    let page = connect(ctx)?.transport.get_json(&request)?;
    Ok((page, start))
}

fn issue_types_path(project: &str) -> String {
    format!(
        "/rest/api/3/issue/createmeta/{}/issuetypes",
        encode_uri_component(project)
    )
}

pub fn types(args: &ParsedArgs, ctx: &mut Ctx) -> Result<i32, CliError> {
    let project = operand(args, 0, "<PROJECT>")?;
    let (page, start) = createmeta(args, ctx, issue_types_path(project))?;
    if args.has("json") {
        render::json(ctx, &page, false);
        return Ok(0);
    }
    let types = array_of(&page[list_name(&page, "issueTypes")]);
    if types.is_empty() {
        render::line(ctx, &format!("{project} has no issue types."));
    }
    for issue_type in types {
        let mut cells = vec![string_of(&issue_type["id"]), string_of(&issue_type["name"])];
        if issue_type["subtask"] == true {
            cells.push("subtask".to_string());
        }
        render::row(ctx, &cells);
    }
    print_more(ctx, &page, start, types.len());
    Ok(0)
}

fn field_cells(field: &Value) -> Vec<String> {
    let id = field["fieldId"].as_str().or_else(|| field["key"].as_str());
    let required = if field["required"] == true {
        "required"
    } else {
        "optional"
    };
    let mut cells = vec![
        id.unwrap_or_default().to_string(),
        string_of(&field["name"]),
        required.to_string(),
        string_of(&field["schema"]["type"]),
    ];
    if !array_of(&field["allowedValues"]).is_empty() {
        cells.push(id_names(&field["allowedValues"]));
    }
    cells
}

/// Only the required fields unless `--all`; Jira cannot filter them, so it happens here.
pub fn fields(args: &ParsedArgs, ctx: &mut Ctx) -> Result<i32, CliError> {
    let project = operand(args, 0, "<PROJECT>")?;
    let type_id = operand(args, 1, "<TYPE_ID>")?;
    let path = format!(
        "{}/{}",
        issue_types_path(project),
        encode_uri_component(type_id)
    );
    let (mut page, start) = createmeta(args, ctx, path)?;
    let name = list_name(&page, "fields");
    let mut fields = array_of(&page[name]).to_vec();
    // The next page starts after what Jira returned, not after what is shown.
    let returned = fields.len();
    if !args.has("all") {
        fields.retain(|field| field["required"] == true);
    }
    if args.has("json") {
        if page[name].is_array() {
            page[name] = Value::Array(fields);
        }
        render::json(ctx, &page, false);
        return Ok(0);
    }
    if fields.is_empty() {
        render::line(ctx, "No fields match.");
    }
    for field in &fields {
        render::row(ctx, &field_cells(field));
    }
    print_more(ctx, &page, start, returned);
    Ok(0)
}
