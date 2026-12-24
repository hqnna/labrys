//! Shared instances outside the instance page: accepting invites (`shared-instance-invite-handler`),
//! the "Install to play" modal, the "Push update" review, live notification popups, and the
//! shared-instance error toasts (`helpers/shared-instance-errors.ts`).

pub mod install;
pub mod notifications;
pub mod publish;
pub mod update;

use std::cell::RefCell;

use gpui::{
    App, AppContext as _, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, Render,
    StatefulInteractiveElement, Styled, Subscription, Window, div, px,
};
use theseus::prelude::SharedInstanceRole;

use crate::theme::ActiveTheme as _;
use crate::ui::{Button, ButtonColor, ButtonKind, ModalFrame, Toast, ToastKind, close_modal, notify, open_modal};

pub const SITE_URL: &str = "https://modrinth.com";

/// `SharedInstanceUnavailableReason`, from a theseus error code.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Unavailable {
    Deleted,
    AccessRevoked,
    Quarantined,
}

pub fn unavailable_reason(error: &anyhow::Error) -> Option<Unavailable> {
    match theseus::error_code(error) {
        "shared_instance_deleted" => Some(Unavailable::Deleted),
        "shared_instance_access_revoked" => Some(Unavailable::AccessRevoked),
        "shared_instance_quarantined" => Some(Unavailable::Quarantined),
        _ => None,
    }
}

pub fn is_api_error(error: &anyhow::Error) -> bool {
    theseus::error_code(error) == "shared_instances_api_error"
}

pub fn is_limit_reached(error: &anyhow::Error) -> bool {
    theseus::error_code(error) == "shared_instance_limit_reached"
}

/// `getErrorMessage`.
pub fn error_message(error: &anyhow::Error) -> String {
    let message = error.to_string();
    if message.is_empty() { fl!("servers-manage-error-unknown").into() } else { message }
}

pub fn unavailable_title(reason: Option<Unavailable>, role: Option<SharedInstanceRole>) -> String {
    match reason {
        Some(Unavailable::Deleted) => fl!("instance-shared-instance-unavailable-not-found-title"),
        Some(Unavailable::Quarantined) if role == Some(SharedInstanceRole::Owner) => fl!("instance-shared-instance-unavailable-locked-owner-title"),
        Some(Unavailable::Quarantined) => fl!("instance-shared-instance-unavailable-locked-title"),
        _ => fl!("instance-shared-instance-unavailable-title"),
    }
}

pub fn unavailable_text(reason: Option<Unavailable>, role: Option<SharedInstanceRole>) -> String {
    match reason {
        Some(Unavailable::Deleted) => {
            fl!("instance-shared-instance-unavailable-not-found-text")
        }
        Some(Unavailable::AccessRevoked) => {
            fl!("instance-shared-instance-unavailable-access-revoked-text")
        }
        Some(Unavailable::Quarantined) if role == Some(SharedInstanceRole::Owner) => {
            fl!("instance-shared-instance-unavailable-locked-owner-text")
        }
        Some(Unavailable::Quarantined) => {
            fl!("instance-shared-instance-unavailable-locked-text")
        }
        None => fl!("instance-shared-instance-unavailable-text"),
    }
}

/// `notifySharedInstanceUnavailable`.
pub fn notify_unavailable(cx: &mut App, reason: Option<Unavailable>, role: Option<SharedInstanceRole>) {
    notify(cx, Toast::new(ToastKind::Warning, unavailable_title(reason, role)).text(unavailable_text(reason, role)));
}

/// `notifySharedInstanceError`.
pub fn notify_error(cx: &mut App, error: &anyhow::Error) {
    tracing::error!("{error:#}");
    let (title, text) = match theseus::error_code(error) {
        "shared_instances_api_error" => (fl!("instance-shared-instance-network-error-title"), fl!("instance-shared-instance-network-error-text").to_string()),
        "shared_instance_owner_behind" => (
            fl!("instance-shared-instance-owner-behind-title"),
            fl!("monolith-shared-a-newer-version-was-pushed-from").to_string(),
        ),
        "shared_instance_limit_reached" => {
            (fl!("instance-shared-instance-limit-reached-title"), fl!("instance-shared-instance-limit-reached-text").to_string())
        }
        "shared_instance_file_not_allowed" => (fl!("instance-shared-instance-file-not-allowed-title"), error_message(error)),
        _ => (fl!("instance-shared-instance-error-title"), error_message(error)),
    };
    notify(cx, Toast::new(ToastKind::Error, title).text(text));
}

type Continuation = Box<dyn FnOnce(&mut App)>;

/// The continuation waiting for a sign-in started from [`AccountRequiredModal`].
#[derive(Default)]
struct PendingSignIn {
    subscription: Option<Subscription>,
}

thread_local! {
    static PENDING_SIGN_IN: RefCell<PendingSignIn> = RefCell::default();
}

/// `requireAccount`: runs `then` once a Modrinth account is signed in, asking for a sign-in with
/// [`AccountRequiredModal`] first when none is.
pub fn require_account(cx: &mut App, then: impl FnOnce(&mut App) + 'static) {
    let task = crate::backend::run(async { Ok(theseus::mr_auth::get_credentials().await?) });
    cx.spawn(async move |cx| {
        let signed_in = task.await.ok().flatten().is_some();
        cx.update(|cx| {
            if signed_in {
                then(cx);
            } else {
                AccountRequiredModal::open(Some(Box::new(then)), cx);
            }
        });
    })
    .detach();
}

/// `ModrinthAccountRequiredModal`: the sign-in prompt shown before account features. The browser
/// step is the app's sign-in modal; `then` runs once the sign-in lands.
pub struct AccountRequiredModal {
    then: Option<Continuation>,
}

impl AccountRequiredModal {
    pub fn open(then: Option<Continuation>, cx: &mut App) {
        open_modal(cx.new(|_| Self { then }), cx);
    }

    fn sign_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let then = self.then.take();
        close_modal(cx);
        crate::pages::accounts::modrinth_sign_in(window, cx);
        let Some(then) = then else { return };
        let store = crate::shell::store(cx);
        let mut then = Some(then);
        let app: &mut App = cx;
        let subscription = app.observe(&store, move |store, cx| {
            if store.read(cx).modrinth.is_some()
                && let Some(then) = then.take()
            {
                cx.defer(|_| PENDING_SIGN_IN.with(|p| p.borrow_mut().subscription = None));
                then(cx);
            }
        });
        PENDING_SIGN_IN.with(|p| p.borrow_mut().subscription = Some(subscription));
    }
}

impl Render for AccountRequiredModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme();
        ModalFrame::new(fl!("modal-modrinth-account-required-header")).width(px(548.)).child(
            div()
                .flex()
                .flex_col()
                .gap(px(24.))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .px(px(12.))
                        .child(
                            div()
                                .text_size(px(20.))
                                .line_height(px(28.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.contrast)
                                .child(fl!("modal-modrinth-account-required-sign-in-heading")),
                        )
                        .child(div().text_color(t.base).line_height(px(24.)).child(
                            fl!("modal-modrinth-account-required-description"),
                        )),
                )
                .child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .child(
                            div().flex_1().child(
                                Button::new("account-required-create")
                                    .label(fl!("modal-modrinth-account-required-create-account-button"))
                                    .icon("user-plus")
                                    .full_width()
                                    .on_click(|_, _, cx| {
                                        close_modal(cx);
                                        let _ = open::that_detached(format!("{SITE_URL}/auth/sign-up"));
                                    }),
                            ),
                        )
                        .child(
                            div().flex_1().child(
                                Button::new("account-required-sign-in")
                                    .label(fl!("modal-modrinth-account-required-sign-in-button"))
                                    .icon("log-in")
                                    .kind(ButtonKind::Colored(ButtonColor::Brand))
                                    .full_width()
                                    .on_click(cx.listener(|this, _, window, cx| this.sign_in(window, cx))),
                            ),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .justify_center()
                        .gap(px(4.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.base)
                        .child(fl!("monolith-shared-having-trouble-signing-in"))
                        .child(
                            div()
                                .id("account-required-support")
                                .text_color(t.blue)
                                .cursor_pointer()
                                .hover(|s| s.underline())
                                .on_click(|_, _, _| {
                                    let _ = open::that_detached("https://support.modrinth.com");
                                })
                                .child(fl!("minecraft-required-get-support")),
                        ),
                ),
        )
    }
}

/// Marks a Modrinth notification as read (`labrinth.notifications_v2.markAsRead`), ignoring 404s.
pub async fn mark_notification_read(id: String) -> anyhow::Result<()> {
    let Some(credentials) = theseus::mr_auth::get_credentials().await? else { return Ok(()) };
    let response = reqwest::Client::builder()
        .user_agent(crate::USER_AGENT)
        .build()?
        .patch(format!("https://api.modrinth.com/v2/notification/{}", urlencode(&id)))
        .header("Authorization", credentials.session)
        .send()
        .await?;
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        tracing::warn!("notification {id} could not be marked as read");
        return Ok(());
    }
    response.error_for_status()?;
    Ok(())
}

fn urlencode(value: &str) -> String {
    url::form_urlencoded::byte_serialize(value.as_bytes()).collect()
}
