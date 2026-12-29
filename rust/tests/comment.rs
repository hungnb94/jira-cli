mod common;

use common::{API, run, run_logged_out};
use serde_json::json;

const COMMENT: &str = r#"{"id":"100","body":{"type":"doc","version":1,"content":[{"type":"paragraph","content":[{"type":"text","text":"hi"}]}]}}"#;

#[test]
fn comment_add_sends_the_body_and_the_visibility() {
    let argv = [
        "comment",
        "add",
        "proj-1",
        "--body",
        "hi",
        "--visibility",
        "role:Developers",
    ];
    let result = run(&argv, &[(201, COMMENT)]);
    assert_eq!(
        (result.code, result.out.as_str(), result.err.as_str()),
        (0, "PROJ-1 comment 100 added\n", "")
    );
    assert_eq!(
        result.requests(),
        [format!("POST {API}/rest/api/3/issue/PROJ-1/comment")]
    );
    let body = result.sent[0].body.as_ref().unwrap();
    assert_eq!(body["body"]["type"], "doc");
    assert_eq!(
        body["visibility"],
        json!({"type": "role", "value": "Developers"})
    );
}

#[test]
fn comment_edit_replaces_one_comment() {
    let argv = ["comment", "edit", "PROJ-1", "100", "--body", "hi"];
    let result = run(&argv, &[(200, COMMENT)]);
    assert_eq!(result.out, "PROJ-1 comment 100 updated\n");
    assert_eq!(
        result.requests(),
        [format!("PUT {API}/rest/api/3/issue/PROJ-1/comment/100")]
    );
}

#[test]
fn comment_json_shows_the_body_as_markdown() {
    let argv = ["comment", "add", "PROJ-1", "--body", "hi", "--json"];
    let result = run(&argv, &[(201, COMMENT)]);
    assert_eq!(result.json(), json!({"id": "100", "body": "hi"}));
}

#[test]
fn a_comment_needs_a_body() {
    let result = run(&["comment", "add", "PROJ-1"], &[]);
    assert_eq!(result.code, 2);
    assert!(result.sent.is_empty());
}

#[test]
fn comment_dry_run_needs_no_login() {
    let argv = ["comment", "add", "PROJ-1", "--body", "hi", "--dry-run"];
    let result = run_logged_out(&argv);
    assert_eq!(result.code, 0);
    assert!(
        result
            .out
            .starts_with("POST /rest/api/3/issue/PROJ-1/comment\n{"),
        "{}",
        result.out
    );
}
