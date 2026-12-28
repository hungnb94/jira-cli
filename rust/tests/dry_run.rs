//! Every command that changes Jira can show what it would send instead.

use jira::commands::COMMANDS;

/// The commands that change nothing in Jira. A new command is a write until it is listed here.
const NOT_WRITES: [&str; 17] = [
    "auth login",
    "auth status",
    "auth logout",
    "attachment list",
    "attachment get",
    "issue get",
    "issue search",
    "transition list",
    "link types",
    "link remote",
    "project list",
    "project types",
    "project fields",
    "user search",
    "user me",
    "site list",
    "update",
];

#[test]
fn every_write_command_has_dry_run() {
    for command in COMMANDS {
        let name = command.path.join(" ");
        if NOT_WRITES.contains(&name.as_str()) {
            continue;
        }
        assert!(
            command
                .options
                .iter()
                .any(|option| option.name == "dry-run"),
            "{name}"
        );
        assert!(command.usage.contains("[--dry-run]"), "{name}");
    }
}
