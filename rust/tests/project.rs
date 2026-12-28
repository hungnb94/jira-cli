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
