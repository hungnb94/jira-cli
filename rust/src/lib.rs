pub mod args;
pub mod commands;
pub mod config;
pub mod usage;

use std::io::Write;

use usage::USAGE;

/// Same order as `main` in `src/cli.ts`: parse errors first, then `--version`, then help, then the
/// command, so every flag combination exits the way the Node build does.
pub fn run(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    let parsed = match args::parse(args) {
        Ok(parsed) => parsed,
        Err(error) => {
            let _ = writeln!(err, "jat: {error}");
            return 1;
        }
    };
    if parsed.values.version {
        let _ = writeln!(out, "{}", env!("CARGO_PKG_VERSION"));
        return 0;
    }
    if parsed.values.help || parsed.positionals.is_empty() {
        let _ = writeln!(out, "{USAGE}");
        return 0;
    }
    commands::dispatch(commands::COMMANDS, &parsed, out, err)
}
