use std::io::Write;

use crate::args::ParsedArgs;
use crate::usage::USAGE;

pub type Handler = fn(&ParsedArgs, &mut dyn Write, &mut dyn Write) -> i32;

pub struct Command {
    pub path: &'static [&'static str],
    pub run: Option<Handler>,
}

pub const COMMANDS: &[Command] = &[
    Command {
        path: &["auth", "login"],
        run: None,
    },
    Command {
        path: &["auth", "status"],
        run: None,
    },
    Command {
        path: &["auth", "logout"],
        run: None,
    },
    Command {
        path: &["list"],
        run: None,
    },
    Command {
        path: &["get"],
        run: None,
    },
    Command {
        path: &["upload"],
        run: None,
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

pub fn dispatch(
    commands: &[Command],
    args: &ParsedArgs,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    match find(commands, &args.positionals) {
        None => {
            let _ = writeln!(err, "{USAGE}");
            2
        }
        Some(Command { run: Some(run), .. }) => run(args, out, err),
        Some(command) => {
            let _ = writeln!(
                err,
                "jat: '{}' is not available in the Rust build yet",
                command.path.join(" ")
            );
            1
        }
    }
}
