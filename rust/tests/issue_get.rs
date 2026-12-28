mod common;

use common::{API, run, run_against};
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

const ARI: &str = "ari:cloud:jira:c-1:issue/10001";
const FOUND: &str = r#"{"key":"PROJ-1","fields":{}}"#;

#[test]
fn an_ari_of_the_site_takes_two_requests_on_a_direct_login() {
    let result = run(
        &["issue", "get", ARI],
        &[(200, r#"{"cloudId":"c-1"}"#), (200, FOUND)],
    );
    assert_eq!(result.code, 0);
    assert_eq!(
        result.requests(),
        [
            "GET https://acme.atlassian.net/_edge/tenant_info".to_string(),
            format!("GET {API}/rest/api/3/issue/10001?fields={DEFAULT_FIELDS}"),
        ]
    );
    assert_eq!(result.sent[0].basic, None);
}

#[test]
fn an_ari_takes_one_request_through_the_gateway() {
    let gateway = "https://api.atlassian.com/ex/jira/c-1";
    let result = run_against(gateway, &["issue", "get", ARI], &[(200, FOUND)]);
    assert_eq!(result.code, 0);
    assert_eq!(
        result.requests(),
        [format!(
            "GET {gateway}/rest/api/3/issue/10001?fields={DEFAULT_FIELDS}"
        )]
    );
}

#[test]
fn an_ari_of_another_cloud_stops_before_jira_is_asked() {
    let gateway = "https://api.atlassian.com/ex/jira/c-2";
    let result = run_against(gateway, &["issue", "get", ARI], &[]);
    assert_eq!(
        (result.code, result.err.as_str()),
        (
            1,
            "jira: ari:cloud:jira:c-1:issue/10001 belongs to cloud c-1, but you are logged in to acme.atlassian.net (cloud c-2)\n"
        )
    );
    assert!(result.sent.is_empty());
}

#[test]
fn other_aris_are_not_supported() {
    for ari in [
        "ari:cloud:confluence:c-1:page/1",
        "ari:cloud:jira:c-1:issue/PROJ-1",
        "ari:cloud:jira::issue/1",
    ] {
        let result = run(&["issue", "get", ari], &[]);
        assert_eq!(
            (result.code, result.err),
            (1, format!("jira: Unsupported ARI: {ari}\n"))
        );
    }
}

#[test]
fn documents_inside_a_field_object_print_as_markdown_unless_adf_is_asked_for() {
    let comment = doc(json!([{"type": "mention", "attrs": {"text": "@An"}}]));
    let found =
        json!({"key": "PROJ-1", "fields": {"worklog": {"worklogs": [{"comment": comment}]}}})
            .to_string();
    let argv = ["issue", "get", "PROJ-1", "--fields", "worklog"];
    let result = run(&argv, &[(200, &found)]);
    assert!(
        result
            .out
            .ends_with("worklog: {\"worklogs\":[{\"comment\":\"@An\"}]}\n"),
        "{}",
        result.out
    );
    assert!(result.err.contains("(mention)"), "{}", result.err);
    let argv = ["issue", "get", "PROJ-1", "--fields", "worklog", "--adf"];
    let result = run(&argv, &[(200, &found)]);
    assert!(result.out.contains(&comment.to_string()), "{}", result.out);
    assert_eq!(result.err, "");
}

#[test]
fn spaces_in_fields_are_not_sent() {
    let argv = ["issue", "get", "PROJ-1", "--fields", "summary, status"];
    let result = run(&argv, &[(200, &issue())]);
    assert_eq!(
        result.requests(),
        [format!(
            "GET {API}/rest/api/3/issue/PROJ-1?fields=summary%2Cstatus"
        )]
    );
    assert!(result.out.contains("status: Open"), "{}", result.out);
}
