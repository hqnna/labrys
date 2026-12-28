//! The Share tab (`pages/instance/share/index.vue`): the members of a shared instance
//! (`InvitedPlayersTable`), inviting friends (`InvitePlayersModal` with its invite link editor),
//! pushing updates, and the locked, limit and empty states.

use std::collections::HashSet;
use std::rc::Rc;
use std::time::Duration;

use chrono::{DateTime, Datelike as _, Local, NaiveDate, NaiveDateTime, TimeZone as _, Timelike as _, Utc};
use gpui::{
    AnyElement, App, AppContext as _, Bounds, ClipboardItem, Context, Entity, FontWeight, InteractiveElement,
    IntoElement, MouseButton, ParentElement, Pixels, Render, SharedString, StatefulInteractiveElement, Styled,
    WeakEntity, Window, anchored, canvas, deferred, div, point, prelude::FluentBuilder as _, px,
};
use theseus::instance::{SharedInstanceInviteLink, SharedInstanceJoinType, SharedInstanceUsers};
use theseus::prelude::{InstanceLink, SharedInstanceRole};

use crate::pages::shared::publish::PublishState;
use crate::pages::shared::{self, AccountRequiredModal, SITE_URL};
use crate::theme::ActiveTheme as _;
use crate::ui::{
    Admonition, AdmonitionKind, Avatar, AvatarSource, Button, ButtonColor, ButtonKind, ButtonSize, InputEvent,
    InputFrame, ModalFrame, TextInput, Toast, ToastKind, TooltipExt as _, close_modal, icon_sized, notify, open_modal, spinner,
};

/// `SHARED_INSTANCE_USER_LIMIT`.
const USER_LIMIT: usize = 50;
/// `DEFAULT_INVITE_LINK_MAX_USES`.
const DEFAULT_LINK_MAX_USES: i32 = 10;
/// The longest an invite link can last (`604800` seconds).
const MAX_LINK_AGE_SECONDS: i64 = 604_800;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Method {
    Direct,
    Link,
}

impl Method {
    fn label(self) -> String {
        match self {
            Self::Direct => fl!("servers-play-players-method-direct"),
            Self::Link => fl!("servers-play-players-method-link"),
        }
    }
}

/// `InvitedPlayerRow`.
#[derive(Clone, Debug)]
struct Row {
    id: String,
    username: String,
    avatar_url: Option<String>,
    joined: Option<DateTime<Utc>>,
    last_played: Option<DateTime<Utc>>,
    method: Method,
    pending: bool,
}

/// A user the invite modal can offer (`InvitePlayersUser` / `InvitePlayersSearchUser`).
#[derive(Clone, Debug)]
struct Candidate {
    id: String,
    username: String,
    avatar_url: Option<String>,
    online: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Status {
    Available,
    Pending,
    Added,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SortColumn {
    Username,
    Joined,
    LastPlayed,
}

/// `normalizeInviteKey`.
fn key(value: &str) -> String {
    value.trim().to_lowercase()
}

pub struct ShareTab {
    id: String,
    rows: Vec<Row>,
    /// The members query has data (`members.query.data !== undefined`).
    loaded: bool,
    fetching: bool,
    /// Who the rows were loaded for; a sign-in change reloads them.
    loaded_for: Option<Option<String>>,
    api_unavailable: bool,
    unavailable: bool,
    limit_error: bool,
    link: Option<SharedInstanceInviteLink>,
    link_pending: bool,
    exclusive_pending: bool,
    inviting: HashSet<String>,
    removing: HashSet<String>,
    publish_state: PublishState,
    friends: Vec<Candidate>,
    unlinked: bool,
    /// The linked account's profile (`linkedAccount`) for the locked state.
    linked_account: Option<(String, Option<String>)>,
    linked_lookup: Option<String>,
    search: Entity<TextInput>,
    method_filter: Option<Method>,
    sort: (SortColumn, bool),
    prompted_sign_in: bool,
}

fn current_user(cx: &App) -> Option<String> {
    crate::shell::store(cx).read(cx).modrinth.as_ref().map(|c| c.user_id.clone())
}

impl ShareTab {
    pub fn new(id: String, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| TextInput::new(fl!("labrys-instance-share-search-users", count = 0), cx));
        cx.subscribe(&search, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Changed) {
                cx.notify();
            }
        })
        .detach();
        let store = crate::shell::store(cx);
        cx.observe(&store, |this, _, cx| this.sync(cx)).detach();
        let mut tab = Self {
            id,
            rows: Vec::new(),
            loaded: false,
            fetching: false,
            loaded_for: None,
            api_unavailable: false,
            unavailable: false,
            limit_error: false,
            link: None,
            link_pending: false,
            exclusive_pending: false,
            inviting: HashSet::new(),
            removing: HashSet::new(),
            publish_state: PublishState::Idle,
            friends: Vec::new(),
            unlinked: false,
            linked_account: None,
            linked_lookup: None,
            search,
            method_filter: None,
            sort: (SortColumn::Joined, false),
            prompted_sign_in: false,
        };
        tab.sync(cx);
        tab
    }

    fn signed_in(&self, cx: &App) -> bool {
        current_user(cx).is_some()
    }

    /// `actionsLocked` (`wrongAccount`): the instance is linked to another Modrinth account than the
    /// signed-in one (or nobody is signed in).
    fn locked(&self, cx: &App) -> bool {
        let store = crate::shell::store(cx).read(cx);
        let expected = store
            .instance(&self.id)
            .and_then(|meta| meta.shared_instance.as_ref())
            .and_then(|s| s.linked_user_id.clone());
        expected.is_some_and(|expected| store.modrinth.as_ref().map(|c| &c.user_id) != Some(&expected))
    }

    /// Follows sign-in changes: reloads members and friends, looks up the linked account, and asks
    /// for a sign-in when signed out (the original's `watch([isReady, isSignedIn, actionsLocked])`).
    fn sync(&mut self, cx: &mut Context<Self>) {
        let user = current_user(cx);
        let locked = self.locked(cx);
        let target = (!locked).then(|| user.clone());
        if self.loaded_for != Some(target.clone().flatten()) || (locked && self.loaded) {
            self.loaded_for = Some(target.clone().flatten());
            self.rows.clear();
            self.loaded = false;
            self.friends.clear();
            if let Some(Some(user)) = target {
                self.load_members(user.clone(), cx);
                self.load_friends(user, cx);
            }
        }
        let lookup = locked
            .then(|| {
                let store = crate::shell::store(cx).read(cx);
                let shared = store.instance(&self.id)?.shared_instance.clone()?;
                if shared.server_manager_name.is_some() {
                    return None;
                }
                match shared.role {
                    SharedInstanceRole::Owner => shared.linked_user_id,
                    SharedInstanceRole::Member => shared.manager_id,
                }
            })
            .flatten();
        if lookup != self.linked_lookup {
            self.linked_lookup = lookup.clone();
            self.linked_account = None;
            if let Some(user_id) = lookup {
                let task = crate::backend::run(async move { Ok(theseus::cache::get_user(&user_id, None).await?) });
                cx.spawn(async move |this, cx| {
                    let user = task.await.ok().flatten();
                    this.update(cx, |this, cx| {
                        this.linked_account = user.map(|u| (u.username, u.avatar_url));
                        cx.notify();
                    })
                })
                .detach();
            }
        }
        if user.is_none() && !locked && !self.prompted_sign_in {
            self.prompted_sign_in = true;
            cx.defer(|cx| AccountRequiredModal::open(None, cx));
        }
        cx.notify();
    }

    fn load_members(&mut self, user_id: String, cx: &mut Context<Self>) {
        let Some(shared) = crate::shell::store(cx).read(cx).instance(&self.id).map(|m| m.shared_instance.clone()) else {
            return;
        };
        self.fetching = true;
        let id = self.id.clone();
        let manager = shared.and_then(|s| s.manager_id);
        let task = crate::backend::run(async move {
            let eligibility = theseus::instance::can_active_user_use_shared_instances().await;
            let users = theseus::instance::get_shared_instance_users(&id).await?;
            let rows = users_to_rows(users, [manager, Some(user_id)].into_iter().flatten().collect()).await?;
            Ok((rows, eligibility.err().is_some_and(|e| shared::is_api_error(&e))))
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                this.fetching = false;
                match result {
                    Ok((rows, eligibility_api_error)) => {
                        this.api_unavailable = eligibility_api_error;
                        this.unavailable = false;
                        this.loaded = true;
                        this.set_rows(preserve_order(rows, &this.rows), cx);
                    }
                    Err(error) => {
                        if shared::is_api_error(&error) {
                            this.operation_error(error, cx);
                        } else if shared::unavailable_reason(&error).is_some() {
                            this.unavailable = true;
                        } else {
                            tracing::error!("Couldn't load shared instance users: {error:#}");
                            this.loaded = true;
                        }
                    }
                }
                cx.notify();
            })
        })
        .detach();
    }

    /// `useFriends` for the invite candidates: accepted friends with online status.
    fn load_friends(&mut self, me: String, cx: &mut Context<Self>) {
        let task = crate::backend::run(async move {
            let list = theseus::friends::friends().await?;
            let accepted: Vec<_> = list.into_iter().filter(|f| f.accepted).collect();
            if accepted.is_empty() {
                return Ok(Vec::new());
            }
            let statuses = theseus::friends::friend_statuses().await.unwrap_or_default();
            let ids: Vec<String> =
                accepted.iter().map(|f| if f.id == me { f.friend_id.clone() } else { f.id.clone() }).collect();
            let refs: Vec<&str> = ids.iter().map(String::as_str).collect();
            let users = theseus::cache::get_user_many(&refs, None).await?;
            Ok(ids
                .iter()
                .filter_map(|id| {
                    let user = users.iter().find(|u| &u.id == id)?;
                    Some(Candidate {
                        id: id.clone(),
                        username: user.username.clone(),
                        avatar_url: user.avatar_url.clone(),
                        online: statuses.iter().any(|s| &s.user_id.to_string() == id),
                    })
                })
                .collect::<Vec<_>>())
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                let mut friends = result.unwrap_or_else(|error: anyhow::Error| {
                    crate::ui::notify_error(cx, &error);
                    Vec::new()
                });
                friends.sort_by_key(|f| !f.online);
                this.friends = friends;
                cx.notify();
            })
        })
        .detach();
    }

    fn set_rows(&mut self, rows: Vec<Row>, cx: &mut Context<Self>) {
        self.rows = rows;
        let placeholder = fl!("labrys-instance-share-search-users", count = self.rows.len());
        self.search.update(cx, |input, _| input.set_placeholder(placeholder));
        let methods: HashSet<_> = self.rows.iter().map(|r| r.method).collect();
        if methods.len() < 2 {
            self.method_filter = None;
        }
    }

    fn remaining_slots(&self) -> usize {
        USER_LIMIT.saturating_sub(self.rows.len())
    }

    fn can_invite(&self) -> bool {
        self.remaining_slots() > 0 && !self.exclusive_pending && !self.link_pending
    }

    fn find(&self, id: &str, username: &str) -> Option<&Row> {
        self.rows.iter().find(|r| key(&r.id) == key(id) || key(&r.username) == key(username))
    }

    /// `inviteFriends`: accepted friends with their invite status.
    fn invite_friends(&self) -> Vec<(Candidate, Status)> {
        self.friends
            .iter()
            .map(|f| {
                let status = match self.find(&f.id, &f.username) {
                    Some(row) if row.pending => Status::Pending,
                    Some(_) => Status::Added,
                    None => Status::Available,
                };
                (f.clone(), status)
            })
            .collect()
    }

    /// `notifyOperationError`.
    fn operation_error(&mut self, error: anyhow::Error, cx: &mut Context<Self>) {
        if shared::is_limit_reached(&error) {
            self.limit_error = true;
        } else if let Some(reason) = shared::unavailable_reason(&error) {
            let role = crate::shell::store(cx).read(cx).instance(&self.id).and_then(|m| m.shared_instance.as_ref()).map(|s| s.role);
            shared::notify_unavailable(cx, Some(reason), role);
        } else {
            if shared::is_api_error(&error) {
                self.api_unavailable = true;
            }
            shared::notify_error(cx, &error);
        }
        cx.notify();
    }

    /// `signInToShare`.
    fn sign_in_to_share(&mut self, cx: &mut Context<Self>) {
        AccountRequiredModal::open(None, cx);
    }

    fn requires_unlink(&self, cx: &App) -> bool {
        let store = crate::shell::store(cx).read(cx);
        store.instance(&self.id).is_some_and(|meta| {
            matches!(meta.link, InstanceLink::ImportedModpack { .. }) && meta.shared_instance.is_none() && !self.unlinked
        })
    }

    /// `showInvitePlayers`.
    fn show_invite(&mut self, cx: &mut Context<Self>) {
        if self.locked(cx) {
            return;
        }
        if !self.signed_in(cx) {
            self.sign_in_to_share(cx);
            return;
        }
        if self.remaining_slots() == 0 {
            return;
        }
        if self.requires_unlink(cx) {
            let tab = cx.weak_entity();
            let instance_id = self.id.clone();
            open_modal(cx.new(|_| UnlinkModal { tab, instance_id, backup: Backup::Idle }), cx);
            return;
        }
        self.ensure_link(cx);
    }

    /// `inviteLink.ensure()` then the invite modal.
    fn ensure_link(&mut self, cx: &mut Context<Self>) {
        if self.link.is_some() {
            self.open_invite_modal(cx);
            return;
        }
        if self.link_pending {
            return;
        }
        let max_uses = DEFAULT_LINK_MAX_USES.min(self.remaining_slots() as i32);
        if max_uses <= 0 {
            return;
        }
        self.link_pending = true;
        cx.notify();
        let id = self.id.clone();
        let task = crate::backend::run(async move {
            Ok(theseus::instance::create_shared_instance_invite_link(&id, None, Some(max_uses), None).await?)
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                this.link_pending = false;
                match result {
                    Ok(link) => {
                        this.link = Some(link);
                        this.open_invite_modal(cx);
                    }
                    Err(error) => this.operation_error(error, cx),
                }
                cx.notify();
            })
        })
        .detach();
    }

    fn unlink(&mut self, cx: &mut Context<Self>) {
        let id = self.id.clone();
        let task = crate::backend::run(async move {
            theseus::instance::edit(
                &id,
                theseus::prelude::EditInstance { link: Some(InstanceLink::Unmanaged), ..Default::default() },
            )
            .await?;
            Ok(())
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| match result {
                Ok(()) => {
                    this.unlinked = true;
                    this.ensure_link(cx);
                }
                Err(error) => this.operation_error(error, cx),
            })
        })
        .detach();
    }

    /// `inviteLink.update`: replaces the link with one that has the new expiry and use limit.
    fn update_link(&mut self, expires_at: DateTime<Utc>, max_uses: i32, done: Rc<dyn Fn(anyhow::Result<()>, &mut App)>, cx: &mut Context<Self>) {
        let Some(current) = self.link.clone() else { return };
        let limit = self.remaining_slots() as i32;
        if limit <= 0 {
            return;
        }
        self.link_pending = true;
        cx.notify();
        let max_age = ((expires_at - Utc::now()).num_seconds()).clamp(1, MAX_LINK_AGE_SECONDS) as i32;
        let id = self.id.clone();
        let uses = max_uses.min(limit);
        let task = crate::backend::run(async move {
            Ok(theseus::instance::create_shared_instance_invite_link(&id, Some(max_age), Some(uses), Some(current.invite_id))
                .await?)
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                this.link_pending = false;
                match result {
                    Ok(link) => {
                        this.link = Some(link);
                        done(Ok(()), cx);
                    }
                    Err(error) => done(Err(error), cx),
                }
                cx.notify();
            })
        })
        .detach();
    }

    fn open_invite_modal(&mut self, cx: &mut Context<Self>) {
        let name = crate::shell::store(cx).read(cx).instance(&self.id).map(|m| m.instance.name.clone()).unwrap_or_default();
        let tab = cx.entity();
        let modal = cx.new(|cx| InviteModal::new(tab, name, cx));
        open_modal(modal, cx);
    }

    /// `invitePlayer`: friends a searched user first, then invites them (optimistically).
    fn invite(&mut self, user: Candidate, from_search: bool, cx: &mut Context<Self>) {
        if self.locked(cx) || self.remaining_slots() == 0 {
            return;
        }
        if from_search && !self.friends.iter().any(|f| key(&f.id) == key(&user.id)) && current_user(cx).as_deref() != Some(user.id.as_str()) {
            let id = user.id.clone();
            let task = crate::backend::run(async move { Ok(theseus::friends::add_friend(&id).await?) });
            cx.spawn(async move |_, cx| {
                if let Err(error) = task.await {
                    cx.update(|cx| crate::ui::notify_error(cx, &error));
                }
            })
            .detach();
        }
        let normalized = key(&user.id);
        if self.exclusive_pending || self.inviting.contains(&normalized) || self.find(&user.id, &user.username).is_some() {
            return;
        }
        let exclusive = self.rows.is_empty();
        self.inviting.insert(normalized.clone());
        if exclusive {
            self.exclusive_pending = true;
        }
        let mut rows = self.rows.clone();
        rows.push(Row {
            id: user.id.clone(),
            username: user.username.clone(),
            avatar_url: user.avatar_url.clone(),
            joined: None,
            last_played: None,
            method: Method::Direct,
            pending: true,
        });
        self.set_rows(rows, cx);
        cx.notify();
        let id = self.id.clone();
        let user_id = user.id.clone();
        let task = crate::backend::run(async move {
            theseus::instance::invite_shared_instance_users(&id, vec![user_id]).await?;
            Ok(())
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                this.inviting.remove(&normalized);
                if exclusive {
                    this.exclusive_pending = false;
                }
                if let Err(error) = result {
                    let rows = this.rows.iter().filter(|r| key(&r.id) != normalized).cloned().collect();
                    this.set_rows(rows, cx);
                    this.operation_error(error, cx);
                }
                cx.notify();
            })
        })
        .detach();
    }

    /// `members.remove` (also cancelling a pending invite).
    fn remove(&mut self, user_id: String, cx: &mut Context<Self>) {
        let normalized = key(&user_id);
        if self.locked(cx) || self.exclusive_pending || self.removing.contains(&normalized) {
            return;
        }
        let exclusive = self.rows.len() == 1;
        self.removing.insert(normalized.clone());
        if exclusive {
            self.exclusive_pending = true;
        }
        let pending_recipients = self.rows.iter().any(|r| r.pending && key(&r.id) != normalized);
        let index = self.rows.iter().position(|r| key(&r.id) == normalized);
        let previous = index.map(|i| self.rows[i].clone());
        let rows = self.rows.iter().filter(|r| key(&r.id) != normalized).cloned().collect();
        self.set_rows(rows, cx);
        cx.notify();
        let id = self.id.clone();
        let task = crate::backend::run(async move {
            theseus::instance::remove_shared_instance_users(&id, vec![user_id], pending_recipients).await?;
            Ok(())
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                this.removing.remove(&normalized);
                if exclusive {
                    this.exclusive_pending = false;
                }
                if let Err(error) = result {
                    if let (Some(i), Some(row)) = (index, previous) {
                        let mut rows = this.rows.clone();
                        rows.insert(i.min(rows.len()), row);
                        this.set_rows(rows, cx);
                    }
                    this.operation_error(error, cx);
                }
                cx.notify();
            })
        })
        .detach();
    }

    fn show_remove(&mut self, row: Row, cx: &mut Context<Self>) {
        if self.locked(cx) {
            return;
        }
        let tab = cx.weak_entity();
        let count = self.rows.len();
        open_modal(cx.new(|_| RemoveMemberModal { tab, row, member_count: count }), cx);
    }

    fn push_update(&mut self, cx: &mut Context<Self>) {
        if self.publish_state != PublishState::Idle {
            return;
        }
        let tab = cx.weak_entity();
        let on_state: crate::pages::shared::publish::StateHandler = Rc::new(move |state, cx| {
            let _ = tab.update(cx, |this, cx| {
                this.publish_state = state;
                cx.notify();
            });
        });
        crate::pages::shared::publish::review(self.id.clone(), on_state, cx);
    }
}

/// `usersToRows`: every member except the manager and the signed-in user, with their profiles.
async fn users_to_rows(users: SharedInstanceUsers, excluded: Vec<String>) -> anyhow::Result<Vec<Row>> {
    let entries = if users.users.is_empty() {
        users
            .user_ids
            .iter()
            .map(|id| theseus::instance::SharedInstanceUser {
                id: id.clone(),
                joined_at: None,
                join_type: SharedInstanceJoinType::Invite,
                last_played: None,
            })
            .collect()
    } else {
        users.users
    };
    let shown: Vec<_> = entries.into_iter().filter(|u| !excluded.contains(&u.id)).collect();
    if shown.is_empty() {
        return Ok(Vec::new());
    }
    let ids: Vec<&str> = shown.iter().map(|u| u.id.as_str()).collect();
    let profiles = theseus::cache::get_user_many(&ids, None).await?;
    Ok(shown
        .iter()
        .map(|user| {
            let profile = profiles.iter().find(|p| p.id == user.id);
            Row {
                id: user.id.clone(),
                username: profile.map(|p| p.username.clone()).unwrap_or_else(|| user.id.clone()),
                avatar_url: profile.and_then(|p| p.avatar_url.clone()),
                joined: user.joined_at,
                last_played: user.last_played,
                method: if user.join_type == SharedInstanceJoinType::Link { Method::Link } else { Method::Direct },
                pending: user.joined_at.is_none(),
            }
        })
        .collect())
}

/// `preserveRowOrder`.
fn preserve_order(rows: Vec<Row>, previous: &[Row]) -> Vec<Row> {
    let mut remaining = rows;
    let mut ordered = Vec::new();
    for old in previous {
        if let Some(i) = remaining.iter().position(|r| key(&r.id) == key(&old.id)) {
            ordered.push(remaining.remove(i));
        }
    }
    ordered.extend(remaining);
    ordered
}

/// `useRelativeTime({ style: 'narrow' })`: "now", "5m ago", "yesterday", "3d ago".
fn relative_time(time: DateTime<Utc>) -> String {
    crate::i18n::relative_time(time, true)
}

/// `useFormatDateTime({ dateStyle: 'medium', timeStyle: 'short' })`: "Dec 23, 2026, 4:05 PM".
fn format_date_time(time: DateTime<Utc>) -> String {
    crate::i18n::format_date(time, crate::i18n::DateStyle::MediumWithTime)
}

/// `EmptyState.vue` with a custom description element.
fn empty_state_with(icon: &str, heading: &str, description: Option<AnyElement>, actions: Vec<AnyElement>, cx: &App) -> AnyElement {
    let t = cx.theme();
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
                .child(crate::ui::heading(heading.to_string(), cx))
                .children(description.map(|d| {
                    div().text_size(px(16.)).line_height(px(24.)).text_color(t.base).text_center().child(d)
                })),
        )
        .when(!actions.is_empty(), |el| {
            el.child(div().mt(px(24.)).flex().flex_wrap().justify_center().gap(px(8.)).children(actions))
        })
        .into_any_element()
}

impl ShareTab {
    fn sorted_rows(&self, cx: &App) -> Vec<Row> {
        let query = self.search.read(cx).text().trim().to_lowercase();
        let mut rows: Vec<Row> = self
            .rows
            .iter()
            .filter(|row| self.method_filter.is_none_or(|m| row.method == m))
            .filter(|row| {
                if query.is_empty() {
                    return true;
                }
                let joined = if row.pending { fl!("servers-play-players-pending").to_string() } else { row.joined.map(relative_time).unwrap_or_default() };
                let played = row.last_played.map(relative_time).unwrap_or_else(|| fl!("servers-play-players-never").into());
                [row.username.clone(), played, joined].iter().any(|v| v.to_lowercase().contains(&query))
            })
            .cloned()
            .collect();
        let (column, ascending) = self.sort;
        let stamp = |t: Option<DateTime<Utc>>| t.map(|t| t.timestamp_millis()).unwrap_or(i64::MIN);
        rows.sort_by(|a, b| {
            let ordering = match column {
                SortColumn::Username => a.username.to_lowercase().cmp(&b.username.to_lowercase()),
                SortColumn::LastPlayed => stamp(a.last_played).cmp(&stamp(b.last_played)),
                SortColumn::Joined => {
                    let joined = |r: &Row| if r.pending { i64::MAX } else { stamp(r.joined) };
                    joined(a).cmp(&joined(b)).then_with(|| a.username.to_lowercase().cmp(&b.username.to_lowercase()))
                }
            };
            if ascending { ordering } else { ordering.reverse() }
        });
        rows
    }

    fn sort_by(&mut self, column: SortColumn, cx: &mut Context<Self>) {
        let default_ascending = column != SortColumn::Joined;
        let ascending = if self.sort.0 == column && self.sort.1 == default_ascending { !default_ascending } else { default_ascending };
        self.sort = (column, ascending);
        cx.notify();
    }

    fn filter_chip(&self, id: &'static str, label: String, active: bool, on: Option<Method>, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme().clone();
        div()
            .id(id)
            .px(px(12.))
            .py(px(6.))
            .rounded_full()
            .border_1()
            .font_weight(FontWeight::SEMIBOLD)
            .line_height(px(20.))
            .cursor_pointer()
            .when(active, |el| el.border_color(t.brand).bg(t.brand_highlight).text_color(t.brand))
            .when(!active, |el| el.border_color(t.surface_5).bg(t.surface_4).text_color(t.base).hover(|s| s.bg(t.surface_5)))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.method_filter = match on {
                    None => None,
                    Some(method) if this.method_filter == Some(method) => None,
                    Some(method) => Some(method),
                };
                cx.notify();
            }))
            .child(label)
            .into_any_element()
    }

    /// `InvitedPlayersTable`.
    fn members_table(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme().clone();
        // The original's auto-layout table fits the actions column to its header: 88px in
        // English, wider in longer languages.
        let actions_label = fl!("servers-play-players-actions");
        let actions_w = (crate::ui::text_width(&actions_label, px(16.), FontWeight::SEMIBOLD, window).ceil() + px(32.)).max(px(88.));
        let can_manage = !self.locked(cx);
        let store = crate::shell::store(cx).read(cx);
        let installed = store.instance(&self.id).is_some_and(|m| m.instance.install_stage.as_str() == "installed");
        let offline = store.offline;
        let publishing = self.publish_state != PublishState::Idle;
        let push_disabled = !installed || publishing || offline;
        let invite_disabled = self.remaining_slots() == 0;
        let invite_pending = self.link_pending;

        let push = Button::new("share-push-update")
            .label(fl!("app-instance-admonitions-shared-instance-publish-button"))
            .size(ButtonSize::Lg)
            .kind(ButtonKind::Outlined(None))
            .disabled(push_disabled || publishing)
            .when(publishing, |b| b.custom(spinner("share-push-spinner", px(20.), t.base)))
            .when(!publishing, |b| b.icon("upload"))
            .on_click(cx.listener(|this, _, _, cx| this.push_update(cx)));
        let invite = Button::new("share-invite")
            .label(fl!("app-instance-share-empty-invite-friends-button"))
            .size(ButtonSize::Lg)
            .kind(ButtonKind::Colored(ButtonColor::Brand))
            .disabled(invite_disabled || invite_pending)
            .when(invite_pending, |b| b.custom(spinner("share-invite-spinner", px(20.), t.accent_contrast)))
            .when(!invite_pending, |b| b.icon("user-plus"))
            .on_click(cx.listener(|this, _, _, cx| this.show_invite(cx)));

        let methods: HashSet<_> = self.rows.iter().map(|r| r.method).collect();
        let filters = (methods.len() > 1).then(|| {
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(6.))
                .child(icon_sized("filter", px(20.), t.secondary))
                .child(self.filter_chip("share-filter-all", fl!("servers-play-players-all").to_string(), self.method_filter.is_none(), None, cx))
                .child(self.filter_chip(
                    "share-filter-direct",
                    Method::Direct.label(),
                    self.method_filter == Some(Method::Direct),
                    Some(Method::Direct),
                    cx,
                ))
                .child(self.filter_chip(
                    "share-filter-link",
                    Method::Link.label(),
                    self.method_filter == Some(Method::Link),
                    Some(Method::Link),
                    cx,
                ))
        });

        let (sort_column, ascending) = self.sort;
        let header = |label: String, column: Option<SortColumn>, cx: &mut Context<Self>| -> AnyElement {
            let active = column.is_some_and(|c| c == sort_column);
            let mut cell = div()
                .id(SharedString::from(format!("share-header-{label}")))
                .flex()
                .items_center()
                .gap(px(4.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(if active { t.contrast } else { t.base })
                .child(label);
            if let Some(column) = column {
                cell = cell
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| this.sort_by(column, cx)))
                    .child(if active {
                        icon_sized(if ascending { "chevron-up" } else { "chevron-down" }, px(16.), t.contrast).into_any_element()
                    } else {
                        div().size(px(16.)).into_any_element()
                    });
            }
            cell.into_any_element()
        };
        let col = |el: AnyElement| div().flex_1().min_w_0().px(px(16.)).whitespace_nowrap().child(el);
        let mut table = div()
            .flex()
            .flex_col()
            .rounded(px(16.))
            .border_1()
            .border_color(t.surface_4)
            .overflow_hidden()
            .child(
                div()
                    .flex()
                    .items_center()
                    .h(px(48.))
                    .rounded_t(px(15.))
                    .bg(t.surface_3)
                    .child(col(header(fl!("label-username"), Some(SortColumn::Username), cx)))
                    .child(col(header(fl!("profile-label-joined"), Some(SortColumn::Joined), cx)))
                    .child(col(header(fl!("instance-last-played"), Some(SortColumn::LastPlayed), cx)))
                    .when(can_manage, |el| {
                        el.child(
                            div()
                                .flex_none()
                                .w(actions_w)
                                .px(px(16.))
                                .flex()
                                .justify_end()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.base)
                                .whitespace_nowrap()
                                .child(actions_label.clone()),
                        )
                    }),
            );
        let rows = self.sorted_rows(cx);
        if rows.is_empty() {
            table = table.child(
                div()
                    .h(px(256.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .px(px(16.))
                    .rounded_b(px(15.))
                    .bg(t.surface_2)
                    .border_t_1()
                    .border_color(t.surface_4)
                    .text_color(t.secondary)
                    .child(if self.rows.is_empty() { fl!("app-instance-share-members-empty") } else { fl!("app-instance-share-members-no-filter-results") }),
            );
        }
        let busy = self.exclusive_pending;
        let last = rows.len().saturating_sub(1);
        for (i, row) in rows.into_iter().enumerate() {
            let username = row.username.clone();
            let remove_row = row.clone();
            let joined: AnyElement = if row.pending {
                div()
                    .flex()
                    .child(
                        div()
                            .h(px(28.))
                            .flex()
                            .items_center()
                            .px(px(10.))
                            .rounded_full()
                            .border_1()
                            .border_color(t.surface_5)
                            .bg(t.surface_4)
                            .text_size(px(14.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.secondary)
                            .child(fl!("servers-play-players-pending")),
                    )
                    .into_any_element()
            } else if let Some(joined) = row.joined {
                let tip = format_date_time(joined);
                div()
                    .id(("share-joined", i))
                    .tooltip_text(tip)
                    .child(relative_time(joined))
                    .into_any_element()
            } else {
                div().into_any_element()
            };
            let played: AnyElement = match row.last_played {
                Some(played) => {
                    let tip = format_date_time(played);
                    div().id(("share-played", i)).tooltip_text(tip).child(relative_time(played)).into_any_element()
                }
                None => div().child(fl!("servers-play-players-never")).into_any_element(),
            };
            table = table.child(
                div()
                    .flex()
                    .items_center()
                    .h(px(56.))
                    .bg(if i % 2 == 0 { t.surface_2 } else { t.surface_1_5 })
                    .when(i == last, |el| el.rounded_b(px(15.)))
                    .border_t_1()
                    .border_color(t.surface_4)
                    .text_color(t.secondary)
                    .child(col(
                        div()
                            .id(("share-user", i))
                            .flex()
                            .min_w_0()
                            .items_center()
                            .gap(px(8.))
                            .text_color(t.base)
                            .cursor_pointer()
                            .hover(|s| s.underline())
                            .tooltip_text(username.clone())
                            .on_click(move |_, _, cx| {
                                crate::shell::navigate(
                                    crate::router::Route::User { user: username.clone().into(), project_type: None },
                                    cx,
                                );
                            })
                            .child(
                                Avatar::new(AvatarSource::from_icon(row.avatar_url.as_deref()), px(24.))
                                    .circle()
                                    .tint_by(row.username.clone()),
                            )
                            .child(div().min_w_0().truncate().font_weight(FontWeight::MEDIUM).child(row.username.clone()))
                            .into_any_element(),
                    ))
                    .child(col(joined))
                    .child(col(played))
                    .when(can_manage, |el| {
                        el.child(
                            div().flex_none().px(px(16.)).w(actions_w).flex().justify_end().child(
                                Button::icon_button(("share-revoke", i), "x", &fl!("app-instance-share-remove-user-modal-header"))
                                    .kind(ButtonKind::Quiet(None))
                                    .tooltip(fl!("app-instance-share-remove-user-modal-header"))
                                    .disabled(busy)
                                    .on_click(cx.listener(move |this, _, _, cx| this.show_remove(remove_row.clone(), cx))),
                            ),
                        )
                    })
            );
        }
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(div().flex_1().min_w_0().child(InputFrame::new(&self.search).icon("search").medium().clearable(true)))
                            .when(can_manage, |el| el.child(push).child(invite)),
                    )
                    .children(filters),
            )
            .child(table)
            .into_any_element()
    }

    /// The "Wrong account" / "Not signed in" state.
    fn locked_state(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme().clone();
        let signed_in = self.signed_in(cx);
        let account: AnyElement = match &self.linked_account {
            Some((username, avatar)) => div()
                .flex()
                .min_w_0()
                .items_center()
                .gap(px(6.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(t.base)
                .child(Avatar::new(AvatarSource::from_icon(avatar.as_deref()), px(20.)).circle().tint_by(self.linked_lookup.clone().unwrap_or_default()))
                .child(div().min_w_0().truncate().child(username.clone()))
                .into_any_element(),
            None => div().font_weight(FontWeight::SEMIBOLD).text_color(t.base).child(fl!("app-instance-share-locked-linked-account-fallback")).into_any_element(),
        };
        let description = div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_center()
            .gap_x(px(6.))
            .gap_y(px(4.))
            .child(fl!("app-instance-share-locked-empty-description-prefix"))
            .child(account)
            .child(fl!("app-instance-share-locked-empty-description-suffix"))
            .into_any_element();
        let button = Button::new("share-locked-sign-in")
            .label(if signed_in { fl!("button-switch-account") } else { fl!("app-instance-share-sign-in-button") })
            .icon("log-in")
            .size(ButtonSize::Lg)
            .kind(ButtonKind::Colored(ButtonColor::Brand))
            .on_click(cx.listener(|this, _, _, cx| this.sign_in_to_share(cx)));
        empty_state_with(
            "user-lock",
            &if signed_in { fl!("app-instance-share-locked-wrong-account-heading") } else { fl!("app-instance-share-locked-signed-out-heading") },
            Some(description),
            vec![button.into_any_element()],
            cx,
        )
    }
}

impl Render for ShareTab {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let store = crate::shell::store(cx).read(cx);
        let Some(meta) = store.instance(&self.id) else { return div().into_any_element() };
        if meta.quarantined {
            return div().into_any_element();
        }
        let shared = meta.shared_instance.is_some();
        let locked = self.locked(cx);
        if self.api_unavailable {
            return super::empty_state(
                "unplug",
                &fl!("app-instance-share-unable-to-connect-heading"),
                &fl!("app-instance-share-unable-to-connect-description"),
                Vec::new(),
                cx,
            );
        }
        let table_loading =
            self.rows.is_empty() && shared && (!self.loaded || self.fetching) && !self.unavailable && !locked;
        if table_loading && self.signed_in(cx) {
            return div().h(px(256.)).into_any_element();
        }
        let show_table = !self.rows.is_empty() || (shared && self.loaded && !self.fetching && !self.unavailable && !locked);
        if show_table {
            return div().flex().flex_col().gap(px(16.)).child(self.members_table(window, cx)).into_any_element();
        }
        if locked {
            return self.locked_state(cx);
        }
        if self.limit_error && !shared {
            let manage = Button::new("share-manage")
                .label(fl!("app-instance-share-limit-reached-manage-button"))
                .icon("library")
                .size(ButtonSize::Lg)
                .kind(ButtonKind::Colored(ButtonColor::Brand))
                .on_click(|_, _, cx| crate::shell::navigate(crate::router::Route::Home, cx));
            return empty_state_with("circle-slash", &fl!("app-instance-share-limit-reached-heading"), None, vec![manage.into_any_element()], cx);
        }
        let pending = self.link_pending;
        let invite = Button::new("share-invite-empty")
            .label(fl!("app-instance-share-empty-invite-friends-button"))
            .size(ButtonSize::Lg)
            .kind(ButtonKind::Colored(ButtonColor::Brand))
            .disabled(pending || self.remaining_slots() == 0)
            .when(pending, |b| b.custom(spinner("share-invite-empty-spinner", px(20.), cx.theme().accent_contrast)))
            .when(!pending, |b| b.icon("user-plus"))
            .on_click(cx.listener(|this, _, _, cx| this.show_invite(cx)));
        super::empty_state(
            "users",
            &fl!("app-instance-share-empty-heading"),
            &fl!("app-instance-share-empty-description"),
            vec![invite.into_any_element()],
            cx,
        )
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Lookup {
    Idle,
    Loading,
    Loaded,
}

/// `InvitePlayersModal`: invite by username or from the friends list, or share the invite link.
struct InviteModal {
    tab: Entity<ShareTab>,
    name: String,
    search: Entity<TextInput>,
    results: Vec<Candidate>,
    lookup: Lookup,
    request: u64,
    selected: Option<Candidate>,
    open: bool,
    input_bounds: Option<Bounds<Pixels>>,
    /// Friend IDs in the order they were first shown, so rows don't jump when statuses change.
    friend_order: Vec<String>,
}

impl InviteModal {
    fn new(tab: Entity<ShareTab>, name: String, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| TextInput::new(fl!("sharing-invite-players-modal-search-placeholder"), cx));
        cx.subscribe(&search, |this: &mut Self, _, event: &InputEvent, cx| match event {
            InputEvent::Changed => this.search_input(cx),
            InputEvent::Submit => {}
        })
        .detach();
        cx.observe(&tab, |_, _, cx| cx.notify()).detach();
        Self {
            tab,
            name,
            search,
            results: Vec::new(),
            lookup: Lookup::Idle,
            request: 0,
            selected: None,
            open: false,
            input_bounds: None,
            friend_order: Vec::new(),
        }
    }

    fn target(&self, cx: &App) -> String {
        self.search.read(cx).text().trim().to_string()
    }

    /// `handleSearchInput` with the debounced remote lookup (`search_user`).
    fn search_input(&mut self, cx: &mut Context<Self>) {
        let query = self.target(cx);
        if self.selected.as_ref().is_some_and(|s| key(&s.username) == key(&query)) {
            return;
        }
        self.selected = None;
        self.results.clear();
        self.request += 1;
        if query.is_empty() {
            self.lookup = Lookup::Idle;
            self.open = false;
            cx.notify();
            return;
        }
        self.open = true;
        self.lookup = Lookup::Loading;
        cx.notify();
        let request = self.request;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(250)).await;
            let Ok(Some((tab, me))) = this.update(cx, |this, cx| {
                (this.request == request).then(|| (this.tab.clone(), current_user(cx)))
            }) else {
                return;
            };
            let q = query.clone();
            let found = crate::backend::run(async move { Ok(theseus::users::search_user(&q).await?) }).await;
            let _ = this.update(cx, |this, cx| {
                if this.request != request || this.target(cx) != query {
                    return;
                }
                let tab = tab.read(cx);
                let mut taken: HashSet<String> = HashSet::new();
                for friend in &tab.friends {
                    taken.insert(key(&friend.id));
                    taken.insert(key(&friend.username));
                }
                for row in &tab.rows {
                    taken.insert(key(&row.id));
                    taken.insert(key(&row.username));
                }
                this.results = found
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|u| Some(&u.id) != me.as_ref())
                    .filter(|u| !taken.contains(&key(&u.id)) && !taken.contains(&key(&u.username)))
                    .map(|u| Candidate {
                        id: u.id,
                        username: u.username,
                        avatar_url: u.avatar_url.filter(|a| !a.is_empty()),
                        online: false,
                    })
                    .collect();
                this.lookup = Lookup::Loaded;
                cx.notify();
            });
        })
        .detach();
    }

    fn matched(&self, cx: &App) -> Option<Candidate> {
        let target = key(&self.target(cx));
        if let Some(selected) = &self.selected
            && key(&selected.username) == target
        {
            return Some(selected.clone());
        }
        self.results.iter().find(|u| key(&u.username) == target || key(&u.id) == target).cloned()
    }

    fn select(&mut self, user: Candidate, cx: &mut Context<Self>) {
        self.selected = Some(user.clone());
        self.lookup = Lookup::Loaded;
        self.open = false;
        self.search.update(cx, |input, cx| input.set_text(user.username.clone(), cx));
        cx.notify();
    }

    fn reset_search(&mut self, cx: &mut Context<Self>) {
        self.selected = None;
        self.results.clear();
        self.lookup = Lookup::Idle;
        self.request += 1;
        self.open = false;
        self.search.update(cx, |input, cx| input.set_text("", cx));
    }

    fn invite_target(&mut self, cx: &mut Context<Self>) {
        let Some(user) = self.matched(cx) else { return };
        self.tab.update(cx, |tab, cx| tab.invite(user, true, cx));
        self.reset_search(cx);
        cx.notify();
    }

    fn suggestions(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let bounds = self.input_bounds?;
        if !self.open || self.target(cx).is_empty() {
            return None;
        }
        let t = cx.theme().clone();
        let entity = cx.entity();
        let last = self.results.len().saturating_sub(1);
        let rows: Vec<AnyElement> = self
            .results
            .iter()
            .enumerate()
            .map(|(i, user)| {
                let pick = user.clone();
                div()
                    .id(("invite-option", i))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(16.))
                    .py(px(12.))
                    .cursor_pointer()
                    .when(i == 0, |el| el.rounded_t(px(13.)))
                    .when(i == last, |el| el.rounded_b(px(13.)))
                    .hover(|s| s.bg(t.hover(t.surface_4)))
                    .on_click(cx.listener(move |this, _, _, cx| this.select(pick.clone(), cx)))
                    .child(Avatar::new(AvatarSource::from_icon(user.avatar_url.as_deref()), px(24.)).circle().tint_by(user.username.clone()))
                    .child(div().min_w_0().truncate().font_weight(FontWeight::SEMIBOLD).text_color(t.base).child(user.username.clone()))
                    .into_any_element()
            })
            .collect();
        let empty = rows.is_empty();
        let message = if self.lookup != Lookup::Loaded { fl!("label-searching") } else { fl!("sharing-invite-players-modal-no-search-results") };
        Some(
            deferred(
                anchored().attach(bounds, gpui::Anchor::BottomLeft).offset(point(px(0.), px(8.))).child(crate::ui::with_scrollbar(
                    div()
                        .id("invite-options")
                        .occlude()
                        .on_mouse_down_out(move |event, _, cx| {
                            if !bounds.contains(&event.position) {
                                entity.update(cx, |this, cx| {
                                    this.open = false;
                                    cx.notify();
                                });
                            }
                        })
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .w(bounds.size.width)
                        .max_h(px(300.))
                        .overflow_y_scroll()
                        .rounded(px(14.))
                        .border_1()
                        .border_color(t.surface_5)
                        .bg(t.surface_4)
                        .shadow(vec![
                            gpui::BoxShadow::new(px(0.), px(25.), gpui::hsla(0., 0., 0., 0.25))
                                .blur_radius(px(50.))
                                .spread_radius(px(-12.)),
                        ])
                        .when(empty, |el| el.child(div().px(px(16.)).py(px(12.)).text_color(t.secondary).child(message)))
                        .children(rows),
                    "invite-options-scrollbar",
                    None,
                    crate::ui::ScrollbarStyle::List,
                    window,
                    cx,
                )),
            )
            .with_priority(2)
            .into_any_element(),
        )
    }

    fn friend_row(&self, i: usize, friend: &Candidate, status: Status, can_invite: bool, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme().clone();
        let username = friend.username.clone();
        let user = friend.clone();
        let tab = self.tab.clone();
        let button = match status {
            Status::Added => Button::new(("invite-friend-action", i))
                .label(fl!("sharing-invite-players-modal-added"))
                .icon("check")
                .kind(ButtonKind::Quiet(None))
                .disabled(true),
            Status::Pending => Button::new(("invite-friend-action", i))
                .label(fl!("sharing-invite-players-modal-cancel"))
                .kind(ButtonKind::Outlined(None))
                .disabled(!can_invite)
                .on_click(move |_, _, cx| {
                    let user = user.clone();
                    tab.update(cx, |tab, cx| {
                        if let Some(row) = tab.find(&user.id, &user.username).map(|r| r.id.clone()) {
                            tab.remove(row, cx);
                        }
                    });
                }),
            Status::Available => Button::new(("invite-friend-action", i))
                .label(fl!("sharing-invite-players-modal-invite"))
                .kind(ButtonKind::Quiet(None))
                .disabled(!can_invite)
                .on_click(move |_, _, cx| {
                    let user = user.clone();
                    tab.update(cx, |tab, cx| tab.invite(user, false, cx));
                }),
        };
        div()
            .flex()
            .h(px(40.))
            .items_center()
            .justify_between()
            .gap(px(12.))
            .px(px(24.))
            .child(
                div()
                    .id(("invite-friend", i))
                    .flex()
                    .min_w_0()
                    .items_center()
                    .gap(px(6.))
                    .text_color(t.base)
                    .cursor_pointer()
                    .hover(|s| s.underline())
                    .tooltip_text(username.clone())
                    .on_click(move |_, _, cx| {
                        close_modal(cx);
                        crate::shell::navigate(crate::router::Route::User { user: username.clone().into(), project_type: None }, cx);
                    })
                    .child(
                        div()
                            .relative()
                            .flex_none()
                            .child(Avatar::new(AvatarSource::from_icon(friend.avatar_url.as_deref()), px(24.)).circle().tint_by(friend.username.clone()))
                            .when(friend.online, |el| {
                                el.child(
                                    div()
                                        .absolute()
                                        .bottom(px(1.5))
                                        .right(px(-1.5))
                                        .size(px(9.))
                                        .rounded_full()
                                        .border(px(1.5))
                                        .border_color(t.surface_2)
                                        .bg(t.brand),
                                )
                            }),
                    )
                    .child(div().min_w_0().truncate().font_weight(FontWeight::MEDIUM).child(friend.username.clone())),
            )
            .child(button)
            .into_any_element()
    }
}

/// "Your invite link expires in …": hours up to 47, then days.
fn expiry_duration(expires_at: DateTime<Utc>) -> String {
    let millis = (expires_at - Utc::now()).num_milliseconds().max(0) as f64;
    let hours = ((millis / 3_600_000.).ceil() as i64).max(1);
    if hours < 48 {
        fl!("duration-hours", count = hours)
    } else {
        fl!("duration-days", count = ((hours as f64 / 24.).ceil() as i64))
    }
}

impl Render for InviteModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let tab = self.tab.read(cx);
        let can_invite = tab.can_invite();
        let friends = tab.invite_friends();
        let link = tab.link.clone();
        let remaining = tab.remaining_slots();
        for (friend, _) in &friends {
            if !self.friend_order.contains(&friend.id) {
                self.friend_order.push(friend.id.clone());
            }
        }
        let mut sorted = friends.clone();
        sorted.sort_by_key(|(f, _)| self.friend_order.iter().position(|id| id == &f.id).unwrap_or(usize::MAX));

        let target = self.target(cx);
        let matched = self.matched(cx);
        let already = matched.as_ref().is_some_and(|u| {
            friends.iter().any(|(f, s)| *s != Status::Available && (key(&f.id) == key(&u.id) || key(&f.username) == key(&u.username)))
        });
        let can_add = can_invite && !target.is_empty() && matched.is_some() && !already && (self.lookup == Lookup::Loaded || self.selected.is_some());
        let tooltip = if !can_invite {
            Some(if remaining == 0 {
                fl!("app-instance-share-invite-modal-user-limit-reached", limit = USER_LIMIT)
            } else {
                fl!("sharing-invite-players-modal-already-invited")
            })
        } else if already {
            Some(fl!("sharing-invite-players-modal-already-invited").to_string())
        } else {
            None
        };
        let add = Button::new("invite-add")
            .label(fl!("sharing-invite-players-modal-add"))
            .icon("plus")
            .kind(ButtonKind::Colored(ButtonColor::Brand))
            .disabled(!can_add)
            .when_some(tooltip, |b, tip| b.tooltip(tip))
            .on_click(cx.listener(|this, _, _, cx| this.invite_target(cx)));
        let entity = cx.entity();
        let field = div()
            .relative()
            .flex_1()
            .min_w_0()
            .child(InputFrame::new(&self.search).icon("search"))
            .child(
                canvas(move |bounds, _, cx| entity.update(cx, |this, _| this.input_bounds = Some(bounds)), |_, _, _, _| {})
                    .absolute()
                    .inset_0(),
            );

        let mut friend_list = div().flex().flex_col();
        if sorted.is_empty() {
            friend_list = friend_list.child(
                div().min_h(px(128.)).flex().items_center().justify_center().text_color(t.secondary).child(fl!("sharing-invite-players-modal-no-friends")),
            );
        } else {
            let mut rows = div().mx(px(-24.)).flex().flex_col();
            for (i, (friend, status)) in sorted.iter().enumerate() {
                rows = rows.child(self.friend_row(i, friend, *status, can_invite, cx));
            }
            friend_list = friend_list.child(rows);
        }

        let link_section = link.map(|link| {
            let url = format!("{SITE_URL}/share/{}", link.invite_id);
            let copy = url.clone();
            let tab = self.tab.downgrade();
            div()
                .flex_none()
                .p(px(24.))
                .border_t_1()
                .border_color(t.surface_5)
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(div().font_weight(FontWeight::SEMIBOLD).text_color(t.contrast).child(fl!("sharing-invite-players-modal-invite-link-heading")))
                .child(
                    Button::new("invite-link-copy")
                        .size(ButtonSize::Lg)
                        .full_width()
                        .custom(
                            div()
                                .flex_1()
                                .min_w_0()
                                .px(px(16.))
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(8.))
                                .child(div().min_w_0().truncate().font_weight(FontWeight::SEMIBOLD).text_color(t.base).child(url))
                                .child(icon_sized("clipboard-copy", px(20.), t.secondary)),
                        )
                        .on_click(move |_, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()));
                            notify(
                                cx,
                                Toast::new(ToastKind::Success, fl!("sharing-invite-players-modal-link-copied-title")).text(fl!("sharing-invite-players-modal-link-copied-text")),
                            );
                        }),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .text_color(t.base)
                        .child(format!("{}\u{a0}", fl!("sharing-invite-players-modal-invite-expiry-description", duration = expiry_duration(link.expires_at))))
                        .child(
                            div()
                                .id("invite-link-edit")
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(t.blue)
                                .cursor_pointer()
                                .hover(|s| s.underline())
                                .on_click(move |_, window, cx| {
                                    if let Some(tab) = tab.upgrade() {
                                        LinkEditorModal::open(tab, window, cx);
                                    }
                                })
                                .child(fl!("sharing-invite-players-modal-edit-invite-link")),
                        ),
                )
        });
        let suggestions = self.suggestions(window, cx);

        ModalFrame::new(fl!("app-instance-share-invite-modal-heading", name = self.name.to_string())).width(px(544.)).flush().child(
            div()
                .w_full()
                .flex()
                .flex_col()
                .min_h_0()
                .child(
                    div()
                        .flex_none()
                        .p(px(24.))
                        .border_b_1()
                        .border_color(t.surface_5)
                        .child(div().flex().items_start().gap(px(8.)).child(field).child(add)),
                )
                .child(crate::ui::with_scrollbar(
                    div()
                        .id("invite-friends")
                        .flex_1()
                        .min_h_0()
                        .max_h(px(400.))
                        .overflow_y_scroll()
                        .bg(t.surface_2)
                        .px(px(24.))
                        .py(px(16.))
                        .child(
                            div()
                                .mb(px(8.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.base)
                                .child(fl!("sharing-invite-players-modal-friends-heading", count = friends.len())),
                        )
                        .child(friend_list),
                    "invite-friends-scrollbar",
                    None,
                    crate::ui::ScrollbarStyle::Native,
                    window,
                    cx,
                ))
                .children(link_section)
                .children(suggestions),
        )
    }
}

/// `EXPIRY_PRESET_DURATIONS`, in minutes.
fn expiry_presets() -> [(String, i64); 6] {
    [
        (fl!("sharing-invite-players-modal-expiry-in-one-hour"), 60),
        (fl!("sharing-invite-players-modal-expiry-in-six-hours"), 6 * 60),
        (fl!("sharing-invite-players-modal-expiry-in-twelve-hours"), 12 * 60),
        (fl!("sharing-invite-players-modal-expiry-in-one-day"), 24 * 60),
        (fl!("sharing-invite-players-modal-expiry-in-three-days"), 3 * 24 * 60),
        (fl!("sharing-invite-players-modal-expiry-in-seven-days"), 7 * 24 * 60),
    ]
}

fn round_down_minute(time: NaiveDateTime) -> NaiveDateTime {
    time.with_second(0).and_then(|t| t.with_nanosecond(0)).unwrap_or(time)
}

fn round_up_minute(time: NaiveDateTime) -> NaiveDateTime {
    let down = round_down_minute(time);
    if down < time { down + chrono::Duration::minutes(1) } else { down }
}

fn to_utc(time: NaiveDateTime) -> DateTime<Utc> {
    Local.from_local_datetime(&time).earliest().map(|t| t.with_timezone(&Utc)).unwrap_or_else(Utc::now)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ExpiryMode {
    Preset(usize),
    Custom,
}

/// "Edit invite link" (`invite-players-modal-invite-link-editor.vue`): expiry presets or a custom
/// date and time, and the maximum number of uses.
struct LinkEditorModal {
    tab: Entity<ShareTab>,
    reference: NaiveDateTime,
    min: NaiveDateTime,
    max: NaiveDateTime,
    expiry: NaiveDateTime,
    mode: ExpiryMode,
    picker_open: bool,
    custom_open: bool,
    trigger_bounds: Option<Bounds<Pixels>>,
    /// The custom picker's month and chosen day.
    view_month: NaiveDate,
    custom_day: NaiveDate,
    hour: Entity<TextInput>,
    minute: Entity<TextInput>,
    max_uses: Entity<TextInput>,
    max_uses_limit: i32,
    saving: bool,
}

impl LinkEditorModal {
    fn open(tab: Entity<ShareTab>, _window: &mut Window, cx: &mut App) {
        let Some(link) = tab.read(cx).link.clone() else { return };
        let limit = tab.read(cx).remaining_slots() as i32;
        let modal = cx.new(|cx| {
            let reference = Local::now().naive_local();
            let min = round_up_minute(reference + chrono::Duration::hours(1));
            let max = round_down_minute(reference + chrono::Duration::days(7));
            let current = round_down_minute(link.expires_at.with_timezone(&Local).naive_local()).clamp(min, max);
            let duration = (current - reference).num_milliseconds();
            let mode = expiry_presets()
                .iter()
                .enumerate()
                .min_by_key(|(_, (_, minutes))| (duration - minutes * 60_000).abs())
                .filter(|(_, (_, minutes))| (duration - minutes * 60_000).abs() <= 120_000)
                .map(|(i, _)| ExpiryMode::Preset(i))
                .unwrap_or(ExpiryMode::Custom);
            let digits = |c: char| c.is_ascii_digit();
            let hour = cx.new(|cx| TextInput::new("00", cx).with_filter(digits));
            let minute = cx.new(|cx| TextInput::new("00", cx).with_filter(digits));
            let max_uses = cx.new(|cx| {
                let mut input = TextInput::new("", cx).with_filter(digits);
                input.set_text(link.max_uses.min(limit).to_string(), cx);
                input
            });
            cx.subscribe(&max_uses, |this: &mut Self, input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Changed) {
                    let value = input.read(cx).text().parse::<i64>().ok();
                    if let Some(value) = value
                        && value > i64::from(this.max_uses_limit)
                    {
                        let limit = this.max_uses_limit.to_string();
                        input.update(cx, |input, cx| input.set_text(limit, cx));
                    }
                    cx.notify();
                }
            })
            .detach();
            let mut modal = Self {
                tab,
                reference,
                min,
                max,
                expiry: current,
                mode,
                picker_open: false,
                custom_open: false,
                trigger_bounds: None,
                view_month: current.date().with_day(1).unwrap_or(current.date()),
                custom_day: current.date(),
                hour,
                minute,
                max_uses,
                max_uses_limit: limit.max(0),
                saving: false,
            };
            modal.reset_custom(cx);
            modal
        });
        open_modal(modal, cx);
    }

    fn reset_custom(&mut self, cx: &mut Context<Self>) {
        self.custom_day = self.expiry.date();
        self.view_month = self.expiry.date().with_day(1).unwrap_or(self.expiry.date());
        let (hour, minute) = (format!("{:02}", self.expiry.hour()), format!("{:02}", self.expiry.minute()));
        self.hour.update(cx, |input, cx| input.set_text(hour, cx));
        self.minute.update(cx, |input, cx| input.set_text(minute, cx));
    }

    fn custom_value(&self, cx: &App) -> Option<NaiveDateTime> {
        let hour: u32 = self.hour.read(cx).text().parse().ok()?;
        let minute: u32 = self.minute.read(cx).text().parse().ok()?;
        self.custom_day.and_hms_opt(hour, minute, 0)
    }

    fn can_apply(&self, cx: &App) -> bool {
        self.custom_value(cx).is_some_and(|t| t >= self.min && t <= self.max)
    }

    fn max_uses_value(&self, cx: &App) -> Option<i32> {
        self.max_uses.read(cx).text().parse().ok()
    }

    fn can_save(&self, cx: &App) -> bool {
        let uses = self.max_uses_value(cx).unwrap_or(0);
        !self.saving && self.expiry >= self.min && self.expiry <= self.max && uses > 0 && uses <= self.max_uses_limit
    }

    fn select_preset(&mut self, index: usize, cx: &mut Context<Self>) {
        self.mode = ExpiryMode::Preset(index);
        let time = round_down_minute(self.reference + chrono::Duration::minutes(expiry_presets()[index].1));
        self.expiry = time.clamp(self.min, self.max);
        self.picker_open = false;
        cx.notify();
    }

    fn apply_custom(&mut self, cx: &mut Context<Self>) {
        let Some(time) = self.custom_value(cx).filter(|t| *t >= self.min && *t <= self.max) else { return };
        self.mode = ExpiryMode::Custom;
        self.expiry = time;
        self.picker_open = false;
        self.custom_open = false;
        cx.notify();
    }

    fn close_picker(&mut self, cx: &mut Context<Self>) {
        self.picker_open = false;
        self.custom_open = false;
        self.reset_custom(cx);
        cx.notify();
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        if !self.can_save(cx) {
            return;
        }
        let uses = self.max_uses_value(cx).unwrap_or(1).min(self.max_uses_limit);
        self.saving = true;
        cx.notify();
        let weak = cx.weak_entity();
        let done: Rc<dyn Fn(anyhow::Result<()>, &mut App)> = Rc::new(move |result, cx| {
            let _ = weak.update(cx, |this, cx| {
                this.saving = false;
                match result {
                    Ok(()) => close_modal(cx),
                    Err(error) => notify(
                        cx,
                        Toast::new(ToastKind::Error, fl!("sharing-invite-players-modal-update-invite-link-failed-title")).text(shared::error_message(&error)),
                    ),
                }
                cx.notify();
            });
        });
        let expires_at = to_utc(self.expiry);
        self.tab.update(cx, |tab, cx| tab.update_link(expires_at, uses, done, cx));
    }

    fn picker_label(&self) -> String {
        match self.mode {
            ExpiryMode::Preset(i) => expiry_presets()[i].0.to_string(),
            ExpiryMode::Custom => fl!("sharing-invite-players-modal-custom-expiry-value", date = format_date_time(to_utc(self.expiry))),
        }
    }

    fn calendar(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme().clone();
        let month = self.view_month;
        let first_weekday = month.weekday().num_days_from_sunday() as i64;
        let start = month - chrono::Duration::days(first_weekday);
        let (min_day, max_day) = (self.min.date(), self.max.date());
        let prev = month.checked_sub_months(chrono::Months::new(1)).unwrap_or(month);
        let next = month.checked_add_months(chrono::Months::new(1)).unwrap_or(month);
        let can_prev = prev.checked_add_months(chrono::Months::new(1)).is_some_and(|end| end > min_day);
        let can_next = next <= max_day;
        let nav = |id: &'static str, icon: &'static str, enabled: bool, target: NaiveDate, cx: &mut Context<Self>| {
            div()
                .id(id)
                .size(px(32.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(8.))
                .when(!enabled, |el| el.opacity(0.3))
                .when(enabled, |el| {
                    el.cursor_pointer().hover(|s| s.bg(t.surface_4)).on_click(cx.listener(move |this, _, _, cx| {
                        this.view_month = target;
                        cx.notify();
                    }))
                })
                .child(icon_sized(icon, px(20.), t.base))
        };
        let mut grid = div().flex().flex_col().gap(px(2.));
        grid = grid.child(div().flex().children([fl!("labrys-instance-share-sun"), fl!("labrys-instance-share-mon"), fl!("labrys-instance-share-tue"), fl!("labrys-instance-share-wed"), fl!("labrys-instance-share-thu"), fl!("labrys-instance-share-fri"), fl!("labrys-instance-share-sat")].map(|day| {
            div().w(px(40.)).h(px(28.)).flex().items_center().justify_center().text_size(px(12.)).text_color(t.secondary).child(day)
        })));
        let today = Local::now().date_naive();
        for week in 0..6 {
            let mut row = div().flex();
            for weekday in 0..7 {
                let day = start + chrono::Duration::days(week * 7 + weekday);
                let enabled = day >= min_day && day <= max_day;
                let selected = day == self.custom_day;
                let in_month = day.month() == month.month();
                row = row.child(
                    div()
                        .id(SharedString::from(format!("link-day-{day}")))
                        .w(px(40.))
                        .h(px(36.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .text_size(px(14.))
                        .text_color(if in_month { t.contrast } else { t.secondary })
                        .when(day == today && !selected, |el| el.border_1().border_color(t.surface_5))
                        .when(selected, |el| el.bg(t.brand).text_color(t.accent_contrast).font_weight(FontWeight::SEMIBOLD))
                        .when(!enabled, |el| el.opacity(0.3))
                        .when(enabled && !selected, |el| el.cursor_pointer().hover(|s| s.bg(t.surface_4)))
                        .when(enabled, |el| {
                            el.on_click(cx.listener(move |this, _, _, cx| {
                                this.custom_day = day;
                                cx.notify();
                            }))
                        })
                        .child(day.day().to_string()),
                );
            }
            grid = grid.child(row);
        }
        let can_apply = self.can_apply(cx);
        div()
            .flex()
            .flex_col()
            .rounded(px(16.))
            .border_1()
            .border_color(t.surface_5)
            .bg(t.surface_3)
            .p(px(4.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(8.))
                    .p(px(8.))
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(nav("link-prev-month", "chevron-left", can_prev, prev, cx))
                            .child(div().font_weight(FontWeight::SEMIBOLD).text_color(t.contrast).child(crate::i18n::format_date(month.and_hms_opt(12, 0, 0).unwrap_or_default().and_utc(), crate::i18n::DateStyle::MonthYear)))
                            .child(nav("link-next-month", "chevron-right", can_next, next, cx)),
                    )
                    .child(grid)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(div().w(px(56.)).child(InputFrame::new(&self.hour).small().clearable(false)))
                            .child(div().font_weight(FontWeight::SEMIBOLD).text_color(t.contrast).child(":"))
                            .child(div().w(px(56.)).child(InputFrame::new(&self.minute).small().clearable(false))),
                    ),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .p(px(12.))
                    .pt(px(4.))
                    .child(
                        Button::new("link-custom-cancel")
                            .label(fl!("sharing-invite-players-modal-cancel"))
                            .kind(ButtonKind::Outlined(None))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.custom_open = false;
                                this.reset_custom(cx);
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("link-custom-apply")
                            .label(fl!("sharing-invite-players-modal-apply-button"))
                            .kind(ButtonKind::Colored(ButtonColor::Brand))
                            .disabled(!can_apply)
                            .on_click(cx.listener(|this, _, _, cx| this.apply_custom(cx))),
                    ),
            )
            .into_any_element()
    }

    fn picker_list(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let bounds = self.trigger_bounds?;
        if !self.picker_open {
            return None;
        }
        let t = cx.theme().clone();
        let entity = cx.entity();
        let content: AnyElement = if self.custom_open {
            self.calendar(cx)
        } else {
            let selected = match self.mode {
                ExpiryMode::Preset(i) => Some(i),
                ExpiryMode::Custom => None,
            };
            div()
                .flex()
                .flex_col()
                .rounded(px(14.))
                .border_1()
                .border_color(t.surface_5)
                .bg(t.surface_4)
                .overflow_hidden()
                .shadow(vec![
                    gpui::BoxShadow::new(px(0.), px(25.), gpui::hsla(0., 0., 0., 0.25)).blur_radius(px(50.)).spread_radius(px(-12.)),
                ])
                .children(expiry_presets().iter().enumerate().map(|(i, (label, _))| {
                    let chosen = selected == Some(i);
                    div()
                        .id(("link-preset", i))
                        .px(px(16.))
                        .py(px(12.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .line_height(px(20.))
                        .cursor_pointer()
                        .when(i == 0, |el| el.rounded_t(px(13.)))
                        .when(chosen, |el| el.bg(t.green_highlight).text_color(t.green))
                        .when(!chosen, |el| el.text_color(t.base).hover(|s| s.bg(t.hover(t.surface_4))))
                        .on_click(cx.listener(move |this, _, _, cx| this.select_preset(i, cx)))
                        .child(label.clone())
                }))
                .child(
                    div()
                        .id("link-custom")
                        .px(px(16.))
                        .py(px(12.))
                        .border_t_1()
                        .border_color(t.surface_5)
                        .font_weight(FontWeight::SEMIBOLD)
                        .line_height(px(20.))
                        .text_color(t.base)
                        .cursor_pointer()
                        .rounded_b(px(13.))
                        .hover(|s| s.bg(t.surface_5))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.reset_custom(cx);
                            this.custom_open = true;
                            cx.notify();
                        }))
                        .child(fl!("sharing-invite-players-modal-custom-expiry")),
                )
                .into_any_element()
        };
        let width = if self.custom_open { bounds.size.width.max(px(320.)) } else { bounds.size.width };
        Some(
            deferred(
                anchored().attach(bounds, gpui::Anchor::BottomLeft).offset(point(px(0.), px(8.))).child(
                    div()
                        .id("link-expiry-list")
                        .occlude()
                        .on_mouse_down_out(move |event, _, cx| {
                            if !bounds.contains(&event.position) {
                                entity.update(cx, |this, cx| this.close_picker(cx));
                            }
                        })
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .w(width)
                        .child(content),
                ),
            )
            .with_priority(2)
            .into_any_element(),
        )
    }
}

impl Render for LinkEditorModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let saving = self.saving;
        let entity = cx.entity();
        let open = self.picker_open;
        let chevron = icon_sized("chevron-left", px(20.), t.base).with_transformation(gpui::Transformation::rotate(gpui::radians(
            if open { std::f32::consts::FRAC_PI_2 } else { -std::f32::consts::FRAC_PI_2 },
        )));
        let trigger = div()
            .id("link-expiry-trigger")
            .relative()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .w_full()
            .h(px(36.))
            .px(px(12.))
            .rounded(px(12.))
            .bg(t.surface_4)
            .text_color(t.base)
            .font_weight(FontWeight::MEDIUM)
            .shadow(vec![
                crate::ui::ring(t.surface_5, true),
                gpui::BoxShadow::new(px(0.), px(1.), gpui::hsla(0., 0., 0., 0.12)).blur_radius(px(1.)),
            ])
            .when(saving, |el| el.opacity(0.5))
            .when(!saving, |el| {
                el.cursor_pointer().hover(|s| s.bg(t.hover(t.surface_4))).on_click(cx.listener(|this, _, _, cx| {
                    if this.picker_open {
                        this.close_picker(cx);
                    } else {
                        this.picker_open = true;
                        this.custom_open = false;
                        cx.notify();
                    }
                }))
            })
            .child(
                canvas(move |bounds, _, cx| entity.update(cx, |this, _| this.trigger_bounds = Some(bounds)), |_, _, _, _| {})
                    .absolute()
                    .inset_0(),
            )
            .child(div().min_w_0().truncate().child(self.picker_label()))
            .child(chevron);
        let can_save = self.can_save(cx);
        let list = self.picker_list(cx);
        ModalFrame::new(fl!("sharing-invite-players-modal-edit-invite-link-title"))
            .width(px(420.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(24.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .child(div().font_weight(FontWeight::SEMIBOLD).text_color(t.contrast).child(fl!("sharing-invite-players-modal-expiry-label")))
                            .child(trigger),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .child(div().font_weight(FontWeight::SEMIBOLD).text_color(t.contrast).child(fl!("sharing-invite-players-modal-max-uses-label")))
                            .child(InputFrame::new(&self.max_uses).disabled(saving || self.max_uses_limit == 0)),
                    )
                    .children(list),
            )
            .actions(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        Button::new("link-cancel")
                            .label(fl!("sharing-invite-players-modal-cancel"))
                            .icon("x")
                            .disabled(saving)
                            .on_click(|_, _, cx| close_modal(cx)),
                    )
                    .child(
                        Button::new("link-save")
                            .label(fl!("sharing-invite-players-modal-save-button"))
                            .kind(ButtonKind::Colored(ButtonColor::Brand))
                            .disabled(!can_save)
                            .when(saving, |b| b.custom(spinner("link-save-spinner", px(20.), t.accent_contrast)))
                            .when(!saving, |b| b.icon("save"))
                            .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
                    ),
            )
    }
}

/// `SharedInstanceRemoveMemberModal`.
struct RemoveMemberModal {
    tab: WeakEntity<ShareTab>,
    row: Row,
    member_count: usize,
}

impl Render for RemoveMemberModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme();
        let tab = self.tab.clone();
        let user_id = self.row.id.clone();
        let username = self.row.username.clone();
        let mut effects = vec![
            fl!("app-instance-share-remove-user-modal-effect-access"),
            fl!("app-instance-share-remove-user-modal-effect-installed-copy"),
            fl!("app-instance-share-remove-user-modal-effect-invite-again"),
        ];
        if self.member_count == 1 {
            effects.push(fl!("app-instance-share-remove-user-modal-effect-last-user"));
        }
        ModalFrame::new(fl!("app-instance-share-remove-user-modal-header")).width(px(470.)).child(
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(16.))
                .child(Admonition::new(AdmonitionKind::Warning).child(fl!("app-instance-share-remove-user-modal-warning-body", username = username.to_string())))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .p(px(12.))
                        .rounded(px(20.))
                        .bg(t.surface_2)
                        .child(Avatar::new(AvatarSource::from_icon(self.row.avatar_url.as_deref()), px(40.)).circle().tint_by(username.clone()))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .min_w_0()
                                .gap(px(2.))
                                .child(div().truncate().font_weight(FontWeight::MEDIUM).text_color(t.contrast).child(username.clone()))
                                .child(div().text_size(px(14.)).text_color(t.secondary).child(self.row.method.label())),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .child(div().font_weight(FontWeight::SEMIBOLD).text_color(t.contrast).child(fl!("app-instance-share-remove-user-modal-effects-label")))
                        .children(effects.into_iter().map(|effect| {
                            div()
                                .flex()
                                .gap(px(8.))
                                .pl(px(8.))
                                .line_height(px(24.))
                                .text_color(t.base)
                                .child(div().text_color(t.secondary).child("•"))
                                .child(div().flex_1().min_w_0().child(effect))
                        })),
                )
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap(px(8.))
                        .pt(px(4.))
                        .child(
                            Button::new("revoke-cancel")
                                .label(fl!("sharing-invite-players-modal-cancel"))
                                .icon("x")
                                .kind(ButtonKind::Outlined(None))
                                .on_click(|_, _, cx| close_modal(cx)),
                        )
                        .child(
                            Button::new("revoke-confirm")
                                .label(fl!("app-instance-share-remove-user-modal-header"))
                                .icon("user-x")
                                .kind(ButtonKind::Colored(ButtonColor::Orange))
                                .on_click(move |_, _, cx| {
                                    close_modal(cx);
                                    let user_id = user_id.clone();
                                    let _ = tab.update(cx, |this, cx| this.remove(user_id, cx));
                                }),
                        ),
                ),
        )
    }
}

/// `useInlineBackup` state for the app (`provideInstanceBackup`).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Backup {
    Idle,
    BackingUp,
    Complete,
    Failed,
}

/// `provideInstanceBackup().createBackup`: duplicates the instance as "{name} - Backup #{n}".
async fn create_backup(instance_id: String) -> anyhow::Result<()> {
    let instances = theseus::instance::list().await?;
    let Some(source) = instances.iter().find(|i| i.instance.id == instance_id) else {
        anyhow::bail!("instance not found");
    };
    let prefix = format!("{} - Backup #", source.instance.name);
    let next = instances
        .iter()
        .filter_map(|i| i.instance.name.strip_prefix(&prefix))
        .filter_map(|rest| {
            let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
            digits.parse::<u64>().ok()
        })
        .max()
        .map_or(1, |n| n + 1);
    let job = theseus::install::duplicate_instance(instance_id, None, None).await?;
    let backup_id = job.instance_id.clone().or(match job.target {
        theseus::install::model::InstallTarget::NewInstance { instance_id } => instance_id,
        theseus::install::model::InstallTarget::ExistingInstance { instance_id } => Some(instance_id),
    });
    if let Some(backup_id) = backup_id {
        theseus::instance::edit(
            &backup_id,
            theseus::prelude::EditInstance { name: Some(format!("{prefix}{next}")), ..Default::default() },
        )
        .await?;
    }
    Ok(())
}

/// `ConfirmUnlinkModal` with the "Sharing requires unlinking" warning and its `InlineBackupCreator`.
struct UnlinkModal {
    tab: WeakEntity<ShareTab>,
    instance_id: String,
    backup: Backup,
}

impl UnlinkModal {
    fn start_backup(&mut self, cx: &mut Context<Self>) {
        if self.backup == Backup::BackingUp {
            return;
        }
        self.backup = Backup::BackingUp;
        cx.notify();
        let task = crate::backend::run(create_backup(self.instance_id.clone()));
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                if let Err(error) = &result {
                    tracing::warn!("instance backup failed: {error:#}");
                }
                this.backup = if result.is_ok() { Backup::Complete } else { Backup::Failed };
                cx.notify();
            })
        })
        .detach();
    }

    /// `InlineBackupCreator.vue` for an instance.
    fn backup_creator(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme().clone();
        let available = crate::shell::store(cx).read(cx).instance(&self.instance_id).is_some_and(|m| !m.quarantined);
        let backing_up = self.backup == Backup::BackingUp;
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .line_height(gpui::relative(1.15))
            .when(available, |el| {
                el.child(div().text_color(t.base).child(
                    fl!("labrys-instance-share-we-recommend-creating-a-backup-before"),
                ))
                .child(div().flex().items_center().gap(px(8.)).child(match self.backup {
                    Backup::Idle | Backup::BackingUp => Button::new("unlink-backup")
                        .label(if backing_up { fl!("content-inline-backup-backing-up") } else { fl!("content-inline-backup-create-backup") })
                        .disabled(backing_up)
                        .when(backing_up, |b| b.custom(spinner("unlink-backup-spinner", px(20.), t.base)))
                        .when(!backing_up, |b| b.icon("plus"))
                        .on_click(cx.listener(|this, _, _, cx| this.start_backup(cx)))
                        .into_any_element(),
                    Backup::Complete => div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .text_size(px(14.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.green)
                        .child(icon_sized("check-circle", px(20.), t.green))
                        .child(fl!("content-inline-backup-backup-complete"))
                        .into_any_element(),
                    Backup::Failed => div()
                        .text_size(px(14.))
                        .text_color(t.red)
                        .child(fl!("content-inline-backup-backup-failed"))
                        .into_any_element(),
                }))
            })
            .child(div().text_color(t.secondary).child(fl!("content-inline-backup-shift-click-hint")))
            .into_any_element()
    }
}

impl Render for UnlinkModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tab = self.tab.clone();
        let backing_up = self.backup == Backup::BackingUp;
        ModalFrame::new(fl!("content-confirm-unlink-header"))
            .width(px(500.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(24.))
                    .child(
                        Admonition::new(AdmonitionKind::Warning)
                            .header(fl!("app-instance-share-unlink-header"))
                            .child(fl!("app-instance-share-unlink-body")),
                    )
                    .child(self.backup_creator(cx)),
            )
            .actions(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        Button::new("unlink-cancel")
                            .label(fl!("sharing-invite-players-modal-cancel"))
                            .icon("x")
                            .kind(ButtonKind::Outlined(None))
                            .on_click(|_, _, cx| close_modal(cx)),
                    )
                    .child(
                        Button::new("unlink-confirm")
                            .label(fl!("content-confirm-unlink-unlink-button"))
                            .icon("unlink")
                            .kind(ButtonKind::Colored(ButtonColor::Orange))
                            .disabled(backing_up)
                            .on_click(move |_, _, cx| {
                                close_modal(cx);
                                let _ = tab.update(cx, |this, cx| this.unlink(cx));
                            }),
                    ),
            )
    }
}
