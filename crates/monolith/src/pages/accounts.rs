//! Minecraft (Microsoft) and Modrinth accounts: the sidebar "Playing as" card,
//! the Modrinth account menu, and browser sign-in for both.
//!
//! The original signs in to Microsoft in an embedded webview. Monolith has no
//! webview, so both providers sign in through the system browser and a
//! loopback redirect, behind the original's "Continue in your browser" modal.

use std::cell::Cell;

use anyhow::{Context as _, anyhow, bail};
use gpui::{
    App, AppContext as _, Bounds, Context, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement, Pixels, Render, StatefulInteractiveElement as _, Styled, Window,
    canvas, div, px,
};
use theseus::prelude::*;
use tokio::sync::oneshot;
use url::Url;

use crate::backend;
use crate::oauth::seal::AuthSeal;
use crate::oauth::{Loopback, Reply, SIGN_IN_TIMEOUT};
use crate::store::Store;
use crate::theme::{ActiveTheme as _, Theme};
use crate::ui::{
    Avatar, AvatarSource, Button, ButtonColor, ButtonKind, MenuItem, ModalFrame, TextSize as _,
    Placement, close_modal, icon_sized, open_menu_at, open_modal, spinner,
};

/// Modrinth's sign-in protocol version; part of its server contract.
const LAUNCHER_AUTH_PROTOCOL: &str = "2";

#[derive(Clone, Copy)]
enum Provider {
    Minecraft,
    Modrinth { flow: mr_auth::ModrinthAuthFlow, add_account: bool },
}

/// Starts a Microsoft sign-in for a Minecraft account.
pub fn minecraft_sign_in(_window: &mut Window, cx: &mut App) {
    start_sign_in(Provider::Minecraft, cx);
}

/// Starts a Modrinth sign-in, or switches to a stored account instead when one
/// exists and none is active, as the original's `requestSignIn` does.
pub fn modrinth_sign_in(_window: &mut Window, cx: &mut App) {
    let store = crate::shell::store(cx);
    let reusable = {
        let store = store.read(cx);
        (store.modrinth.is_none()).then(|| store.mr_accounts.first().map(|a| a.user_id.clone())).flatten()
    };
    match reusable {
        Some(user_id) => switch_modrinth_account(user_id, cx),
        None => start_sign_in(Provider::Modrinth { flow: mr_auth::ModrinthAuthFlow::SignIn, add_account: false }, cx),
    }
}

fn start_sign_in(provider: Provider, cx: &mut App) {
    let modal = cx.new(|cx| SignInModal::new(provider, cx));
    open_modal(modal, cx);
}

/// "Signing in" / "Continue in your browser". Dropping it cancels the attempt.
struct SignInModal {
    provider: Provider,
    _cancel: oneshot::Sender<()>,
}

impl SignInModal {
    fn new(provider: Provider, cx: &mut Context<Self>) -> Self {
        let (cancel_tx, cancel_rx) = oneshot::channel();
        let task = backend::run(async move {
            tokio::select! {
                result = tokio::time::timeout(SIGN_IN_TIMEOUT, run_sign_in(provider)) => {
                    result.map_err(|_| anyhow!("Sign-in timed out. Start signing in again from Monolith."))?
                }
                _ = cancel_rx => Ok(false),
            }
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |modal, cx| {
                close_modal(cx);
                let store = crate::shell::store(cx);
                match result {
                    Ok(true) => store.update(cx, |store, cx| {
                        store.refresh_accounts(cx);
                        cx.emit(crate::store::StoreEvent::FocusWindow);
                    }),
                    Ok(false) => {}
                    Err(error) => show_error(modal.provider, &error, cx),
                }
            });
        })
        .detach();
        Self { provider, _cancel: cancel_tx }
    }
}

/// Signs in through the browser. Returns false when the user declined.
async fn run_sign_in(provider: Provider) -> anyhow::Result<bool> {
    let loopback = Loopback::bind().await?;
    match provider {
        Provider::Minecraft => {
            let redirect_uri = format!("http://localhost:{}", loopback.addr().port());
            let flow = minecraft_auth::begin_login(&redirect_uri)?;
            open::that_detached(&flow.auth_request_uri).context("failed to open the browser")?;
            let code = match loopback.wait("state", &flow.state).await? {
                Reply::Code(code) => code,
                Reply::Error { error, .. } if error == "access_denied" => return Ok(false),
                Reply::Error { error, description } => bail!("Microsoft refused the sign-in: {}", description.unwrap_or(error)),
            };
            let credentials = minecraft_auth::finish_login(&code, flow).await?;
            minecraft_auth::set_default_user(credentials.offline_profile.id).await?;
        }
        Provider::Modrinth { flow, add_account } => {
            let seal = AuthSeal::generate();
            let mut url = Url::parse(mr_auth::authenticate_begin_flow(flow).await?)
                .context("failed to build the Modrinth sign-in URL")?;
            {
                let addr = loopback.addr();
                let mut query = url.query_pairs_mut();
                query.append_pair("launcher", "true");
                query.append_pair("protocol", LAUNCHER_AUTH_PROTOCOL);
                query.append_pair("key", &seal.public_key()?);
                query.append_pair("nonce", seal.nonce());
                query.append_pair("ipver", if addr.is_ipv4() { "4" } else { "6" });
                query.append_pair("port", &addr.port().to_string());
                if add_account {
                    query.append_pair("add_account", "true");
                }
            }
            open::that_detached(url.as_str()).context("failed to open the browser")?;
            let sealed = match loopback.wait("nonce", seal.nonce()).await? {
                Reply::Code(code) => code,
                Reply::Error { .. } => return Ok(false),
            };
            mr_auth::authenticate_finish_flow(&seal.open(&sealed)?).await?;
        }
    }
    Ok(true)
}

impl Render for SignInModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let provider = self.provider;
        ModalFrame::new(fl!("modal-modrinth-account-required-signing-in-header"))
            .width(px(548.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .px(px(12.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .child(
                                div()
                                    .text_xl_tw()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(t.contrast)
                                    .child(fl!("modal-modrinth-account-required-continue-in-browser-heading")),
                            )
                            .child(div().text_base_tw().text_color(t.base).child(
                                fl!("modal-modrinth-account-required-browser-description"),
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .text_color(t.base)
                            .child(spinner("sign-in-spinner", px(20.), t.base))
                            .child(div().text_base_tw().child(fl!("modal-modrinth-account-required-waiting-for-browser"))),
                    ),
            )
            .child(
                div()
                    .pt(px(24.))
                    .flex()
                    .gap(px(8.))
                    .child(
                        div().flex_1().child(
                            Button::new("sign-in-cancel")
                                .label(fl!("app-instance-add-server-cancel"))
                                .icon("x")
                                .kind(ButtonKind::Outlined(None))
                                .full_width()
                                .on_click(|_, _, cx| close_modal(cx)),
                        ),
                    )
                    .child(
                        div().flex_1().child(
                            Button::new("sign-in-reopen")
                                .label(fl!("modal-modrinth-account-required-open-browser-again-button"))
                                .icon("refresh-cw")
                                .full_width()
                                .on_click(move |_, _, cx| start_sign_in(provider, cx)),
                        ),
                    ),
            )
    }
}

/// Shows a sign-in failure in the general error modal, with a friendlier message.
fn show_error(provider: Provider, error: &anyhow::Error, cx: &mut App) {
    let title = match provider {
        Provider::Minecraft => "Unable to sign in to Minecraft",
        Provider::Modrinth { .. } => "Unable to sign in to Modrinth",
    };
    let retry: Option<std::rc::Rc<dyn Fn(&mut Window, &mut App)>> = match provider {
        Provider::Minecraft => Some(std::rc::Rc::new(move |_, cx: &mut App| start_sign_in(provider, cx))),
        Provider::Modrinth { .. } => None,
    };
    crate::ui::show_sign_in_error(title, error_message(error), error, retry, cx);
}

fn error_message(error: &anyhow::Error) -> String {
    let detail = minecraft_auth::sign_in_failure_reason(error).unwrap_or_else(|| format!("{error:#}"));
    match theseus::error_code(error) {
        "minecraft_auth_no_client_id" => detail,
        "minecraft_auth_no_xbox_profile" => {
            "This Microsoft account has no Xbox profile. Sign in at xbox.com once to create one, then try again.".into()
        }
        "minecraft_auth_underage" | "minecraft_auth_adult_verification" | "minecraft_auth_age_verification" => {
            "This Microsoft account needs an adult to add it to a Microsoft family before it can play.".into()
        }
        "minecraft_auth_region_unavailable" => "Xbox Live isn't available in this account's region.".into(),
        "minecraft_auth_banned" | "minecraft_auth_restricted" => "This Xbox account is banned or restricted.".into(),
        "minecraft_auth_terms_not_accepted" => {
            "This Microsoft account hasn't accepted the Xbox terms. Sign in at xbox.com to accept them, then try again.".into()
        }
        "minecraft_auth_no_profile" => {
            "This Microsoft account doesn't own Minecraft: Java Edition, or hasn't created a player profile yet.".into()
        }
        "minecraft_auth_rate_limited" => "Minecraft's servers are rate limiting sign-ins. Wait a few minutes and try again.".into(),
        "minecraft_auth_service_unavailable" => "Minecraft's sign-in service is unavailable. Try again later.".into(),
        "minecraft_auth_network" | "minecraft_auth_connection_refused" | "network_error" => {
            "Monolith couldn't reach the sign-in servers. Check your internet connection and try again.".into()
        }
        _ => detail,
    }
}

fn minecraft_head(id: &uuid::Uuid) -> AvatarSource {
    AvatarSource::Url(format!("https://mc-heads.net/avatar/{id}/128").into())
}

/// `avatarUrl` in `accounts-card.vue`: the locally rendered head of the equipped skin, then
/// that skin's head from mc-heads, then the account's.
fn selected_head(store: &Store, id: &uuid::Uuid) -> AvatarSource {
    match &store.equipped_head {
        Some((account, _, Some(path))) if account == id => AvatarSource::Path(path.clone()),
        Some((account, key, None)) if account == id => {
            AvatarSource::Url(format!("https://mc-heads.net/avatar/{key}/128").into())
        }
        _ => minecraft_head(id),
    }
}

thread_local! {
    static ACCOUNTS_CARD_BOUNDS: Cell<Option<Bounds<Pixels>>> = const { Cell::new(None) };
    static MODRINTH_BUTTON_BOUNDS: Cell<Option<Bounds<Pixels>>> = const { Cell::new(None) };
}

/// Records where the left rail's account button is, so its menu can open beside it.
pub fn track_modrinth_button() -> impl IntoElement {
    canvas(|bounds, _, _| MODRINTH_BUTTON_BOUNDS.set(Some(bounds)), |_, _, _, _| {}).absolute().top_0().left_0().size_full()
}

/// The sidebar's "Playing as" card (`accounts-card.vue`).
pub fn accounts_card(store: &Store, t: &Theme, _cx: &App) -> impl IntoElement {
    let Some(selected) = store.active_account() else {
        return div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .p(px(12.))
            .rounded(px(12.))
            .border_1()
            .border_color(t.surface_5)
            .bg(t.sidebar_button)
            .child(div().text_color(t.base).child(fl!("minecraft-account-not-signed-in")))
            .child(
                Button::new("mc-sign-in")
                    .label(fl!("minecraft-account-sign-in"))
                    .icon("log-in")
                    .kind(ButtonKind::Colored(ButtonColor::Brand))
                    .on_click(|_, window, cx| minecraft_sign_in(window, cx)),
            )
            .into_any_element();
    };

    let selected_id = selected.offline_profile.id;
    div()
        .id("mc-accounts")
        .relative()
        .flex()
        .items_center()
        .gap(px(8.))
        .w_full()
        .px(px(12.))
        .py(px(8.))
        .rounded(px(12.))
        .border_1()
        .border_color(t.surface_5)
        .bg(t.sidebar_button)
        .cursor_pointer()
        .hover(|s| s.bg(t.sidebar_border))
        .child(
            canvas(
                |bounds, _, _| ACCOUNTS_CARD_BOUNDS.set(Some(bounds)),
                |_, _, _, _| {},
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        )
        .child(Avatar::new(selected_head(store, &selected_id), px(36.)).radius(px(8.)))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(div().truncate().text_color(t.contrast).child(selected.offline_profile.name.clone()))
                .child(div().text_xs_tw().text_color(t.secondary).child(fl!("minecraft-account-label"))),
        )
        .child(icon_sized("chevron-down", px(20.), t.secondary))
        .on_click(move |_, _, cx| {
            let Some(bounds) = ACCOUNTS_CARD_BOUNDS.get() else { return };
            let items = minecraft_account_items(selected_id, cx);
            open_menu_at(bounds, Placement::Bottom { distance: px(8.), match_width: true }, items, cx);
        })
        .into_any_element()
}

fn minecraft_account_items(selected: uuid::Uuid, cx: &App) -> Vec<MenuItem> {
    let store = crate::shell::store(cx).read(cx);
    let mut items: Vec<MenuItem> = store
        .mc_accounts
        .iter()
        .map(|account| {
            let id = account.offline_profile.id;
            MenuItem::new(account.offline_profile.name.clone(), move |_, cx| {
                if id != selected {
                    update_accounts(minecraft_auth::set_default_user(id), cx);
                }
            })
            .avatar(minecraft_head(&id), px(24.), false)
            .checked(id == selected)
            .trailing("x", fl!("minecraft-account-remove-account"), |t| t.red, move |_, cx| {
                update_accounts(
                    async move {
                        minecraft_auth::remove_user(id).await?;
                        let users = minecraft_auth::users().await?;
                        if !users.iter().any(|user| user.active)
                            && let Some(first) = users.first()
                        {
                            minecraft_auth::set_default_user(first.offline_profile.id).await?;
                        }
                        Ok(())
                    },
                    cx,
                )
            })
        })
        .collect();
    items.push(MenuItem::Divider);
    items.push(MenuItem::new(fl!("minecraft-account-add-account"), |window, cx| minecraft_sign_in(window, cx)).icon("plus"));
    items
}

/// Runs an account change on the backend, then reloads what depends on it.
fn update_accounts(change: impl Future<Output = theseus::Result<()>> + Send + 'static, cx: &mut App) {
    let task = backend::run(async move { Ok(change.await?) });
    let store = crate::shell::store(cx);
    cx.spawn(async move |cx| {
        if let Err(error) = task.await {
            tracing::error!("Failed to update accounts: {error:#}");
        }
        let _ = store.update(cx, |store, cx| store.refresh_all(cx));
    })
    .detach();
}

fn switch_modrinth_account(user_id: String, cx: &mut App) {
    update_accounts(async move { mr_auth::set_active(&user_id).await }, cx);
}

/// The left rail's account button menu (`App.vue`), without the Modrinth+ upsell.
pub fn modrinth_account_menu(cx: &mut App) {
    let Some(trigger) = MODRINTH_BUTTON_BOUNDS.get() else { return };
    let store = crate::shell::store(cx).read(cx);
    let current = store.modrinth.as_ref().map(|creds| creds.user_id.clone());

    let mut switcher = Vec::new();
    for account in &store.mr_accounts {
        let id = account.user_id.clone();
        let user = store.mr_users.get(&id);
        let label = user.map_or_else(|| id.clone(), |user| user.username.clone());
        let selected = current.as_deref() == Some(id.as_str());
        let switch_id = id.clone();
        let mut item = MenuItem::new(label, move |_, cx| {
            if !selected {
                switch_modrinth_account(switch_id.clone(), cx);
            }
        })
        .avatar(AvatarSource::from_icon(user.and_then(|user| user.avatar_url.as_deref())), px(20.), true)
        .checked(selected)
        .trailing("x", fl!("minecraft-account-remove-account"), |t| t.red, move |_, cx| {
            let id = id.clone();
            update_accounts(async move { mr_auth::remove_user(&id).await }, cx)
        });
        match user.map(|user| user.role.as_str()) {
            Some("admin") => item = item.badge("modrinth", fl!("user-role-modrinth-team"), |t| t.green),
            Some("moderator") => item = item.badge("scale", fl!("external-files-permissions-card-updated-by-moderator"), |t| t.orange),
            _ => {}
        }
        switcher.push(item);
    }
    switcher.push(MenuItem::Divider);
    switcher.push(
        MenuItem::new(fl!("minecraft-account-add-account"), |_, cx| {
            start_sign_in(Provider::Modrinth { flow: mr_auth::ModrinthAuthFlow::SignIn, add_account: true }, cx)
        })
        .icon("plus"),
    );

    let items = match store.modrinth_user() {
        Some(user) => {
            let username = user.username.clone();
            vec![
                MenuItem::new(fl!("app-nav-view-profile"), move |_, cx| crate::shell::navigate(crate::router::Route::user(&username), cx))
                    .icon("user"),
                MenuItem::new(fl!("friends-action-add-friend"), |window, cx| crate::pages::friends::open_add_friend_modal(window, cx))
                    .icon("user-plus"),
                MenuItem::Divider,
                MenuItem::submenu(fl!("button-switch-account"), switcher).icon("arrow-left-right"),
                MenuItem::new(fl!("button-sign-out"), |_, cx| update_accounts(mr_auth::logout(), cx)).icon("log-out").tone(|t| t.red),
            ]
        }
        None => switcher,
    };

    open_menu_at(trigger, Placement::RightEnd { distance: px(4.) }, items, cx);
}

/// The 32px circular avatar the left rail shows once signed in to Modrinth.
pub fn modrinth_avatar(store: &Store) -> Option<impl IntoElement + use<>> {
    let user = store.modrinth_user()?;
    Some(Avatar::new(AvatarSource::from_icon(user.avatar_url.as_deref()), px(32.)).circle().tint_by(user.id.clone()))
}
