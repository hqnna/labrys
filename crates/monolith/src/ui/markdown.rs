//! Renders project descriptions (Markdown with some HTML), styled like `MarkdownBody.vue`.
//! Parse once with [`MarkdownDoc::parse`], then render with [`MarkdownView`].

use std::ops::Range;
use std::rc::Rc;

use gpui::{
    AnyElement, App, FontStyle, FontWeight, HighlightStyle, InteractiveElement, InteractiveText,
    IntoElement, ParentElement, Pixels, RenderOnce, Resource, SharedString, SharedUri,
    StatefulInteractiveElement, StrikethroughStyle, Styled, StyledImage as _, StyledText, Window, div, img, prelude::FluentBuilder as _, px,
};
use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag, TagEnd};

use crate::theme::{ActiveTheme as _, Theme};

#[derive(Clone, Copy, Default, PartialEq)]
struct Style {
    bold: bool,
    italic: bool,
    strike: bool,
    code: bool,
}

#[derive(Clone)]
enum Inline {
    Text { text: String, runs: Vec<(Range<usize>, Style)>, links: Vec<(Range<usize>, String)> },
    Image { url: String, link: Option<String>, width: Option<f32>, height: Option<f32> },
}

#[derive(Clone)]
enum Block {
    Heading { level: u8, inlines: Vec<Inline>, center: bool },
    Paragraph { inlines: Vec<Inline>, center: bool },
    List { ordered: Option<u64>, items: Vec<Vec<Block>> },
    Code(String),
    Quote(Vec<Block>),
    Rule,
    Table(Vec<Vec<Vec<Inline>>>),
    Details { summary: Vec<Inline>, blocks: Vec<Block> },
}

#[derive(Clone, Default)]
pub struct MarkdownDoc {
    blocks: Rc<Vec<Block>>,
}

enum Container {
    Root,
    Quote,
    List(Option<u64>, Vec<Vec<Block>>),
    Item,
    Details(Vec<Inline>),
}

#[derive(Default)]
struct InlineBuilder {
    heading: Option<u8>,
    center: bool,
    items: Vec<Inline>,
    text: String,
    runs: Vec<(Range<usize>, Style)>,
    links: Vec<(Range<usize>, String)>,
}

impl InlineBuilder {
    fn push_text(&mut self, s: &str, style: Style, link: Option<&String>) {
        if s.is_empty() {
            return;
        }
        let start = self.text.len();
        self.text.push_str(s);
        let range = start..self.text.len();
        if style != Style::default() {
            self.runs.push((range.clone(), style));
        }
        if let Some(link) = link {
            self.links.push((range, link.clone()));
        }
    }

    fn flush_text(&mut self) {
        if !self.text.is_empty() {
            self.items.push(Inline::Text {
                text: std::mem::take(&mut self.text),
                runs: std::mem::take(&mut self.runs),
                links: std::mem::take(&mut self.links),
            });
        }
    }

    fn finish(mut self) -> Vec<Inline> {
        // Trim trailing whitespace/newlines from the last text item.
        if let Some(stripped) = Some(self.text.trim_end().len()) {
            self.text.truncate(stripped);
            for (range, _) in self.runs.iter_mut() {
                range.end = range.end.min(stripped);
            }
            for (range, _) in self.links.iter_mut() {
                range.end = range.end.min(stripped);
            }
            self.runs.retain(|(r, _)| r.start < r.end);
            self.links.retain(|(r, _)| r.start < r.end);
        }
        self.flush_text();
        self.items.retain(|item| match item {
            Inline::Text { text, .. } => !text.trim().is_empty(),
            Inline::Image { .. } => true,
        });
        self.items
    }
}

struct Builder {
    stack: Vec<(Container, Vec<Block>)>,
    inline: Option<InlineBuilder>,
    style: Style,
    bold: u32,
    italic: u32,
    links: Vec<String>,
    code: Option<String>,
    table: Option<(Vec<Vec<Vec<Inline>>>, Vec<Vec<Inline>>)>,
    in_summary: bool,
    image: Option<(String, Option<String>)>,
    center: bool,
}

impl Builder {
    fn new() -> Self {
        Self {
            stack: vec![(Container::Root, Vec::new())],
            inline: None,
            style: Style::default(),
            bold: 0,
            italic: 0,
            links: Vec::new(),
            code: None,
            table: None,
            in_summary: false,
            image: None,
            center: false,
        }
    }

    fn update_style(&mut self) {
        self.style.bold = self.bold > 0;
        self.style.italic = self.italic > 0;
    }

    fn blocks(&mut self) -> &mut Vec<Block> {
        &mut self.stack.last_mut().expect("root").1
    }

    fn inline(&mut self) -> &mut InlineBuilder {
        let center = self.center;
        self.inline.get_or_insert_with(|| InlineBuilder { center, ..Default::default() })
    }

    fn flush_inline(&mut self) {
        if let Some(builder) = self.inline.take() {
            let heading = builder.heading;
            let center = builder.center;
            let inlines = builder.finish();
            if inlines.is_empty() {
                return;
            }
            if self.in_summary
                && let Some((Container::Details(summary), _)) = self.stack.last_mut()
            {
                summary.extend(inlines);
                return;
            }
            let block = match heading {
                Some(level) => Block::Heading { level, inlines, center },
                None => Block::Paragraph { inlines, center },
            };
            self.blocks().push(block);
        }
    }

    fn text(&mut self, s: &str) {
        if let Some(code) = &mut self.code {
            code.push_str(s);
            return;
        }
        if let Some((_, alt)) = &mut self.image {
            alt.get_or_insert_default().push_str(s);
            return;
        }
        let style = self.style;
        let link = self.links.last().cloned();
        self.inline().push_text(s, style, link.as_ref());
    }

    fn image(&mut self, url: String, width: Option<f32>, height: Option<f32>) {
        if url.is_empty() {
            return;
        }
        let link = self.links.last().cloned();
        let builder = self.inline();
        builder.flush_text();
        builder.items.push(Inline::Image { url, link, width, height });
    }

    fn push_container(&mut self, container: Container) {
        self.flush_inline();
        self.stack.push((container, Vec::new()));
    }

    fn pop_container(&mut self) {
        self.flush_inline();
        if self.stack.len() <= 1 {
            return;
        }
        let (container, blocks) = self.stack.pop().expect("container");
        match container {
            Container::Root => {}
            Container::Quote => self.blocks().push(Block::Quote(blocks)),
            Container::List(ordered, items) => self.blocks().push(Block::List { ordered, items }),
            Container::Item => {
                if let Some((Container::List(_, items), _)) = self.stack.last_mut() {
                    items.push(blocks);
                } else {
                    self.blocks().extend(blocks);
                }
            }
            Container::Details(summary) => self.blocks().push(Block::Details { summary, blocks }),
        }
    }

    fn event(&mut self, event: Event) {
        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
            Event::Text(text) => self.text(&text),
            Event::Code(text) => {
                let mut style = self.style;
                style.code = true;
                let link = self.links.last().cloned();
                self.inline().push_text(&text, style, link.as_ref());
            }
            Event::Html(html) | Event::InlineHtml(html) => self.html(&html),
            Event::SoftBreak => self.text(" "),
            Event::HardBreak => self.text("\n"),
            Event::Rule => {
                self.flush_inline();
                self.blocks().push(Block::Rule);
            }
            Event::TaskListMarker(done) => self.text(if done { "☑ " } else { "☐ " }),
            Event::FootnoteReference(name) => self.text(&format!("[{name}]")),
            _ => {}
        }
    }

    fn start(&mut self, tag: Tag) {
        match tag {
            Tag::Paragraph => self.flush_inline(),
            Tag::Heading { level, .. } => {
                self.flush_inline();
                let level = match level {
                    HeadingLevel::H1 => 1,
                    HeadingLevel::H2 => 2,
                    HeadingLevel::H3 => 3,
                    HeadingLevel::H4 => 4,
                    HeadingLevel::H5 => 5,
                    HeadingLevel::H6 => 6,
                };
                self.inline().heading = Some(level);
            }
            Tag::BlockQuote(_) => self.push_container(Container::Quote),
            Tag::List(start) => self.push_container(Container::List(start, Vec::new())),
            Tag::Item => self.push_container(Container::Item),
            Tag::CodeBlock(_) => {
                self.flush_inline();
                self.code = Some(String::new());
            }
            Tag::Emphasis => {
                self.italic += 1;
                self.update_style();
            }
            Tag::Strong => {
                self.bold += 1;
                self.update_style();
            }
            Tag::Strikethrough => self.style.strike = true,
            Tag::Link { dest_url, .. } => self.links.push(dest_url.to_string()),
            Tag::Image { dest_url, .. } => self.image = Some((dest_url.to_string(), None)),
            Tag::Table(_) => {
                self.flush_inline();
                self.table = Some((Vec::new(), Vec::new()));
            }
            Tag::TableHead | Tag::TableRow => {
                if let Some((_, row)) = &mut self.table {
                    row.clear();
                }
            }
            Tag::TableCell => self.inline = None,
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph | TagEnd::Heading(_) => self.flush_inline(),
            TagEnd::BlockQuote(_) | TagEnd::List(_) | TagEnd::Item => self.pop_container(),
            TagEnd::CodeBlock => {
                if let Some(code) = self.code.take() {
                    self.blocks().push(Block::Code(code.trim_end().to_string()));
                }
            }
            TagEnd::Emphasis => {
                self.italic = self.italic.saturating_sub(1);
                self.update_style();
            }
            TagEnd::Strong => {
                self.bold = self.bold.saturating_sub(1);
                self.update_style();
            }
            TagEnd::Strikethrough => self.style.strike = false,
            TagEnd::Link => {
                self.links.pop();
            }
            TagEnd::Image => {
                if let Some((url, _)) = self.image.take() {
                    self.image(url, None, None);
                }
            }
            TagEnd::TableCell => {
                let cell = self.inline.take().map(InlineBuilder::finish).unwrap_or_default();
                if let Some((_, row)) = &mut self.table {
                    row.push(cell);
                }
            }
            TagEnd::TableHead | TagEnd::TableRow => {
                if let Some((rows, row)) = &mut self.table {
                    rows.push(std::mem::take(row));
                }
            }
            TagEnd::Table => {
                if let Some((rows, _)) = self.table.take() {
                    self.blocks().push(Block::Table(rows));
                }
            }
            _ => {}
        }
    }

    /// A tiny HTML tokenizer for the tags Modrinth descriptions commonly use.
    fn html(&mut self, html: &str) {
        let mut rest = html;
        while !rest.is_empty() {
            if let Some(stripped) = rest.strip_prefix("<!--") {
                rest = stripped.find("-->").map(|i| &stripped[i + 3..]).unwrap_or("");
                continue;
            }
            if rest.starts_with('<')
                && let Some(end) = rest.find('>')
            {
                self.html_tag(&rest[1..end]);
                rest = &rest[end + 1..];
                continue;
            }
            let end = rest.find('<').unwrap_or(rest.len());
            let text = decode_entities(&rest[..end]);
            let collapsed = collapse_whitespace(&text);
            if !collapsed.trim().is_empty() || self.inline.as_ref().is_some_and(|i| !i.text.is_empty()) {
                let text = if self.inline.as_ref().is_none_or(|i| i.text.is_empty() && i.items.is_empty()) {
                    collapsed.trim_start().to_string()
                } else {
                    collapsed
                };
                self.text(&text);
            }
            rest = &rest[end..];
            if end == 0 {
                // A lone '<' that isn't a tag.
                self.text("<");
                rest = &rest[1..];
            }
        }
    }

    fn html_tag(&mut self, tag: &str) {
        let tag = tag.trim().trim_end_matches('/').trim();
        let closing = tag.starts_with('/');
        let tag = tag.trim_start_matches('/');
        let name_end = tag.find(|c: char| c.is_whitespace()).unwrap_or(tag.len());
        let name = tag[..name_end].to_ascii_lowercase();
        let attrs = &tag[name_end..];
        match (name.as_str(), closing) {
            ("img", false) => {
                let width = attr(attrs, "width").and_then(|w| w.trim_end_matches("px").parse().ok());
                let height = attr(attrs, "height").and_then(|h| h.trim_end_matches("px").parse().ok());
                if let Some(src) = attr(attrs, "src") {
                    self.image(decode_entities(&src), width, height);
                }
            }
            ("a", false) => self.links.push(attr(attrs, "href").map(|h| decode_entities(&h)).unwrap_or_default()),
            ("a", true) => {
                self.links.pop();
            }
            ("br", _) => self.text("\n"),
            ("b" | "strong", c) => {
                if c { self.bold = self.bold.saturating_sub(1) } else { self.bold += 1 }
                self.update_style();
            }
            ("i" | "em", c) => {
                if c { self.italic = self.italic.saturating_sub(1) } else { self.italic += 1 }
                self.update_style();
            }
            ("h1" | "h2" | "h3" | "h4" | "h5" | "h6", false) => {
                self.flush_inline();
                self.inline().heading = name[1..].parse().ok();
            }
            ("h1" | "h2" | "h3" | "h4" | "h5" | "h6", true) => self.flush_inline(),
            ("p" | "div" | "center" | "span", false) if name != "span" => {
                self.flush_inline();
                let center = name == "center"
                    || attr(attrs, "align").is_some_and(|a| a.eq_ignore_ascii_case("center"))
                    || attr(attrs, "style").is_some_and(|s| s.replace(' ', "").contains("text-align:center"));
                if center {
                    self.center = true;
                }
            }
            ("p" | "div" | "center", true) => {
                self.flush_inline();
                if name == "center" || name == "p" || name == "div" {
                    self.center = false;
                }
            }
            ("hr", _) => {
                self.flush_inline();
                self.blocks().push(Block::Rule);
            }
            ("details", false) => self.push_container(Container::Details(Vec::new())),
            ("details", true) => self.pop_container(),
            ("summary", false) => {
                self.flush_inline();
                self.in_summary = true;
            }
            ("summary", true) => {
                self.flush_inline();
                self.in_summary = false;
            }
            ("iframe", false) => {
                if let Some(src) = attr(attrs, "src") {
                    self.flush_inline();
                    let url = youtube_watch_url(&src).unwrap_or(src);
                    self.links.push(url);
                    self.text(&fl!("monolith-ui-markdown-watch-video"));
                    self.links.pop();
                    self.flush_inline();
                }
            }
            ("li", false) => self.text("\n• "),
            _ => {}
        }
    }
}

fn youtube_watch_url(src: &str) -> Option<String> {
    let id = src.split("youtube.com/embed/").nth(1).or_else(|| src.split("youtube-nocookie.com/embed/").nth(1))?;
    let id = id.split(['?', '"', '&']).next()?;
    Some(format!("https://www.youtube.com/watch?v={id}"))
}

fn attr(attrs: &str, name: &str) -> Option<String> {
    let lower = attrs.to_ascii_lowercase();
    let mut search = 0;
    while let Some(pos) = lower[search..].find(name) {
        let start = search + pos;
        let before_ok = start == 0 || lower.as_bytes()[start - 1].is_ascii_whitespace();
        let after = lower[start + name.len()..].trim_start();
        if before_ok && after.starts_with('=') {
            let value_start = attrs.len() - after.len() + 1;
            let value = attrs[value_start..].trim_start();
            return Some(match value.chars().next() {
                Some(q @ ('"' | '\'')) => value[1..].split(q).next().unwrap_or("").to_string(),
                _ => value.split_whitespace().next().unwrap_or("").to_string(),
            });
        }
        search = start + name.len();
    }
    None
}

fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let Some(end) = rest.find(';').filter(|e| *e < 10) else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let entity = &rest[1..end];
        let decoded = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" | "#39" => Some('\''),
            "nbsp" => Some('\u{a0}'),
            e if e.starts_with("#x") => u32::from_str_radix(&e[2..], 16).ok().and_then(char::from_u32),
            e if e.starts_with('#') => e[1..].parse().ok().and_then(char::from_u32),
            _ => None,
        };
        match decoded {
            Some(c) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn collapse_whitespace(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut last_space = false;
    for c in s.chars() {
        if c.is_whitespace() && c != '\u{a0}' {
            if !last_space {
                out.push(' ');
            }
            last_space = true;
        } else {
            out.push(c);
            last_space = false;
        }
    }
    out
}

impl MarkdownDoc {
    pub fn parse(source: &str) -> Self {
        let mut options = Options::empty();
        options.insert(Options::ENABLE_TABLES);
        options.insert(Options::ENABLE_STRIKETHROUGH);
        options.insert(Options::ENABLE_TASKLISTS);
        let mut builder = Builder::new();
        for event in Parser::new_ext(source, options) {
            builder.event(event);
        }
        builder.flush_inline();
        while builder.stack.len() > 1 {
            builder.pop_container();
        }
        let blocks = builder.stack.pop().map(|(_, b)| b).unwrap_or_default();
        Self { blocks: Rc::new(blocks) }
    }
}

/// Renders a [`MarkdownDoc`] at `width` (images are scaled to fit it).
#[derive(IntoElement)]
pub struct MarkdownView {
    id: SharedString,
    doc: MarkdownDoc,
    width: Pixels,
}

impl MarkdownView {
    pub fn new(id: impl Into<SharedString>, doc: &MarkdownDoc, width: Pixels) -> Self {
        Self { id: id.into(), doc: doc.clone(), width }
    }
}

struct Ctx<'a> {
    t: &'a Theme,
    id: SharedString,
    counter: usize,
}

impl Ctx<'_> {
    fn next_id(&mut self) -> SharedString {
        self.counter += 1;
        format!("{}-{}", self.id, self.counter).into()
    }
}

impl RenderOnce for MarkdownView {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.theme().clone();
        let mut ctx = Ctx { t: &t, id: self.id.clone(), counter: 0 };
        let blocks = self.doc.blocks.clone();
        let count = blocks.len();
        let children: Vec<AnyElement> = blocks
            .iter()
            .enumerate()
            .map(|(i, block)| render_block(block, i == 0, i + 1 == count, self.width, &mut ctx, window, cx))
            .collect();
        div()
            .flex()
            .flex_col()
            .w(self.width)
            .text_size(px(16.))
            .line_height(px(24.))
            .text_color(t.base)
            .children(children)
    }
}

fn heading_metrics(level: u8) -> (f32, f32, f32) {
    // (font size, top margin, bottom margin): browser defaults, with `defaults.css` setting h2 to
    // 0 / 1rem and h3 to --gap-md on both sides.
    match level {
        1 => (32., 21.44, 21.44),
        2 => (24., 0., 16.),
        3 => (18.72, 12., 12.),
        4 => (16., 20., 12.),
        5 => (13.28, 22.18, 22.18),
        _ => (10.72, 24.97, 24.97),
    }
}

fn render_block(
    block: &Block,
    first: bool,
    last: bool,
    width: Pixels,
    ctx: &mut Ctx,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let t = ctx.t;
    let mb = if last { px(0.) } else { px(16.) };
    match block {
        Block::Heading { level, inlines, center } => {
            let (size, mt, mb_h) = heading_metrics(*level);
            let underline = *level <= 2;
            div()
                .w_full()
                .when(!first, |el| el.mt(px(mt)))
                .mb(if last { px(0.) } else { px(mb_h) })
                .text_size(px(size))
                .line_height(px((size * 1.25).round()))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(t.contrast)
                .when(underline, |el| el.pt(px(10.)).pb(px(5.)).border_b_1().border_color(t.surface_5))
                .when(underline && first, |el| el.pt(px(0.)))
                .child(render_inlines(inlines, *center, width, ctx, window, cx))
                .into_any_element()
        }
        Block::Paragraph { inlines, center } => div()
            .w_full()
            .mb(mb)
            .child(render_inlines(inlines, *center, width, ctx, window, cx))
            .into_any_element(),
        Block::List { ordered, items } => {
            div()
                .flex()
                .flex_col()
                .mb(mb)
                .pl(px(40.))
                .children(items.iter().enumerate().map(|(i, item)| {
                    let marker = match ordered {
                        Some(start) => format!("{}.", start + i as u64),
                        None => "•".to_string(),
                    };
                    let n = item.len();
                    let inner_width = width - px(40.);
                    let children: Vec<AnyElement> = item
                        .iter()
                        .enumerate()
                        .map(|(j, b)| render_block(b, j == 0, j + 1 == n, inner_width, ctx, window, cx))
                        .collect();
                    div()
                        .relative()
                        .child(
                            div()
                                .absolute()
                                .left(px(-28.))
                                .top_0()
                                .w(px(20.))
                                .flex()
                                .justify_end()
                                .child(marker),
                        )
                        .child(div().flex().flex_col().children(children))
                }))
                .into_any_element()
        }
        Block::Code(code) => div()
            .mb(mb)
            .mt(if first { px(0.) } else { px(16.) })
            .w_full()
            .p(px(16.))
            .rounded(px(12.))
            .border_1()
            .border_color(t.surface_5)
            .bg(t.surface_2)
            .font_family("monospace")
            .text_size(px(12.))
            .line_height(px(18.))
            .text_color(t.contrast)
            .child(code.clone())
            .into_any_element(),
        Block::Quote(blocks) => {
            let n = blocks.len();
            let children: Vec<AnyElement> = blocks
                .iter()
                .enumerate()
                .map(|(j, b)| render_block(b, j == 0, j + 1 == n, width - px(20.), ctx, window, cx))
                .collect();
            div()
                .mb(mb)
                .pl(px(16.))
                .border_l(px(4.))
                .border_color(t.surface_5)
                .text_color(t.base)
                .flex()
                .flex_col()
                .children(children)
                .into_any_element()
        }
        Block::Rule => div()
            .my(px(20.))
            .h(px(1.))
            .w_full()
            .bg(t.surface_5)
            .into_any_element(),
        Block::Table(rows) => {
            let row_count = rows.len();
            div()
                .mb(mb)
                .flex()
                .flex_col()
                .max_w(width)
                .rounded(px(12.))
                .border_1()
                .border_color(t.surface_5)
                .overflow_hidden()
                .children(rows.iter().enumerate().map(|(r, cells)| {
                    let header = r == 0;
                    let cell_count = cells.len().max(1);
                    let cell_w = (width - px(2.)) / cell_count as f32;
                    div()
                        .flex()
                        .bg(if header { t.surface_3 } else if r % 2 == 0 { t.surface_1 } else { t.surface_1_5 })
                        .when(r == 0, |el| el.rounded_t(px(11.)))
                        .when(r + 1 == row_count, |el| el.rounded_b(px(11.)))
                        .when(r + 1 < row_count, |el| el.border_b_1().border_color(t.surface_5))
                        .when(header, |el| el.font_weight(FontWeight::SEMIBOLD))
                        .children(cells.iter().enumerate().map(|(c, cell)| {
                            div()
                                .w(cell_w)
                                .px(px(14.))
                                .py(px(6.))
                                .when(c + 1 < cell_count, |el| el.border_r_1().border_color(t.surface_5))
                                .child(render_inlines(cell, false, cell_w - px(28.), ctx, window, cx))
                        }))
                }))
                .into_any_element()
        }
        Block::Details { summary, blocks } => {
            let n = blocks.len();
            let id = ctx.next_id();
            let open = window.use_keyed_state(id.clone(), cx, |_, _| false);
            let is_open = *open.read(cx);
            let children: Vec<AnyElement> = if is_open {
                blocks
                    .iter()
                    .enumerate()
                    .map(|(j, b)| render_block(b, j == 0, j + 1 == n, width - px(24.), ctx, window, cx))
                    .collect()
            } else {
                Vec::new()
            };
            div()
                .mb(mb)
                .flex()
                .flex_col()
                .rounded(px(12.))
                .border_1()
                .border_color(t.surface_5)
                .bg(t.surface_3)
                .overflow_hidden()
                .child(
                    div()
                        .id(id)
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .p(px(8.))
                        .rounded_t(px(11.))
                        .when(!is_open, |el| el.rounded_b(px(11.)))
                        .bg(t.surface_4)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.contrast)
                        .cursor_pointer()
                        .hover(|s| s.bg(t.surface_5))
                        .on_click(move |_, _, cx| open.update(cx, |o, cx| {
                            *o = !*o;
                            cx.notify();
                        }))
                        .child(
                            super::icon_sized("chevron-down", px(20.), t.base).with_transformation(
                                gpui::Transformation::rotate(gpui::radians(if is_open { std::f32::consts::PI } else { 0. })),
                            ),
                        )
                        .child(render_inlines(summary, false, width - px(40.), ctx, window, cx)),
                )
                .when(is_open, |el| el.child(div().p(px(12.)).flex().flex_col().children(children)))
                .into_any_element()
        }
    }
}

fn highlight(style: Style, t: &Theme) -> HighlightStyle {
    HighlightStyle {
        font_weight: style.bold.then_some(FontWeight::BOLD),
        font_style: style.italic.then_some(FontStyle::Italic),
        strikethrough: style.strike.then_some(StrikethroughStyle { thickness: px(1.), color: None }),
        background_color: style.code.then_some(t.surface_2),
        color: style.code.then_some(t.contrast),
        ..Default::default()
    }
}

fn render_text(
    text: &str,
    runs: &[(Range<usize>, Style)],
    links: &[(Range<usize>, String)],
    ctx: &mut Ctx,
) -> AnyElement {
    let t = ctx.t;
    let mut highlights: Vec<(Range<usize>, HighlightStyle)> = Vec::new();
    // Split into non-overlapping ranges at every boundary so styles can be combined.
    let mut bounds: Vec<usize> = vec![0, text.len()];
    for (r, _) in runs {
        bounds.push(r.start);
        bounds.push(r.end);
    }
    for (r, _) in links {
        bounds.push(r.start);
        bounds.push(r.end);
    }
    bounds.sort_unstable();
    bounds.dedup();
    for pair in bounds.windows(2) {
        let range = pair[0]..pair[1];
        if range.is_empty() || !text.is_char_boundary(range.start) || !text.is_char_boundary(range.end) {
            continue;
        }
        let mut style = HighlightStyle::default();
        for (r, s) in runs {
            if r.start <= range.start && range.end <= r.end {
                style = style.highlight(highlight(*s, t));
            }
        }
        if links.iter().any(|(r, _)| r.start <= range.start && range.end <= r.end) {
            style.color = Some(t.link);
        }
        if style != HighlightStyle::default() {
            highlights.push((range, style));
        }
    }
    let styled = StyledText::new(text.to_string()).with_highlights(highlights);
    if links.is_empty() {
        return styled.into_any_element();
    }
    let ranges: Vec<Range<usize>> = links.iter().map(|(r, _)| r.clone()).collect();
    let urls: Vec<String> = links.iter().map(|(_, u)| u.clone()).collect();
    InteractiveText::new(ctx.next_id(), styled)
        .on_click(ranges, move |index, _, cx| {
            if let Some(url) = urls.get(index) {
                open_link(url, cx);
            }
        })
        .into_any_element()
}

/// Opens a description link: modrinth.com project links stay in the app, others go to the browser.
pub fn open_link(url: &str, cx: &mut App) {
    if let Some(rest) = url
        .strip_prefix("https://modrinth.com/")
        .or_else(|| url.strip_prefix("https://www.modrinth.com/"))
    {
        let mut parts = rest.split(['/', '?', '#']);
        let kind = parts.next().unwrap_or("");
        let slug = parts.next().unwrap_or("");
        if ["mod", "modpack", "resourcepack", "shader", "datapack", "plugin", "project", "server"].contains(&kind)
            && !slug.is_empty()
        {
            crate::shell::navigate(
                crate::router::Route::Project {
                    id: slug.to_string().into(),
                    tab: crate::router::ProjectTab::Description,
                    instance: None,
                },
                cx,
            );
            return;
        }
    }
    if url.starts_with("http://") || url.starts_with("https://") || url.starts_with("mailto:") {
        let _ = open::that_detached(url);
    }
}

fn render_image(
    url: &str,
    link: Option<&String>,
    width: Option<f32>,
    height: Option<f32>,
    max_width: Pixels,
    ctx: &mut Ctx,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let uri: SharedUri = url.to_string().into();
    let natural = window
        .use_asset::<gpui::ImgResourceLoader>(&Resource::Uri(uri.clone()), cx)
        .and_then(|r| r.ok())
        .map(|image| {
            let size = image.size(0);
            (size.width.0 as f32, size.height.0 as f32)
        });
    let (w, h) = match (natural, width, height) {
        (Some((nw, nh)), Some(w), None) if nw > 0. => (w, w * nh / nw),
        (Some((nw, nh)), None, Some(h)) if nh > 0. => (h * nw / nh, h),
        (_, Some(w), Some(h)) => (w, h),
        (Some((nw, nh)), None, None) => (nw, nh),
        _ => (0., 0.),
    };
    let scale = if w > f32::from(max_width) && w > 0. { f32::from(max_width) / w } else { 1. };
    let (w, h) = (w * scale, h * scale);
    let image = img(uri).w(px(w)).h(px(h)).object_fit(gpui::ObjectFit::Contain);
    match link {
        Some(link) => {
            let link = link.clone();
            div()
                .id(ctx.next_id())
                .flex_none()
                .cursor_pointer()
                .on_click(move |_, _, cx| open_link(&link, cx))
                .child(image)
                .into_any_element()
        }
        None => div().flex_none().child(image).into_any_element(),
    }
}

fn render_inlines(
    inlines: &[Inline],
    center: bool,
    width: Pixels,
    ctx: &mut Ctx,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    if let [Inline::Text { text, runs, links }] = inlines {
        return div()
            .w_full()
            .when(center, |el| el.text_center())
            .child(render_text(text, runs, links, ctx))
            .into_any_element();
    }
    let children: Vec<AnyElement> = inlines
        .iter()
        .map(|inline| match inline {
            Inline::Text { text, runs, links } => {
                if text.contains('\n') && text.trim() == "" {
                    div().w_full().into_any_element()
                } else {
                    div().flex_none().max_w(width).child(render_text(text, runs, links, ctx)).into_any_element()
                }
            }
            Inline::Image { url, link, width: w, height: h } => {
                render_image(url, link.as_ref(), *w, *h, width, ctx, window, cx)
            }
        })
        .collect();
    div()
        .w_full()
        .flex()
        .flex_wrap()
        .items_end()
        .gap_x(px(4.))
        .when(center, |el| el.justify_center())
        .children(children)
        .into_any_element()
}
