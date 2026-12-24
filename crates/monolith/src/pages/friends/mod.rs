//! The sidebar Friends section (`features/friends/friends-list/*`): the header with its inline
//! add row, the friend search, collapsible Requests / Playing / Online / Offline / Sent groups,
//! the hover profile card and the "Friend actions" context menu.

mod add;

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use chrono::{DateTime, Utc};
use gpui::{
    Anchor, Animation, AnimationExt as _, AnyElement, App, AppContext as _, Bounds, Context, Entity,
    FontWeight, Global, HighlightStyle, InteractiveElement, InteractiveText, IntoElement,
    MouseButton, ParentElement, PathBuilder, Pixels, Render, SharedString,
    StatefulInteractiveElement, Styled, StyledText, Window, anchored, canvas, deferred, div, point,
    prelude::FluentBuilder as _, px,
};
use theseus::data::{User, UserFriend, UserStatus};

pub use self::add::open_add_friend_modal;
use self::add::{AddFriendsRow, AddRowEvent};
use crate::router::Route;
use crate::store::Store;
use crate::theme::{ActiveTheme as _, Theme};
use crate::ui::{
    Avatar, AvatarSource, Button, ButtonColor, ButtonKind, ButtonSize, InputEvent, MenuItem,
    TextInput, TextSize as _, icon_sized, open_menu, relative_time,
};

/// How long the pointer rests on a row before its profile card opens.
const CARD_OPEN_DELAY: Duration = Duration::from_millis(400);
const CARD_CLOSE_DELAY: Duration = Duration::from_millis(200);
/// A section's list scrolls past `max-h-[14.625rem]`.
const SECTION_MAX_HEIGHT: Pixels = px(234.);

/// A friendship joined with the friend's profile and live status (`FriendWithUserData`).
#[derive(Clone, Debug)]
pub struct Friend {
    pub id: String,
    pub friend_id: String,
    /// The instance the friend is playing.
    pub status: Option<String>,
    pub last_updated: Option<DateTime<Utc>>,
    pub last_seen: Option<DateTime<Utc>>,
    pub created: DateTime<Utc>,
    pub username: String,
    pub accepted: bool,
    pub online: bool,
    pub avatar: Option<String>,
    pub bio: Option<String>,
    pub joined: Option<DateTime<Utc>>,
}

impl Friend {
    fn key(&self) -> String {
        normalize(&self.username)
    }

    /// The other user's ID (`getFriendUserId`).
    fn user_id(&self, me: &str) -> String {
        if self.id == me { self.friend_id.clone() } else { self.id.clone() }
    }

    fn matches(&self, id: &str, username: &str, me: &str) -> bool {
        normalize(&self.user_id(me)) == normalize(id) || normalize(&self.username) == normalize(username)
    }

    fn apply_statuses(&mut self, statuses: &[UserStatus]) {
        let status = statuses.iter().find(|s| {
            let id = s.user_id.to_string();
            id == self.id || id == self.friend_id
        });
        self.status = status.and_then(|s| s.profile_name.clone());
        self.last_updated = status.map(|s| s.last_update);
        self.online = status.is_some();
    }
}

/// A user found by the username search, or picked to receive a request.
#[derive(Clone, Debug)]
pub struct FoundUser {
    pub id: String,
    pub username: String,
    pub avatar_url: Option<String>,
}

fn normalize(value: &str) -> String {
    value.trim().to_lowercase()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Section {
    Requests,
    Active,
    Online,
    Offline,
    Pending,
}

impl Section {
    const ALL: [Section; 5] = [Self::Requests, Self::Active, Self::Online, Self::Offline, Self::Pending];

    fn heading(self) -> String {
        match self {
            Self::Requests => fl!("friends-heading-requests"),
            Self::Active => fl!("friends-heading-active"),
            Self::Online => fl!("friends-friend-status-online"),
            Self::Offline => fl!("friends-friend-status-offline"),
            Self::Pending => fl!("friends-heading-pending"),
        }
    }

    fn index(self) -> usize {
        self as usize
    }
}

struct FriendsGlobal(Entity<FriendsList>);

impl Global for FriendsGlobal {}

/// The app-wide friends list, created on first use.
pub fn friends_list(cx: &mut App) -> Entity<FriendsList> {
    match cx.try_global::<FriendsGlobal>() {
        Some(global) => global.0.clone(),
        None => friends_list_for(crate::shell::store(cx), cx),
    }
}

/// Like `friends_list`, for callers that hold the store (the shell, while it renders).
pub fn friends_list_for(store: Entity<Store>, cx: &mut App) -> Entity<FriendsList> {
    if let Some(global) = cx.try_global::<FriendsGlobal>() {
        return global.0.clone();
    }
    let list = cx.new(|cx| FriendsList::new(store, cx));
    cx.set_global(FriendsGlobal(list.clone()));
    list
}

pub struct FriendsList {
    store: Entity<Store>,
    /// The signed-in Modrinth user whose friends are loaded.
    user_id: Option<String>,
    loading: bool,
    friends: Vec<Friend>,
    search: Entity<TextInput>,
    inline_open: bool,
    add_row: Entity<AddFriendsRow>,
    /// Per `Section`, from the `friends_*_collapsed` settings.
    collapsed: [bool; 5],
    collapsed_loaded: bool,
    requests_seen: u64,
    statuses_seen: u64,
    load_generation: u64,
    /// The friend whose profile card is open, by `Friend::key`.
    card: Option<String>,
    card_open_generation: u64,
    card_close_generation: u64,
    row_bounds: Rc<RefCell<HashMap<String, Bounds<Pixels>>>>,
    /// Per `Section`, for the `ScrollFade` edges of its list.
    section_scroll: [gpui::ScrollHandle; 5],
}

impl FriendsList {
    fn new(store: Entity<Store>, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| TextInput::new(fl!("friends-search-friends-placeholder"), cx));
        cx.subscribe(&search, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Changed) {
                this.close_card(cx);
                cx.notify();
            }
        })
        .detach();
        let add_row = cx.new(|cx| AddFriendsRow::new(false, cx));
        cx.subscribe(&add_row, |this, _, event: &AddRowEvent, cx| {
            let AddRowEvent::Send(users) = event;
            this.send_requests(users.clone(), cx);
            this.inline_open = false;
            cx.notify();
        })
        .detach();
        cx.observe(&store, |this, _, cx| this.sync(cx)).detach();
        let mut list = Self {
            store,
            user_id: None,
            loading: false,
            friends: Vec::new(),
            search,
            inline_open: false,
            add_row,
            collapsed: [false; 5],
            collapsed_loaded: false,
            requests_seen: 0,
            statuses_seen: 0,
            load_generation: 0,
            card: None,
            card_open_generation: 0,
            card_close_generation: 0,
            row_bounds: Rc::default(),
            section_scroll: Default::default(),
        };
        list.sync(cx);
        list
    }

    pub fn user_id(&self) -> Option<&str> {
        self.user_id.as_deref()
    }

    /// Whether `user` already is a friend or has a request either way.
    pub fn is_friend(&self, user: &FoundUser) -> bool {
        let me = self.user_id.as_deref().unwrap_or_default();
        self.friends.iter().any(|f| f.matches(&user.id, &user.username, me))
    }

    /// Follows the signed-in account and the backend's friend events.
    fn sync(&mut self, cx: &mut Context<Self>) {
        let store = self.store.read(cx);
        let me = store.modrinth.as_ref().map(|creds| creds.user_id.clone());
        let (requests, statuses) = (store.friend_requests_seen, store.friend_statuses_seen);
        if !self.collapsed_loaded
            && let Some(s) = &store.settings
        {
            self.collapsed = [
                s.friends_requests_collapsed,
                s.friends_active_collapsed,
                s.friends_online_collapsed,
                s.friends_offline_collapsed,
                s.friends_pending_collapsed,
            ];
            self.collapsed_loaded = true;
        }
        if me != self.user_id {
            self.user_id = me;
            self.friends.clear();
            self.inline_open = false;
            self.card = None;
            self.reload(true, cx);
        } else if requests != self.requests_seen {
            self.reload(false, cx);
        } else if statuses != self.statuses_seen {
            self.refresh_statuses(cx);
        }
        self.requests_seen = requests;
        self.statuses_seen = statuses;
    }

    fn reload(&mut self, initial: bool, cx: &mut Context<Self>) {
        let Some(me) = self.user_id.clone() else {
            self.loading = false;
            return;
        };
        if initial {
            self.loading = true;
        }
        self.load_generation += 1;
        let generation = self.load_generation;
        let task = crate::backend::run(load_friends(me));
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                if this.load_generation != generation {
                    return;
                }
                this.loading = false;
                match result {
                    Ok(friends) => this.friends = friends,
                    Err(error) => tracing::error!("Failed to load friends: {error:#}"),
                }
                cx.notify();
            })
        })
        .detach();
    }

    fn refresh_statuses(&mut self, cx: &mut Context<Self>) {
        let task = crate::backend::run(async { Ok(theseus::friends::friend_statuses().await?) });
        cx.spawn(async move |this, cx| {
            let Ok(statuses) = task.await else { return Ok(()) };
            this.update(cx, |this, cx| {
                for friend in &mut this.friends {
                    let was_online = friend.online;
                    friend.apply_statuses(&statuses);
                    if was_online && !friend.online {
                        friend.last_seen = Some(Utc::now());
                    }
                }
                cx.notify();
            })
        })
        .detach();
    }

    /// Runs a friend change on the backend, then reloads the list (undoing the optimistic edit on failure).
    fn mutate(&mut self, change: impl Future<Output = anyhow::Result<()>> + Send + 'static, cx: &mut Context<Self>) {
        let task = crate::backend::run(change);
        cx.spawn(async move |this, cx| {
            if let Err(error) = task.await {
                tracing::error!("Failed to update friends: {error:#}");
            }
            this.update(cx, |this, cx| this.reload(false, cx))
        })
        .detach();
        cx.notify();
    }

    pub fn send_requests(&mut self, users: Vec<FoundUser>, cx: &mut Context<Self>) {
        let Some(me) = self.user_id.clone() else { return };
        for user in users {
            let pending = Friend {
                id: user.id.clone(),
                friend_id: me.clone(),
                status: None,
                last_updated: None,
                last_seen: None,
                created: Utc::now(),
                username: user.username.clone(),
                accepted: false,
                online: false,
                avatar: user.avatar_url.clone(),
                bio: None,
                joined: None,
            };
            match self.friends.iter_mut().find(|f| f.matches(&user.id, &user.username, &me)) {
                Some(existing) => {
                    existing.username = pending.username;
                    existing.avatar = pending.avatar;
                    existing.accepted = false;
                }
                None => self.friends.insert(0, pending),
            }
            let id = user.id;
            self.mutate(async move { Ok(theseus::friends::add_friend(&id).await?) }, cx);
        }
    }

    fn accept(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(me) = self.user_id.clone() else { return };
        let Some(friend) = self.friends.iter_mut().find(|f| f.key() == key) else { return };
        friend.accepted = true;
        let id = friend.user_id(&me);
        self.mutate(async move { Ok(theseus::friends::add_friend(&id).await?) }, cx);
    }

    fn remove(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(me) = self.user_id.clone() else { return };
        let Some(index) = self.friends.iter().position(|f| f.key() == key) else { return };
        let id = self.friends.remove(index).user_id(&me);
        self.mutate(async move { Ok(theseus::friends::remove_friend(&id).await?) }, cx);
    }

    fn toggle_inline_add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.inline_open = !self.inline_open;
        self.add_row.update(cx, |row, cx| {
            row.reset(cx);
            if self.inline_open {
                row.focus(window, cx);
            }
        });
        cx.notify();
    }

    fn toggle_section(&mut self, section: Section, cx: &mut Context<Self>) {
        let collapsed = !self.collapsed[section.index()];
        self.collapsed[section.index()] = collapsed;
        let task = crate::backend::run(async move {
            let mut settings = theseus::settings::get().await?;
            match section {
                Section::Requests => settings.friends_requests_collapsed = collapsed,
                Section::Active => settings.friends_active_collapsed = collapsed,
                Section::Online => settings.friends_online_collapsed = collapsed,
                Section::Offline => settings.friends_offline_collapsed = collapsed,
                Section::Pending => settings.friends_pending_collapsed = collapsed,
            }
            Ok(theseus::settings::set(settings).await?)
        });
        cx.spawn(async move |_, _| {
            if let Err(error) = task.await {
                tracing::error!("Failed to save friends section state: {error:#}");
            }
        })
        .detach();
        cx.notify();
    }

    fn row_enter(&mut self, key: String, cx: &mut Context<Self>) {
        self.card_close_generation += 1;
        if self.card.as_ref() == Some(&key) {
            return;
        }
        self.card_open_generation += 1;
        let generation = self.card_open_generation;
        let delay = if self.card.is_some() { Duration::ZERO } else { CARD_OPEN_DELAY };
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            this.update(cx, |this, cx| {
                if this.card_open_generation == generation {
                    this.card = Some(key);
                    cx.notify();
                }
            })
        })
        .detach();
    }

    fn row_leave(&mut self, cx: &mut Context<Self>) {
        self.card_open_generation += 1;
        if self.card.is_some() {
            self.schedule_card_close(cx);
        }
    }

    fn schedule_card_close(&mut self, cx: &mut Context<Self>) {
        self.card_close_generation += 1;
        let generation = self.card_close_generation;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(CARD_CLOSE_DELAY).await;
            this.update(cx, |this, cx| {
                if this.card_close_generation == generation {
                    this.card = None;
                    cx.notify();
                }
            })
        })
        .detach();
    }

    fn close_card(&mut self, cx: &mut Context<Self>) {
        self.card_open_generation += 1;
        self.card_close_generation += 1;
        if self.card.take().is_some() {
            cx.notify();
        }
    }

    /// Newest activity first, friends without a status last.
    fn sorted(&self) -> Vec<Friend> {
        let mut friends = self.friends.clone();
        friends.sort_by(|a, b| match (a.last_updated, b.last_updated) {
            (None, None) => std::cmp::Ordering::Equal,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (Some(_), None) => std::cmp::Ordering::Less,
            (Some(a), Some(b)) => b.cmp(&a),
        });
        friends
    }

    fn section_friends(&self, section: Section, filtered: &[Friend]) -> Vec<Friend> {
        let me = self.user_id.as_deref().unwrap_or_default();
        let mut list: Vec<Friend> = filtered
            .iter()
            .filter(|f| match section {
                Section::Requests => !f.accepted && f.id == me,
                Section::Active => f.status.is_some() && f.online && f.accepted,
                Section::Online => f.online && f.status.is_none() && f.accepted,
                Section::Offline => !f.online && f.accepted,
                Section::Pending => !f.accepted && f.id != me,
            })
            .cloned()
            .collect();
        if matches!(section, Section::Requests | Section::Pending) {
            list.sort_by(|a, b| b.created.cmp(&a.created));
        }
        list
    }
}

async fn load_friends(me: String) -> anyhow::Result<Vec<Friend>> {
    let list: Vec<UserFriend> = theseus::friends::friends().await?;
    if list.is_empty() {
        return Ok(Vec::new());
    }
    let statuses = theseus::friends::friend_statuses().await?;
    let ids: Vec<String> =
        list.iter().map(|f| if f.id == me { f.friend_id.clone() } else { f.id.clone() }).collect();
    let refs: Vec<&str> = ids.iter().map(String::as_str).collect();
    let users: Vec<User> = theseus::cache::get_user_many(&refs, None).await?;
    Ok(list
        .into_iter()
        .map(|f| {
            let user = users.iter().find(|u| u.id == f.id || u.id == f.friend_id);
            let mut friend = Friend {
                id: f.id,
                friend_id: f.friend_id,
                status: None,
                last_updated: None,
                last_seen: f.last_seen,
                created: f.created,
                username: user.map(|u| u.username.clone()).unwrap_or_default(),
                accepted: f.accepted,
                online: false,
                avatar: user.and_then(|u| u.avatar_url.clone()),
                bio: user.and_then(|u| u.bio.clone()).filter(|b| !b.is_empty()),
                joined: user.map(|u| u.created),
            };
            friend.apply_statuses(&statuses);
            friend
        })
        .collect())
}

/// The sidebar's translucent tokens (`shell/sidebar.rs` `sidebar_theme`).
pub fn sidebar_tokens(theme: &Theme) -> Theme {
    let mut t = theme.clone();
    t.surface_4 = t.sidebar_button;
    t.surface_5 = t.sidebar_border;
    t.divider = t.sidebar_border;
    t
}

/// Lays `top` (with its alpha) over the opaque `base`.
fn over(base: gpui::Hsla, top: gpui::Hsla) -> gpui::Hsla {
    let (b, o): (gpui::Rgba, gpui::Rgba) = (base.into(), top.into());
    let a = o.a;
    gpui::Rgba { r: b.r * (1. - a) + o.r * a, g: b.g * (1. - a) + o.g * a, b: b.b * (1. - a) + o.b * a, a: 1. }.into()
}

/// The 4px brand focus ring as a border: GPUI paints outset shadows under transparent fields.
fn focus_ring(t: &Theme) -> gpui::Div {
    div().absolute().top(px(-5.)).left(px(-5.)).right(px(-5.)).bottom(px(-5.)).rounded(px(16.)).border_4().border_color(t.brand_shadow)
}

/// `UserAvatar`: a circular avatar with an optional brand status dot in its corner. The dot's
/// cutout is drawn as a ring in `cutout`, the color behind the avatar.
fn user_avatar(
    source: AvatarSource,
    size: Pixels,
    badge: bool,
    grayscale: bool,
    cutout: gpui::Hsla,
    cutout_hover: Option<(SharedString, gpui::Hsla)>,
    t: &Theme,
) -> gpui::Div {
    let dot = size * (11. / 32.);
    let gap = (size * (3. / 32.)).max(px(2.));
    div().relative().flex_none().size(size).child(Avatar::new(source, size).circle().grayscale(grayscale)).when(
        badge,
        |el| {
            el.child(
                div()
                    .absolute()
                    .right(-gap)
                    .bottom(-gap)
                    .size(dot + gap * 2.)
                    .rounded_full()
                    .bg(cutout)
                    .when_some(cutout_hover, |el, (group, color)| el.group_hover(group, move |s| s.bg(color)))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(div().size(dot).rounded_full().bg(t.brand)),
            )
        },
    )
}

/// `friend-status.vue`.
fn status_line(friend: &Friend, incoming: bool, show_last_seen: bool, t: &Theme) -> AnyElement {
    let text = if incoming {
        fl!("friends-friend-request-received").to_string()
    } else if !friend.accepted {
        fl!("friends-friend-request-sent").to_string()
    } else if let Some(instance) = &friend.status {
        let text = fl!("friends-friend-status-playing", instance = instance.clone());
        let start = text.rfind(instance.as_str()).unwrap_or(0);
        return div()
            .truncate()
            .child(StyledText::new(text.clone()).with_highlights([(
                start..start + instance.len().min(text.len() - start),
                HighlightStyle { color: Some(t.contrast), ..Default::default() },
            )]))
            .into_any_element();
    } else if friend.online {
        fl!("friends-friend-status-online").to_string()
    } else if let Some(seen) = friend.last_seen.filter(|_| show_last_seen) {
        fl!("friends-friend-status-last-online", time = relative_time(seen, false))
    } else {
        fl!("friends-friend-status-offline").to_string()
    };
    div().truncate().child(text).into_any_element()
}

fn medium_date(date: DateTime<Utc>) -> String {
    crate::i18n::format_date(date, crate::i18n::DateStyle::Medium)
}

impl FriendsList {
    fn header(&self, signed_in: bool, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme().clone();
        let show_add = signed_in && !self.loading && (!self.friends.is_empty() || self.inline_open);
        let open = self.inline_open;
        div()
            .mb(px(8.))
            .flex()
            .h(px(24.))
            .items_center()
            .gap(px(8.))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .text_size(px(16.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.contrast)
                    .child(fl!("friends-heading")),
            )
            .when(show_add, |el| {
                let mut button = Button::new("friends-add-toggle")
                    .label(if open { fl!("app-instance-add-server-cancel") } else { fl!("app-library-group-instance-add") })
                    .icon(if open { "x" } else { "user-plus" })
                    .kind(ButtonKind::Quiet(None))
                    .size(ButtonSize::Xs)
                    .on_click(cx.listener(|this, _, window, cx| this.toggle_inline_add(window, cx)));
                if !open {
                    button = button.tooltip(fl!("friends-action-add-friend"));
                }
                el.child(div().mr(px(-6.)).child(button))
            })
            .into_any_element()
    }

    fn skeletons(t: &Theme) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .children((0..5).map(|n| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .py(px(4.))
                    .child(div().flex_none().size(px(28.)).rounded_full().bg(t.surface_4))
                    .child(
                        div()
                            .flex()
                            .flex_1()
                            .flex_col()
                            .gap(px(6.))
                            .child(div().h(px(12.)).w(gpui::relative(0.5)).rounded_full().bg(t.surface_4))
                            .child(div().h(px(10.)).w(gpui::relative(0.75)).rounded_full().bg(t.surface_4)),
                    )
                    .with_animation(
                        SharedString::from(format!("friends-skeleton-{n}")),
                        Animation::new(Duration::from_secs(2)).repeat(),
                        |el, delta| el.opacity(1. - 0.5 * (std::f32::consts::PI * delta).sin()),
                    )
            }))
            .into_any_element()
    }
}

impl FriendsList {
    /// The signed-out and no-friends prompts, with an inline brand link.
    fn empty_state(&self, signed_in: bool, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let (link, rest) = if signed_in {
            (fl!("monolith-friends-add-friends").to_string(), fl!("monolith-friends-to-see-what-theyre-playing"))
        } else {
            (fl!("modal-modrinth-account-required-sign-in-heading"), fl!("monolith-friends-to-add-friends-and-see-what"))
        };
        let text = format!("{link}{rest}");
        let weak = cx.weak_entity();
        div()
            .text_sm_tw()
            .text_color(t.base)
            .child(
                InteractiveText::new(
                    "friends-empty",
                    StyledText::new(text).with_highlights([(
                        0..link.len(),
                        HighlightStyle {
                            color: Some(t.brand),
                            font_weight: Some(FontWeight::SEMIBOLD),
                            ..Default::default()
                        },
                    )]),
                )
                .on_click(vec![0..link.len()], move |_, window, cx| {
                    if signed_in {
                        let _ = weak.update(cx, |list, cx| list.toggle_inline_add(window, cx));
                    } else {
                        crate::pages::accounts::modrinth_sign_in(window, cx);
                    }
                }),
            )
            .into_any_element()
    }

    /// `Input size="small" appearance="transparent"` with the sidebar border.
    fn search_field(&self, window: &Window, t: &Theme, cx: &App) -> AnyElement {
        let input = self.search.clone();
        let focus = gpui::Focusable::focus_handle(input.read(cx), cx);
        let focused = focus.is_focused(window);
        let has_text = !input.read(cx).text().is_empty();
        div()
            .id("friends-search")
            .flex()
            .items_center()
            .gap(px(6.))
            .h(px(32.))
            .px(px(12.))
            .rounded(px(12.))
            .border_1()
            .border_color(t.surface_5)
            .text_size(px(14.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(if focused { t.contrast } else { t.base })
            .cursor(gpui::CursorStyle::IBeam)
            .on_click(move |_, window, cx| window.focus(&focus, cx))
            .relative()
            .when(focused, |el| el.child(focus_ring(t)))
            .child(
                icon_sized("search", px(20.), if focused { t.contrast } else { t.secondary })
                    .opacity(if focused { 1. } else { 0.6 }),
            )
            .child(div().flex_1().min_w_0().child(input.clone()))
            .when(has_text, |el| {
                el.child(
                    div()
                        .id("friends-search-clear")
                        .cursor_pointer()
                        .opacity(0.6)
                        .hover(|s| s.opacity(1.))
                        .on_click(move |_, _, cx| input.update(cx, |input, cx| input.set_text("", cx)))
                        .child(icon_sized("x", px(20.), t.secondary)),
                )
            })
            .into_any_element()
    }

    fn section(&self, section: Section, friends: Vec<Friend>, searching: bool, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let open = searching || !self.collapsed[section.index()];
        let count = friends.len();
        let group: SharedString = format!("friends-section-{}", section.index()).into();
        let chevron = icon_sized("chevron-right", px(16.), t.secondary)
            .group_hover(group.clone(), |s| if searching { s } else { s.text_color(gpui::white()) })
            .with_transformation(gpui::Transformation::rotate(gpui::radians(if open {
                std::f32::consts::FRAC_PI_2
            } else {
                0.
            })));
        let contrast = t.contrast;
        let button = div()
            .id(("friends-section-toggle", section.index()))
            .group(group.clone())
            .mx(px(-4.))
            .px(px(4.))
            .flex()
            .h(px(28.))
            .items_center()
            .gap(px(4.))
            .rounded(px(4.))
            .text_sm_tw()
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(t.secondary)
            .when(!searching, |el| {
                el.cursor_pointer()
                    .hover(move |s| s.text_color(contrast))
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle_section(section, cx)))
            })
            .child(chevron.group_hover(group, move |s| if searching { s } else { s.text_color(contrast) }))
            .child(section.heading())
            .child(div().font_weight(FontWeight::MEDIUM).opacity(0.7).child(format!("– {count}")));

        let rows: Vec<AnyElement> =
            friends.iter().map(|friend| self.row(friend, section, t, cx)).collect();
        div()
            .flex()
            .flex_col()
            .child(button)
            .when(open, |el| {
                // `ScrollFade`: the list's top and bottom 24px fade out while there is more to scroll.
                let scroll = self.section_scroll[section.index()].clone();
                let offset = -scroll.offset().y;
                let max = scroll.max_offset().y;
                let fade = |top: bool| {
                    let (from, to) = (t.sidebar_fade, gpui::Hsla { a: 0., ..t.sidebar_fade });
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .h(px(24.))
                        .map(|el| if top { el.top_0() } else { el.bottom_0() })
                        .bg(gpui::linear_gradient(
                            if top { 180. } else { 0. },
                            gpui::linear_color_stop(from, 0.),
                            gpui::linear_color_stop(to, 1.),
                        ))
                };
                el.child(
                    div()
                        .relative()
                        .mx(px(-16.))
                        .child(
                            div()
                                .id(("friends-section-rows", section.index()))
                                .max_h(SECTION_MAX_HEIGHT)
                                .overflow_y_scroll()
                                .track_scroll(&scroll)
                                .on_scroll(cx.listener(|this, _, _, cx| {
                                    this.close_card(cx);
                                    cx.notify();
                                }))
                                .children(rows),
                        )
                        .when(offset > px(0.5), |el| el.child(fade(true)))
                        .when(max - offset > px(0.5), |el| el.child(fade(false))),
                )
            })
            .into_any_element()
    }

    fn row(&self, friend: &Friend, section: Section, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let key = friend.key();
        let incoming = section == Section::Requests;
        let active = self.card.as_ref() == Some(&key);
        let group: SharedString = format!("friend-row-{key}").into();
        let base_bg = t.sidebar_fade;
        let hover_bg = over(base_bg, t.surface_4);
        let username = friend.username.clone();

        let bounds_slot = self.row_bounds.clone();
        let bounds_key = key.clone();
        let enter_key = key.clone();
        let link_user = username.clone();
        let link = div()
            .id(SharedString::from(format!("friend-link-{key}")))
            .relative()
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(px(10.))
            .cursor_pointer()
            .child(
                canvas(move |bounds, _, _| {
                    bounds_slot.borrow_mut().insert(bounds_key.clone(), bounds);
                }, |_, _, _, _| {})
                .absolute()
                .inset_0(),
            )
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                if *hovered {
                    this.row_enter(enter_key.clone(), cx);
                } else {
                    this.row_leave(cx);
                }
            }))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.close_card(cx);
                crate::shell::navigate(Route::user(&link_user), cx);
            }))
            .child(
                div()
                    .when(!friend.online && !incoming, |el| el.opacity(0.6))
                    .child(user_avatar(
                        AvatarSource::from_icon(friend.avatar.as_deref()),
                        px(28.),
                        friend.online,
                        !friend.online && friend.accepted,
                        if active { hover_bg } else { base_bg },
                        Some((group.clone(), hover_bg)),
                        t,
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .text_sm_tw()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(if friend.online || incoming { t.contrast } else { t.secondary })
                            .child(username.clone()),
                    )
                    .child(
                        div()
                            .text_xs_tw()
                            .text_color(t.secondary)
                            .child(status_line(friend, incoming, false, t)),
                    ),
            );

        let actions = (incoming || !friend.accepted).then(|| {
            let mut actions = div().mr(px(-4.)).flex().flex_none().items_center();
            if incoming {
                let accept_key = key.clone();
                let ignore_key = key.clone();
                actions = actions
                    .child(
                        Button::icon_button(SharedString::from(format!("friend-accept-{key}")), "check", &fl!("sharing-invite-players-toast-accept"))
                            .kind(ButtonKind::Quiet(Some(ButtonColor::Brand)))
                            .size(ButtonSize::Xs)
                            .on_click(cx.listener(move |this, _, _, cx| this.accept(&accept_key, cx))),
                    )
                    .child(
                        Button::icon_button(SharedString::from(format!("friend-ignore-{key}")), "x", &fl!("friends-friend-ignore-request"))
                            .kind(ButtonKind::Quiet(None))
                            .size(ButtonSize::Xs)
                            .on_click(cx.listener(move |this, _, _, cx| this.remove(&ignore_key, cx))),
                    );
            } else {
                let cancel_key = key.clone();
                actions = actions.child(
                    Button::icon_button(SharedString::from(format!("friend-cancel-{key}")), "x", &fl!("friends-friend-cancel-request"))
                        .kind(ButtonKind::Quiet(None))
                        .size(ButtonSize::Xs)
                        .on_click(cx.listener(move |this, _, _, cx| this.remove(&cancel_key, cx))),
                );
            }
            actions
        });

        let menu_key = key.clone();
        let accepted = friend.accepted;
        let weak = cx.weak_entity();
        div()
            .id(SharedString::from(format!("friend-row-{key}")))
            .group(group)
            .flex()
            .items_center()
            .gap(px(10.))
            .px(px(16.))
            .py(px(4.))
            .when(active, |el| el.bg(t.surface_4))
            .hover(|s| s.bg(t.surface_4))
            .on_mouse_down(MouseButton::Right, move |event, _, cx| {
                cx.stop_propagation();
                let items = friend_menu(&weak, &menu_key, &username, incoming, accepted);
                open_menu(event.position, Anchor::TopLeft, items, cx);
            })
            .child(link)
            .children(actions)
            .into_any_element()
    }

    /// `profile-card.vue`, opened to the left of the hovered row.
    fn profile_card(&self, friend: &Friend, incoming: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
        let bounds = *self.row_bounds.borrow().get(&friend.key())?;
        let t = cx.theme().clone();
        let key = friend.key();
        let username = friend.username.clone();
        let online = friend.online && friend.accepted;

        let mut buttons = div().mt(px(16.)).flex().items_center().gap(px(8.)).child(
            div().flex_1().child(
                Button::new("profile-card-view")
                    .label(fl!("friends-friend-view-profile"))
                    .icon("user")
                    .kind(ButtonKind::Colored(ButtonColor::Brand))
                    .full_width()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.close_card(cx);
                        crate::shell::navigate(Route::user(&username), cx);
                    })),
            ),
        );
        if incoming {
            let accept_key = key.clone();
            let ignore_key = key.clone();
            buttons = buttons
                .child(
                    Button::icon_button("profile-card-accept", "check", &fl!("sharing-invite-players-toast-accept"))
                        .kind(ButtonKind::Outlined(Some(ButtonColor::Brand)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.close_card(cx);
                            this.accept(&accept_key, cx);
                        })),
                )
                .child(
                    Button::icon_button("profile-card-ignore", "x", &fl!("friends-friend-ignore-request"))
                        .kind(ButtonKind::Outlined(None))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.close_card(cx);
                            this.remove(&ignore_key, cx);
                        })),
                );
        } else {
            let remove_key = key.clone();
            let (icon, label, kind) = if friend.accepted {
                ("user-minus", fl!("friends-friend-remove-friend"), ButtonKind::Outlined(Some(ButtonColor::Red)))
            } else {
                ("x", fl!("friends-friend-cancel-request"), ButtonKind::Outlined(None))
            };
            buttons = buttons.child(Button::icon_button("profile-card-remove", icon, &label).kind(kind).on_click(
                cx.listener(move |this, _, _, cx| {
                    this.close_card(cx);
                    this.remove(&remove_key, cx);
                }),
            ));
        }

        let facts = (friend.accepted || friend.joined.is_some()).then(|| {
            let fact = |icon: &str, text: String| {
                div().flex().items_center().gap(px(8.)).child(icon_sized(icon, px(16.), t.secondary)).child(text)
            };
            div()
                .mt(px(12.))
                .pt(px(12.))
                .border_t_1()
                .border_color(t.surface_5)
                .flex()
                .flex_col()
                .gap(px(6.))
                .text_color(t.secondary)
                .when(friend.accepted, |el| {
                    el.child(fact("users", fl!("friends-profile-card-friends-since", date = medium_date(friend.created))))
                })
                .when_some(friend.joined, |el, joined| {
                    el.child(fact("calendar", fl!("friends-profile-card-joined", date = medium_date(joined))))
                })
        });

        let card = div()
            .id("friend-profile-card")
            .relative()
            .occlude()
            .w(px(288.))
            .p(px(16.))
            .rounded(px(12.))
            .border_1()
            .border_color(t.surface_5)
            .bg(t.surface_3)
            .shadow(vec![gpui::BoxShadow::new(px(0.), px(2.), gpui::hsla(0., 0., 0., 0.25)).blur_radius(px(4.))])
            .font_family(crate::assets::FONT_FAMILY)
            .text_sm_tw()
            .font_weight(FontWeight::MEDIUM)
            .text_color(t.contrast)
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                if *hovered {
                    this.card_close_generation += 1;
                } else {
                    this.schedule_card_close(cx);
                }
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(user_avatar(
                        AvatarSource::from_icon(friend.avatar.as_deref()),
                        px(44.),
                        online,
                        false,
                        t.surface_3,
                        None,
                        &t,
                    ))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .min_w_0()
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(18.))
                                    .line_height(px(22.5))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(t.contrast)
                                    .child(friend.username.clone()),
                            )
                            .child(div().text_color(t.secondary).child(status_line(friend, incoming, true, &t))),
                    ),
            )
            .when_some(friend.bio.clone(), |el, bio| el.child(div().mt(px(12.)).text_color(t.base).child(bio)))
            .children(facts)
            .child(buttons)
            .child(card_arrow(&t));

        Some(
            deferred(
                anchored()
                    .position(point(bounds.left() - px(8.), bounds.center().y))
                    .anchor(Anchor::RightCenter)
                    .snap_to_window_with_margin(px(8.))
                    .child(card),
            )
            .with_priority(1)
            .into_any_element(),
        )
    }
}

/// The tooltip arrow on the card's right edge, pointing at the row.
fn card_arrow(t: &Theme) -> impl IntoElement {
    let (fill, stroke) = (t.surface_3, t.surface_5);
    let half = px(8. * std::f32::consts::FRAC_1_SQRT_2);
    canvas(|_, _, _| {}, move |bounds, _, window, _| {
        let c = bounds.center();
        let (a, apex, b) = (point(c.x, c.y - half), point(c.x + half, c.y), point(c.x, c.y + half));
        let inward = point(px(-1.), px(0.));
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
    .size(px(16.))
    .right(px(-8.))
    .top(gpui::relative(0.5))
    .mt(px(-8.))
}

/// The "Friend actions" context menu (`section.vue` `createContextMenuOptions`).
fn friend_menu(
    weak: &gpui::WeakEntity<FriendsList>,
    key: &str,
    username: &str,
    incoming: bool,
    accepted: bool,
) -> Vec<MenuItem> {
    let profile = username.to_string();
    let mut items = vec![
        MenuItem::new(fl!("friends-friend-view-profile"), move |_, cx| crate::shell::navigate(Route::user(&profile), cx)).icon("user"),
    ];
    let action = |weak: &gpui::WeakEntity<FriendsList>, key: &str, accept: bool| {
        let (weak, key) = (weak.clone(), key.to_string());
        move |_: &mut Window, cx: &mut App| {
            let _ = weak.update(cx, |list, cx| if accept { list.accept(&key, cx) } else { list.remove(&key, cx) });
        }
    };
    if incoming {
        items.push(MenuItem::new(fl!("sharing-invite-players-toast-accept"), action(weak, key, true)).icon("check"));
        items.push(MenuItem::new(fl!("friends-friend-ignore-request"), action(weak, key, false)).icon("x"));
    } else if accepted {
        items.push(MenuItem::new(fl!("friends-friend-remove-friend"), action(weak, key, false)).icon("user-minus").tone(|t| t.red));
    } else {
        items.push(MenuItem::new(fl!("friends-friend-cancel-request"), action(weak, key, false)).icon("x"));
    }
    items
}

impl Render for FriendsList {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = sidebar_tokens(cx.theme());
        let signed_in = self.user_id.is_some();
        let header = self.header(signed_in, cx);
        let query = normalize(self.search.read(cx).text());
        let sorted = self.sorted();

        let body: AnyElement = if self.loading {
            Self::skeletons(&t)
        } else if sorted.is_empty() {
            self.empty_state(signed_in, &t, cx)
        } else {
            let filtered: Vec<Friend> =
                sorted.iter().filter(|f| normalize(&f.username).contains(&query)).cloned().collect();
            if let Some(key) = &self.card
                && !filtered.iter().any(|f| &f.key() == key)
            {
                self.card = None;
            }
            let searching = !query.is_empty();
            let mut sections: Vec<AnyElement> = vec![self.search_field(window, &t, cx)];
            for section in Section::ALL {
                let friends = self.section_friends(section, &filtered);
                if !friends.is_empty() {
                    sections.push(self.section(section, friends, searching, &t, cx));
                }
            }
            if filtered.is_empty() && searching {
                sections.push(
                    div()
                        .text_sm_tw()
                        .text_color(t.secondary)
                        .child(fl!("friends-no-friends-match", query = self.search.read(cx).text().to_string()))
                        .into_any_element(),
                );
            }
            div().flex().flex_col().gap(px(8.)).children(sections).into_any_element()
        };

        let card = self.card.clone().and_then(|key| {
            let friend = self.friends.iter().find(|f| f.key() == key)?.clone();
            let me = self.user_id.clone().unwrap_or_default();
            let incoming = !friend.accepted && friend.id == me;
            self.profile_card(&friend, incoming, cx)
        });

        div()
            .flex()
            .flex_col()
            .text_color(t.base)
            .child(header)
            .when(self.inline_open, |el| el.child(div().pb(px(8.)).child(self.add_row.clone())))
            .child(body)
            .children(card)
    }
}
