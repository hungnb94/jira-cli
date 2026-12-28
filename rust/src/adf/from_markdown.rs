use pulldown_cmark::{CodeBlockKind, Event, LinkType, Options, Parser, Tag};
use serde_json::{Value, json};

/// The containing block, which limits what ADF lets a block be.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    Document,
    Quote,
    ListItem,
}

/// Never fails: whatever ADF cannot hold where it stands stays as text.
pub fn from_markdown(text: &str) -> Value {
    let options = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH;
    let mut converter = Converter {
        events: Parser::new_ext(text, options),
    };
    let content = converter.blocks(Place::Document);
    json!({"type": "doc", "version": 1, "content": content})
}

/// Inline nodes of one block, with the marks around the text being added.
#[derive(Default)]
struct Inline {
    nodes: Vec<Value>,
    marks: Vec<Value>,
}

impl Inline {
    fn text(&mut self, text: &str) {
        self.marked_text(text, self.marks.clone());
    }

    /// A code span takes no mark but a link.
    fn code(&mut self, text: &str) {
        let mut marks: Vec<Value> = self
            .marks
            .iter()
            .filter(|mark| mark["type"] == "link")
            .cloned()
            .collect();
        marks.push(json!({"type": "code"}));
        self.marked_text(text, marks);
    }

    fn marked_text(&mut self, text: &str, mut marks: Vec<Value>) {
        if text.is_empty() {
            return;
        }
        marks.sort_by_key(rank);
        // Of two marks of one kind the outer one, added first, stays.
        marks.dedup_by(|later, first| later["type"] == first["type"]);
        let mut node = json!({"type": "text", "text": text});
        if !marks.is_empty() {
            node["marks"] = Value::Array(marks);
        }
        if let Some(last) = self.nodes.last_mut()
            && last["type"] == "text"
            && last["marks"] == node["marks"]
            && let Some(Value::String(before)) = last.get_mut("text")
        {
            before.push_str(text);
            return;
        }
        self.nodes.push(node);
    }

    fn hard_break(&mut self) {
        self.nodes.push(json!({"type": "hardBreak"}));
    }

    /// Raw HTML, of which only `<br>` means something.
    fn html(&mut self, html: &str) {
        let tag = html.trim().to_ascii_lowercase().replace([' ', '/'], "");
        if tag == "<br>" {
            self.hard_break();
        } else {
            self.text(html);
        }
    }
}

fn rank(mark: &Value) -> usize {
    ["link", "strong", "em", "strike"]
        .iter()
        .position(|name| mark["type"] == *name)
        .unwrap_or(4)
}

fn node(kind: &str, content: Vec<Value>) -> Value {
    let mut node = json!({"type": kind});
    if !content.is_empty() {
        node["content"] = Value::Array(content);
    }
    node
}

fn paragraph(content: Vec<Value>) -> Value {
    node("paragraph", content)
}

fn plain_paragraph(text: &str) -> Value {
    paragraph(vec![json!({"type": "text", "text": text})])
}

/// A paragraph that says the same with `prefix` in front.
fn prefixed(mut block: Value, prefix: &str) -> Value {
    if block["type"] == "paragraph" {
        let mut inline = Inline::default();
        inline.text(prefix);
        for child in block["content"].as_array().into_iter().flatten() {
            match child["type"].as_str() {
                Some("text") if child.get("marks").is_none() => {
                    inline.text(child["text"].as_str().unwrap_or_default());
                }
                _ => inline.nodes.push(child.clone()),
            }
        }
        block = paragraph(inline.nodes);
    }
    block
}

fn row_text(row: &Value) -> Value {
    let mut inline = Inline::default();
    inline.text("|");
    for cell in row["content"].as_array().into_iter().flatten() {
        inline.text(" ");
        for child in cell["content"][0]["content"]
            .as_array()
            .into_iter()
            .flatten()
        {
            match child["type"].as_str() {
                Some("text") if child.get("marks").is_none() => {
                    inline.text(child["text"].as_str().unwrap_or_default());
                }
                _ => inline.nodes.push(child.clone()),
            }
        }
        inline.text(" |");
    }
    paragraph(inline.nodes)
}

fn flush(blocks: &mut Vec<Value>, inline: &mut Inline) {
    if !inline.nodes.is_empty() {
        blocks.push(paragraph(std::mem::take(&mut inline.nodes)));
    }
}

struct Converter<'a> {
    events: Parser<'a>,
}

impl<'a> Converter<'a> {
    /// The blocks up to the end of the containing element.
    fn blocks(&mut self, place: Place) -> Vec<Value> {
        let mut blocks = Vec::new();
        // A tight list item holds inline content with no paragraph around it.
        let mut loose = Inline::default();
        while let Some(event) = self.events.next() {
            match event {
                Event::End(_) => break,
                Event::Start(Tag::Paragraph) => {
                    flush(&mut blocks, &mut loose);
                    blocks.push(paragraph(self.inline_content()));
                }
                Event::Start(Tag::Heading { level, .. }) => {
                    flush(&mut blocks, &mut loose);
                    blocks.push(self.heading(level as u8, place));
                }
                Event::Start(Tag::BlockQuote(_)) => {
                    flush(&mut blocks, &mut loose);
                    let mut content = self.blocks(Place::Quote);
                    if place == Place::Document {
                        if content.is_empty() {
                            content.push(paragraph(Vec::new()));
                        }
                        blocks.push(node("blockquote", content));
                    } else {
                        blocks.extend(content.into_iter().map(|block| prefixed(block, "> ")));
                    }
                }
                Event::Start(Tag::CodeBlock(kind)) => {
                    flush(&mut blocks, &mut loose);
                    blocks.push(self.code_block(&kind));
                }
                Event::Start(Tag::HtmlBlock) => {
                    flush(&mut blocks, &mut loose);
                    blocks.push(self.html_block());
                }
                Event::Start(Tag::List(start)) => {
                    flush(&mut blocks, &mut loose);
                    blocks.push(self.list(start));
                }
                Event::Start(Tag::Table(_)) => {
                    flush(&mut blocks, &mut loose);
                    let rows = self.table_rows();
                    if place == Place::Document {
                        blocks.push(node("table", rows));
                    } else {
                        blocks.extend(rows.iter().map(row_text));
                    }
                }
                Event::Rule => {
                    flush(&mut blocks, &mut loose);
                    blocks.push(if place == Place::Document {
                        node("rule", Vec::new())
                    } else {
                        plain_paragraph("---")
                    });
                }
                event => self.inline_event(event, &mut loose),
            }
        }
        flush(&mut blocks, &mut loose);
        blocks
    }

    fn inline_event(&mut self, event: Event<'a>, inline: &mut Inline) {
        match event {
            Event::Text(text) => inline.text(&text),
            Event::Code(text) => inline.code(&text),
            Event::SoftBreak => inline.text(" "),
            Event::HardBreak => inline.hard_break(),
            Event::InlineHtml(html) | Event::Html(html) => inline.html(&html),
            Event::Start(tag) => self.span(tag, inline),
            _ => {}
        }
    }

    /// Adds everything up to the end of the current element.
    fn fill(&mut self, inline: &mut Inline) {
        while let Some(event) = self.events.next() {
            if matches!(event, Event::End(_)) {
                break;
            }
            self.inline_event(event, inline);
        }
    }

    fn inline_content(&mut self) -> Vec<Value> {
        let mut inline = Inline::default();
        self.fill(&mut inline);
        inline.nodes
    }

    fn span(&mut self, tag: Tag<'a>, inline: &mut Inline) {
        let (mark, url) = match tag {
            Tag::Emphasis => (Some(json!({"type": "em"})), None),
            Tag::Strong => (Some(json!({"type": "strong"})), None),
            Tag::Strikethrough => (Some(json!({"type": "strike"})), None),
            Tag::Link {
                link_type,
                dest_url,
                title,
                ..
            }
            | Tag::Image {
                link_type,
                dest_url,
                title,
                ..
            } => {
                let url = if link_type == LinkType::Email {
                    format!("mailto:{dest_url}")
                } else {
                    dest_url.to_string()
                };
                let mut mark = json!({"type": "link", "attrs": {"href": url}});
                if !title.is_empty() {
                    mark["attrs"]["title"] = Value::String(title.to_string());
                }
                ((!url.is_empty()).then_some(mark), Some(url))
            }
            _ => (None, None),
        };
        let outer = inline.marks.len();
        inline.marks.extend(mark);
        let before = serde_json::to_string(&inline.nodes).map_or(0, |nodes| nodes.len());
        self.fill(inline);
        // A link or image without a label still has to show where it goes.
        if let Some(url) = url
            && serde_json::to_string(&inline.nodes).map_or(0, |nodes| nodes.len()) == before
        {
            inline.text(&url);
        }
        inline.marks.truncate(outer);
    }

    fn heading(&mut self, level: u8, place: Place) -> Value {
        if place == Place::Document {
            let mut heading = node("heading", self.inline_content());
            heading["attrs"] = json!({"level": level});
            return heading;
        }
        let mut inline = Inline {
            nodes: Vec::new(),
            marks: vec![json!({"type": "strong"})],
        };
        self.fill(&mut inline);
        paragraph(inline.nodes)
    }

    /// The text of a code or HTML block.
    fn raw_text(&mut self) -> String {
        let mut text = String::new();
        for event in self.events.by_ref() {
            match event {
                Event::End(_) => break,
                Event::Text(part) | Event::Html(part) => text.push_str(&part),
                _ => {}
            }
        }
        if text.ends_with('\n') {
            text.pop();
        }
        text
    }

    fn code_block(&mut self, kind: &CodeBlockKind) -> Value {
        let text = self.raw_text();
        let content = if text.is_empty() {
            Vec::new()
        } else {
            vec![json!({"type": "text", "text": text})]
        };
        let mut block = node("codeBlock", content);
        if let CodeBlockKind::Fenced(info) = kind
            && let Some(language) = info.split_whitespace().next()
        {
            block["attrs"] = json!({"language": language});
        }
        block
    }

    fn html_block(&mut self) -> Value {
        let text = self.raw_text();
        let mut inline = Inline::default();
        for (index, line) in text.split('\n').enumerate() {
            if index > 0 {
                inline.hard_break();
            }
            inline.html(line);
        }
        paragraph(inline.nodes)
    }

    fn list(&mut self, start: Option<u64>) -> Value {
        let mut items = Vec::new();
        while let Some(Event::Start(Tag::Item)) = self.events.next() {
            let mut content = self.blocks(Place::ListItem);
            if content
                .first()
                .is_none_or(|block| block["type"] != "paragraph")
            {
                content.insert(0, paragraph(Vec::new()));
            }
            items.push(node("listItem", content));
        }
        match start {
            Some(order) => {
                let mut list = node("orderedList", items);
                list["attrs"] = json!({"order": order});
                list
            }
            None => node("bulletList", items),
        }
    }

    fn table_rows(&mut self) -> Vec<Value> {
        let mut rows = Vec::new();
        while let Some(Event::Start(row)) = self.events.next() {
            let kind = if row == Tag::TableHead {
                "tableHeader"
            } else {
                "tableCell"
            };
            let mut cells = Vec::new();
            while let Some(Event::Start(Tag::TableCell)) = self.events.next() {
                cells.push(node(kind, vec![paragraph(self.inline_content())]));
            }
            rows.push(node("tableRow", cells));
        }
        rows
    }
}
