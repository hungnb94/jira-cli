use std::collections::BTreeSet;

use serde_json::Value;

use crate::adf::{is_doc, to_markdown};
use crate::render::{as_markdown, json_text};

/// The parts of an object that name it, in order of preference.
const NAME_KEYS: [&str; 4] = ["displayName", "name", "value", "key"];

/// The value of a Jira field as text.
pub fn field_text(value: &Value, notes: &mut BTreeSet<String>) -> String {
    shown_text(value, false, notes)
}

/// Like `field_text`, but a document stays ADF when `adf` asks for it.
pub fn shown_text(value: &Value, adf: bool, notes: &mut BTreeSet<String>) -> String {
    match value {
        Value::Null => "none".to_string(),
        Value::String(text) => text.clone(),
        Value::Array(items) => items
            .iter()
            .map(|item| shown_text(item, adf, notes))
            .collect::<Vec<_>>()
            .join(", "),
        _ if is_doc(value) && adf => json_text(value),
        _ if is_doc(value) => {
            let markdown = to_markdown(value);
            notes.extend(markdown.notes);
            markdown.text
        }
        Value::Object(entries) => NAME_KEYS
            .iter()
            .filter_map(|key| entries.get(*key))
            .find(|named| !named.is_null())
            .map_or_else(
                || compact_json(value, adf, notes),
                |named| {
                    let name = shown_text(named, adf, notes);
                    // A cascading select holds the picked option of the next level in `child`.
                    match entries.get("child").filter(|child| !child.is_null()) {
                        Some(child) => format!("{name} > {}", shown_text(child, adf, notes)),
                        None => name,
                    }
                },
            ),
        other => other.to_string(),
    }
}

/// A value on one line of JSON, with its documents as Markdown unless `adf` keeps them.
pub fn compact_json(value: &Value, adf: bool, notes: &mut BTreeSet<String>) -> String {
    if adf {
        value.to_string()
    } else {
        as_markdown(value, notes).to_string()
    }
}
