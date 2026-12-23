//! `ImageViewerEditor` in edit mode (`editor.vue`, `toolbar.vue`, `controls.vue`,
//! `use-image-editor.ts`): select/move/resize, crop, pen, highlight, eraser, arrow, rectangle,
//! ellipse, text and censor annotations with undo/redo and zoom, exported as a cropped PNG and
//! saved as a copy or over the original with `save_edited_screenshot`.

use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;

use anyhow::Context as _;
use gpui::{
    Anchor, App, AppContext as _, Bounds, Context, Entity, EventEmitter, FocusHandle, FontWeight, Hsla,
    InteractiveElement, IntoElement, KeyDownEvent, LineCap, LineJoin, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ObjectFit, ParentElement, PathBuilder, PathStyle, Pixels, Point, Render, ScrollEvent,
    SharedString, StatefulInteractiveElement, StrokeOptions, Styled, StyledImage as _, TextAlign, TextRun, Window,
    canvas, div, img, linear_color_stop, linear_gradient, point, prelude::FluentBuilder as _, px, size,
};
use theseus::instance::{InstanceScreenshot, ScreenshotEditSaveMode};

use crate::theme::ActiveTheme as _;
use crate::ui::{
    Button, ButtonColor, ButtonKind, InputEvent, MenuItem, SegmentedControl, TextInput, TextSize as _,
    Tooltip, open_menu,
};

const MIN_ZOOM: f32 = 0.25;
const MAX_ZOOM: f32 = 4.;
const SELECTION: u32 = 0x1bd96a;
const CONTROL_SIZE: f32 = 14.;
const CONTROL_PADDING: f32 = 3.;
const TEXT_LINE_HEIGHT: f32 = 1.16;
/// Where Inter's baseline sits in a `TEXT_LINE_HEIGHT` line, as a multiple of the font size.
const TEXT_BASELINE: f32 = 0.943;

type Pt = Point<f32>;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    Select,
    Crop,
    Pen,
    Highlight,
    Eraser,
    Arrow,
    Rectangle,
    Ellipse,
    Text,
    Censor,
}

/// `toolGroups` in `toolbar.vue`: (tool, label, icon, shortcut).
const TOOL_GROUPS: &[&[(Tool, &str, &str, &str)]] = &[
    &[(Tool::Select, "Select", "mouse-pointer-2", "V"), (Tool::Crop, "Crop", "crop", "K")],
    &[
        (Tool::Pen, "Pen", "pencil", "P"),
        (Tool::Highlight, "Highlight", "highlighter", "H"),
        (Tool::Eraser, "Eraser", "eraser", "E"),
    ],
    &[
        (Tool::Arrow, "Arrow", "move-up-right", "A"),
        (Tool::Rectangle, "Rectangle", "square", "R"),
        (Tool::Ellipse, "Ellipse", "circle", "O"),
    ],
    &[(Tool::Text, "Text", "type", "T"), (Tool::Censor, "Censor", "eye-off", "C")],
];

#[derive(Clone, Copy, PartialEq, Debug, Default)]
struct Rect {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

impl Rect {
    fn from_points(a: Pt, b: Pt) -> Self {
        Self { x: a.x.min(b.x), y: a.y.min(b.y), w: (a.x - b.x).abs(), h: (a.y - b.y).abs() }
    }

    fn contains(&self, p: Pt) -> bool {
        p.x >= self.x && p.x <= self.x + self.w && p.y >= self.y && p.y <= self.y + self.h
    }

    fn inflate(&self, d: f32) -> Self {
        Self { x: self.x - d, y: self.y - d, w: self.w + 2. * d, h: self.h + 2. * d }
    }

    fn union_point(self, p: Pt) -> Self {
        let (x0, y0) = (self.x.min(p.x), self.y.min(p.y));
        let (x1, y1) = ((self.x + self.w).max(p.x), (self.y + self.h).max(p.y));
        Self { x: x0, y: y0, w: x1 - x0, h: y1 - y0 }
    }

    fn of_points(points: &[Pt]) -> Self {
        let first = points.first().copied().unwrap_or_default();
        points.iter().fold(Self { x: first.x, y: first.y, w: 0., h: 0. }, |r, p| r.union_point(*p))
    }

    fn map(&self, p: Pt, to: &Rect) -> Pt {
        let sx = if self.w > 0. { to.w / self.w } else { 1. };
        let sy = if self.h > 0. { to.h / self.h } else { 1. };
        point(to.x + (p.x - self.x) * sx, to.y + (p.y - self.y) * sy)
    }
}

/// One annotation. Coordinates are image pixels.
#[derive(Clone, PartialEq, Debug)]
enum Shape {
    Pen { points: Vec<Pt>, color: u32, width: f32, highlight: bool },
    Rectangle { rect: Rect, color: u32, width: f32 },
    Ellipse { rect: Rect, color: u32, width: f32 },
    Arrow { from: Pt, to: Pt, color: u32, width: f32 },
    Text { at: Pt, text: String, color: u32, size: f32 },
    Censor { rect: Rect, color: u32 },
}

impl Shape {
    fn kind(&self) -> Tool {
        match self {
            Self::Pen { highlight: true, .. } => Tool::Highlight,
            Self::Pen { .. } => Tool::Pen,
            Self::Rectangle { .. } => Tool::Rectangle,
            Self::Ellipse { .. } => Tool::Ellipse,
            Self::Arrow { .. } => Tool::Arrow,
            Self::Text { .. } => Tool::Text,
            Self::Censor { .. } => Tool::Censor,
        }
    }

    /// The bounding box fabric hit-tests and outlines; `text_width` is the measured text width.
    fn bbox(&self, text_width: f32) -> Rect {
        match self {
            Self::Pen { points, width, .. } => Rect::of_points(points).inflate(width / 2.),
            Self::Rectangle { rect, width, .. } | Self::Ellipse { rect, width, .. } => {
                Rect { w: rect.w + width, h: rect.h + width, ..*rect }
            }
            Self::Arrow { from, to, width, .. } => {
                let mut r = Rect::of_points(&[*from, *to]).inflate(width / 2.);
                for p in arrow_head(*from, *to, *width) {
                    r = r.union_point(p);
                }
                r
            }
            Self::Text { at, text, size, .. } => {
                let lines = text.split('\n').count().max(1) as f32;
                Rect { x: at.x, y: at.y, w: text_width.max(1.), h: size * TEXT_LINE_HEIGHT * lines }
            }
            Self::Censor { rect, .. } => *rect,
        }
    }

    fn translate(&mut self, d: Pt) {
        let mv = |p: &mut Pt| *p = point(p.x + d.x, p.y + d.y);
        match self {
            Self::Pen { points, .. } => points.iter_mut().for_each(mv),
            Self::Rectangle { rect, .. } | Self::Ellipse { rect, .. } | Self::Censor { rect, .. } => {
                rect.x += d.x;
                rect.y += d.y;
            }
            Self::Arrow { from, to, .. } => {
                mv(from);
                mv(to);
            }
            Self::Text { at, .. } => mv(at),
        }
    }

    /// Scales the shape so its bounding box `from` becomes `to`.
    fn map(&mut self, from: &Rect, to: &Rect) {
        let map_rect = |r: &mut Rect| {
            let a = from.map(point(r.x, r.y), to);
            let b = from.map(point(r.x + r.w, r.y + r.h), to);
            *r = Rect::from_points(a, b);
        };
        match self {
            Self::Pen { points, .. } => points.iter_mut().for_each(|p| *p = from.map(*p, to)),
            Self::Rectangle { rect, .. } | Self::Ellipse { rect, .. } | Self::Censor { rect, .. } => map_rect(rect),
            Self::Arrow { from: a, to: b, .. } => {
                *a = from.map(*a, to);
                *b = from.map(*b, to);
            }
            Self::Text { at, size, .. } => {
                *at = from.map(*at, to);
                if from.h > 0. {
                    *size = (*size * to.h / from.h).max(1.);
                }
            }
        }
    }

    fn color(&self) -> Option<u32> {
        match self {
            Self::Pen { color, .. }
            | Self::Rectangle { color, .. }
            | Self::Ellipse { color, .. }
            | Self::Arrow { color, .. }
            | Self::Text { color, .. } => Some(*color),
            Self::Censor { .. } => None,
        }
    }

    fn set_color(&mut self, c: u32) {
        match self {
            Self::Pen { color, .. }
            | Self::Rectangle { color, .. }
            | Self::Ellipse { color, .. }
            | Self::Arrow { color, .. }
            | Self::Text { color, .. } => *color = c,
            Self::Censor { .. } => {}
        }
    }

    fn stroke_width(&self) -> Option<f32> {
        match self {
            Self::Pen { width, .. } | Self::Rectangle { width, .. } | Self::Ellipse { width, .. } | Self::Arrow { width, .. } => {
                Some(*width)
            }
            _ => None,
        }
    }

    fn set_stroke_width(&mut self, w: f32) {
        match self {
            Self::Pen { width, .. } | Self::Rectangle { width, .. } | Self::Ellipse { width, .. } | Self::Arrow { width, .. } => {
                *width = w
            }
            _ => {}
        }
    }
}

/// The arrow head `Triangle` (width 4w, height 5w) centred on the end point, pointing away from the start.
fn arrow_head(from: Pt, to: Pt, width: f32) -> [Pt; 3] {
    let (dx, dy) = (to.x - from.x, to.y - from.y);
    let len = (dx * dx + dy * dy).sqrt().max(f32::EPSILON);
    let (ux, uy) = (dx / len, dy / len);
    let (hw, hh) = (width * 2., width * 2.5);
    [
        point(to.x + ux * hh, to.y + uy * hh),
        point(to.x - ux * hh - uy * hw, to.y - uy * hh + ux * hw),
        point(to.x - ux * hh + uy * hw, to.y - uy * hh - ux * hw),
    ]
}

fn ellipse_points(rect: &Rect, inset: f32) -> Vec<Pt> {
    let (rx, ry) = (rect.w / 2., rect.h / 2.);
    let (cx, cy) = (rect.x + inset + rx, rect.y + inset + ry);
    (0..96)
        .map(|i| {
            let a = i as f32 / 96. * std::f32::consts::TAU;
            point(cx + rx * a.cos(), cy + ry * a.sin())
        })
        .collect()
}

fn hsla_of(c: u32, alpha: f32) -> Hsla {
    let mut color: Hsla = gpui::rgb(c).into();
    color.a = alpha;
    color
}

fn hsv_to_rgb(h: f32, s: f32, v: f32) -> u32 {
    let c = v * s;
    let hp = (h.rem_euclid(360.)) / 60.;
    let x = c * (1. - (hp % 2. - 1.).abs());
    let (r, g, b) = match hp as u32 {
        0 => (c, x, 0.),
        1 => (x, c, 0.),
        2 => (0., c, x),
        3 => (0., x, c),
        4 => (x, 0., c),
        _ => (c, 0., x),
    };
    let m = v - c;
    let to = |f: f32| (((f + m) * 255.).round() as u32).min(255);
    (to(r) << 16) | (to(g) << 8) | to(b)
}

fn rgb_to_hsv(c: u32) -> (f32, f32, f32) {
    let (r, g, b) = (((c >> 16) & 255) as f32 / 255., ((c >> 8) & 255) as f32 / 255., (c & 255) as f32 / 255.);
    let max = r.max(g).max(b);
    let d = max - r.min(g).min(b);
    let h = if d == 0. {
        0.
    } else if max == r {
        60. * ((g - b) / d).rem_euclid(6.)
    } else if max == g {
        60. * ((b - r) / d + 2.)
    } else {
        60. * ((r - g) / d + 4.)
    };
    (h, if max == 0. { 0. } else { d / max }, max)
}

/// Fabric's resize handles: (horizontal, vertical) side, -1 = left/top, 1 = right/bottom.
const HANDLES: [(i8, i8); 8] = [(-1, -1), (0, -1), (1, -1), (1, 0), (1, 1), (0, 1), (-1, 1), (-1, 0)];

enum Gesture {
    Draw { start: Pt },
    Crop { start: Pt, previous: Rect },
    CropMove { last: Pt },
    Resize { handle: (i8, i8), bbox: Rect, original: Option<Shape> },
    Move { last: Pt },
    Erase,
    Slider,
    Saturation,
    Hue,
}

pub enum EditorEvent {
    Cancel,
    Saved(InstanceScreenshot),
}

/// The screen placement of the image: top-left corner and scale.
#[derive(Clone, Copy)]
struct View {
    origin: Pt,
    zoom: f32,
}

impl View {
    fn screen(&self, p: Pt) -> Point<Pixels> {
        point(px(self.origin.x + p.x * self.zoom), px(self.origin.y + p.y * self.zoom))
    }

    fn image(&self, p: Point<Pixels>) -> Pt {
        point((f32::from(p.x) - self.origin.x) / self.zoom, (f32::from(p.y) - self.origin.y) / self.zoom)
    }

    fn rect(&self, r: &Rect) -> Bounds<Pixels> {
        Bounds::new(self.screen(point(r.x, r.y)), size(px(r.w * self.zoom), px(r.h * self.zoom)))
    }
}

pub struct ImageEditor {
    shot: InstanceScreenshot,
    width: f32,
    height: f32,
    shapes: Vec<Shape>,
    draft: Option<Shape>,
    crop: Rect,
    history: Vec<(Vec<Shape>, Rect)>,
    history_index: usize,
    tool: Tool,
    color: u32,
    stroke: f32,
    font_size: f32,
    default_color: u32,
    default_censor_color: u32,
    default_width: f32,
    default_highlight: f32,
    default_eraser: f32,
    default_font_size: f32,
    eraser_area: bool,
    selected: Option<usize>,
    /// The selected text is being typed into; `true` while its whole text is still selected.
    editing_text: Option<bool>,
    text_widths: Vec<f32>,
    zoom: f32,
    fit: bool,
    fit_scale: f32,
    scroll: Pt,
    gesture: Option<Gesture>,
    pointer: Option<Point<Pixels>>,
    picker: Option<(f32, f32, f32)>,
    hex: Entity<TextInput>,
    swatch_bounds: Rc<Cell<Bounds<Pixels>>>,
    slider_bounds: Rc<Cell<Bounds<Pixels>>>,
    sv_bounds: Rc<Cell<Bounds<Pixels>>>,
    hue_bounds: Rc<Cell<Bounds<Pixels>>>,
    save_bounds: Rc<Cell<Bounds<Pixels>>>,
    saving: bool,
    focus: FocusHandle,
    _hex_subscription: gpui::Subscription,
}

impl EventEmitter<EditorEvent> for ImageEditor {}

fn probe(cell: &Rc<Cell<Bounds<Pixels>>>) -> impl IntoElement {
    let cell = cell.clone();
    canvas(move |bounds, _, _| cell.set(bounds), |_, _, _, _| {}).absolute().top_0().left_0().size_full()
}

impl ImageEditor {
    pub fn new(shot: InstanceScreenshot, cx: &mut Context<Self>) -> Self {
        let (width, height) = image::image_dimensions(&shot.path).map(|(w, h)| (w as f32, h as f32)).unwrap_or((1., 1.));
        let hex = cx.new(|cx| TextInput::new("", cx).with_filter(|c| c.is_ascii_hexdigit()));
        let subscription = cx.subscribe(&hex, |this: &mut Self, input, _: &InputEvent, cx| {
            {
                let text = input.read(cx).text().to_string();
                if let (6, Ok(value)) = (text.len(), u32::from_str_radix(&text, 16)) {
                    if this.picker.is_some() && value != this.color {
                        this.picker = Some(rgb_to_hsv(value));
                        this.update_color(value, cx);
                    }
                }
            }
        });
        let crop = Rect { x: 0., y: 0., w: width, h: height };
        let mut this = Self {
            shot,
            width,
            height,
            shapes: Vec::new(),
            draft: None,
            crop,
            history: vec![(Vec::new(), crop)],
            history_index: 0,
            tool: Tool::Select,
            color: 0xffffff,
            stroke: 6.,
            font_size: 30.,
            default_color: 0xffffff,
            default_censor_color: 0x000000,
            default_width: 6.,
            default_highlight: 24.,
            default_eraser: 24.,
            default_font_size: 30.,
            eraser_area: false,
            selected: None,
            editing_text: None,
            text_widths: Vec::new(),
            zoom: 1.,
            fit: true,
            fit_scale: 1.,
            scroll: point(0., 0.),
            gesture: None,
            pointer: None,
            picker: None,
            hex,
            swatch_bounds: Rc::default(),
            slider_bounds: Rc::default(),
            sv_bounds: Rc::default(),
            hue_bounds: Rc::default(),
            save_bounds: Rc::default(),
            saving: false,
            focus: cx.focus_handle(),
            _hex_subscription: subscription,
        };
        this.sync_properties();
        this
    }

    fn full_crop(&self) -> Rect {
        Rect { x: 0., y: 0., w: self.width, h: self.height }
    }

    fn is_full_crop(&self) -> bool {
        self.crop == self.full_crop()
    }

    /// `sanitizeCropRect`: whole pixels, at least one pixel, inside the image.
    fn sanitize_crop(&self, r: Rect) -> Rect {
        let left = r.x.round().max(0.).min(self.width - 1.);
        let top = r.y.round().max(0.).min(self.height - 1.);
        let right = (r.x + r.w).round().max(left + 1.).min(self.width);
        let bottom = (r.y + r.h).round().max(top + 1.).min(self.height);
        Rect { x: left, y: top, w: right - left, h: bottom - top }
    }

    fn view(&self, window: &Window) -> View {
        let viewport = window.viewport_size();
        let (vw, vh) = (f32::from(viewport.width), f32::from(viewport.height));
        let (aw, ah) = ((vw - 48.).max(1.), (vh - 76. - 92.).max(1.));
        let fit_scale = (aw / self.width).min(ah / self.height);
        let zoom = if self.fit { fit_scale } else { self.zoom };
        let (dw, dh) = (self.width * zoom, self.height * zoom);
        let x = if dw <= aw { 24. + (aw - dw) / 2. } else { 24. - self.scroll.x.clamp(0., dw - aw) };
        let y = if dh <= ah { 76. + (ah - dh) / 2. } else { 76. - self.scroll.y.clamp(0., dh - ah) };
        View { origin: point(x, y), zoom }
    }

    fn current_zoom(&self) -> f32 {
        if self.fit { self.fit_scale } else { self.zoom }
    }

    fn set_zoom(&mut self, zoom: f32, cx: &mut Context<Self>) {
        self.fit = false;
        self.zoom = zoom.clamp(MIN_ZOOM, MAX_ZOOM);
        let viewport_center = point(self.width * self.zoom / 2., self.height * self.zoom / 2.);
        self.scroll = viewport_center;
        cx.notify();
    }

    fn set_fit(&mut self, cx: &mut Context<Self>) {
        self.fit = true;
        cx.notify();
    }

    fn text_width(&self, i: usize) -> f32 {
        self.text_widths.get(i).copied().unwrap_or(0.)
    }

    fn bbox(&self, i: usize) -> Rect {
        self.shapes[i].bbox(self.text_width(i))
    }

    fn property_kind(&self) -> Option<Tool> {
        match self.selected {
            Some(i) => Some(self.shapes[i].kind()),
            None => Some(self.tool),
        }
    }

    /// `propertyValueKind`: `Some(true)` for text size, `Some(false)` for stroke width.
    fn property_value_kind(&self) -> Option<bool> {
        match self.property_kind()? {
            Tool::Text => Some(true),
            Tool::Eraser if self.eraser_area => Some(false),
            Tool::Pen | Tool::Highlight | Tool::Arrow | Tool::Rectangle | Tool::Ellipse => Some(false),
            _ => None,
        }
    }

    fn has_color_property(&self) -> bool {
        match self.property_kind() {
            Some(Tool::Pen | Tool::Highlight | Tool::Arrow | Tool::Rectangle | Tool::Ellipse | Tool::Text) => true,
            Some(Tool::Censor) => self.selected.is_none(),
            _ => false,
        }
    }

    /// `syncSelectionProperties`.
    fn sync_properties(&mut self) {
        if let Some(i) = self.selected {
            let shape = &self.shapes[i];
            if let Some(c) = shape.color() {
                self.color = c;
            }
            match shape {
                Shape::Text { size, .. } => self.font_size = size.round(),
                other => {
                    if let Some(w) = other.stroke_width() {
                        self.stroke = w.round();
                    }
                }
            }
            return;
        }
        self.color = if self.tool == Tool::Censor { self.default_censor_color } else { self.default_color };
        match self.tool {
            Tool::Text => self.font_size = self.default_font_size,
            Tool::Highlight => self.stroke = self.default_highlight,
            Tool::Eraser => self.stroke = self.default_eraser,
            _ => self.stroke = self.default_width,
        }
    }

    fn update_color(&mut self, c: u32, cx: &mut Context<Self>) {
        self.color = c;
        match self.selected {
            Some(i) => self.shapes[i].set_color(c),
            None if self.tool == Tool::Censor => self.default_censor_color = c,
            None => self.default_color = c,
        }
        cx.notify();
    }

    fn update_value(&mut self, value: f32, cx: &mut Context<Self>) {
        if self.property_value_kind() == Some(true) {
            self.font_size = value;
            match self.selected {
                Some(i) => {
                    if let Shape::Text { size, .. } = &mut self.shapes[i] {
                        *size = value;
                    }
                }
                None => self.default_font_size = value,
            }
        } else {
            self.stroke = value;
            match self.selected {
                Some(i) => self.shapes[i].set_stroke_width(value),
                None if self.tool == Tool::Highlight => self.default_highlight = value,
                None if self.tool == Tool::Eraser => self.default_eraser = value,
                None => self.default_width = value,
            }
        }
        cx.notify();
    }

    fn record_history(&mut self, cx: &mut Context<Self>) {
        let entry = (self.shapes.clone(), self.crop);
        self.history.truncate(self.history_index + 1);
        if self.history.last() != Some(&entry) {
            self.history.push(entry);
            self.history_index = self.history.len() - 1;
        }
        cx.notify();
    }

    fn restore(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some((shapes, crop)) = self.history.get(index).cloned() else { return };
        self.shapes = shapes;
        self.crop = crop;
        self.history_index = index;
        self.selected = None;
        self.editing_text = None;
        self.gesture = None;
        self.draft = None;
        self.sync_properties();
        cx.notify();
    }

    fn undo(&mut self, cx: &mut Context<Self>) {
        if self.history_index > 0 {
            self.restore(self.history_index - 1, cx);
        }
    }

    fn redo(&mut self, cx: &mut Context<Self>) {
        if self.history_index + 1 < self.history.len() {
            self.restore(self.history_index + 1, cx);
        }
    }

    fn finish_text_editing(&mut self, cx: &mut Context<Self>) {
        if self.editing_text.take().is_some() {
            if let Some(i) = self.selected {
                if matches!(&self.shapes[i], Shape::Text { text, .. } if text.is_empty()) {
                    self.shapes.remove(i);
                    self.selected = None;
                }
            }
            self.record_history(cx);
        }
    }

    fn set_tool(&mut self, tool: Tool, cx: &mut Context<Self>) {
        self.finish_text_editing(cx);
        if let Some(Gesture::Crop { previous, .. }) = self.gesture.take() {
            self.crop = previous;
        }
        self.draft = None;
        self.tool = tool;
        if tool != Tool::Select {
            self.selected = None;
        }
        self.picker = None;
        self.sync_properties();
        cx.notify();
    }

    fn delete_selection(&mut self, cx: &mut Context<Self>) {
        if let Some(i) = self.selected.take() {
            self.editing_text = None;
            self.shapes.remove(i);
            self.record_history(cx);
            self.sync_properties();
        }
    }

    fn erase_at(&mut self, p: Pt, cx: &mut Context<Self>) {
        let radius = if self.eraser_area { self.stroke / 2. } else { 0. };
        if let Some(i) = (0..self.shapes.len()).rev().find(|&i| self.bbox(i).inflate(radius).contains(p)) {
            self.shapes.remove(i);
            self.selected = None;
            cx.notify();
        }
    }

    fn handle_at(&self, bounds: Bounds<Pixels>, pos: Point<Pixels>) -> Option<(i8, i8)> {
        HANDLES.into_iter().find(|&h| {
            let c = handle_center(bounds, h);
            let (dx, dy) = (f32::from(pos.x - c.x), f32::from(pos.y - c.y));
            dx * dx + dy * dy <= 12. * 12.
        })
    }

    fn pointer_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        self.picker = None;
        let view = self.view(window);
        let p = view.image(event.position);
        let was_editing = self.editing_text.is_some();
        match self.tool {
            Tool::Select => {
                if let Some(i) = self.selected {
                    let bbox = self.bbox(i);
                    if let Some(handle) = self.handle_at(view.rect(&bbox), event.position) {
                        self.finish_text_editing(cx);
                        if self.selected.is_some() {
                            self.gesture = Some(Gesture::Resize { handle, bbox, original: Some(self.shapes[i].clone()) });
                        }
                        return;
                    }
                }
                let hit = (0..self.shapes.len()).rev().find(|&i| self.bbox(i).contains(p));
                if was_editing && hit == self.selected {
                    return;
                }
                self.finish_text_editing(cx);
                let hit = (0..self.shapes.len()).rev().find(|&i| self.bbox(i).contains(p));
                self.selected = hit;
                if let Some(i) = hit {
                    if event.click_count >= 2 && matches!(self.shapes[i], Shape::Text { .. }) {
                        self.editing_text = Some(false);
                    } else {
                        self.gesture = Some(Gesture::Move { last: p });
                    }
                }
                self.sync_properties();
            }
            Tool::Crop => {
                if !self.is_full_crop() {
                    let bounds = view.rect(&self.crop);
                    if let Some(handle) = self.handle_at(bounds, event.position) {
                        self.gesture = Some(Gesture::Resize { handle, bbox: self.crop, original: None });
                        return;
                    }
                    let tolerance = 10. / view.zoom;
                    let c = self.crop;
                    let near = |a: f32, b: f32| (a - b).abs() <= tolerance;
                    let inside = c.inflate(tolerance).contains(p);
                    if inside && (near(p.x, c.x) || near(p.x, c.x + c.w) || near(p.y, c.y) || near(p.y, c.y + c.h)) {
                        self.gesture = Some(Gesture::CropMove { last: p });
                        return;
                    }
                }
                self.gesture = Some(Gesture::Crop { start: p, previous: self.crop });
                self.crop = self.sanitize_crop(Rect { x: p.x, y: p.y, w: 1., h: 1. });
            }
            Tool::Eraser => {
                self.gesture = Some(Gesture::Erase);
                self.erase_at(p, cx);
            }
            Tool::Text => {
                if was_editing {
                    self.finish_text_editing(cx);
                    self.selected = None;
                    self.sync_properties();
                    cx.notify();
                    return;
                }
                self.shapes.push(Shape::Text { at: p, text: "Text".into(), color: self.color, size: self.font_size });
                self.selected = Some(self.shapes.len() - 1);
                self.editing_text = Some(true);
            }
            tool => {
                let (color, width) = (self.color, self.stroke);
                let rect = Rect { x: p.x, y: p.y, w: 0., h: 0. };
                self.draft = Some(match tool {
                    Tool::Pen | Tool::Highlight => {
                        Shape::Pen { points: vec![p], color, width, highlight: tool == Tool::Highlight }
                    }
                    Tool::Rectangle => Shape::Rectangle { rect, color, width },
                    Tool::Ellipse => Shape::Ellipse { rect, color, width },
                    Tool::Arrow => Shape::Arrow { from: p, to: p, color, width },
                    _ => Shape::Censor { rect, color },
                });
                self.gesture = Some(Gesture::Draw { start: p });
            }
        }
        cx.notify();
    }

    fn pointer_move(&mut self, pos: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let view = self.view(window);
        let p = view.image(pos);
        let fraction = |b: Bounds<Pixels>, inset: f32| {
            let w = f32::from(b.size.width) - inset;
            ((f32::from(pos.x - b.origin.x) - inset / 2.) / w.max(1.)).clamp(0., 1.)
        };
        match self.gesture.as_mut() {
            None => return,
            Some(Gesture::Draw { start }) => {
                let start = *start;
                match self.draft.as_mut() {
                    Some(Shape::Pen { points, .. }) => {
                        if points.last().is_none_or(|l| (l.x - p.x).abs() + (l.y - p.y).abs() > 0.5 / view.zoom) {
                            points.push(p);
                        }
                    }
                    Some(Shape::Rectangle { rect, .. } | Shape::Ellipse { rect, .. } | Shape::Censor { rect, .. }) => {
                        *rect = Rect::from_points(start, p)
                    }
                    Some(Shape::Arrow { to, .. }) => *to = p,
                    _ => {}
                }
            }
            Some(Gesture::Crop { start, .. }) => {
                let start = *start;
                self.crop = self.sanitize_crop(Rect::from_points(start, p));
            }
            Some(Gesture::CropMove { last }) => {
                let d = point(p.x - last.x, p.y - last.y);
                *last = p;
                let c = self.crop;
                self.crop.x = (c.x + d.x).clamp(0., self.width - c.w);
                self.crop.y = (c.y + d.y).clamp(0., self.height - c.h);
            }
            Some(Gesture::Resize { handle, bbox, original }) => {
                let (b, h) = (*bbox, *handle);
                let (mut x0, mut y0, mut x1, mut y1) = (b.x, b.y, b.x + b.w, b.y + b.h);
                match h.0 {
                    -1 => x0 = p.x.min(x1 - 1.),
                    1 => x1 = p.x.max(x0 + 1.),
                    _ => {}
                }
                match h.1 {
                    -1 => y0 = p.y.min(y1 - 1.),
                    1 => y1 = p.y.max(y0 + 1.),
                    _ => {}
                }
                let to = Rect { x: x0, y: y0, w: x1 - x0, h: y1 - y0 };
                match (original.clone(), self.selected) {
                    (Some(mut shape), Some(i)) => {
                        shape.map(&b, &to);
                        self.shapes[i] = shape;
                    }
                    _ => self.crop = self.sanitize_crop(to),
                }
            }
            Some(Gesture::Move { last }) => {
                let d = point(p.x - last.x, p.y - last.y);
                *last = p;
                if let Some(i) = self.selected {
                    self.shapes[i].translate(d);
                }
            }
            Some(Gesture::Erase) => self.erase_at(p, cx),
            Some(Gesture::Slider) => {
                let (min, max) = if self.property_value_kind() == Some(true) { (12., 120.) } else { (1., 40.) };
                let t = fraction(self.slider_bounds.get(), 14.);
                self.update_value((min + t * (max - min)).round(), cx);
            }
            Some(Gesture::Saturation) => {
                let b = self.sv_bounds.get();
                let s = fraction(b, 0.);
                let v = 1. - (f32::from(pos.y - b.origin.y) / f32::from(b.size.height).max(1.)).clamp(0., 1.);
                let h = self.picker.map_or(0., |p| p.0);
                self.set_picker(h, s, v, cx);
            }
            Some(Gesture::Hue) => {
                let h = fraction(self.hue_bounds.get(), 18.) * 360.;
                let (_, s, v) = self.picker.unwrap_or((0., 0., 1.));
                self.set_picker(h, s, v, cx);
            }
        }
        cx.notify();
    }

    fn pointer_up(&mut self, pos: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let view = self.view(window);
        let p = view.image(pos);
        match self.gesture.take() {
            Some(Gesture::Draw { start }) => {
                let Some(draft) = self.draft.take() else { return };
                let too_small = match &draft {
                    Shape::Arrow { .. } => ((p.x - start.x).powi(2) + (p.y - start.y).powi(2)).sqrt() < 2.,
                    Shape::Pen { .. } => false,
                    _ => {
                        let r = Rect::from_points(start, p);
                        r.w < 2. || r.h < 2.
                    }
                };
                if !too_small {
                    if let Shape::Censor { .. } = draft {
                        let censors = self.shapes.iter().filter(|s| matches!(s, Shape::Censor { .. })).count();
                        self.shapes.insert(censors, draft);
                    } else {
                        self.shapes.push(draft);
                    }
                    self.record_history(cx);
                }
            }
            Some(Gesture::Crop { start, previous }) => {
                let rect = Rect::from_points(start, p);
                if rect.w < 2. || rect.h < 2. {
                    self.crop = previous;
                } else {
                    self.crop = self.sanitize_crop(rect);
                    self.record_history(cx);
                }
            }
            Some(_) => self.record_history(cx),
            None => {}
        }
        cx.notify();
    }

    fn set_picker(&mut self, h: f32, s: f32, v: f32, cx: &mut Context<Self>) {
        self.picker = Some((h, s, v));
        let c = hsv_to_rgb(h, s, v);
        self.hex.update(cx, |input, cx| input.set_text(format!("{c:06X}"), cx));
        self.update_color(c, cx);
    }

    fn toggle_picker(&mut self, cx: &mut Context<Self>) {
        if self.picker.take().is_some() {
            self.record_history(cx);
        } else {
            self.picker = Some(rgb_to_hsv(self.color));
            let c = self.color;
            self.hex.update(cx, |input, cx| input.set_text(format!("{c:06X}"), cx));
        }
        cx.notify();
    }

    /// Escape: `handleKeyboardShortcut`'s steps, then cancel.
    fn escape(&mut self, cx: &mut Context<Self>) {
        if self.picker.take().is_some() {
            self.record_history(cx);
        } else if self.editing_text.is_some() {
            self.finish_text_editing(cx);
            self.selected = None;
            self.sync_properties();
        } else if let Some(gesture) = self.gesture.take() {
            match gesture {
                Gesture::Crop { previous, .. } => self.crop = previous,
                Gesture::Erase => self.record_history(cx),
                _ => self.draft = None,
            }
        } else if self.selected.is_some() {
            self.selected = None;
            self.sync_properties();
        } else if self.tool != Tool::Select {
            self.set_tool(Tool::Select, cx);
        } else {
            self.cancel(cx);
        }
        cx.notify();
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        if !self.saving {
            cx.emit(EditorEvent::Cancel);
        }
    }

    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        let key = keystroke.key.as_str();
        let modifier = keystroke.modifiers.control || keystroke.modifiers.platform;
        if let (Some(all), Some(i)) = (self.editing_text, self.selected) {
            if let Shape::Text { text, .. } = &mut self.shapes[i] {
                match key {
                    "backspace" => {
                        if all {
                            text.clear();
                        } else {
                            text.pop();
                        }
                    }
                    "enter" => {
                        if all {
                            text.clear();
                        }
                        text.push('\n');
                    }
                    _ => match keystroke.key_char.as_deref() {
                        Some(chars) if !modifier && !chars.is_empty() && key != "escape" => {
                            if all {
                                text.clear();
                            }
                            text.push_str(chars);
                        }
                        _ => return,
                    },
                }
                self.editing_text = Some(false);
                cx.stop_propagation();
                cx.notify();
            }
            return;
        }
        if self.hex.read(cx).is_focused(window) || self.saving {
            return;
        }
        match key {
            "z" if modifier => {
                if keystroke.modifiers.shift { self.redo(cx) } else { self.undo(cx) }
            }
            "y" if keystroke.modifiers.control => self.redo(cx),
            "delete" | "backspace" => self.delete_selection(cx),
            _ if !modifier && !keystroke.modifiers.alt => {
                let tool = TOOL_GROUPS
                    .iter()
                    .flat_map(|g| g.iter())
                    .find(|(_, _, _, shortcut)| shortcut.eq_ignore_ascii_case(key));
                match tool {
                    Some((tool, ..)) => self.set_tool(*tool, cx),
                    None => return,
                }
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    fn save(&mut self, mode: ScreenshotEditSaveMode, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        self.finish_text_editing(cx);
        self.picker = None;
        self.saving = true;
        cx.notify();
        let (path, shapes, crop) = (self.shot.path.clone(), self.shapes.clone(), self.crop);
        let key = super::key_of(&self.shot);
        cx.spawn(async move |this, cx| {
            let png = cx.background_spawn(async move { render_png(&path, &shapes, crop) }).await;
            let result = match png {
                Ok(png) => {
                    crate::backend::run(async move { theseus::instance::save_edited_screenshot(key, png, mode).await }).await
                }
                Err(error) => Err(error),
            };
            let _ = this.update(cx, |this, cx| {
                this.saving = false;
                match result {
                    Ok(saved) => cx.emit(EditorEvent::Saved(saved)),
                    Err(error) => super::show_error(&error, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

fn handle_center(bounds: Bounds<Pixels>, (hx, hy): (i8, i8)) -> Point<Pixels> {
    let pad = px(CONTROL_PADDING);
    let x = match hx {
        -1 => bounds.left() - pad,
        1 => bounds.right() + pad,
        _ => bounds.center().x,
    };
    let y = match hy {
        -1 => bounds.top() - pad,
        1 => bounds.bottom() + pad,
        _ => bounds.center().y,
    };
    point(x, y)
}

fn stroke_path(points: &[Point<Pixels>], closed: bool, width: f32, round: bool, dash: Option<&[Pixels]>) -> Option<gpui::Path> {
    let mut builder = PathBuilder::stroke(px(width)).with_style(PathStyle::Stroke(StrokeOptions {
        line_width: width,
        line_cap: if round { LineCap::Round } else { LineCap::Butt },
        line_join: if round { LineJoin::Round } else { LineJoin::Miter },
        ..Default::default()
    }));
    if let Some(dash) = dash {
        builder = builder.dash_array(dash);
    }
    let mut points = points.to_vec();
    if points.len() == 1 {
        points.push(point(points[0].x + px(0.01), points[0].y));
    }
    builder.add_polygon(&points, closed);
    builder.build().ok()
}

fn fill_path(points: &[Point<Pixels>]) -> Option<gpui::Path> {
    let mut builder = PathBuilder::fill();
    builder.add_polygon(points, true);
    builder.build().ok()
}

fn text_run(len: usize, color: Hsla) -> TextRun {
    TextRun {
        len,
        font: gpui::font(crate::assets::FONT_FAMILY),
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    }
}

/// Paints one annotation, as fabric renders it.
fn paint_shape(shape: &Shape, view: View, window: &mut Window, cx: &mut App) {
    let z = view.zoom;
    match shape {
        Shape::Pen { points, color, width, highlight } => {
            let pts: Vec<_> = points.iter().map(|p| view.screen(*p)).collect();
            if let Some(path) = stroke_path(&pts, false, width * z, true, None) {
                window.paint_path(path, hsla_of(*color, if *highlight { 0.35 } else { 1. }));
            }
        }
        Shape::Rectangle { rect, color, width } => {
            let r = Rect { x: rect.x + width / 2., y: rect.y + width / 2., ..*rect };
            let pts = [
                point(r.x, r.y),
                point(r.x + r.w, r.y),
                point(r.x + r.w, r.y + r.h),
                point(r.x, r.y + r.h),
            ]
            .map(|p| view.screen(p));
            if let Some(path) = stroke_path(&pts, true, width * z, false, None) {
                window.paint_path(path, hsla_of(*color, 1.));
            }
        }
        Shape::Ellipse { rect, color, width } => {
            let pts: Vec<_> = ellipse_points(rect, width / 2.).into_iter().map(|p| view.screen(p)).collect();
            if let Some(path) = stroke_path(&pts, true, width * z, false, None) {
                window.paint_path(path, hsla_of(*color, 1.));
            }
        }
        Shape::Arrow { from, to, color, width } => {
            if let Some(path) = stroke_path(&[view.screen(*from), view.screen(*to)], false, width * z, false, None) {
                window.paint_path(path, hsla_of(*color, 1.));
            }
            if let Some(path) = fill_path(&arrow_head(*from, *to, *width).map(|p| view.screen(p))) {
                window.paint_path(path, hsla_of(*color, 1.));
            }
        }
        Shape::Censor { rect, color } => window.paint_quad(gpui::fill(view.rect(rect), hsla_of(*color, 1.))),
        Shape::Text { at, text, color, size } => {
            let line_height = size * TEXT_LINE_HEIGHT;
            for (i, line) in text.split('\n').enumerate() {
                if line.is_empty() {
                    continue;
                }
                let shaped = window.text_system().shape_line(
                    SharedString::from(line.to_string()),
                    px(size * z),
                    &[text_run(line.len(), hsla_of(*color, 1.))],
                    None,
                );
                let origin = view.screen(point(at.x, at.y + i as f32 * line_height));
                let _ = shaped.paint(origin, px(line_height * z), TextAlign::Left, None, window, cx);
            }
        }
    }
}

/// `exportPng`: the image with every annotation, cropped, as PNG bytes.
fn render_png(path: &Path, shapes: &[Shape], crop: Rect) -> anyhow::Result<Vec<u8>> {
    use resvg::{tiny_skia, usvg};
    let image = image::open(path).context("could not read the screenshot")?.to_rgba8();
    let (width, height) = image.dimensions();
    let mut data = image.into_raw();
    for pixel in data.chunks_exact_mut(4) {
        let alpha = pixel[3] as u16;
        if alpha < 255 {
            for channel in &mut pixel[..3] {
                *channel = ((*channel as u16 * alpha + 127) / 255) as u8;
            }
        }
    }
    let size = tiny_skia::IntSize::from_wh(width, height).context("empty screenshot")?;
    let mut pixmap = tiny_skia::Pixmap::from_vec(data, size).context("could not prepare the screenshot")?;
    let mut options = usvg::Options::default();
    if let Some(font) = crate::assets::Assets::get("fonts/inter/Inter-Regular.otf") {
        options.fontdb_mut().load_font_data(font.data.into_owned());
    }
    let tree = usvg::Tree::from_str(&annotations_svg(shapes, width, height), &options)?;
    resvg::render(&tree, tiny_skia::Transform::identity(), &mut pixmap.as_mut());
    let rendered = image::RgbaImage::from_raw(width, height, pixmap.take_demultiplied()).context("could not render")?;
    let cropped =
        image::imageops::crop_imm(&rendered, crop.x as u32, crop.y as u32, crop.w as u32, crop.h as u32).to_image();
    let mut png = Vec::new();
    cropped.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)?;
    Ok(png)
}

fn annotations_svg(shapes: &[Shape], width: u32, height: u32) -> String {
    use std::fmt::Write as _;
    let mut svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" viewBox="0 0 {width} {height}">"#);
    let points = |pts: &[Pt]| pts.iter().map(|p| format!("{},{}", p.x, p.y)).collect::<Vec<_>>().join(" ");
    for shape in shapes {
        let _ = match shape {
            Shape::Pen { points: pts, color, width, highlight } => {
                let mut pts = pts.clone();
                if pts.len() == 1 {
                    pts.push(point(pts[0].x + 0.01, pts[0].y));
                }
                write!(
                    svg,
                    r##"<polyline points="{}" fill="none" stroke="#{color:06x}" stroke-opacity="{}" stroke-width="{width}" stroke-linecap="round" stroke-linejoin="round"/>"##,
                    points(&pts),
                    if *highlight { 0.35 } else { 1. }
                )
            }
            Shape::Rectangle { rect, color, width } => write!(
                svg,
                r##"<rect x="{}" y="{}" width="{}" height="{}" fill="none" stroke="#{color:06x}" stroke-width="{width}"/>"##,
                rect.x + width / 2.,
                rect.y + width / 2.,
                rect.w,
                rect.h
            ),
            Shape::Ellipse { rect, color, width } => write!(
                svg,
                r##"<ellipse cx="{}" cy="{}" rx="{}" ry="{}" fill="none" stroke="#{color:06x}" stroke-width="{width}"/>"##,
                rect.x + width / 2. + rect.w / 2.,
                rect.y + width / 2. + rect.h / 2.,
                rect.w / 2.,
                rect.h / 2.
            ),
            Shape::Arrow { from, to, color, width } => write!(
                svg,
                r##"<line x1="{}" y1="{}" x2="{}" y2="{}" stroke="#{color:06x}" stroke-width="{width}"/><polygon points="{}" fill="#{color:06x}"/>"##,
                from.x,
                from.y,
                to.x,
                to.y,
                points(&arrow_head(*from, *to, *width))
            ),
            Shape::Censor { rect, color } => write!(
                svg,
                r##"<rect x="{}" y="{}" width="{}" height="{}" fill="#{color:06x}"/>"##,
                rect.x, rect.y, rect.w, rect.h
            ),
            Shape::Text { at, text, color, size } => {
                for (i, line) in text.split('\n').enumerate() {
                    let escaped = line.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
                    let y = at.y + (i as f32 * TEXT_LINE_HEIGHT + TEXT_BASELINE) * size;
                    let _ = write!(
                        svg,
                        r##"<text x="{}" y="{y}" font-family="Inter" font-size="{size}" fill="#{color:06x}" xml:space="preserve">{escaped}</text>"##,
                        at.x
                    );
                }
                Ok(())
            }
        };
    }
    svg.push_str("</svg>");
    svg
}

impl Render for ImageEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.focus.contains_focused(window, cx) {
            window.focus(&self.focus, cx);
        }
        let viewport = window.viewport_size();
        let (vw, vh) = (f32::from(viewport.width), f32::from(viewport.height));
        self.fit_scale = ((vw - 48.).max(1.) / self.width).min((vh - 168.).max(1.) / self.height);
        self.text_widths = self
            .shapes
            .iter()
            .map(|shape| match shape {
                Shape::Text { text, size, .. } => text
                    .split('\n')
                    .map(|line| {
                        let shaped = window.text_system().shape_line(
                            SharedString::from(line.to_string()),
                            px(*size),
                            &[text_run(line.len(), gpui::white())],
                            None,
                        );
                        f32::from(shaped.width)
                    })
                    .fold(0., f32::max),
                _ => 0.,
            })
            .collect();
        let view = self.view(window);
        let image_bounds = view.rect(&self.full_crop());

        let paint_state = (
            self.shapes.clone(),
            self.draft.clone(),
            self.crop,
            self.is_full_crop(),
            self.tool,
            self.selected.map(|i| self.bbox(i)),
            self.editing_text,
            self.selected.and_then(|i| match &self.shapes[i] {
                Shape::Text { at, text, size, color } => Some((*at, text.clone(), *size, *color)),
                _ => None,
            }),
        );
        let layer = canvas(
            |_, _, _| {},
            move |bounds, _, window, cx| {
                let (shapes, draft, crop, full_crop, tool, selection, editing, text) = paint_state;
                window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
                    if let (Some(true), Some((_, text, _, _)), Some(bbox)) = (editing, &text, selection) {
                        if !text.is_empty() {
                            window.paint_quad(gpui::fill(view.rect(&bbox), gpui::hsla(214. / 360., 1., 0.53, 0.3)));
                        }
                    }
                    for shape in &shapes {
                        paint_shape(shape, view, window, cx);
                    }
                    match &draft {
                        Some(Shape::Censor { rect, .. }) => {
                            let pts = [
                                point(rect.x, rect.y),
                                point(rect.x + rect.w, rect.y),
                                point(rect.x + rect.w, rect.y + rect.h),
                                point(rect.x, rect.y + rect.h),
                            ]
                            .map(|p| view.screen(p));
                            let dash = [px(10. * view.zoom), px(8. * view.zoom)];
                            if let Some(path) = stroke_path(&pts, true, 2. * view.zoom, false, Some(&dash)) {
                                window.paint_path(path, gpui::white());
                            }
                        }
                        Some(shape) => paint_shape(shape, view, window, cx),
                        None => {}
                    }
                    if let (Some(false), Some((at, text, size, color))) = (editing, &text) {
                        let lines: Vec<&str> = text.split('\n').collect();
                        let last = lines.last().copied().unwrap_or("");
                        let width = window
                            .text_system()
                            .shape_line(SharedString::from(last.to_string()), px(size * view.zoom), &[text_run(last.len(), gpui::white())], None)
                            .width;
                        let top = at.y + (lines.len() - 1) as f32 * size * TEXT_LINE_HEIGHT;
                        let origin = view.screen(point(at.x, top));
                        window.paint_quad(gpui::fill(
                            Bounds::new(point(origin.x + width, origin.y + px(size * view.zoom * 0.08)), size_px(2., size * view.zoom)),
                            hsla_of(*color, 1.),
                        ));
                    }
                    let green = hsla_of(SELECTION, 1.);
                    let handles = |bounds: Bounds<Pixels>, window: &mut Window| {
                        for h in HANDLES {
                            let c = handle_center(bounds, h);
                            let r = px(CONTROL_SIZE / 2.);
                            window.paint_quad(gpui::quad(
                                Bounds::new(point(c.x - r, c.y - r), size(r * 2., r * 2.)),
                                r,
                                green,
                                px(1.),
                                gpui::white(),
                                Default::default(),
                            ));
                        }
                    };
                    if !full_crop {
                        let r = view.rect(&crop);
                        let shade = gpui::hsla(0., 0., 0., 0.55);
                        let b = bounds;
                        for rect in [
                            Bounds::from_corners(b.origin, point(b.right(), r.top())),
                            Bounds::from_corners(point(b.left(), r.top()), point(r.left(), r.bottom())),
                            Bounds::from_corners(point(r.right(), r.top()), point(b.right(), r.bottom())),
                            Bounds::from_corners(point(b.left(), r.bottom()), b.bottom_right()),
                        ] {
                            window.paint_quad(gpui::fill(rect, shade));
                        }
                        if tool == Tool::Crop {
                            window.paint_quad(gpui::quad(r, px(0.), gpui::transparent_black(), px(2.), green, Default::default()));
                            handles(r, window);
                        }
                    }
                    if let Some(bbox) = selection {
                        let r = view.rect(&bbox).dilate(px(CONTROL_PADDING));
                        window.paint_quad(gpui::quad(r, px(0.), gpui::transparent_black(), px(2.), green, Default::default()));
                        if editing.is_none() {
                            handles(view.rect(&bbox), window);
                        }
                    }
                });
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();

        let brush = matches!(self.tool, Tool::Pen | Tool::Highlight) || (self.tool == Tool::Eraser && self.eraser_area);
        let cursor = match self.tool {
            Tool::Select => gpui::CursorStyle::Arrow,
            Tool::Text => gpui::CursorStyle::IBeam,
            _ => gpui::CursorStyle::Crosshair,
        };
        let weak = cx.weak_entity();
        let capture = self.gesture.is_some().then(|| {
            canvas(
                |_, _, _| {},
                move |_, _, window, _| {
                    let w = weak.clone();
                    window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                        if phase == gpui::DispatchPhase::Bubble {
                            let _ = w.update(cx, |this, cx| this.pointer_move(event.position, window, cx));
                        }
                    });
                    let w = weak.clone();
                    window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                        if phase == gpui::DispatchPhase::Bubble && event.button == MouseButton::Left {
                            let _ = w.update(cx, |this, cx| this.pointer_up(event.position, window, cx));
                        }
                    });
                },
            )
            .absolute()
            .size_0()
        });

        let surface = div()
            .id("editor-canvas")
            .absolute()
            .left(image_bounds.origin.x)
            .top(image_bounds.origin.y)
            .w(image_bounds.size.width)
            .h(image_bounds.size.height)
            .bg(gpui::rgb(0x111827))
            .shadow(vec![gpui::BoxShadow::new(px(0.), px(24.), gpui::hsla(0., 0., 0., 0.24)).blur_radius(px(64.))])
            .cursor(cursor)
            .on_mouse_down(MouseButton::Left, cx.listener(|this, event: &MouseDownEvent, window, cx| this.pointer_down(event, window, cx)))
            .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
                this.pointer = Some(event.position);
                if brush {
                    cx.notify();
                }
            }))
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                if !hovered {
                    this.pointer = None;
                    cx.notify();
                }
            }))
            .child(img(self.shot.path.clone()).absolute().inset_0().size_full().object_fit(ObjectFit::Fill))
            .child(layer);

        let pointer = self.pointer.filter(|_| brush);
        let brush_pointer = pointer.map(|pos| {
            let d = (self.stroke * view.zoom).max(2.);
            let color = if self.tool == Tool::Eraser { gpui::white() } else { hsla_of(self.color, 1.) };
            div()
                .absolute()
                .left(pos.x - px(d / 2.))
                .top(pos.y - px(d / 2.))
                .size(px(d))
                .rounded_full()
                .border_1()
                .border_color(color)
                .when(self.tool != Tool::Eraser, |el| el.child(div().size_full().rounded_full().bg(hsla_of(self.color, 0.15))))
        });

        div()
            .id("image-editor")
            .track_focus(&self.focus)
            .absolute()
            .inset_0()
            .on_action(cx.listener(|this, _: &crate::ui::Dismiss, _, cx| this.escape(cx)))
            .on_key_down(cx.listener(Self::key_down))
            .on_scroll(cx.listener(|this, event: &ScrollEvent, window, cx| {
                let delta = event.delta.pixel_delta(px(20.));
                if event.modifiers.control || event.modifiers.platform {
                    let step = if f32::from(delta.y) > 0. { 0.1 } else { -0.1 };
                    this.set_zoom(this.current_zoom() + step, cx);
                } else if !this.fit {
                    let view = this.view(window);
                    let viewport = window.viewport_size();
                    let max_x = (this.width * view.zoom - (f32::from(viewport.width) - 48.)).max(0.);
                    let max_y = (this.height * view.zoom - (f32::from(viewport.height) - 168.)).max(0.);
                    this.scroll = point(
                        (24. - view.origin.x - f32::from(delta.x)).clamp(0., max_x),
                        (76. - view.origin.y - f32::from(delta.y)).clamp(0., max_y),
                    );
                    cx.notify();
                }
            }))
            .child(surface)
            .children(brush_pointer)
            .children(capture)
            .child(self.toolbar(cx))
            .child(self.controls(window, cx))
            .children(self.picker_panel(window, cx))
    }
}

fn size_px(w: f32, h: f32) -> gpui::Size<Pixels> {
    size(px(w), px(h))
}

fn divider() -> gpui::Div {
    div().flex_none().w(px(1.)).h(px(24.)).bg(gpui::hsla(0., 0., 1., 0.1))
}

fn panel() -> gpui::Stateful<gpui::Div> {
    div()
        .id("editor-panel")
        .flex()
        .gap(px(8.))
        .rounded(px(20.))
        .border_1()
        .border_color(gpui::hsla(0., 0., 1., 0.1))
        .shadow(vec![gpui::BoxShadow::new(px(0.), px(16.), gpui::hsla(0., 0., 0., 0.32)).blur_radius(px(48.))])
        .occlude()
}

impl ImageEditor {
    /// `toolbar.vue`.
    fn toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let mut bar = panel().flex_col().items_center().px(px(12.)).py(px(10.)).bg(t.surface_3);
        for (gi, group) in TOOL_GROUPS.iter().enumerate() {
            if gi > 0 {
                bar = bar.child(div().w(px(24.)).h(px(1.)).bg(gpui::hsla(0., 0., 1., 0.1)));
            }
            for &(tool, label, icon, shortcut) in group.iter() {
                let active = self.tool == tool;
                let button = Button::icon_button(SharedString::from(format!("tool-{label}")), icon, &format!("{label} ({shortcut})"))
                    .kind(ButtonKind::Quiet(active.then_some(ButtonColor::Green)))
                    .disabled(self.saving)
                    .on_click(cx.listener(move |this, _, _, cx| this.set_tool(tool, cx)));
                bar = bar.child(
                    div()
                        .relative()
                        .rounded_full()
                        .when(active, |el| el.bg(t.green_highlight))
                        .child(button)
                        .when(active, |el| {
                            el.child(div().absolute().inset_0().rounded_full().border_1().border_color(t.green))
                        }),
                );
            }
        }
        div().absolute().left(px(24.)).top_0().bottom_0().flex().items_center().child(bar)
    }

    /// `controls.vue`.
    fn controls(&self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let white60 = gpui::hsla(0., 0., 1., 0.6);
        let label = |text: SharedString| {
            div().flex_none().text_base_tw().font_weight(FontWeight::SEMIBOLD).line_height(px(20.)).text_color(white60).child(text)
        };
        let show_crop = self.selected.is_none() && self.tool == Tool::Crop;
        let show_eraser = self.selected.is_none() && self.tool == Tool::Eraser;
        let value_kind = self.property_value_kind();
        let has_color = self.has_color_property();
        let has_properties = show_crop || show_eraser || has_color || value_kind.is_some();
        let busy = self.saving;

        let mut properties = div().flex().min_w_0().items_center().gap(px(8.));
        if show_crop {
            properties = properties.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(label(format!("{} × {} px", self.crop.w as u32, self.crop.h as u32).into()))
                    .child(
                        Button::new("reset-crop")
                            .label("Reset crop")
                            .kind(ButtonKind::Quiet(None))
                            .disabled(self.is_full_crop())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.crop = this.full_crop();
                                this.record_history(cx);
                            })),
                    ),
            );
        }
        if show_eraser {
            let weak = cx.weak_entity();
            properties = properties.child(
                SegmentedControl::new(
                    "eraser-mode",
                    vec!["Element".into(), "Area".into()],
                    Some(if self.eraser_area { 1 } else { 0 }),
                )
                .on_select(move |i, _, cx| {
                    let _ = weak.update(cx, |this, cx| {
                        this.eraser_area = i == 1;
                        this.sync_properties();
                        cx.notify();
                    });
                }),
            );
        }
        if has_color {
            properties = properties.child(
                div()
                    .id("editor-colour")
                    .relative()
                    .flex_none()
                    .size(px(36.))
                    .rounded(px(12.))
                    .cursor_pointer()
                    .tooltip(Tooltip::text("Colour"))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_picker(cx)))
                    .child(div().size_full().rounded(px(12.)).border_1().border_color(t.surface_5).bg(hsla_of(self.color, 1.)))
                    .child(probe(&self.swatch_bounds)),
            );
        }
        if let Some(size_kind) = value_kind {
            let (min, max, value) = if size_kind { (12., 120., self.font_size) } else { (1., 40., self.stroke) };
            let progress = ((value - min) / (max - min)).clamp(0., 1.);
            properties = properties.child(
                div()
                    .flex()
                    .w(px(208.))
                    .min_w_0()
                    .items_center()
                    .gap(px(8.))
                    .child(label(if size_kind { "Size" } else { "Width" }.into()))
                    .child(
                        div()
                            .id("editor-width")
                            .relative()
                            .flex_1()
                            .min_w_0()
                            .h(px(16.))
                            .cursor_pointer()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                                    cx.stop_propagation();
                                    this.gesture = Some(Gesture::Slider);
                                    this.pointer_move(event.position, window, cx);
                                }),
                            )
                            .child(probe(&self.slider_bounds))
                            .child(
                                div().absolute().left_0().right_0().top(px(6.)).h(px(4.)).rounded_full().bg(t.surface_5).child(
                                    div().h_full().rounded_full().w(gpui::relative(progress)).bg(t.brand),
                                ),
                            )
                            .child(
                                div().absolute().top(px(1.)).left(gpui::relative(progress)).child(
                                    div()
                                        .ml(px(-14. * progress))
                                        .size(px(14.))
                                        .rounded_full()
                                        .border_2()
                                        .border_color(t.surface_1)
                                        .bg(t.brand),
                                ),
                            ),
                    )
                    .child(
                        div()
                            .flex_none()
                            .h(px(36.))
                            .w(px(48.))
                            .rounded(px(12.))
                            .border_1()
                            .border_color(t.surface_5)
                            .bg(t.surface_4)
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_base_tw()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(gpui::white())
                            .child((value as u32).to_string()),
                    ),
            );
        }

        let can_undo = self.history_index > 0;
        let can_redo = self.history_index + 1 < self.history.len();
        let zoom = self.current_zoom();
        let save_bounds = self.save_bounds.clone();
        let actions = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .when(self.selected.is_some(), |el| {
                el.child(
                    Button::icon_button("editor-delete", "trash", "Delete selected annotation")
                        .kind(ButtonKind::Quiet(None))
                        .on_click(cx.listener(|this, _, _, cx| this.delete_selection(cx))),
                )
            })
            .child(
                Button::icon_button("editor-undo", "undo", "Undo")
                    .kind(ButtonKind::Quiet(None))
                    .disabled(!can_undo)
                    .on_click(cx.listener(|this, _, _, cx| this.undo(cx))),
            )
            .child(
                Button::icon_button("editor-redo", "redo", "Redo")
                    .kind(ButtonKind::Quiet(None))
                    .disabled(!can_redo)
                    .on_click(cx.listener(|this, _, _, cx| this.redo(cx))),
            )
            .child(
                Button::icon_button("editor-zoom-out", "zoom-out", "Zoom out")
                    .kind(ButtonKind::Quiet(None))
                    .disabled(zoom <= MIN_ZOOM)
                    .on_click(cx.listener(move |this, _, _, cx| this.set_zoom(zoom - 0.1, cx))),
            )
            .child(
                div().w(px(64.)).child(
                    Button::new("editor-fit")
                        .kind(ButtonKind::Quiet(None))
                        .full_width()
                        .tooltip("Fit to workspace")
                        .custom(div().text_color(white60).child(if self.fit {
                            "Fit".to_string()
                        } else {
                            format!("{}%", (zoom * 100.).round())
                        }))
                        .on_click(cx.listener(|this, _, _, cx| this.set_fit(cx))),
                ),
            )
            .child(
                Button::icon_button("editor-zoom-in", "zoom-in", "Zoom in")
                    .kind(ButtonKind::Quiet(None))
                    .disabled(zoom >= MAX_ZOOM)
                    .on_click(cx.listener(move |this, _, _, cx| this.set_zoom(zoom + 0.1, cx))),
            );

        let weak = cx.weak_entity();
        let bar = panel()
            .items_center()
            .p(px(8.))
            .bg(t.surface_3)
            .when(has_properties, |el| el.child(properties).child(divider()))
            .child(actions)
            .child(divider())
            .child(
                Button::new("editor-cancel")
                    .icon("x")
                    .label("Cancel")
                    .kind(ButtonKind::Quiet(None))
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, _, cx| this.cancel(cx))),
            )
            .child(
                div()
                    .flex()
                    .gap(px(1.))
                    .child(
                        Button::new("editor-save")
                            .icon("save")
                            .label("Save copy")
                            .kind(ButtonKind::Colored(ButtonColor::Green))
                            .square_right()
                            .disabled(busy)
                            .on_click(cx.listener(|this, _, _, cx| this.save(ScreenshotEditSaveMode::CreateCopy, cx))),
                    )
                    .child(
                        div().relative().child(probe(&self.save_bounds)).child(
                            Button::new("editor-save-menu")
                                .icon("dropdown")
                                .kind(ButtonKind::Colored(ButtonColor::Green))
                                .square_left()
                                .disabled(busy)
                                .tooltip("More save options")
                                .on_click(move |_, _, cx| {
                                    let bounds = save_bounds.get();
                                    let w = weak.clone();
                                    let items = vec![
                                        MenuItem::new("Overwrite", move |_, cx| {
                                            let _ = w.update(cx, |this, cx| this.save(ScreenshotEditSaveMode::ReplaceEdit, cx));
                                        })
                                        .icon("save"),
                                    ];
                                    open_menu(point(bounds.right(), bounds.top() - px(8.)), Anchor::BottomRight, items, cx);
                                }),
                        ),
                    ),
            );
        div().absolute().left_0().right_0().bottom(px(24.)).flex().justify_center().child(bar)
    }

    /// `ColorPicker`'s panel, opened above the swatch.
    fn picker_panel(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let (h, s, v) = self.picker?;
        let t = cx.theme().clone();
        let swatch = self.swatch_bounds.get();
        let viewport = window.viewport_size();
        let hue = gpui::hsla(h / 360., 1., 0.5, 1.);
        let thumb = |size: f32| {
            div()
                .size(px(size + 2.))
                .rounded_full()
                .border_1()
                .border_color(gpui::hsla(0., 0., 0., 0.4))
                .child(div().size_full().rounded_full().border_2().border_color(gpui::white()))
        };
        let stops = [0xff0000, 0xffff00, 0x00ff00, 0x00ffff, 0x0000ff, 0xff00ff, 0xff0000];
        let rail = div().absolute().inset_0().flex().rounded_full().overflow_hidden().children(
            stops.windows(2).map(|w| div().flex_1().h_full().bg(linear_gradient(90., linear_color_stop(hsla_of(w[0], 1.), 0.), linear_color_stop(hsla_of(w[1], 1.), 1.)))),
        );
        Some(
            div()
                .id("color-picker")
                .absolute()
                .left(swatch.left())
                .bottom(viewport.height - swatch.top() + px(8.))
                .w(px(224.))
                .p(px(12.))
                .flex()
                .flex_col()
                .gap(px(8.))
                .rounded(px(14.))
                .bg(t.surface_3)
                .border_1()
                .border_color(t.surface_5)
                .shadow_lg()
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    div()
                        .id("picker-sv")
                        .relative()
                        .h(px(144.))
                        .w_full()
                        .rounded(px(8.))
                        .bg(hue)
                        .cursor_pointer()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, event: &MouseDownEvent, window, cx| {
                                this.gesture = Some(Gesture::Saturation);
                                this.pointer_move(event.position, window, cx);
                            }),
                        )
                        .child(probe(&self.sv_bounds))
                        .child(div().absolute().inset_0().rounded(px(8.)).bg(linear_gradient(
                            90.,
                            linear_color_stop(gpui::white(), 0.),
                            linear_color_stop(gpui::hsla(0., 0., 1., 0.), 1.),
                        )))
                        .child(div().absolute().inset_0().rounded(px(8.)).bg(linear_gradient(
                            0.,
                            linear_color_stop(gpui::black(), 0.),
                            linear_color_stop(gpui::hsla(0., 0., 0., 0.), 1.),
                        )))
                        .child(
                            div()
                                .absolute()
                                .left(gpui::relative(s))
                                .top(gpui::relative(1. - v))
                                .child(div().ml(px(-10.)).mt(px(-10.)).child(thumb(18.))),
                        ),
                )
                .child(
                    div()
                        .id("picker-hue")
                        .relative()
                        .h(px(18.))
                        .w_full()
                        .cursor_pointer()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, event: &MouseDownEvent, window, cx| {
                                this.gesture = Some(Gesture::Hue);
                                this.pointer_move(event.position, window, cx);
                            }),
                        )
                        .child(probe(&self.hue_bounds))
                        .child(rail)
                        .child(
                            div()
                                .absolute()
                                .top(px(-1.))
                                .left(gpui::relative(h / 360.))
                                .child(div().ml(px(-20. * h / 360.)).child(thumb(18.))),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .h(px(36.))
                        .px(px(12.))
                        .rounded(px(12.))
                        .bg(t.surface_4)
                        .border_1()
                        .border_color(t.surface_5)
                        .text_base_tw()
                        .font_weight(FontWeight::MEDIUM)
                        .child(div().text_color(t.secondary).child("#"))
                        .child(div().flex_1().min_w_0().child(self.hex.clone())),
                ),
        )
    }
}

