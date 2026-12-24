//! Shared pieces for porting the original's CSS transitions: its easing curves, a reversible
//! transition clock, and `expand`, which stands in for the `floating-expand` scale transform.
//!
//! GPUI has no element transforms, so scales are emulated: `expand` clips the panel to its
//! scaled rectangle and slides its content with the edge nearest the transform origin.

use std::time::{Duration, Instant};

use gpui::{
    AnyElement, App, Bounds, ContentMask, Element, ElementId, GlobalElementId, InspectorElementId, IntoElement,
    LayoutId, ParentElement, Pixels, Point, Styled, Window, div, point,
};

/// CSS `cubic-bezier(x1, y1, x2, y2)`.
pub fn cubic_bezier(x1: f32, y1: f32, x2: f32, y2: f32) -> impl Fn(f32) -> f32 + Copy {
    let (cx, bx, ax) = {
        let c = 3. * x1;
        let b = 3. * (x2 - x1) - c;
        (c, b, 1. - c - b)
    };
    let (cy, by, ay) = {
        let c = 3. * y1;
        let b = 3. * (y2 - y1) - c;
        (c, b, 1. - c - b)
    };
    move |t: f32| {
        if t <= 0. {
            return 0.;
        }
        if t >= 1. {
            return 1.;
        }
        let x_at = |s: f32| ((ax * s + bx) * s + cx) * s;
        let dx_at = |s: f32| (3. * ax * s + 2. * bx) * s + cx;
        // Newton's method, falling back to bisection where the slope is flat.
        let mut s = t;
        let mut solved = false;
        for _ in 0..8 {
            let err = x_at(s) - t;
            if err.abs() < 1e-5 {
                solved = true;
                break;
            }
            let d = dx_at(s);
            if d.abs() < 1e-6 {
                break;
            }
            s -= err / d;
        }
        if !solved {
            let (mut lo, mut hi) = (0f32, 1f32);
            s = t;
            for _ in 0..30 {
                let x = x_at(s);
                if (x - t).abs() < 1e-5 {
                    break;
                }
                if x < t {
                    lo = s;
                } else {
                    hi = s;
                }
                s = (lo + hi) / 2.;
            }
        }
        ((ay * s + by) * s + cy) * s
    }
}

/// CSS `ease-out`.
pub fn ease_out(t: f32) -> f32 {
    cubic_bezier(0., 0., 0.58, 1.)(t)
}

/// CSS `ease-in-out`.
pub fn ease_in_out(t: f32) -> f32 {
    cubic_bezier(0.42, 0., 0.58, 1.)(t)
}

/// Tailwind's default transition timing and its `ease-in-out` (`cubic-bezier(.4,0,.2,1)`).
pub fn tw_ease(t: f32) -> f32 {
    cubic_bezier(0.4, 0., 0.2, 1.)(t)
}

/// `--ease-out-expo` (`cubic-bezier(0.16, 1, 0.3, 1)`).
pub fn ease_out_expo(t: f32) -> f32 {
    cubic_bezier(0.16, 1., 0.3, 1.)(t)
}

/// A CSS transition between hidden (0) and shown (1) that reverses from wherever it is when
/// toggled midway, like a transition interrupted by removing its class.
#[derive(Clone, Copy, Debug)]
pub struct Presence {
    since: Instant,
    from: f32,
    shown: bool,
}

impl Presence {
    /// Starts hidden and transitions in.
    pub fn enter() -> Self {
        Self { since: Instant::now(), from: 0., shown: true }
    }

    /// Hidden, with nothing to animate until shown.
    pub fn hidden() -> Self {
        Self { since: Instant::now(), from: 0., shown: false }
    }

    /// Already fully shown (no enter transition).
    pub fn shown() -> Self {
        Self { since: Instant::now(), from: 1., shown: true }
    }

    pub fn is_shown(&self) -> bool {
        self.shown
    }

    /// The linear progress toward shown after `delay`, when a full transition takes `duration`.
    pub fn value(&self, duration: Duration, delay: Duration) -> f32 {
        if reduce_motion() {
            return if self.shown { 1. } else { 0. };
        }
        let elapsed = self.since.elapsed().saturating_sub(delay).as_secs_f32();
        let step = if duration.is_zero() { 1. } else { elapsed / duration.as_secs_f32() };
        if self.shown { (self.from + step).min(1.) } else { (self.from - step).max(0.) }
    }

    /// The value with `ease` applied the way a CSS transition eases from wherever it started
    /// toward its current target.
    pub fn eased(&self, duration: Duration, delay: Duration, ease: impl Fn(f32) -> f32) -> f32 {
        let v = self.value(duration, delay);
        if self.shown {
            let span = 1. - self.from;
            if span <= 0. { 1. } else { self.from + span * ease((v - self.from) / span) }
        } else if self.from <= 0. {
            0.
        } else {
            self.from * (1. - ease((self.from - v) / self.from))
        }
    }

    /// Whether the transition has reached its end.
    pub fn settled(&self, duration: Duration, delay: Duration) -> bool {
        let v = self.value(duration, delay);
        if self.shown { v >= 1. } else { v <= 0. }
    }

    /// Reverses toward shown (`true`) or hidden from the current value.
    pub fn set(&mut self, shown: bool, duration: Duration, delay: Duration) {
        if self.shown != shown {
            *self = Self { from: self.value(duration, delay), since: Instant::now(), shown };
        }
    }

    /// How long until the transition ends.
    pub fn remaining(&self, duration: Duration, delay: Duration) -> Duration {
        let v = self.value(duration, delay);
        let left = if self.shown { 1. - v } else { v };
        let pending_delay = delay.saturating_sub(self.since.elapsed());
        pending_delay + duration.mul_f32(left)
    }

    /// Requests the next frame for the current view while the transition is running.
    pub fn tick(&self, duration: Duration, delay: Duration, window: &Window) {
        if !self.settled(duration, delay) {
            window.request_animation_frame();
        }
    }
}

/// An element-local [`Presence`] that follows `shown`, for components whose open state
/// lives elsewhere: render the panel while `shown || !presence.settled(..)`.
pub fn track(id: impl Into<ElementId>, shown: bool, duration: Duration, window: &mut Window, cx: &mut App) -> Presence {
    // Mounting doesn't animate: the transition starts from the first value seen.
    let state = window.use_keyed_state(id.into(), cx, move |_, _| if shown { Presence::shown() } else { Presence::hidden() });
    state.update(cx, |presence, _| presence.set(shown, duration, Duration::ZERO));
    *state.read(cx)
}

/// `Collapsible.vue`: the content's height runs between 0 and its natural height over
/// `duration` (`grid-template-rows` 0fr ↔ 1fr, `ease-in-out`), clipped while it moves.
pub fn collapsible(
    id: impl Into<ElementId>,
    open: bool,
    duration: Duration,
    content: impl IntoElement,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let id: ElementId = id.into();
    let presence = {
        let state = window.use_keyed_state((id.clone(), "collapse"), cx, move |_, _| {
            if open { Presence::shown() } else { Presence::hidden() }
        });
        state.update(cx, |p, _| p.set(open, duration, Duration::ZERO));
        *state.read(cx)
    };
    let settled = presence.settled(duration, Duration::ZERO);
    if settled && !open {
        return div().into_any_element();
    }
    presence.tick(duration, Duration::ZERO, window);
    // Measured while open too, so a collapse starts from the right height.
    let measured = window.use_keyed_state((id, "collapse-height"), cx, |_, _| None::<Pixels>);
    let height = *measured.read(cx);
    let factor = presence.eased(duration, Duration::ZERO, ease_in_out);
    let content = div()
        .flex_none()
        .relative()
        .child(content)
        .child(
            gpui::canvas(
                move |bounds, _, cx| {
                    measured.update(cx, |h, cx| {
                        if *h != Some(bounds.size.height) {
                            *h = Some(bounds.size.height);
                            cx.notify();
                        }
                    })
                },
                |_, _, _, _| {},
            )
            .absolute()
            .size_full(),
        );
    if settled {
        return content.into_any_element();
    }
    div()
        .flex()
        .flex_col()
        .overflow_hidden()
        .h(height.map_or(Pixels::ZERO, |h| h * factor))
        .child(content)
        .into_any_element()
}

#[derive(Clone, Copy)]
struct Tween {
    from: f32,
    to: f32,
    since: Instant,
}

/// A CSS transition on a number: when `target` changes, the returned value moves to it from
/// wherever it was over `duration`. Requests frames only while it moves.
pub fn follow(id: impl Into<ElementId>, target: f32, duration: Duration, ease: fn(f32) -> f32, window: &mut Window, cx: &mut App) -> f32 {
    let state = window.use_keyed_state(id.into(), cx, move |_, _| Tween { from: target, to: target, since: Instant::now() });
    let progress = |tw: &Tween| {
        if reduce_motion() || duration.is_zero() { 1. } else { (tw.since.elapsed().as_secs_f32() / duration.as_secs_f32()).min(1.) }
    };
    let value = |tw: &Tween| lerp(tw.from, tw.to, ease(progress(tw)));
    state.update(cx, |tw, _| {
        if tw.to != target {
            *tw = Tween { from: value(tw), to: target, since: Instant::now() };
        }
    });
    let tw = *state.read(cx);
    if progress(&tw) < 1. {
        window.request_animation_frame();
    }
    value(&tw)
}

/// Tailwind's `ease-out` (`cubic-bezier(0, 0, 0.2, 1)`).
pub fn tw_ease_out(t: f32) -> f32 {
    cubic_bezier(0., 0., 0.2, 1.)(t)
}

/// An element's `:hover` and `:active` states as CSS transitions.
#[derive(Clone, Copy)]
pub struct Interaction {
    pub hover: Presence,
    pub press: Presence,
}

/// The eased hover and press amounts of one element, see [`interact`].
pub struct Interact {
    state: gpui::Entity<Interaction>,
    duration: Duration,
    pub hover: f32,
    pub press: f32,
}

/// Element-local hover and press transitions over `duration`: attach the listeners with
/// [`Interact::listen`], then style the element from `hover` and `press` (0 at rest, 1 fully
/// hovered or pressed). Frames are only requested while one of them moves.
pub fn interact(id: impl Into<ElementId>, duration: Duration, ease: fn(f32) -> f32, window: &mut Window, cx: &mut App) -> Interact {
    let state = window.use_keyed_state(id.into(), cx, |_, _| Interaction { hover: Presence::hidden(), press: Presence::hidden() });
    let Interaction { hover, press } = *state.read(cx);
    hover.tick(duration, Duration::ZERO, window);
    press.tick(duration, Duration::ZERO, window);
    Interact {
        state,
        duration,
        hover: hover.eased(duration, Duration::ZERO, ease),
        press: press.eased(duration, Duration::ZERO, ease),
    }
}

impl Interact {
    /// Follows the pointer: hover while over `el`, press from a left button down on it until
    /// that button is released anywhere (like `:active`).
    pub fn listen(&self, el: gpui::Stateful<gpui::Div>) -> gpui::Stateful<gpui::Div> {
        use gpui::{InteractiveElement as _, MouseButton, StatefulInteractiveElement as _};
        let duration = self.duration;
        let set = move |state: &gpui::Entity<Interaction>, cx: &mut App, f: &dyn Fn(&mut Interaction)| {
            state.update(cx, |s, cx| {
                let before = (s.hover.is_shown(), s.press.is_shown());
                f(s);
                if before != (s.hover.is_shown(), s.press.is_shown()) {
                    cx.notify();
                }
            })
        };
        let (hover, down, up, up_out) = (self.state.clone(), self.state.clone(), self.state.clone(), self.state.clone());
        el.on_hover(move |hovered, _, cx| {
            let hovered = *hovered;
            set(&hover, cx, &|s| s.hover.set(hovered, duration, Duration::ZERO))
        })
        .on_mouse_down(MouseButton::Left, move |_, _, cx| set(&down, cx, &|s| s.press.set(true, duration, Duration::ZERO)))
        .on_mouse_up(MouseButton::Left, move |_, _, cx| set(&up, cx, &|s| s.press.set(false, duration, Duration::ZERO)))
        .on_mouse_up_out(MouseButton::Left, move |_, _, cx| set(&up_out, cx, &|s| s.press.set(false, duration, Duration::ZERO)))
    }
}

/// Emulates `scale` around the centre of a panel: `chrome` (a childless box carrying the
/// background, border, radius and shadow) is drawn at `scale` of the content's size around its
/// centre, and `content` keeps its size, clipped to that box. GPUI can't scale text, so this
/// stands in for the original's `scale` transitions.
pub fn scaled_box(chrome: gpui::Div, content: impl IntoElement, scale: f32) -> gpui::Div {
    let inset = gpui::relative((1. - scale.clamp(0., 1.)) / 2.);
    div()
        .relative()
        .child(chrome.absolute().top(inset).bottom(inset).left(inset).right(inset))
        .child(Scaled { child: content.into_any_element(), scale: (scale, scale), origin: Origin::Relative(0.5, 0.5), shift: false })
}

thread_local! {
    static SCOPE_SCALE: std::cell::Cell<f32> = const { std::cell::Cell::new(1.) };
}

/// The scale set by an enclosing [`scale_scope`], for chrome like `ModalFrame` that draws
/// itself through [`scaled_box`] but is built by code that doesn't know the transition.
pub fn scope_scale() -> f32 {
    SCOPE_SCALE.get()
}

/// Renders `child` with [`scope_scale`] returning `scale`.
pub fn scale_scope(scale: f32, child: impl IntoElement) -> impl IntoElement {
    ScaleScope { scale, child: child.into_any_element() }
}

struct ScaleScope {
    scale: f32,
    child: AnyElement,
}

impl Element for ScaleScope {
    type RequestLayoutState = ();
    type PrepaintState = ();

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
        // Views and components render while their parent lays out, so this covers them.
        let outer = SCOPE_SCALE.replace(self.scale);
        let layout = self.child.request_layout(window, cx);
        SCOPE_SCALE.set(outer);
        (layout, ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
    }
}

thread_local! {
    static REDUCE_MOTION: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Mirrors `App::reduce_motion` for code that has no `App` at hand; refreshed by [`sync`].
pub fn reduce_motion() -> bool {
    REDUCE_MOTION.get()
}

pub fn sync(cx: &App) {
    REDUCE_MOTION.set(cx.reduce_motion());
}

/// Mixes two colors in sRGB, the way CSS transitions colors.
pub fn mix(from: gpui::Hsla, to: gpui::Hsla, t: f32) -> gpui::Hsla {
    let (a, b) = (gpui::Rgba::from(from), gpui::Rgba::from(to));
    gpui::Rgba { r: lerp(a.r, b.r, t), g: lerp(a.g, b.g, t), b: lerp(a.b, b.b, t), a: lerp(a.a, b.a, t) }.into()
}

/// Linear interpolation.
pub fn lerp(from: f32, to: f32, t: f32) -> f32 {
    from + (to - from) * t
}

/// The `floating-expand` transition: `opacity` and `scale: sx sy` around `origin` (window
/// coordinates). `eased` is the eased progress, see [`floating_expand_progress`].
pub fn expand(child: impl IntoElement, eased: f32, origin: impl Into<Origin>, horizontal: bool) -> impl IntoElement {
    let origin = origin.into();
    let (sx, sy) = if horizontal { (0.3, 0.8) } else { (0.9, 0.3) };
    div()
        .opacity(eased)
        .child(Scaled { child: child.into_any_element(), scale: (lerp(sx, 1., eased), lerp(sy, 1., eased)), origin, shift: true })
}

/// A list item of a Vue `<TransitionGroup>`: when its laid-out position changes it glides from
/// the old one over `duration` (the `-move` class, FLIP), and `shift` adds a `translate` in
/// fractions of its own size for its enter or leave transition.
pub fn glide(id: impl Into<ElementId>, child: impl IntoElement, duration: Duration, ease: fn(f32) -> f32, shift: (f32, f32)) -> Glide {
    Glide { id: id.into(), child: child.into_any_element(), duration, ease, shift }
}

pub struct Glide {
    id: ElementId,
    child: AnyElement,
    duration: Duration,
    ease: fn(f32) -> f32,
    shift: (f32, f32),
}

#[derive(Default)]
struct GlideState {
    origin: Option<Point<Pixels>>,
    /// The offset the current move started from, and when.
    from: Point<Pixels>,
    since: Option<Instant>,
}

impl Element for Glide {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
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
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let (duration, ease) = (self.duration, self.ease);
        let offset = window.with_element_state::<GlideState, _>(id.expect("glide has an id"), |state, window| {
            let mut state = state.unwrap_or_default();
            let progress = |since: Option<Instant>| match since {
                Some(at) if !reduce_motion() => (at.elapsed().as_secs_f32() / duration.as_secs_f32()).min(1.),
                _ => 1.,
            };
            let current = |state: &GlideState| {
                let left = 1. - ease(progress(state.since));
                point(state.from.x * left, state.from.y * left)
            };
            if let Some(old) = state.origin
                && old != bounds.origin
            {
                let now = current(&state);
                state.from = point(now.x + old.x - bounds.origin.x, now.y + old.y - bounds.origin.y);
                state.since = Some(Instant::now());
            }
            state.origin = Some(bounds.origin);
            let offset = current(&state);
            if progress(state.since) < 1. {
                window.request_animation_frame();
            }
            (offset, state)
        });
        let shift = point(bounds.size.width * self.shift.0, bounds.size.height * self.shift.1);
        window.with_element_offset(offset + shift, |window| self.child.prepaint(window, cx));
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
    }
}

/// `floating-expand`: 125ms `--ease-out-expo` both ways.
pub const EXPAND: Duration = Duration::from_millis(125);

/// How long after the click the original's menus first paint, beyond our own first frame:
/// the panel mounts hidden, is positioned after `nextTick` and only then starts its enter
/// transition, which measures two frames later than ours.
pub const EXPAND_OPEN_DELAY: Duration = Duration::from_millis(32);

/// The eased `floating-expand` progress of `presence`, requesting frames while it runs.
pub fn floating_expand_progress(presence: &Presence, window: &Window) -> f32 {
    let delay = if presence.is_shown() { EXPAND_OPEN_DELAY } else { Duration::ZERO };
    presence.tick(EXPAND, delay, window);
    presence.eased(EXPAND, delay, ease_out_expo)
}

/// A `transform-origin`.
#[derive(Clone, Copy)]
pub enum Origin {
    /// A point in window coordinates, like the original's pixel origins.
    At(Point<Pixels>),
    /// Fractions of the element's own size: `top center` is `(0.5, 0.)`.
    Relative(f32, f32),
}

impl From<Point<Pixels>> for Origin {
    fn from(point: Point<Pixels>) -> Self {
        Origin::At(point)
    }
}

/// Emulates `scale` around `origin`: clips the child to its scaled rectangle and moves it so
/// its edge nearest the origin follows the scaled edge (or stays put without `shift`).
struct Scaled {
    child: AnyElement,
    scale: (f32, f32),
    origin: Origin,
    shift: bool,
}

impl Scaled {
    fn geometry(&self, bounds: Bounds<Pixels>) -> (Bounds<Pixels>, Point<Pixels>) {
        let (sx, sy) = self.scale;
        if sx >= 0.999 && sy >= 0.999 {
            return (bounds, point(Pixels::ZERO, Pixels::ZERO));
        }
        let o = match self.origin {
            Origin::At(point) => point,
            Origin::Relative(x, y) => point(bounds.left() + bounds.size.width * x, bounds.top() + bounds.size.height * y),
        };
        let left = o.x + (bounds.left() - o.x) * sx;
        let right = o.x + (bounds.right() - o.x) * sx;
        let top = o.y + (bounds.top() - o.y) * sy;
        let bottom = o.y + (bounds.bottom() - o.y) * sy;
        let scaled = Bounds::from_corners(point(left, top), point(right, bottom));
        if !self.shift {
            return (scaled, point(Pixels::ZERO, Pixels::ZERO));
        }
        let near_left = (o.x - bounds.left()).abs() <= (o.x - bounds.right()).abs();
        let near_top = (o.y - bounds.top()).abs() <= (o.y - bounds.bottom()).abs();
        let dx = if near_left { left - bounds.left() } else { right - bounds.right() };
        let dy = if near_top { top - bounds.top() } else { bottom - bounds.bottom() };
        (scaled, point(dx, dy))
    }
}

impl Element for Scaled {
    type RequestLayoutState = ();
    type PrepaintState = Option<Bounds<Pixels>>;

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
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Bounds<Pixels>> {
        let (mask, offset) = self.geometry(bounds);
        if mask == bounds {
            self.child.prepaint(window, cx);
            return None;
        }
        window.with_content_mask(Some(ContentMask { bounds: mask }), |window| {
            window.with_element_offset(offset, |window| self.child.prepaint(window, cx))
        });
        Some(mask)
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _: &mut (),
        mask: &mut Option<Bounds<Pixels>>,
        window: &mut Window,
        cx: &mut App,
    ) {
        match mask {
            Some(mask) => window.with_content_mask(Some(ContentMask { bounds: *mask }), |window| {
                self.child.paint(window, cx)
            }),
            None => self.child.paint(window, cx),
        }
    }
}
