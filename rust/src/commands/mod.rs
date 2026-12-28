pub mod attachments;
pub mod auth;
pub mod shared;
pub mod update;

use crate::args::ParsedArgs;
use crate::ctx::Ctx;
use crate::usage::USAGE;

pub type Handler = fn(&ParsedArgs, &mut Ctx) -> i32;

pub struct Command {
    pub path: &'static [&'static str],
    pub run: Option<Handler>,
}

pub const COMMANDS: &[Command] = &[
    Command {
        path: &["auth", "login"],
        run: Some(auth::login),
    },
    Command {
        path: &["auth", "status"],
        run: Some(auth::status),
    },
    Command {
        path: &["auth", "logout"],
        run: Some(auth::logout),
    },
    Command {
        path: &["list"],
        run: Some(attachments::list),
    },
    Command {
        path: &["get"],
        run: Some(attachments::get),
    },
    Command {
        path: &["upload"],
        run: Some(attachments::upload),
    },
    Command {
        path: &["update"],
        run: Some(update::update),
    },
];

fn find<'a>(commands: &'a [Command], positionals: &[String]) -> Option<&'a Command> {
    commands.iter().find(|command| {
        positionals.len() >= command.path.len()
            && command
                .path
                .iter()
                .zip(positionals)
                .all(|(part, arg)| part == arg)
    })
}

pub fn dispatch(commands: &[Command], args: &ParsedArgs, ctx: &mut Ctx) -> i32 {
    match find(commands, &args.positionals) {
        None => {
            let _ = writeln!(ctx.err, "{USAGE}");
            2
        }
        Some(Command { run: Some(run), .. }) => run(args, ctx),
        Some(command) => {
            let _ = writeln!(
                ctx.err,
                "jira: '{}' is not available in the Rust build yet",
                command.path.join(" ")
            );
            1
        }
    }
}
