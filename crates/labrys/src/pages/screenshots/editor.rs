//! `ImageViewerEditor` in edit mode (`editor.vue`, `toolbar.vue`, `controls.vue`,
//! `use-image-editor.ts`): select, multi-select, move, resize and rotate, crop, pen, highlight,
//! element and area eraser, arrow, rectangle, ellipse, text and censor annotations with undo/redo,
//! zoom and panning, exported as a cropped PNG and saved as a copy or over the original with
//! `save_edited_screenshot`.
//!
//! Annotations are kept the way fabric keeps them: each has its own geometry plus a transform
//! (move, scale, rotation) and the area eraser's holes in its own plane. The annotation layer is
//! rendered with resvg both on screen and for the saved PNG, so the two always match.

use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;
use std::sync::{Arc, OnceLock};

use anyhow::Context as _;
use gpui::{
    App, AppContext as _, Focusable as _, Bounds, Context, Entity, EventEmitter, FocusHandle, FontWeight, Hsla, InteractiveElement,
    IntoElement, KeyDownEvent, KeyUpEvent, LineCap, LineJoin, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ObjectFit, ParentElement, PathBuilder, PathStyle, Pixels, Point, Render, RenderImage, ScrollEvent,
    SharedString, StatefulInteractiveElement, StrokeOptions, Styled, StyledImage as _, TextRun, Window, canvas, div,
    img, linear_color_stop, linear_gradient, point, prelude::FluentBuilder as _, px, size,
};
use theseus::instance::{InstanceScreenshot, ScreenshotEditSaveMode};

use crate::theme::ActiveTheme as _;
use crate::ui::{
    Button, ButtonColor, ButtonKind, InputEvent, MenuItem, Placement, SegmentedControl, TextInput, TextSize as _,
    TooltipExt as _, open_menu_at,
};

const MIN_ZOOM: f32 = 0.25;
const MAX_ZOOM: f32 = 4.;
const SELECTION: u32 = 0x1bd96a;
/// `styleObjectControls`: circle controls, 3px padding, a 2px border and the rotate handle
/// 28px above the box.
const CONTROL_SIZE: f32 = 14.;
const CONTROL_PADDING: f32 = 3.;
const BORDER_SCALE: f32 = 2.;
const ROTATE_SIZE: f32 = 10.;
const ROTATE_OFFSET: f32 = 28.;
/// fabric's own control style, which the multi-selection (`ActiveSelection`) keeps.
const GROUP_COLOR: u32 = 0xb2ccff;
const GROUP_CONTROL_SIZE: f32 = 13.;
const GROUP_ROTATE_OFFSET: f32 = 40.;
/// fabric `Text`: `lineHeight`, `_fontSizeMult` and `_fontSizeFraction`.
const LINE_HEIGHT: f32 = 1.16;
const FONT_SIZE_MULT: f32 = 1.13;
const FONT_SIZE_FRACTION: f32 = 0.222;
/// Pixels the viewport scrolls per wheel line, as WebKit scrolls the original's `overflow-auto` viewport.
const WHEEL_LINE: f32 = 43.;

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
fn tool_groups() -> Vec<Vec<(Tool, String, &'static str, &'static str)>> {
        vec![
        vec![(Tool::Select, fl!("image-viewer-editor-tool-select"), "mouse-pointer-2", "V"), (Tool::Crop, fl!("image-viewer-editor-tool-crop"), "crop", "K")],
        vec![
            (Tool::Pen, fl!("image-viewer-editor-tool-pen"), "pencil", "P"),
            (Tool::Highlight, fl!("image-viewer-editor-tool-highlight"), "highlighter", "H"),
            (Tool::Eraser, fl!("image-viewer-editor-tool-eraser"), "eraser", "E"),
        ],
        vec![
            (Tool::Arrow, fl!("image-viewer-editor-tool-arrow"), "move-up-right", "A"),
            (Tool::Rectangle, fl!("image-viewer-editor-tool-rectangle"), "square", "R"),
            (Tool::Ellipse, fl!("image-viewer-editor-tool-ellipse"), "circle", "O"),
        ],
        vec![(Tool::Text, fl!("image-viewer-editor-tool-text"), "type", "T"), (Tool::Censor, fl!("image-viewer-editor-tool-censor"), "eye-off", "C")],
    ]
}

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

    fn center(&self) -> Pt {
        point(self.x + self.w / 2., self.y + self.h / 2.)
    }

    fn corners(&self) -> [Pt; 4] {
        [
            point(self.x, self.y),
            point(self.x + self.w, self.y),
            point(self.x + self.w, self.y + self.h),
            point(self.x, self.y + self.h),
        ]
    }

    fn overlaps(&self, o: &Rect) -> bool {
        self.x <= o.x + o.w && self.x + self.w >= o.x && self.y <= o.y + o.h && self.y + self.h >= o.y
    }
}

/// A 2D affine transform `[a b c d e f]`, as canvas and SVG write it: `x' = a·x + c·y + e`.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Mat([f32; 6]);

impl Mat {
    const ID: Self = Self([1., 0., 0., 1., 0., 0.]);

    fn translate(x: f32, y: f32) -> Self {
        Self([1., 0., 0., 1., x, y])
    }

    fn rotate(radians: f32) -> Self {
        let (s, c) = radians.sin_cos();
        Self([c, s, -s, c, 0., 0.])
    }

    fn scale(x: f32, y: f32) -> Self {
        Self([x, 0., 0., y, 0., 0.])
    }

    /// `m` applied around `center`.
    fn about(center: Pt, m: Self) -> Self {
        Self::translate(-center.x, -center.y).then(m).then(Self::translate(center.x, center.y))
    }

    /// This transform followed by `o`.
    fn then(self, o: Self) -> Self {
        let [a, b, c, d, e, f] = self.0;
        let [oa, ob, oc, od, oe, of] = o.0;
        Self([
            oa * a + oc * b,
            ob * a + od * b,
            oa * c + oc * d,
            ob * c + od * d,
            oa * e + oc * f + oe,
            ob * e + od * f + of,
        ])
    }

    fn apply(&self, p: Pt) -> Pt {
        let [a, b, c, d, e, f] = self.0;
        point(a * p.x + c * p.y + e, b * p.x + d * p.y + f)
    }

    fn invert(&self) -> Self {
        let [a, b, c, d, e, f] = self.0;
        let det = a * d - b * c;
        if det.abs() < 1e-12 {
            return Self::ID;
        }
        let (ia, ib, ic, id) = (d / det, -b / det, -c / det, a / det);
        Self([ia, ib, ic, id, -(ia * e + ic * f), -(ib * e + id * f)])
    }

    /// fabric's `qrDecompose` without skew: rotation, then signed scale on each axis.
    fn angle(&self) -> f32 {
        self.0[1].atan2(self.0[0])
    }

    fn scale_x(&self) -> f32 {
        self.0[0].hypot(self.0[1])
    }

    fn scale_y(&self) -> f32 {
        let [a, b, c, d, ..] = self.0;
        (a * d - b * c) / self.scale_x().max(1e-12)
    }

    fn svg(&self) -> String {
        let [a, b, c, d, e, f] = self.0;
        format!("matrix({a} {b} {c} {d} {e} {f})")
    }
}

/// One annotation's geometry, in its own plane.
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

    /// The box fabric hit-tests and outlines (`width`/`height` plus the stroke), before the
    /// object's transform; `text_width` is the measured width of the widest text line.
    fn bbox(&self, text_width: f32) -> Rect {
        match self {
            Self::Pen { points, width, .. } => Rect::of_points(points).inflate(width / 2.),
            Self::Rectangle { rect, width, .. } | Self::Ellipse { rect, width, .. } => {
                Rect { w: rect.w + width, h: rect.h + width, ..*rect }
            }
            // The `Group` of the `Line` and the head `Triangle`: the head counts with its whole
            // rotated box (4w × 5w plus its default 1px `strokeWidth`).
            Self::Arrow { from, to, width, .. } => {
                let mut r = Rect::of_points(&[*from, *to]).inflate(width / 2.);
                let angle = (to.y - from.y).atan2(to.x - from.x) + std::f32::consts::FRAC_PI_2;
                let (s, c) = angle.sin_cos();
                let (hw, hh) = ((width * 4. + 1.) / 2., (width * 5. + 1.) / 2.);
                for (x, y) in [(-hw, -hh), (hw, -hh), (hw, hh), (-hw, hh)] {
                    r = r.union_point(point(to.x + x * c - y * s, to.y + x * s + y * c));
                }
                r
            }
            Self::Text { at, text, size, .. } => {
                let lines = text.split('\n').count().max(1);
                Rect { x: at.x, y: at.y, w: text_width.max(2.), h: text_height(*size, lines) }
            }
            Self::Censor { rect, .. } => *rect,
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

/// An annotation: its geometry, its transform into the image, and the area eraser's holes
/// (polygons in the shape's plane), fabric's inverted `clipPath`.
#[derive(Clone, PartialEq, Debug)]
struct Obj {
    shape: Shape,
    m: Mat,
    holes: Vec<Vec<Pt>>,
}

impl Obj {
    fn new(shape: Shape) -> Self {
        Self { shape, m: Mat::ID, holes: Vec::new() }
    }

    /// The transformed corners of the object's box, in image pixels (fabric's `aCoords`).
    fn corners(&self, text_width: f32) -> [Pt; 4] {
        self.shape.bbox(text_width).corners().map(|p| self.m.apply(p))
    }

    fn contains(&self, p: Pt, text_width: f32) -> bool {
        self.shape.bbox(text_width).contains(self.m.invert().apply(p))
    }

    /// `getBoundingRect`: the axis-aligned bounds of the transformed box.
    fn aabb(&self, text_width: f32) -> Rect {
        Rect::of_points(&self.corners(text_width))
    }
}

/// Height of a text box (`calcTextHeight`): the last line has no line spacing.
fn text_height(size: f32, lines: usize) -> f32 {
    size * FONT_SIZE_MULT + (lines.max(1) - 1) as f32 * size * FONT_SIZE_MULT * LINE_HEIGHT
}

/// Top of text line `i` within the text box.
fn text_line_top(size: f32, i: usize) -> f32 {
    i as f32 * size * FONT_SIZE_MULT * LINE_HEIGHT
}

/// Baseline of text line `i` within the text box (`_renderTextCommon`).
fn text_baseline(size: f32, i: usize) -> f32 {
    text_line_top(size, i) + size * FONT_SIZE_MULT * (1. - FONT_SIZE_FRACTION)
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

/// One stretch of the area eraser's mask (`createAreaEraserMask`): a capsule around the segment
/// from `a` to `b`, or a circle when they meet.
fn eraser_capsule(a: Pt, b: Pt, radius: f32) -> Vec<Pt> {
    const STEPS: usize = 16;
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let len = dx.hypot(dy);
    let base = if len > 0. { dy.atan2(dx) } else { 0. };
    let arc = |c: Pt, from: f32, out: &mut Vec<Pt>| {
        for i in 0..=STEPS {
            let t = from + std::f32::consts::PI * i as f32 / STEPS as f32;
            out.push(point(c.x + radius * t.cos(), c.y + radius * t.sin()));
        }
    };
    let mut points = Vec::with_capacity(2 * STEPS + 2);
    let half = std::f32::consts::FRAC_PI_2;
    arc(b, base - half, &mut points);
    arc(a, base + half, &mut points);
    points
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

#[derive(Clone, Copy, PartialEq, Debug)]
enum Control {
    Scale(i8, i8),
    Rotate,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum TransformKind {
    Move,
    Control(Control),
}

enum Gesture {
    Draw { start: Pt },
    Crop { start: Pt, previous: Rect },
    CropMove { last: Pt },
    CropResize { handle: (i8, i8), rect: Rect },
    /// Moving, scaling or rotating the selection: the box's start transform and every
    /// selected object's start transform.
    Transform { kind: TransformKind, start: Pt, box_m: Mat, objects: Vec<Mat>, moved: bool, edit_on_release: bool },
    /// The drag-to-select box (`_groupSelector`), from this image point.
    BoxSelect { start: Pt, current: Pt },
    Erase,
    AreaErase { last: Pt, erased: bool },
    Pan { start: Point<Pixels>, scroll: Pt },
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

/// A selection box on screen, the way fabric lays out controls (`calcOCoords`): centre,
/// rotation, and the box size including padding.
#[derive(Clone, Copy, Debug)]
struct ControlBox {
    center: Pt,
    angle: f32,
    w: f32,
    h: f32,
    group: bool,
}

impl ControlBox {
    fn at(&self, x: f32, y: f32) -> Pt {
        let (s, c) = self.angle.sin_cos();
        point(self.center.x + x * c - y * s, self.center.y + x * s + y * c)
    }

    fn handle(&self, control: Control) -> Pt {
        match control {
            Control::Scale(hx, hy) => self.at(hx as f32 * self.w / 2., hy as f32 * self.h / 2.),
            Control::Rotate => {
                self.at(0., -self.h / 2. - if self.group { GROUP_ROTATE_OFFSET } else { ROTATE_OFFSET })
            }
        }
    }

    fn controls(&self) -> impl Iterator<Item = Control> {
        HANDLES.into_iter().map(|(x, y)| Control::Scale(x, y)).chain([Control::Rotate])
    }

    /// `findControl`: the control whose square (`cornerSize`, the rotate handle's `sizeX`) is under `p`.
    fn control_at(&self, p: Pt) -> Option<Control> {
        let (s, c) = self.angle.sin_cos();
        self.controls().collect::<Vec<_>>().into_iter().rev().find(|&control| {
            let size = match (control, self.group) {
                (_, true) => GROUP_CONTROL_SIZE,
                (Control::Rotate, false) => ROTATE_SIZE,
                _ => CONTROL_SIZE,
            };
            let h = self.handle(control);
            let (dx, dy) = (p.x - h.x, p.y - h.y);
            let (lx, ly) = (dx * c + dy * s, -dx * s + dy * c);
            lx.abs() <= size / 2. && ly.abs() <= size / 2.
        })
    }
}

/// The text being typed into: the caret as a byte offset, and whether the whole text is selected.
#[derive(Clone, Copy, PartialEq, Debug)]
struct TextEdit {
    caret: usize,
    all: bool,
}

/// The rasterized annotation layer currently on screen.
struct Layer {
    key: (u64, u32, [i32; 4]),
    image: Arc<RenderImage>,
    bounds: Bounds<Pixels>,
}

pub struct ImageEditor {
    shot: InstanceScreenshot,
    width: f32,
    height: f32,
    objects: Vec<Obj>,
    /// Bumped whenever `objects` changes, to know when to rasterize again.
    generation: u64,
    draft: Option<Shape>,
    crop: Rect,
    history: Vec<(Vec<Obj>, Rect)>,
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
    /// The selected objects, in stacking order.
    selected: Vec<usize>,
    /// The multi-selection's own box (`ActiveSelection`): its plane rectangle and transform.
    group: Option<(Rect, Mat)>,
    editing_text: Option<TextEdit>,
    text_widths: Vec<f32>,
    zoom: f32,
    fit: bool,
    fit_scale: f32,
    /// The viewport's scroll offset, like `scrollLeft`/`scrollTop`.
    scroll: Pt,
    space_down: bool,
    gesture: Option<Gesture>,
    pointer: Option<Point<Pixels>>,
    shift: bool,
    picker: Option<(f32, f32, f32)>,
    hex: Entity<TextInput>,
    value_input: Entity<TextInput>,
    layer: Option<Layer>,
    swatch_bounds: Rc<Cell<Bounds<Pixels>>>,
    slider_bounds: Rc<Cell<Bounds<Pixels>>>,
    sv_bounds: Rc<Cell<Bounds<Pixels>>>,
    hue_bounds: Rc<Cell<Bounds<Pixels>>>,
    save_bounds: Rc<Cell<Bounds<Pixels>>>,
    save_menu_open: bool,
    save_menu_was_open: bool,
    saving: bool,
    focus: FocusHandle,
    _subscriptions: Vec<gpui::Subscription>,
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
        let value_input = cx.new(|cx| TextInput::new("", cx).with_filter(|c| c.is_ascii_digit()));
        let subscriptions = vec![
            cx.subscribe(&hex, |this: &mut Self, input, _: &InputEvent, cx| {
                let text = input.read(cx).text().to_string();
                if let (6, Ok(value)) = (text.len(), u32::from_str_radix(&text, 16)) {
                    if this.picker.is_some() && value != this.color {
                        this.picker = Some(rgb_to_hsv(value));
                        this.update_color(value, cx);
                    }
                }
            }),
            // `handlePropertyInput`: every edit is applied at once, rounded and clamped, and the
            // field shows the applied value.
            cx.subscribe(&value_input, |this: &mut Self, input, event: &InputEvent, cx| {
                if !matches!(event, InputEvent::Changed) {
                    return;
                }
                let Some(size_kind) = this.property_value_kind() else { return };
                let text = input.read(cx).text().to_string();
                let (min, max) = if size_kind { (12., 120.) } else { (1., 40.) };
                let value = text.parse::<f32>().unwrap_or(0.).round().clamp(min, max);
                if value != this.property_value() {
                    this.update_value(value, cx);
                }
                let shown = (value as u32).to_string();
                if text != shown {
                    input.update(cx, |input, cx| input.set_text(shown, cx));
                }
            }),
            cx.observe(&crate::ui::overlay(cx), |this: &mut Self, overlay, cx| {
                if this.save_menu_open && overlay.read(cx).menu.is_none() {
                    this.save_menu_open = false;
                    cx.notify();
                }
            }),
        ];
        let crop = Rect { x: 0., y: 0., w: width, h: height };
        let mut this = Self {
            shot,
            width,
            height,
            objects: Vec::new(),
            generation: 0,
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
            selected: Vec::new(),
            group: None,
            editing_text: None,
            text_widths: Vec::new(),
            zoom: 1.,
            fit: true,
            fit_scale: 1.,
            scroll: point(0., 0.),
            space_down: false,
            gesture: None,
            pointer: None,
            shift: false,
            picker: None,
            hex,
            value_input,
            layer: None,
            swatch_bounds: Rc::default(),
            slider_bounds: Rc::default(),
            sv_bounds: Rc::default(),
            hue_bounds: Rc::default(),
            save_bounds: Rc::default(),
            save_menu_open: false,
            save_menu_was_open: false,
            saving: false,
            focus: cx.focus_handle(),
            _subscriptions: subscriptions,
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

    fn changed(&mut self) {
        self.generation += 1;
    }

    /// The viewport (`px-6 pb-[5.75rem] pt-[4.75rem]`, `overflow-auto`): the image is centred
    /// while it fits and scrolls once it doesn't.
    fn view(&self, window: &Window) -> View {
        let viewport = window.viewport_size();
        let (vw, vh) = (f32::from(viewport.width), f32::from(viewport.height));
        let (aw, ah) = ((vw - 48.).max(1.), (vh - 76. - 92.).max(1.));
        let zoom = self.current_zoom();
        let (dw, dh) = (self.width * zoom, self.height * zoom);
        let (sx, sy) = self.clamped_scroll(window);
        let x = if dw <= aw { 24. + (aw - dw) / 2. } else { 24. - sx };
        let y = if dh <= ah { 76. + (ah - dh) / 2. } else { 76. - sy };
        View { origin: point(x, y), zoom }
    }

    fn max_scroll(&self, window: &Window) -> Pt {
        let viewport = window.viewport_size();
        let zoom = self.current_zoom();
        point(
            (self.width * zoom + 48. - f32::from(viewport.width)).max(0.),
            (self.height * zoom + 168. - f32::from(viewport.height)).max(0.),
        )
    }

    fn clamped_scroll(&self, window: &Window) -> (f32, f32) {
        let max = self.max_scroll(window);
        (self.scroll.x.clamp(0., max.x), self.scroll.y.clamp(0., max.y))
    }

    fn set_scroll(&mut self, scroll: Pt, window: &Window) {
        let max = self.max_scroll(window);
        self.scroll = point(scroll.x.clamp(0., max.x), scroll.y.clamp(0., max.y));
    }

    fn current_zoom(&self) -> f32 {
        if self.fit { self.fit_scale } else { self.zoom }
    }

    /// `setZoom`: the scroll offset stays where it is, as the browser keeps `scrollLeft`.
    fn set_zoom(&mut self, zoom: f32, window: &Window, cx: &mut Context<Self>) {
        let (sx, sy) = self.clamped_scroll(window);
        self.fit = false;
        self.zoom = zoom.clamp(MIN_ZOOM, MAX_ZOOM);
        self.set_scroll(point(sx, sy), window);
        cx.notify();
    }

    fn set_fit(&mut self, cx: &mut Context<Self>) {
        self.fit = true;
        self.scroll = point(0., 0.);
        cx.notify();
    }

    fn text_width(&self, i: usize) -> f32 {
        self.text_widths.get(i).copied().unwrap_or(0.)
    }

    fn bbox(&self, i: usize) -> Rect {
        self.objects[i].shape.bbox(self.text_width(i))
    }

    fn single(&self) -> Option<usize> {
        match self.selected.as_slice() {
            [i] => Some(*i),
            _ => None,
        }
    }

    /// `selectedPropertyKind ?? (selectionCount === 0 ? tool : undefined)`.
    fn property_kind(&self) -> Option<Tool> {
        match self.selected.as_slice() {
            [] => Some(self.tool),
            [i] => Some(self.objects[*i].shape.kind()),
            _ => None,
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

    fn property_value(&self) -> f32 {
        if self.property_value_kind() == Some(true) { self.font_size } else { self.stroke }
    }

    fn has_color_property(&self) -> bool {
        match self.property_kind() {
            Some(Tool::Pen | Tool::Highlight | Tool::Arrow | Tool::Rectangle | Tool::Ellipse | Tool::Text) => true,
            Some(Tool::Censor) => self.selected.is_empty(),
            _ => false,
        }
    }

    /// `syncSelectionProperties`.
    fn sync_properties(&mut self) {
        if let Some(i) = self.single() {
            let shape = &self.objects[i].shape;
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
        if !self.selected.is_empty() {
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

    /// `updateColor`: only a single selection or the tool defaults change.
    fn update_color(&mut self, c: u32, cx: &mut Context<Self>) {
        self.color = c;
        match self.selected.as_slice() {
            [i] => {
                self.objects[*i].shape.set_color(c);
                self.changed();
            }
            [] if self.tool == Tool::Censor => self.default_censor_color = c,
            [] => self.default_color = c,
            _ => {}
        }
        cx.notify();
    }

    fn update_value(&mut self, value: f32, cx: &mut Context<Self>) {
        let single = self.single();
        if self.property_value_kind() == Some(true) {
            self.font_size = value;
            match single {
                Some(i) => {
                    if let Shape::Text { size, .. } = &mut self.objects[i].shape {
                        *size = value;
                    }
                    self.changed();
                }
                None if self.selected.is_empty() => self.default_font_size = value,
                None => {}
            }
        } else {
            self.stroke = value;
            match single {
                Some(i) => {
                    self.objects[i].shape.set_stroke_width(value);
                    self.changed();
                }
                None if !self.selected.is_empty() => {}
                None if self.tool == Tool::Highlight => self.default_highlight = value,
                None if self.tool == Tool::Eraser => self.default_eraser = value,
                None => self.default_width = value,
            }
        }
        cx.notify();
    }

    fn record_history(&mut self, cx: &mut Context<Self>) {
        let entry = (self.objects.clone(), self.crop);
        self.history.truncate(self.history_index + 1);
        if self.history.last() != Some(&entry) {
            self.history.push(entry);
            self.history_index = self.history.len() - 1;
        }
        cx.notify();
    }

    fn restore(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some((objects, crop)) = self.history.get(index).cloned() else { return };
        self.objects = objects;
        self.changed();
        self.crop = crop;
        self.history_index = index;
        self.clear_selection();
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

    fn clear_selection(&mut self) {
        self.selected.clear();
        self.group = None;
    }

    fn select_one(&mut self, i: usize) {
        self.selected = vec![i];
        self.group = None;
    }

    /// `ActiveSelection` of `indices`: a box around their bounds, axis-aligned to start with.
    fn select_many(&mut self, mut indices: Vec<usize>) {
        indices.sort_unstable();
        indices.dedup();
        match indices.len() {
            0 => self.clear_selection(),
            1 => self.select_one(indices[0]),
            _ => {
                let mut bounds: Option<Rect> = None;
                for &i in &indices {
                    let r = self.objects[i].aabb(self.text_width(i));
                    bounds = Some(match bounds {
                        None => r,
                        Some(b) => r.corners().into_iter().fold(b, Rect::union_point),
                    });
                }
                self.group = Some((bounds.unwrap_or_default(), Mat::ID));
                self.selected = indices;
            }
        }
    }

    /// The selection's control box on screen.
    fn control_box(&self, view: View) -> Option<ControlBox> {
        let (rect, m, group) = match (self.single(), self.group) {
            (Some(i), _) => (self.bbox(i), self.objects[i].m, false),
            (None, Some((rect, m))) => (rect, m, true),
            _ => return None,
        };
        Some(self.box_on_screen(rect, m, group, view))
    }

    fn box_on_screen(&self, rect: Rect, m: Mat, group: bool, view: View) -> ControlBox {
        let center = view.screen(m.apply(rect.center()));
        let padding = if group { 0. } else { CONTROL_PADDING };
        ControlBox {
            center: point(f32::from(center.x), f32::from(center.y)),
            angle: m.angle(),
            w: rect.w * m.scale_x().abs() * view.zoom + 2. * padding,
            h: rect.h * m.scale_y().abs() * view.zoom + 2. * padding,
            group,
        }
    }

    /// The box being transformed, in its own plane, and its transform.
    fn selection_box(&self) -> Option<(Rect, Mat)> {
        match (self.single(), self.group) {
            (Some(i), _) => Some((self.bbox(i), self.objects[i].m)),
            (None, Some(group)) => Some(group),
            _ => None,
        }
    }

    /// `searchPossibleTargets`: the topmost annotation whose box contains `p`.
    fn object_at(&self, p: Pt) -> Option<usize> {
        (0..self.objects.len()).rev().find(|&i| self.objects[i].contains(p, self.text_width(i)))
    }

    fn finish_text_editing(&mut self, cx: &mut Context<Self>) {
        if self.editing_text.take().is_some() {
            if let Some(i) = self.single() {
                if matches!(&self.objects[i].shape, Shape::Text { text, .. } if text.is_empty()) {
                    self.objects.remove(i);
                    self.changed();
                    self.clear_selection();
                }
            }
            self.record_history(cx);
        }
    }

    fn set_tool(&mut self, tool: Tool, cx: &mut Context<Self>) {
        self.finish_text_editing(cx);
        match self.gesture.take() {
            Some(Gesture::Crop { previous, .. }) => self.crop = previous,
            Some(Gesture::AreaErase { erased: true, .. } | Gesture::Erase) => self.record_history(cx),
            _ => {}
        }
        self.draft = None;
        self.tool = tool;
        if tool != Tool::Select {
            self.clear_selection();
        }
        self.picker = None;
        self.sync_properties();
        cx.notify();
    }

    fn delete_selection(&mut self, cx: &mut Context<Self>) {
        if self.selected.is_empty() {
            return;
        }
        self.editing_text = None;
        let mut indices = std::mem::take(&mut self.selected);
        self.group = None;
        indices.sort_unstable();
        for i in indices.into_iter().rev() {
            self.objects.remove(i);
        }
        self.changed();
        self.record_history(cx);
        self.sync_properties();
    }

    /// `eraseAtPoint`: removes the topmost annotation under the eraser.
    fn erase_at(&mut self, p: Pt, cx: &mut Context<Self>) -> bool {
        if let Some(i) = self.object_at(p) {
            self.objects.remove(i);
            self.changed();
            self.clear_selection();
            cx.notify();
            return true;
        }
        false
    }

    /// `eraseAreaWithPath`, a stretch at a time: every annotation the brush touches gets the
    /// stretch as a hole in its own plane.
    fn erase_area(&mut self, a: Pt, b: Pt) -> bool {
        let capsule = eraser_capsule(a, b, self.stroke.max(1.) / 2.);
        let bounds = Rect::of_points(&capsule);
        let mut erased = false;
        for i in 0..self.objects.len() {
            if bounds.overlaps(&self.objects[i].aabb(self.text_width(i))) {
                let inverse = self.objects[i].m.invert();
                self.objects[i].holes.push(capsule.iter().map(|p| inverse.apply(*p)).collect());
                erased = true;
            }
        }
        if erased {
            self.changed();
        }
        erased
    }

    /// Whether the system cursor is hidden for a brush outline (`hasBrushCursor`).
    fn has_brush(&self) -> bool {
        matches!(self.tool, Tool::Pen | Tool::Highlight) || (self.tool == Tool::Eraser && self.eraser_area)
    }

    fn is_typing(&self, window: &Window, cx: &App) -> bool {
        self.hex.read(cx).is_focused(window) || self.value_input.read(cx).is_focused(window)
    }

    /// `setCursorByClick`: the caret position nearest to image point `p` in text object `i`.
    fn caret_at(&self, i: usize, p: Pt, window: &Window) -> usize {
        let Shape::Text { at, text, size, .. } = &self.objects[i].shape else { return 0 };
        let local = self.objects[i].m.invert().apply(p);
        let lines: Vec<&str> = text.split('\n').collect();
        let step = size * FONT_SIZE_MULT * LINE_HEIGHT;
        let line = (((local.y - at.y) / step).floor().max(0.) as usize).min(lines.len() - 1);
        let start: usize = lines[..line].iter().map(|l| l.len() + 1).sum();
        let x = local.x - at.x;
        let content = lines[line];
        let best = content
            .char_indices()
            .map(|(b, _)| b)
            .chain([content.len()])
            .min_by(|&a, &b| {
                let da = (measure(window, &content[..a], *size) - x).abs();
                let db = (measure(window, &content[..b], *size) - x).abs();
                da.total_cmp(&db)
            })
            .unwrap_or(0);
        start + best
    }

    fn start_transform(&mut self, kind: TransformKind, p: Pt, edit_on_release: bool) {
        let Some((_, box_m)) = self.selection_box() else { return };
        let objects = self.selected.iter().map(|&i| self.objects[i].m).collect();
        self.gesture = Some(Gesture::Transform { kind, start: p, box_m, objects, moved: false, edit_on_release });
    }

    /// fabric's `__onMouseDown` with the selection tool: controls of the active selection, then
    /// shift-click to add or remove, dragging the selection, or the drag-to-select box.
    fn select_down(&mut self, p: Pt, pos: Pt, shift: bool, window: &mut Window, cx: &mut Context<Self>) {
        let view = self.view(window);
        if self.editing_text.is_none() {
            if let Some(control) = self.control_box(view).and_then(|b| b.control_at(pos)) {
                self.start_transform(TransformKind::Control(control), p, false);
                return;
            }
        }
        if self.editing_text.is_some() {
            if let Some(i) = self.single().filter(|&i| self.object_at(p) == Some(i)) {
                self.editing_text = Some(TextEdit { caret: self.caret_at(i, p, window), all: false });
                return;
            }
            self.finish_text_editing(cx);
        }
        let in_group = self.group.is_some_and(|(rect, m)| rect.contains(m.invert().apply(p)));
        let hit = self.object_at(p);
        if shift && !self.selected.is_empty() && (hit.is_some() || in_group) {
            let member = (0..self.objects.len())
                .rev()
                .find(|&i| self.selected.contains(&i) && self.objects[i].contains(p, self.text_width(i)));
            if let Some(target) = member.or(hit) {
                if self.selected.contains(&target) {
                    if self.selected.len() > 1 {
                        let rest = self.selected.iter().copied().filter(|&i| i != target).collect();
                        self.select_many(rest);
                    }
                } else {
                    let mut all = self.selected.clone();
                    all.push(target);
                    self.select_many(all);
                }
                self.sync_properties();
            }
            return;
        }
        if in_group {
            self.start_transform(TransformKind::Move, p, false);
            return;
        }
        match hit {
            Some(i) => {
                let was_selected = self.single() == Some(i);
                self.select_one(i);
                self.sync_properties();
                let text = matches!(self.objects[i].shape, Shape::Text { .. });
                self.start_transform(TransformKind::Move, p, was_selected && text);
            }
            None => {
                self.clear_selection();
                self.sync_properties();
                self.gesture = Some(Gesture::BoxSelect { start: p, current: p });
            }
        }
    }

    fn pointer_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        self.picker = None;
        window.focus(&self.focus, cx);
        if event.button == MouseButton::Middle || (event.button == MouseButton::Left && self.space_down) {
            let (sx, sy) = self.clamped_scroll(window);
            self.gesture = Some(Gesture::Pan { start: event.position, scroll: point(sx, sy) });
            cx.notify();
            return;
        }
        if event.button != MouseButton::Left {
            return;
        }
        let view = self.view(window);
        let p = view.image(event.position);
        let pos = point(f32::from(event.position.x), f32::from(event.position.y));
        match self.tool {
            Tool::Select => self.select_down(p, pos, event.modifiers.shift, window, cx),
            Tool::Crop => {
                if !self.is_full_crop() {
                    let crop_box = ControlBox {
                        center: {
                            let c = view.screen(self.crop.center());
                            point(f32::from(c.x), f32::from(c.y))
                        },
                        angle: 0.,
                        w: self.crop.w * view.zoom + 2. * CONTROL_PADDING,
                        h: self.crop.h * view.zoom + 2. * CONTROL_PADDING,
                        group: false,
                    };
                    if let Some(Control::Scale(hx, hy)) = crop_box.control_at(pos) {
                        self.gesture = Some(Gesture::CropResize { handle: (hx, hy), rect: self.crop });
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
            Tool::Eraser if self.eraser_area => {
                let erased = self.erase_area(p, p);
                self.gesture = Some(Gesture::AreaErase { last: p, erased });
            }
            Tool::Eraser => {
                self.gesture = Some(Gesture::Erase);
                self.erase_at(p, cx);
            }
            Tool::Text => {
                if let (Some(_), Some(i)) = (self.editing_text, self.single()) {
                    if self.object_at(p) == Some(i) {
                        self.editing_text = Some(TextEdit { caret: self.caret_at(i, p, window), all: false });
                        cx.notify();
                        return;
                    }
                }
                self.finish_text_editing(cx);
                let text = fl!("image-viewer-editor-tool-text").to_string();
                let caret = text.len();
                self.objects.push(Obj::new(Shape::Text { at: p, text, color: self.color, size: self.font_size }));
                self.changed();
                self.select_one(self.objects.len() - 1);
                self.editing_text = Some(TextEdit { caret, all: true });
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

    fn pointer_move(&mut self, pos: Point<Pixels>, modifiers: Modifiers, window: &mut Window, cx: &mut Context<Self>) {
        let view = self.view(window);
        let p = view.image(pos);
        self.shift = modifiers.shift;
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
            Some(Gesture::CropResize { handle, rect }) => {
                let (b, h) = (*rect, *handle);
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
                self.crop = self.sanitize_crop(Rect { x: x0, y: y0, w: x1 - x0, h: y1 - y0 });
            }
            Some(Gesture::Transform { kind, start, box_m, objects, moved, .. }) => {
                let (kind, start, box_m) = (*kind, *start, *box_m);
                if (p.x - start.x).abs() * view.zoom > 0. || (p.y - start.y).abs() * view.zoom > 0. {
                    *moved = true;
                }
                let objects = objects.clone();
                let Some((rect, _)) = self.selection_box() else { return };
                let group = self.group.is_some();
                let next = match kind {
                    TransformKind::Move => box_m.then(Mat::translate(p.x - start.x, p.y - start.y)),
                    TransformKind::Control(Control::Rotate) => {
                        let c = box_m.apply(rect.center());
                        let delta = (p.y - c.y).atan2(p.x - c.x) - (start.y - c.y).atan2(start.x - c.x);
                        box_m.then(Mat::about(c, Mat::rotate(delta)))
                    }
                    TransformKind::Control(Control::Scale(hx, hy)) => {
                        scaled(rect, box_m, (hx, hy), p, if group { 0. } else { CONTROL_PADDING / view.zoom }, modifiers.shift)
                    }
                };
                let delta = box_m.invert().then(next);
                for (k, &i) in self.selected.iter().enumerate() {
                    self.objects[i].m = objects[k].then(delta);
                }
                if let Some((_, m)) = self.group.as_mut() {
                    *m = next;
                }
                self.changed();
            }
            Some(Gesture::BoxSelect { current, .. }) => *current = p,
            Some(Gesture::Erase) => {
                self.erase_at(p, cx);
            }
            Some(Gesture::AreaErase { last, .. }) => {
                let from = *last;
                let erased = self.erase_area(from, p);
                if let Some(Gesture::AreaErase { last, erased: any }) = self.gesture.as_mut() {
                    *last = p;
                    *any |= erased;
                }
            }
            Some(Gesture::Pan { start, scroll }) => {
                let next = point(scroll.x - f32::from(pos.x - start.x), scroll.y - f32::from(pos.y - start.y));
                self.set_scroll(next, window);
            }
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
                        let censors = self.objects.iter().filter(|o| matches!(o.shape, Shape::Censor { .. })).count();
                        self.objects.insert(censors, Obj::new(draft));
                    } else {
                        self.objects.push(Obj::new(draft));
                    }
                    self.changed();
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
            Some(Gesture::Transform { moved, edit_on_release, .. }) => {
                if moved {
                    self.record_history(cx);
                } else if let (true, Some(i)) = (edit_on_release, self.single()) {
                    self.editing_text = Some(TextEdit { caret: self.caret_at(i, p, window), all: false });
                }
            }
            Some(Gesture::BoxSelect { start, .. }) => {
                let rect = Rect::from_points(start, p);
                if rect.w > 0. || rect.h > 0. {
                    let found = (0..self.objects.len())
                        .filter(|&i| polygon_overlaps_rect(&self.objects[i].corners(self.text_width(i)), &rect))
                        .collect();
                    self.select_many(found);
                    self.sync_properties();
                }
            }
            Some(Gesture::AreaErase { erased: true, .. } | Gesture::Erase) => self.record_history(cx),
            Some(Gesture::Pan { .. } | Gesture::Slider | Gesture::Saturation | Gesture::Hue) => {}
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
    fn escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.picker.take().is_some() {
            self.record_history(cx);
        } else if self.editing_text.is_some() {
            self.finish_text_editing(cx);
            self.clear_selection();
            self.sync_properties();
        } else if let Some(gesture) = self.gesture.take() {
            match gesture {
                Gesture::Crop { previous, .. } => self.crop = previous,
                Gesture::Erase | Gesture::AreaErase { erased: true, .. } => self.record_history(cx),
                _ => self.draft = None,
            }
        } else if !self.selected.is_empty() {
            self.clear_selection();
            self.sync_properties();
        } else if self.tool != Tool::Select {
            self.set_tool(Tool::Select, cx);
        } else {
            self.cancel(cx);
        }
        if self.value_input.read(cx).is_focused(window) {
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        if !self.saving {
            cx.emit(EditorEvent::Cancel);
        }
    }

    /// Typing into the text being edited, at the caret.
    fn edit_text(&mut self, key: &str, chars: Option<&str>, modifier: bool, window: &Window) -> bool {
        let (Some(edit), Some(i)) = (self.editing_text, self.single()) else { return false };
        let Shape::Text { text, size, .. } = &mut self.objects[i].shape else { return false };
        let _ = size;
        let mut caret = edit.caret.min(text.len());
        let prev = |t: &str, c: usize| t[..c].char_indices().last().map_or(0, |(b, _)| b);
        let next = |t: &str, c: usize| t[c..].chars().next().map_or(c, |ch| c + ch.len_utf8());
        let line_start = |t: &str, c: usize| t[..c].rfind('\n').map_or(0, |b| b + 1);
        let line_end = |t: &str, c: usize| t[c..].find('\n').map_or(t.len(), |b| c + b);
        if edit.all && !matches!(key, "left" | "right" | "home" | "end") {
            if matches!(key, "backspace" | "delete" | "enter") || chars.is_some_and(|c| !c.is_empty() && !modifier) {
                text.clear();
                caret = 0;
            }
        }
        match key {
            "backspace" if !edit.all => {
                if caret > 0 {
                    let start = prev(text, caret);
                    text.replace_range(start..caret, "");
                    caret = start;
                }
            }
            "delete" if !edit.all => {
                if caret < text.len() {
                    let end = next(text, caret);
                    text.replace_range(caret..end, "");
                }
            }
            "backspace" | "delete" => {}
            "enter" => {
                text.insert(caret, '\n');
                caret += 1;
            }
            "left" => caret = if edit.all { 0 } else { prev(text, caret) },
            "right" => caret = if edit.all { text.len() } else { next(text, caret) },
            "home" => caret = line_start(text, caret),
            "end" => caret = line_end(text, caret),
            "escape" => return false,
            _ => match chars {
                Some(chars) if !modifier && !chars.is_empty() => {
                    text.insert_str(caret, chars);
                    caret += chars.len();
                }
                _ => return false,
            },
        }
        let _ = window;
        self.editing_text = Some(TextEdit { caret, all: false });
        self.changed();
        true
    }

    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        let key = keystroke.key.as_str();
        let modifier = keystroke.modifiers.control || keystroke.modifiers.platform;
        if self.editing_text.is_some() {
            if self.edit_text(key, keystroke.key_char.as_deref(), modifier, window) {
                cx.stop_propagation();
                cx.notify();
            }
            return;
        }
        if self.is_typing(window, cx) || self.saving {
            return;
        }
        match key {
            "z" if modifier => {
                if keystroke.modifiers.shift { self.redo(cx) } else { self.undo(cx) }
            }
            "y" if keystroke.modifiers.control => self.redo(cx),
            "delete" | "backspace" => self.delete_selection(cx),
            "space" => {
                if !self.space_down {
                    self.space_down = true;
                    cx.notify();
                }
            }
            _ if !modifier && !keystroke.modifiers.alt => {
                let tool = tool_groups()
                    .into_iter()
                    .flatten()
                    .find(|(_, _, _, shortcut)| shortcut.eq_ignore_ascii_case(key));
                match tool {
                    Some((tool, ..)) => self.set_tool(tool, cx),
                    None => return,
                }
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    fn key_up(&mut self, event: &KeyUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.key == "space" && self.space_down {
            self.space_down = false;
            cx.notify();
        }
    }

    fn scroll_wheel(&mut self, event: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        let delta = match event.delta {
            gpui::ScrollDelta::Lines(lines) => point(lines.x * WHEEL_LINE, lines.y * WHEEL_LINE),
            gpui::ScrollDelta::Pixels(pixels) => point(f32::from(pixels.x), f32::from(pixels.y)),
        };
        if event.modifiers.control || event.modifiers.platform {
            let step = if delta.y > 0. { 0.1 } else { -0.1 };
            self.set_zoom(self.current_zoom() + step, window, cx);
            return;
        }
        // The browser scrolls sideways for shift + wheel.
        let delta = if event.modifiers.shift && delta.x == 0. { point(delta.y, 0.) } else { delta };
        let (sx, sy) = self.clamped_scroll(window);
        self.set_scroll(point(sx - delta.x, sy - delta.y), window);
        cx.notify();
    }

    fn save(&mut self, mode: ScreenshotEditSaveMode, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        self.finish_text_editing(cx);
        self.picker = None;
        self.saving = true;
        cx.notify();
        let (path, objects, crop) = (self.shot.path.clone(), self.objects.clone(), self.crop);
        let key = super::key_of(&self.shot);
        cx.spawn(async move |this, cx| {
            let png = cx.background_spawn(async move { render_png(&path, &objects, crop) }).await;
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

/// fabric's scaling controls for a box `rect` with transform `m`, the pointer at `p`: corners
/// scale evenly (`scalingEqually`) unless shift is held, sides scale one axis (`scalingX`/`Y`)
/// and may flip; the opposite side stays put.
fn scaled(rect: Rect, m: Mat, (hx, hy): (i8, i8), p: Pt, padding: f32, shift: bool) -> Mat {
    let c = rect.center();
    let anchor_local = point(c.x - hx as f32 * rect.w / 2., c.y - hy as f32 * rect.h / 2.);
    let anchor = m.apply(anchor_local);
    let (s, co) = m.angle().sin_cos();
    let (dx, dy) = (p.x - anchor.x, p.y - anchor.y);
    let unpad = |v: f32| {
        if v >= padding {
            v - padding
        } else if v <= -padding {
            v + padding
        } else {
            0.
        }
    };
    let lx = unpad(dx * co + dy * s);
    let ly = unpad(-dx * s + dy * co) * m.scale_y().signum();
    let (w, h) = ((rect.w * m.scale_x().abs()).max(1e-6), (rect.h * m.scale_y().abs()).max(1e-6));
    let (fx, fy) = if hx != 0 && hy != 0 && !shift {
        let f = (lx.abs() + ly.abs()) / (w + h);
        (f, f)
    } else {
        (if hx != 0 { lx * hx as f32 / w } else { 1. }, if hy != 0 { ly * hy as f32 / h } else { 1. })
    };
    let guard = |f: f32| if f.abs() < 1e-3 { 1e-3_f32.copysign(if f == 0. { 1. } else { f }) } else { f };
    Mat::about(anchor_local, Mat::scale(guard(fx), guard(fy))).then(m)
}

/// `intersectsWithRect || isContainedWithinRect || containsPoint`: whether a transformed box
/// touches the drag-to-select rectangle.
fn polygon_overlaps_rect(poly: &[Pt; 4], rect: &Rect) -> bool {
    if poly.iter().any(|p| rect.contains(*p)) {
        return true;
    }
    let inside = |q: Pt| {
        let mut sign = 0.;
        for k in 0..4 {
            let (a, b) = (poly[k], poly[(k + 1) % 4]);
            let cross = (b.x - a.x) * (q.y - a.y) - (b.y - a.y) * (q.x - a.x);
            if cross != 0. {
                if sign != 0. && cross.signum() != sign {
                    return false;
                }
                sign = cross.signum();
            }
        }
        true
    };
    if rect.corners().into_iter().any(inside) {
        return true;
    }
    let segments_cross = |a: Pt, b: Pt, c: Pt, d: Pt| {
        let orient = |p: Pt, q: Pt, r: Pt| (q.x - p.x) * (r.y - p.y) - (q.y - p.y) * (r.x - p.x);
        let (o1, o2, o3, o4) = (orient(a, b, c), orient(a, b, d), orient(c, d, a), orient(c, d, b));
        o1 * o2 < 0. && o3 * o4 < 0.
    };
    let rc = rect.corners();
    (0..4).any(|k| (0..4).any(|j| segments_cross(poly[k], poly[(k + 1) % 4], rc[j], rc[(j + 1) % 4])))
}

/// The advance width of `text` in Inter at `size`.
fn measure(window: &Window, text: &str, size: f32) -> f32 {
    if text.is_empty() {
        return 0.;
    }
    let shaped =
        window.text_system().shape_line(SharedString::from(text.to_string()), px(size), &[text_run(text.len(), gpui::white())], None);
    f32::from(shaped.width)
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

fn screen_pt(p: Pt) -> Point<Pixels> {
    point(px(p.x), px(p.y))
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

/// Paints the shape being drawn, as fabric previews it before mouse-up.
fn paint_draft(shape: &Shape, view: View, window: &mut Window) {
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
            let pts = r.corners().map(|p| view.screen(p));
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
        // The preview is the bare `Line`; the head is added on mouse-up.
        Shape::Arrow { from, to, color, width } => {
            if let Some(path) = stroke_path(&[view.screen(*from), view.screen(*to)], false, width * z, false, None) {
                window.paint_path(path, hsla_of(*color, 1.));
            }
        }
        Shape::Censor { rect, .. } => {
            let pts = rect.corners().map(|p| view.screen(p));
            let dash = [px(10. * z), px(8. * z)];
            if let Some(path) = stroke_path(&pts, true, 2. * z, false, Some(&dash)) {
                window.paint_path(path, gpui::white());
            }
        }
        Shape::Text { .. } => {}
    }
}

fn svg_options() -> resvg::usvg::Options<'static> {
    static FONTS: OnceLock<Arc<resvg::usvg::fontdb::Database>> = OnceLock::new();
    let fonts = FONTS.get_or_init(|| {
        let mut db = resvg::usvg::fontdb::Database::new();
        if let Some(font) = crate::assets::Assets::get("fonts/inter/Inter-Regular.otf") {
            db.load_font_data(font.data.into_owned());
        }
        Arc::new(db)
    });
    let mut options = resvg::usvg::Options::default();
    options.fontdb = fonts.clone();
    options.font_family = crate::assets::FONT_FAMILY.to_string();
    options
}

/// The annotation layer as SVG in image pixels: each object in its own plane under its
/// transform, with the area eraser's holes as a mask.
fn annotations_svg(objects: &[Obj], width: f32, height: f32) -> String {
    use std::fmt::Write as _;
    let mut svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" viewBox="0 0 {width} {height}">"#);
    let points = |pts: &[Pt]| pts.iter().map(|p| format!("{},{}", p.x, p.y)).collect::<Vec<_>>().join(" ");
    for (index, object) in objects.iter().enumerate() {
        let mut mask = String::new();
        if !object.holes.is_empty() {
            const FAR: f32 = 1.0e6;
            let _ = write!(
                svg,
                r##"<mask id="hole{index}" maskUnits="userSpaceOnUse" x="{}" y="{}" width="{}" height="{}"><rect x="{}" y="{}" width="{}" height="{}" fill="#fff"/>"##,
                -FAR,
                -FAR,
                2. * FAR,
                2. * FAR,
                -FAR,
                -FAR,
                2. * FAR,
                2. * FAR
            );
            for hole in &object.holes {
                let _ = write!(svg, r##"<polygon points="{}" fill="#000"/>"##, points(hole));
            }
            svg.push_str("</mask>");
            mask = format!(r#" mask="url(#hole{index})""#);
        }
        let _ = write!(svg, r#"<g transform="{}"{mask}>"#, object.m.svg());
        let _ = match &object.shape {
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
                    let _ = write!(
                        svg,
                        r##"<text x="{}" y="{}" font-family="Inter" font-size="{size}" fill="#{color:06x}" xml:space="preserve">{escaped}</text>"##,
                        at.x,
                        at.y + text_baseline(*size, i),
                    );
                }
                Ok(())
            }
        };
        svg.push_str("</g>");
    }
    svg.push_str("</svg>");
    svg
}

/// Rasterizes the part `visible` (image pixels) of the annotation layer at `scale` device
/// pixels per image pixel, as straight BGRA for GPUI.
fn rasterize(svg: &str, visible: Rect, scale: f32) -> Option<(RenderImage, u32, u32)> {
    use resvg::tiny_skia;
    let tree = resvg::usvg::Tree::from_str(svg, &svg_options()).ok()?;
    let (w, h) = ((visible.w * scale).ceil().max(1.) as u32, (visible.h * scale).ceil().max(1.) as u32);
    let mut pixmap = tiny_skia::Pixmap::new(w, h)?;
    let transform = tiny_skia::Transform::from_row(scale, 0., 0., scale, -visible.x * scale, -visible.y * scale);
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    let mut data = pixmap.take_demultiplied();
    for pixel in data.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    let buffer = image::RgbaImage::from_raw(w, h, data)?;
    Some((RenderImage::new(vec![image::Frame::new(buffer)]), w, h))
}

/// `exportPng`: the image with every annotation, cropped, as PNG bytes.
fn render_png(path: &Path, objects: &[Obj], crop: Rect) -> anyhow::Result<Vec<u8>> {
    use resvg::tiny_skia;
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
    let tree = resvg::usvg::Tree::from_str(&annotations_svg(objects, width as f32, height as f32), &svg_options())?;
    resvg::render(&tree, tiny_skia::Transform::identity(), &mut pixmap.as_mut());
    let rendered = image::RgbaImage::from_raw(width, height, pixmap.take_demultiplied()).context("could not render")?;
    let cropped =
        image::imageops::crop_imm(&rendered, crop.x as u32, crop.y as u32, crop.w as u32, crop.h as u32).to_image();
    let mut png = Vec::new();
    cropped.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)?;
    Ok(png)
}

/// A rotated rectangle outline of `w`×`h` around the box centre, `width` thick.
fn paint_box_outline(b: &ControlBox, w: f32, h: f32, width: f32, color: Hsla, window: &mut Window) {
    let pts = [(-1., -1.), (1., -1.), (1., 1.), (-1., 1.)].map(|(x, y)| screen_pt(b.at(x * w / 2., y * h / 2.)));
    if let Some(path) = stroke_path(&pts, true, width, false, None) {
        window.paint_path(path, color);
    }
}

/// fabric's `_renderControls`: the border, the line up to the rotate handle and the handles.
fn paint_controls(b: &ControlBox, alpha: f32, window: &mut Window) {
    let (color, line) = if b.group { (hsla_of(GROUP_COLOR, alpha), 1.) } else { (hsla_of(SELECTION, alpha), BORDER_SCALE) };
    let (bw, bh) = (b.w + line, b.h + line);
    paint_box_outline(b, bw, bh, line, color, window);
    let offset = if b.group { GROUP_ROTATE_OFFSET } else { ROTATE_OFFSET };
    if let Some(path) = stroke_path(&[screen_pt(b.at(0., -bh / 2.)), screen_pt(b.at(0., -bh / 2. - offset))], false, line, false, None) {
        window.paint_path(path, color);
    }
    for control in b.controls() {
        let c = b.handle(control);
        if b.group {
            // `transparentCorners`: stroked squares.
            let half = GROUP_CONTROL_SIZE / 2.;
            let (s, co) = b.angle.sin_cos();
            let pts = [(-half, -half), (half, -half), (half, half), (-half, half)]
                .map(|(x, y)| point(px(c.x + x * co - y * s), px(c.y + x * s + y * co)));
            if let Some(path) = stroke_path(&pts, true, 1., false, None) {
                window.paint_path(path, color);
            }
        } else {
            let d = if control == Control::Rotate { ROTATE_SIZE } else { CONTROL_SIZE };
            let r = px(d / 2. + 1.);
            let mut white = gpui::white();
            white.a = alpha;
            window.paint_quad(gpui::quad(
                Bounds::new(point(px(c.x) - r, px(c.y) - r), size(r * 2., r * 2.)),
                r,
                color,
                px(2.),
                white,
                Default::default(),
            ));
        }
    }
}

/// A quad in an object's plane, painted through its transform.
fn paint_local_quad(r: Rect, m: Mat, view: View, color: Hsla, window: &mut Window) {
    let pts = r.corners().map(|p| view.screen(m.apply(p)));
    if let Some(path) = fill_path(&pts) {
        window.paint_path(path, color);
    }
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
            .objects
            .iter()
            .map(|object| match &object.shape {
                Shape::Text { text, size, .. } => text.split('\n').map(|line| measure(window, line, *size)).fold(0., f32::max),
                _ => 0.,
            })
            .collect();
        let view = self.view(window);
        let image_bounds = view.rect(&self.full_crop());

        // The annotation layer, rasterized for the visible part of the image.
        let scale = window.scale_factor();
        let visible = {
            let x0 = ((-view.origin.x) / view.zoom).floor().max(0.);
            let y0 = ((-view.origin.y) / view.zoom).floor().max(0.);
            let x1 = ((vw - view.origin.x) / view.zoom).ceil().min(self.width);
            let y1 = ((vh - view.origin.y) / view.zoom).ceil().min(self.height);
            Rect { x: x0, y: y0, w: (x1 - x0).max(0.), h: (y1 - y0).max(0.) }
        };
        let key = (
            self.generation,
            (view.zoom * scale).to_bits(),
            [visible.x as i32, visible.y as i32, visible.w as i32, visible.h as i32],
        );
        if self.objects.is_empty() {
            if let Some(old) = self.layer.take() {
                let _ = window.drop_image(old.image);
            }
        } else if self.layer.as_ref().is_none_or(|layer| layer.key != key) && visible.w > 0. && visible.h > 0. {
            let svg = annotations_svg(&self.objects, self.width, self.height);
            if let Some((image, w, h)) = rasterize(&svg, visible, view.zoom * scale) {
                let origin = view.screen(point(visible.x, visible.y));
                let bounds = Bounds::new(origin, size(px(w as f32 / scale), px(h as f32 / scale)));
                if let Some(old) = self.layer.replace(Layer { key, image: Arc::new(image), bounds }) {
                    let _ = window.drop_image(old.image);
                }
            }
        }
        let layer_image = self.layer.as_ref().filter(|l| l.key == key).map(|l| (l.image.clone(), l.bounds));

        let moving = matches!(self.gesture, Some(Gesture::Transform { kind: TransformKind::Move, moved: true, .. }));
        let control_box = self.control_box(view);
        let members: Vec<ControlBox> = if self.group.is_some() {
            self.selected.iter().map(|&i| self.box_on_screen(self.bbox(i), self.objects[i].m, false, view)).collect()
        } else {
            Vec::new()
        };
        let editing = self.editing_text;
        // The caret or the selected text, in the edited text's plane.
        let text_marks: Vec<(Rect, Hsla)> = match (editing, self.single()) {
            (Some(edit), Some(i)) => match &self.objects[i].shape {
                Shape::Text { at, text, size, color } => {
                    let lines: Vec<&str> = text.split('\n').collect();
                    if edit.all {
                        lines
                            .iter()
                            .enumerate()
                            .filter(|(_, line)| !line.is_empty())
                            .map(|(n, line)| {
                                let h = if n + 1 == lines.len() { size * FONT_SIZE_MULT } else { size * FONT_SIZE_MULT * LINE_HEIGHT };
                                let w = measure(window, line, *size);
                                (Rect { x: at.x, y: at.y + text_line_top(*size, n), w, h }, gpui::hsla(214. / 360., 1., 0.53, 0.3))
                            })
                            .collect()
                    } else {
                        let before = &text[..edit.caret.min(text.len())];
                        let line = before.matches('\n').count();
                        let prefix = before.rsplit('\n').next().unwrap_or("");
                        let x = measure(window, prefix, *size);
                        let width = 2. / (self.objects[i].m.scale_x().abs() * view.zoom).max(1e-6);
                        let top = text_line_top(*size, line) + size * FONT_SIZE_MULT * (1. - FONT_SIZE_FRACTION)
                            - size * (1. - FONT_SIZE_FRACTION);
                        vec![(Rect { x: at.x + x - width / 2., y: at.y + top, w: width, h: *size }, hsla_of(*color, 1.))]
                    }
                }
                _ => Vec::new(),
            },
            _ => Vec::new(),
        };
        let text_m = self.single().map(|i| self.objects[i].m).unwrap_or(Mat::ID);
        let box_select = match self.gesture {
            Some(Gesture::BoxSelect { start, current }) => Some(Rect::from_points(start, current)),
            _ => None,
        };
        let paint_state = (self.draft.clone(), self.crop, self.is_full_crop(), self.tool);
        let layer = canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let (draft, crop, full_crop, tool) = paint_state;
                window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
                    if let Some((image, image_bounds)) = layer_image {
                        let _ = window.paint_image(image_bounds, image_bounds, Default::default(), image, 0, false);
                    }
                    if let Some(shape) = &draft {
                        paint_draft(shape, view, window);
                    }
                    let green = hsla_of(SELECTION, 1.);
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
                            let c = r.center();
                            let crop_box = ControlBox {
                                center: point(f32::from(c.x), f32::from(c.y)),
                                angle: 0.,
                                w: f32::from(r.size.width) + 2. * CONTROL_PADDING,
                                h: f32::from(r.size.height) + 2. * CONTROL_PADDING,
                                group: false,
                            };
                            for control in crop_box.controls().filter(|c| *c != Control::Rotate) {
                                let c = crop_box.handle(control);
                                let r = px(CONTROL_SIZE / 2. + 1.);
                                window.paint_quad(gpui::quad(
                                    Bounds::new(point(px(c.x) - r, px(c.y) - r), size(r * 2., r * 2.)),
                                    r,
                                    green,
                                    px(2.),
                                    gpui::white(),
                                    Default::default(),
                                ));
                            }
                        }
                    }
                });
                // Selection UI is drawn over the whole viewport, like fabric's upper canvas.
                for (rect, color) in &text_marks {
                    paint_local_quad(*rect, text_m, view, *color, window);
                }
                let alpha = if moving { 0.4 } else { 1. };
                for member in &members {
                    paint_box_outline(member, member.w + BORDER_SCALE, member.h + BORDER_SCALE, BORDER_SCALE, hsla_of(SELECTION, alpha), window);
                }
                if let Some(b) = control_box {
                    if editing.is_some() {
                        paint_box_outline(&b, b.w + BORDER_SCALE, b.h + BORDER_SCALE, BORDER_SCALE, gpui::hsla(220. / 360., 1., 0.7, 0.25), window);
                    } else {
                        paint_controls(&b, alpha, window);
                    }
                }
                if let Some(r) = box_select {
                    let r = view.rect(&r);
                    window.paint_quad(gpui::quad(
                        r,
                        px(0.),
                        gpui::Rgba { r: 100. / 255., g: 100. / 255., b: 1., a: 0.3 },
                        px(1.),
                        gpui::hsla(0., 0., 1., 0.3),
                        Default::default(),
                    ));
                }
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();

        let panning = matches!(self.gesture, Some(Gesture::Pan { .. }));
        let brush = self.has_brush() && !self.space_down && !panning;
        let cursor = if panning {
            gpui::CursorStyle::ClosedHand
        } else if self.space_down {
            gpui::CursorStyle::OpenHand
        } else {
            match self.tool {
                Tool::Select => gpui::CursorStyle::Arrow,
                Tool::Text => gpui::CursorStyle::IBeam,
                _ => gpui::CursorStyle::Crosshair,
            }
        };
        let weak = cx.weak_entity();
        let capture = self.gesture.is_some().then(|| {
            canvas(
                |_, _, _| {},
                move |_, _, window, _| {
                    let w = weak.clone();
                    window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                        if phase == gpui::DispatchPhase::Bubble {
                            let _ = w.update(cx, |this, cx| this.pointer_move(event.position, event.modifiers, window, cx));
                        }
                    });
                    let w = weak.clone();
                    window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                        if phase == gpui::DispatchPhase::Bubble && matches!(event.button, MouseButton::Left | MouseButton::Middle) {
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
                if this.has_brush() {
                    if brush {
                        crate::ui::hide_cursor();
                    }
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

        let brush_pointer = self.pointer.filter(|_| brush).map(|pos| {
            let d = (self.stroke * view.zoom).max(2.);
            let color = if self.tool == Tool::Eraser { gpui::white() } else { hsla_of(self.color, 1.) };
            // `border` plus `shadow-[0_0_0_1px_rgb(0_0_0_/_80%),inset_0_0_0_1px_rgb(255_255_255_/_35%)]`.
            div()
                .absolute()
                .left(pos.x - px(d / 2. + 1.))
                .top(pos.y - px(d / 2. + 1.))
                .size(px(d + 2.))
                .rounded_full()
                .border_1()
                .border_color(gpui::hsla(0., 0., 0., 0.8))
                .child(
                    div()
                        .size_full()
                        .rounded_full()
                        .border_1()
                        .border_color(color)
                        .child(
                            div()
                                .size_full()
                                .rounded_full()
                                .border_1()
                                .border_color(gpui::hsla(0., 0., 1., 0.35))
                                .when(self.tool != Tool::Eraser, |el| el.bg(hsla_of(self.color, 0.15))),
                        ),
                )
        });

        div()
            .id("image-editor")
            .track_focus(&self.focus)
            .absolute()
            .inset_0()
            .on_action(cx.listener(|this, _: &crate::ui::Dismiss, window, cx| this.escape(window, cx)))
            .on_key_down(cx.listener(Self::key_down))
            .on_key_up(cx.listener(Self::key_up))
            .on_scroll(cx.listener(Self::scroll_wheel))
            // `isEditPan`: the middle button, or the left one with space held, anywhere in the viewport.
            .on_mouse_down(MouseButton::Middle, cx.listener(|this, event: &MouseDownEvent, window, cx| this.pointer_down(event, window, cx)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    if this.space_down && this.gesture.is_none() {
                        this.pointer_down(event, window, cx);
                    }
                }),
            )
            .child(surface)
            .children(brush_pointer)
            .children(capture)
            .child(self.toolbar(cx))
            .child(self.controls(window, cx))
            .children(self.picker_panel(window, cx))
    }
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
        for (gi, group) in tool_groups().iter().enumerate() {
            if gi > 0 {
                bar = bar.child(div().w(px(24.)).h(px(1.)).bg(gpui::hsla(0., 0., 1., 0.1)));
            }
            for (tool, label, icon, shortcut) in group.iter().cloned() {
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
    fn controls(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let white60 = gpui::hsla(0., 0., 1., 0.6);
        let label = |text: SharedString| {
            div().flex_none().text_base_tw().font_weight(FontWeight::SEMIBOLD).line_height(px(20.)).text_color(white60).child(text)
        };
        let show_crop = self.selected.is_empty() && self.tool == Tool::Crop;
        let show_eraser = self.selected.is_empty() && self.tool == Tool::Eraser;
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
                            .label(fl!("image-viewer-editor-crop-reset"))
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
                    vec![fl!("image-viewer-editor-eraser-element").into(), fl!("image-viewer-editor-eraser-area").into()],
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
                    .tooltip_text(fl!("image-viewer-editor-colour"))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_picker(cx)))
                    .child(div().size_full().rounded(px(12.)).border_1().border_color(t.surface_5).bg(hsla_of(self.color, 1.)))
                    .child(probe(&self.swatch_bounds)),
            );
        }
        if let Some(size_kind) = value_kind {
            let (min, max, value) = if size_kind { (12., 120., self.font_size) } else { (1., 40., self.stroke) };
            let progress = ((value - min) / (max - min)).clamp(0., 1.);
            let shown = (value as u32).to_string();
            let focused = self.value_input.read(cx).is_focused(window);
            if !focused && self.value_input.read(cx).text() != shown {
                self.value_input.update(cx, |input, cx| input.set_text(shown.clone(), cx));
            }
            let text_width = measure(window, self.value_input.read(cx).text(), 16.) + 4.;
            let input_focus = self.value_input.read(cx).focus_handle(cx);
            properties = properties.child(
                div()
                    .flex()
                    .w(px(208.))
                    .min_w_0()
                    .items_center()
                    .gap(px(8.))
                    .child(label(if size_kind { fl!("image-viewer-editor-size") } else { fl!("app-settings-default-instance-options-width-title") }.into()))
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
                                    window.focus(&this.focus, cx);
                                    this.gesture = Some(Gesture::Slider);
                                    this.pointer_move(event.position, event.modifiers, window, cx);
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
                        // `<input type="number">`: typed values apply as they are typed.
                        div()
                            .id("editor-value")
                            .flex_none()
                            .h(px(36.))
                            .w(px(48.))
                            .px(px(4.))
                            .rounded(px(12.))
                            .border_1()
                            // The app's global input styles hide the `border-surface-5` stroke.
                            .border_color(t.surface_4)
                            .bg(t.surface_4)
                            .when(focused, |el| el.shadow(vec![gpui::BoxShadow::new(px(0.), px(0.), t.brand_shadow).spread_radius(px(4.))]))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_text()
                            .text_base_tw()
                            .font_weight(FontWeight::SEMIBOLD)
                            .line_height(px(20.))
                            .text_color(gpui::white())
                            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                                cx.stop_propagation();
                                window.focus(&input_focus, cx);
                            })
                            .child(div().w(px(text_width.min(38.))).child(self.value_input.clone())),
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
            .when(!self.selected.is_empty(), |el| {
                el.child(
                    Button::icon_button("editor-delete", "trash", &fl!("image-viewer-editor-delete-selection"))
                        .kind(ButtonKind::Quiet(None))
                        .on_click(cx.listener(|this, _, _, cx| this.delete_selection(cx))),
                )
            })
            .child(
                Button::icon_button("editor-undo", "undo", &fl!("image-viewer-editor-undo"))
                    .kind(ButtonKind::Quiet(None))
                    .disabled(!can_undo)
                    .on_click(cx.listener(|this, _, _, cx| this.undo(cx))),
            )
            .child(
                Button::icon_button("editor-redo", "redo", &fl!("image-viewer-editor-redo"))
                    .kind(ButtonKind::Quiet(None))
                    .disabled(!can_redo)
                    .on_click(cx.listener(|this, _, _, cx| this.redo(cx))),
            )
            .child(
                Button::icon_button("editor-zoom-out", "zoom-out", &fl!("files-image_viewer-zoom_out"))
                    .kind(ButtonKind::Quiet(None))
                    .disabled(zoom <= MIN_ZOOM)
                    .on_click(cx.listener(move |this, _, window, cx| this.set_zoom(zoom - 0.1, window, cx))),
            )
            .child(
                div().w(px(64.)).child(
                    Button::new("editor-fit")
                        .kind(ButtonKind::Quiet(None))
                        .full_width()
                        .tooltip(fl!("image-viewer-editor-zoom-fit-workspace"))
                        // The quiet `Button`'s own colour wins over the `text-white/60` class.
                        .custom(div().text_color(t.base).child(if self.fit {
                            fl!("image-viewer-editor-zoom-fit").to_string()
                        } else {
                            format!("{}%", (zoom * 100.).round())
                        }))
                        .on_click(cx.listener(|this, _, _, cx| this.set_fit(cx))),
                ),
            )
            .child(
                Button::icon_button("editor-zoom-in", "zoom-in", &fl!("files-image_viewer-zoom_in"))
                    .kind(ButtonKind::Quiet(None))
                    .disabled(zoom >= MAX_ZOOM)
                    .on_click(cx.listener(move |this, _, window, cx| this.set_zoom(zoom + 0.1, window, cx))),
            );

        let weak = cx.weak_entity();
        let menu_button = Button::new("editor-save-menu")
            .icon("dropdown")
            .kind(ButtonKind::Colored(ButtonColor::Green))
            .square_left()
            .disabled(busy)
            .when(!self.save_menu_open, |b| b.tooltip(fl!("image-viewer-editor-more-save-options")))
            .on_click(move |_, _, cx| {
                let _ = weak.update(cx, |this, cx| {
                    // A click on the trigger while the menu is open only closes it.
                    if this.save_menu_was_open {
                        this.save_menu_was_open = false;
                        return;
                    }
                    let w = cx.weak_entity();
                    let items = vec![
                        MenuItem::new(fl!("image-viewer-editor-overwrite"), move |_, cx| {
                            let _ = w.update(cx, |this, cx| this.save(ScreenshotEditSaveMode::ReplaceEdit, cx));
                        })
                        .icon("save"),
                    ];
                    open_menu_at(save_bounds.get(), Placement::TopEnd { distance: px(8.) }, items, cx);
                    this.save_menu_open = true;
                    cx.notify();
                });
            });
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
                    .label(fl!("app-library-group-create-cancel"))
                    .kind(ButtonKind::Quiet(None))
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, _, cx| this.cancel(cx))),
            )
            .child(
                // `ButtonGroup`: the menu button overlaps by 1px so its stroke draws the seam.
                div()
                    .flex()
                    .child(
                        Button::new("editor-save")
                            .icon("save")
                            .label(fl!("image-viewer-editor-save-as-new"))
                            .kind(ButtonKind::Colored(ButtonColor::Green))
                            .square_right()
                            .disabled(busy)
                            .on_click(cx.listener(|this, _, _, cx| this.save(ScreenshotEditSaveMode::CreateCopy, cx))),
                    )
                    .child(
                        div()
                            .id("editor-save-menu-trigger")
                            .relative()
                            .ml(px(-1.))
                            .child(probe(&self.save_bounds))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, _| this.save_menu_was_open = this.save_menu_open),
                            )
                            .child(menu_button)
                            // The group clips both strokes at the seam, leaving the menu
                            // button's `::before` highlight as the divider.
                            .child(div().absolute().top_0().bottom_0().left(px(-1.)).w(px(1.)).bg(t.green))
                            .child(div().absolute().top_0().bottom_0().left_0().w(px(1.)).bg(linear_gradient(
                                180.,
                                linear_color_stop(gpui::hsla(0., 0., 1., 0.3), 0.),
                                linear_color_stop(gpui::hsla(0., 0., 1., 0.), 1.),
                            ))),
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
                                this.pointer_move(event.position, event.modifiers, window, cx);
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
                                this.pointer_move(event.position, event.modifiers, window, cx);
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
