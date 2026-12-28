pub mod attachments;
pub mod auth;
pub mod shared;
pub mod update;

use crate::args::{self, OptionSpec, ParsedArgs, ROOT, flag, value};
use crate::ctx::Ctx;
use crate::usage::USAGE;

pub type Handler = fn(&ParsedArgs, &mut Ctx) -> i32;

pub struct Command {
    pub path: &'static [&'static str],
    pub options: &'static [OptionSpec],
    pub run: Handler,
}

pub const COMMANDS: &[Command] = &[
    Command {
        path: &["auth", "login"],
        options: &[value("site"), value("email"), flag("allow-silent-read")],
        run: auth::login,
    },
    Command {
        path: &["auth", "status"],
        options: &[],
        run: auth::status,
    },
    Command {
        path: &["auth", "logout"],
        options: &[],
        run: auth::logout,
    },
    Command {
        path: &["list"],
        options: &[value("filter"), flag("json")],
        run: attachments::list,
    },
    Command {
        path: &["get"],
        options: &[
            value("out"),
            value("filter"),
            value("max-size"),
            flag("json"),
        ],
        run: attachments::get,
    },
    Command {
        path: &["upload"],
        options: &[flag("json")],
        run: attachments::upload,
    },
    Command {
        path: &["update"],
        options: update::OPTIONS,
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
    let _ = writeln!(ctx.out, "{}", env!("CARGO_PKG_VERSION"));
    0
}

fn print_usage(ctx: &mut Ctx) -> i32 {
    let _ = writeln!(ctx.out, "{USAGE}");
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
        None => run_without_command(&words, argv, ctx),
    }
}

fn run_command(command: &Command, argv: &[String], ctx: &mut Ctx) -> i32 {
    let mut parsed = match args::parse(argv, command.options) {
        Ok(parsed) => parsed,
        Err(error) => {
            let _ = writeln!(ctx.err, "jira: {error}");
            return 1;
        }
    };
    parsed.command_len = command.path.len();
    if parsed.has("version") {
        print_version(ctx)
    } else if parsed.has("help") {
        print_usage(ctx)
    } else {
        (command.run)(&parsed, ctx)
    }
}

fn run_without_command(words: &[String], argv: &[String], ctx: &mut Ctx) -> i32 {
    match args::parse(argv, ROOT) {
        Ok(parsed) if parsed.has("version") => print_version(ctx),
        Ok(parsed) if words.is_empty() || parsed.has("help") => print_usage(ctx),
        Err(error) if words.is_empty() => {
            let _ = writeln!(ctx.err, "jira: {error}");
            1
        }
        _ => {
            let _ = writeln!(ctx.err, "{USAGE}");
            2
        }
    }
}
