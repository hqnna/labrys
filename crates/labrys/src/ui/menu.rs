//! Popover and context menus, ported from `TeleportOverflowMenu`, `ButtonMenuPanel`,
//! `ButtonMenuItem` and `ButtonMenuSubmenu`.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    Anchor, App, AppContext as _, Bounds, Context, FontWeight, Hsla, InteractiveElement, IntoElement,
    MouseButton, ParentElement, PathBuilder, Pixels, Point, Render, SharedString, StatefulInteractiveElement,
    Styled, Window, anchored, canvas, deferred, div, point, prelude::FluentBuilder as _, px,
};

use super::{Avatar, AvatarSource, TooltipExt as _, close_menu, icon_sized, overlay};
use crate::theme::{ActiveTheme as _, Theme};

type Action = Rc<dyn Fn(&mut Window, &mut App)>;

/// The panel's inner padding (`menuPanelPadding`).
const PANEL_PADDING: Pixels = px(8.);
/// The gap between a submenu trigger and its panel (`submenuGap`).
const SUBMENU_GAP: Pixels = px(2.);
/// How long a submenu stays open after the pointer leaves it.
const SUBMENU_CLOSE_DELAY: Duration = Duration::from_millis(200);
/// The arrow never sits closer than this to a panel corner (`anchorPadding`).
const ARROW_PADDING: Pixels = px(18.);

/// An icon button at the end of an item, such as the red "Remove account" X.
/// It appears when the row is hovered, in place of the row's check mark.
pub struct Trailing {
    icon: SharedString,
    label: SharedString,
    color: fn(&Theme) -> Hsla,
    action: Action,
}

pub enum MenuItem {
    Item {
        label: SharedString,
        icon: Option<SharedString>,
        tone: Option<fn(&Theme) -> Hsla>,
        checked: Option<bool>,
        disabled: bool,
        avatar: Option<(AvatarSource, Pixels, bool)>,
        badge: Option<(SharedString, SharedString, fn(&Theme) -> Hsla)>,
        trailing: Option<Trailing>,
        action: Action,
    },
    Submenu {
        label: SharedString,
        icon: Option<SharedString>,
        items: Vec<MenuItem>,
    },
    Divider,
    Heading(SharedString),
    /// Custom content, like a `SelectMenu` footer.
    Element(std::rc::Rc<dyn Fn(&Theme) -> gpui::AnyElement>),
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
            badge: None,
            trailing: None,
            action: Rc::new(action),
        }
    }

    pub fn submenu(label: impl Into<SharedString>, items: Vec<MenuItem>) -> Self {
        Self::Submenu { label: label.into(), icon: None, items }
    }

    pub fn icon(mut self, name: &str) -> Self {
        match &mut self {
            Self::Item { icon, .. } | Self::Submenu { icon, .. } => *icon = Some(name.to_string().into()),
            _ => {}
        }
        self
    }

    /// Colors the label and icon, e.g. red for destructive items.
    pub fn tone(mut self, f: fn(&Theme) -> Hsla) -> Self {
        if let Self::Item { tone, .. } = &mut self {
            *tone = Some(f);
        }
        self
    }

    /// Marks the item as one choice of several; the chosen one gets a check.
    pub fn checked(mut self, value: bool) -> Self {
        if let Self::Item { checked, .. } = &mut self {
            *checked = Some(value);
        }
        self
    }

    /// Shows an image before the label, such as an account avatar.
    pub fn avatar(mut self, source: AvatarSource, size: Pixels, circle: bool) -> Self {
        if let Self::Item { avatar, .. } = &mut self {
            *avatar = Some((source, size, circle));
        }
        self
    }

    /// Shows a 16px icon with a tooltip right after the label, such as a role.
    pub fn badge(mut self, icon: &str, tooltip: impl Into<SharedString>, color: fn(&Theme) -> Hsla) -> Self {
        if let Self::Item { badge, .. } = &mut self {
            *badge = Some((icon.to_string().into(), tooltip.into(), color));
        }
        self
    }

    pub fn trailing(
        mut self,
        icon: &str,
        label: impl Into<SharedString>,
        color: fn(&Theme) -> Hsla,
        action: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        if let Self::Item { trailing, .. } = &mut self {
            *trailing = Some(Trailing { icon: icon.to_string().into(), label: label.into(), color, action: Rc::new(action) });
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

/// Where a menu opens relative to the element that opened it, like the
/// original's `placement` and `distance`.
#[derive(Clone, Copy)]
pub enum Placement {
    /// Below the trigger, left edges aligned (`bottom`).
    Bottom { distance: Pixels, match_width: bool },
    /// Right of the trigger, bottom edges aligned (`right-end`).
    RightEnd { distance: Pixels },
    /// Above the trigger, right edges aligned: `bottom-end` flipped up for lack of space below.
    TopEnd { distance: Pixels },
}

enum Position {
    Point { position: Point<Pixels>, anchor: Anchor, min_width: Pixels },
    Anchored { trigger: Bounds<Pixels>, placement: Placement },
}

pub struct Menu {
    items: Vec<MenuItem>,
    position: Position,
    /// The open submenu: its index in `items` and where its trigger row is.
    submenu: Option<(usize, Bounds<Pixels>)>,
    submenu_trigger_hovered: bool,
    submenu_panel_hovered: bool,
    row_bounds: Rc<Vec<Cell<Bounds<Pixels>>>>,
    submenu_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// The open submenu's horizontal `floating-expand`.
    submenu_presence: super::anim::Presence,
}

/// Opens a context menu with its `anchor` corner at `position` (window coordinates).
pub fn open_menu(position: Point<Pixels>, anchor: Anchor, items: Vec<MenuItem>, cx: &mut App) {
    show(items, Position::Point { position, anchor, min_width: px(200.) }, cx);
}

/// Opens a menu attached to `trigger`, with the arrow pointing at it, the way
/// the original's overflow menus open from their button.
pub fn open_menu_at(trigger: Bounds<Pixels>, placement: Placement, items: Vec<MenuItem>, cx: &mut App) {
    show(items, Position::Anchored { trigger, placement }, cx);
}

fn show(items: Vec<MenuItem>, position: Position, cx: &mut App) {
    let row_bounds = Rc::new((0..items.len()).map(|_| Cell::new(Bounds::default())).collect());
    let menu = cx.new(|_| Menu {
        items,
        position,
        submenu: None,
        submenu_trigger_hovered: false,
        submenu_panel_hovered: false,
        row_bounds,
        submenu_bounds: Rc::new(Cell::new(None)),
        submenu_presence: super::anim::Presence::shown(),
    });
    overlay(cx).update(cx, |layer, cx| layer.show_menu(menu, cx));
}

impl Menu {
    fn set_submenu_hover(&mut self, trigger: Option<bool>, panel: Option<bool>, cx: &mut Context<Self>) {
        if let Some(hovered) = trigger {
            self.submenu_trigger_hovered = hovered;
        }
        if let Some(hovered) = panel {
            self.submenu_panel_hovered = hovered;
        }
        if self.submenu_trigger_hovered || self.submenu_panel_hovered {
            return;
        }
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SUBMENU_CLOSE_DELAY).await;
            let _ = this.update(cx, |menu, cx| {
                if !menu.submenu_trigger_hovered && !menu.submenu_panel_hovered {
                    menu.submenu = None;
                    menu.submenu_bounds.set(None);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn open_submenu(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.submenu.map(|(i, _)| i) != Some(index) {
            self.submenu = Some((index, self.row_bounds[index].get()));
            self.submenu_presence = super::anim::Presence::enter();
            self.submenu_panel_hovered = false;
            cx.notify();
        }
    }
}

/// `ButtonMenuPanel`: `rounded-[14px] bg-surface-3 shadow-lg ring-1 ring-surface-5 p-2`.
fn panel(t: &Theme) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .p(PANEL_PADDING)
        .rounded(px(14.))
        .bg(t.surface_3)
        .shadow(vec![
            super::ring(t.surface_5, false),
            gpui::BoxShadow::new(px(0.), px(10.), gpui::hsla(0., 0., 0., 0.1)).blur_radius(px(15.)).spread_radius(px(-3.)),
            gpui::BoxShadow::new(px(0.), px(4.), gpui::hsla(0., 0., 0., 0.1)).blur_radius(px(6.)).spread_radius(px(-4.)),
        ])
}

#[derive(Clone, Copy)]
enum ArrowSide {
    /// On the panel's top edge, this far from its left edge.
    Top(Pixels),
    /// On the panel's left edge, this far from its bottom edge.
    LeftFromBottom(Pixels),
    /// On the panel's bottom edge, this far from its right edge.
    BottomFromRight(Pixels),
}

/// The 10px rotated square the original draws where the panel meets its trigger.
fn arrow(side: ArrowSide, t: &Theme) -> impl IntoElement {
    let (fill, stroke) = (t.surface_3, t.surface_5);
    let half = px(10. * std::f32::consts::FRAC_1_SQRT_2);
    let el = canvas(|_, _, _| {}, move |bounds, _, window, _| {
        let c = bounds.center();
        let (a, apex, b) = match side {
            ArrowSide::Top(_) => (point(c.x - half, c.y), point(c.x, c.y - half), point(c.x + half, c.y)),
            ArrowSide::LeftFromBottom(_) => (point(c.x, c.y - half), point(c.x - half, c.y), point(c.x, c.y + half)),
            ArrowSide::BottomFromRight(_) => (point(c.x - half, c.y), point(c.x, c.y + half), point(c.x + half, c.y)),
        };
        let inward = match side {
            ArrowSide::Top(_) => point(px(0.), px(1.)),
            ArrowSide::LeftFromBottom(_) => point(px(1.), px(0.)),
            ArrowSide::BottomFromRight(_) => point(px(0.), px(-1.)),
        };
        let mut body = PathBuilder::fill();
        body.move_to(a + inward);
        body.line_to(apex);
        body.line_to(b + inward);
        body.close();
        if let Ok(path) = body.build() {
            window.paint_path(path, fill);
        }
        let mut edge = PathBuilder::stroke(px(1.));
        edge.move_to(a);
        edge.line_to(apex);
        edge.line_to(b);
        if let Ok(path) = edge.build() {
            window.paint_path(path, stroke);
        }
    })
    .absolute()
    .size(px(16.));
    match side {
        ArrowSide::Top(x) => el.top(px(-8.)).left(x - px(8.)),
        ArrowSide::LeftFromBottom(y) => el.left(px(-8.)).bottom(y - px(8.)),
        ArrowSide::BottomFromRight(x) => el.bottom(px(-8.)).right(x - px(8.)),
    }
}

impl Render for Menu {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        // While collapsing after being closed, the menu ignores the pointer.
        let (progress, live) = super::floating_state(cx.entity_id(), window, cx);
        let row_bounds = self.row_bounds.clone();
        let open_submenu = self.submenu.map(|(i, _)| i);

        let rows = self.items.iter().enumerate().map(|(i, item)| match item {
            MenuItem::Submenu { label, icon, .. } => {
                let bounds_slot = row_bounds.clone();
                let open = open_submenu == Some(i);
                div()
                    .id(("menu-submenu", i))
                    .relative()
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
                    .text_color(t.contrast)
                    .whitespace_nowrap()
                    .cursor_pointer()
                    .when(open, |el| el.bg(t.surface_4))
                    .hover(|s| s.bg(t.surface_4))
                    .child(
                        canvas(move |bounds, _, _| bounds_slot[i].set(bounds), |_, _, _, _| {})
                            .absolute()
                            .top_0()
                            .left_0()
                            .size_full(),
                    )
                    .when_some(icon.clone(), |el, name| el.child(icon_sized(&name, px(20.), t.base)))
                    .child(label.clone())
                    .child(div().flex_1().min_w(px(8.)))
                    .child(icon_sized("chevron-right", px(20.), t.secondary))
                    .on_hover(cx.listener(move |menu, hovered: &bool, _, cx| {
                        if *hovered {
                            menu.open_submenu(i, cx);
                        }
                        menu.set_submenu_hover(Some(*hovered), None, cx);
                    }))
                    .on_click(cx.listener(move |menu, _, _, cx| menu.open_submenu(i, cx)))
                    .into_any_element()
            }
            other => render_row(other, ("menu-item", i), &t),
        });

        let submenu_bounds = self.submenu_bounds.clone();
        let base = div()
            .id("menu")
            .relative()
            .when(live, |el| {
                el.occlude()
                    .on_mouse_down_out(move |event, _, cx| {
                        if !submenu_bounds.get().is_some_and(|b| b.contains(&event.position)) {
                            close_menu(cx);
                        }
                    })
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            })
            .child(panel(&t).children(rows));

        // `floating-expand` grows from the trigger's center, or from the pointer for context
        // menus; side placements expand horizontally.
        let (origin, horizontal) = match &self.position {
            Position::Point { position, .. } => (*position, false),
            Position::Anchored { trigger, placement: Placement::RightEnd { .. } } => {
                (point(trigger.right(), trigger.center().y), true)
            }
            Position::Anchored { trigger, .. } => (trigger.center(), false),
        };
        let (position, anchor, body) = match &self.position {
            Position::Point { position, anchor, min_width } => (*position, *anchor, base.min_w(*min_width)),
            Position::Anchored { trigger, placement } => match *placement {
                Placement::Bottom { distance, match_width } => {
                    let x = (trigger.size.width / 2.).max(ARROW_PADDING);
                    (
                        point(trigger.left(), trigger.bottom() + distance),
                        Anchor::TopLeft,
                        base.when(match_width, |el| el.w(trigger.size.width)).child(arrow(ArrowSide::Top(x), &t)),
                    )
                }
                Placement::RightEnd { distance } => {
                    let y = (trigger.size.height / 2.).max(ARROW_PADDING);
                    (
                        point(trigger.right() + distance, trigger.bottom()),
                        Anchor::BottomLeft,
                        base.child(arrow(ArrowSide::LeftFromBottom(y), &t)),
                    )
                }
                Placement::TopEnd { distance } => {
                    let x = (trigger.size.width / 2.).max(ARROW_PADDING);
                    (
                        point(trigger.right(), trigger.top() - distance),
                        Anchor::BottomRight,
                        base.child(arrow(ArrowSide::BottomFromRight(x), &t)),
                    )
                }
            },
        };

        let submenu = self.submenu.and_then(|(index, trigger)| {
            let MenuItem::Submenu { items, .. } = &self.items[index] else { return None };
            let slot = self.submenu_bounds.clone();
            let rows = items.iter().enumerate().map(|(i, item)| render_row(item, ("submenu-item", i), &t));
            let progress = super::anim::floating_expand_progress(&self.submenu_presence, window);
            let origin = point(trigger.right(), trigger.center().y);
            Some(
                deferred(
                    anchored()
                        .position(point(trigger.right() + SUBMENU_GAP, trigger.top() - PANEL_PADDING))
                        .anchor(Anchor::TopLeft)
                        .snap_to_window_with_margin(px(8.))
                        .child(
                            div()
                                .id("submenu")
                                .relative()
                                .occlude()
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .on_hover(cx.listener(|menu, hovered: &bool, _, cx| {
                                    menu.set_submenu_hover(None, Some(*hovered), cx)
                                }))
                                .child(
                                    canvas(move |bounds, _, _| slot.set(Some(bounds)), |_, _, _, _| {})
                                        .absolute()
                                        .top_0()
                                        .left_0()
                                        .size_full(),
                                )
                                .child(super::anim::expand(panel(&t).children(rows), progress, origin, true)),
                        ),
                )
                .with_priority(2),
            )
        });

        div()
            .child(
                deferred(
                    anchored()
                        .position(position)
                        .anchor(anchor)
                        .snap_to_window_with_margin(px(8.))
                        .child(super::anim::expand(body, progress, origin, horizontal)),
                )
                .with_priority(1),
            )
            .when(live, |el| el.children(submenu))
    }
}

fn render_row(item: &MenuItem, id: (&'static str, usize), t: &Theme) -> gpui::AnyElement {
    match item {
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
        MenuItem::Submenu { .. } => div().into_any_element(),
        MenuItem::Element(build) => build(t),
        MenuItem::Item { label, icon, tone, checked, disabled, avatar, badge, trailing, action } => {
            let color = tone.map(|f| f(t));
            let unchecked = checked == &Some(false);
            let text = color.unwrap_or(if unchecked { t.base } else { t.contrast });
            let icon_color = color.unwrap_or(t.base);
            let action = action.clone();
            let disabled = *disabled;
            let selected = checked == &Some(true);
            let group: SharedString = format!("{}-{}", id.0, id.1).into();
            let contrast = t.contrast;
            let hover_bg = t.surface_4;

            let main = div()
                .id(id)
                .flex_1()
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
                    el.cursor_pointer()
                        .hover(move |s| if unchecked { s.bg(hover_bg).text_color(contrast) } else { s.bg(hover_bg) })
                        .on_click(move |_, window, cx| {
                            close_menu(cx);
                            action(window, cx);
                        })
                })
                .when_some(icon.clone(), |el, name| el.child(icon_sized(&name, px(20.), icon_color)))
                .when_some(avatar.clone(), |el, (source, size, circle)| {
                    let avatar = Avatar::new(source, size).tint_by(label.clone());
                    el.child(if circle { avatar.circle() } else { avatar })
                })
                .child(div().min_w_0().truncate().child(label.clone()))
                .when_some(badge.clone(), |el, (icon, tooltip, color)| {
                    el.child(
                        div()
                            .id((id.0, id.1 + 10_000))
                            .tooltip_text(tooltip)
                            .child(icon_sized(&icon, px(16.), color(t))),
                    )
                })
                .when(checked.is_some() && trailing.is_none(), |el| {
                    el.child(div().flex_1()).child(
                        div()
                            .pl(px(8.))
                            .size(px(20.))
                            .flex_none()
                            .when(selected, |el| el.child(icon_sized("check", px(20.), t.brand))),
                    )
                });

            let Some(trailing) = trailing else {
                return div().group(group).flex().items_center().child(main).into_any_element();
            };

            let trailing_action = trailing.action.clone();
            let trailing_color = (trailing.color)(t);
            let accent = t.accent_contrast;
            let button_group: SharedString = format!("{group}-trailing").into();
            div()
                .group(group.clone())
                .relative()
                .flex()
                .items_center()
                .child(main)
                .child(
                    div()
                        .id((id.0, id.1 + 20_000))
                        .group(button_group.clone())
                        .relative()
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_center()
                        .size(px(40.))
                        .opacity(0.)
                        .group_hover(group.clone(), |s| s.opacity(1.))
                        .cursor_pointer()
                        .tooltip_text(trailing.label.clone())
                        .on_click(move |_, window, cx| {
                            cx.stop_propagation();
                            close_menu(cx);
                            trailing_action(window, cx);
                        })
                        .child(
                            div()
                                .absolute()
                                .size(px(32.))
                                .rounded_full()
                                .group_hover(button_group.clone(), move |s| s.bg(trailing_color)),
                        )
                        .child(
                            icon_sized(&trailing.icon, px(20.), trailing_color)
                                .relative()
                                .group_hover(button_group, move |s| s.text_color(accent)),
                        ),
                )
                .when(selected, |el| {
                    el.child(
                        div()
                            .absolute()
                            .right_0()
                            .size(px(40.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .group_hover(group, |s| s.opacity(0.))
                            .child(icon_sized("check", px(20.), t.brand)),
                    )
                })
                .into_any_element()
        }
    }
}
