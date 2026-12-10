use std::collections::VecDeque;
use std::fmt;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    String,
    Boolean,
}

pub struct OptionSpec {
    pub name: &'static str,
    pub short: Option<char>,
    pub kind: Kind,
    apply: fn(&mut Values, Option<String>),
}

pub const OPTIONS: &[OptionSpec] = &[
    OptionSpec {
        name: "site",
        short: None,
        kind: Kind::String,
        apply: |values, value| values.site = value,
    },
    OptionSpec {
        name: "email",
        short: None,
        kind: Kind::String,
        apply: |values, value| values.email = value,
    },
    OptionSpec {
        name: "allow-silent-read",
        short: None,
        kind: Kind::Boolean,
        apply: |values, _| values.allow_silent_read = true,
    },
    OptionSpec {
        name: "out",
        short: None,
        kind: Kind::String,
        apply: |values, value| values.out = value,
    },
    OptionSpec {
        name: "filter",
        short: None,
        kind: Kind::String,
        apply: |values, value| values.filter = value,
    },
    OptionSpec {
        name: "max-size",
        short: None,
        kind: Kind::String,
        apply: |values, value| values.max_size = value,
    },
    OptionSpec {
        name: "json",
        short: None,
        kind: Kind::Boolean,
        apply: |values, _| values.json = true,
    },
    OptionSpec {
        name: "check",
        short: None,
        kind: Kind::Boolean,
        apply: |values, _| values.check = true,
    },
    OptionSpec {
        name: "force",
        short: None,
        kind: Kind::Boolean,
        apply: |values, _| values.force = true,
    },
    OptionSpec {
        name: "help",
        short: Some('h'),
        kind: Kind::Boolean,
        apply: |values, _| values.help = true,
    },
    OptionSpec {
        name: "version",
        short: Some('V'),
        kind: Kind::Boolean,
        apply: |values, _| values.version = true,
    },
];

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Values {
    pub site: Option<String>,
    pub email: Option<String>,
    pub allow_silent_read: bool,
    pub out: Option<String>,
    pub filter: Option<String>,
    pub max_size: Option<String>,
    pub json: bool,
    pub check: bool,
    pub force: bool,
    pub help: bool,
    pub version: bool,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct ParsedArgs {
    pub values: Values,
    pub positionals: Vec<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct ParseError(String);

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ParseError {}

struct Token {
    name: String,
    raw_name: String,
    value: Option<String>,
    inline_value: bool,
}

/// Mirrors Node's `util.parseArgs` in strict mode with positionals allowed, including its error
/// messages, so both builds reject the same command lines with the same text.
pub fn parse(args: &[String]) -> Result<ParsedArgs, ParseError> {
    let mut parsed = ParsedArgs::default();
    let mut remaining: VecDeque<String> = args.iter().cloned().collect();
    while let Some(arg) = remaining.pop_front() {
        if arg == "--" {
            parsed.positionals.extend(remaining.drain(..));
            break;
        }
        let token = if let Some(long) = arg.strip_prefix("--") {
            long_token(long, &mut remaining)
        } else if let Some(shorts) = arg.strip_prefix('-').filter(|shorts| !shorts.is_empty()) {
            if is_short_group(shorts) {
                expand_short_group(shorts, &mut remaining);
                continue;
            }
            short_token(shorts, &mut remaining)
        } else {
            parsed.positionals.push(arg);
            continue;
        };
        let spec = check(&token)?;
        (spec.apply)(&mut parsed.values, token.value);
    }
    reject_update_only_options(&parsed)?;
    Ok(parsed)
}

fn reject_update_only_options(parsed: &ParsedArgs) -> Result<(), ParseError> {
    if parsed.positionals.first().map(String::as_str) == Some("update") {
        return Ok(());
    }
    let misplaced = [
        ("--check", parsed.values.check),
        ("--force", parsed.values.force),
    ]
    .into_iter()
    .find_map(|(name, given)| given.then_some(name));
    match misplaced {
        Some(name) => Err(unknown_option(name)),
        None => Ok(()),
    }
}

fn unknown_option(raw_name: &str) -> ParseError {
    // The missing closing `"'` copies Node's message byte for byte.
    ParseError(format!(
        "Unknown option '{raw_name}'. To specify a positional argument starting with a '-', place it at the end of the command after '--', as in '-- {}",
        json_quote(raw_name)
    ))
}

fn find(name: &str) -> Option<&'static OptionSpec> {
    OPTIONS.iter().find(|spec| spec.name == name)
}

fn kind_of(name: &str) -> Option<Kind> {
    find(name).map(|spec| spec.kind)
}

fn long_name_for_short(short: char) -> String {
    OPTIONS
        .iter()
        .find(|spec| spec.short == Some(short))
        .map_or_else(|| short.to_string(), |spec| spec.name.to_string())
}

fn take_value_if_string(name: &str, remaining: &mut VecDeque<String>) -> Option<String> {
    if kind_of(name) == Some(Kind::String) {
        remaining.pop_front()
    } else {
        None
    }
}

fn long_token(long: &str, remaining: &mut VecDeque<String>) -> Token {
    // Node treats the token as `--name=value` only when an '=' follows the first name character,
    // then splits at the first '=': `--=x` is an option named `=x`, `--=a=b` one with an empty name.
    let has_inline_value = long.chars().skip(1).any(|c| c == '=');
    match long.find('=').filter(|_| has_inline_value) {
        Some(index) => Token {
            name: long[..index].to_string(),
            raw_name: format!("--{}", &long[..index]),
            value: Some(long[index + 1..].to_string()),
            inline_value: true,
        },
        None => Token {
            name: long.to_string(),
            raw_name: format!("--{long}"),
            value: take_value_if_string(long, remaining),
            inline_value: false,
        },
    }
}

fn is_short_group(shorts: &str) -> bool {
    let mut chars = shorts.chars();
    let first = chars.next();
    chars.next().is_some()
        && first.is_some_and(|c| kind_of(&long_name_for_short(c)) != Some(Kind::String))
}

fn expand_short_group(shorts: &str, remaining: &mut VecDeque<String>) {
    let mut expanded = Vec::new();
    for (index, c) in shorts.char_indices() {
        let rest = &shorts[index + c.len_utf8()..];
        if kind_of(&long_name_for_short(c)) == Some(Kind::String) && !rest.is_empty() {
            expanded.push(format!("-{c}{rest}"));
            break;
        }
        expanded.push(format!("-{c}"));
    }
    for arg in expanded.into_iter().rev() {
        remaining.push_front(arg);
    }
}

fn short_token(shorts: &str, remaining: &mut VecDeque<String>) -> Token {
    let mut chars = shorts.chars();
    let short = chars.next().unwrap_or_default();
    let rest = chars.as_str();
    let name = long_name_for_short(short);
    let (value, inline_value) = if rest.is_empty() {
        (take_value_if_string(&name, remaining), false)
    } else {
        (Some(rest.to_string()), true)
    };
    Token {
        name,
        raw_name: format!("-{short}"),
        value,
        inline_value,
    }
}

fn check(token: &Token) -> Result<&'static OptionSpec, ParseError> {
    let Some(spec) = find(&token.name) else {
        return Err(unknown_option(&token.raw_name));
    };
    let label = match spec.short {
        Some(short) => format!("-{short}, --{}", spec.name),
        None => format!("--{}", spec.name),
    };
    match (spec.kind, &token.value) {
        (Kind::String, None) => Err(ParseError(format!(
            "Option '{label} <value>' argument missing"
        ))),
        (Kind::Boolean, Some(_)) => Err(ParseError(format!(
            "Option '{label}' does not take an argument"
        ))),
        (Kind::String, Some(value))
            if !token.inline_value && value.len() > 1 && value.starts_with('-') =>
        {
            Err(ambiguous(token))
        }
        _ => Ok(spec),
    }
}

fn ambiguous(token: &Token) -> ParseError {
    let raw = &token.raw_name;
    let example = if raw.starts_with("--") {
        format!("'{raw}=-XYZ'")
    } else {
        format!("'--{}=-XYZ' or '{raw}-XYZ'", token.name)
    };
    ParseError(format!(
        "Option '{raw}' argument is ambiguous.\nDid you forget to specify the option argument for '{raw}'?\nTo specify an option argument starting with a dash use {example}."
    ))
}

fn json_quote(text: &str) -> String {
    let mut quoted = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => quoted.push_str("\\\""),
            '\\' => quoted.push_str("\\\\"),
            '\n' => quoted.push_str("\\n"),
            '\r' => quoted.push_str("\\r"),
            '\t' => quoted.push_str("\\t"),
            '\u{08}' => quoted.push_str("\\b"),
            '\u{0c}' => quoted.push_str("\\f"),
            c if c < ' ' => quoted.push_str(&format!("\\u{:04x}", u32::from(c))),
            c => quoted.push(c),
        }
    }
    quoted.push('"');
    quoted
}
