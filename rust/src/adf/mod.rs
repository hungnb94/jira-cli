//! Conversion between the Atlassian Document Format and Markdown.

mod date;
mod from_markdown;
mod to_markdown;

use serde_json::Value;

pub use from_markdown::from_markdown;
pub use to_markdown::{Markdown, to_markdown};

pub fn is_doc(value: &Value) -> bool {
    value["type"] == "doc" && value["content"].is_array()
}
