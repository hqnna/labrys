//! A multi-line text field: the `Textarea.vue` look for forms, and (with `code()`) a monospace
//! editor with a line-number gutter like the Files tab's Ace editor.

use std::ops::Range;

use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, ElementId, ElementInputHandler, Entity,
    EntityInputHandler, EventEmitter, FocusHandle, Focusable, Font, GlobalElementId, KeyBinding,
    LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point,
    ScrollHandle, ShapedLine, SharedString, Style, TextRun, UTF16Selection, Window, actions, div,
    fill, point, prelude::*, px, relative, size,
};
use unicode_segmentation::*;

use crate::theme::ActiveTheme as _;

pub fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("backspace", Backspace, Some("TextArea")),
        KeyBinding::new("delete", Delete, Some("TextArea")),
        KeyBinding::new("left", Left, Some("TextArea")),
        KeyBinding::new("right", Right, Some("TextArea")),
        KeyBinding::new("up", Up, Some("TextArea")),
        KeyBinding::new("down", Down, Some("TextArea")),
        KeyBinding::new("shift-left", SelectLeft, Some("TextArea")),
        KeyBinding::new("shift-right", SelectRight, Some("TextArea")),
        KeyBinding::new("shift-up", SelectUp, Some("TextArea")),
        KeyBinding::new("shift-down", SelectDown, Some("TextArea")),
        KeyBinding::new("home", Home, Some("TextArea")),
        KeyBinding::new("end", End, Some("TextArea")),
        KeyBinding::new("ctrl-home", DocStart, Some("TextArea")),
        KeyBinding::new("ctrl-end", DocEnd, Some("TextArea")),
        KeyBinding::new("pageup", PageUp, Some("TextArea")),
        KeyBinding::new("pagedown", PageDown, Some("TextArea")),
        KeyBinding::new("enter", Newline, Some("TextArea")),
        KeyBinding::new("tab", Tab, Some("TextArea")),
        KeyBinding::new("ctrl-a", SelectAll, Some("TextArea")),
        KeyBinding::new("ctrl-v", Paste, Some("TextArea")),
        KeyBinding::new("ctrl-c", Copy, Some("TextArea")),
        KeyBinding::new("ctrl-x", Cut, Some("TextArea")),
        KeyBinding::new("ctrl-z", Undo, Some("TextArea")),
        KeyBinding::new("ctrl-shift-z", Redo, Some("TextArea")),
        KeyBinding::new("ctrl-y", Redo, Some("TextArea")),
        KeyBinding::new("ctrl-s", Save, Some("TextArea")),
    ]);
}

actions!(
    text_area,
    [
        Backspace, Delete, Left, Right, Up, Down, SelectLeft, SelectRight, SelectUp, SelectDown, Home,
        End, DocStart, DocEnd, PageUp, PageDown, Newline, Tab, SelectAll, Paste, Copy, Cut, Undo, Redo,
        Save,
    ]
);

pub enum TextAreaEvent {
    Changed,
    /// Ctrl+S.
    Save,
}

impl EventEmitter<TextAreaEvent> for TextArea {}

pub struct TextArea {
    focus_handle: FocusHandle,
    content: String,
    placeholder: SharedString,
    selected_range: Range<usize>,
    selection_reversed: bool,
    marked_range: Option<Range<usize>>,
    /// Byte offset where each line starts.
    line_starts: Vec<usize>,
    code: bool,
    read_only: bool,
    scroll: ScrollHandle,
    /// Where the text (right of the gutter) was painted.
    last_bounds: Option<Bounds<Pixels>>,
    last_font: Option<(Font, Pixels)>,
    is_selecting: bool,
    reveal_cursor: bool,
    undo: Vec<(String, Range<usize>)>,
    redo: Vec<(String, Range<usize>)>,
    /// Highlighted ranges (find matches) and which one is current.
    highlights: Vec<Range<usize>>,
    current_highlight: Option<usize>,
    /// Gutter, active line and active gutter cell backgrounds (Ace's theme colors).
    editor_colors: Option<(gpui::Hsla, gpui::Hsla, gpui::Hsla)>,
}

impl TextArea {
    pub fn new(placeholder: impl Into<SharedString>, cx: &mut Context<Self>) -> Self {
        Self {
            focus_handle: cx.focus_handle(),
            content: String::new(),
            placeholder: placeholder.into(),
            selected_range: 0..0,
            selection_reversed: false,
            marked_range: None,
            line_starts: vec![0],
            code: false,
            read_only: false,
            scroll: ScrollHandle::new(),
            last_bounds: None,
            last_font: None,
            is_selecting: false,
            reveal_cursor: false,
            undo: Vec::new(),
            redo: Vec::new(),
            highlights: Vec::new(),
            current_highlight: None,
            editor_colors: None,
        }
    }

    /// Paints the gutter and the cursor's line like an Ace theme: `gutter` behind the line
    /// numbers, `active_line` behind the cursor's line and `active_gutter` beside it.
    pub fn editor_colors(mut self, gutter: gpui::Hsla, active_line: gpui::Hsla, active_gutter: gpui::Hsla) -> Self {
        self.editor_colors = Some((gutter, active_line, active_gutter));
        self
    }

    /// Monospace text with a line-number gutter.
    pub fn code(mut self) -> Self {
        self.code = true;
        self
    }

    pub fn set_read_only(&mut self, read_only: bool) {
        self.read_only = read_only;
    }

    pub fn text(&self) -> &str {
        &self.content
    }

    /// Replaces the whole text, clearing undo history and moving the cursor to the start.
    pub fn set_text(&mut self, text: impl Into<String>, cx: &mut Context<Self>) {
        self.content = text.into().replace("\r\n", "\n");
        self.reindex();
        self.selected_range = 0..0;
        self.undo.clear();
        self.redo.clear();
        self.scroll.set_offset(point(px(0.), px(0.)));
        cx.emit(TextAreaEvent::Changed);
        cx.notify();
    }

    pub fn set_highlights(&mut self, ranges: Vec<Range<usize>>, current: Option<usize>, cx: &mut Context<Self>) {
        self.highlights = ranges;
        self.current_highlight = current;
        if let Some(range) = current.and_then(|i| self.highlights.get(i)).cloned() {
            self.selected_range = range;
            self.selection_reversed = false;
            self.reveal_cursor = true;
        }
        cx.notify();
    }

    /// Replaces `range` as one undoable edit.
    pub fn replace_range(&mut self, range: Range<usize>, text: &str, cx: &mut Context<Self>) {
        self.push_undo();
        self.content.replace_range(range.clone(), text);
        self.reindex();
        let end = range.start + text.len();
        self.selected_range = end..end;
        cx.emit(TextAreaEvent::Changed);
        cx.notify();
    }

    fn reindex(&mut self) {
        self.line_starts = std::iter::once(0)
            .chain(self.content.match_indices('\n').map(|(i, _)| i + 1))
            .collect();
    }

    fn line_of(&self, offset: usize) -> usize {
        match self.line_starts.binary_search(&offset) {
            Ok(i) => i,
            Err(i) => i - 1,
        }
    }

    fn line_range(&self, line: usize) -> Range<usize> {
        let start = self.line_starts[line];
        let end = self.line_starts.get(line + 1).map(|s| s - 1).unwrap_or(self.content.len());
        start..end
    }

    fn cursor_offset(&self) -> usize {
        if self.selection_reversed { self.selected_range.start } else { self.selected_range.end }
    }

    fn push_undo(&mut self) {
        self.undo.push((self.content.clone(), self.selected_range.clone()));
        if self.undo.len() > 200 {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    fn move_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        self.selected_range = offset..offset;
        self.selection_reversed = false;
        self.reveal_cursor = true;
        cx.notify();
    }

    fn select_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        if self.selection_reversed {
            self.selected_range.start = offset
        } else {
            self.selected_range.end = offset
        }
        if self.selected_range.end < self.selected_range.start {
            self.selection_reversed = !self.selection_reversed;
            self.selected_range = self.selected_range.end..self.selected_range.start;
        }
        self.reveal_cursor = true;
        cx.notify();
    }

    fn previous_boundary(&self, offset: usize) -> usize {
        self.content.grapheme_indices(true).rev().find_map(|(i, _)| (i < offset).then_some(i)).unwrap_or(0)
    }

    fn next_boundary(&self, offset: usize) -> usize {
        self.content
            .grapheme_indices(true)
            .find_map(|(i, _)| (i > offset).then_some(i))
            .unwrap_or(self.content.len())
    }

    fn shape(&self, line: usize, window: &mut Window) -> Option<ShapedLine> {
        let (font, font_size) = self.last_font.clone()?;
        let text: SharedString = self.content[self.line_range(line)].to_string().into();
        let run = TextRun { len: text.len(), font, color: gpui::black(), background_color: None, underline: None, strikethrough: None };
        Some(window.text_system().shape_line(text, font_size, &[run], None))
    }

    /// The offset `lines` lines above or below the cursor, keeping its x position.
    fn vertical(&self, lines: isize, window: &mut Window) -> usize {
        let cursor = self.cursor_offset();
        let line = self.line_of(cursor);
        let target = line as isize + lines;
        if target < 0 {
            return 0;
        }
        if target as usize >= self.line_starts.len() {
            return self.content.len();
        }
        let target = target as usize;
        let x = self.shape(line, window).map(|l| l.x_for_index(cursor - self.line_starts[line])).unwrap_or_default();
        let index = self.shape(target, window).map(|l| l.closest_index_for_x(x)).unwrap_or(0);
        (self.line_starts[target] + index).min(self.line_range(target).end)
    }

    fn page_lines(&self, window: &Window) -> isize {
        let height = self.scroll.bounds().size.height;
        ((height / window.line_height()) as isize - 1).max(1)
    }

    fn index_for_position(&self, position: Point<Pixels>, window: &mut Window) -> usize {
        let Some(bounds) = self.last_bounds else { return 0 };
        let line_height = window.line_height();
        if position.y < bounds.top() {
            return 0;
        }
        let line = ((position.y - bounds.top()) / line_height) as usize;
        if line >= self.line_starts.len() {
            return self.content.len();
        }
        let index = self.shape(line, window).map(|l| l.closest_index_for_x(position.x - bounds.left())).unwrap_or(0);
        self.line_starts[line] + index
    }

    fn insert(&mut self, text: &str, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        self.push_undo();
        let range = self.marked_range.take().unwrap_or(self.selected_range.clone());
        self.content.replace_range(range.clone(), text);
        self.reindex();
        let end = range.start + text.len();
        self.selected_range = end..end;
        self.selection_reversed = false;
        self.reveal_cursor = true;
        cx.emit(TextAreaEvent::Changed);
        cx.notify();
    }

    fn backspace(&mut self, _: &Backspace, _: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            let prev = self.previous_boundary(self.cursor_offset());
            self.select_to(prev, cx);
        }
        self.insert("", cx);
    }

    fn delete(&mut self, _: &Delete, _: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            let next = self.next_boundary(self.cursor_offset());
            self.select_to(next, cx);
        }
        self.insert("", cx);
    }

    fn left(&mut self, _: &Left, _: &mut Window, cx: &mut Context<Self>) {
        let to = if self.selected_range.is_empty() {
            self.previous_boundary(self.cursor_offset())
        } else {
            self.selected_range.start
        };
        self.move_to(to, cx);
    }

    fn right(&mut self, _: &Right, _: &mut Window, cx: &mut Context<Self>) {
        let to = if self.selected_range.is_empty() {
            self.next_boundary(self.cursor_offset())
        } else {
            self.selected_range.end
        };
        self.move_to(to, cx);
    }

    fn up(&mut self, _: &Up, window: &mut Window, cx: &mut Context<Self>) {
        let to = self.vertical(-1, window);
        self.move_to(to, cx);
    }

    fn down(&mut self, _: &Down, window: &mut Window, cx: &mut Context<Self>) {
        let to = self.vertical(1, window);
        self.move_to(to, cx);
    }

    fn page_up(&mut self, _: &PageUp, window: &mut Window, cx: &mut Context<Self>) {
        let to = self.vertical(-self.page_lines(window), window);
        self.move_to(to, cx);
    }

    fn page_down(&mut self, _: &PageDown, window: &mut Window, cx: &mut Context<Self>) {
        let to = self.vertical(self.page_lines(window), window);
        self.move_to(to, cx);
    }

    fn select_left(&mut self, _: &SelectLeft, _: &mut Window, cx: &mut Context<Self>) {
        let to = self.previous_boundary(self.cursor_offset());
        self.select_to(to, cx);
    }

    fn select_right(&mut self, _: &SelectRight, _: &mut Window, cx: &mut Context<Self>) {
        let to = self.next_boundary(self.cursor_offset());
        self.select_to(to, cx);
    }

    fn select_up(&mut self, _: &SelectUp, window: &mut Window, cx: &mut Context<Self>) {
        let to = self.vertical(-1, window);
        self.select_to(to, cx);
    }

    fn select_down(&mut self, _: &SelectDown, window: &mut Window, cx: &mut Context<Self>) {
        let to = self.vertical(1, window);
        self.select_to(to, cx);
    }

    fn home(&mut self, _: &Home, _: &mut Window, cx: &mut Context<Self>) {
        let line = self.line_of(self.cursor_offset());
        self.move_to(self.line_starts[line], cx);
    }

    fn end(&mut self, _: &End, _: &mut Window, cx: &mut Context<Self>) {
        let line = self.line_of(self.cursor_offset());
        self.move_to(self.line_range(line).end, cx);
    }

    fn doc_start(&mut self, _: &DocStart, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, cx);
    }

    fn doc_end(&mut self, _: &DocEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.content.len(), cx);
    }

    fn newline(&mut self, _: &Newline, _: &mut Window, cx: &mut Context<Self>) {
        // Keep the current line's indentation, like Ace.
        let line = self.line_of(self.cursor_offset());
        let indent: String = self.content[self.line_range(line)].chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        self.insert(&format!("\n{}", if self.code { indent.as_str() } else { "" }), cx);
    }

    fn tab(&mut self, _: &Tab, window: &mut Window, cx: &mut Context<Self>) {
        if self.code {
            self.insert("    ", cx);
        } else {
            window.focus_next(cx);
        }
    }

    fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        self.selected_range = 0..self.content.len();
        self.selection_reversed = false;
        cx.notify();
    }

    fn paste(&mut self, _: &Paste, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.insert(&text.replace("\r\n", "\n"), cx);
        }
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if !self.selected_range.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(self.content[self.selected_range.clone()].to_string()));
        }
    }

    fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        if !self.selected_range.is_empty() && !self.read_only {
            self.copy(&Copy, window, cx);
            self.insert("", cx);
        }
    }

    fn undo(&mut self, _: &Undo, _: &mut Window, cx: &mut Context<Self>) {
        if let Some((content, selection)) = self.undo.pop() {
            self.redo.push((std::mem::replace(&mut self.content, content), self.selected_range.clone()));
            self.reindex();
            self.selected_range = selection;
            self.reveal_cursor = true;
            cx.emit(TextAreaEvent::Changed);
            cx.notify();
        }
    }

    fn redo(&mut self, _: &Redo, _: &mut Window, cx: &mut Context<Self>) {
        if let Some((content, selection)) = self.redo.pop() {
            self.undo.push((std::mem::replace(&mut self.content, content), self.selected_range.clone()));
            self.reindex();
            self.selected_range = selection;
            self.reveal_cursor = true;
            cx.emit(TextAreaEvent::Changed);
            cx.notify();
        }
    }

    fn save(&mut self, _: &Save, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(TextAreaEvent::Save);
    }

    fn on_mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.is_selecting = true;
        window.focus(&self.focus_handle, cx);
        let index = self.index_for_position(event.position, window);
        if event.modifiers.shift {
            self.select_to(index, cx);
        } else if event.click_count == 2 {
            let line = self.line_of(index);
            let range = self.line_range(line);
            let text = &self.content[range.clone()];
            let local = index - range.start;
            let start = text[..local].rfind(|c: char| !c.is_alphanumeric() && c != '_').map(|i| i + 1).unwrap_or(0);
            let end = text[local..].find(|c: char| !c.is_alphanumeric() && c != '_').map(|i| local + i).unwrap_or(text.len());
            self.selected_range = range.start + start..range.start + end;
            self.selection_reversed = false;
            cx.notify();
        } else {
            self.move_to(index, cx);
        }
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.is_selecting = false;
    }

    fn on_mouse_move(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_selecting {
            let index = self.index_for_position(event.position, window);
            self.select_to(index, cx);
        }
    }

    fn utf16_to_offset(&self, utf16: usize) -> usize {
        let mut utf8 = 0;
        let mut count = 0;
        for ch in self.content.chars() {
            if count >= utf16 {
                break;
            }
            count += ch.len_utf16();
            utf8 += ch.len_utf8();
        }
        utf8
    }

    fn offset_to_utf16(&self, offset: usize) -> usize {
        self.content[..offset.min(self.content.len())].encode_utf16().count()
    }
}

impl EntityInputHandler for TextArea {
    fn text_for_range(&mut self, range: Range<usize>, actual: &mut Option<Range<usize>>, _: &mut Window, _: &mut Context<Self>) -> Option<String> {
        let range = self.utf16_to_offset(range.start)..self.utf16_to_offset(range.end);
        actual.replace(self.offset_to_utf16(range.start)..self.offset_to_utf16(range.end));
        Some(self.content[range].to_string())
    }

    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.offset_to_utf16(self.selected_range.start)..self.offset_to_utf16(self.selected_range.end),
            reversed: self.selection_reversed,
        })
    }

    fn set_selected_text_range(&mut self, range: Range<usize>, _: &mut Window, cx: &mut Context<Self>) {
        self.selected_range = self.utf16_to_offset(range.start)..self.utf16_to_offset(range.end);
        cx.notify();
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.offset_to_utf16(self.content.len()))
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked_range.as_ref().map(|r| self.offset_to_utf16(r.start)..self.offset_to_utf16(r.end))
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.marked_range = None;
        cx.notify();
    }

    fn replace_text_in_range(&mut self, range: Option<Range<usize>>, text: &str, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(range) = range {
            self.selected_range = self.utf16_to_offset(range.start)..self.utf16_to_offset(range.end);
        }
        self.insert(text, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_only {
            return;
        }
        let range = range
            .map(|r| self.utf16_to_offset(r.start)..self.utf16_to_offset(r.end))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());
        self.content.replace_range(range.clone(), text);
        self.reindex();
        self.marked_range = (!text.is_empty()).then(|| range.start..range.start + text.len());
        self.selected_range = range.start + text.len()..range.start + text.len();
        cx.notify();
    }

    fn bounds_for_range(&mut self, range: Range<usize>, _: Bounds<Pixels>, window: &mut Window, _: &mut Context<Self>) -> Option<Bounds<Pixels>> {
        let bounds = self.last_bounds?;
        let offset = self.utf16_to_offset(range.start);
        let line = self.line_of(offset);
        let x = self.shape(line, window)?.x_for_index(offset - self.line_starts[line]);
        let line_height = window.line_height();
        Some(Bounds::new(point(bounds.left() + x, bounds.top() + line_height * line as f32), size(px(2.), line_height)))
    }

    fn character_index_for_point(&mut self, point: Point<Pixels>, window: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        let index = self.index_for_position(point, window);
        Some(self.offset_to_utf16(index))
    }
}

/// Paints the visible lines (and gutter) of a `TextArea`.
struct TextAreaElement {
    area: Entity<TextArea>,
}

const GUTTER_PAD: f32 = 12.;

impl Element for TextAreaElement {
    type RequestLayoutState = ();
    type PrepaintState = Pixels;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&gpui::InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
        let lines = self.area.read(cx).line_starts.len();
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = (window.line_height() * lines as f32).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&gpui::InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), window: &mut Window, cx: &mut App) -> Pixels {
        let style = window.text_style();
        let font_size = style.font_size.to_pixels(window.rem_size());
        let line_height = window.line_height();
        let area = self.area.read(cx);
        let gutter = if area.code {
            let digits = area.line_starts.len().to_string().len().max(2);
            let probe: SharedString = "0".repeat(digits).into();
            let run = TextRun { len: probe.len(), font: style.font(), color: gpui::black(), background_color: None, underline: None, strikethrough: None };
            window.text_system().shape_line(probe, font_size, &[run], None).width + px(GUTTER_PAD * 2.)
        } else {
            px(0.)
        };
        let reveal = area.reveal_cursor;
        let cursor_line = area.line_of(area.cursor_offset());
        let scroll = area.scroll.clone();
        self.area.update(cx, |area, _| {
            area.last_font = Some((style.font(), font_size));
            area.last_bounds = Some(Bounds::new(point(bounds.left() + gutter, bounds.top()), size(bounds.size.width - gutter, bounds.size.height)));
            area.reveal_cursor = false;
        });
        if reveal {
            let viewport = scroll.bounds();
            let top = bounds.top() + line_height * cursor_line as f32;
            let mut offset = scroll.offset();
            if top < viewport.top() {
                offset.y += viewport.top() - top;
            } else if top + line_height > viewport.bottom() {
                offset.y -= top + line_height - viewport.bottom();
            }
            if offset != scroll.offset() {
                scroll.set_offset(offset);
                window.refresh();
            }
        }
        gutter
    }

    fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&gpui::InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), gutter: &mut Pixels, window: &mut Window, cx: &mut App) {
        let gutter = *gutter;
        let focus = self.area.read(cx).focus_handle.clone();
        let text_bounds = Bounds::new(point(bounds.left() + gutter, bounds.top()), size(bounds.size.width - gutter, bounds.size.height));
        window.handle_input(&focus, ElementInputHandler::new(text_bounds, self.area.clone()), cx);
        let t = cx.theme().clone();
        let style = window.text_style();
        let font_size = style.font_size.to_pixels(window.rem_size());
        let line_height = window.line_height();
        let mask = window.content_mask().bounds;
        let area = self.area.read(cx);
        let first = (((mask.top() - bounds.top()) / line_height).floor().max(0.)) as usize;
        let last = ((((mask.bottom() - bounds.top()) / line_height).ceil()) as usize).min(area.line_starts.len());
        let focused = focus.is_focused(window);
        let cursor = area.cursor_offset();
        let cursor_line = area.line_of(cursor);
        let selection = area.selected_range.clone();
        let placeholder = area.content.is_empty().then(|| area.placeholder.clone()).filter(|p| !p.is_empty());
        let visible: Vec<(usize, Range<usize>, SharedString)> = (first..last)
            .map(|i| {
                let range = area.line_range(i);
                let text: SharedString = area.content[range.clone()].to_string().into();
                (i, range, text)
            })
            .collect();
        let run = |len: usize, color| TextRun { len, font: style.font(), color, background_color: None, underline: None, strikethrough: None };

        if let Some(text) = placeholder {
            let line = window.text_system().shape_line(text.clone(), font_size, &[run(text.len(), t.secondary)], None);
            let _ = line.paint(text_bounds.origin, line_height, gpui::TextAlign::Left, None, window, cx);
        }
        let mut lines = Vec::new();
        for (i, range, text) in visible {
            let shaped = window.text_system().shape_line(text.clone(), font_size, &[run(text.len(), style.color)], None);
            lines.push((i, range, shaped));
        }
        let area = self.area.read(cx);
        let highlights = area.highlights.clone();
        let current = area.current_highlight;
        let code = area.code;
        if let Some((gutter_bg, active_line, active_gutter)) = area.editor_colors {
            window.paint_quad(fill(
                Bounds::from_corners(point(bounds.left(), mask.top()), point(bounds.left() + gutter, mask.bottom())),
                gutter_bg,
            ));
            let y = bounds.top() + line_height * cursor_line as f32;
            window.paint_quad(fill(
                Bounds::from_corners(point(bounds.left(), y), point(bounds.left() + gutter, y + line_height)),
                active_gutter,
            ));
            window.paint_quad(fill(
                Bounds::from_corners(point(text_bounds.left(), y), point(bounds.right(), y + line_height)),
                active_line,
            ));
        }
        for (i, range, shaped) in &lines {
            let y = bounds.top() + line_height * *i as f32;
            if code {
                let number: SharedString = (i + 1).to_string().into();
                let color = if *i == cursor_line && focused { t.base } else { t.secondary };
                let n = window.text_system().shape_line(number.clone(), font_size, &[run(number.len(), color)], None);
                let x = bounds.left() + gutter - px(GUTTER_PAD) - n.width;
                let _ = n.paint(point(x, y), line_height, gpui::TextAlign::Left, None, window, cx);
            }
            let x_of = |offset: usize| shaped.x_for_index(offset.clamp(range.start, range.end) - range.start);
            for (h, hr) in highlights.iter().enumerate() {
                if hr.end < range.start || hr.start > range.end {
                    continue;
                }
                let color = if Some(h) == current { t.orange.opacity(0.45) } else { t.orange.opacity(0.2) };
                window.paint_quad(fill(
                    Bounds::from_corners(point(text_bounds.left() + x_of(hr.start), y), point(text_bounds.left() + x_of(hr.end), y + line_height)),
                    color,
                ));
            }
            if !selection.is_empty() && selection.start <= range.end && selection.end >= range.start {
                let mut right = text_bounds.left() + x_of(selection.end);
                if selection.end > range.end {
                    right += px(6.);
                }
                window.paint_quad(fill(
                    Bounds::from_corners(point(text_bounds.left() + x_of(selection.start), y), point(right, y + line_height)),
                    t.brand_highlight,
                ));
            }
            let _ = shaped.paint(point(text_bounds.left(), y), line_height, gpui::TextAlign::Left, None, window, cx);
            if focused && selection.is_empty() && cursor >= range.start && cursor <= range.end {
                window.paint_quad(fill(
                    Bounds::new(point(text_bounds.left() + x_of(cursor), y), size(px(2.), line_height)),
                    t.contrast,
                ));
            }
        }
    }
}

impl Render for TextArea {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let area = div()
            .id("text-area")
            .key_context("TextArea")
            .track_focus(&self.focus_handle)
            .cursor(CursorStyle::IBeam)
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .when(self.code, |el| el.font_family("monospace").text_size(px(14.)).line_height(px(20.)))
            .text_color(t.contrast)
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::up))
            .on_action(cx.listener(Self::down))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_up))
            .on_action(cx.listener(Self::select_down))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::doc_start))
            .on_action(cx.listener(Self::doc_end))
            .on_action(cx.listener(Self::page_up))
            .on_action(cx.listener(Self::page_down))
            .on_action(cx.listener(Self::newline))
            .on_action(cx.listener(Self::tab))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::redo))
            .on_action(cx.listener(Self::save))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .child(TextAreaElement { area: cx.entity() });
        let key = ("text-area-scrollbar", cx.entity_id().as_u64() as usize);
        crate::ui::with_scrollbar(area, key, Some(&self.scroll.clone()), crate::ui::ScrollbarStyle::Native, window, cx)
    }
}

impl Focusable for TextArea {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}
