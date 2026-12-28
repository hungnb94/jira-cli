mod common;

use common::{API, SITE, run, run_logged_out};
use serde_json::json;

const CREATED: &str = r#"{"id":"10001","key":"PROJ-7","self":"x"}"#;
const CREATE: [&str; 8] = [
    "issue",
    "create",
    "--project",
    "PROJ",
    "--type",
    "Bug",
    "--summary",
    "Crash",
];

#[test]
fn issue_create_prints_the_key_and_url() {
    let result = run(&CREATE, &[(201, CREATED)]);
    assert_eq!(
        (result.code, result.out, result.err.as_str()),
        (0, format!("PROJ-7\thttps://{SITE}/browse/PROJ-7\n"), "")
    );
    assert_eq!(
        result.sent[0].body,
        Some(json!({"fields": {
            "project": {"key": "PROJ"},
            "issuetype": {"name": "Bug"},
            "summary": "Crash",
        }}))
    );
}

#[test]
fn issue_create_sends_every_flag() {
    let argv = [
        "issue",
        "create",
        "--project",
        "10000",
        "--type",
        "Bug",
        "--summary",
        "Crash",
        "--body",
        "steps",
        "--assignee",
        "abc",
        "--parent",
        "proj-1",
        "--transition",
        "31",
        "--json",
    ];
    let result = run(&argv, &[(201, CREATED)]);
    assert_eq!(result.requests(), [format!("POST {API}/rest/api/3/issue")]);
    let body = result.sent[0].body.as_ref().unwrap();
    assert_eq!(body["transition"], json!({"id": "31"}));
    assert_eq!(body["fields"]["project"], json!({"id": "10000"}));
    assert_eq!(body["fields"]["assignee"], json!({"accountId": "abc"}));
    assert_eq!(body["fields"]["parent"], json!({"key": "PROJ-1"}));
    assert_eq!(body["fields"]["description"]["type"], "doc");
    assert_eq!(
        result.json()["url"],
        format!("https://{SITE}/browse/PROJ-7")
    );
}

#[test]
fn a_flag_and_fields_json_cannot_set_the_same_field() {
    let file = std::env::temp_dir().join(format!("jira-create-{}.json", std::process::id()));
    std::fs::write(&file, r#"{"summary":"other"}"#).unwrap();
    let path = file.to_str().unwrap();
    let argv = [&CREATE[..], &["--fields-json", path]].concat();
    let result = run(&argv, &[]);
    let _ = std::fs::remove_file(&file);
    assert_eq!(result.code, 2);
    assert!(
        result
            .err
            .starts_with("jira: --summary and --fields-json both set summary\n"),
        "{}",
        result.err
    );
    assert!(result.sent.is_empty());
}

#[test]
fn issue_create_needs_project_type_and_summary() {
    let result = run(&["issue", "create", "--project", "PROJ"], &[]);
    assert_eq!(result.code, 2);
    assert!(result.sent.is_empty());
}

#[test]
fn issue_create_refuses_a_transition_name() {
    let argv = [&CREATE[..], &["--transition", "Done"]].concat();
    let result = run(&argv, &[]);
    assert_eq!(
        (result.code, result.err.as_str()),
        (
            1,
            "jira: transition must be an ID; run: jira transition list <KEY>\n"
        )
    );
}

#[test]
fn issue_create_dry_run_needs_no_login() {
    let argv = [&CREATE[..], &["--dry-run"]].concat();
    let result = run_logged_out(&argv);
    assert_eq!(result.code, 0);
    assert!(
        result.out.starts_with("POST /rest/api/3/issue\n{"),
        "{}",
        result.out
    );
    assert!(result.sent.is_empty());
}

#[test]
fn issue_edit_sends_the_changed_fields() {
    let argv = ["issue", "edit", "proj-1", "--summary", "New"];
    let result = run(&argv, &[(204, "")]);
    assert_eq!(
        (result.code, result.out.as_str(), result.err.as_str()),
        (0, "PROJ-1 updated\n", "")
    );
    assert_eq!(
        result.requests(),
        [format!("PUT {API}/rest/api/3/issue/PROJ-1")]
    );
    assert_eq!(
        result.sent[0].body,
        Some(json!({"fields": {"summary": "New"}}))
    );
}

#[test]
fn a_null_in_fields_json_clears_the_field() {
    let file = std::env::temp_dir().join(format!("jira-edit-{}.json", std::process::id()));
    std::fs::write(&file, r#"{"assignee":null}"#).unwrap();
    let path = file.to_str().unwrap();
    let argv = ["issue", "edit", "PROJ-1", "--fields-json", path, "--json"];
    let result = run(&argv, &[(200, CREATED)]);
    let _ = std::fs::remove_file(&file);
    assert_eq!(
        result.requests(),
        [format!(
            "PUT {API}/rest/api/3/issue/PROJ-1?returnIssue=true"
        )]
    );
    assert_eq!(
        result.sent[0].body,
        Some(json!({"fields": {"assignee": null}}))
    );
    assert_eq!(result.json()["key"], "PROJ-7");
}

#[test]
fn issue_edit_needs_a_change() {
    let result = run(&["issue", "edit", "PROJ-1"], &[]);
    assert_eq!(result.code, 2);
    assert!(result.sent.is_empty());
}

#[test]
fn issue_edit_dry_run_needs_no_login() {
    let argv = ["issue", "edit", "PROJ-1", "--summary", "New", "--dry-run"];
    let result = run_logged_out(&argv);
    assert_eq!(result.code, 0);
    assert!(
        result.out.starts_with("PUT /rest/api/3/issue/PROJ-1\n{"),
        "{}",
        result.out
    );
}

#[test]
fn an_empty_project_is_a_syntax_error() {
    let mut argv = CREATE;
    argv[3] = "";
    let result = run(&argv, &[]);
    assert_eq!(result.code, 2);
    assert!(result.sent.is_empty());
}
