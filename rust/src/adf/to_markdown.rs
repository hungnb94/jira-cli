use std::collections::BTreeSet;

use serde_json::Value;

use super::date::utc_date;

/// The marks Markdown can express, outermost first. `code` is not among them because a code span
/// is always innermost.
const DELIMITED_MARKS: [&str; 4] = ["link", "strong", "em", "strike"];
const IMAGE_EXTENSIONS: [&str; 9] = [
    "png", "jpg", "jpeg", "gif", "webp", "svg", "bmp", "tif", "heic",
];

/// Markdown of a document and the kinds of content that only appear as notes in it.
pub struct Markdown {
    pub text: String,
    pub notes: BTreeSet<String>,
}

pub fn to_markdown(doc: &Value) -> Markdown {
    let mut writer = Writer {
        notes: BTreeSet::new(),
    };
    let text = writer.blocks(children(doc));
    Markdown {
        text,
        notes: writer.notes,
    }
}

/// Where inline content goes, which decides how a line break and a line start are written.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    Block,
    Heading,
    Cell,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ListStyle {
    Bullet,
    Ordered,
}

enum Piece {
    Text {
        text: String,
        marks: Vec<Value>,
    },
    Code {
        text: String,
        marks: Vec<Value>,
    },
    /// Already Markdown.
    Raw {
        text: String,
        marks: Vec<Value>,
    },
    Break,
}

impl Piece {
    fn marks(&self) -> &[Value] {
        match self {
            Self::Text { marks, .. } | Self::Code { marks, .. } | Self::Raw { marks, .. } => marks,
            Self::Break => &[],
        }
    }
}

fn kind(node: &Value) -> &str {
    node["type"].as_str().unwrap_or_default()
}

fn children(node: &Value) -> &[Value] {
    node["content"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
}

fn attr<'a>(node: &'a Value, name: &str) -> &'a str {
    node["attrs"][name].as_str().unwrap_or_default()
}

fn is_inline(node: &Value) -> bool {
    matches!(
        kind(node),
        "text"
            | "hardBreak"
            | "mention"
            | "emoji"
            | "date"
            | "status"
            | "inlineCard"
            | "inlineExtension"
            | "mediaInline"
    )
}

fn join_blocks(blocks: impl IntoIterator<Item = String>) -> String {
    blocks
        .into_iter()
        .filter(|block| !block.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
}

fn quote(text: &str) -> String {
    text.split('\n')
        .map(|line| {
            if line.is_empty() {
                ">".to_string()
            } else {
                format!("> {line}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn list_item(marker: &str, content: &str) -> String {
    if content.is_empty() {
        return marker.to_string();
    }
    let indent = " ".repeat(marker.len() + 1);
    let lines: Vec<String> = content
        .split('\n')
        .enumerate()
        .map(|(index, line)| match index {
            0 => format!("{marker} {line}"),
            _ if line.is_empty() => String::new(),
            _ => format!("{indent}{line}"),
        })
        .collect();
    lines.join("\n")
}

fn list_style(node: &Value) -> Option<ListStyle> {
    match kind(node) {
        "bulletList" | "taskList" | "decisionList" => Some(ListStyle::Bullet),
        "orderedList" => Some(ListStyle::Ordered),
        _ => None,
    }
}

fn list_start(node: &Value) -> u64 {
    node["attrs"]["order"].as_u64().unwrap_or(1)
}

fn longest_backtick_run(text: &str) -> usize {
    text.split(|c| c != '`').map(str::len).max().unwrap_or(0)
}

fn code_span(text: &str) -> String {
    let fence = "`".repeat(longest_backtick_run(text) + 1);
    let spaced = text.starts_with(' ') && text.ends_with(' ') && !text.trim().is_empty();
    let pad = if text.starts_with('`') || text.ends_with('`') || spaced {
        " "
    } else {
        ""
    };
    format!("{fence}{pad}{text}{pad}{fence}")
}

fn code_block(node: &Value) -> String {
    let text: String = children(node)
        .iter()
        .filter_map(|child| child["text"].as_str())
        .collect();
    let fence = "`".repeat((longest_backtick_run(&text) + 1).max(3));
    let language = attr(node, "language").replace(['`', '\n'], "");
    let newline = if text.is_empty() { "" } else { "\n" };
    format!("{fence}{language}\n{text}{newline}{fence}")
}

fn opens_entity(rest: &[char]) -> bool {
    let name = rest
        .iter()
        .position(|c| !(c.is_ascii_alphanumeric() || *c == '#'));
    name.is_some_and(|length| length > 0 && rest[length] == ';')
}

/// Where the marker of an ordered list item ends, when the line would start one.
fn ordered_marker_end(chars: &[char]) -> Option<usize> {
    let digits = chars.iter().take_while(|c| c.is_ascii_digit()).count();
    let delimiter = matches!(chars.get(digits), Some('.' | ')'));
    let ends = chars.get(digits + 1).is_none_or(|c| c.is_whitespace());
    (digits > 0 && delimiter && ends).then_some(digits)
}

/// Escapes what Markdown would read as syntax.
fn escape(text: &str, line_start: bool) -> String {
    let chars: Vec<char> = text.chars().collect();
    let marker = line_start.then(|| ordered_marker_end(&chars)).flatten();
    let mut escaped = String::with_capacity(text.len());
    for (index, &c) in chars.iter().enumerate() {
        let previous = index.checked_sub(1).map(|i| chars[i]);
        let next = chars.get(index + 1).copied();
        let needs_escape = match c {
            '\\' | '`' | '*' | '[' | ']' | '~' => true,
            '_' => {
                !(previous.is_some_and(char::is_alphanumeric)
                    && next.is_some_and(char::is_alphanumeric))
            }
            '<' => next.is_some_and(|n| n.is_alphabetic() || matches!(n, '/' | '!' | '?')),
            '&' => opens_entity(&chars[index + 1..]),
            '#' | '>' | '-' | '+' | '=' | '|' => line_start && index == 0,
            _ => false,
        };
        if needs_escape || marker == Some(index) {
            escaped.push('\\');
        }
        escaped.push(c);
    }
    escaped
}

fn link_target(mark: &Value) -> String {
    let href = attr(mark, "href").replace('\n', "%0A");
    let chars: Vec<char> = href.chars().collect();
    let mut url = String::new();
    for (index, &c) in chars.iter().enumerate() {
        if matches!(c, '\\' | '<' | '>') || (c == '&' && opens_entity(&chars[index + 1..])) {
            url.push('\\');
        }
        url.push(c);
    }
    let bare = !href.is_empty()
        && !href.contains(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | '<' | '>'));
    if !bare {
        url = format!("<{url}>");
    }
    match mark["attrs"]["title"].as_str() {
        Some(title) if !title.is_empty() => {
            let title = title.replace('\\', "\\\\").replace('"', "\\\"");
            format!("{url} \"{title}\"")
        }
        _ => url,
    }
}

fn opener(mark: &Value) -> &'static str {
    match kind(mark) {
        "link" => "[",
        "strong" => "**",
        "em" => "*",
        _ => "~~",
    }
}

fn closer(mark: &Value) -> String {
    match kind(mark) {
        "link" => format!("]({})", link_target(mark)),
        _ => opener(mark).to_string(),
    }
}

fn rank(mark: &Value) -> usize {
    DELIMITED_MARKS
        .iter()
        .position(|name| *name == kind(mark))
        .unwrap_or(DELIMITED_MARKS.len())
}

fn is_punctuation(c: char) -> bool {
    !c.is_alphanumeric() && !c.is_whitespace()
}

fn entity(c: char) -> String {
    format!("&#x{:x};", u32::from(c))
}

/// Writes inline pieces, keeping a mark open across neighbours that share it.
struct Line {
    out: String,
    open: Vec<Value>,
    /// Whitespace and line breaks (`\n`) not written yet, so that closing delimiters go first.
    pending: String,
    /// The last thing written closed an emphasis right after punctuation.
    closed_after_punctuation: bool,
    place: Place,
}

impl Line {
    fn close_from(&mut self, keep: usize) {
        while self.open.len() > keep {
            let Some(mark) = self.open.pop() else {
                return;
            };
            let delimiter = kind(&mark) != "link";
            let text_end = self.out.trim_end_matches(['*', '~']).chars().last();
            if delimiter && text_end.is_some_and(is_punctuation) {
                self.closed_after_punctuation = true;
            }
            self.out.push_str(&closer(&mark));
        }
    }

    fn flush_pending(&mut self, more_follows: bool) {
        if self.pending.is_empty() {
            return;
        }
        let mut pending = std::mem::take(&mut self.pending);
        // Four spaces at the start of a block would make it a code block.
        if self.out.is_empty() {
            pending.retain(|c| c == '\n');
        }
        self.closed_after_punctuation = false;
        let hard = if self.place == Place::Block && more_follows {
            "\\\n"
        } else {
            "<br>"
        };
        self.out.push_str(&pending.replace('\n', hard));
    }

    /// Keeps a `*` or `~~` next to punctuation working by hiding the letter on its other side.
    fn append_after_delimiters(&mut self, start: usize, text: &str) {
        let before = self.out[..start].chars().last();
        self.out.push_str(text);
        let inside = self.out[start..]
            .trim_start_matches(['*', '~'])
            .chars()
            .next();
        if let Some(before) = before.filter(|c| c.is_alphanumeric())
            && self.out[start..].starts_with(['*', '~'])
            && inside.is_some_and(is_punctuation)
        {
            self.out
                .replace_range(start - before.len_utf8()..start, &entity(before));
        }
    }

    fn open_marks(&mut self, piece: &Piece, later: &[Piece]) {
        let mut new: Vec<&Value> = piece
            .marks()
            .iter()
            .filter(|mark| !self.open.contains(mark))
            .collect();
        // The mark that lasts longest goes outside, so that it is not closed and reopened.
        new.sort_by_key(|mark| {
            let run = later
                .iter()
                .take_while(|next| matches!(next, Piece::Break) || next.marks().contains(mark))
                .count();
            (std::cmp::Reverse(run), rank(mark))
        });
        for mark in new {
            self.out.push_str(opener(mark));
            self.open.push(mark.clone());
        }
    }

    fn write(&mut self, piece: &Piece, later: &[Piece]) {
        let (lead, core, trail) = match piece {
            Piece::Break => {
                self.pending.push('\n');
                return;
            }
            Piece::Text { text, .. } => {
                let core = text.trim();
                if core.is_empty() {
                    self.pending.push_str(text);
                    return;
                }
                let lead = &text[..text.len() - text.trim_start().len()];
                (lead, core, &text[text.trim_end().len()..])
            }
            Piece::Code { text, .. } | Piece::Raw { text, .. } => ("", text.as_str(), ""),
        };
        let keep = self
            .open
            .iter()
            .take_while(|mark| piece.marks().contains(mark))
            .count();
        self.close_from(keep);
        self.flush_pending(true);
        if !self.out.is_empty() && !lead.is_empty() {
            self.out.push_str(lead);
            self.closed_after_punctuation = false;
        }

        let mut start = self.out.len();
        self.open_marks(piece, later);
        let opened = self.out.len() > start;
        // `![` would turn a link into an image.
        if self.out[start..].starts_with('[') && self.out[..start].ends_with('!') {
            self.out.insert(start - 1, '\\');
            start += 1;
        }
        let line_start = self.out.is_empty() || self.out.ends_with('\n');
        let mut body = match piece {
            Piece::Text { .. } => escape(core, line_start && self.place == Place::Block),
            Piece::Code { .. } => code_span(core),
            Piece::Raw { .. } | Piece::Break => core.to_string(),
        };
        // `]` followed by these would turn a note into a link or a link definition.
        if self.out.ends_with(']') && body.starts_with(['(', ':']) {
            body.insert(0, '\\');
        }
        if self.closed_after_punctuation
            && !opened
            && let Some(first) = body.chars().next().filter(|c| c.is_alphanumeric())
        {
            body.replace_range(..first.len_utf8(), &entity(first));
        }
        self.closed_after_punctuation = false;
        if opened {
            let openers = self.out.split_off(start);
            let text = format!("{openers}{body}");
            self.append_after_delimiters(start, &text);
        } else {
            self.out.push_str(&body);
        }
        self.pending.push_str(trail);
    }

    fn finish(mut self) -> String {
        self.close_from(0);
        if self.pending.contains('\n') {
            self.pending = self.pending.trim_matches([' ', '\t']).to_string();
            self.flush_pending(false);
        }
        self.out
    }
}

struct Writer {
    notes: BTreeSet<String>,
}

impl Writer {
    fn note(&mut self, name: &str) {
        self.notes.insert(name.to_string());
    }

    fn inline(&mut self, nodes: &[Value], place: Place) -> String {
        let mut pieces = Vec::new();
        self.collect(nodes, &mut pieces);
        let mut line = Line {
            out: String::new(),
            open: Vec::new(),
            pending: String::new(),
            closed_after_punctuation: false,
            place,
        };
        for (index, piece) in pieces.iter().enumerate() {
            line.write(piece, &pieces[index + 1..]);
        }
        line.finish()
    }

    fn marks(&mut self, node: &Value) -> (Vec<Value>, bool) {
        let mut marks = Vec::new();
        let mut code = false;
        for mark in node["marks"].as_array().into_iter().flatten() {
            match kind(mark) {
                "code" => code = true,
                name if DELIMITED_MARKS.contains(&name) => marks.push(mark.clone()),
                name => self.note(name),
            }
        }
        marks.sort_by_key(rank);
        (marks, code)
    }

    fn collect(&mut self, nodes: &[Value], pieces: &mut Vec<Piece>) {
        for node in nodes {
            let (marks, code) = self.marks(node);
            let raw = match kind(node) {
                "text" => {
                    let text = node["text"].as_str().unwrap_or_default();
                    push_text(pieces, text, marks, code);
                    continue;
                }
                "hardBreak" => {
                    pieces.push(Piece::Break);
                    continue;
                }
                name => self.inline_note(name, node),
            };
            pieces.push(Piece::Raw { text: raw, marks });
            self.collect(children(node), pieces);
        }
    }

    /// The Markdown that stands for a node Markdown has no form for.
    fn inline_note(&mut self, name: &str, node: &Value) -> String {
        let name = if name.is_empty() { "unknown" } else { name };
        self.note(name);
        match name {
            "mention" => {
                let name = attr(node, "text");
                let name = if name.is_empty() {
                    attr(node, "id")
                } else {
                    name
                };
                format!("@{}", escape(name.trim_start_matches('@'), false))
            }
            "media" | "mediaInline" => media_note(node),
            "emoji" => {
                let text = attr(node, "text");
                let text = if text.is_empty() {
                    attr(node, "shortName")
                } else {
                    text
                };
                escape(text, false)
            }
            "date" => {
                let timestamp = &node["attrs"]["timestamp"];
                let millis = timestamp
                    .as_i64()
                    .or_else(|| timestamp.as_str()?.parse().ok());
                let date = millis.map_or_else(|| attr(node, "timestamp").to_string(), utc_date);
                format!("[date: {date}]")
            }
            "status" => format!("[status: {}]", escape(attr(node, "text"), false)),
            "inlineCard" | "blockCard" | "embedCard" => match attr(node, "url") {
                "" => "[card]".to_string(),
                url => url.to_string(),
            },
            "extension" | "bodiedExtension" | "inlineExtension" => {
                format!("[extension: {}]", attr(node, "extensionKey"))
            }
            other => format!("[{other}]"),
        }
    }

    fn blocks(&mut self, nodes: &[Value]) -> String {
        join_blocks(
            self.rendered_blocks(nodes)
                .into_iter()
                .map(|(_, text)| text),
        )
    }

    /// Each block with its node, telling apart neighbouring lists so that they do not merge.
    fn rendered_blocks<'a>(&mut self, nodes: &'a [Value]) -> Vec<(&'a Value, String)> {
        let mut rendered = Vec::new();
        let mut previous: Option<(ListStyle, bool)> = None;
        for node in nodes {
            let style = list_style(node);
            let other = match (style, previous) {
                (Some(style), Some((before, other))) => style == before && !other,
                _ => false,
            };
            let text = self.block(node, other);
            if !text.is_empty() {
                previous = style.map(|style| (style, other));
                rendered.push((node, text));
            }
        }
        rendered
    }

    /// Marks on a block, such as alignment, have no Markdown form.
    fn note_marks(&mut self, node: &Value) {
        for mark in node["marks"].as_array().into_iter().flatten() {
            self.note(kind(mark));
        }
    }

    /// `other_marker` picks the second list marker.
    fn block(&mut self, node: &Value, other_marker: bool) -> String {
        let name = kind(node);
        // The marks of these are read with the inline content.
        if !is_inline(node) && !matches!(name, "media" | "blockCard" | "embedCard") {
            self.note_marks(node);
        }
        match name {
            "paragraph" | "caption" => self.inline(children(node), Place::Block),
            "heading" => self.heading(node),
            "codeBlock" => code_block(node),
            "bulletList" => self.bullet_list(node, other_marker),
            "orderedList" => self.ordered_list(node, other_marker),
            "listItem" => self.item_content(node),
            "blockquote" => quote(&self.blocks(children(node))),
            "rule" => "---".to_string(),
            "table" => self.table(node),
            "mediaSingle" | "mediaGroup" | "layoutColumn" => self.blocks(children(node)),
            "layoutSection" => {
                self.note(name);
                self.blocks(children(node))
            }
            "panel" => {
                self.note(name);
                let title = format!("[panel: {}]", attr(node, "panelType"));
                quote(&join_blocks([title, self.blocks(children(node))]))
            }
            "expand" | "nestedExpand" => {
                self.note(name);
                let title = format!("[expand: {}]", escape(attr(node, "title"), false));
                join_blocks([title, self.blocks(children(node))])
            }
            "taskList" => self.task_list(node, other_marker),
            "decisionList" => self.decision_list(node, other_marker),
            "media" | "blockCard" | "embedCard" => {
                self.inline(std::slice::from_ref(node), Place::Block)
            }
            "extension" | "bodiedExtension" => {
                let title = self.inline_note(name, node);
                join_blocks([title, self.blocks(children(node))])
            }
            _ if is_inline(node) => self.inline(std::slice::from_ref(node), Place::Block),
            _ => {
                let title = self.inline_note(name, node);
                let content = if children(node).iter().any(is_inline) {
                    self.inline(children(node), Place::Block)
                } else {
                    self.blocks(children(node))
                };
                join_blocks([title, content])
            }
        }
    }

    fn heading(&mut self, node: &Value) -> String {
        let level = node["attrs"]["level"].as_u64().unwrap_or(1).clamp(1, 6);
        let hashes = "#".repeat(usize::try_from(level).unwrap_or(1));
        let mut text = self.inline(children(node), Place::Heading);
        // A trailing `#` would be read as the closing sequence of the heading.
        if text.ends_with('#') {
            text.insert(text.len() - 1, '\\');
        }
        format!("{hashes} {text}").trim_end().to_string()
    }

    fn item_content(&mut self, node: &Value) -> String {
        let mut content = String::new();
        for (child, text) in self.rendered_blocks(children(node)) {
            if !content.is_empty() {
                // Only a list that starts at 1 may follow a paragraph without a blank line.
                let tight = list_style(child).is_some()
                    && (kind(child) != "orderedList" || list_start(child) == 1);
                content.push_str(if tight { "\n" } else { "\n\n" });
            }
            content.push_str(&text);
        }
        content
    }

    fn bullet_list(&mut self, node: &Value, other_marker: bool) -> String {
        let marker = if other_marker { "*" } else { "-" };
        let items: Vec<String> = children(node)
            .iter()
            .map(|item| list_item(marker, &self.item_content(item)))
            .collect();
        items.join("\n")
    }

    fn ordered_list(&mut self, node: &Value, other_marker: bool) -> String {
        let delimiter = if other_marker { ')' } else { '.' };
        let items: Vec<String> = children(node)
            .iter()
            .zip(list_start(node)..)
            .map(|(item, number)| {
                list_item(&format!("{number}{delimiter}"), &self.item_content(item))
            })
            .collect();
        items.join("\n")
    }

    fn task_list(&mut self, node: &Value, other_marker: bool) -> String {
        self.note("taskList");
        let marker = if other_marker { "*" } else { "-" };
        let items: Vec<String> = children(node)
            .iter()
            .map(|item| {
                if kind(item) == "taskList" {
                    let nested = self.task_list(item, false);
                    return nested
                        .split('\n')
                        .map(|line| format!("  {line}"))
                        .collect::<Vec<_>>()
                        .join("\n");
                }
                let done = if attr(item, "state") == "DONE" {
                    "x"
                } else {
                    " "
                };
                let text = if children(item).iter().any(is_inline) {
                    self.inline(children(item), Place::Block)
                } else {
                    self.blocks(children(item))
                };
                list_item(marker, format!("[{done}] {text}").trim_end())
            })
            .collect();
        items.join("\n")
    }

    fn decision_list(&mut self, node: &Value, other_marker: bool) -> String {
        self.note("decisionList");
        let marker = if other_marker { "*" } else { "-" };
        let items: Vec<String> = children(node)
            .iter()
            .map(|item| {
                let text = self.inline(children(item), Place::Block);
                let decision = format!("[decision: {}] {text}", attr(item, "state"));
                list_item(marker, decision.trim_end())
            })
            .collect();
        items.join("\n")
    }

    fn cell(&mut self, cell: &Value) -> String {
        let blocks: Vec<String> = children(cell)
            .iter()
            .map(|block| match kind(block) {
                "paragraph" => {
                    self.note_marks(block);
                    self.inline(children(block), Place::Cell)
                }
                _ => self.block(block, false),
            })
            .filter(|block| !block.is_empty())
            .collect();
        blocks
            .join("<br>")
            .replace('\n', "<br>")
            .replace('|', "\\|")
    }

    fn table(&mut self, node: &Value) -> String {
        let rows = children(node);
        let has_header = rows
            .first()
            .is_some_and(|row| children(row).iter().all(|cell| kind(cell) == "tableHeader"));
        if node["attrs"]["isNumberColumnEnabled"] == true || !is_plain_table(rows) {
            self.note("table");
        }
        let width = rows
            .iter()
            .map(|row| children(row).len())
            .max()
            .unwrap_or(0);
        if width == 0 {
            return String::new();
        }
        let mut lines: Vec<String> = rows
            .iter()
            .map(|row| {
                let mut cells: Vec<String> =
                    children(row).iter().map(|cell| self.cell(cell)).collect();
                cells.resize(width, String::new());
                table_line(&cells)
            })
            .collect();
        if !has_header {
            lines.insert(0, table_line(&vec![String::new(); width]));
        }
        lines.insert(1, table_line(&vec!["---".to_string(); width]));
        lines.join("\n")
    }
}

fn table_line(cells: &[String]) -> String {
    format!("| {} |", cells.join(" | "))
}

/// Whether a GFM table says everything this one does.
fn is_plain_table(rows: &[Value]) -> bool {
    let width = rows.first().map_or(0, |row| children(row).len());
    rows.iter().enumerate().all(|(index, row)| {
        let expected = if index == 0 {
            "tableHeader"
        } else {
            "tableCell"
        };
        children(row).len() == width
            && children(row).iter().all(|cell| {
                let spans = ["colspan", "rowspan"]
                    .iter()
                    .any(|name| cell["attrs"][*name].as_u64().is_some_and(|span| span > 1));
                let colored = !attr(cell, "background").is_empty();
                let content = children(cell);
                kind(cell) == expected
                    && !spans
                    && !colored
                    && content.len() <= 1
                    && content.iter().all(|block| kind(block) == "paragraph")
            })
    })
}

fn media_note(node: &Value) -> String {
    let name = match attr(node, "alt") {
        "" => attr(node, "id"),
        alt => alt,
    };
    let is_file = name.rsplit_once('.').is_some_and(|(_, extension)| {
        !extension.is_empty()
            && extension.len() <= 5
            && extension.bytes().all(|byte| byte.is_ascii_alphanumeric())
            && !IMAGE_EXTENSIONS.contains(&extension.to_ascii_lowercase().as_str())
    });
    let label = if is_file { "file" } else { "image" };
    format!("[{label}: {}]", escape(name, false))
}

/// Joins text with the text before it when both look the same, and turns newlines into breaks.
fn push_text(pieces: &mut Vec<Piece>, text: &str, marks: Vec<Value>, code: bool) {
    if code {
        if let Some(Piece::Code {
            text: before,
            marks: same,
        }) = pieces.last_mut()
            && *same == marks
        {
            before.push_str(text);
        } else if !text.is_empty() {
            pieces.push(Piece::Code {
                text: text.replace('\n', " "),
                marks,
            });
        }
        return;
    }
    for (index, part) in text.split('\n').enumerate() {
        if index > 0 {
            pieces.push(Piece::Break);
        }
        if let Some(Piece::Text {
            text: before,
            marks: same,
        }) = pieces.last_mut()
            && *same == marks
        {
            before.push_str(part);
        } else if !part.is_empty() {
            pieces.push(Piece::Text {
                text: part.to_string(),
                marks: marks.clone(),
            });
        }
    }
}
