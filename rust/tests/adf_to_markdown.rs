use jira::adf::{is_doc, to_markdown};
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

/// The Markdown of the blocks, which must need no notes.
fn plain(blocks: Value) -> String {
    let markdown = to_markdown(&doc(blocks));
    assert!(markdown.notes.is_empty(), "{:?}", markdown.notes);
    markdown.text
}

fn noted(blocks: Value) -> (String, Vec<String>) {
    let markdown = to_markdown(&doc(blocks));
    (markdown.text, markdown.notes.into_iter().collect())
}

#[test]
fn a_document_has_the_doc_type_and_a_content_array() {
    assert!(is_doc(&doc(json!([]))));
    for value in [json!({"type": "doc"}), json!({"content": []}), json!("doc")] {
        assert!(!is_doc(&value), "{value}");
    }
}

#[test]
fn headings_paragraphs_and_marks() {
    let blocks = json!([
        {"type": "heading", "attrs": {"level": 2}, "content": [text("Title")]},
        paragraph(json!([
            marked("bold", &["strong"]),
            text(" "),
            marked("slanted", &["em"]),
            text(" "),
            marked("gone", &["strike"]),
            text(" "),
            marked("a`b", &["code"]),
            text(" "),
            linked("here", "https://x.io/a"),
        ])),
    ]);
    assert_eq!(
        plain(blocks),
        "## Title\n\n**bold** *slanted* ~~gone~~ ``a`b`` [here](https://x.io/a)"
    );
}

#[test]
fn a_mark_shared_by_neighbours_stays_open_and_spaces_stay_outside() {
    let blocks = json!([paragraph(json!([
        marked("bold ", &["strong"]),
        marked("both", &["strong", "em"]),
        marked(" end ", &["strong"]),
        text("after"),
    ]))]);
    assert_eq!(plain(blocks), "**bold *both* end** after");
}

#[test]
fn a_delimiter_between_punctuation_and_a_letter_still_works() {
    let blocks = json!([paragraph(json!([marked("Note:", &["strong"]), text("x"),]))]);
    assert_eq!(plain(blocks), "**Note:**&#x78;");
}

#[test]
fn text_that_looks_like_markdown_is_escaped() {
    let blocks = json!([
        words("# not a heading"),
        words("1. not a list"),
        words("a*b [c] snake_case _x_ <b> &amp; 1 < 2 ~y~"),
    ]);
    assert_eq!(
        plain(blocks),
        "\\# not a heading\n\n1\\. not a list\n\n\
         a\\*b \\[c\\] snake_case \\_x\\_ \\<b> \\&amp; 1 < 2 \\~y\\~"
    );
}

#[test]
fn nested_lists_are_indented_by_their_marker_and_neighbours_switch_markers() {
    let nested = json!({"type": "orderedList", "attrs": {"order": 1}, "content": [
        item(json!([words("two"), {"type": "bulletList", "content": [item(json!([words("three")]))]}])),
    ]});
    let blocks = json!([
        {"type": "bulletList", "content": [item(json!([words("one"), nested]))]},
        {"type": "bulletList", "content": [item(json!([words("next")]))]},
    ]);
    assert_eq!(plain(blocks), "- one\n  1. two\n     - three\n\n* next");
}

#[test]
fn quotes_rules_breaks_and_code_blocks() {
    let blocks = json!([
        {"type": "blockquote", "content": [words("a"), words("b")]},
        {"type": "rule"},
        paragraph(json!([text("one"), {"type": "hardBreak"}, text("two")])),
        {"type": "codeBlock", "attrs": {"language": "md"}, "content": [text("```\nx\n```")]},
    ]);
    assert_eq!(
        plain(blocks),
        "> a\n>\n> b\n\n---\n\none\\\ntwo\n\n````md\n```\nx\n```\n````"
    );
}

#[test]
fn a_plain_table_is_a_gfm_table() {
    let cell = |kind: &str, value: &str| json!({"type": kind, "content": [words(value)]});
    let blocks = json!([{"type": "table", "content": [
        {"type": "tableRow", "content": [cell("tableHeader", "h1"), cell("tableHeader", "h2")]},
        {"type": "tableRow", "content": [cell("tableCell", "a|b"), cell("tableCell", "c")]},
    ]}]);
    assert_eq!(plain(blocks), "| h1 | h2 |\n| --- | --- |\n| a\\|b | c |");
}

#[test]
fn a_table_gfm_cannot_hold_is_kept_with_a_note() {
    let blocks = json!([{"type": "table", "content": [
        {"type": "tableRow", "content": [
            {"type": "tableCell", "attrs": {"colspan": 2}, "content": [words("a"), words("b")]},
        ]},
    ]}]);
    assert_eq!(
        noted(blocks),
        (
            "|  |\n| --- |\n| a<br>b |".to_string(),
            vec!["table".to_string()]
        )
    );
}

#[test]
fn inline_content_without_a_markdown_form_becomes_a_note() {
    let blocks = json!([paragraph(json!([
        {"type": "mention", "attrs": {"id": "1", "text": "@An"}},
        text(" "),
        {"type": "emoji", "attrs": {"shortName": ":smile:"}},
        text(" "),
        {"type": "date", "attrs": {"timestamp": "1798416000000"}},
        text(" "),
        {"type": "status", "attrs": {"text": "DONE"}},
        text(" "),
        {"type": "inlineCard", "attrs": {"url": "https://x.io/1"}},
        text(" "),
        {"type": "mediaInline", "attrs": {"id": "abc", "alt": "trace.log"}},
        text(" "),
        marked("under", &["underline"]),
    ]))]);
    let (markdown, notes) = noted(blocks);
    assert_eq!(
        markdown,
        "@An :smile: [date: 2026-12-28] [status: DONE] https://x.io/1 [file: trace.log] under"
    );
    assert_eq!(
        notes,
        [
            "date",
            "emoji",
            "inlineCard",
            "mediaInline",
            "mention",
            "status",
            "underline"
        ]
    );
}

#[test]
fn blocks_without_a_markdown_form_keep_their_content() {
    let blocks = json!([
        {"type": "mediaSingle", "content": [{"type": "media", "attrs": {"id": "i1", "alt": "login.png"}}]},
        {"type": "panel", "attrs": {"panelType": "info"}, "content": [words("careful")]},
        {"type": "expand", "attrs": {"title": "More"}, "content": [words("inside")]},
        {"type": "taskList", "content": [
            {"type": "taskItem", "attrs": {"state": "DONE"}, "content": [text("shipped")]},
            {"type": "taskItem", "attrs": {"state": "TODO"}, "content": [text("docs")]},
        ]},
        {"type": "decisionList", "content": [
            {"type": "decisionItem", "attrs": {"state": "DECIDED"}, "content": [text("go")]},
        ]},
        {"type": "layoutSection", "content": [
            {"type": "layoutColumn", "content": [words("left")]},
            {"type": "layoutColumn", "content": [words("right")]},
        ]},
        {"type": "extension", "attrs": {"extensionKey": "toc"}},
        {"type": "mystery", "content": [words("still here")]},
    ]);
    let (markdown, notes) = noted(blocks);
    assert_eq!(
        markdown,
        "[image: login.png]\n\n> [panel: info]\n>\n> careful\n\n[expand: More]\n\ninside\n\n\
         - [x] shipped\n- [ ] docs\n\n* [decision: DECIDED] go\n\nleft\n\nright\n\n\
         [extension: toc]\n\n[mystery]\n\nstill here"
    );
    assert_eq!(
        notes,
        [
            "decisionList",
            "expand",
            "extension",
            "layoutSection",
            "media",
            "mystery",
            "panel",
            "taskList"
        ]
    );
}

#[test]
fn marks_on_blocks_are_noted() {
    let aligned = |mut block: Value| {
        block["marks"] = json!([{"type": "alignment", "attrs": {"align": "center"}}]);
        block
    };
    for block in [
        aligned(words("a")),
        aligned(json!({"type": "heading", "attrs": {"level": 1}, "content": [text("a")]})),
        json!({"type": "table", "content": [{"type": "tableRow", "content": [
            {"type": "tableHeader", "content": [aligned(words("a"))]},
        ]}]}),
    ] {
        assert_eq!(noted(json!([block])).1, ["alignment"], "{block}");
    }
}

#[test]
fn table_attributes_that_markdown_loses_are_noted_and_defaults_are_not() {
    let table = |numbered: bool, cell: Value| {
        json!([{
            "type": "table",
            "attrs": {"isNumberColumnEnabled": numbered, "layout": "default", "localId": "t1"},
            "content": [{"type": "tableRow", "content": [
                {"type": "tableHeader", "attrs": cell, "content": [words("a")]},
            ]}],
        }])
    };
    let usual = json!({"colspan": 1, "rowspan": 1, "colwidth": [120]});
    assert_eq!(plain(table(false, usual.clone())), "| a |\n| --- |");
    assert_eq!(noted(table(true, usual)).1, ["table"]);
    let colored = json!({"background": "#deebff"});
    assert_eq!(noted(table(false, colored)).1, ["table"]);
}
