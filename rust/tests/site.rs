mod common;

use common::{SITE, run, run_logged_out};
use serde_json::json;

const TENANT: &str = "GET https://acme.atlassian.net/_edge/tenant_info";

#[test]
fn site_list_shows_the_site_and_its_cloud_id_without_the_token() {
    let result = run(&["site", "list"], &[(200, r#"{"cloudId":"c-1"}"#)]);
    assert_eq!(
        (result.code, result.out.as_str(), result.err.as_str()),
        (0, format!("{SITE}\tc-1\n").as_str(), "")
    );
    assert_eq!(result.requests(), [TENANT]);
    assert_eq!(result.sent[0].basic, None);
}

#[test]
fn site_list_as_json() {
    let result = run(
        &["site", "list", "--json"],
        &[(200, r#"{"cloudId":"c-1"}"#)],
    );
    assert_eq!(
        result.json(),
        json!([{"id": "c-1", "name": "acme", "url": "https://acme.atlassian.net"}])
    );
}

#[test]
fn a_site_without_a_cloud_id_fails() {
    let result = run(&["site", "list"], &[(404, "")]);
    assert_eq!(result.code, 1);
    assert_eq!(
        result.err,
        "jira: Could not resolve cloudId for acme.atlassian.net (HTTP 404)\n"
    );
}

#[test]
fn site_list_needs_a_login_and_takes_no_operand() {
    let result = run_logged_out(&["site", "list"]);
    assert_eq!(result.code, 1);
    assert!(result.err.starts_with("jira: Not logged in."));
    let result = run_logged_out(&["site", "list", "extra"]);
    assert_eq!(result.code, 2);
    assert!(result.err.ends_with("usage: jira site list [--json]\n"));
}
