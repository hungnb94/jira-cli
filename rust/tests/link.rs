mod common;

use common::{API, run};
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
