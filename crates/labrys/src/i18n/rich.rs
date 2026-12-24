//! Rich-text messages: tags such as `<bold>{ $name }</bold>` stay literal markup in the `.ftl`
//! files (as in the original's `<IntlFormatted>` messages) and are split here so callers can style
//! or link each tagged part.

use std::rc::Rc;

use gpui::{App, ElementId, HighlightStyle, InteractiveText, StyledText, Window};

/// One run of formatted text and the innermost tag it sits in (`<tag/>` gives an empty run).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Segment {
    pub text: String,
    pub tag: Option<String>,
}

fn tag_at(s: &str) -> Option<(usize, bool, &str, bool)> {
    let rest = s.strip_prefix('<')?;
    let (closing, rest) = match rest.strip_prefix('/') {
        Some(rest) => (true, rest),
        None => (false, rest),
    };
    let name_len = rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'))?;
    if name_len == 0 || !rest.as_bytes()[0].is_ascii_alphabetic() {
        return None;
    }
    let name = &rest[..name_len];
    let after = &rest[name_len..];
    let (self_closing, tail) = match after.strip_prefix("/>") {
        Some(_) if !closing => (true, 2),
        _ if after.starts_with('>') => (false, 1),
        _ => return None,
    };
    Some((1 + usize::from(closing) + name_len + tail, closing, name, self_closing))
}

/// Splits a formatted message at its tags.
pub fn rich(message: &str) -> Vec<Segment> {
    let mut out = Vec::new();
    let mut stack: Vec<String> = Vec::new();
    let mut text = String::new();
    let mut rest = message;
    let flush = |text: &mut String, stack: &[String], out: &mut Vec<Segment>| {
        if !text.is_empty() {
            out.push(Segment { text: std::mem::take(text), tag: stack.last().cloned() });
        }
    };
    while let Some(pos) = rest.find('<') {
        text.push_str(&rest[..pos]);
        rest = &rest[pos..];
        match tag_at(rest) {
            Some((len, closing, name, self_closing)) if !closing || stack.last().is_some_and(|t| t == name) => {
                flush(&mut text, &stack, &mut out);
                if self_closing {
                    out.push(Segment { text: String::new(), tag: Some(name.to_string()) });
                } else if closing {
                    if out.last().is_none_or(|s: &Segment| s.tag.as_deref() != Some(name)) {
                        out.push(Segment { text: String::new(), tag: Some(name.to_string()) });
                    }
                    stack.pop();
                } else {
                    stack.push(name.to_string());
                }
                rest = &rest[len..];
            }
            _ => {
                text.push('<');
                rest = &rest[1..];
            }
        }
    }
    text.push_str(rest);
    flush(&mut text, &stack, &mut out);
    out
}

/// Lays out `segments` as one wrapping text, styling each tagged part with `style(tag)`;
/// clicking a tagged part calls `on_click(tag)`.
pub fn rich_text(
    id: impl Into<ElementId>,
    segments: Vec<Segment>,
    style: impl Fn(&str) -> HighlightStyle,
    on_click: impl Fn(&str, &mut Window, &mut App) + 'static,
) -> InteractiveText {
    let mut text = String::new();
    let mut highlights = Vec::new();
    let mut tags = Vec::new();
    for segment in segments {
        let start = text.len();
        text.push_str(&segment.text);
        if let Some(tag) = segment.tag {
            highlights.push((start..text.len(), style(&tag)));
            tags.push((start..text.len(), tag));
        }
    }
    let ranges = tags.iter().map(|(range, _)| range.clone()).collect();
    let tags: Rc<Vec<String>> = Rc::new(tags.into_iter().map(|(_, tag)| tag).collect());
    InteractiveText::new(id, StyledText::new(text).with_highlights(highlights))
        .on_click(ranges, move |index, window, cx| on_click(&tags[index], window, cx))
}
