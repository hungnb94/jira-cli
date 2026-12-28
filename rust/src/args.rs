use std::collections::VecDeque;
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    String,
    Boolean,
}

#[derive(Clone, Copy)]
pub struct OptionSpec {
    pub name: &'static str,
    pub short: Option<char>,
    pub kind: Kind,
}

/// An option that takes a value.
pub const fn value(name: &'static str) -> OptionSpec {
    OptionSpec {
        name,
        short: None,
        kind: Kind::String,
    }
}

pub const fn flag(name: &'static str) -> OptionSpec {
    OptionSpec {
        name,
        short: None,
        kind: Kind::Boolean,
    }
}

/// Accepted by every command and by a line with no command.
pub const ROOT: &[OptionSpec] = &[
    OptionSpec {
        name: "help",
        short: Some('h'),
        kind: Kind::Boolean,
    },
    OptionSpec {
        name: "version",
        short: Some('V'),
        kind: Kind::Boolean,
    },
];

#[derive(Debug, Default, PartialEq, Eq)]
pub struct ParsedArgs {
    /// Includes the words of the command itself.
    pub positionals: Vec<String>,
    /// How many of `positionals` name the command; dispatch sets it.
    pub command_len: usize,
    values: Vec<(&'static str, Option<String>)>,
}

impl ParsedArgs {
    pub fn has(&self, name: &str) -> bool {
        self.values.iter().any(|(given, _)| *given == name)
    }

    /// A repeated option keeps its last value.
    pub fn value(&self, name: &str) -> Option<&str> {
        self.values
            .iter()
            .rev()
            .find(|(given, _)| *given == name)
            .and_then(|(_, value)| value.as_deref())
    }

    pub fn operands(&self) -> &[String] {
        self.positionals.get(self.command_len..).unwrap_or_default()
    }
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

fn with_root<'a>(options: impl IntoIterator<Item = &'a OptionSpec>) -> Vec<&'a OptionSpec> {
    options.into_iter().chain(ROOT).collect()
}

fn scan(argv: &[String], known: &[&OptionSpec]) -> (Vec<Token>, Vec<String>) {
    let mut tokens = Vec::new();
    let mut positionals = Vec::new();
    let mut remaining: VecDeque<String> = argv.iter().cloned().collect();
    while let Some(arg) = remaining.pop_front() {
        if arg == "--" {
            positionals.extend(remaining.drain(..));
            break;
        }
        let token = if let Some(long) = arg.strip_prefix("--") {
            long_token(long, &mut remaining, known)
        } else if let Some(shorts) = arg.strip_prefix('-').filter(|shorts| !shorts.is_empty()) {
            if is_short_group(shorts, known) {
                expand_short_group(shorts, &mut remaining, known);
                continue;
            }
            short_token(shorts, &mut remaining, known)
        } else {
            positionals.push(arg);
            continue;
        };
        tokens.push(token);
    }
    (tokens, positionals)
}

/// Mirrors Node's `util.parseArgs` in strict mode with positionals allowed, including its error
/// messages, so both builds reject the same command lines with the same text.
pub fn parse(argv: &[String], options: &[OptionSpec]) -> Result<ParsedArgs, ParseError> {
    let known = with_root(options);
    let (tokens, positionals) = scan(argv, &known);
    let mut values = Vec::new();
    for token in tokens {
        let spec = check(&token, &known)?;
        values.push((spec.name, token.value));
    }
    Ok(ParsedArgs {
        positionals,
        command_len: 0,
        values,
    })
}

/// The positionals alone, to find the command before its options are known. `known` holds the
/// options of every command, so that an option value is not taken for a command word.
pub fn words(argv: &[String], known: &[&OptionSpec]) -> Vec<String> {
    scan(argv, &with_root(known.iter().copied())).1
}

fn unknown_option(raw_name: &str) -> ParseError {
    // The missing closing `"'` copies Node's message byte for byte.
    ParseError(format!(
        "Unknown option '{raw_name}'. To specify a positional argument starting with a '-', place it at the end of the command after '--', as in '-- {}",
        json_quote(raw_name)
    ))
}

fn find<'a>(name: &str, known: &[&'a OptionSpec]) -> Option<&'a OptionSpec> {
    known.iter().copied().find(|spec| spec.name == name)
}

fn kind_of(name: &str, known: &[&OptionSpec]) -> Option<Kind> {
    find(name, known).map(|spec| spec.kind)
}

fn long_name_for_short(short: char, known: &[&OptionSpec]) -> String {
    known
        .iter()
        .find(|spec| spec.short == Some(short))
        .map_or_else(|| short.to_string(), |spec| spec.name.to_string())
}

fn take_value_if_string(
    name: &str,
    remaining: &mut VecDeque<String>,
    known: &[&OptionSpec],
) -> Option<String> {
    if kind_of(name, known) == Some(Kind::String) {
        remaining.pop_front()
    } else {
        None
    }
}

fn long_token(long: &str, remaining: &mut VecDeque<String>, known: &[&OptionSpec]) -> Token {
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
            value: take_value_if_string(long, remaining, known),
            inline_value: false,
        },
    }
}

fn is_short_group(shorts: &str, known: &[&OptionSpec]) -> bool {
    let mut chars = shorts.chars();
    let first = chars.next();
    chars.next().is_some()
        && first
            .is_some_and(|c| kind_of(&long_name_for_short(c, known), known) != Some(Kind::String))
}

fn expand_short_group(shorts: &str, remaining: &mut VecDeque<String>, known: &[&OptionSpec]) {
    let mut expanded = Vec::new();
    for (index, c) in shorts.char_indices() {
        let rest = &shorts[index + c.len_utf8()..];
        if kind_of(&long_name_for_short(c, known), known) == Some(Kind::String) && !rest.is_empty()
        {
            expanded.push(format!("-{c}{rest}"));
            break;
        }
        expanded.push(format!("-{c}"));
    }
    for arg in expanded.into_iter().rev() {
        remaining.push_front(arg);
    }
}

fn short_token(shorts: &str, remaining: &mut VecDeque<String>, known: &[&OptionSpec]) -> Token {
    let mut chars = shorts.chars();
    let short = chars.next().unwrap_or_default();
    let rest = chars.as_str();
    let name = long_name_for_short(short, known);
    let (value, inline_value) = if rest.is_empty() {
        (take_value_if_string(&name, remaining, known), false)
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

fn check<'a>(token: &Token, known: &[&'a OptionSpec]) -> Result<&'a OptionSpec, ParseError> {
    let Some(spec) = find(&token.name, known) else {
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
