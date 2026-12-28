use std::collections::BTreeSet;

use serde_json::Value;

use crate::adf::{is_doc, to_markdown};

/// The parts of an object that name it, in order of preference.
const NAME_KEYS: [&str; 4] = ["displayName", "name", "value", "key"];

/// The value of a Jira field as text.
pub fn field_text(value: &Value, notes: &mut BTreeSet<String>) -> String {
    match value {
        Value::Null => "none".to_string(),
        Value::String(text) => text.clone(),
        Value::Array(items) => items
            .iter()
            .map(|item| field_text(item, notes))
            .collect::<Vec<_>>()
            .join(", "),
        _ if is_doc(value) => {
            let markdown = to_markdown(value);
            notes.extend(markdown.notes);
            markdown.text
        }
        Value::Object(entries) => NAME_KEYS
            .iter()
            .filter_map(|key| entries.get(*key))
            .find(|named| !named.is_null())
            .map_or_else(|| value.to_string(), |named| field_text(named, notes)),
        other => other.to_string(),
    }
}
