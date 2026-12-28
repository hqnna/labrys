//! Thin vertical scrollbars, matching the app's `*::-webkit-scrollbar` styling and the
//! sidebar's OverlayScrollbars handle.

use gpui::prelude::FluentBuilder as _;
use gpui::{
    App, Bounds, Div, DispatchPhase, ElementId, Entity, Hitbox, HitboxBehavior, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement as _, Pixels, ScrollHandle, Stateful,
    StatefulInteractiveElement as _, Styled as _, Window, canvas, fill, point, px, size,
};

use crate::theme::ActiveTheme as _;

/// The width [`ScrollbarStyle::Page`] always takes from a page, for layouts that compute column
/// widths from the window size.
pub const PAGE_GUTTER: Pixels = px(12.);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ScrollbarStyle {
    /// The app's `*::-webkit-scrollbar`: a narrow rounded thumb inset by the 5px transparent
    /// border of a 12px wide bar, which takes its width from the layout while the content overflows.
    Native,
    /// [`Self::Native`] on a page, which scrolls in `.app-viewport` with `scrollbar-gutter: stable`:
    /// the 12px is reserved even when nothing overflows.
    Page,
    /// OverlayScrollbars (`autoHide: 'leave'`): a 6px handle shown while the pointer is over
    /// the area or the handle is dragged.
    Overlay,
    /// The `os-theme-modrinth` handle of dropdown and combobox lists: an 8px bar with no padding
    /// whose 2px border matches the list, so 4px of handle shows. Hidden like [`Self::Overlay`].
    List,
    /// TabbedModal's `.tabbed-modal-scrollbar`: a 4px `surface-5` bar filled by its thumb.
    Thin,
}

impl ScrollbarStyle {
    /// The width a classic (non-overlay) scrollbar takes from the layout while the content
    /// overflows, as `overflow-y: auto` does in the app.
    fn gutter(self) -> Pixels {
        match self {
            Self::Native | Self::Page => PAGE_GUTTER,
            Self::Thin => px(4.),
            Self::Overlay | Self::List => px(0.),
        }
    }
}

struct ScrollState {
    handle: ScrollHandle,
    /// Pointer y and scroll offset y when a thumb drag started.
    drag: Option<(Pixels, Pixels)>,
    hovered: bool,
}

/// Adds a scrollbar to `scroller`, a div that already scrolls vertically. Call it last, after the
/// scroller's children are added. `handle` is the scroller's own handle when it tracks one already;
/// otherwise one is kept for it under `key`.
///
/// The thumb is painted, not laid out: GPUI measures scroll height from every child's bounds, so a
/// thumb element would grow the content it scrolls.
pub fn with_scrollbar(
    scroller: Stateful<Div>,
    key: impl Into<ElementId>,
    handle: Option<&ScrollHandle>,
    style: ScrollbarStyle,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<Div> {
    let own_handle = handle.is_none();
    let initial = handle.cloned();
    let state = window.use_keyed_state(key, cx, |_, _| ScrollState {
        handle: initial.unwrap_or_default(),
        drag: None,
        hovered: false,
    });
    let handle = state.read(cx).handle.clone();
    let scroller = if own_handle { scroller.track_scroll(&handle) } else { scroller };
    // The last layout's overflow decides the gutter. Content that overflows only once narrowed
    // still overflows, so this settles after one frame like a browser's auto scrollbar.
    let overflowed = handle.max_offset().y > px(0.5);
    let stable = style == ScrollbarStyle::Page;
    let scroller = scroller.when((overflowed || stable) && style.gutter() > px(0.), |el| el.scrollbar_width(style.gutter()));
    let color = if style == ScrollbarStyle::Thin { cx.theme().surface_5 } else { cx.theme().scrollbar };

    let prepaint_state = state.clone();
    let paint_state = state.clone();
    let thumb = canvas(
        move |_, window, cx| {
            if !stable && style.gutter() > px(0.) && (prepaint_state.read(cx).handle.max_offset().y > px(0.5)) != overflowed {
                window.refresh();
            }
            thumb_layout(&prepaint_state, style, window, cx)
        },
        move |_, layout, window, _| {
            let Some((bounds, hitbox, max, travel)) = layout else { return };
            window.paint_quad(fill(bounds, color).corner_radii(bounds.size.width / 2.));
            on_thumb_events(paint_state, hitbox, max, travel, window);
        },
    )
    // No insets: an absolute child sits at the content start, so it doesn't change the content size.
    .absolute()
    .size_0();

    scroller
        .when(style.gutter() == px(0.), |el| {
            el.on_hover(move |hovered, window, cx| {
                state.update(cx, |s, _| s.hovered = *hovered);
                window.refresh();
            })
        })
        .child(thumb)
}

/// The thumb's window bounds and hitbox, plus the scroll range and thumb travel, or `None`
/// when nothing overflows or the overlay handle is hidden.
fn thumb_layout(
    state: &Entity<ScrollState>,
    style: ScrollbarStyle,
    window: &mut Window,
    cx: &mut App,
) -> Option<(Bounds<Pixels>, Hitbox, Pixels, Pixels)> {
    let s = state.read(cx);
    let viewport = s.handle.bounds();
    let max = s.handle.max_offset().y;
    let (inset, width, right, min) = match style {
        ScrollbarStyle::Native | ScrollbarStyle::Page => (px(5.), px(3.), px(3.), px(20.)),
        ScrollbarStyle::Overlay => (px(2.), px(6.), px(2.), px(33.)),
        ScrollbarStyle::List => (px(2.), px(4.), px(2.), px(33.)),
        ScrollbarStyle::Thin => (px(0.), px(4.), px(0.), px(20.)),
    };
    let track = viewport.size.height - inset * 2.;
    let shown = style.gutter() > px(0.) || s.hovered || s.drag.is_some();
    if max <= px(0.5) || track <= px(0.) || !shown {
        return None;
    }
    let height = (track * (viewport.size.height / (viewport.size.height + max))).max(min).min(track);
    let travel = (track - height).max(px(1.));
    let progress = (-s.handle.offset().y / max).clamp(0., 1.);
    let bounds = Bounds::new(
        point(viewport.right() - right - width, viewport.top() + inset + travel * progress),
        size(width, height),
    );
    let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
    Some((bounds, hitbox, max, travel))
}

/// Starts a drag on the thumb and follows the pointer anywhere in the window until release.
fn on_thumb_events(state: Entity<ScrollState>, hitbox: Hitbox, max: Pixels, travel: Pixels, window: &mut Window) {
    let down_state = state.clone();
    window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
        if phase == DispatchPhase::Bubble && event.button == MouseButton::Left && hitbox.is_hovered(window) {
            cx.stop_propagation();
            down_state.update(cx, |s, _| s.drag = Some((event.position.y, s.handle.offset().y)));
        }
    });
    let move_state = state.clone();
    window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
        if phase != DispatchPhase::Bubble {
            return;
        }
        let s = move_state.read(cx);
        let Some((start_y, start_offset)) = s.drag else { return };
        let handle = s.handle.clone();
        let y = (start_offset - (event.position.y - start_y) * (max / travel)).clamp(-max, px(0.));
        handle.set_offset(point(handle.offset().x, y));
        window.refresh();
    });
    window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
        if phase == DispatchPhase::Bubble && event.button == MouseButton::Left && state.read(cx).drag.is_some() {
            state.update(cx, |s, _| s.drag = None);
            window.refresh();
        }
    });
}
