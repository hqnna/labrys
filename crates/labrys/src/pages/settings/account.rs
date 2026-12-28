//! The settings modal's Profile and Social tabs: `profile-settings.vue` wrapping
//! `AccountProfileSettings.vue`, and `social-settings.vue` wrapping `AccountSocialSettings.vue`.
//! The Modrinth Hosting invite preference and restriction are left out.

use std::path::PathBuf;
use std::time::Duration;

use futures::FutureExt as _;
use futures::future::Shared;
use gpui::{
    AnyElement, App, AppContext as _, AsyncApp, Context, Entity, Focusable as _, FontWeight, HighlightStyle,
    InteractiveElement, InteractiveText, IntoElement, ParentElement, PathPromptOptions, Render, SharedString,
    StatefulInteractiveElement as _, Styled, StyledText, Subscription, Task, UnderlineStyle, WeakEntity, Window,
    div, prelude::FluentBuilder as _, px,
};
use serde_json::{Value, json};
use theseus::data::{CacheBehaviour, User};

use crate::router::Route;
use crate::store::Store;
use crate::theme::{ActiveTheme as _, Theme};
use crate::ui::{
    Avatar, AvatarSource, Button, ButtonColor, ButtonKind, ButtonSize, SegmentedControl, TextArea, TextAreaEvent,
    Toast, ToastKind, close_modal, icon_sized, notify, spinner,
};

const BIO_MAX_LENGTH: usize = 160;
/// Labrinth's `max_user_icon_size` global (2 MiB).
const MAX_USER_ICON_SIZE: u64 = 2 * 1024 * 1024;
const SITE_URL: &str = "https://modrinth.com";

/// `EmptyState.vue` with the sign-in action, shown on both tabs while signed out.
pub(super) fn signed_out(social: bool, cx: &App) -> AnyElement {
    let t = cx.theme();
    let (icon, description) = if social {
        (
            "messages-square",
            fl!("settings-social-sign-in-required-description"),
        )
    } else {
        ("circle-user", fl!("settings-profile-sign-in-required-description"))
    };
    div()
        .relative()
        .mx_auto()
        .w_full()
        .max_w(px(448.))
        .flex()
        .flex_col()
        .items_center()
        .px(px(16.))
        .pt(px(160.))
        .pb(px(63.))
        .child(crate::pages::home::dot_pattern(px(-31.)))
        .child(icon_sized(icon, px(72.), t.base))
        .child(
            div()
                .mt(px(24.))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(8.))
                .child(crate::ui::heading(fl!("settings-social-sign-in-required-title"), cx))
                .child(
                    div()
                        .text_size(px(16.))
                        .line_height(px(24.))
                        .text_color(t.base)
                        .text_center()
                        .child(description),
                ),
        )
        .child(
            div().mt(px(24.)).flex().justify_center().child(
                Button::new("settings-sign-in")
                    .label(fl!("app-instance-share-sign-in-button"))
                    .icon("log-in")
                    .kind(ButtonKind::Colored(ButtonColor::Brand))
                    .size(ButtonSize::Xl)
                    .on_click(|_, window, cx| crate::pages::accounts::modrinth_sign_in(window, cx)),
            ),
        )
        .into_any_element()
}

/// `h2.text-lg.font-semibold.text-contrast`.
fn title(text: impl Into<SharedString>, t: &Theme) -> gpui::Div {
    div()
        .text_size(px(18.))
        .line_height(px(28.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(t.contrast)
        .child(text.into())
}

fn secondary(text: impl Into<SharedString>, t: &Theme) -> gpui::Div {
    div().text_color(t.secondary).child(text.into())
}

/// The signed-in Modrinth user, as the original's `auth.user`.
#[derive(Clone)]
struct AuthUser {
    id: String,
    username: String,
    bio: String,
    avatar_url: Option<String>,
}

impl From<&User> for AuthUser {
    fn from(user: &User) -> Self {
        Self {
            id: user.id.clone(),
            username: user.username.clone(),
            bio: user.bio.clone().unwrap_or_default(),
            avatar_url: user.avatar_url.clone(),
        }
    }
}

/// `getAuthenticatedUser`: the user's current profile. The cached copy is refetched too, so
/// `Store::refresh_accounts` shows the change everywhere else.
async fn fetch_auth_user(id: String) -> theseus::Result<AuthUser> {
    let profile = theseus::users::get_user_profile(&id).await?;
    if let Err(error) = theseus::cache::get_user(&id, Some(CacheBehaviour::Bypass)).await {
        tracing::warn!("Failed to refresh the cached Modrinth profile: {error:#}");
    }
    let text = |key: &str| profile.get(key).and_then(Value::as_str).map(str::to_string);
    Ok(AuthUser {
        id: text("id").unwrap_or(id),
        username: text("username").unwrap_or_default(),
        bio: text("bio").unwrap_or_default(),
        avatar_url: text("avatar_url").filter(|url| !url.is_empty()),
    })
}

fn current_user(store: &Entity<Store>, cx: &App) -> Option<AuthUser> {
    store.read(cx).modrinth_user().map(AuthUser::from)
}

fn refresh_store(store: &Entity<Store>, cx: &mut AsyncApp) {
    let _ = store.update(cx, |store, cx| store.refresh_accounts(cx));
}

/// `notifySaveError`.
fn notify_save_error(error: &anyhow::Error, cx: &mut App) {
    tracing::error!("{error:#}");
    notify(cx, Toast::new(ToastKind::Error, fl!("settings-profile-save-error")).text(error.to_string()));
}

/// A profile change waiting in the save queue.
enum ProfileSave {
    Bio(String),
    Avatar { path: PathBuf, bytes: Vec<u8>, extension: &'static str },
    RemoveAvatar { previous: Option<String> },
}

/// `AccountProfileSettings.vue` with the app's `changeUsername` (opens the website), so the
/// username is not edited here.
pub struct ProfileSettings {
    weak: WeakEntity<Self>,
    store: Entity<Store>,
    user_id: Option<String>,
    username: String,
    saved_bio: String,
    bio: Entity<TextArea>,
    avatar_url: Option<String>,
    preview: Option<PathBuf>,
    avatar_saving: bool,
    active_saves: usize,
    /// The last queued save; each save waits for the one before it (`profileSaveQueue`).
    queue: Option<Shared<Task<()>>>,
    save_pending: bool,
    debounce: Option<Task<()>>,
    refreshing: bool,
    refresh_cooldown: bool,
    cooldown: Option<Task<()>>,
    /// Set while the bio is filled from the user, so it isn't treated as an edit.
    syncing: bool,
    hovered_link: Option<usize>,
    _subscriptions: Vec<Subscription>,
}

impl ProfileSettings {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let store = crate::shell::store(cx);
        let bio = cx.new(|cx| TextArea::new("", cx));
        let subscriptions = vec![
            cx.subscribe(&bio, |this, _, event: &TextAreaEvent, cx| {
                if matches!(event, TextAreaEvent::Changed) && !this.syncing {
                    this.bio_changed(cx);
                }
            }),
            cx.observe(&store, |this, store, cx| {
                let user = current_user(&store, cx);
                if user.as_ref().map(|u| &u.id) != this.user_id.as_ref() {
                    this.sync_from_user(user, cx);
                }
            }),
        ];
        // `onBeforeUnmount`: a debounced bio edit is still saved when the tab closes.
        cx.on_release(|this: &mut Self, cx| this.flush(cx)).detach();
        let mut this = Self {
            weak: cx.entity().downgrade(),
            store: store.clone(),
            user_id: None,
            username: String::new(),
            saved_bio: String::new(),
            bio,
            avatar_url: None,
            preview: None,
            avatar_saving: false,
            active_saves: 0,
            queue: None,
            save_pending: false,
            debounce: None,
            refreshing: false,
            refresh_cooldown: false,
            cooldown: None,
            syncing: false,
            hovered_link: None,
            _subscriptions: subscriptions,
        };
        let user = current_user(&store, cx);
        this.sync_from_user(user, cx);
        this
    }

    fn sync_from_user(&mut self, user: Option<AuthUser>, cx: &mut Context<Self>) {
        self.preview = None;
        self.user_id = user.as_ref().map(|u| u.id.clone());
        self.username = user.as_ref().map(|u| u.username.clone()).unwrap_or_default();
        self.saved_bio = user.as_ref().map(|u| u.bio.clone()).unwrap_or_default();
        self.avatar_url = user.and_then(|u| u.avatar_url);
        let bio = self.saved_bio.clone();
        self.set_bio(bio, cx);
        cx.notify();
    }

    fn set_bio(&mut self, text: String, cx: &mut Context<Self>) {
        self.syncing = true;
        self.bio.update(cx, |area, cx| area.set_text(text, cx));
        self.syncing = false;
    }

    fn bio_text(&self, cx: &App) -> String {
        self.bio.read(cx).text().to_string()
    }

    fn bio_valid(bio: &str) -> bool {
        bio.encode_utf16().count() <= BIO_MAX_LENGTH
    }

    fn has_unsaved(&self, cx: &App) -> bool {
        self.bio_text(cx) != self.saved_bio
    }

    fn bio_changed(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        if !self.has_unsaved(cx) {
            return;
        }
        self.save_pending = true;
        self.debounce = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(500)).await;
            let _ = this.update(cx, |this, cx| this.flush(cx));
        }));
    }

    /// `flushProfileFieldsSave` + `saveProfileFields`: saves the bio when it changed and is valid.
    fn flush(&mut self, cx: &mut App) {
        if !self.save_pending {
            return;
        }
        self.save_pending = false;
        self.debounce = None;
        let bio = self.bio.read(cx).text().to_string();
        if Self::bio_valid(&bio) && bio != self.saved_bio {
            self.queue(ProfileSave::Bio(bio), cx);
        }
    }

    /// `queueProfileSave`.
    fn queue(&mut self, save: ProfileSave, cx: &mut App) {
        let Some(user_id) = self.user_id.clone() else { return };
        self.active_saves += 1;
        let previous = self.queue.take();
        let weak = self.weak.clone();
        let store = self.store.clone();
        let task = cx
            .spawn(async move |cx| {
                if let Some(previous) = previous {
                    previous.await;
                }
                run_save(save, user_id, &weak, &store, cx).await;
                let _ = weak.update(cx, |this, cx| {
                    this.active_saves -= 1;
                    cx.notify();
                });
            })
            .shared();
        cx.foreground_executor().spawn(task.clone()).detach();
        self.queue = Some(task);
    }

    fn pick_avatar(&mut self, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: None });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            let read_path = path.clone();
            let bytes = cx.background_executor().spawn(async move { std::fs::read(read_path) }).await;
            let _ = this.update(cx, |this, cx| match bytes {
                Ok(bytes) => this.upload_avatar(path, bytes, cx),
                Err(error) => notify_save_error(&error.into(), cx),
            });
        })
        .detach();
    }

    /// `FileButton`'s size check, then `uploadAvatar`.
    fn upload_avatar(&mut self, path: PathBuf, bytes: Vec<u8>, cx: &mut Context<Self>) {
        if self.user_id.is_none() {
            return;
        }
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if bytes.len() as u64 > MAX_USER_ICON_SIZE {
            notify(
                cx,
                Toast::new(ToastKind::Error, fl!("file-button-file-too-large-title")).text(fl!(
                    "file-button-file-too-large-description",
                    filename = name.clone(),
                    maxSize = crate::i18n::format_bytes(MAX_USER_ICON_SIZE, 2)
                )),
            );
            return;
        }
        let extension = match path.extension().map(|e| e.to_string_lossy().to_lowercase()).as_deref() {
            Some("png") => "png",
            Some("jpg" | "jpeg") => "jpeg",
            Some("gif") => "gif",
            Some("webp") => "webp",
            _ => {
                notify_save_error(&anyhow::anyhow!("The selected image does not have a valid file type."), cx);
                return;
            }
        };
        self.preview = Some(path.clone());
        self.avatar_saving = true;
        self.queue(ProfileSave::Avatar { path, bytes, extension }, cx);
        cx.notify();
    }

    /// `removeAvatar`.
    fn remove_avatar(&mut self, cx: &mut Context<Self>) {
        if self.user_id.is_none() {
            return;
        }
        let previous = self.avatar_url.take();
        self.preview = None;
        self.avatar_saving = true;
        self.queue(ProfileSave::RemoveAvatar { previous }, cx);
        cx.notify();
    }

    fn can_refresh(&self, cx: &App) -> bool {
        !self.refreshing && !self.refresh_cooldown && self.active_saves == 0 && !self.has_unsaved(cx)
    }

    /// `refreshProfile`, then a 30 second cooldown.
    fn refresh_profile(&mut self, cx: &mut Context<Self>) {
        let Some(user_id) = self.user_id.clone() else { return };
        if !self.can_refresh(cx) {
            return;
        }
        self.refreshing = true;
        cx.notify();
        let task = crate::backend::run(fetch_auth_user(user_id));
        let store = self.store.clone();
        cx.spawn(async move |this, cx| {
            let result = task.await;
            if result.is_ok() {
                refresh_store(&store, cx);
            }
            let _ = this.update(cx, |this, cx| {
                this.refreshing = false;
                match result {
                    Ok(user) => {
                        this.sync_from_user(Some(user), cx);
                        this.refresh_cooldown = true;
                        this.cooldown = Some(cx.spawn(async move |this, cx| {
                            cx.background_executor().timer(Duration::from_secs(30)).await;
                            let _ = this.update(cx, |this, cx| {
                                this.refresh_cooldown = false;
                                cx.notify();
                            });
                        }));
                    }
                    Err(error) => {
                        tracing::error!("{error:#}");
                        notify(
                            cx,
                            Toast::new(ToastKind::Error, fl!("settings-profile-save-error"))
                                .text(fl!("settings-profile-save-error-description")),
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The public-information note, linking to the user page and the API docs.
    fn description(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme().clone();
        let text = fl!("labrys-settings-account-your-profile-information-is-publicly-viewable");
        let links = [fl!("labrys-settings-account-viewable-on-modrinth"), fl!("labrys-settings-account-modrinth-api")]
            .map(|link| text.find(&link).map(|i| i..i + link.len()).unwrap_or_default());
        let highlights = links.iter().enumerate().map(|(i, range)| {
            let underline = (self.hovered_link == Some(i))
                .then(|| UnderlineStyle { thickness: px(1.), color: Some(t.link), wavy: false });
            (range.clone(), HighlightStyle { color: Some(t.link), underline, ..Default::default() })
        });
        let styled = StyledText::new(text).with_highlights(highlights.collect::<Vec<_>>());
        let username = self.username.clone();
        let weak = self.weak.clone();
        div()
            .text_color(t.secondary)
            .child(
                InteractiveText::new("profile-public-information", styled)
                    .on_click(links.to_vec(), move |index, _, cx| {
                        if index == 0 {
                            close_modal(cx);
                            crate::shell::navigate(Route::user(&username), cx);
                        } else {
                            cx.open_url("https://docs.modrinth.com/");
                        }
                    })
                    .on_hover(move |index, _, _, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            if this.hovered_link != index {
                                this.hovered_link = index;
                                cx.notify();
                            }
                        });
                    }),
            )
            .into_any_element()
    }
}

/// Runs one queued save and refreshes the signed-in user afterwards (`refreshAuthUser`).
async fn run_save(save: ProfileSave, user_id: String, weak: &WeakEntity<ProfileSettings>, store: &Entity<Store>, cx: &mut AsyncApp) {
    let id = user_id.clone();
    match save {
        ProfileSave::Bio(bio) => {
            let patch = bio.clone();
            let saved = crate::backend::run(async move { theseus::users::patch_user(&id, json!({ "bio": patch })).await }).await;
            if let Err(error) = saved {
                let _ = weak.update(cx, |this, cx| {
                    if this.bio_text(cx) == bio {
                        let saved_bio = this.saved_bio.clone();
                        this.set_bio(saved_bio, cx);
                    }
                    cx.notify();
                });
                cx.update(|cx| notify_save_error(&error, cx));
                return;
            }
            let _ = weak.update(cx, |this, _| this.saved_bio = bio);
            match crate::backend::run(fetch_auth_user(user_id)).await {
                Ok(_) => refresh_store(store, cx),
                Err(error) => cx.update(|cx| notify_save_error(&error, cx)),
            }
        }
        ProfileSave::Avatar { path, bytes, extension } => {
            let result = crate::backend::run(async move {
                theseus::users::change_user_avatar(&id, bytes.into(), extension).await?;
                fetch_auth_user(id).await
            })
            .await;
            if result.is_ok() {
                refresh_store(store, cx);
            }
            let _ = weak.update(cx, |this, cx| {
                match result {
                    Ok(user) => this.avatar_url = user.avatar_url,
                    Err(error) => notify_save_error(&error, cx),
                }
                if this.preview.as_ref() == Some(&path) {
                    this.preview = None;
                }
                this.avatar_saving = false;
                cx.notify();
            });
        }
        ProfileSave::RemoveAvatar { previous } => {
            let result = crate::backend::run(async move {
                theseus::users::delete_user_avatar(&id).await?;
                fetch_auth_user(id).await
            })
            .await;
            if result.is_ok() {
                refresh_store(store, cx);
            }
            let _ = weak.update(cx, |this, cx| {
                match result {
                    Ok(user) => this.avatar_url = user.avatar_url,
                    Err(error) => {
                        this.avatar_url = previous;
                        notify_save_error(&error, cx);
                    }
                }
                this.avatar_saving = false;
                cx.notify();
            });
        }
    }
}

impl Render for ProfileSettings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let displayed = match (&self.preview, &self.avatar_url) {
            (Some(path), _) => AvatarSource::Path(path.clone()),
            (None, Some(url)) => AvatarSource::Url(url.clone().into()),
            (None, None) => AvatarSource::None,
        };
        let has_avatar = !matches!(displayed, AvatarSource::None);
        let bio = self.bio_text(cx);
        let bio_valid = Self::bio_valid(&bio);
        let focused = self.bio.focus_handle(cx).is_focused(window);

        let picture = div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(title(fl!("settings-profile-profile-picture-title"), &t))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(16.))
                    .child(Avatar::new(displayed, px(96.)).circle())
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .child(
                                Button::new("profile-upload-avatar")
                                    .label(fl!("button-upload-image"))
                                    .icon("upload")
                                    .disabled(self.avatar_saving)
                                    .on_click(cx.listener(|this, _, _, cx| this.pick_avatar(cx))),
                            )
                            .when(has_avatar, |el| {
                                el.child(
                                    Button::new("profile-remove-avatar")
                                        .label(fl!("button-remove-image"))
                                        .icon("trash")
                                        .disabled(self.avatar_saving)
                                        .on_click(cx.listener(|this, _, _, cx| this.remove_avatar(cx))),
                                )
                            }),
                    ),
            );

        let username = div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(title(fl!("label-username"), &t))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(8.))
                    .child(
                        Button::new("profile-change-username")
                            .label(fl!("settings-profile-username-change"))
                            .icon("user-pen")
                            .on_click(|_, _, cx| cx.open_url(&format!("{SITE_URL}/settings/profile"))),
                    )
                    .child(
                        Button::new("profile-refresh")
                            .label(fl!("settings-profile-refresh"))
                            .icon("refresh-cw")
                            .disabled(!self.can_refresh(cx))
                            .on_click(cx.listener(|this, _, _, cx| this.refresh_profile(cx))),
                    ),
            );

        let bio_field = div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(title(fl!("settings-profile-bio-title"), &t))
            .child(
                div()
                    .id("profile-bio")
                    .w_full()
                    .max_w(px(576.))
                    .h(px(90.))
                    .px(px(12.))
                    .py(px(8.))
                    .rounded(px(12.))
                    .border_1()
                    .font_weight(FontWeight::MEDIUM)
                    .map(|el| {
                        if bio_valid {
                            el.border_color(t.surface_5).bg(t.surface_4)
                        } else {
                            el.border_color(t.red).bg(t.red_highlight)
                        }
                    })
                    .when(focused, |el| el.shadow(vec![crate::ui::ring(t.brand_shadow, false)]))
                    .child(self.bio.clone()),
            )
            .child(
                div()
                    .text_color(if bio_valid { t.secondary } else { t.red })
                    .child(format!("{}/{BIO_MAX_LENGTH}", bio.encode_utf16().count())),
            )
            .child(secondary(fl!("settings-profile-bio-description"), &t));

        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(self.description(cx))
            .child(div().h(px(1.)).w_full().bg(t.divider))
            .child(div().flex().flex_col().gap(px(24.)).child(picture).child(username).child(bio_field))
    }
}

/// A social preference: its key in `preferences.social`, values, and labels.
#[derive(Clone, Copy)]
struct SocialPreference {
    key: &'static str,
    title: fn() -> String,
    description: fn() -> String,
    options: &'static [(&'static str, fn() -> String)],
    default: &'static str,
}

const SOCIAL_PREFERENCES: [SocialPreference; 3] = [
    SocialPreference {
        key: "friend_privacy",
        title: || fl!("settings-social-friend-requests-title"),
        description: || fl!("settings-social-friend-requests-description"),
        options: &[("everyone", || fl!("settings-social-interaction-source-everyone")), ("mutual", || fl!("settings-social-interaction-source-friends-of-friends")), ("none", || fl!("settings-social-interaction-source-no-one"))],
        default: "everyone",
    },
    SocialPreference {
        key: "activity_privacy",
        title: || fl!("settings-social-activity-status-title"),
        description: || fl!("settings-social-activity-status-description"),
        options: &[("friends", || fl!("settings-social-interaction-source-friends")), ("none", || fl!("settings-social-interaction-source-no-one"))],
        default: "friends",
    },
    SocialPreference {
        key: "shared_instances_privacy",
        title: || fl!("settings-social-shared-instance-invites-title"),
        description: || fl!("settings-social-shared-instance-invites-description"),
        options: &[("everyone", || fl!("settings-social-interaction-source-everyone")), ("friends", || fl!("settings-social-interaction-source-friends")), ("none", || fl!("settings-social-interaction-source-no-one"))],
        default: "everyone",
    },
];

/// `AccountSocialSettings.vue`: who can interact with you, and the blocked users table.
pub struct SocialSettings {
    user_id: Option<String>,
    preferences: Option<Value>,
    preferences_loading: bool,
    saving: bool,
    /// The selected value of each `SOCIAL_PREFERENCES` entry.
    values: [&'static str; 3],
    blocked: Vec<User>,
    blocked_loading: bool,
    load_error: bool,
    unblocking: Option<String>,
    _subscriptions: Vec<Subscription>,
}

impl SocialSettings {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let store = crate::shell::store(cx);
        let subscriptions = vec![cx.observe(&store, |this, store, cx| {
            let user_id = store.read(cx).modrinth.as_ref().map(|c| c.user_id.clone());
            if user_id != this.user_id {
                this.user_id = user_id;
                this.load(cx);
            }
        })];
        let mut this = Self {
            user_id: store.read(cx).modrinth.as_ref().map(|c| c.user_id.clone()),
            preferences: None,
            preferences_loading: false,
            saving: false,
            values: SOCIAL_PREFERENCES.map(|p| p.default),
            blocked: Vec::new(),
            blocked_loading: false,
            load_error: false,
            unblocking: None,
            _subscriptions: subscriptions,
        };
        this.load(cx);
        this
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        self.preferences = None;
        self.blocked.clear();
        let Some(user_id) = self.user_id.clone() else {
            cx.notify();
            return;
        };
        self.preferences_loading = true;
        let task = crate::backend::run(async move { theseus::users::get_user_preferences(&user_id).await });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.preferences_loading = false;
                match result {
                    Ok(preferences) => this.set_preferences(preferences),
                    Err(error) => tracing::error!("Failed to load user preferences: {error:#}"),
                }
                cx.notify();
            });
        })
        .detach();
        self.load_blocked(cx);
    }

    /// Mirrors loaded preferences into the controls, unless a change is being saved.
    fn set_preferences(&mut self, preferences: Value) {
        if !self.saving {
            for (i, preference) in SOCIAL_PREFERENCES.iter().enumerate() {
                let value = preferences["social"][preference.key].as_str();
                self.values[i] = preference
                    .options
                    .iter()
                    .map(|(value, _)| *value)
                    .find(|v| Some(*v) == value)
                    .unwrap_or(preference.default);
            }
        }
        self.preferences = Some(preferences);
    }

    /// The blocked user IDs, then their profiles via `get_user_many`, in block order.
    fn load_blocked(&mut self, cx: &mut Context<Self>) {
        self.blocked_loading = true;
        self.load_error = false;
        cx.notify();
        let task = crate::backend::run(async {
            let ids = theseus::users::get_blocked_users().await?;
            if ids.is_empty() {
                return Ok(Vec::new());
            }
            let refs: Vec<&str> = ids.iter().map(String::as_str).collect();
            let users = theseus::cache::get_user_many(&refs, None).await?;
            Ok(ids.iter().filter_map(|id| users.iter().find(|u| &u.id == id).cloned()).collect())
        });
        cx.spawn(async move |this, cx| {
            let result: theseus::Result<Vec<User>> = task.await;
            let _ = this.update(cx, |this, cx| {
                this.blocked_loading = false;
                match result {
                    Ok(users) => this.blocked = users,
                    Err(error) => {
                        tracing::error!("Failed to load blocked users: {error:#}");
                        this.load_error = true;
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `updateSocialPreference`: optimistic, reverted with the provider's warning on failure.
    fn set_preference(&mut self, index: usize, value: &'static str, cx: &mut Context<Self>) {
        let Some(user_id) = self.user_id.clone() else { return };
        if self.values[index] == value || self.saving {
            return;
        }
        let previous = self.values[index];
        self.values[index] = value;
        self.saving = true;
        cx.notify();
        let patch = json!({ "social": { SOCIAL_PREFERENCES[index].key: value } });
        let task = crate::backend::run(async move { theseus::users::patch_user_preferences(&user_id, patch).await });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.saving = false;
                match result {
                    Ok(preferences) => this.set_preferences(preferences),
                    Err(error) => {
                        tracing::error!("Failed to update user preferences: {error:#}");
                        this.values[index] = previous;
                        notify(
                            cx,
                            Toast::new(ToastKind::Warning, fl!("settings-preferences-update-failed-title"))
                                .text(fl!("settings-preferences-update-failed-description")),
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn unblock(&mut self, user_id: String, cx: &mut Context<Self>) {
        if self.unblocking.is_some() {
            return;
        }
        self.unblocking = Some(user_id.clone());
        cx.notify();
        let id = user_id.clone();
        let task = crate::backend::run(async move { theseus::users::unblock_user(&id).await });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.unblocking = None;
                match result {
                    Ok(()) => this.blocked.retain(|u| u.id != user_id),
                    Err(error) => {
                        tracing::error!("Failed to unblock user: {error:#}");
                        notify(
                            cx,
                            Toast::new(ToastKind::Error, fl!("settings-social-blocked-users-unblock-error"))
                                .text(fl!("settings-social-blocked-users-unblock-error-description")),
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn preference(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme().clone();
        let preference = SOCIAL_PREFERENCES[index];
        let disabled = self.preferences_loading || self.saving || self.preferences.is_none();
        let tooltip = if self.preferences_loading {
            fl!("settings-social-interaction-source-loading")
        } else if self.saving {
            fl!("settings-social-interaction-source-saving")
        } else {
            fl!("settings-social-interaction-source-unavailable")
        };
        let selected = preference.options.iter().position(|(value, _)| *value == self.values[index]);
        let labels = preference.options.iter().map(|(_, label)| SharedString::from(label())).collect();
        let mut control = SegmentedControl::new(("social-preference", index), labels, selected);
        if disabled {
            control = control.disabled_items((0..preference.options.len()).collect(), tooltip);
        }
        let weak = cx.entity().downgrade();
        let control = control.on_select(move |option, _, cx| {
            let value = preference.options[option].0;
            let _ = weak.update(cx, |this, cx| this.set_preference(index, value, cx));
        });
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(title((preference.title)(), &t))
            .child(div().flex().child(control))
            .child(secondary((preference.description)(), &t))
            .into_any_element()
    }

    /// The `Table` of blocked users, or its empty state.
    fn table(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme().clone();
        let header = div()
            .flex()
            .items_center()
            .h(px(48.))
            .pl(px(16.))
            .pr(px(16.))
            .bg(t.surface_3)
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(t.base)
            .child(div().flex_1().min_w_0().pr(px(8.)).truncate().child(fl!("settings-social-blocked-users-column-user")))
            .child(div().w(px(112.)).flex().justify_end().child(fl!("settings-social-blocked-users-column-actions")));
        let body = if self.blocked.is_empty() {
            let content = if self.blocked_loading {
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(spinner("blocked-users-loading", px(20.), t.secondary))
                    .child(fl!("settings-social-blocked-users-loading"))
                    .into_any_element()
            } else if self.load_error {
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(12.))
                    .child(fl!("settings-social-blocked-users-load-error"))
                    .child(
                        Button::new("blocked-users-retry")
                            .label(fl!("app-settings-synced-options-game-settings-retry"))
                            .kind(ButtonKind::Outlined(None))
                            .on_click(cx.listener(|this, _, _, cx| this.load_blocked(cx))),
                    )
                    .into_any_element()
            } else {
                div().child(fl!("settings-social-blocked-users-empty")).into_any_element()
            };
            div()
                .flex()
                .items_center()
                .justify_center()
                .h(px(160.))
                .px(px(16.))
                .text_center()
                .text_color(t.secondary)
                .bg(t.surface_2)
                .border_t_1()
                .border_color(t.surface_4)
                .child(content)
                .into_any_element()
        } else {
            let busy = self.unblocking.is_some();
            div()
                .children(self.blocked.iter().enumerate().map(|(i, user)| {
                    let id = user.id.clone();
                    let unblocking = self.unblocking.as_deref() == Some(user.id.as_str());
                    let mut unblock = Button::new(("unblock-user", i))
                        .label(fl!("settings-social-blocked-users-unblock"))
                        .kind(ButtonKind::Outlined(None))
                        .disabled(busy)
                        .on_click(cx.listener(move |this, _, _, cx| this.unblock(id.clone(), cx)));
                    if unblocking {
                        unblock = unblock.custom(spinner(("unblock-spinner", i), px(20.), t.base));
                    }
                    div()
                        .flex()
                        .items_center()
                        .h(px(56.))
                        .pl(px(16.))
                        .pr(px(16.))
                        .bg(if i % 2 == 0 { t.surface_2 } else { t.surface_1_5 })
                        .border_t_1()
                        .border_color(t.surface_4)
                        .text_color(t.secondary)
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .pr(px(8.))
                                .flex()
                                .items_center()
                                .gap(px(12.))
                                .child(
                                    Avatar::new(AvatarSource::from_icon(user.avatar_url.as_deref()), px(32.))
                                        .circle()
                                        .tint_by(user.username.clone()),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .min_w_0()
                                        .child(
                                            div()
                                                .truncate()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(t.contrast)
                                                .child(user.name.clone().unwrap_or_else(|| user.username.clone())),
                                        )
                                        .when(user.name.is_some(), |el| {
                                            el.child(
                                                div()
                                                    .truncate()
                                                    .text_size(px(14.))
                                                    .text_color(t.secondary)
                                                    .child(user.username.clone()),
                                            )
                                        }),
                                ),
                        )
                        .child(div().w(px(112.)).flex().justify_end().child(unblock))
                }))
                .into_any_element()
        };
        div()
            .rounded(px(16.))
            .border_1()
            .border_color(t.surface_4)
            .overflow_hidden()
            .child(crate::ui::with_scrollbar(
                div().id("blocked-users").max_h(px(328.)).overflow_y_scroll().child(header).child(body),
                "blocked-users-scrollbar",
                None,
                crate::ui::ScrollbarStyle::Native,
                window,
                cx,
            ))
            .into_any_element()
    }
}

impl Render for SocialSettings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let bullet = |text: String| {
            div()
                .flex()
                .child(div().w(px(20.)).flex_none().flex().justify_center().child("•"))
                .child(text)
        };
        div()
            .flex()
            .flex_col()
            .gap(px(32.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(24.))
                    .children((0..SOCIAL_PREFERENCES.len()).map(|i| self.preference(i, cx))),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(title(fl!("settings-social-blocked-users-title"), &t))
                            .child(secondary(fl!("settings-social-blocked-users-description"), &t))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.))
                                    .text_color(t.secondary)
                                    .child(bullet(fl!("settings-social-blocked-users-restriction-friend-requests")))
                                    .child(bullet(fl!("settings-social-blocked-users-restriction-shared-instances"))),
                            ),
                    )
                    .child(self.table(window, cx)),
            )
    }
}
