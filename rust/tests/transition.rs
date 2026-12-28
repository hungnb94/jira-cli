mod common;

use common::{API, run};
use serde_json::json;

const FOUND: &str = r#"{"transitions":[{"id":"21","name":"Start","to":{"name":"In Progress"},"isAvailable":true},{"id":"31","name":"Close","to":{"name":"Done"},"isAvailable":false}]}"#;

#[test]
fn transition_list_shows_id_name_and_target_status() {
    let result = run(&["transition", "list", "proj-1"], &[(200, FOUND)]);
    assert_eq!(
        (result.code, result.out.as_str(), result.err.as_str()),
        (
            0,
            "21\tStart\tIn Progress\n31\tClose\tDone\tunavailable\n",
            ""
        )
    );
    assert_eq!(
        result.requests(),
        [format!("GET {API}/rest/api/3/issue/PROJ-1/transitions")]
    );
}

#[test]
fn transition_list_sends_every_filter() {
    let argv = [
        "transition",
        "list",
        "PROJ-1",
        "--expand",
        "transitions.fields",
        "--transition-id",
        "21",
        "--include-unavailable",
        "--skip-remote-only",
        "--sort-by-ops-bar",
    ];
    let result = run(&argv, &[(200, FOUND)]);
    assert_eq!(
        result.requests(),
        [format!(
            "GET {API}/rest/api/3/issue/PROJ-1/transitions?expand=transitions.fields&transitionId=21&includeUnavailableTransitions=true&skipRemoteOnlyCondition=true&sortByOpsBarAndStatus=true"
        )]
    );
}

#[test]
fn no_transitions_is_one_line_or_an_empty_list() {
    let none = r#"{"transitions":[]}"#;
    let result = run(&["transition", "list", "PROJ-1"], &[(200, none)]);
    assert_eq!(
        (result.code, result.out.as_str()),
        (0, "PROJ-1 has no transitions.\n")
    );
    let result = run(&["transition", "list", "PROJ-1", "--json"], &[(200, none)]);
    assert_eq!(result.json(), json!({"transitions": []}));
}

#[test]
fn transition_list_needs_the_issue() {
    let result = run(&["transition", "list"], &[]);
    assert_eq!(result.code, 2);
    assert!(result.sent.is_empty());
}
