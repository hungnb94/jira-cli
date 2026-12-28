pub mod attachments;
pub mod auth;
pub mod comment;
pub mod input;
pub mod issue;
pub mod link;
pub mod project;
pub mod shared;
pub mod site;
pub mod transition;
pub mod update;
pub mod user;
pub mod worklog;

use crate::args::{self, OptionSpec, ParsedArgs, ROOT, flag, value};
use crate::cli_error::CliError;
use crate::ctx::Ctx;
use crate::usage;

/// Commands that predate per-command syntax errors keep exit code 1.
pub const LEGACY_SYNTAX_EXIT: i32 = 1;
pub const SYNTAX_EXIT: i32 = 2;

pub type Handler = fn(&ParsedArgs, &mut Ctx) -> Result<i32, CliError>;

pub struct Command {
    pub path: &'static [&'static str],
    pub options: &'static [OptionSpec],
    /// The syntax, without "Usage:".
    pub usage: &'static str,
    pub max_operands: usize,
    pub syntax_exit: i32,
    pub run: Handler,
}

pub const COMMANDS: &[Command] = &[
    Command {
        path: &["auth", "login"],
        options: &[value("site"), value("email"), flag("allow-silent-read")],
        usage: "jira auth login --site <name>.atlassian.net --email <email> [--allow-silent-read]",
        max_operands: usize::MAX,
        syntax_exit: LEGACY_SYNTAX_EXIT,
        run: auth::login,
    },
    Command {
        path: &["auth", "status"],
        options: &[],
        usage: "jira auth status",
        max_operands: usize::MAX,
        syntax_exit: LEGACY_SYNTAX_EXIT,
        run: auth::status,
    },
    Command {
        path: &["auth", "logout"],
        options: &[],
        usage: "jira auth logout",
        max_operands: usize::MAX,
        syntax_exit: LEGACY_SYNTAX_EXIT,
        run: auth::logout,
    },
    Command {
        path: &["attachment", "list"],
        options: &[value("filter"), flag("json")],
        usage: "jira attachment list <KEY> [--json]",
        max_operands: usize::MAX,
        syntax_exit: LEGACY_SYNTAX_EXIT,
        run: attachments::list,
    },
    Command {
        path: &["attachment", "get"],
        options: &[
            value("out"),
            value("filter"),
            value("max-size"),
            flag("json"),
        ],
        usage: "jira attachment get <KEY> [--out <dir>] [--filter <text>] [--max-size <MB>] [--json]",
        max_operands: usize::MAX,
        syntax_exit: LEGACY_SYNTAX_EXIT,
        run: attachments::get,
    },
    Command {
        path: &["attachment", "upload"],
        options: &[flag("json"), flag("dry-run")],
        usage: "jira attachment upload <KEY> <file>... [--json] [--dry-run]",
        max_operands: usize::MAX,
        syntax_exit: LEGACY_SYNTAX_EXIT,
        run: attachments::upload,
    },
    Command {
        path: &["issue", "get"],
        options: &[
            value("fields"),
            value("expand"),
            value("properties"),
            flag("fields-by-keys"),
            flag("fail-fast"),
            flag("update-history"),
            flag("adf"),
            flag("json"),
        ],
        usage: "jira issue get <KEY|ID|ARI> [--fields <a,b>] [--expand <a,b>] [--properties <a,b>] [--fields-by-keys] [--fail-fast] [--update-history] [--adf] [--json]",
        max_operands: 1,
        syntax_exit: SYNTAX_EXIT,
        run: issue::get,
    },
    Command {
        path: &["issue", "search"],
        options: &[
            value("fields"),
            value("limit"),
            value("page-token"),
            flag("count"),
            flag("with-total"),
            flag("adf"),
            flag("json"),
        ],
        usage: "jira issue search <JQL> [--fields <a,b>] [--limit <n>] [--page-token <token>] [--count] [--with-total] [--adf] [--json]",
        max_operands: 1,
        syntax_exit: SYNTAX_EXIT,
        run: issue::search,
    },
    Command {
        path: &["issue", "create"],
        options: &[
            value("project"),
            value("type"),
            value("summary"),
            value("body"),
            value("body-file"),
            value("assignee"),
            value("parent"),
            value("transition"),
            value("fields-json"),
            flag("adf"),
            flag("json"),
            flag("dry-run"),
        ],
        usage: "jira issue create --project <KEY|ID> --type <name> --summary <text> [--body <text> | --body-file <file|->] [--assignee <accountId>] [--parent <KEY|ID>] [--transition <ID>] [--fields-json <file|->] [--adf] [--json] [--dry-run]",
        max_operands: 0,
        syntax_exit: SYNTAX_EXIT,
        run: issue::create,
    },
    Command {
        path: &["issue", "edit"],
        options: &[
            value("summary"),
            value("body"),
            value("body-file"),
            value("assignee"),
            value("parent"),
            value("fields-json"),
            flag("adf"),
            flag("json"),
            flag("dry-run"),
        ],
        usage: "jira issue edit <KEY> [--summary <text>] [--body <text> | --body-file <file|->] [--assignee <accountId>] [--parent <KEY|ID>] [--fields-json <file|->] [--adf] [--json] [--dry-run]",
        max_operands: 1,
        syntax_exit: SYNTAX_EXIT,
        run: issue::edit,
    },
    Command {
        path: &["transition", "list"],
        options: &[
            value("expand"),
            value("transition-id"),
            flag("include-unavailable"),
            flag("skip-remote-only"),
            flag("sort-by-ops-bar"),
            flag("adf"),
            flag("json"),
        ],
        usage: "jira transition list <KEY> [--expand <a,b>] [--transition-id <ID>] [--include-unavailable] [--skip-remote-only] [--sort-by-ops-bar] [--adf] [--json]",
        max_operands: 1,
        syntax_exit: SYNTAX_EXIT,
        run: transition::list,
    },
    Command {
        path: &["transition", "run"],
        options: &[
            value("fields-json"),
            value("update-json"),
            value("history-json"),
            flag("json"),
            flag("dry-run"),
        ],
        usage: "jira transition run <KEY> <ID> [--fields-json <file|->] [--update-json <file|->] [--history-json <file|->] [--json] [--dry-run]",
        max_operands: 2,
        syntax_exit: SYNTAX_EXIT,
        run: transition::run,
    },
    Command {
        path: &["comment", "add"],
        options: &[
            value("body"),
            value("body-file"),
            value("visibility"),
            flag("adf"),
            flag("json"),
            flag("dry-run"),
        ],
        usage: "jira comment add <KEY> (--body <text> | --body-file <file|->) [--visibility group:<name>|role:<name>] [--adf] [--json] [--dry-run]",
        max_operands: 1,
        syntax_exit: SYNTAX_EXIT,
        run: comment::add,
    },
    Command {
        path: &["comment", "edit"],
        options: &[
            value("body"),
            value("body-file"),
            value("visibility"),
            flag("adf"),
            flag("json"),
            flag("dry-run"),
        ],
        usage: "jira comment edit <KEY> <ID> (--body <text> | --body-file <file|->) [--visibility group:<name>|role:<name>] [--adf] [--json] [--dry-run]\n      A restricted one needs --visibility again, or the restriction may be removed",
        max_operands: 2,
        syntax_exit: SYNTAX_EXIT,
        run: comment::edit,
    },
    Command {
        path: &["worklog", "add"],
        options: &[
            value("time"),
            value("started"),
            value("body"),
            value("body-file"),
            value("visibility"),
            flag("adf"),
            flag("json"),
            flag("dry-run"),
        ],
        usage: "jira worklog add <KEY> --time <time> [--started <YYYY-MM-DDTHH:MM+HH:MM>] [--body <text> | --body-file <file|->] [--visibility group:<name>|role:<name>] [--adf] [--json] [--dry-run]",
        max_operands: 1,
        syntax_exit: SYNTAX_EXIT,
        run: worklog::add,
    },
    Command {
        path: &["worklog", "edit"],
        options: &[
            value("time"),
            value("started"),
            value("body"),
            value("body-file"),
            value("visibility"),
            flag("adf"),
            flag("json"),
            flag("dry-run"),
        ],
        usage: "jira worklog edit <KEY> <ID> [--time <time>] [--started <YYYY-MM-DDTHH:MM+HH:MM>] [--body <text> | --body-file <file|->] [--visibility group:<name>|role:<name>] [--adf] [--json] [--dry-run]\n      A restricted one needs --visibility again, or the restriction may be removed",
        max_operands: 2,
        syntax_exit: SYNTAX_EXIT,
        run: worklog::edit,
    },
    Command {
        path: &["link", "add"],
        options: &[
            value("type"),
            value("inward"),
            value("outward"),
            value("body"),
            value("body-file"),
            flag("adf"),
            flag("json"),
            flag("dry-run"),
        ],
        usage: "jira link add --type <name> --inward <KEY> --outward <KEY> [--body <text> | --body-file <file|->] [--adf] [--json] [--dry-run]\n      \"A is blocked by B\" is --inward B --outward A",
        max_operands: 0,
        syntax_exit: SYNTAX_EXIT,
        run: link::add,
    },
    Command {
        path: &["link", "types"],
        options: &[flag("json")],
        usage: "jira link types [--json]",
        max_operands: 0,
        syntax_exit: SYNTAX_EXIT,
        run: link::types,
    },
    Command {
        path: &["link", "remote"],
        options: &[value("global-id"), flag("adf"), flag("json")],
        usage: "jira link remote <KEY> [--global-id <id>] [--adf] [--json]",
        max_operands: 1,
        syntax_exit: SYNTAX_EXIT,
        run: link::remote,
    },
    Command {
        path: &["project", "list"],
        options: &[
            value("search"),
            value("action"),
            value("start-at"),
            value("limit"),
            flag("issue-types"),
            flag("json"),
        ],
        usage: "jira project list [--search <text>] [--action view|browse|edit|create] [--start-at <n>] [--limit <n>] [--issue-types] [--json]",
        max_operands: 0,
        syntax_exit: SYNTAX_EXIT,
        run: project::list,
    },
    Command {
        path: &["project", "types"],
        options: &[value("start-at"), value("limit"), flag("json")],
        usage: "jira project types <PROJECT> [--start-at <n>] [--limit <n>] [--json]",
        max_operands: 1,
        syntax_exit: SYNTAX_EXIT,
        run: project::types,
    },
    Command {
        path: &["project", "fields"],
        options: &[flag("all"), value("start-at"), value("limit"), flag("json")],
        usage: "jira project fields <PROJECT> <TYPE_ID> [--all] [--start-at <n>] [--limit <n>] [--json]",
        max_operands: 2,
        syntax_exit: SYNTAX_EXIT,
        run: project::fields,
    },
    Command {
        path: &["user", "search"],
        options: &[value("limit"), value("start-at"), flag("json")],
        usage: "jira user search <text> [--limit <n>] [--start-at <n>] [--json]",
        max_operands: 1,
        syntax_exit: SYNTAX_EXIT,
        run: user::search,
    },
    Command {
        path: &["user", "me"],
        options: &[flag("json")],
        usage: "jira user me [--json]",
        max_operands: 0,
        syntax_exit: SYNTAX_EXIT,
        run: user::me,
    },
    Command {
        path: &["site", "list"],
        options: &[flag("json")],
        usage: "jira site list [--json]",
        max_operands: 0,
        syntax_exit: SYNTAX_EXIT,
        run: site::list,
    },
    Command {
        path: &["update"],
        options: update::OPTIONS,
        usage: update::USAGE,
        max_operands: usize::MAX,
        syntax_exit: LEGACY_SYNTAX_EXIT,
        run: update::update,
    },
];

fn find<'a>(commands: &'a [Command], words: &[String]) -> Option<&'a Command> {
    commands.iter().find(|command| {
        words.len() >= command.path.len()
            && command
                .path
                .iter()
                .zip(words)
                .all(|(part, arg)| part == arg)
    })
}

fn print_version(ctx: &mut Ctx) -> i32 {
    print_line(ctx, env!("CARGO_PKG_VERSION"))
}

fn print_line(ctx: &mut Ctx, text: &str) -> i32 {
    let _ = writeln!(ctx.out, "{text}");
    0
}

/// Finds the command first, then parses with its options. Parse errors come before `--version`,
/// then help, then the command, so every flag combination exits the same way.
pub fn dispatch(commands: &[Command], argv: &[String], ctx: &mut Ctx) -> i32 {
    let known: Vec<&OptionSpec> = commands
        .iter()
        .flat_map(|command| command.options)
        .collect();
    let words = args::words(argv, &known);
    match find(commands, &words) {
        Some(command) => run_command(command, argv, ctx),
        None => run_without_command(commands, &words, argv, ctx),
    }
}

fn run_command(command: &Command, argv: &[String], ctx: &mut Ctx) -> i32 {
    let mut parsed = match args::parse(argv, command.options) {
        Ok(parsed) => parsed,
        Err(error) => return syntax_error(command, &error.to_string(), ctx),
    };
    parsed.command_len = command.path.len();
    if parsed.has("version") {
        return print_version(ctx);
    }
    if parsed.has("help") {
        return print_line(ctx, &format!("Usage: {}", command.usage));
    }
    match run_handler(command, &parsed, ctx) {
        Ok(code) => code,
        Err(CliError::Usage(message)) => syntax_error(command, &message, ctx),
        Err(CliError::Failed(message)) => shared::fail(ctx, &message),
    }
}

fn run_handler(command: &Command, parsed: &ParsedArgs, ctx: &mut Ctx) -> Result<i32, CliError> {
    if let Some(extra) = parsed.operands().get(command.max_operands) {
        return Err(CliError::Usage(format!("Unexpected argument '{extra}'")));
    }
    (command.run)(parsed, ctx)
}

fn syntax_error(command: &Command, message: &str, ctx: &mut Ctx) -> i32 {
    shared::fail(ctx, message);
    if command.syntax_exit == SYNTAX_EXIT {
        let _ = writeln!(ctx.err, "usage: {}", command.usage);
    }
    command.syntax_exit
}

fn run_without_command(
    commands: &[Command],
    words: &[String],
    argv: &[String],
    ctx: &mut Ctx,
) -> i32 {
    match args::parse(argv, ROOT) {
        Ok(parsed) if parsed.has("version") => print_version(ctx),
        Ok(_) if words.is_empty() => print_line(ctx, &usage::full(commands)),
        Ok(parsed) if parsed.has("help") => {
            let help = match words.first() {
                Some(name) if usage::is_group(commands, name) => usage::group(commands, name),
                _ => usage::full(commands),
            };
            print_line(ctx, &help)
        }
        Err(error) if words.is_empty() => shared::fail(ctx, &error.to_string()),
        _ => {
            let _ = writeln!(ctx.err, "{}", usage::full(commands));
            SYNTAX_EXIT
        }
    }
}
