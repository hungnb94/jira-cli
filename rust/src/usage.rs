use crate::commands::Command;

/// How to add the agent skill, as the help and the login tip both say it.
pub const SKILL_COMMAND: &str = "npx skills add hungnb94/jira-cli --skill jira-attachments";

const NOTES: &str = r"The API token is read from a hidden prompt (or the first line of stdin) and stored only in the OS credential
store: macOS Keychain, a DPAPI-encrypted file on Windows, or the Secret Service keyring on Linux (with a 0600
file as the fallback when no keyring is running).

Add the agent skill (Claude Code, Cursor, Codex …): ";

/// One line per group, in the order of the table.
pub fn full(commands: &[Command]) -> String {
    let mut groups: Vec<(&str, Vec<String>)> = Vec::new();
    for command in commands {
        let Some((&group, rest)) = command.path.split_first() else {
            continue;
        };
        let subcommand = rest.join(" ");
        match groups.iter_mut().find(|(name, _)| *name == group) {
            Some((_, subcommands)) => subcommands.push(subcommand),
            None => groups.push((group, vec![subcommand])),
        }
    }
    let lines: String = groups
        .iter()
        .map(|(group, subcommands)| {
            let line = format!("  {group}  {}", subcommands.join(", "));
            format!("{}\n", line.trim_end())
        })
        .collect();
    format!(
        "Usage: jira <group> <command> [options]\n{lines}  jira --version\n\n\
         Run jira <group> --help for the syntax of each command.\n\n{NOTES}{SKILL_COMMAND}"
    )
}

pub fn is_group(commands: &[Command], name: &str) -> bool {
    commands
        .iter()
        .any(|command| command.path.len() > 1 && command.path[0] == name)
}

/// The syntax of every command in the group.
pub fn group(commands: &[Command], name: &str) -> String {
    let lines: String = commands
        .iter()
        .filter(|command| command.path.len() > 1 && command.path[0] == name)
        .map(|command| format!("\n  {}", command.usage))
        .collect();
    format!("Usage:{lines}")
}
