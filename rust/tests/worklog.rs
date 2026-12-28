mod common;

use common::{API, run, run_logged_out};
use serde_json::json;

const WORKLOG: &str = r#"{"id":"200"}"#;

#[test]
fn worklog_add_sends_the_time_and_the_start() {
    let argv = [
        "worklog",
        "add",
        "proj-1",
        "--time",
        "2h",
        "--started",
        "2026-12-28T09:00+07:00",
    ];
    let result = run(&argv, &[(201, WORKLOG)]);
    assert_eq!(
        (result.code, result.out.as_str(), result.err.as_str()),
        (0, "PROJ-1 worklog 200 added\n", "")
    );
    assert_eq!(
        result.requests(),
        [format!("POST {API}/rest/api/3/issue/PROJ-1/worklog")]
    );
    assert_eq!(
        result.sent[0].body,
        Some(json!({"timeSpent": "2h", "started": "2026-12-28T09:00:00.000+0700"}))
    );
}

#[test]
fn worklog_edit_sends_only_what_changes() {
    let argv = ["worklog", "edit", "PROJ-1", "200", "--body", "review"];
    let result = run(&argv, &[(200, WORKLOG)]);
    assert_eq!(result.out, "PROJ-1 worklog 200 updated\n");
    assert_eq!(
        result.requests(),
        [format!("PUT {API}/rest/api/3/issue/PROJ-1/worklog/200")]
    );
    let body = result.sent[0].body.as_ref().unwrap();
    assert_eq!(body["comment"]["type"], "doc");
    assert_eq!(body.as_object().unwrap().len(), 1);
}

#[test]
fn worklog_add_needs_the_time_and_edit_needs_a_change() {
    for argv in [
        &["worklog", "add", "PROJ-1"][..],
        &["worklog", "edit", "PROJ-1", "200"],
    ] {
        let result = run(argv, &[]);
        assert_eq!(result.code, 2);
        assert!(result.sent.is_empty());
    }
}

#[test]
fn worklog_dry_run_needs_no_login() {
    let argv = ["worklog", "add", "PROJ-1", "--time", "2h", "--dry-run"];
    let result = run_logged_out(&argv);
    assert_eq!(result.code, 0);
    assert!(
        result
            .out
            .starts_with("POST /rest/api/3/issue/PROJ-1/worklog\n{"),
        "{}",
        result.out
    );
}
