//! The app's tooltip (`floating/Tooltip.vue` driven by `providers/tooltip.ts`).
//!
//! Elements get one with [`TooltipExt::tooltip_text`] (`v-tooltip`) or
//! [`TooltipExt::tooltip_on`] (`v-tooltip.right` and so on). A single panel, drawn by the
//! overlay above everything, sits 8px off the trigger's side, centered on it, flips to the
//! opposite side when it doesn't fit and shifts to stay 8px inside the window. It opens 300ms
//! after the pointer enters a trigger (at once when another tooltip is still open) and closes
//! 400ms after it leaves; moving between nearby triggers slides the open panel over.
//!
//! [`Tooltip::text`] is the older GPUI `.tooltip()` builder, which places the same-looking panel
//! at the pointer; prefer the extension.

use std::time::{Duration, Instant};

use gpui::{
    AnyView, App, AppContext as _, Bounds, Context, Element, ElementId, Entity, FontWeight, Global,
    GlobalElementId, Hitbox, HitboxBehavior, InspectorElementId, IntoElement, LayoutId, MouseExitEvent,
    MouseMoveEvent, ParentElement, PathBuilder, Pixels, Point, Position, Render, SharedString, Style, Styled,
    Task, TextRun, Window, canvas, deferred, div, point, px, relative,
};

use super::anim::{self, Presence};
use crate::theme::ActiveTheme as _;

const SHOW_DELAY: Duration = Duration::from_millis(300);
const HIDE_DELAY: Duration = Duration::from_millis(400);
/// `offset(8)`, `shift({ padding: 8 })`.
const OFFSET: f32 = 8.;
const PADDING: f32 = 8.;
/// `.tooltip-enter-active`: opacity 0.1s ease-out, scale 0.1s ease-out after 50ms.
const ENTER: Duration = Duration::from_millis(100);
const ENTER_SCALE_DELAY: Duration = Duration::from_millis(50);
/// `.tooltip-leave-active`: opacity and scale 0.08s ease-out.
const LEAVE: Duration = Duration::from_millis(80);
/// `.tooltip-moving`: left/top 0.15s `--ease-out-expo`.
const SLIDE: Duration = Duration::from_millis(150);
/// The panel jumps (re-enters) instead of sliding when the trigger moves farther than this.
const SLIDE_MAX: f32 = 150.;

const FONT_SIZE: f32 = 14.4;
const PAD_X: f32 = 12.;
const PAD_Y: f32 = 10.;

/// Which side of its trigger a tooltip prefers (`v-tooltip.right` …). The default is `Top`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, Default)]
pub enum Side {
    #[default]
    Top,
    Right,
    Bottom,
    Left,
}

impl Side {
    fn opposite(self) -> Self {
        match self {
            Side::Top => Side::Bottom,
            Side::Bottom => Side::Top,
            Side::Left => Side::Right,
            Side::Right => Side::Left,
        }
    }

    fn vertical(self) -> bool {
        matches!(self, Side::Top | Side::Bottom)
    }
}

/// Adds the app's tooltip to an element.
pub trait TooltipExt: ParentElement + Sized {
    /// `v-tooltip="text"`: shown above the element.
    fn tooltip_text(self, text: impl Into<SharedString>) -> Self {
        self.tooltip_on(Side::Top, text)
    }

    /// `v-tooltip.<side>="text"`.
    fn tooltip_on(mut self, side: Side, text: impl Into<SharedString>) -> Self {
        let text = text.into();
        if !text.is_empty() {
            self.extend([TooltipTarget { text, side }.into_any_element()]);
        }
        self
    }
}

impl<E: ParentElement> TooltipExt for E {}

#[derive(Clone, PartialEq, Debug)]
struct Target {
    text: SharedString,
    side: Side,
    bounds: Bounds<Pixels>,
}

struct Shown {
    target: Target,
    presence: Presence,
    /// Where the panel and its arrow slide from, when it moved over from another trigger.
    slide: Option<(Point<Pixels>, Pixels, Instant)>,
    /// The last drawn panel origin and arrow offset, the start of the next slide.
    drawn: Option<(Point<Pixels>, Pixels)>,
}

#[derive(Default)]
pub struct TooltipLayer {
    hovered: Option<Target>,
    /// The trigger under the pointer when the tooltip was dismissed; it stays quiet until the
    /// pointer leaves it, like a `mouseenter` that doesn't fire again.
    dismissed: Option<Target>,
    pending: Option<Target>,
    active: Option<Shown>,
    /// Closed or replaced panels still playing their leave transition.
    leaving: Vec<Shown>,
    show_task: Option<Task<()>>,
    hide_task: Option<Task<()>>,
    last_open: Option<Instant>,
    /// Whether the hovered and the shown trigger were drawn this frame (`unbindTooltipSource`
    /// when they weren't).
    saw_hovered: bool,
    saw_active: bool,
}

struct Layer(Entity<TooltipLayer>);

impl Global for Layer {}

pub(super) fn init(cx: &mut App) {
    let layer = cx.new(|_| TooltipLayer::default());
    cx.set_global(Layer(layer));
}

pub(super) fn layer(cx: &App) -> Entity<TooltipLayer> {
    cx.global::<Layer>().0.clone()
}

/// Hides the open tooltip at once (`dismissTooltip`).
pub fn dismiss_tooltip(cx: &mut App) {
    layer(cx).update(cx, |layer, cx| {
        layer.show_task = None;
        layer.hide_task = None;
        layer.dismissed = layer.hovered.take();
        layer.pending = None;
        layer.last_open = None;
        layer.clear(cx);
    });
}

impl TooltipLayer {
    /// A trigger reports itself while the frame is laid out.
    fn saw(&mut self, target: &Target) {
        let same = |other: &Target| other.text == target.text && other.side == target.side;
        if self.hovered.as_ref().is_some_and(same) {
            self.saw_hovered = true;
        }
        if let Some(active) = self.active.as_mut().filter(|a| same(&a.target)) {
            self.saw_active = true;
            // Follow the trigger when it moves (`autoUpdate`).
            if active.target.bounds != target.bounds {
                if self.hovered.as_ref() == Some(&active.target) {
                    self.hovered = Some(target.clone());
                }
                active.target.bounds = target.bounds;
            }
        }
    }

    /// After every trigger had its chance to report: forget the ones that are gone.
    fn sweep(&mut self, cx: &mut Context<Self>) {
        if !std::mem::take(&mut self.saw_hovered) && self.hovered.take().is_some() {
            self.pending = None;
            self.show_task = None;
        }
        if !std::mem::take(&mut self.saw_active) && self.active.is_some() {
            self.hide_task = None;
            self.clear(cx);
        }
    }

    fn pointer(&mut self, target: &Target, hovered: bool, cx: &mut Context<Self>) {
        if self.dismissed.as_ref() == Some(target) {
            if !hovered {
                self.dismissed = None;
            }
            return;
        }
        let is_hovered = self.hovered.as_ref() == Some(target);
        if hovered && !is_hovered {
            self.hovered = Some(target.clone());
            self.show(false, cx);
        } else if !hovered && is_hovered {
            self.hovered = None;
            self.hide(target, cx);
        }
    }

    fn show(&mut self, immediate: bool, cx: &mut Context<Self>) {
        let Some(target) = self.hovered.clone() else { return };
        self.show_task = None;
        self.pending = None;
        self.hide_task = None;
        let recent = self.last_open.is_some_and(|at| at.elapsed() <= SHOW_DELAY);
        if immediate || self.active.is_some() || recent {
            self.open(target, cx);
            return;
        }
        self.pending = Some(target.clone());
        self.show_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SHOW_DELAY).await;
            let _ = this.update(cx, |layer, cx| {
                if layer.pending.as_ref() == Some(&target) {
                    layer.pending = None;
                    layer.open(target, cx);
                }
            });
        }));
    }

    fn hide(&mut self, target: &Target, cx: &mut Context<Self>) {
        if self.hovered.is_some() {
            self.show(true, cx);
            return;
        }
        if self.pending.as_ref() == Some(target) {
            self.pending = None;
            self.show_task = None;
        }
        if self.active.as_ref().map(|a| &a.target) != Some(target) {
            return;
        }
        let target = target.clone();
        self.hide_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(HIDE_DELAY).await;
            let _ = this.update(cx, |layer, cx| {
                if layer.hovered.is_none() && layer.active.as_ref().map(|a| &a.target) == Some(&target) {
                    layer.hide_task = None;
                    layer.clear(cx);
                }
            });
        }));
    }

    fn open(&mut self, target: Target, cx: &mut Context<Self>) {
        self.last_open = Some(Instant::now());
        match self.active.take() {
            Some(shown) if shown.target == target => self.active = Some(shown),
            Some(shown) => {
                let (a, b) = (shown.target.bounds.center(), target.bounds.center());
                let distance = ((a.x - b.x).as_f32().powi(2) + (a.y - b.y).as_f32().powi(2)).sqrt();
                if distance > SLIDE_MAX || shown.drawn.is_none() {
                    self.retire(shown, cx);
                    self.active = Some(Shown { target, presence: Presence::enter(), slide: None, drawn: None });
                } else {
                    let slide = shown.drawn.map(|(origin, arrow)| (origin, arrow, Instant::now()));
                    self.active = Some(Shown { target, presence: shown.presence, slide, drawn: shown.drawn });
                }
            }
            None => self.active = Some(Shown { target, presence: Presence::enter(), slide: None, drawn: None }),
        }
        cx.notify();
    }

    fn clear(&mut self, cx: &mut Context<Self>) {
        if let Some(shown) = self.active.take() {
            self.retire(shown, cx);
        }
        cx.notify();
    }

    /// Starts `shown`'s leave transition; the layer drops it once that ends.
    fn retire(&mut self, mut shown: Shown, cx: &mut Context<Self>) {
        shown.presence = Presence::shown();
        shown.presence.set(false, LEAVE, Duration::ZERO);
        shown.slide = None;
        self.leaving.push(shown);
        cx.notify();
    }
}

/// The panel's size at scale 1 for `text`.
fn panel_size(text: &SharedString, scale: f32, window: &Window) -> (Pixels, Pixels) {
    let font = gpui::Font { weight: FontWeight::MEDIUM, ..gpui::font(crate::assets::FONT_FAMILY) };
    let run = TextRun { len: text.len(), font, color: gpui::black(), background_color: None, underline: None, strikethrough: None };
    let line = window.text_system().shape_line(text.clone(), px(FONT_SIZE * scale), &[run], None);
    (line.width + px(2. * PAD_X * scale + 2.), px((FONT_SIZE + 2. * PAD_Y) * scale + 2.))
}

/// floating-ui's `offset(8)`, `flip()`, `shift({ padding: 8 })` and `arrow()` for a panel of
/// `size` next to `trigger`: the panel's origin, its resolved side and the arrow's offset
/// along the panel edge (from its left or top border edge).
fn place(trigger: Bounds<Pixels>, preferred: Side, size: (Pixels, Pixels), viewport: gpui::Size<Pixels>) -> (Point<Pixels>, Side, Pixels) {
    let (w, h) = size;
    let origin_for = |side: Side| match side {
        Side::Top => point(trigger.center().x - w / 2., trigger.top() - px(OFFSET) - h),
        Side::Bottom => point(trigger.center().x - w / 2., trigger.bottom() + px(OFFSET)),
        Side::Left => point(trigger.left() - px(OFFSET) - w, trigger.center().y - h / 2.),
        Side::Right => point(trigger.right() + px(OFFSET), trigger.center().y - h / 2.),
    };
    let fits = |side: Side, o: Point<Pixels>| match side {
        Side::Top => o.y >= px(0.),
        Side::Bottom => o.y + h <= viewport.height,
        Side::Left => o.x >= px(0.),
        Side::Right => o.x + w <= viewport.width,
    };
    let mut side = preferred;
    let mut origin = origin_for(side);
    if !fits(side, origin) && fits(side.opposite(), origin_for(side.opposite())) {
        side = side.opposite();
        origin = origin_for(side);
    }
    if side.vertical() {
        origin.x = origin.x.min(viewport.width - px(PADDING) - w).max(px(PADDING));
    } else {
        origin.y = origin.y.min(viewport.height - px(PADDING) - h).max(px(PADDING));
    }
    // The 8px arrow box's offset inside the 1px border, centered on the trigger.
    let arrow = if side.vertical() {
        (trigger.center().x - origin.x - px(1.) - px(4.)).clamp(px(0.), (w - px(2.) - px(8.)).max(px(0.)))
    } else {
        (trigger.center().y - origin.y - px(1.) - px(4.)).clamp(px(0.), (h - px(2.) - px(8.)).max(px(0.)))
    };
    (origin, side, arrow)
}

impl Render for TooltipLayer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let viewport = window.viewport_size();
        let mut panels = Vec::new();
        let leaving = std::mem::take(&mut self.leaving);
        let mut items: Vec<(Shown, bool)> = leaving.into_iter().map(|s| (s, false)).collect();
        if let Some(active) = self.active.take() {
            items.push((active, true));
        }
        for (mut shown, live) in items {
            let presence = shown.presence;
            let (opacity, scale) = if presence.is_shown() {
                presence.tick(ENTER, Duration::ZERO, window);
                presence.tick(ENTER, ENTER_SCALE_DELAY, window);
                (
                    presence.eased(ENTER, Duration::ZERO, anim::ease_out),
                    anim::lerp(0.9, 1., presence.eased(ENTER, ENTER_SCALE_DELAY, anim::ease_out)),
                )
            } else {
                presence.tick(LEAVE, Duration::ZERO, window);
                let v = presence.eased(LEAVE, Duration::ZERO, anim::ease_out);
                (v, anim::lerp(1.1, 1., v))
            };
            let full = panel_size(&shown.target.text, 1., window);
            let (mut origin, side, mut arrow) = place(shown.target.bounds, shown.target.side, full, viewport);
            if let (false, Some((at, at_arrow))) = (live, shown.drawn) {
                (origin, arrow) = (at, at_arrow);
            }
            if let Some((from, from_arrow, since)) = shown.slide {
                let p = if anim::reduce_motion() { 1. } else { (since.elapsed().as_secs_f32() / SLIDE.as_secs_f32()).min(1.) };
                if p < 1. {
                    window.request_animation_frame();
                    let e = anim::ease_out_expo(p);
                    origin = point(px(anim::lerp(from.x.as_f32(), origin.x.as_f32(), e)), px(anim::lerp(from.y.as_f32(), origin.y.as_f32(), e)));
                    arrow = px(anim::lerp(from_arrow.as_f32(), arrow.as_f32(), e));
                } else {
                    shown.slide = None;
                }
            }
            if live {
                shown.drawn = Some((origin, arrow));
            }
            panels.push(panel(&shown.target.text, origin, side, arrow, full, opacity, scale, window, &t));
            if live {
                self.active = Some(shown);
            } else if !presence.settled(LEAVE, Duration::ZERO) {
                self.leaving.push(shown);
            }
        }
        let watch = cx.entity();
        div()
            .absolute()
            .inset_0()
            .children(panels)
            // A trigger that disappears never reports leaving; drop its hover once the pointer
            // moves off where it was.
            .child(
                canvas(|_, _, _| {}, move |_, _, window, cx| {
                    watch.update(cx, |layer, cx| layer.sweep(cx));
                    let watch = watch.clone();
                    window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                        if phase != gpui::DispatchPhase::Capture {
                            return;
                        }
                        watch.update(cx, |layer, cx| {
                            if layer.dismissed.as_ref().is_some_and(|t| !t.bounds.contains(&event.position)) {
                                layer.dismissed = None;
                            }
                            if let Some(target) = layer.hovered.clone()
                                && !target.bounds.contains(&event.position)
                            {
                                layer.pointer(&target, false, cx);
                            }
                        });
                    });
                })
                .absolute()
                .size_0(),
            )
    }
}

/// The panel at `scale` around the edge facing its trigger (`transform-origin`), with its arrow.
#[allow(clippy::too_many_arguments)]
fn panel(
    text: &SharedString,
    origin: Point<Pixels>,
    side: Side,
    arrow: Pixels,
    full: (Pixels, Pixels),
    opacity: f32,
    scale: f32,
    window: &Window,
    t: &crate::theme::Theme,
) -> gpui::AnyElement {
    // GPUI can't transform elements, so the panel is laid out at the scaled size instead.
    let (w, h) = panel_size(text, scale, window);
    let (fw, fh) = full;
    let pivot = match side {
        Side::Top => point(origin.x + fw / 2., origin.y + fh),
        Side::Bottom => point(origin.x + fw / 2., origin.y),
        Side::Left => point(origin.x + fw, origin.y + fh / 2.),
        Side::Right => point(origin.x, origin.y + fh / 2.),
    };
    let left = pivot.x + (origin.x - pivot.x) * scale;
    let top = pivot.y + (origin.y - pivot.y) * scale;
    let arrow = arrow * scale;
    let (fill, stroke) = (t.surface_3, t.surface_5);
    deferred(
        div()
            .absolute()
            .left(left)
            .top(top)
            .w(w)
            .h(h)
            .opacity(opacity)
            .child(
                div()
                    .size_full()
                    .font_family(crate::assets::FONT_FAMILY)
                    .bg(fill)
                    .border_1()
                    .border_color(stroke)
                    .rounded(px(8. * scale))
                    .px(px(PAD_X * scale))
                    .py(px(PAD_Y * scale))
                    .text_size(px(FONT_SIZE * scale))
                    .line_height(relative(1.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.contrast)
                    .whitespace_nowrap()
                    .shadow(vec![gpui::BoxShadow::new(px(0.), px(2.), gpui::hsla(0., 0., 0., 0.25)).blur_radius(px(4.))])
                    .child(text.clone()),
            )
            .child(
                canvas(|_, _, _| {}, move |bounds, _, window, _| {
                    // The 8px square (`size-2`) rotated toward the trigger, `-5px` outside the
                    // padding edge: its center lies on the border's outer edge.
                    let half = 4. * scale;
                    let d = px(half * std::f32::consts::SQRT_2);
                    let edge = px(1.);
                    let (c, dir) = match side {
                        Side::Top => (point(bounds.left() + edge + arrow + px(half), bounds.bottom()), point(px(0.), px(1.))),
                        Side::Bottom => (point(bounds.left() + edge + arrow + px(half), bounds.top()), point(px(0.), px(-1.))),
                        Side::Left => (point(bounds.right(), bounds.top() + edge + arrow + px(half)), point(px(1.), px(0.))),
                        Side::Right => (point(bounds.left(), bounds.top() + edge + arrow + px(half)), point(px(-1.), px(0.))),
                    };
                    let perp = point(dir.y, dir.x);
                    let tip = point(c.x + dir.x.as_f32() * d, c.y + dir.y.as_f32() * d);
                    let back = point(c.x - dir.x.as_f32() * d, c.y - dir.y.as_f32() * d);
                    let a = point(c.x + perp.x.as_f32() * d, c.y + perp.y.as_f32() * d);
                    let b = point(c.x - perp.x.as_f32() * d, c.y - perp.y.as_f32() * d);
                    let mut body = PathBuilder::fill();
                    body.move_to(tip);
                    body.line_to(a);
                    body.line_to(back);
                    body.line_to(b);
                    body.close();
                    if let Ok(path) = body.build() {
                        window.paint_path(path, fill);
                    }
                    // The border sits inside the square, so the stroke runs half a pixel in.
                    let inset = |p: Point<Pixels>| point(p.x - dir.x.as_f32() * px(0.7), p.y - dir.y.as_f32() * px(0.7));
                    let mut border = PathBuilder::stroke(px(1.));
                    border.move_to(inset(a));
                    border.line_to(inset(tip));
                    border.line_to(inset(b));
                    if let Ok(path) = border.build() {
                        window.paint_path(path, stroke);
                    }
                })
                .absolute()
                .inset_0(),
            ),
    )
    .with_priority(10)
    .into_any_element()
}

/// The invisible hover area [`TooltipExt`] adds over its parent.
struct TooltipTarget {
    text: SharedString,
    side: Side,
}

impl Element for TooltipTarget {
    type RequestLayoutState = ();
    type PrepaintState = (Hitbox, Bounds<Pixels>);

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style { position: Position::Absolute, ..Style::default() };
        style.inset.top = px(0.).into();
        style.inset.left = px(0.).into();
        style.inset.bottom = px(0.).into();
        style.inset.right = px(0.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> (Hitbox, Bounds<Pixels>) {
        // The bounds inside any scrolling or clipping ancestors, which is what hovering sees.
        let visible = bounds.intersect(&window.content_mask().bounds);
        let target = Target { text: self.text.clone(), side: self.side, bounds: visible };
        layer(cx).update(cx, |layer, _| layer.saw(&target));
        (window.insert_hitbox(bounds, HitboxBehavior::Normal), visible)
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _: &mut (),
        (hitbox, visible): &mut (Hitbox, Bounds<Pixels>),
        window: &mut Window,
        cx: &mut App,
    ) {
        let target = Target { text: self.text.clone(), side: self.side, bounds: *visible };
        let layer = layer(cx);
        let hitbox = hitbox.clone();
        let (move_target, move_layer) = (target.clone(), layer.clone());
        window.on_mouse_event(move |_: &MouseMoveEvent, phase, window, cx| {
            if phase == gpui::DispatchPhase::Capture {
                let hovered = hitbox.is_hovered(window);
                move_layer.update(cx, |layer, cx| layer.pointer(&move_target, hovered, cx));
            }
        });
        window.on_mouse_event(move |_: &MouseExitEvent, phase, _, cx| {
            if phase == gpui::DispatchPhase::Capture {
                layer.update(cx, |layer, cx| layer.pointer(&target, false, cx));
            }
        });
    }
}

/// GPUI's `.tooltip()` builder: the same panel, placed at the pointer.
pub struct Tooltip {
    text: SharedString,
}

impl Tooltip {
    pub fn text(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView {
        let text = text.into();
        move |_, cx| cx.new(|_| Self { text: text.clone() }).into()
    }
}

impl Render for Tooltip {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme();
        div().pl(px(12.)).pt(px(16.)).child(
            div()
                .font_family(crate::assets::FONT_FAMILY)
                .bg(t.surface_3)
                .border_1()
                .border_color(t.surface_5)
                .rounded(px(8.))
                .px(px(PAD_X))
                .py(px(PAD_Y))
                .text_size(px(FONT_SIZE))
                .line_height(px(FONT_SIZE))
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.contrast)
                .shadow(vec![
                    gpui::BoxShadow::new(px(0.), px(2.), gpui::hsla(0., 0., 0., 0.25)).blur_radius(px(4.)),
                ])
                .child(self.text.clone()),
        )
    }
}
