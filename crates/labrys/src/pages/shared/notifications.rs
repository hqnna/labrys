//! Live Modrinth notifications (`handleLiveNotification` in `App.vue`): shared instance invites
//! (`SharedInstanceInviteHandler.handleNotification`) and lock notices (`SharedInstanceLockNotice`)
//! as top-right popup cards (`NotificationToast`). Server invites (Modrinth Hosting) are left out.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use gpui::{
    App, AppContext as _, Context, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement, Render,
    SharedString, StatefulInteractiveElement, Styled, Subscription, Window, div, prelude::FluentBuilder as _, px,
};
use serde_json::Value;
use theseus::prelude::SharedInstanceRole;

use super::install::{Creator, InstallFn, show_install_or_already_installed};
use crate::theme::{ActiveTheme as _, with_alpha};
use crate::ui::{
    Admonition, AdmonitionKind, Avatar, AvatarSource, Button, ButtonColor, ButtonKind, MarkdownDoc, MarkdownView,
    MenuItem, ModalFrame, Placement, TooltipExt as _, add_popup, close_modal, icon_sized, open_menu_at, open_modal, remove_popup,
    spinner,
};

#[derive(Default)]
struct Handler {
    /// The signed-in user the popups belong to; a change clears them (`clearLiveNotifications`).
    user_id: Option<String>,
    generation: u64,
    displayed: HashSet<String>,
    displayed_keys: HashSet<String>,
    /// Notification ID → popup ID.
    popups: HashMap<String, u64>,
    _account_watch: Option<Subscription>,
}

thread_local! {
    static HANDLER: RefCell<Handler> = RefCell::default();
}

fn with_handler<R>(f: impl FnOnce(&mut Handler) -> R) -> R {
    HANDLER.with(|h| f(&mut h.borrow_mut()))
}

fn optional_string(body: &Value, key: &str) -> Option<String> {
    body.get(key).and_then(Value::as_str).map(str::to_string)
}

/// The notification's ID as the API returns it (a string or a number).
fn notification_id(notification: &Value) -> Option<String> {
    match notification.get("id")? {
        Value::String(id) => Some(id.clone()),
        Value::Number(id) => Some(id.to_string()),
        _ => None,
    }
}

/// Handles one `AppEvent::Notification` payload.
pub fn handle(payload: &str, cx: &mut App) {
    let Ok(notification) = serde_json::from_str::<Value>(payload) else { return };
    let store = crate::shell::store(cx);
    let Some(user_id) = store.read(cx).modrinth.as_ref().map(|c| c.user_id.clone()) else { return };
    watch_account(&store, user_id, cx);
    if notification.get("read").and_then(Value::as_bool).unwrap_or(false) {
        return;
    }
    let Some(body) = notification.get("body").cloned() else { return };
    let Some(id) = notification_id(&notification) else { return };
    match body.get("type").and_then(Value::as_str) {
        Some("shared_instance_invite") => handle_invite(id, &body, cx),
        Some("shared_instance_quarantined") => handle_lock(id, &body, cx),
        _ => {}
    }
}

/// Clears the popups when the Modrinth account signs out or changes.
fn watch_account(store: &Entity<crate::store::Store>, user_id: String, cx: &mut App) {
    let watching = with_handler(|h| {
        let same = h.user_id.as_deref() == Some(user_id.as_str());
        h.user_id = Some(user_id);
        same && h._account_watch.is_some()
    });
    if watching {
        return;
    }
    let subscription = cx.observe(store, |store, cx| {
        let current = store.read(cx).modrinth.as_ref().map(|c| c.user_id.clone());
        if with_handler(|h| h.user_id != current) {
            clear(cx);
            with_handler(|h| h.user_id = current);
        }
    });
    with_handler(|h| h._account_watch = Some(subscription));
}

/// `clearNotifications`.
fn clear(cx: &mut App) {
    let popups: Vec<u64> = with_handler(|h| {
        h.generation += 1;
        h.displayed.clear();
        h.displayed_keys.clear();
        h.popups.drain().map(|(_, popup)| popup).collect()
    });
    for popup in popups {
        remove_popup(cx, popup);
    }
}

#[derive(Clone, Debug)]
struct Invite {
    notification_id: String,
    shared_instance_id: String,
    shared_instance_name: String,
    invited_by_id: Option<String>,
    invited_by_username: Option<String>,
    invited_by_avatar_url: Option<String>,
    instance_icon_url: Option<String>,
}

/// `handleNotification` of the invite handler: one popup per invite (by notification and by content).
fn handle_invite(notification_id: String, body: &Value, cx: &mut App) {
    let (Some(shared_instance_id), Some(shared_instance_name)) =
        (optional_string(body, "shared_instance_id"), optional_string(body, "shared_instance_name"))
    else {
        return;
    };
    if !with_handler(|h| h.displayed.insert(notification_id.clone())) {
        return;
    }
    let generation = with_handler(|h| h.generation);
    let mut invite = Invite {
        notification_id,
        shared_instance_id,
        shared_instance_name,
        invited_by_id: optional_string(body, "invited_by"),
        invited_by_username: optional_string(body, "invited_by_username"),
        invited_by_avatar_url: optional_string(body, "invited_by_avatar_url"),
        instance_icon_url: optional_string(body, "shared_instance_icon"),
    };
    let lookup = (invite.invited_by_username.is_none() || invite.invited_by_avatar_url.is_none())
        .then(|| invite.invited_by_id.clone())
        .flatten();
    let task = crate::backend::run(async move {
        Ok(match lookup {
            Some(id) => theseus::cache::get_user(&id, Some(theseus::prelude::CacheBehaviour::Bypass)).await.ok().flatten(),
            None => None,
        })
    });
    cx.spawn(async move |cx| {
        let user = task.await.ok().flatten();
        cx.update(|cx| {
            if with_handler(|h| h.generation) != generation {
                return;
            }
            if let Some(user) = user {
                invite.invited_by_username = invite.invited_by_username.take().or(Some(user.username));
                invite.invited_by_avatar_url = invite.invited_by_avatar_url.take().or(user.avatar_url);
            }
            let key = serde_json::json!([
                invite.shared_instance_id,
                invite.invited_by_id.clone().or(invite.invited_by_username.clone()),
                invite.shared_instance_name,
                invite.instance_icon_url,
            ])
            .to_string();
            if !with_handler(|h| h.displayed_keys.insert(key)) {
                return;
            }
            let notification_id = invite.notification_id.clone();
            let card = cx.new(|_| InviteCard { invite, popup: 0, reviewing: false });
            let popup = add_popup(cx, card.clone());
            card.update(cx, |card, _| card.popup = popup);
            with_handler(|h| h.popups.insert(notification_id, popup));
        });
    })
    .detach();
}

/// `markNotificationRead`: marks it read and removes its popup.
fn mark_read(notification_id: String, cx: &mut App) {
    let id = notification_id.clone();
    let task = crate::backend::run(async move { super::mark_notification_read(id).await });
    cx.spawn(async move |cx| {
        let result = task.await;
        cx.update(|cx| match result {
            Ok(()) => {
                if let Some(popup) = with_handler(|h| h.popups.remove(&notification_id)) {
                    remove_popup(cx, popup);
                }
            }
            Err(error) => crate::ui::notify_error(cx, &error),
        });
    })
    .detach();
}

/// `dismissDeletedInvite`.
fn dismiss_if_deleted(error: &anyhow::Error, notification_id: &str, cx: &mut App) {
    if super::unavailable_reason(error) == Some(super::Unavailable::Deleted) {
        mark_read(notification_id.to_string(), cx);
    }
}

/// `NotificationToast` with `type="instance-invite"`.
struct InviteCard {
    invite: Invite,
    popup: u64,
    reviewing: bool,
}

impl InviteCard {
    /// `reviewNotification`: previews the shared instance and opens "Install to play".
    fn review(&mut self, cx: &mut Context<Self>) {
        if self.reviewing {
            return;
        }
        self.reviewing = true;
        cx.notify();
        let invite = self.invite.clone();
        let generation = with_handler(|h| h.generation);
        let (id, name) = (invite.shared_instance_id.clone(), invite.shared_instance_name.clone());
        let task = crate::backend::run(async move {
            Ok(theseus::instance::get_shared_instance_install_preview(&id, name).await?)
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.reviewing = false;
                cx.notify();
            });
            cx.update(|cx| {
                if with_handler(|h| h.generation) != generation {
                    return;
                }
                match result {
                    Ok(mut preview) => {
                        if invite.instance_icon_url.is_some() {
                            preview.icon_url.clone_from(&invite.instance_icon_url);
                        }
                        let creator = invite.invited_by_username.clone().map(|username| Creator {
                            id: invite.invited_by_id.clone(),
                            username,
                            avatar_url: invite.invited_by_avatar_url.clone(),
                        });
                        let notification_id = invite.notification_id.clone();
                        let on_go: super::install::Callback = Rc::new(move |cx| mark_read(notification_id.clone(), cx));
                        show_install_or_already_installed(
                            &invite.shared_instance_id.clone(),
                            preview,
                            install_pending(invite, generation),
                            creator,
                            Some(on_go),
                            cx,
                        );
                    }
                    Err(error) => {
                        dismiss_if_deleted(&error, &invite.notification_id, cx);
                        super::notify_error(cx, &error);
                    }
                }
            });
        })
        .detach();
    }
}

/// Accepts the pending invite, installs the shared instance, and marks the notification read.
fn install_pending(invite: Invite, generation: u64) -> InstallFn {
    Rc::new(move |sandbox, cx| {
        if with_handler(|h| h.generation) != generation {
            return;
        }
        let invite = invite.clone();
        let notification_id = invite.notification_id.clone();
        let failed_id = notification_id.clone();
        let task = crate::backend::run(async move {
            theseus::instance::accept_pending_shared_instance_invite(&invite.shared_instance_id).await?;
            let job = theseus::instance::install_shared_instance(
                &invite.shared_instance_id,
                invite.shared_instance_name,
                invite.invited_by_id,
                None,
                None,
                invite.instance_icon_url,
                None,
            )
            .await?;
            Ok(job)
        });
        let task = super::install::with_sandbox(task, sandbox);
        cx.spawn(async move |cx| {
            let result = task.await;
            cx.update(|cx| match result {
                Ok(()) => mark_read(notification_id, cx),
                Err(error) => {
                    if with_handler(|h| h.generation) == generation {
                        dismiss_if_deleted(&error, &failed_id, cx);
                    }
                    super::notify_error(cx, &error);
                }
            });
        })
        .detach();
    })
}

/// The `NotificationToast` card frame: 20px radius, surface-3, 16px padding, soft shadow.
fn card_frame(id: impl Into<gpui::ElementId>, cx: &App) -> gpui::Stateful<gpui::Div> {
    let t = cx.theme();
    div()
        .id(id)
        .relative()
        .w_full()
        .overflow_hidden()
        .rounded(px(20.))
        .border_1()
        .border_color(t.surface_5)
        .bg(t.surface_3)
        .p(px(16.))
        .shadow(vec![
            gpui::BoxShadow::new(px(0.), px(4.), gpui::hsla(0., 0., 0., 0.1)).blur_radius(px(8.)),
            gpui::BoxShadow::new(px(0.), px(1.), gpui::hsla(0., 0., 0., 0.2)).blur_radius(px(3.)),
        ])
}

/// The 20px dismiss icon in the corner of a card.
fn dismiss_button(id: impl Into<gpui::ElementId>, on_click: impl Fn(&mut App) + 'static, cx: &App) -> impl IntoElement {
    let t = cx.theme();
    let contrast = t.contrast;
    div()
        .id(id)
        .group("toast-dismiss")
        .flex_none()
        .mt(px(2.))
        .cursor_pointer()
        .tooltip_text(fl!("notifications-dismiss"))
        .on_click(move |_, _, cx| on_click(cx))
        .child(icon_sized("x", px(20.), t.base).group_hover("toast-dismiss", move |s| s.text_color(contrast)))
}

impl Render for InviteCard {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let actor = self.invite.invited_by_username.clone().unwrap_or_else(|| fl!("notifications-actor-unknown").into());
        let entity = self.invite.shared_instance_name.clone();
        let popup = self.popup;
        let username = self.invite.invited_by_username.clone();
        let text_color = with_alpha(t.contrast, 0.85);
        let mut actor_el = Some(div()
            .id("invite-actor")
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(t.contrast)
            .when_some(username, |el, username| {
                el.cursor_pointer().hover(|s| s.underline()).on_click(move |_, _, cx| {
                    crate::shell::navigate(crate::router::Route::User { user: username.clone().into(), project_type: None }, cx);
                })
            })
            .child(actor.clone()));
        let mut entity_el = Some(
            div()
                .flex()
                .items_center()
                .gap(px(4.))
                .child(
                    Avatar::new(AvatarSource::from_icon(self.invite.instance_icon_url.as_deref()), px(28.))
                        .radius(px(8.))
                        .raised()
                        .tint_by(entity.clone()),
                )
                .child(div().font_weight(FontWeight::SEMIBOLD).text_color(t.contrast).child(entity.clone())),
        );
        let segments = crate::i18n::rich(&fl!("notifications-instance-invite-body", actor = actor.to_string(), entity = entity.to_string()));
        let reviewing = self.reviewing;
        card_frame(SharedString::from(format!("invite-popup-{popup}")), cx).child(
            div()
                .flex()
                .items_start()
                .gap(px(12.))
                .child(
                    div().flex_none().rounded_full().border_1().border_color(t.surface_5).child(
                        Avatar::new(AvatarSource::from_icon(self.invite.invited_by_avatar_url.as_deref()), px(42.))
                            .circle()
                            .tint_by(actor.clone()),
                    ),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(10.))
                        .child(
                            div()
                                .flex()
                                .items_start()
                                .gap(px(4.))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_wrap()
                                        .items_center()
                                        .text_size(px(18.))
                                        .line_height(px(24.))
                                        .text_color(text_color)
                                        // One element per word so the sentence wraps like inline text around the chips.
                                        .children(segments.into_iter().flat_map(|segment| match segment.tag.as_deref() {
                                            Some("actor") => actor_el.take().into_iter().map(|el| el.into_any_element()).collect::<Vec<_>>(),
                                            Some("entity") => entity_el.take().into_iter().map(|el| el.into_any_element()).collect(),
                                            _ => segment
                                                .text
                                                .split_inclusive(' ')
                                                .map(|word| div().child(word.replace(' ', "\u{a0}")).into_any_element())
                                                .collect(),
                                        })),
                                )
                                .child(dismiss_button(("invite-dismiss", popup as usize), move |cx| remove_popup(cx, popup), cx)),
                        )
                        .child(
                            div().flex().items_center().gap(px(8.)).child(
                                Button::new(("invite-review", popup as usize))
                                    .label(fl!("notifications-invite-review"))
                                    .kind(ButtonKind::Colored(ButtonColor::Brand))
                                    .disabled(reviewing)
                                    .when(reviewing, |b| b.custom(spinner("invite-review-spinner", px(20.), t.accent_contrast)))
                                    .when(!reviewing, |b| b.icon("eye"))
                                    .on_click(cx.listener(|this, _, _, cx| this.review(cx))),
                            ),
                        ),
                ),
        )
    }
}

#[derive(Clone)]
struct Lock {
    notification_id: String,
    name: String,
    icon: Option<String>,
    reason: Option<String>,
    /// The local copy: its ID and whether this account is a member of it.
    local: Option<(String, bool)>,
}

/// `SharedInstanceLockNotice.handleNotification`.
fn handle_lock(notification_id: String, body: &Value, cx: &mut App) {
    if !with_handler(|h| h.displayed.insert(notification_id.clone())) {
        return;
    }
    let shared_id = optional_string(body, "shared_instance_id");
    let store = crate::shell::store(cx).read(cx);
    let local = store
        .instances
        .iter()
        .find(|meta| meta.shared_instance.as_ref().map(|s| Some(&s.id) == shared_id.as_ref()).unwrap_or(false));
    let icon = local
        .and_then(|meta| meta.instance.icon_path.clone())
        .or_else(|| optional_string(body, "shared_instance_icon"));
    let lock = Lock {
        notification_id,
        name: optional_string(body, "shared_instance_name").unwrap_or_default(),
        icon,
        reason: optional_string(body, "reason").filter(|r| !r.is_empty()),
        local: local.map(|meta| {
            (meta.instance.id.clone(), meta.shared_instance.as_ref().is_some_and(|s| s.role == SharedInstanceRole::Member))
        }),
    };
    if let Some((id, _)) = lock.local.clone() {
        crate::backend::runtime().spawn(async move {
            let _ = theseus::instance::refresh_shared_instance_lock(&id).await;
        });
    }
    let notification_id = lock.notification_id.clone();
    let card = cx.new(|_| LockCard { lock, popup: 0 });
    let popup = add_popup(cx, card.clone());
    card.update(cx, |card, _| card.popup = popup);
    with_handler(|h| h.popups.insert(notification_id, popup));
}

fn mark_lock_read(notification_id: String) {
    crate::backend::runtime().spawn(async move {
        if let Err(error) = super::mark_notification_read(notification_id).await {
            tracing::error!("{error:#}");
        }
    });
}

fn open_instance(id: &str, cx: &mut App) {
    crate::shell::navigate(crate::router::Route::Instance { id: id.to_string(), tab: Default::default() }, cx);
}

/// `NotificationToast` with `type="instance-quarantined"` / `"instance-quarantined-member"`.
struct LockCard {
    lock: Lock,
    popup: u64,
}

impl Render for LockCard {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let popup = self.popup;
        let lock = self.lock.clone();
        let member = lock.local.as_ref().is_some_and(|(_, member)| *member);
        let dismiss_id = lock.notification_id.clone();
        let mut buttons = div().flex().items_center().gap(px(8.));
        if member && let Some((id, _)) = lock.local.clone() {
            let (view_id, delete_id) = (id.clone(), id);
            let (view_note, delete_note) = (lock.notification_id.clone(), lock.notification_id.clone());
            buttons = buttons
                .child(
                    Button::new(("lock-view", popup as usize))
                        .label(fl!("label-view"))
                        .icon("eye")
                        .kind(ButtonKind::Colored(ButtonColor::Brand))
                        .on_click(move |_, _, cx| {
                            remove_popup(cx, popup);
                            mark_lock_read(view_note.clone());
                            open_instance(&view_id, cx);
                        }),
                )
                .child(
                    Button::new(("lock-delete", popup as usize))
                        .label(fl!("label-delete"))
                        .icon("trash")
                        .kind(ButtonKind::Outlined(None))
                        .on_click(move |_, window, cx| {
                            remove_popup(cx, popup);
                            mark_lock_read(delete_note.clone());
                            crate::pages::home::confirm_delete(&delete_id, window, cx);
                        }),
                );
        } else {
            let review = lock.clone();
            buttons = buttons.child(
                Button::new(("lock-review", popup as usize))
                    .label(fl!("notifications-invite-review"))
                    .icon("eye")
                    .kind(ButtonKind::Colored(ButtonColor::Brand))
                    .on_click(move |_, _, cx| {
                        remove_popup(cx, popup);
                        mark_lock_read(review.notification_id.clone());
                        open_modal(cx.new(|_| LockModal { lock: review.clone() }), cx);
                    }),
            );
        }
        let text = if member {
            fl!("notifications-instance-quarantined-member-body", entity = lock.name.to_string())
        } else {
            fl!("notifications-instance-quarantined-body", entity = lock.name.to_string())
        };
        let segments = crate::i18n::rich(&text);
        card_frame(SharedString::from(format!("lock-popup-{popup}")), cx).child(
            div()
                .flex()
                .items_start()
                .gap(px(12.))
                .child(
                    div().flex_none().rounded(px(12.)).border_1().border_color(t.surface_5).child(
                        Avatar::new(lock_icon(&lock.icon), px(42.)).radius(px(12.)).raised().tint_by(lock.name.clone()),
                    ),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .child(
                            div()
                                .flex()
                                .items_start()
                                .gap(px(4.))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_wrap()
                                        .text_size(px(18.))
                                        .line_height(px(24.))
                                        .text_color(with_alpha(t.contrast, 0.85))
                                        // One element per word so the sentence wraps like inline text.
                                        .children(segments.into_iter().flat_map(|segment| match segment.tag {
                                            Some(_) => vec![
                                                div().font_weight(FontWeight::SEMIBOLD).text_color(t.contrast).child(segment.text).into_any_element(),
                                            ],
                                            None => segment
                                                .text
                                                .split_inclusive(' ')
                                                .map(|word| div().child(word.replace(' ', "\u{a0}")).into_any_element())
                                                .collect(),
                                        })),
                                )
                                .child(dismiss_button(
                                    ("lock-dismiss", popup as usize),
                                    move |cx| {
                                        remove_popup(cx, popup);
                                        mark_lock_read(dismiss_id.clone());
                                    },
                                    cx,
                                )),
                        )
                        .child(buttons),
                ),
        )
    }
}

/// A local icon path or a remote icon URL.
fn lock_icon(icon: &Option<String>) -> AvatarSource {
    AvatarSource::from_icon(icon.as_deref())
}

/// The lock notice modal: "Shared instance locked" with the moderators' reason.
struct LockModal {
    lock: Lock,
}

impl Render for LockModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let lock = self.lock.clone();
        let title = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .child(
                div().rounded(px(12.)).border_1().border_color(t.surface_5).child(
                    Avatar::new(lock_icon(&lock.icon), px(46.)).radius(px(12.)).raised().tint_by(lock.name.clone()),
                ),
            )
            .child(
                div()
                    .text_size(px(24.))
                    .line_height(px(32.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.contrast)
                    .child(fl!("app-shared-instance-lock-notice-title")),
            );
        let mut actions = div().flex().justify_end().gap(px(8.)).child(
            Button::new("lock-close").label(fl!("notifications-close")).icon("x").kind(ButtonKind::Outlined(None)).on_click(|_, _, cx| close_modal(cx)),
        );
        if let Some((id, _)) = lock.local.clone() {
            let view_id = id.clone();
            let main = Button::new("lock-modal-view")
                .label(fl!("label-view"))
                .icon("eye")
                .kind(ButtonKind::Colored(ButtonColor::Brand))
                .on_click(move |_, _, cx| {
                    close_modal(cx);
                    open_instance(&view_id, cx);
                });
            let menu = div().relative().child(
                Button::icon_button("lock-modal-more", "chevron-down", fl!("app-shared-instance-lock-notice-more-actions"))
                    .kind(ButtonKind::Colored(ButtonColor::Brand))
                    .on_click(move |event, _, cx| {
                        let id = id.clone();
                        let item = MenuItem::new(fl!("app-shared-instance-lock-notice-delete-instance"), move |window, cx| {
                            close_modal(cx);
                            crate::pages::home::confirm_delete(&id, window, cx);
                        })
                        .icon("trash")
                        .tone(|t| t.red);
                        let position = event.position();
                        let bounds = gpui::Bounds::new(position, gpui::size(px(1.), px(1.)));
                        open_menu_at(bounds, Placement::Bottom { distance: px(8.), match_width: false }, vec![item], cx);
                    }),
            );
            actions = actions.child(div().flex().items_center().gap(px(1.)).child(main.square_right()).child(menu));
        }
        let reason = lock.reason.clone().map(|reason| MarkdownDoc::parse(&reason));
        ModalFrame::new(fl!("app-shared-instance-lock-notice-title"))
            .title_element(title)
            .width(px(544.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .child(
                        Admonition::new(AdmonitionKind::Warning)
                            .header(fl!("instance-shared-instance-unavailable-locked-owner-title"))
                            .child(fl!("instance-shared-instance-unavailable-locked-owner-text")),
                    )
                    .when_some(reason, |el, doc| {
                        el.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(8.))
                                .child(div().font_weight(FontWeight::SEMIBOLD).text_color(t.contrast).child(fl!("app-shared-instance-lock-notice-reason")))
                                .child(crate::ui::with_scrollbar(
                                    div()
                                        .id("lock-reason")
                                        .max_h(px(256.))
                                        .overflow_y_scroll()
                                        .rounded(px(12.))
                                        .bg(t.surface_2)
                                        .px(px(16.))
                                        .py(px(12.))
                                        .child(MarkdownView::new("lock-reason-md", &doc, px(462.))),
                                    "lock-reason-scrollbar",
                                    None,
                                    crate::ui::ScrollbarStyle::Native,
                                    window,
                                    cx,
                                )),
                        )
                    }),
            )
            .actions(actions)
    }
}
