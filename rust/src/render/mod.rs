pub mod fields;

use std::collections::BTreeSet;

use serde::Serialize;
use serde_json::Value;

use crate::adf::{is_doc, to_markdown};
use crate::api::request::ApiRequest;
use crate::ctx::Ctx;
use crate::safe_name::printable;

/// Indented JSON that cannot drive the terminal: serde_json leaves U+007F to U+009F as they are,
/// and they can only occur inside strings.
pub fn json_text(value: &impl Serialize) -> String {
    let text = serde_json::to_string_pretty(value).unwrap_or_default();
    let mut safe = String::with_capacity(text.len());
    for c in text.chars() {
        if ('\u{7f}'..='\u{9f}').contains(&c) {
            safe.push_str(&format!("\\u{:04x}", u32::from(c)));
        } else {
            safe.push(c);
        }
    }
    safe
}

/// The string in `value`, or nothing when it holds none.
pub fn string_of(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_string()
}

/// The items of `value`, none when it is not an array.
pub fn array_of(value: &Value) -> &[Value] {
    value.as_array().map(Vec::as_slice).unwrap_or_default()
}

/// One line that cannot drive the terminal.
pub fn line(ctx: &mut Ctx, text: &str) {
    let _ = writeln!(ctx.out, "{}", printable(text));
}

/// Several lines; only newlines and tabs survive among the control characters.
pub fn text(ctx: &mut Ctx, text: &str) {
    let lines: Vec<String> = text
        .replace("\r\n", "\n")
        .split('\n')
        .map(|line| {
            line.split('\t')
                .map(printable)
                .collect::<Vec<_>>()
                .join("\t")
        })
        .collect();
    let _ = writeln!(ctx.out, "{}", lines.join("\n"));
}

/// Text for one column: line breaks and tabs become spaces so that the columns hold.
pub fn cell(text: &str) -> String {
    printable(&text.replace("\r\n", " ").replace(['\n', '\t'], " "))
}

/// One line of tab separated columns.
pub fn row(ctx: &mut Ctx, cells: &[String]) {
    let cells: Vec<String> = cells.iter().map(|text| cell(text)).collect();
    let _ = writeln!(ctx.out, "{}", cells.join("\t"));
}

/// Indented JSON, with every document in it as Markdown unless `adf` asks to keep them.
pub fn json(ctx: &mut Ctx, value: &Value, adf: bool) {
    let mut notes = BTreeSet::new();
    let text = if adf {
        json_text(value)
    } else {
        json_text(&as_markdown(value, &mut notes))
    };
    let _ = writeln!(ctx.out, "{text}");
    warn_notes(ctx, &notes);
}

fn as_markdown(value: &Value, notes: &mut BTreeSet<String>) -> Value {
    match value {
        _ if is_doc(value) => {
            let markdown = to_markdown(value);
            notes.extend(markdown.notes);
            Value::String(markdown.text)
        }
        Value::Array(items) => items.iter().map(|item| as_markdown(item, notes)).collect(),
        Value::Object(entries) => Value::Object(
            entries
                .iter()
                .map(|(name, entry)| (name.clone(), as_markdown(entry, notes)))
                .collect(),
        ),
        other => other.clone(),
    }
}

/// Says once that editing what was printed would lose content.
pub fn warn_notes(ctx: &mut Ctx, notes: &BTreeSet<String>) {
    if notes.is_empty() {
        return;
    }
    let names: Vec<&str> = notes.iter().map(String::as_str).collect();
    let warning = format!(
        "warning: some content has no Markdown form ({}); use --json --adf before editing it",
        names.join(", ")
    );
    let _ = writeln!(ctx.err, "{}", printable(&warning));
}

/// What a write would send.
pub fn dry_run(ctx: &mut Ctx, request: &ApiRequest) {
    let _ = writeln!(ctx.out, "{} {}", request.method.as_str(), request.target());
    if let Some(body) = &request.body {
        let _ = writeln!(ctx.out, "{}", json_text(body));
    }
}
