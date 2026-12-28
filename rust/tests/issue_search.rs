mod common;

use common::{API, run};
use serde_json::json;

const JQL: &str = "project = PROJ";
const PAGE: &str = r#"{"isLast":true,"issues":[{"key":"PROJ-1","fields":{"summary":"Login fails","status":{"name":"Open"},"issuetype":{"name":"Bug"},"priority":{"name":"High"},"assignee":null,"created":"2026-12-01"}}]}"#;

fn search_url() -> String {
    format!("POST {API}/rest/api/3/search/jql")
}

#[test]
fn search_sends_the_defaults_and_prints_one_row_per_issue() {
    let result = run(&["issue", "search", JQL], &[(200, PAGE)]);
    assert_eq!(
        (result.code, result.out.as_str(), result.err.as_str()),
        (0, "PROJ-1\tBug\tOpen\tnone\tLogin fails\n", "")
    );
    assert_eq!(result.requests(), [search_url()]);
    assert_eq!(
        result.sent[0].body,
        Some(json!({
            "jql": JQL,
            "fields": ["summary", "status", "issuetype", "priority", "assignee", "created"],
            "maxResults": 50,
        }))
    );
}

#[test]
fn asked_fields_follow_the_columns_and_the_next_page_is_named() {
    let page = r#"{"isLast":false,"nextPageToken":"t2","issues":[{"key":"PROJ-1","fields":{"summary":"a","priority":{"name":"High"}}}]}"#;
    let argv = [
        "issue",
        "search",
        JQL,
        "--fields",
        "summary,priority",
        "--limit",
        "1",
        "--page-token",
        "t1",
    ];
    let result = run(&argv, &[(200, page)]);
    assert_eq!(
        result.out,
        "PROJ-1\t\t\t\ta\tpriority=High\nmore: --page-token t2\n"
    );
    assert_eq!(
        result.sent[0].body,
        Some(json!({
            "jql": JQL,
            "fields": ["summary", "priority"],
            "maxResults": 1,
            "nextPageToken": "t1",
        }))
    );
}

#[test]
fn no_issues_is_one_line_or_an_empty_list() {
    let page = r#"{"isLast":true,"issues":[]}"#;
    let result = run(&["issue", "search", JQL], &[(200, page)]);
    assert_eq!(
        (result.code, result.out.as_str()),
        (0, "No issues match.\n")
    );
    let result = run(&["issue", "search", JQL, "--json"], &[(200, page)]);
    assert_eq!(result.json()["issues"], json!([]));
}

#[test]
fn a_wrong_command_line_sends_nothing() {
    for argv in [
        &["issue", "search"][..],
        &["issue", "search", JQL, "--limit", "0"],
        &["issue", "search", JQL, "extra"],
    ] {
        let result = run(argv, &[]);
        assert_eq!(result.code, 2, "{argv:?}");
        assert!(result.sent.is_empty());
    }
}

#[test]
fn a_bad_query_shows_what_jira_says() {
    let result = run(
        &["issue", "search", "nope ="],
        &[(400, r#"{"errorMessages":["Error in the JQL Query"]}"#)],
    );
    assert_eq!(
        (result.code, result.err),
        (
            1,
            format!("jira: POST {API}/rest/api/3/search/jql -> HTTP 400: Error in the JQL Query\n")
        )
    );
}

fn count_url() -> String {
    format!("POST {API}/rest/api/3/search/approximate-count")
}

#[test]
fn count_sends_only_the_count_request() {
    let result = run(
        &["issue", "search", JQL, "--count"],
        &[(200, r#"{"count":12}"#)],
    );
    assert_eq!((result.code, result.out.as_str()), (0, "12\n"));
    assert_eq!(result.requests(), [count_url()]);
    assert_eq!(result.sent[0].body, Some(json!({"jql": JQL})));
    let result = run(
        &["issue", "search", JQL, "--count", "--json"],
        &[(200, r#"{"count":0}"#)],
    );
    assert_eq!(result.json(), json!({"count": 0}));
}

#[test]
fn with_total_counts_and_then_searches() {
    let replies = [(200, r#"{"count":12}"#), (200, PAGE)];
    let result = run(&["issue", "search", JQL, "--with-total"], &replies);
    assert_eq!(
        result.out,
        "total: 12\nPROJ-1\tBug\tOpen\tnone\tLogin fails\n"
    );
    assert_eq!(result.requests(), [count_url(), search_url()]);
    let result = run(
        &["issue", "search", JQL, "--with-total", "--json"],
        &replies,
    );
    assert_eq!(result.json()["total"], 12);
    assert_eq!(result.json()["issues"][0]["key"], "PROJ-1");
}

#[test]
fn count_goes_with_no_option_that_shapes_the_issues() {
    for extra in [
        &["--with-total"][..],
        &["--fields", "summary"],
        &["--limit", "5"],
        &["--page-token", "t"],
    ] {
        let mut argv = vec!["issue", "search", JQL, "--count"];
        argv.extend(extra);
        let result = run(&argv, &[]);
        assert_eq!(result.code, 2, "{extra:?}");
        assert!(result.sent.is_empty());
    }
}

#[test]
fn spaces_and_empty_names_in_fields_are_dropped() {
    let argv = ["issue", "search", JQL, "--fields", "summary, status,,"];
    let result = run(&argv, &[(200, PAGE)]);
    assert_eq!(
        result.sent[0].body.as_ref().unwrap()["fields"],
        json!(["summary", "status"])
    );
}
