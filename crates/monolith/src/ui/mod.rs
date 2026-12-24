//! Components mirroring `@modrinth/ui`.

mod admonition;
mod avatar;
mod big_option;
mod button;
mod combobox;
mod controls;
mod dropdown;
mod error_modal;
mod input;
mod loading_bar;
mod menu;
mod markdown;
mod modal;
mod pagination;
mod popper;
mod segmented;
mod slider;
mod stacked_admonitions;
mod tabbed_modal;
mod tabs;
mod tags;
mod text_area;
mod toast;
mod tooltip;

pub use admonition::*;
pub use avatar::*;
pub use big_option::*;
pub use button::*;
pub use combobox::*;
pub use controls::*;
pub use dropdown::*;
pub use error_modal::*;
pub use input::*;
pub use loading_bar::*;
pub use menu::*;
pub use markdown::*;
pub use modal::*;
pub use pagination::*;
pub use popper::Popper;
pub use segmented::*;
pub use slider::*;
pub use stacked_admonitions::StackedAdmonitions;
pub use tabbed_modal::*;
pub use tabs::*;
pub use tags::*;
pub use text_area::{TextArea, TextAreaEvent};
pub use toast::*;
pub use tooltip::*;

use std::time::Duration;

use gpui::{
    Animation, AnimationExt as _, App, Div, FontWeight, Hsla, IntoElement, ParentElement as _,
    Pixels, Styled, Svg, Transformation, div, percentage, px, svg,
};

use gpui::prelude::FluentBuilder as _;

use crate::theme::ActiveTheme as _;

thread_local! {
    static PLATFORM: std::cell::RefCell<Option<std::rc::Rc<dyn gpui::Platform>>> = const { std::cell::RefCell::new(None) };
}

/// Keeps the platform so [`hide_cursor`] can reach it; called once from `main`.
pub fn set_platform(platform: std::rc::Rc<dyn gpui::Platform>) {
    PLATFORM.with(|cell| *cell.borrow_mut() = Some(platform));
}

/// Hides the system cursor until the pointer moves again, like CSS `cursor: none` when
/// called on every pointer move over an element.
pub fn hide_cursor() {
    PLATFORM.with(|cell| {
        if let Some(platform) = cell.borrow().as_ref() {
            platform.hide_cursor_until_mouse_moves();
        }
    });
}

pub fn init(cx: &mut App) {
    input::init(cx);
    text_area::init(cx);
    modal::init(cx);
    toast::init(cx);
    loading_bar::init(cx);
    combobox::init(cx);
}

/// The hover or selected background of row `index` in a rounded list that scrolls (dropdowns,
/// comboboxes). GPUI clips to rectangles only, so the row (which must be `relative` and
/// `overflow_hidden`) clips a rounded rectangle the size of the visible list instead: wherever the
/// row passes under a corner, its background takes that corner's curve, like the browser's rounded
/// clip. Before the list's first layout it falls back to rounding the first and last rows.
pub fn list_row_bg(scroll: &gpui::ScrollHandle, index: usize, count: usize, top: Pixels, bottom: Pixels) -> Div {
    let viewport = scroll.bounds();
    match scroll.bounds_for_item(index) {
        Some(item) if viewport.size.height > px(0.) => div()
            .absolute()
            .left_0()
            .right_0()
            .top(viewport.top() - (item.top() + scroll.offset().y))
            .h(viewport.size.height)
            .rounded_t(top)
            .rounded_b(bottom),
        _ => div()
            .absolute()
            .inset_0()
            .when(index == 0, |el| el.rounded_t(top))
            .when(index + 1 == count, |el| el.rounded_b(bottom)),
    }
}

/// GPUI clips `overflow_hidden` children to a rectangle, never to rounded corners. Add this as the
/// last child of a rounded `overflow_hidden` container whose content scrolls under its corners: it
/// repaints what lies outside the curve (the solid `backdrop` behind the container, then the
/// container's own `border`), so the content looks clipped like in CSS. `radius` is the container's
/// outer radius per corner.
pub fn corner_mask(radius: gpui::Corners<Pixels>, border: Option<(Pixels, Hsla)>, backdrop: Hsla) -> impl IntoElement {
    let b = border.map_or(px(0.), |(width, _)| width);
    // A ring this wide around the container covers everything outside each corner's curve.
    let ring = radius.top_left.max(radius.top_right).max(radius.bottom_right).max(radius.bottom_left);
    let outer = |r: Pixels| if r > px(0.) { r + ring } else { px(0.) };
    div()
        .absolute()
        .inset_0()
        .child(
            div()
                .absolute()
                .top(-(b + ring))
                .left(-(b + ring))
                .right(-(b + ring))
                .bottom(-(b + ring))
                .rounded_tl(outer(radius.top_left))
                .rounded_tr(outer(radius.top_right))
                .rounded_br(outer(radius.bottom_right))
                .rounded_bl(outer(radius.bottom_left))
                .border(ring)
                .border_color(backdrop),
        )
        .when_some(border, |el, (width, color)| {
            el.child(
                div()
                    .absolute()
                    .top(-width)
                    .left(-width)
                    .right(-width)
                    .bottom(-width)
                    .rounded_tl(radius.top_left)
                    .rounded_tr(radius.top_right)
                    .rounded_br(radius.bottom_right)
                    .rounded_bl(radius.bottom_left)
                    .border(width)
                    .border_color(color),
            )
        })
}

/// An icon from `assets/icons`, named like Modrinth's (`play`, `chevron-left`, …).
pub fn icon(name: &str) -> Svg {
    svg().path(format!("icons/{name}.svg")).flex_none()
}

pub fn icon_sized(name: &str, size: Pixels, color: Hsla) -> Svg {
    icon(name).size(size).text_color(color)
}

/// A spinning `spinner` icon, like `<SpinnerIcon class="animate-spin">`.
pub fn spinner(id: impl Into<gpui::ElementId>, size: Pixels, color: Hsla) -> impl IntoElement {
    icon_sized("spinner", size, color).with_animation(
        id,
        Animation::new(Duration::from_secs(1)).repeat(),
        |svg, delta| svg.with_transformation(Transformation::rotate(percentage(delta))),
    )
}

pub fn h_flex() -> Div {
    div().flex().flex_row().items_center()
}

pub fn v_flex() -> Div {
    div().flex().flex_col()
}

/// `text-2xl font-semibold text-contrast`, the section heading used across pages.
pub fn heading(text: impl Into<gpui::SharedString>, cx: &App) -> Div {
    div()
        .text_size(px(24.))
        .line_height(px(32.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(cx.theme().contrast)
        .child(text.into())
}

/// A 1px horizontal rule in `surface-5`.
pub fn divider(cx: &App) -> Div {
    div().h(px(1.)).w_full().bg(cx.theme().surface_5)
}

/// The Tailwind `text-*` sizes with their default line heights.
pub trait TextSize: Styled + Sized {
    fn text_xs_tw(self) -> Self {
        self.text_size(px(12.)).line_height(px(16.))
    }
    fn text_sm_tw(self) -> Self {
        self.text_size(px(14.)).line_height(px(20.))
    }
    fn text_base_tw(self) -> Self {
        self.text_size(px(16.)).line_height(px(24.))
    }
    fn text_lg_tw(self) -> Self {
        self.text_size(px(18.)).line_height(px(28.))
    }
    fn text_xl_tw(self) -> Self {
        self.text_size(px(20.)).line_height(px(28.))
    }
    fn text_2xl_tw(self) -> Self {
        self.text_size(px(24.)).line_height(px(32.))
    }
}

impl<T: Styled> TextSize for T {}

/// Formats seconds as the app's playtime strings ("3 hours", "12 minutes").
pub fn format_playtime(seconds: u64) -> String {
    let hours = seconds / 3600;
    let minutes = (seconds % 3600) / 60;
    if hours > 0 {
        format!("{hours} hour{}", if hours == 1 { "" } else { "s" })
    } else if minutes > 0 {
        format!("{minutes} minute{}", if minutes == 1 { "" } else { "s" })
    } else {
        "Less than a minute".into()
    }
}

/// Formats a past time relative to now ("2 hours ago", "yesterday").
pub fn time_ago(time: chrono::DateTime<chrono::Utc>) -> String {
    let secs = (chrono::Utc::now() - time).num_seconds().max(0);
    let (value, unit) = match secs {
        0..60 => return "just now".into(),
        60..3600 => (secs / 60, "minute"),
        3600..86400 => (secs / 3600, "hour"),
        86400..172800 => return "yesterday".into(),
        172800..2_592_000 => (secs / 86400, "day"),
        2_592_000..31_536_000 => (secs / 2_592_000, "month"),
        _ => (secs / 31_536_000, "year"),
    };
    format!("{value} {unit}{} ago", if value == 1 { "" } else { "s" })
}

/// Formats a count like Modrinth's compact numbers ("1.2M", "34.5k").
pub fn format_number(n: u64) -> String {
    match n {
        0..1_000 => n.to_string(),
        1_000..1_000_000 => trim_decimal(n as f64 / 1_000., "k"),
        1_000_000..1_000_000_000 => trim_decimal(n as f64 / 1_000_000., "M"),
        _ => trim_decimal(n as f64 / 1_000_000_000., "B"),
    }
}

fn trim_decimal(value: f64, suffix: &str) -> String {
    let s = format!("{value:.1}");
    format!("{}{suffix}", s.trim_end_matches(".0"))
}

/// Capitalizes loader names the way the app shows them ("NeoForge", "Fabric").
pub fn loader_label(loader: &str) -> String {
    match loader.to_ascii_lowercase().as_str() {
        "neoforge" => "NeoForge".into(),
        "liteloader" => "LiteLoader".into(),
        "bungeecord" => "BungeeCord".into(),
        "modloader" => "ModLoader".into(),
        "vanilla" => "Vanilla".into(),
        other => {
            let mut chars = other.chars();
            chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
        }
    }
}
