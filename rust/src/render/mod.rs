use serde::Serialize;

use crate::api::request::ApiRequest;
use crate::ctx::Ctx;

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

/// What a write would send.
pub fn dry_run(ctx: &mut Ctx, request: &ApiRequest) {
    let _ = writeln!(ctx.out, "{} {}", request.method.as_str(), request.target());
    if let Some(body) = &request.body {
        let _ = writeln!(ctx.out, "{}", json_text(body));
    }
}
