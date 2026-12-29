mod common;

use common::{API, run};
use serde_json::json;

const AN: &str = r#"{"accountId":"a1","displayName":"An","emailAddress":"an@x.io","active":true,"avatarUrls":{}}"#;

#[test]
fn user_me_shows_the_account() {
    let result = run(&["user", "me"], &[(200, AN)]);
    assert_eq!(
        (result.code, result.out.as_str(), result.err.as_str()),
        (0, "a1\tAn\tan@x.io\n", "")
    );
    assert_eq!(result.requests(), [format!("GET {API}/rest/api/3/myself")]);
}

#[test]
fn user_search_lists_matches_and_marks_locked_accounts() {
    let found = format!(r#"[{AN},{{"accountId":"a2","displayName":"Binh","active":false}}]"#);
    let result = run(&["user", "search", "a b"], &[(200, &found)]);
    assert_eq!(result.out, "a1\tAn\tan@x.io\na2\tBinh\t\tinactive\n");
    assert_eq!(
        result.requests(),
        [format!(
            "GET {API}/rest/api/3/user/search?query=a%20b&maxResults=50&startAt=0"
        )]
    );
}

#[test]
fn a_full_page_says_how_to_get_the_next() {
    let found = format!("[{AN}]");
    let argv = ["user", "search", "an", "--limit", "1", "--start-at", "4"];
    let result = run(&argv, &[(200, &found)]);
    assert_eq!(result.out, "a1\tAn\tan@x.io\nmore: --start-at 5\n");
}

#[test]
fn no_users_is_one_line_or_an_empty_list() {
    let result = run(&["user", "search", "zz"], &[(200, "[]")]);
    assert_eq!((result.code, result.out.as_str()), (0, "No users match.\n"));
    let result = run(&["user", "search", "zz", "--json"], &[(200, "[]")]);
    assert_eq!(result.json(), json!([]));
}

#[test]
fn user_search_needs_the_text() {
    let result = run(&["user", "search"], &[]);
    assert_eq!(result.code, 2);
    assert!(
        result.err.starts_with("jira: Missing <text>\nusage: "),
        "{}",
        result.err
    );
}

#[test]
fn a_jira_error_names_the_request_without_the_query() {
    let result = run(&["user", "search", "an"], &[(403, "{}")]);
    assert_eq!(result.code, 1);
    assert_eq!(
        result.err,
        format!("jira: GET {API}/rest/api/3/user/search -> HTTP 403\n")
    );
}
