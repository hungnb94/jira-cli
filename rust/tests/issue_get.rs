mod common;

use common::{API, run};
use serde_json::{Value, json};

const DEFAULT_FIELDS: &str = "summary%2Cdescription%2Cstatus%2Cissuetype%2Cpriority%2Clabels%2Ccomponents%2Cassignee%2Creporter%2Ccreated%2Cupdated%2Cresolution%2Cproject";

fn doc(content: Value) -> Value {
    json!({"type": "doc", "version": 1, "content": [{"type": "paragraph", "content": content}]})
}

fn issue() -> String {
    json!({
        "id": "10001",
        "key": "PROJ-1",
        "self": "x",
        "expand": "names",
        "fields": {
            "summary": "Login fails",
            "description": doc(json!([
                {"type": "text", "text": "See "},
                {"type": "mention", "attrs": {"text": "@An"}},
            ])),
            "status": {"name": "Open"},
            "labels": ["a", "b"],
            "assignee": null,
        },
    })
    .to_string()
}

#[test]
fn issue_get_asks_for_the_default_fields_and_prints_text() {
    let result = run(&["issue", "get", "proj-1"], &[(200, &issue())]);
    assert_eq!(
        result.out,
        "PROJ-1 Login fails\nurl: https://acme.atlassian.net/browse/PROJ-1\nstatus: Open\n\
         labels: a, b\nassignee: none\n\nSee @An\n"
    );
    assert_eq!(
        result.err,
        "warning: some content has no Markdown form (mention); use --json --adf before editing it\n"
    );
    assert_eq!(
        result.requests(),
        [format!(
            "GET {API}/rest/api/3/issue/PROJ-1?fields={DEFAULT_FIELDS}"
        )]
    );
}

#[test]
fn issue_get_sends_every_option() {
    let argv = [
        "issue",
        "get",
        "10001",
        "--fields",
        "*all,comment",
        "--expand",
        "changelog,names",
        "--properties",
        "p",
        "--fields-by-keys",
        "--fail-fast",
        "--update-history",
    ];
    let result = run(&argv, &[(200, r#"{"key":"PROJ-1","fields":{}}"#)]);
    assert_eq!(result.code, 0);
    assert_eq!(
        result.requests(),
        [format!(
            "GET {API}/rest/api/3/issue/10001?fields=*all%2Ccomment&expand=changelog%2Cnames&properties=p&fieldsByKeys=true&failFast=true&updateHistory=true"
        )]
    );
}

#[test]
fn comments_and_other_parts_are_printed() {
    let found = json!({
        "key": "PROJ-1",
        "changelog": {"total": 0},
        "fields": {"comment": {"total": 3, "comments": [{
            "id": "7",
            "author": {"displayName": "An"},
            "created": "2026-12-28T09:00:00.000+0700",
            "body": doc(json!([{"type": "text", "text": "done"}])),
        }]}},
    })
    .to_string();
    let result = run(
        &["issue", "get", "PROJ-1", "--fields", "comment"],
        &[(200, &found)],
    );
    assert_eq!(
        result.out,
        "PROJ-1\nurl: https://acme.atlassian.net/browse/PROJ-1\n\ncomments (1/3):\n\
         7 An 2026-12-28T09:00:00.000+0700\ndone\nchangelog: {\"total\":0}\n"
    );
}

#[test]
fn json_has_markdown_unless_adf_is_asked_for() {
    let result = run(&["issue", "get", "PROJ-1", "--json"], &[(200, &issue())]);
    assert_eq!(result.json()["fields"]["description"], "See @An");
    let result = run(
        &["issue", "get", "PROJ-1", "--json", "--adf"],
        &[(200, &issue())],
    );
    assert_eq!(result.json()["fields"]["description"]["type"], "doc");
    assert_eq!(result.err, "");
}

#[test]
fn a_bad_key_is_refused_before_anything_is_sent() {
    let result = run(&["issue", "get", "nope"], &[]);
    assert_eq!(
        (result.code, result.err.as_str()),
        (1, "jira: Invalid Jira key: NOPE\n")
    );
    let result = run(&["issue", "get"], &[]);
    assert_eq!(result.code, 2);
}
