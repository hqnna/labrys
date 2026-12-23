//! `NavTabs` (pill tabs used on project and instance pages) and `ToolbarTabs`.

use gpui::{
    App, ClickEvent, ElementId, FontWeight, InteractiveElement, IntoElement, ParentElement,
    RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window, div,
    prelude::FluentBuilder as _, px,
};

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

impl RenderOnce for Tabs {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.theme().clone();
        let toolbar = self.style == TabsStyle::Toolbar;
        // color-mix(in srgb, brand 30%, surface-3)
        let indicator: gpui::Hsla = {
            let b: gpui::Rgba = t.brand.into();
            let s: gpui::Rgba = t.surface_3.into();
            gpui::Rgba { r: b.r * 0.3 + s.r * 0.7, g: b.g * 0.3 + s.g * 0.7, b: b.b * 0.3 + s.b * 0.7, a: 1. }.into()
        };
        let container = div()
            .id(self.id)
            .flex()
            .items_center()
            .flex_none()
            .when(self.full_width, |el| el.w_full())
            .map(|el| {
                if toolbar {
                    el.gap(px(4.)).p(px(3.)).rounded(px(14.)).border_1().border_color(t.surface_5)
                } else {
                    el.gap(px(8.)).p(px(3.)).rounded_full().bg(t.surface_3)
                }
            });
        container.children(self.tabs.into_iter().enumerate().map(|(i, (label, icon))| {
            let parent = self.subpage && i == self.selected;
            let active = i == self.selected && !self.subpage;
            let on_select = self.on_select.clone();
            let text = if active { t.brand } else if toolbar { t.base } else { t.contrast };
            let icon_color = if active { t.brand } else { t.secondary };
            div()
                .id(("tab", i))
                .flex()
                .items_center()
                .gap(px(8.))
                .text_size(px(16.))
                .line_height(px(20.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(text)
                .cursor_pointer()
                .whitespace_nowrap()
                .when(self.full_width, |el| el.flex_1().justify_center())
                .map(|el| {
                    if toolbar {
                        el.h(px(34.)).px(px(12.)).rounded(px(10.)).when(active, |el| el.bg(indicator))
                    } else {
                        el.px(px(16.)).py(px(10.)).rounded_full().when(active, |el| el.bg(t.button_bg_selected))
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
