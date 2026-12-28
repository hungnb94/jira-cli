//! Reads what the user hands a command: flag values, files and stdin.

use std::fs;
use std::io::Read;
use std::ops::RangeInclusive;

use serde_json::{Map, Value, json};

use crate::adf::{from_markdown, is_doc};
use crate::args::{OptionSpec, ParsedArgs, flag, value};
use crate::cli_error::CliError;
use crate::ctx::Ctx;

/// The options of a command that takes rich text.
pub const BODY: [OptionSpec; 3] = [value("body"), value("body-file"), flag("adf")];

/// Every option that reads stdin when it is given `-`.
const STDIN_OPTIONS: [&str; 4] = ["body-file", "fields-json", "update-json", "history-json"];
const DEFAULT_LIMIT: u32 = 50;
const MAX_LIMIT: u32 = 100;

fn usage(message: &str) -> CliError {
    CliError::Usage(message.to_string())
}

/// The operand at `index`, which `name` calls it in the usage.
pub fn operand<'a>(args: &'a ParsedArgs, index: usize, name: &str) -> Result<&'a str, CliError> {
    args.operands()
        .get(index)
        .map(String::as_str)
        .ok_or_else(|| usage(&format!("Missing {name}")))
}

/// The value of a flag that the command cannot do without.
pub fn required<'a>(args: &'a ParsedArgs, option: &str) -> Result<&'a str, CliError> {
    args.value(option)
        .ok_or_else(|| usage(&format!("Missing --{option}")))
}

/// The content of a file, or of stdin for `-`.
fn source(args: &ParsedArgs, ctx: &mut Ctx, path: &str) -> Result<String, CliError> {
    if path != "-" {
        return fs::read_to_string(path)
            .map_err(|error| CliError::Failed(format!("cannot read {path}: {error}")));
    }
    let readers = STDIN_OPTIONS
        .iter()
        .filter(|option| args.value(option) == Some("-"))
        .count();
    if readers > 1 {
        return Err(usage("only one option can read stdin"));
    }
    let mut text = String::new();
    ctx.input
        .read_to_string(&mut text)
        .map_err(|error| CliError::Failed(format!("cannot read stdin: {error}")))?;
    Ok(text)
}

/// The rich text of `--body` or `--body-file` as ADF.
pub fn body(args: &ParsedArgs, ctx: &mut Ctx) -> Result<Option<Value>, CliError> {
    let text = match (args.value("body"), args.value("body-file")) {
        (Some(_), Some(_)) => return Err(usage("--body and --body-file cannot be used together")),
        (Some(text), None) => text.to_string(),
        (None, Some(path)) => source(args, ctx, path)?,
        (None, None) => return Ok(None),
    };
    if !args.has("adf") {
        return Ok(Some(from_markdown(&text)));
    }
    serde_json::from_str(&text)
        .ok()
        .filter(|doc: &Value| is_doc(doc) && doc["version"] == 1)
        .map(Some)
        .ok_or_else(|| {
            CliError::Failed(
                "the body is not an ADF document (type \"doc\", version 1, a content array)"
                    .to_string(),
            )
        })
}

/// The JSON object in the file that `option` names.
pub fn json_object(
    args: &ParsedArgs,
    ctx: &mut Ctx,
    option: &str,
) -> Result<Option<Map<String, Value>>, CliError> {
    let Some(path) = args.value(option) else {
        return Ok(None);
    };
    let text = source(args, ctx, path)?;
    match serde_json::from_str(&text) {
        Ok(Value::Object(object)) => Ok(Some(object)),
        Ok(_) => Err(CliError::Failed(format!(
            "--{option} must hold a JSON object"
        ))),
        Err(error) => Err(CliError::Failed(format!(
            "--{option}: invalid JSON: {error}"
        ))),
    }
}

pub fn limit(args: &ParsedArgs) -> Result<u32, CliError> {
    let Some(text) = args.value("limit") else {
        return Ok(DEFAULT_LIMIT);
    };
    text.parse()
        .ok()
        .filter(|limit| (1..=MAX_LIMIT).contains(limit))
        .ok_or_else(|| usage("--limit must be a number from 1 to 100"))
}

pub fn start_at(args: &ParsedArgs) -> Result<u64, CliError> {
    args.value("start-at").map_or(Ok(0), |text| {
        text.parse()
            .map_err(|_| usage("--start-at must be a number from 0"))
    })
}

/// `group:<name>` or `role:<name>`, split at the first colon.
pub fn visibility(args: &ParsedArgs) -> Result<Option<Value>, CliError> {
    let Some(text) = args.value("visibility") else {
        return Ok(None);
    };
    match text.split_once(':') {
        Some((kind @ ("group" | "role"), name)) if !name.is_empty() => {
            Ok(Some(json!({"type": kind, "value": name})))
        }
        _ => Err(usage("--visibility must be group:<name> or role:<name>")),
    }
}

/// A number written with exactly `width` digits.
fn number(text: &str, width: usize, range: RangeInclusive<u32>) -> Option<&str> {
    let digits = text.len() == width && text.bytes().all(|byte| byte.is_ascii_digit());
    (digits && range.contains(&text.parse().ok()?)).then_some(text)
}

/// `Z`, `+HH:MM` or `+HHMM` as Jira writes it, `+HHMM`, with what comes before it.
fn split_zone(text: &str) -> Option<(&str, String)> {
    if let Some(rest) = text.strip_suffix('Z') {
        return Some((rest, "+0000".to_string()));
    }
    let (rest, zone) = text.split_at(text.rfind(['+', '-'])?);
    let (sign, offset) = zone.split_at(1);
    let (hours, minutes) = match offset.split_once(':') {
        Some(parts) => parts,
        None => offset.split_at_checked(2)?,
    };
    let hours = number(hours, 2, 0..=23)?;
    let minutes = number(minutes, 2, 0..=59)?;
    Some((rest, format!("{sign}{hours}{minutes}")))
}

fn jira_time(text: &str) -> Option<String> {
    let (local, zone) = split_zone(text)?;
    let (date, time) = local.split_once('T')?;
    let mut date_parts = date.split('-');
    let year = number(date_parts.next()?, 4, 0..=9999)?;
    let month = number(date_parts.next()?, 2, 1..=12)?;
    let day = number(date_parts.next()?, 2, 1..=31)?;
    let mut time_parts = time.split(':');
    let hour = number(time_parts.next()?, 2, 0..=23)?;
    let minute = number(time_parts.next()?, 2, 0..=59)?;
    let seconds = time_parts.next().unwrap_or("00");
    let (second, millis) = seconds.split_once('.').unwrap_or((seconds, "000"));
    let second = number(second, 2, 0..=59)?;
    let millis = number(millis, 3, 0..=999)?;
    if date_parts.next().is_some() || time_parts.next().is_some() {
        return None;
    }
    Some(format!(
        "{year}-{month}-{day}T{hour}:{minute}:{second}.{millis}{zone}"
    ))
}

/// The start of a worklog in the only form Jira accepts.
pub fn started(text: &str) -> Result<String, CliError> {
    jira_time(text).ok_or_else(|| usage("--started must look like 2026-12-28T09:00+07:00"))
}
