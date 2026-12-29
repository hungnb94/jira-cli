use jira::adf::{from_markdown, to_markdown};
use serde_json::{Value, json};

fn doc(blocks: Value) -> Value {
    json!({"type": "doc", "version": 1, "content": blocks})
}

fn text(text: &str) -> Value {
    json!({"type": "text", "text": text})
}

fn marked(text: &str, marks: &[&str]) -> Value {
    let marks: Vec<Value> = marks.iter().map(|mark| json!({"type": mark})).collect();
    json!({"type": "text", "text": text, "marks": marks})
}

fn linked(text: &str, href: &str) -> Value {
    json!({"type": "text", "text": text, "marks": [{"type": "link", "attrs": {"href": href}}]})
}

fn paragraph(content: Value) -> Value {
    json!({"type": "paragraph", "content": content})
}

fn words(value: &str) -> Value {
    paragraph(json!([text(value)]))
}

fn item(content: Value) -> Value {
    json!({"type": "listItem", "content": content})
}

fn bullets(items: Value) -> Value {
    json!({"type": "bulletList", "content": items})
}

fn ordered(order: u64, items: Value) -> Value {
    json!({"type": "orderedList", "attrs": {"order": order}, "content": items})
}

fn assert_round_trip(blocks: Value) {
    let original = doc(blocks);
    let markdown = to_markdown(&original);
    assert!(markdown.notes.is_empty(), "{:?}", markdown.notes);
    assert_eq!(from_markdown(&markdown.text), original, "{}", markdown.text);
}

fn parsed(markdown: &str) -> Value {
    from_markdown(markdown)["content"].clone()
}

#[test]
fn paragraphs_headings_and_marks_round_trip() {
    let headings: Vec<Value> = (1..=6)
        .map(
            |level| json!({"type": "heading", "attrs": {"level": level}, "content": [text("T #")]}),
        )
        .collect();
    assert_round_trip(Value::Array(headings));
    assert_round_trip(json!([
        words("first"),
        paragraph(json!([
            marked("bold ", &["strong"]),
            marked("both", &["strong", "em"]),
            text(" plain "),
            marked("gone", &["strike"]),
            text(" "),
            marked("a ` b", &["code"]),
            text(" "),
            marked("Note:", &["strong"]),
            text("x "),
            linked("here", "https://x.io/a_(b)?c=1&d=2"),
            text(" wow!"),
            linked("there", "https://x.io"),
        ])),
        paragraph(json!([
            {"type": "text", "text": "both", "marks": [
                {"type": "link", "attrs": {"href": "https://x.io"}},
                {"type": "strong"},
            ]},
        ])),
    ]));
}

#[test]
fn special_characters_round_trip() {
    assert_round_trip(json!([
        words("# one"),
        words("> two"),
        words("- three"),
        words("+ four"),
        words("5. five"),
        words("6) six"),
        words("a*b `c` [d](e) ![f] ~g~ ~~h~~ i_j _k_ <br> <http://x> &amp; &#35; \\ | end"),
        paragraph(json!([text("title"), {"type": "hardBreak"}, text("===")])),
    ]));
}

#[test]
fn lists_nest_three_levels_and_stay_apart() {
    let third = ordered(3, json!([item(json!([words("c")]))]));
    let second = ordered(1, json!([item(json!([words("b"), third]))]));
    assert_round_trip(json!([
        bullets(json!([
            item(json!([words("a"), second])),
            item(json!([words("d")]))
        ])),
        bullets(json!([item(json!([words("e")]))])),
        ordered(1, json!([item(json!([words("f")]))])),
        ordered(7, json!([item(json!([words("g")]))])),
    ]));
}

#[test]
fn quotes_rules_breaks_code_and_tables_round_trip() {
    let cell = |kind: &str, content: Value| json!({"type": kind, "content": [paragraph(content)]});
    assert_round_trip(json!([
        {"type": "blockquote", "content": [words("a"), bullets(json!([item(json!([words("b")]))]))]},
        {"type": "rule"},
        paragraph(json!([text("one"), {"type": "hardBreak"}, text("two")])),
        {"type": "heading", "attrs": {"level": 1}, "content": [
            text("x"), {"type": "hardBreak"}, text("y"),
        ]},
        {"type": "codeBlock", "attrs": {"language": "rust"}, "content": [text("```\nfn x() {}\n\n```")]},
        {"type": "codeBlock", "content": [text("plain\n")]},
        {"type": "table", "content": [
            {"type": "tableRow", "content": [
                cell("tableHeader", json!([text("h|1")])),
                cell("tableHeader", json!([marked("h2", &["code"])])),
            ]},
            {"type": "tableRow", "content": [
                cell("tableCell", json!([text("a"), {"type": "hardBreak"}, text("b")])),
                cell("tableCell", json!([marked("c|d", &["code"])])),
            ]},
        ]},
    ]));
}

#[test]
fn a_soft_break_is_a_space_and_an_image_is_a_link() {
    assert_eq!(
        parsed("a\nb ![logo](u.png) ![](v.png) <b>"),
        json!([paragraph(json!([
            text("a b "),
            linked("logo", "u.png"),
            text(" "),
            linked("v.png", "v.png"),
            text(" <b>"),
        ]))])
    );
}

#[test]
fn a_task_list_stays_text() {
    assert_eq!(
        parsed("- [ ] x"),
        json!([bullets(json!([item(json!([words("[ ] x")]))]))])
    );
}

#[test]
fn what_adf_cannot_nest_stays_as_text() {
    assert_eq!(
        parsed("> # h\n>\n> > deeper\n\n- ---"),
        json!([
            {"type": "blockquote", "content": [
                paragraph(json!([marked("h", &["strong"])])),
                words("> deeper"),
            ]},
            {"type": "rule"},
        ])
    );
    assert_eq!(
        parsed("- | a |\n  | - |"),
        json!([bullets(json!([item(json!([words("| a |")]))]))])
    );
}

#[test]
fn code_takes_no_other_mark_than_a_link_and_items_start_with_a_paragraph() {
    assert_eq!(
        parsed("**`x`**\n\n- ```\n  y\n  ```"),
        json!([
            paragraph(json!([marked("x", &["code"])])),
            bullets(json!([item(json!([
                {"type": "paragraph"},
                {"type": "codeBlock", "content": [text("y")]},
            ]))])),
        ])
    );
}

#[test]
fn empty_input_is_an_empty_document() {
    assert_eq!(from_markdown(""), doc(json!([])));
}
