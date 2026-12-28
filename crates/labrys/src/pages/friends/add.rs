//! Adding friends: the username search row (`add-friends-row.vue`), inline in the sidebar or
//! `large` in the "Add a friend" modal (`add-friend-modal.vue`).

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    AnyElement, App, AppContext as _, Bounds, Context, Entity, EventEmitter, FontWeight,
    InteractiveElement, IntoElement, MouseButton, ParentElement, Pixels, Render, SharedString,
    StatefulInteractiveElement, Styled, StyledImage as _, Window, anchored, canvas, deferred, div,
    img, point, prelude::FluentBuilder as _, px,
};

use super::{FoundUser, friends_list, sidebar_tokens};
use crate::theme::{ActiveTheme as _, Theme};
use crate::ui::TooltipExt as _;
use crate::ui::{
    Avatar, AvatarSource, Button, ButtonColor, ButtonKind, ButtonSize, InputEvent, ModalFrame,
    TextInput, TextSize as _, close_modal, icon_sized, open_modal,
};

const SEARCH_DEBOUNCE: Duration = Duration::from_millis(250);

pub enum AddRowEvent {
    Send(Vec<FoundUser>),
}

pub struct AddFriendsRow {
    large: bool,
    input: Entity<TextInput>,
    /// The trimmed query and the one the last search settled on, after the debounce.
    query: String,
    debounced: String,
    results_for: String,
    results: Vec<FoundUser>,
    fetching: bool,
    selected: Vec<FoundUser>,
    open: bool,
    generation: u64,
    bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
}

impl EventEmitter<AddRowEvent> for AddFriendsRow {}

impl AddFriendsRow {
    pub fn new(large: bool, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| TextInput::new(fl!("friends-add-friend-inline-placeholder"), cx));
        cx.subscribe(&input, |this, input, event: &InputEvent, cx| match event {
            InputEvent::Changed => {
                let query = input.read(cx).text().trim().to_string();
                this.set_query(query, cx);
            }
            InputEvent::Submit => {
                if let Some(user) = this.found(cx).into_iter().next() {
                    this.select(user, cx);
                }
            }
        })
        .detach();
        Self {
            large,
            input,
            query: String::new(),
            debounced: String::new(),
            results_for: String::new(),
            results: Vec::new(),
            fetching: false,
            selected: Vec::new(),
            open: false,
            generation: 0,
            bounds: Rc::default(),
        }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        let handle = gpui::Focusable::focus_handle(self.input.read(cx), cx);
        window.focus(&handle, cx);
    }

    pub fn reset(&mut self, cx: &mut Context<Self>) {
        self.selected.clear();
        self.input.update(cx, |input, cx| input.set_text("", cx));
        self.open = false;
        cx.notify();
    }

    fn set_query(&mut self, query: String, cx: &mut Context<Self>) {
        self.open = !query.is_empty();
        self.query = query.clone();
        self.generation += 1;
        let generation = self.generation;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SEARCH_DEBOUNCE).await;
            this.update(cx, |this, cx| {
                if this.generation == generation {
                    this.debounced = query.clone();
                    this.search(query, cx);
                    cx.notify();
                }
            })
        })
        .detach();
        cx.notify();
    }

    fn search(&mut self, query: String, cx: &mut Context<Self>) {
        if query.is_empty() {
            return;
        }
        self.fetching = true;
        let generation = self.generation;
        let q = query.clone();
        let task = crate::backend::run(async move { Ok(theseus::users::search_user(&q).await?) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                if this.generation != generation {
                    return;
                }
                this.fetching = false;
                match result {
                    Ok(users) => {
                        this.results_for = query;
                        this.results = users
                            .into_iter()
                            .map(|u| FoundUser { id: u.id, username: u.username, avatar_url: u.avatar_url })
                            .collect();
                    }
                    Err(error) => tracing::error!("User search failed: {error:#}"),
                }
                cx.notify();
            })
        })
        .detach();
    }

    /// Search results that can still be picked (`foundUsers`).
    fn found(&self, cx: &App) -> Vec<FoundUser> {
        if self.query.is_empty() || self.query != self.debounced || self.results_for != self.query {
            return Vec::new();
        }
        let list = friends_list_read(cx);
        self.results
            .iter()
            .filter(|u| list.as_ref().is_none_or(|(me, _)| me.as_deref() != Some(u.id.as_str())))
            .filter(|u| !self.selected.iter().any(|s| s.id == u.id))
            .filter(|u| list.as_ref().is_none_or(|(_, is_friend)| !is_friend(u)))
            .cloned()
            .collect()
    }

    fn select(&mut self, user: FoundUser, cx: &mut Context<Self>) {
        self.selected.push(user);
        cx.notify();
    }

    fn send(&mut self, cx: &mut Context<Self>) {
        if self.selected.is_empty() {
            return;
        }
        cx.emit(AddRowEvent::Send(std::mem::take(&mut self.selected)));
        self.reset(cx);
    }

    fn field(&self, window: &Window, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let input = self.input.clone();
        let focus = gpui::Focusable::focus_handle(input.read(cx), cx);
        let focused = focus.is_focused(window);
        let has_text = !input.read(cx).text().is_empty();
        let slot = self.bounds.clone();
        div()
            .id("add-friend-field")
            .relative()
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .h(px(if self.large { 36. } else { 32. }))
            .gap(px(if self.large { 8. } else { 6. }))
            .px(px(12.))
            .rounded(px(12.))
            .border_1()
            .border_color(t.surface_5)
            .when(self.large, |el| el.bg(t.surface_4))
            .text_size(px(if self.large { 16. } else { 14. }))
            .font_weight(FontWeight::MEDIUM)
            .text_color(if focused { t.contrast } else { t.base })
            .cursor(gpui::CursorStyle::IBeam)
            .when(focused && !self.large, |el| el.child(super::focus_ring(t)))
            .shadow(if focused && self.large {
                vec![gpui::BoxShadow::new(px(0.), px(0.), t.brand_shadow).spread_radius(px(4.))]
            } else if self.large {
                vec![gpui::BoxShadow::new(px(0.), px(1.), gpui::hsla(0., 0., 0., 0.12)).blur_radius(px(1.))]
            } else {
                vec![]
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                window.focus(&focus, cx);
                this.open = !this.query.is_empty();
                cx.notify();
            }))
            .child(canvas(move |bounds, _, _| slot.set(Some(bounds)), |_, _, _, _| {}).absolute().inset_0())
            .child(
                icon_sized("at-sign", px(20.), if focused { t.contrast } else { t.secondary })
                    .opacity(if focused { 1. } else { 0.6 }),
            )
            .child(div().flex_1().min_w_0().child(input.clone()))
            .when(has_text, |el| {
                el.child(
                    div()
                        .id("add-friend-clear")
                        .cursor_pointer()
                        .opacity(0.6)
                        .hover(|s| s.opacity(1.))
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            input.update(cx, |input, cx| input.set_text("", cx))
                        })
                        .child(icon_sized("x", px(20.), t.secondary)),
                )
            })
            .into_any_element()
    }

    /// The `dropdown-variant="menu"` result list under the field.
    fn dropdown(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let bounds = self.bounds.get()?;
        if !self.open || self.query.is_empty() {
            return None;
        }
        let t = cx.theme().clone();
        let found = self.found(cx);
        let settled = self.query == self.debounced && !self.fetching;
        let large = self.large;
        let rows: Vec<AnyElement> = found
            .into_iter()
            .enumerate()
            .map(|(i, user)| {
                let username = user.username.clone();
                div()
                    .id(("add-friend-option", i))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .min_h(px(36.))
                    .px(px(12.))
                    .py(px(6.))
                    .rounded(px(10.))
                    .cursor_pointer()
                    .hover(|s| s.bg(t.surface_4))
                    .child(
                        Avatar::new(AvatarSource::from_icon(user.avatar_url.as_deref()), px(if large { 32. } else { 24. }))
                            .circle()
                            .tint_by(username.clone()),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.contrast)
                            .when(large, |el| el.text_base_tw())
                            .when(!large, |el| el.text_sm_tw())
                            .child(username),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| this.select(user.clone(), cx)))
                    .into_any_element()
            })
            .collect();
        let empty = rows.is_empty();
        let entity = cx.entity();
        Some(
            deferred(
                anchored()
                    .position(point(bounds.left(), bounds.bottom() + px(8.)))
                    .snap_to_window_with_margin(px(8.))
                    .child(
                        div()
                            .id("add-friend-results")
                            .occlude()
                            .w(bounds.size.width)
                            .p(px(8.))
                            .rounded(px(14.))
                            .bg(t.surface_3)
                            .shadow(vec![
                                crate::ui::ring(t.surface_5, false),
                                gpui::BoxShadow::new(px(0.), px(10.), gpui::hsla(0., 0., 0., 0.1))
                                    .blur_radius(px(15.))
                                    .spread_radius(px(-3.)),
                                gpui::BoxShadow::new(px(0.), px(4.), gpui::hsla(0., 0., 0., 0.1))
                                    .blur_radius(px(6.))
                                    .spread_radius(px(-4.)),
                            ])
                            .font_family(crate::assets::FONT_FAMILY)
                            .on_mouse_down_out(move |event, _, cx| {
                                if !bounds.contains(&event.position) {
                                    entity.update(cx, |this, cx| {
                                        this.open = false;
                                        cx.notify();
                                    });
                                }
                            })
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .child(crate::ui::with_scrollbar(
                                div()
                                    .id("add-friend-results-scroll")
                                    .max_h(px(284.))
                                    .overflow_y_scroll()
                                    .when(empty, |el| {
                                        el.child(
                                            div()
                                                .px(px(12.))
                                                .py(px(6.))
                                                .text_color(t.secondary)
                                                .when(!large, |el| el.text_sm_tw())
                                                .child(if settled { fl!("friends-add-friend-inline-no-results") } else { fl!("label-searching") }),
                                        )
                                    })
                                    .children(rows),
                                "add-friend-results-scrollbar",
                                None,
                                crate::ui::ScrollbarStyle::List,
                                window,
                                cx,
                            )),
                    ),
            )
            .with_priority(2)
            .into_any_element(),
        )
    }

    fn chips(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.selected.is_empty() {
            return None;
        }
        let large = self.large;
        Some(
            div()
                .flex()
                .flex_wrap()
                .gap(px(if large { 8. } else { 6. }))
                .children(self.selected.iter().map(|user| {
                    let id = user.id.clone();
                    let group: SharedString = format!("friend-chip-{id}").into();
                    div()
                        .id(SharedString::from(format!("friend-chip-{id}")))
                        .group(group.clone())
                        .flex()
                        .items_center()
                        .max_w_full()
                        .h(px(if large { 36. } else { 28. }))
                        .gap(px(if large { 8. } else { 6. }))
                        .pl(px(if large { 6. } else { 4. }))
                        .pr(px(if large { 10. } else { 6. }))
                        .rounded_full()
                        .border_1()
                        .border_color(t.surface_5)
                        .bg(t.surface_4)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.contrast)
                        .when(large, |el| el.text_base_tw())
                        .when(!large, |el| el.text_sm_tw())
                        .cursor_pointer()
                        .hover(|s| s.bg(t.surface_5))
                        .tooltip_text(fl!("friends-add-friend-inline-remove-user", username = user.username.clone()))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.selected.retain(|u| u.id != id);
                            cx.notify();
                        }))
                        .child(
                            Avatar::new(AvatarSource::from_icon(user.avatar_url.as_deref()), px(if large { 24. } else { 20. }))
                                .circle()
                                .tint_by(user.username.clone()),
                        )
                        .child(div().min_w_0().truncate().child(user.username.clone()))
                        .child(
                            icon_sized("x", px(if large { 20. } else { 16. }), t.secondary)
                                .group_hover(group, |s| s.text_color(t.contrast)),
                        )
                }))
                .into_any_element(),
        )
    }
}

/// The current user ID and an `is_friend` check, from the sidebar's friends list.
#[allow(clippy::type_complexity)]
fn friends_list_read(cx: &App) -> Option<(Option<String>, Box<dyn Fn(&FoundUser) -> bool + '_>)> {
    let list = cx.try_global::<super::FriendsGlobal>()?.0.read(cx);
    Some((list.user_id().map(str::to_string), Box::new(move |user| list.is_friend(user))))
}

impl Render for AddFriendsRow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = if self.large { cx.theme().clone() } else { sidebar_tokens(cx.theme()) };
        let field = self.field(window, &t, cx);
        let count = self.selected.len();
        let send_label = fl!("labrys-friends-add-send-friend-requests", count = count);
        let send = if self.large {
            Button::new("add-friend-send").label(fl!("friends-add-friend-inline-send-short")).icon("send")
        } else {
            Button::icon_button("add-friend-send", "send", send_label).size(ButtonSize::Sm)
        }
        .kind(ButtonKind::Colored(ButtonColor::Brand))
        .disabled(count == 0)
        .on_click(cx.listener(|this, _, _, cx| this.send(cx)));
        let chips = self.chips(&t, cx);
        let dropdown = self.dropdown(window, cx);
        let gap = px(if self.large { 8. } else { 6. });
        div()
            .flex()
            .flex_col()
            .gap(gap)
            .child(div().flex().items_center().gap(gap).child(field).child(send))
            .children(chips)
            .children(dropdown)
    }
}

/// "Add a friend" (`add-friend-modal.vue`).
pub struct AddFriendModal {
    row: Entity<AddFriendsRow>,
    focused: bool,
}

pub fn open_add_friend_modal(_window: &mut Window, cx: &mut App) {
    let list = friends_list(cx);
    let modal = cx.new(|cx| {
        let row = cx.new(|cx| AddFriendsRow::new(true, cx));
        cx.subscribe(&row, move |_, _, event: &AddRowEvent, cx| {
            let AddRowEvent::Send(users) = event;
            list.update(cx, |list, cx| list.send_requests(users.clone(), cx));
            close_modal(cx);
        })
        .detach();
        AddFriendModal { row, focused: false }
    });
    open_modal(modal, cx);
}

impl Render for AddFriendModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.focused {
            self.focused = true;
            let handle = gpui::Focusable::focus_handle(self.row.read(cx).input.read(cx), cx);
            window.focus(&handle, cx);
        }
        let t = cx.theme().clone();
        ModalFrame::new(fl!("friends-add-friend-title")).width(px(512.)).child(
            div()
                .flex()
                .flex_col()
                .gap(px(16.))
                .child(
                    div().flex().justify_center().mt(px(-8.)).child(
                        img("illustrations/server-invite-friends.png")
                            .w(px(250.))
                            .h(px(172.))
                            .object_fit(gpui::ObjectFit::Contain),
                    ),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .child(
                            div()
                                .text_2xl_tw()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.contrast)
                                .child(fl!("friends-add-friend-heading")),
                        )
                        .child(
                            div()
                                .text_base_tw()
                                .text_color(t.base)
                                .child(fl!("friends-add-friend-description")),
                        ),
                )
                .child(
                    div().flex().flex_col().gap(px(8.)).child(self.row.clone()).child(
                        div()
                            .text_sm_tw()
                            .text_color(t.secondary)
                            .child(fl!("friends-add-friend-helper")),
                    ),
                ),
        )
    }
}
