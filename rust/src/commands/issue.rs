use std::collections::BTreeSet;
use std::thread;

use serde_json::{Map, Value, json};

use super::input::{body, json_object, limit, operand, required};
use super::shared::{
    Connection, Performed, connect, connect_session, not_logged_in, perform, session,
};
use crate::api::keys::{IssueRef, check_transition_id, issue_key_or_id};
use crate::api::request::{ApiRequest, Method, encode_uri_component};
use crate::api::site::cloud_id;
use crate::api::transport::Transport;
use crate::args::ParsedArgs;
use crate::cli_error::CliError;
use crate::config::Config;
use crate::ctx::Ctx;
use crate::render::fields::{compact_json, shown_text};
use crate::render::{self, cell};

/// What `issue get` asks for without `--fields`.
const GET_FIELDS: &str = "summary,description,status,issuetype,priority,labels,components,assignee,reporter,created,updated,resolution,project";
/// Where scoped tokens go; the cloud id follows.
const GATEWAY: &str = "https://api.atlassian.com/ex/jira/";
/// What `issue search` asks for without `--fields`.
const SEARCH_FIELDS: &str = "summary,status,issuetype,priority,assignee,created";
/// The columns of a search result, after the key.
const SEARCH_COLUMNS: [&str; 4] = ["issuetype", "status", "assignee", "summary"];
/// Fields that do not print as a `name: value` line.
const OWN_SECTION: [&str; 3] = ["summary", "description", "comment"];
/// Parts of an issue that the text output shows in its own way or has no use for.
const ISSUE_KEYS: [&str; 5] = ["expand", "id", "key", "self", "fields"];

/// The field names of a comma separated list, as typed with or without spaces.
fn field_names(list: &str) -> impl Iterator<Item = &str> {
    list.split(',')
        .map(str::trim)
        .filter(|name| !name.is_empty())
}

fn get_request(args: &ParsedArgs, issue: &str) -> ApiRequest {
    let fields: Vec<&str> = field_names(args.value("fields").unwrap_or(GET_FIELDS)).collect();
    let mut request =
        ApiRequest::get(format!("/rest/api/3/issue/{issue}")).with("fields", fields.join(","));
    for (option, parameter) in [("expand", "expand"), ("properties", "properties")] {
        if let Some(value) = args.value(option) {
            request = request.with(parameter, value);
        }
    }
    for (option, parameter) in [
        ("fields-by-keys", "fieldsByKeys"),
        ("fail-fast", "failFast"),
        ("update-history", "updateHistory"),
    ] {
        if args.has(option) {
            request = request.with(parameter, "true");
        }
    }
    request
}

/// An ARI of another cloud would silently read an unrelated issue with the same id.
fn check_cloud(ctx: &Ctx, config: &Config, ari: &str, wanted: &str) -> Result<(), String> {
    // A gateway login already holds its cloud id; a direct one has to ask the site.
    let cloud = match config.api_base.strip_prefix(GATEWAY) {
        Some(cloud) => cloud.trim_end_matches('/').to_string(),
        None => encode_uri_component(&cloud_id(ctx.http, &config.site, &thread::sleep)?),
    };
    if cloud == encode_uri_component(wanted) {
        return Ok(());
    }
    Err(format!(
        "{ari} belongs to cloud {wanted}, but you are logged in to {} (cloud {cloud})",
        config.site
    ))
}

pub fn get(args: &ParsedArgs, ctx: &mut Ctx) -> Result<i32, CliError> {
    let given = operand(args, 0, "<KEY|ID|ARI>")?;
    let issue = IssueRef::parse(given)?;
    let request = get_request(args, issue.id_or_key());
    let session = session(ctx)?.ok_or_else(not_logged_in)?;
    if let IssueRef::Ari { cloud_id, .. } = &issue {
        check_cloud(ctx, &session.config, given, cloud_id)?;
    }
    let Connection { transport, site } = connect_session(ctx, session)?;
    let found = transport.get_json(&request)?;
    if args.has("json") {
        render::json(ctx, &found, args.has("adf"));
    } else {
        print_issue(args, ctx, &found, issue.id_or_key(), &site);
    }
    Ok(0)
}

/// The field names as they were asked for, then whatever else Jira returned.
fn field_order<'a>(asked: &'a str, fields: &'a Value) -> Vec<&'a str> {
    let returned = fields.as_object();
    let others = returned
        .into_iter()
        .flat_map(|map| map.keys().map(String::as_str));
    let mut names: Vec<&str> = Vec::new();
    for name in field_names(asked).chain(others) {
        if returned.is_some_and(|map| map.contains_key(name)) && !names.contains(&name) {
            names.push(name);
        }
    }
    names
}

fn print_issue(args: &ParsedArgs, ctx: &mut Ctx, found: &Value, issue: &str, site: &str) {
    let adf = args.has("adf");
    let mut notes = BTreeSet::new();
    let fields = &found["fields"];
    let key = found["key"].as_str().unwrap_or(issue);
    let summary = fields["summary"].as_str().unwrap_or_default();
    render::line(ctx, format!("{key} {summary}").trim_end());
    render::line(ctx, &format!("url: https://{site}/browse/{key}"));
    for name in field_order(args.value("fields").unwrap_or(GET_FIELDS), fields) {
        if !OWN_SECTION.contains(&name) {
            let value = shown_text(&fields[name], adf, &mut notes);
            render::line(ctx, &format!("{name}: {}", cell(&value)));
        }
    }
    if !fields["description"].is_null() {
        render::line(ctx, "");
        let description = shown_text(&fields["description"], adf, &mut notes);
        render::text(ctx, &description);
    }
    if fields["comment"].is_object() {
        print_comments(ctx, &fields["comment"], adf, &mut notes);
    }
    for (name, value) in found.as_object().into_iter().flatten() {
        if !ISSUE_KEYS.contains(&name.as_str()) {
            let value = compact_json(value, adf, &mut notes);
            render::line(ctx, &format!("{name}: {value}"));
        }
    }
    render::warn_notes(ctx, &notes);
}

fn print_comments(ctx: &mut Ctx, page: &Value, adf: bool, notes: &mut BTreeSet<String>) {
    let comments = page["comments"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let total = page["total"].as_u64().unwrap_or(comments.len() as u64);
    render::line(ctx, "");
    render::line(ctx, &format!("comments ({}/{total}):", comments.len()));
    for comment in comments {
        let text = |value: &Value| value.as_str().unwrap_or_default().to_string();
        render::line(
            ctx,
            &format!(
                "{} {} {}",
                text(&comment["id"]),
                text(&comment["author"]["displayName"]),
                text(&comment["created"])
            ),
        );
        let body = shown_text(&comment["body"], adf, notes);
        render::text(ctx, &body);
    }
}

fn search_body(args: &ParsedArgs, jql: &str) -> Result<Value, CliError> {
    let fields: Vec<&str> = field_names(args.value("fields").unwrap_or(SEARCH_FIELDS)).collect();
    let mut body = json!({"jql": jql, "fields": fields, "maxResults": limit(args)?});
    if let Some(token) = args.value("page-token") {
        body["nextPageToken"] = token.into();
    }
    Ok(body)
}

/// The columns, then every other field that was asked for as `name=value`.
fn search_cells(args: &ParsedArgs, issue: &Value, notes: &mut BTreeSet<String>) -> Vec<String> {
    let adf = args.has("adf");
    let fields = &issue["fields"];
    let mut cells = vec![issue["key"].as_str().unwrap_or_default().to_string()];
    for name in SEARCH_COLUMNS {
        let value = fields.get(name);
        cells.push(value.map_or_else(String::new, |value| shown_text(value, adf, notes)));
    }
    let Some(asked) = args.value("fields") else {
        return cells;
    };
    for name in field_order(asked, fields) {
        if !SEARCH_COLUMNS.contains(&name) {
            let value = shown_text(&fields[name], adf, notes);
            cells.push(format!("{name}={value}"));
        }
    }
    cells
}

fn print_page(args: &ParsedArgs, ctx: &mut Ctx, page: &Value) {
    let issues = page["issues"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    if issues.is_empty() {
        render::line(ctx, "No issues match.");
    }
    let mut notes = BTreeSet::new();
    for issue in issues {
        let cells = search_cells(args, issue, &mut notes);
        render::row(ctx, &cells);
    }
    if let Some(token) = page["nextPageToken"].as_str()
        && page["isLast"] != true
    {
        render::line(ctx, &format!("more: --page-token {token}"));
    }
    render::warn_notes(ctx, &notes);
}

/// Jira counts the matches in a request of its own.
fn count(transport: &Transport, jql: &str) -> Result<u64, CliError> {
    let request =
        ApiRequest::read_post("/rest/api/3/search/approximate-count", json!({"jql": jql}));
    let answer = transport.get_json(&request)?;
    answer["count"]
        .as_u64()
        .ok_or_else(|| CliError::Failed("Jira returned no count".to_string()))
}

/// `--count` asks for no issues, so nothing that shapes them may come with it.
fn check_count_options(args: &ParsedArgs) -> Result<(), CliError> {
    let shaping = ["with-total", "fields", "limit", "page-token"];
    match shaping.iter().find(|option| args.has(option)) {
        Some(option) if args.has("count") => Err(CliError::Usage(format!(
            "--count cannot be used with --{option}"
        ))),
        _ => Ok(()),
    }
}

pub fn search(args: &ParsedArgs, ctx: &mut Ctx) -> Result<i32, CliError> {
    let jql = operand(args, 0, "<JQL>")?;
    check_count_options(args)?;
    let request = ApiRequest::read_post("/rest/api/3/search/jql", search_body(args, jql)?);
    let transport = connect(ctx)?.transport;
    if args.has("count") {
        let total = count(&transport, jql)?;
        if args.has("json") {
            render::json(ctx, &json!({"count": total}), false);
        } else {
            render::line(ctx, &total.to_string());
        }
        return Ok(0);
    }
    let total = args
        .has("with-total")
        .then(|| count(&transport, jql))
        .transpose()?;
    let mut page = transport.get_json(&request)?;
    if args.has("json") {
        if let Some(total) = total {
            page["total"] = total.into();
        }
        render::json(ctx, &page, args.has("adf"));
    } else {
        if let Some(total) = total {
            render::line(ctx, &format!("total: {total}"));
        }
        print_page(args, ctx, &page);
    }
    Ok(0)
}

/// A flag and `--fields-json` must not both set a field: neither may silently win.
fn set_field(
    fields: &mut Map<String, Value>,
    name: &str,
    option: &str,
    value: Value,
) -> Result<(), CliError> {
    match fields.insert(name.to_string(), value) {
        Some(_) => Err(CliError::Usage(format!(
            "--{option} and --fields-json both set {name}"
        ))),
        None => Ok(()),
    }
}

/// An issue as a request body names it.
fn issue_object(text: &str) -> Result<Value, String> {
    let issue = issue_key_or_id(text)?;
    let by_id = issue.bytes().all(|byte| byte.is_ascii_digit());
    let name = if by_id { "id" } else { "key" };
    Ok(json!({name: issue}))
}

/// The fields of `--fields-json` and of the flags that `create` and `edit` share.
fn issue_fields(args: &ParsedArgs, ctx: &mut Ctx) -> Result<Map<String, Value>, CliError> {
    let mut fields = json_object(args, ctx, "fields-json")?.unwrap_or_default();
    if let Some(summary) = args.value("summary") {
        set_field(&mut fields, "summary", "summary", summary.into())?;
    }
    if let Some(account) = args.value("assignee") {
        let assignee = json!({"accountId": account});
        set_field(&mut fields, "assignee", "assignee", assignee)?;
    }
    if let Some(parent) = args.value("parent") {
        set_field(&mut fields, "parent", "parent", issue_object(parent)?)?;
    }
    if let Some(description) = body(args, ctx)? {
        let option = if args.has("body") {
            "body"
        } else {
            "body-file"
        };
        set_field(&mut fields, "description", option, description)?;
    }
    Ok(fields)
}

pub fn create(args: &ParsedArgs, ctx: &mut Ctx) -> Result<i32, CliError> {
    let project = required(args, "project")?;
    let issue_type = required(args, "type")?;
    required(args, "summary")?;
    let transition = args.value("transition");
    if let Some(id) = transition {
        // There is no key to list the transitions of yet.
        check_transition_id(id, "<KEY>")?;
    }
    let mut fields = issue_fields(args, ctx)?;
    let by_id = project.bytes().all(|byte| byte.is_ascii_digit());
    let name = if by_id { "id" } else { "key" };
    set_field(&mut fields, "project", "project", json!({name: project}))?;
    let issue_type = json!({"name": issue_type});
    set_field(&mut fields, "issuetype", "type", issue_type)?;
    let mut issue = json!({"fields": fields});
    if let Some(id) = transition {
        issue["transition"] = json!({"id": id});
    }
    let request = ApiRequest::write(Method::Post, "/rest/api/3/issue", issue);
    let Performed::Sent { mut response, site } = perform(args, ctx, &request)? else {
        return Ok(0);
    };
    let key = response["key"]
        .as_str()
        .ok_or_else(|| CliError::Failed("Jira returned no key".to_string()))?
        .to_string();
    let url = format!("https://{site}/browse/{key}");
    if args.has("json") {
        response["url"] = url.into();
        render::json(ctx, &response, args.has("adf"));
    } else {
        render::row(ctx, &[key, url]);
    }
    Ok(0)
}

pub fn edit(args: &ParsedArgs, ctx: &mut Ctx) -> Result<i32, CliError> {
    let issue = issue_key_or_id(operand(args, 0, "<KEY>")?)?;
    let fields = issue_fields(args, ctx)?;
    if fields.is_empty() {
        return Err(CliError::Usage("nothing to change".to_string()));
    }
    let path = format!("/rest/api/3/issue/{issue}");
    let mut request = ApiRequest::write(Method::Put, path, json!({"fields": fields}));
    // Jira answers with the changed issue, which saves reading it again.
    if args.has("json") {
        request = request.with("returnIssue", "true");
    }
    let Performed::Sent { response, .. } = perform(args, ctx, &request)? else {
        return Ok(0);
    };
    if args.has("json") {
        render::json(ctx, &response, args.has("adf"));
    } else {
        render::line(ctx, &format!("{issue} updated"));
    }
    Ok(0)
}
