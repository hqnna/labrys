//! Port of `TabbedModal.vue` (desktop layout): a 250px tab column with uppercase categories
//! and an optional footer, next to a scrolling `surface-2` content pane.

use std::rc::Rc;

use gpui::{
    AnyElement, App, FontWeight, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder as _, px,
};

use super::{ModalFrame, icon_sized};
use crate::theme::{ActiveTheme as _, with_alpha};

#[derive(Clone)]
pub struct ModalTab {
    pub name: SharedString,
    pub icon: SharedString,
    pub category: Option<SharedString>,
    pub badge: Option<SharedString>,
}

impl ModalTab {
    pub fn new(name: impl Into<SharedString>, icon: &str, category: impl Into<SharedString>) -> Self {
        Self { name: name.into(), icon: icon.to_string().into(), category: Some(category.into()), badge: None }
    }

    pub fn badge(mut self, badge: impl Into<SharedString>) -> Self {
        self.badge = Some(badge.into());
        self
    }
}

type Handler = Rc<dyn Fn(usize, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct TabbedModal {
    title: SharedString,
    tabs: Vec<ModalTab>,
    selected: usize,
    on_select: Option<Handler>,
    footer: Option<AnyElement>,
    content: Option<AnyElement>,
    sidebar_header: Option<AnyElement>,
    width: Option<gpui::Pixels>,
    hide_selection: bool,
}

impl TabbedModal {
    pub fn new(title: impl Into<SharedString>, tabs: Vec<ModalTab>, selected: usize) -> Self {
        Self {
            title: title.into(),
            tabs,
            selected,
            on_select: None,
            footer: None,
            content: None,
            sidebar_header: None,
            width: None,
            hide_selection: false,
        }
    }

    /// `#sidebar-header`: content above the tab list (e.g. a search field).
    pub fn sidebar_header(mut self, header: impl IntoElement) -> Self {
        self.sidebar_header = Some(header.into_any_element());
        self
    }

    /// The modal width (`max-width`), 1200px by default.
    pub fn width(mut self, width: gpui::Pixels) -> Self {
        self.width = Some(width);
        self
    }

    /// `hide-tab-selection`: no tab is highlighted.
    pub fn hide_selection(mut self, hide: bool) -> Self {
        self.hide_selection = hide;
        self
    }

    pub fn on_select(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(f));
        self
    }

    pub fn footer(mut self, footer: impl IntoElement) -> Self {
        self.footer = Some(footer.into_any_element());
        self
    }

    pub fn content(mut self, content: impl IntoElement) -> Self {
        self.content = Some(content.into_any_element());
        self
    }
}

impl RenderOnce for TabbedModal {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.theme().clone();
        let selected_bg = with_alpha(t.brand, 0.3);
        let mut rows: Vec<AnyElement> = Vec::new();
        let mut previous_category: Option<SharedString> = None;
        for (i, tab) in self.tabs.iter().enumerate() {
            if tab.category.is_some() && tab.category != previous_category {
                rows.push(
                    div()
                        .flex_none()
                        .when(i > 0, |el| el.mt(px(12.)))
                        .pb(px(6.))
                        .text_size(px(14.))
                        .line_height(px(20.))
                        .font_weight(FontWeight::EXTRA_BOLD)
                        .text_color(t.secondary)
                        .truncate()
                        .child(tab.category.clone().unwrap_or_default().to_uppercase())
                        .into_any_element(),
                );
                previous_category = tab.category.clone();
            }
            let active = i == self.selected && !self.hide_selection;
            let group: SharedString = format!("modal-tab-{i}").into();
            let on_select = self.on_select.clone();
            rows.push(
                div()
                    .id(("modal-tab", i))
                    .group(group.clone())
                    .flex()
                    .flex_none()
                    .min_w_0()
                    .items_center()
                    .gap(px(8.))
                    .px(px(16.))
                    .py(px(10.))
                    .rounded(px(14.))
                    .text_size(px(16.))
                    .line_height(px(20.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .cursor_pointer()
                    .when(active, |el| el.bg(selected_bg).text_color(t.brand))
                    .when(!active, |el| el.text_color(t.base).hover(|s| s.bg(t.surface_4).text_color(t.contrast)))
                    .on_click(move |_, window, cx| {
                        if let Some(f) = &on_select {
                            f(i, window, cx)
                        }
                    })
                    .child(
                        icon_sized(&tab.icon, px(20.), if active { t.brand } else { t.base })
                            .when(!active, |el| el.group_hover(group.clone(), |s| s.text_color(t.contrast))),
                    )
                    .child(div().flex_1().min_w_0().truncate().child(tab.name.clone()))
                    .when_some(tab.badge.clone(), |el, badge| {
                        el.child(
                            div()
                                .flex_none()
                                .rounded_full()
                                .bg(t.brand_highlight)
                                .px(px(6.))
                                .py(px(2.))
                                .text_size(px(12.))
                                .line_height(px(16.))
                                .font_weight(FontWeight::BOLD)
                                .text_color(t.brand)
                                .child(badge),
                        )
                    })
                    .into_any_element(),
            );
        }
        let has_footer = self.footer.is_some();

        let sidebar = div()
            .relative()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(250.))
            .h_full()
            .min_h_0()
            .rounded_bl(px(19.))
            .bg(t.surface_3)
            .border_r_1()
            .border_color(t.surface_5)
            .gap(px(8.))
            .px(px(16.))
            .pt(px(16.))
            .when(has_footer, |el| el.pb(px(8.)))
            .children(self.sidebar_header.map(|header| div().flex_none().child(header)))
            .child(
                // `-mr-3 pr-3`: the list reaches 12px into the sidebar's padding, so its
                // scrollbar sits beside the tabs instead of over them.
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .mr(px(-12.))
                    .child(
                        crate::ui::with_scrollbar(div()
                            .id("tabbed-modal-tabs")
                            .size_full()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .overflow_y_scroll()
                            .pr(px(12.))
                            .pb(px(16.))
                            .children(rows), "tabbed-modal-tabs-scrollbar", None, crate::ui::ScrollbarStyle::Thin, window, cx),
                    )
                    .when(has_footer, |el| {
                        el.child(div().absolute().bottom_0().left(px(-16.)).right(px(-4.)).h(px(1.)).bg(t.surface_5))
                    }),
            )
            .children(self.footer);

        let content = div().relative().flex_1().min_w_0().h_full().rounded_br(px(19.)).bg(t.surface_2).child(
            crate::ui::with_scrollbar(div()
                .id(("tabbed-modal-content", self.selected))
                .absolute()
                .inset_0()
                .overflow_y_scroll()
                .child(div().px(px(24.)).pt(px(24.)).pb(px(24.)).children(self.content)), ("tabbed-modal-content-scrollbar", self.selected), None, crate::ui::ScrollbarStyle::Thin, window, cx),
        );

        ModalFrame::new(self.title)
            .width(self.width.unwrap_or(px(1200.)))
            .height(px(1024.))
            .radius(px(20.))
            .flush()
            .child(div().flex().size_full().min_h_0().child(sidebar).child(content))
    }
}
