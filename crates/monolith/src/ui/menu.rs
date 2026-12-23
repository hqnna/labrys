//! Popover and context menus, ported from `ButtonMenuPanel` / `ButtonMenuItem`.

use std::rc::Rc;

use gpui::{
    App, AppContext as _, Context, Anchor, FontWeight, Hsla, InteractiveElement, IntoElement,
    MouseButton, ParentElement, Pixels, Point, Render, SharedString, StatefulInteractiveElement,
    Styled, Window, anchored, deferred, div, prelude::FluentBuilder as _, px,
};

use super::{close_menu, icon_sized, overlay};
use crate::theme::ActiveTheme as _;

type Action = Rc<dyn Fn(&mut Window, &mut App)>;

/// A small red icon button at the end of an item, such as "Remove account".
pub struct Trailing {
    icon: SharedString,
    label: SharedString,
    action: Action,
}

pub enum MenuItem {
    Item {
        label: SharedString,
        icon: Option<SharedString>,
        tone: Option<fn(&crate::theme::Theme) -> Hsla>,
        checked: Option<bool>,
        disabled: bool,
        avatar: Option<super::AvatarSource>,
        trailing: Option<Trailing>,
        action: Action,
    },
    Divider,
    Heading(SharedString),
}

impl MenuItem {
    pub fn new(label: impl Into<SharedString>, action: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        Self::Item {
            label: label.into(),
            icon: None,
            tone: None,
            checked: None,
            disabled: false,
            avatar: None,
            trailing: None,
            action: Rc::new(action),
        }
    }

    pub fn icon(mut self, name: &str) -> Self {
        if let Self::Item { icon, .. } = &mut self {
            *icon = Some(name.to_string().into());
        }
        self
    }

    /// Colors the label and icon, e.g. red for destructive items.
    pub fn tone(mut self, f: fn(&crate::theme::Theme) -> Hsla) -> Self {
        if let Self::Item { tone, .. } = &mut self {
            *tone = Some(f);
        }
        self
    }

    pub fn checked(mut self, value: bool) -> Self {
        if let Self::Item { checked, .. } = &mut self {
            *checked = Some(value);
        }
        self
    }

    /// Shows a 24px image before the label, such as an account avatar.
    pub fn avatar(mut self, source: super::AvatarSource) -> Self {
        if let Self::Item { avatar, .. } = &mut self {
            *avatar = Some(source);
        }
        self
    }

    pub fn trailing(
        mut self,
        icon: &str,
        label: impl Into<SharedString>,
        action: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        if let Self::Item { trailing, .. } = &mut self {
            *trailing = Some(Trailing { icon: icon.to_string().into(), label: label.into(), action: Rc::new(action) });
        }
        self
    }

    pub fn disabled(mut self, value: bool) -> Self {
        if let Self::Item { disabled, .. } = &mut self {
            *disabled = value;
        }
        self
    }
}

pub struct Menu {
    items: Vec<MenuItem>,
    position: Point<Pixels>,
    anchor: Anchor,
    min_width: Pixels,
}

/// Opens a menu with its `anchor` corner at `position` (window coordinates).
pub fn open_menu(position: Point<Pixels>, anchor: Anchor, items: Vec<MenuItem>, cx: &mut App) {
    open_menu_sized(position, anchor, items, px(200.), cx);
}

/// Like [`open_menu`], at least `min_width` wide, e.g. to match its trigger.
pub fn open_menu_sized(position: Point<Pixels>, anchor: Anchor, items: Vec<MenuItem>, min_width: Pixels, cx: &mut App) {
    let menu = cx.new(|_| Menu { items, position, anchor, min_width });
    overlay(cx).update(cx, |layer, cx| {
        layer.menu = Some(menu);
        cx.notify();
    });
}

impl Render for Menu {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let items = self.items.iter().enumerate().map(|(i, item)| match item {
            MenuItem::Divider => div().my(px(4.)).h(px(1.)).bg(t.surface_5).into_any_element(),
            MenuItem::Heading(text) => div()
                .px(px(12.))
                .pt(px(8.))
                .pb(px(4.))
                .text_size(px(12.))
                .font_weight(FontWeight::BOLD)
                .text_color(t.secondary)
                .child(text.to_uppercase())
                .into_any_element(),
            MenuItem::Item { label, icon, tone, checked, disabled, avatar, trailing, action } => {
                let color = tone.map(|f| f(&t));
                let text = color.unwrap_or(if checked == &Some(false) { t.base } else { t.contrast });
                let icon_color = color.unwrap_or(t.base);
                let action = action.clone();
                let disabled = *disabled;
                div()
                    .id(("menu-item", i))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .min_h(px(40.))
                    .px(px(12.))
                    .py(px(8.))
                    .rounded(px(10.))
                    .text_size(px(16.))
                    .line_height(px(20.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(text)
                    .whitespace_nowrap()
                    .when(disabled, |el| el.opacity(0.5))
                    .when(!disabled, |el| {
                        el.cursor_pointer().hover(|s| s.bg(t.surface_4)).on_click(move |_, window, cx| {
                            close_menu(cx);
                            action(window, cx);
                        })
                    })
                    .when_some(icon.clone(), |el, name| el.child(icon_sized(&name, px(20.), icon_color)))
                    .when_some(avatar.clone(), |el, source| {
                        el.child(super::Avatar::new(source, px(24.)).radius(px(6.)))
                    })
                    .child(div().flex_1().min_w_0().truncate().child(label.clone()))
                    .when(checked == &Some(true), |el| {
                        el.child(div().pl(px(8.)).child(icon_sized("check", px(20.), t.brand)))
                    })
                    .when_some(trailing.as_ref(), |el, trailing| {
                        let action = trailing.action.clone();
                        el.child(
                            div()
                                .id(("menu-item-trailing", i))
                                .flex()
                                .items_center()
                                .justify_center()
                                .size(px(28.))
                                .rounded(px(8.))
                                .cursor_pointer()
                                .hover(|s| s.bg(t.surface_5))
                                .tooltip(super::Tooltip::text(trailing.label.clone()))
                                .on_click(move |_, window, cx| {
                                    cx.stop_propagation();
                                    close_menu(cx);
                                    action(window, cx);
                                })
                                .child(icon_sized(&trailing.icon, px(18.), t.red)),
                        )
                    })
                    .into_any_element()
            }
        });
        deferred(
            anchored().position(self.position).anchor(self.anchor).snap_to_window_with_margin(px(8.)).child(
                div()
                    .id("menu")
                    .occlude()
                    .on_mouse_down_out(|_, _, cx| close_menu(cx))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .min_w(self.min_width)
                    .flex()
                    .flex_col()
                    .p(px(8.))
                    .rounded(px(14.))
                    .bg(t.surface_3)
                    .shadow(vec![
                        super::ring(t.surface_5, false),
                        gpui::BoxShadow::new(px(0.), px(10.), gpui::hsla(0., 0., 0., 0.1))
                            .blur_radius(px(15.))
                            .spread_radius(px(-3.)),
                    ])
                    .children(items),
            ),
        )
        .with_priority(1)
    }
}
