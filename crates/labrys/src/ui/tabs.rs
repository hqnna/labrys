//! `NavTabs` (pill tabs used on project and instance pages) and `ToolbarTabs`.

use gpui::{
    App, ClickEvent, ElementId, FontWeight, InteractiveElement, IntoElement, ParentElement,
    RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window, div,
    prelude::FluentBuilder as _, px,
};

use std::time::{Duration, Instant};

use gpui::{Bounds, Pixels, canvas};

use super::icon_sized;
use crate::theme::ActiveTheme as _;

type Handler = std::rc::Rc<dyn Fn(usize, &ClickEvent, &mut Window, &mut App)>;

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum TabsStyle {
    /// `NavTabs.vue`: rounded-full surface-3 track, brand-tinted active pill.
    #[default]
    Nav,
    /// `ToolbarTabs` (TabFrame md): bordered track, mixed brand/surface-3 indicator.
    Toolbar,
}

#[derive(IntoElement)]
pub struct Tabs {
    id: ElementId,
    tabs: Vec<(SharedString, Option<SharedString>)>,
    selected: usize,
    style: TabsStyle,
    on_select: Option<Handler>,
    subpage: bool,
    full_width: bool,
}

impl Tabs {
    pub fn new(id: impl Into<ElementId>, selected: usize) -> Self {
        Self { id: id.into(), tabs: Vec::new(), selected, style: TabsStyle::Nav, on_select: None, subpage: false, full_width: false }
    }

    pub fn tab(mut self, label: impl Into<SharedString>, icon: Option<&str>) -> Self {
        self.tabs.push((label.into(), icon.map(|i| i.to_string().into())));
        self
    }

    /// The selected tab is a parent of the current subpage (`NavTabs` `subpages`): highlighted
    /// without the brand indicator.
    pub fn subpage(mut self, subpage: bool) -> Self {
        self.subpage = subpage;
        self
    }

    /// `full-width`: the track fills its parent and the tabs share it evenly.
    pub fn full_width(mut self, full_width: bool) -> Self {
        self.full_width = full_width;
        self
    }

    pub fn style(mut self, style: TabsStyle) -> Self {
        self.style = style;
        self
    }

    pub fn on_select(mut self, f: impl Fn(usize, &ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(std::rc::Rc::new(f));
        self
    }
}

/// `TabFrame` / `NavTabs`' sliding indicator: each edge runs 200ms `cubic-bezier(.4,0,.2,1)`,
/// the trailing one 100ms after the leading one; tab text colors change 150ms later over 150ms.
const SLIDE: Duration = Duration::from_millis(200);
const STAGGER: Duration = Duration::from_millis(100);
const COLOR: Duration = Duration::from_millis(150);

#[derive(Default)]
struct Slider {
    /// Each tab's bounds and the track's, from the last layout.
    tabs: Vec<Bounds<Pixels>>,
    track: Option<Bounds<Pixels>>,
    selected: Option<usize>,
    previous: Option<usize>,
    /// The edges (track-relative left and right) the current slide started from, when it
    /// started, and whether it moves left.
    from: Option<(Pixels, Pixels)>,
    since: Option<Instant>,
    leftward: bool,
}

impl Slider {
    fn target(&self, index: usize) -> Option<(Pixels, Pixels)> {
        let (tab, track) = (self.tabs.get(index)?, self.track?);
        Some((tab.left() - track.left(), tab.right() - track.left()))
    }

    fn edge_progress(&self, delay: Duration) -> f32 {
        match self.since {
            Some(at) if !super::anim::reduce_motion() => {
                super::anim::tw_ease((at.elapsed().saturating_sub(delay).as_secs_f32() / SLIDE.as_secs_f32()).min(1.))
            }
            _ => 1.,
        }
    }

    /// The indicator's current edges.
    fn edges(&self) -> Option<(Pixels, Pixels)> {
        let (l, r) = self.target(self.selected?)?;
        let Some((fl, fr)) = self.from else { return Some((l, r)) };
        let (dl, dr) = if self.leftward { (Duration::ZERO, STAGGER) } else { (STAGGER, Duration::ZERO) };
        let (pl, pr) = (self.edge_progress(dl), self.edge_progress(dr));
        Some((fl + (l - fl) * pl, fr + (r - fr) * pr))
    }

    /// How far the text colors have moved to the new tab.
    fn color_progress(&self) -> f32 {
        match self.since {
            Some(at) if !super::anim::reduce_motion() => {
                super::anim::tw_ease((at.elapsed().saturating_sub(COLOR).as_secs_f32() / COLOR.as_secs_f32()).min(1.))
            }
            _ => 1.,
        }
    }

    fn running(&self) -> bool {
        self.since.is_some_and(|at| at.elapsed() < SLIDE + STAGGER)
    }
}

impl RenderOnce for Tabs {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.theme().clone();
        let toolbar = self.style == TabsStyle::Toolbar;
        let slider = window.use_keyed_state((self.id.clone(), "slider"), cx, |_, _| Slider::default());
        let selected = (!self.subpage).then_some(self.selected);
        slider.update(cx, |s, _| {
            if s.selected != selected {
                if let (Some(_), Some(_)) = (s.selected, selected) {
                    let from = s.edges();
                    let to = selected.and_then(|i| s.target(i));
                    if let (Some(from), Some(to)) = (from, to) {
                        s.leftward = to.0 < from.0;
                        s.from = Some(from);
                        s.since = Some(Instant::now());
                    }
                } else {
                    s.from = None;
                    s.since = None;
                }
                s.previous = s.selected;
                s.selected = selected;
            }
        });
        let (edges, color_progress, previous, running) = {
            let s = slider.read(cx);
            (s.edges(), s.color_progress(), s.previous.filter(|_| s.since.is_some()), s.running())
        };
        if running {
            window.request_animation_frame();
        }
        // color-mix(in srgb, brand 30%, surface-3)
        let indicator: gpui::Hsla = {
            let b: gpui::Rgba = t.brand.into();
            let s: gpui::Rgba = t.surface_3.into();
            gpui::Rgba { r: b.r * 0.3 + s.r * 0.7, g: b.g * 0.3 + s.g * 0.7, b: b.b * 0.3 + s.b * 0.7, a: 1. }.into()
        };
        let track_slot = slider.clone();
        let border = if toolbar { px(1.) } else { px(0.) };
        let container = div()
            .id(self.id)
            .relative()
            .flex()
            .items_center()
            // TabFrame is `min-w-0 overflow-x-auto`: a narrow toolbar scrolls the tabs instead of
            // pushing its other controls out. NavTabs is `w-fit`.
            .map(|el| if toolbar { el.min_w_0().overflow_x_scroll() } else { el.flex_none() })
            .when(self.full_width, |el| el.w_full())
            .map(|el| {
                if toolbar {
                    el.gap(px(4.)).p(px(3.)).rounded(px(14.)).border_1().border_color(t.surface_5)
                } else {
                    el.gap(px(8.)).p(px(3.)).rounded_full().bg(t.surface_3)
                }
            });
        let indicator_bg = if toolbar { indicator } else { t.button_bg_selected };
        let tab_count = self.tabs.len();
        let container = container
            .child(
                canvas(
                    move |bounds, _, cx| {
                        track_slot.update(cx, |s, _| {
                            s.track = Some(bounds);
                            s.tabs.truncate(tab_count);
                        })
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .when_some(edges, |el, (left, right)| {
                el.child(
                    div()
                        .absolute()
                        .top(px(3.) - border + border)
                        .bottom(px(3.))
                        .left(left - border)
                        .w(right - left)
                        .map(|el| if toolbar { el.rounded(px(10.)) } else { el.rounded_full() })
                        .bg(indicator_bg),
                )
            });
        let inactive_text = if toolbar { t.base } else { t.contrast };
        container.children(self.tabs.into_iter().enumerate().map(|(i, (label, icon))| {
            let parent = self.subpage && i == self.selected;
            let active = i == self.selected && !self.subpage;
            let on_select = self.on_select.clone();
            // The text color follows the indicator a beat later.
            let tint = if active { color_progress } else if previous == Some(i) { 1. - color_progress } else { 0. };
            let text = super::anim::mix(inactive_text, t.brand, tint);
            let icon_color = super::anim::mix(t.secondary, t.brand, tint);
            let tab_slot = slider.clone();
            // Before the tabs have been measured, the active one paints its own indicator.
            let own_indicator = active && edges.is_none();
            div()
                .id(("tab", i))
                .relative()
                .child(
                    canvas(
                        move |bounds, _, cx| {
                            tab_slot.update(cx, |s, _| {
                                if s.tabs.len() <= i {
                                    s.tabs.resize(i + 1, Bounds::default());
                                }
                                s.tabs[i] = bounds;
                            })
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full(),
                )
                .flex()
                .items_center()
                .gap(px(8.))
                .text_size(px(16.))
                .line_height(px(20.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(text)
                .cursor_pointer()
                .flex_none()
                .whitespace_nowrap()
                .when(self.full_width, |el| el.flex_1().justify_center())
                .map(|el| {
                    if toolbar {
                        el.h(px(34.)).px(px(12.)).rounded(px(10.)).when(own_indicator, |el| el.bg(indicator))
                    } else {
                        el.px(px(16.)).py(px(10.)).rounded_full().when(own_indicator, |el| el.bg(t.button_bg_selected))
                    }
                })
                .when(parent, |el| el.bg(t.surface_4))
                .when(!active && !parent, |el| el.hover(|s| s.bg(crate::theme::with_alpha(t.surface_4, 0.5))))
                .when_some(icon, |el, icon| el.child(icon_sized(&icon, px(20.), icon_color)))
                .child(label)
                .on_click(move |event, window, cx| {
                    if let Some(f) = &on_select {
                        f(i, event, window, cx)
                    }
                })
        }))
    }
}
