mod common;

use common::{API, run, run_logged_out};
use serde_json::json;

const TYPES: &str = r#"{"issueLinkTypes":[{"id":"1000","name":"Blocks","inward":"is blocked by","outward":"blocks"}]}"#;
const REMOTE: &str = r#"{"id":10000,"globalId":"system=ci&id=1","object":{"title":"Build","url":"https://ci.example.com/1"}}"#;
const REMOTE_ROW: &str = "10000\tsystem=ci&id=1\tBuild\thttps://ci.example.com/1\n";

#[test]
fn link_types_show_both_directions() {
    let result = run(&["link", "types"], &[(200, TYPES)]);
    assert_eq!(
        (result.code, result.out.as_str(), result.err.as_str()),
        (0, "1000\tBlocks\tis blocked by\tblocks\n", "")
    );
    assert_eq!(
        result.requests(),
        [format!("GET {API}/rest/api/3/issueLinkType")]
    );
}

#[test]
fn no_link_types_is_one_line() {
    let result = run(&["link", "types"], &[(200, r#"{"issueLinkTypes":[]}"#)]);
    assert_eq!((result.code, result.out.as_str()), (0, "No link types.\n"));
}

#[test]
fn remote_links_are_listed_with_their_url() {
    let found = format!("[{REMOTE}]");
    let result = run(&["link", "remote", "proj-1"], &[(200, &found)]);
    assert_eq!((result.code, result.out.as_str()), (0, REMOTE_ROW));
    assert_eq!(
        result.requests(),
        [format!("GET {API}/rest/api/3/issue/PROJ-1/remotelink")]
    );
}

#[test]
fn one_global_id_answers_like_a_list() {
    let argv = ["link", "remote", "PROJ-1", "--global-id", "system=ci&id=1"];
    let result = run(&argv, &[(200, REMOTE)]);
    assert_eq!(result.out, REMOTE_ROW);
    assert_eq!(
        result.requests(),
        [format!(
            "GET {API}/rest/api/3/issue/PROJ-1/remotelink?globalId=system%3Dci%26id%3D1"
        )]
    );
    let argv = ["link", "remote", "PROJ-1", "--global-id", "x", "--json"];
    let result = run(&argv, &[(200, REMOTE)]);
    assert!(result.json().is_array());
}

#[test]
fn no_remote_links_is_one_line_or_an_empty_list() {
    let result = run(&["link", "remote", "PROJ-1"], &[(200, "[]")]);
    assert_eq!(
        (result.code, result.out.as_str()),
        (0, "PROJ-1 has no remote links.\n")
    );
    let result = run(&["link", "remote", "PROJ-1", "--json"], &[(200, "[]")]);
    assert_eq!(result.json(), json!([]));
}

const ADD: [&str; 8] = [
    "link",
    "add",
    "--type",
    "Blocks",
    "--inward",
    "proj-2",
    "--outward",
    "PROJ-1",
];

#[test]
fn link_add_sends_the_blocker_as_the_inward_issue() {
    let result = run(&ADD, &[(201, "")]);
    assert_eq!(
        (result.code, result.out.as_str(), result.err.as_str()),
        (0, "linked PROJ-2 and PROJ-1 (Blocks)\n", "")
    );
    assert_eq!(
        result.requests(),
        [format!("POST {API}/rest/api/3/issueLink")]
    );
    assert_eq!(
        result.sent[0].body,
        Some(json!({
            "type": {"name": "Blocks"},
            "inwardIssue": {"key": "PROJ-2"},
            "outwardIssue": {"key": "PROJ-1"},
        }))
    );
}

#[test]
fn link_add_sends_a_comment_as_adf() {
    let argv = [&ADD[..], &["--body", "why", "--json"]].concat();
    let result = run(&argv, &[(201, "")]);
    assert_eq!(
        result.json(),
        json!({"type": "Blocks", "inward": "PROJ-2", "outward": "PROJ-1"})
    );
    let body = result.sent[0].body.as_ref().unwrap();
    assert_eq!(body["comment"]["body"]["type"], "doc");
}

#[test]
fn link_add_needs_every_end() {
    let result = run(&["link", "add", "--type", "Blocks"], &[]);
    assert_eq!(result.code, 2);
    assert!(
        result.err.starts_with("jira: Missing --inward\n"),
        "{}",
        result.err
    );
    assert!(result.sent.is_empty());
}

#[test]
fn link_add_dry_run_needs_no_login() {
    let argv = [&ADD[..], &["--dry-run"]].concat();
    let result = run_logged_out(&argv);
    assert_eq!(result.code, 0);
    assert!(
        result.out.starts_with("POST /rest/api/3/issueLink\n{"),
        "{}",
        result.out
    );
    assert!(result.sent.is_empty());
}
