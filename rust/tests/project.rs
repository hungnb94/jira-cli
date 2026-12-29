mod common;

use common::{API, run};

const PAGE: &str = r#"{"isLast":true,"total":1,"values":[{"key":"PROJ","id":"10000","name":"Apollo","issueTypes":[{"id":"1","name":"Bug"},{"id":"2","name":"Task"}]}]}"#;

#[test]
fn project_list_shows_key_id_and_name() {
    let result = run(&["project", "list"], &[(200, PAGE)]);
    assert_eq!(
        (result.code, result.out.as_str(), result.err.as_str()),
        (0, "PROJ\t10000\tApollo\n", "")
    );
    assert_eq!(
        result.requests(),
        [format!(
            "GET {API}/rest/api/3/project/search?startAt=0&maxResults=50"
        )]
    );
}

#[test]
fn project_list_sends_every_filter_and_shows_issue_types() {
    let argv = [
        "project",
        "list",
        "--search",
        "apo llo",
        "--action",
        "create",
        "--start-at",
        "5",
        "--limit",
        "10",
        "--issue-types",
    ];
    let result = run(&argv, &[(200, PAGE)]);
    assert_eq!(result.out, "PROJ\t10000\tApollo\t1:Bug, 2:Task\n");
    assert_eq!(
        result.requests(),
        [format!(
            "GET {API}/rest/api/3/project/search?query=apo%20llo&action=create&startAt=5&maxResults=10&expand=issueTypes"
        )]
    );
}

#[test]
fn project_list_says_where_the_next_page_starts() {
    let page = r#"{"isLast":false,"values":[{"key":"A","id":"1","name":"a"}]}"#;
    let result = run(&["project", "list", "--limit", "1"], &[(200, page)]);
    assert_eq!(result.out, "A\t1\ta\nmore: --start-at 1\n");
}

#[test]
fn no_projects_is_one_line_or_an_empty_list() {
    let page = r#"{"isLast":true,"total":0,"values":[]}"#;
    let result = run(&["project", "list"], &[(200, page)]);
    assert_eq!(
        (result.code, result.out.as_str()),
        (0, "No projects match.\n")
    );
    let result = run(&["project", "list", "--json"], &[(200, page)]);
    assert_eq!(result.json()["values"], serde_json::json!([]));
}

#[test]
fn an_unknown_action_is_a_syntax_error() {
    let result = run(&["project", "list", "--action", "delete"], &[]);
    assert_eq!(result.code, 2);
    assert!(result.sent.is_empty());
}

const FIELDS: &str = r#"{"startAt":0,"maxResults":50,"total":2,"fields":[
    {"fieldId":"summary","name":"Summary","required":true,"schema":{"type":"string"}},
    {"fieldId":"priority","name":"Priority","required":false,"schema":{"type":"priority"},
     "allowedValues":[{"id":"1","name":"High"},{"id":"2","value":"Low"}]}]}"#;

#[test]
fn project_types_lists_the_issue_types() {
    let page = r#"{"total":2,"issueTypes":[{"id":"1","name":"Bug","subtask":false},{"id":"5","name":"Sub","subtask":true}]}"#;
    let result = run(&["project", "types", "PROJ"], &[(200, page)]);
    assert_eq!(result.out, "1\tBug\n5\tSub\tsubtask\n");
    assert_eq!(
        result.requests(),
        [format!(
            "GET {API}/rest/api/3/issue/createmeta/PROJ/issuetypes?startAt=0&maxResults=50"
        )]
    );
}

#[test]
fn project_types_reads_the_generic_page_shape() {
    let result = run(
        &["project", "types", "PROJ"],
        &[(200, r#"{"total":1,"values":[{"id":"1","name":"Bug"}]}"#)],
    );
    assert_eq!(result.out, "1\tBug\n");
    let result = run(
        &["project", "types", "PROJ"],
        &[(200, r#"{"total":0,"issueTypes":[]}"#)],
    );
    assert_eq!(result.out, "PROJ has no issue types.\n");
}

#[test]
fn project_fields_shows_only_the_required_ones_by_default() {
    let result = run(&["project", "fields", "PROJ", "1"], &[(200, FIELDS)]);
    assert_eq!(result.out, "summary\tSummary\trequired\tstring\n");
    assert_eq!(
        result.requests(),
        [format!(
            "GET {API}/rest/api/3/issue/createmeta/PROJ/issuetypes/1?startAt=0&maxResults=50"
        )]
    );
}

#[test]
fn project_fields_all_adds_the_optional_ones_with_their_values() {
    let result = run(
        &["project", "fields", "PROJ", "1", "--all"],
        &[(200, FIELDS)],
    );
    assert_eq!(
        result.out,
        "summary\tSummary\trequired\tstring\npriority\tPriority\toptional\tpriority\t1:High, 2:Low\n"
    );
}

#[test]
fn project_fields_json_holds_the_filtered_list() {
    let result = run(
        &["project", "fields", "PROJ", "1", "--json"],
        &[(200, FIELDS)],
    );
    assert_eq!(result.json()["fields"].as_array().unwrap().len(), 1);
    let none = r#"{"total":1,"fields":[{"fieldId":"a","required":false}]}"#;
    let result = run(&["project", "fields", "PROJ", "1"], &[(200, none)]);
    assert_eq!(result.out, "No fields match.\n");
}
