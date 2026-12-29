mod common;

use common::{API, run, run_logged_out};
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

#[test]
fn transition_run_sends_the_id_and_every_json_file() {
    let file = std::env::temp_dir().join(format!("jira-transition-{}.json", std::process::id()));
    std::fs::write(&file, r#"{"resolution":null}"#).unwrap();
    let path = file.to_str().unwrap();
    let argv = [
        "transition",
        "run",
        "proj-1",
        "31",
        "--fields-json",
        path,
        "--update-json",
        path,
        "--history-json",
        path,
    ];
    let result = run(&argv, &[(204, "")]);
    let _ = std::fs::remove_file(&file);
    assert_eq!(
        (result.code, result.out.as_str(), result.err.as_str()),
        (0, "PROJ-1 transitioned\n", "")
    );
    assert_eq!(
        result.requests(),
        [format!("POST {API}/rest/api/3/issue/PROJ-1/transitions")]
    );
    let object = json!({"resolution": null});
    assert_eq!(
        result.sent[0].body,
        Some(json!({
            "transition": {"id": "31"},
            "fields": object,
            "update": object,
            "historyMetadata": object,
        }))
    );
}

#[test]
fn transition_run_as_json_names_the_issue_and_the_transition() {
    let argv = ["transition", "run", "PROJ-1", "31", "--json"];
    let result = run(&argv, &[(204, "")]);
    assert_eq!(result.json(), json!({"key": "PROJ-1", "transition": "31"}));
}

#[test]
fn a_transition_name_stops_before_anything_is_sent() {
    for extra in [&[][..], &["--dry-run"]] {
        let argv = [&["transition", "run", "proj-1", "Done"][..], extra].concat();
        let result = run(&argv, &[]);
        assert_eq!(
            (result.code, result.err.as_str()),
            (
                1,
                "jira: transition must be an ID; run: jira transition list PROJ-1\n"
            )
        );
        assert!(result.sent.is_empty());
    }
}

#[test]
fn transition_run_dry_run_needs_no_login() {
    let argv = ["transition", "run", "PROJ-1", "31", "--dry-run"];
    let result = run_logged_out(&argv);
    assert_eq!(
        (result.code, result.out.as_str()),
        (
            0,
            "POST /rest/api/3/issue/PROJ-1/transitions\n{\n  \"transition\": {\n    \"id\": \"31\"\n  }\n}\n"
        )
    );
    assert!(result.sent.is_empty());
}
