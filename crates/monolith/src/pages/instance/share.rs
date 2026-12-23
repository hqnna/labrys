//! The Share tab (`pages/instance/share/index.vue`): the members of a shared instance and inviting friends.

use chrono::{DateTime, Utc};
use gpui::{
    AnyElement, App, AppContext as _, ClipboardItem, Context, Entity, FontWeight, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, WeakEntity, Window, div,
    prelude::FluentBuilder as _, px,
};
use theseus::instance::{SharedInstanceInviteLink, SharedInstanceUsers};

use super::empty_state;
use crate::theme::ActiveTheme as _;
use crate::ui::{
    Admonition, AdmonitionKind, Avatar, AvatarSource, Button, ButtonColor, ButtonKind, ButtonSize, InputEvent, InputFrame, ModalFrame,
    TextInput, close_modal, icon_sized, open_modal, spinner, time_ago,
};

/// `SHARED_INSTANCE_USER_LIMIT`.
const USER_LIMIT: usize = 50;
/// `DEFAULT_INVITE_LINK_MAX_USES`.
const DEFAULT_LINK_MAX_USES: i32 = 10;
const SITE_URL: &str = "https://modrinth.com";

#[derive(Clone)]
struct Member {
    id: String,
    username: String,
    avatar_url: Option<String>,
    joined: Option<DateTime<Utc>>,
    last_played: Option<DateTime<Utc>>,
    owner: bool,
    via_link: bool,
}

pub struct ShareTab {
    id: String,
    members: Vec<Member>,
    loading: bool,
    unable_to_connect: bool,
    limit_reached: bool,
    link: Option<SharedInstanceInviteLink>,
    link_pending: bool,
    search: Entity<TextInput>,
}

fn signed_in(cx: &App) -> bool {
    crate::shell::store(cx).read(cx).modrinth.is_some()
}

impl ShareTab {
    pub fn new(id: String, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| TextInput::new("Search 0 users...", cx));
        cx.subscribe(&search, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Changed) {
                cx.notify();
            }
        })
        .detach();
        let mut tab = Self {
            id,
            members: Vec::new(),
            loading: false,
            unable_to_connect: false,
            limit_reached: false,
            link: None,
            link_pending: false,
            search,
        };
        tab.load(cx);
        super::listen(cx, |this, event, cx| {
            if super::is_instance_event(event, &this.id) && !this.loading {
                this.load(cx);
            }
        });
        tab
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let shared = crate::shell::store(cx)
            .read(cx)
            .instance(&self.id)
            .is_some_and(|meta| meta.shared_instance.is_some());
        if !shared || !signed_in(cx) {
            return;
        }
        self.loading = true;
        let id = self.id.clone();
        let task = crate::backend::run(async move {
            let users = theseus::instance::get_shared_instance_users(&id).await?;
            Ok(resolve_members(users).await?)
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                this.loading = false;
                match result {
                    Ok(members) => {
                        this.unable_to_connect = false;
                        this.set_members(members, cx);
                    }
                    Err(_) => this.unable_to_connect = true,
                }
                cx.notify();
            })
        })
        .detach();
    }

    fn set_members(&mut self, members: Vec<Member>, cx: &mut Context<Self>) {
        self.members = members;
        let placeholder = format!("Search {} users...", self.members.len());
        self.search.update(cx, |input, _| input.set_placeholder(placeholder));
    }

    fn remaining_slots(&self) -> usize {
        USER_LIMIT.saturating_sub(self.members.len())
    }

    /// `showInvitePlayers`: sign in first, then make sure an invite link exists and open the modal.
    fn invite(&mut self, cx: &mut Context<Self>) {
        if !signed_in(cx) {
            open_modal(cx.new(|_| AccountRequiredModal), cx);
            return;
        }
        if self.remaining_slots() == 0 || self.link_pending {
            return;
        }
        if self.link.is_some() {
            self.open_invite_modal(cx);
            return;
        }
        self.link_pending = true;
        cx.notify();
        let id = self.id.clone();
        let max_uses = DEFAULT_LINK_MAX_USES.min(self.remaining_slots() as i32);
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

    fn operation_error(&mut self, error: anyhow::Error, cx: &mut Context<Self>) {
        let message = format!("{error:#}").to_lowercase();
        if message.contains("limit") && message.contains("shared") {
            self.limit_reached = true;
        } else {
            super::show_error("Couldn't share the instance", &error, cx);
        }
    }

    fn open_invite_modal(&mut self, cx: &mut Context<Self>) {
        let Some(link) = self.link.clone() else { return };
        let name = crate::shell::store(cx)
            .read(cx)
            .instance(&self.id)
            .map(|meta| meta.instance.name.clone())
            .unwrap_or_default();
        let tab = cx.weak_entity();
        let invited: Vec<String> = self.members.iter().map(|m| m.id.clone()).collect();
        let modal = cx.new(|cx| InviteModal::new(tab, self.id.clone(), name, link, invited, cx));
        open_modal(modal, cx);
    }

    fn remove(&mut self, member: Member, cx: &mut Context<Self>) {
        let tab = cx.weak_entity();
        let count = self.members.len();
        let modal = cx.new(|_| RemoveMemberModal { tab, member, member_count: count });
        open_modal(modal, cx);
    }

    fn confirm_remove(&mut self, user_id: String, cx: &mut Context<Self>) {
        let id = self.id.clone();
        let task = crate::backend::run(async move {
            let users = theseus::instance::remove_shared_instance_users(&id, vec![user_id], false).await?;
            Ok(resolve_members(users).await?)
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                match result {
                    Ok(members) => this.set_members(members, cx),
                    Err(error) => this.operation_error(error, cx),
                }
                cx.notify();
            })
        })
        .detach();
    }

    fn members_table(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme();
        let query = self.search.read(cx).text().to_lowercase();
        let mut rows: Vec<&Member> =
            self.members.iter().filter(|m| query.is_empty() || m.username.to_lowercase().contains(&query)).collect();
        rows.sort_by(|a, b| b.owner.cmp(&a.owner).then_with(|| a.username.to_lowercase().cmp(&b.username.to_lowercase())));
        let weak = cx.weak_entity();
        let invite = Button::new("share-invite")
            .label("Invite friends")
            .size(ButtonSize::Lg)
            .kind(ButtonKind::Colored(ButtonColor::Brand))
            .disabled(self.remaining_slots() == 0 || self.link_pending)
            .icon("user-plus")
            .on_click(move |_, _, cx| {
                let _ = weak.update(cx, |this, cx| this.invite(cx));
            });
        let header_cell = |label: &str| {
            div()
                .flex_1()
                .text_size(px(14.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(t.secondary)
                .child(label.to_string())
        };
        let mut table = div()
            .flex()
            .flex_col()
            .rounded(px(16.))
            .border_1()
            .border_color(t.surface_5)
            .overflow_hidden()
            .child(
                div()
                    .flex()
                    .items_center()
                    .h(px(48.))
                    .px(px(16.))
                    .bg(t.surface_3)
                    .child(header_cell("Username"))
                    .child(header_cell("Joined"))
                    .child(header_cell("Last played"))
                    .child(div().w(px(80.)).flex().justify_end().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).text_color(t.secondary).child("Actions")),
            );
        if rows.is_empty() {
            table = table.child(
                div()
                    .h(px(256.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(t.surface_2)
                    .text_color(t.secondary)
                    .child(if self.members.is_empty() { "No users have joined yet" } else { "No users match your filters." }),
            );
        }
        for (i, member) in rows.into_iter().enumerate() {
            let weak = cx.weak_entity();
            let m = member.clone();
            let username = member.username.clone();
            table = table.child(
                div()
                    .flex()
                    .items_center()
                    .h(px(56.))
                    .px(px(16.))
                    .bg(t.surface_2)
                    .border_t_1()
                    .border_color(t.surface_5)
                    .child(
                        div()
                            .id(("share-user", i))
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .cursor_pointer()
                            .hover(|s| s.underline())
                            .on_click(move |_, _, _| {
                                let _ = open::that_detached(format!("{SITE_URL}/user/{username}"));
                            })
                            .child(
                                Avatar::new(AvatarSource::from_icon(member.avatar_url.as_deref()), px(24.))
                                    .circle()
                                    .tint_by(member.username.clone()),
                            )
                            .child(div().truncate().font_weight(FontWeight::MEDIUM).text_color(t.base).child(member.username.clone())),
                    )
                    .child(div().flex_1().text_color(t.base).children(member.joined.map(time_ago)).when(
                        member.joined.is_none(),
                        |el| el.child(
                            div()
                                .h(px(28.))
                                .w_auto()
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
                                .child("Pending"),
                        ),
                    ))
                    .child(
                        div()
                            .flex_1()
                            .text_color(t.base)
                            .child(member.last_played.map(time_ago).unwrap_or_else(|| "Never".to_string())),
                    )
                    .child(
                        div().w(px(80.)).flex().justify_end().when(!member.owner, |el| {
                            el.child(
                                Button::icon_button(("share-revoke", i), "x", "Revoke access")
                                    .kind(ButtonKind::Quiet(None))
                                    .tooltip("Revoke access")
                                    .on_click(move |_, _, cx| {
                                        let m = m.clone();
                                        let _ = weak.update(cx, |this, cx| this.remove(m, cx));
                                    }),
                            )
                        }),
                    ),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().flex_1().child(InputFrame::new(&self.search).icon("search").medium()))
                    .child(invite),
            )
            .child(table)
            .into_any_element()
    }
}

/// Looks up usernames and avatars for the members of a shared instance.
async fn resolve_members(users: SharedInstanceUsers) -> theseus::Result<Vec<Member>> {
    let ids: Vec<&str> = users.users.iter().map(|u| u.id.as_str()).collect();
    let profiles = if ids.is_empty() { Vec::new() } else { theseus::cache::get_user_many(&ids, None).await? };
    Ok(users
        .users
        .iter()
        .map(|user| {
            let profile = profiles.iter().find(|p| p.id == user.id);
            Member {
                id: user.id.clone(),
                username: profile.map(|p| p.username.clone()).unwrap_or_else(|| user.id.clone()),
                avatar_url: profile.and_then(|p| p.avatar_url.clone()),
                joined: user.joined_at,
                last_played: user.last_played,
                owner: user.join_type == theseus::instance::SharedInstanceJoinType::Owner,
                via_link: user.join_type == theseus::instance::SharedInstanceJoinType::Link,
            }
        })
        .collect())
}

impl Render for ShareTab {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let store = crate::shell::store(cx).read(cx);
        let Some(meta) = store.instance(&self.id) else { return div().into_any_element() };
        if meta.quarantined {
            return div().into_any_element();
        }
        let shared = meta.shared_instance.is_some();
        if self.unable_to_connect {
            return empty_state(
                "unplug",
                "Unable to connect",
                "The shared instances service is not accessible at the moment, please try again later",
                Vec::new(),
                cx,
            );
        }
        if self.loading && self.members.is_empty() {
            return div().h(px(256.)).into_any_element();
        }
        if !self.members.is_empty() || shared {
            return self.members_table(cx);
        }
        if self.limit_reached {
            let manage = Button::new("share-manage")
                .label("Manage shared instances")
                .icon("library")
                .size(ButtonSize::Lg)
                .kind(ButtonKind::Colored(ButtonColor::Brand))
                .on_click(|_, _, cx| crate::shell::navigate(crate::router::Route::Home, cx));
            return empty_state(
                "circle-slash",
                "Shared instance limit reached",
                "",
                vec![manage.into_any_element()],
                cx,
            );
        }
        let weak = cx.weak_entity();
        let pending = self.link_pending;
        let invite = Button::new("share-invite-empty")
            .label("Invite friends")
            .size(ButtonSize::Lg)
            .kind(ButtonKind::Colored(ButtonColor::Brand))
            .disabled(pending || self.remaining_slots() == 0)
            .when(pending, |b| b.custom(spinner("share-invite-spinner", px(20.), cx.theme().accent_contrast)))
            .when(!pending, |b| b.icon("user-plus"))
            .on_click(move |_, _, cx| {
                let _ = weak.update(cx, |this, cx| this.invite(cx));
            });
        empty_state(
            "users",
            "No friends invited",
            "You can share this instance with your friends!",
            vec![invite.into_any_element()],
            cx,
        )
    }
}

/// `ModrinthAccountRequiredModal` (the sign-in step; the browser step is the app's sign-in modal).
pub struct AccountRequiredModal;

impl Render for AccountRequiredModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme();
        ModalFrame::new("Account required").width(px(548.)).child(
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
                                .child("Sign in to a Modrinth account"),
                        )
                        .child(div().text_color(t.base).line_height(px(24.)).child(
                            "You'll need to sign into your Modrinth account before you can use this feature.",
                        )),
                )
                .child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .child(
                            div().flex_1().child(
                                Button::new("account-required-create")
                                    .label("Create an account")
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
                                    .label("Sign in to Modrinth")
                                    .icon("log-in")
                                    .kind(ButtonKind::Colored(ButtonColor::Brand))
                                    .full_width()
                                    .on_click(|_, window, cx| {
                                        close_modal(cx);
                                        crate::pages::accounts::modrinth_sign_in(window, cx);
                                    }),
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
                        .child("Having trouble signing in?")
                        .child(
                            div()
                                .id("account-required-support")
                                .text_color(t.blue)
                                .cursor_pointer()
                                .hover(|s| s.underline())
                                .on_click(|_, _, _| {
                                    let _ = open::that_detached("https://support.modrinth.com");
                                })
                                .child("Get support"),
                        ),
                ),
        )
    }
}

#[derive(Clone)]
struct Candidate {
    id: String,
    username: String,
    avatar_url: Option<String>,
}

/// `InvitePlayersModal`: invite by username or from the friends list, or copy the invite link.
struct InviteModal {
    tab: WeakEntity<ShareTab>,
    instance_id: String,
    name: String,
    link: SharedInstanceInviteLink,
    search: Entity<TextInput>,
    friends: Option<Vec<Candidate>>,
    results: Vec<Candidate>,
    searching: bool,
    invited: Vec<String>,
    inviting: Option<String>,
    copied: bool,
}

impl InviteModal {
    fn new(
        tab: WeakEntity<ShareTab>,
        instance_id: String,
        name: String,
        link: SharedInstanceInviteLink,
        invited: Vec<String>,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| TextInput::new("Enter Modrinth username", cx));
        cx.subscribe(&search, |this: &mut Self, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Changed) {
                this.run_search(cx);
            }
        })
        .detach();
        let task = crate::backend::run(async move {
            let friends = theseus::friends::friends().await?;
            let ids: Vec<&str> = friends.iter().filter(|f| f.accepted).map(|f| f.friend_id.as_str()).collect();
            let users = if ids.is_empty() { Vec::new() } else { theseus::cache::get_user_many(&ids, None).await? };
            Ok(users
                .into_iter()
                .map(|u| Candidate { id: u.id, username: u.username, avatar_url: u.avatar_url })
                .collect::<Vec<_>>())
        });
        cx.spawn(async move |this, cx| {
            let friends = task.await.unwrap_or_default();
            this.update(cx, |this, cx| {
                this.friends = Some(friends);
                cx.notify();
            })
        })
        .detach();
        Self {
            tab,
            instance_id,
            name,
            link,
            search,
            friends: None,
            results: Vec::new(),
            searching: false,
            invited,
            inviting: None,
            copied: false,
        }
    }

    fn run_search(&mut self, cx: &mut Context<Self>) {
        let query = self.search.read(cx).text().trim().to_string();
        if query.len() < 2 {
            self.results.clear();
            cx.notify();
            return;
        }
        self.searching = true;
        let q = query.clone();
        let task = crate::backend::run(async move { Ok(theseus::users::search_user(&q).await?) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                if this.search.read(cx).text().trim() != query {
                    return;
                }
                this.searching = false;
                this.results = result
                    .unwrap_or_default()
                    .into_iter()
                    .map(|u| Candidate { id: u.id, username: u.username, avatar_url: u.avatar_url })
                    .collect();
                cx.notify();
            })
        })
        .detach();
    }

    fn invite(&mut self, user: Candidate, cx: &mut Context<Self>) {
        if self.inviting.is_some() || self.invited.contains(&user.id) {
            return;
        }
        self.inviting = Some(user.id.clone());
        cx.notify();
        let id = self.instance_id.clone();
        let user_id = user.id.clone();
        let task = crate::backend::run(async move {
            let users = theseus::instance::invite_shared_instance_users(&id, vec![user_id]).await?;
            Ok(resolve_members(users).await?)
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                this.inviting = None;
                match result {
                    Ok(members) => {
                        this.invited.push(user.id.clone());
                        let _ = this.tab.update(cx, |tab, cx| {
                            tab.set_members(members, cx);
                            cx.notify();
                        });
                    }
                    Err(error) => {
                        let _ = this.tab.update(cx, |tab, cx| tab.operation_error(error, cx));
                    }
                }
                cx.notify();
            })
        })
        .detach();
    }

    fn user_row(&self, prefix: &'static str, i: usize, user: &Candidate, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme();
        let added = self.invited.contains(&user.id);
        let pending = self.inviting.as_deref() == Some(user.id.as_str());
        let weak = cx.weak_entity();
        let u = user.clone();
        let username = user.username.clone();
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .h(px(40.))
            .px(px(24.))
            .child(
                div()
                    .id((prefix, i))
                    .flex()
                    .min_w_0()
                    .items_center()
                    .gap(px(6.))
                    .cursor_pointer()
                    .hover(|s| s.underline())
                    .on_click(move |_, _, _| {
                        let _ = open::that_detached(format!("{SITE_URL}/user/{username}"));
                    })
                    .child(Avatar::new(AvatarSource::from_icon(user.avatar_url.as_deref()), px(24.)).circle().tint_by(user.username.clone()))
                    .child(div().truncate().font_weight(FontWeight::MEDIUM).text_color(t.base).child(user.username.clone())),
            )
            .child(if added {
                Button::new((prefix, i + 10_000)).label("Added").icon("check").kind(ButtonKind::Quiet(None)).disabled(true)
            } else {
                Button::new((prefix, i + 10_000))
                    .label("Invite")
                    .kind(ButtonKind::Quiet(None))
                    .disabled(pending || self.inviting.is_some())
                    .on_click(move |_, _, cx| {
                        let u = u.clone();
                        let _ = weak.update(cx, |this, cx| this.invite(u, cx));
                    })
            })
            .into_any_element()
    }
}

impl Render for InviteModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let query = self.search.read(cx).text().trim().to_lowercase();
        let target = self.results.iter().find(|u| u.username.to_lowercase() == query).cloned();
        let already = target.as_ref().is_some_and(|u| self.invited.contains(&u.id));
        let weak = cx.weak_entity();
        let add_target = target.clone();
        let add = Button::new("invite-add")
            .label("Add")
            .icon("plus")
            .kind(ButtonKind::Colored(ButtonColor::Brand))
            .disabled(target.is_none() || already || self.inviting.is_some())
            .when(already, |b| b.tooltip("This user has already been invited."))
            .on_click(move |_, _, cx| {
                if let Some(user) = add_target.clone() {
                    let _ = weak.update(cx, |this, cx| this.invite(user, cx));
                }
            });

        let mut suggestions = div().flex().flex_col();
        let show_results = query.len() >= 2;
        if show_results {
            if self.results.is_empty() {
                suggestions = suggestions.child(
                    div().px(px(12.)).py(px(8.)).text_color(t.secondary).child(if self.searching {
                        "Searching..."
                    } else {
                        "No matching users found."
                    }),
                );
            }
            for (i, user) in self.results.clone().iter().take(5).enumerate() {
                suggestions = suggestions.child(self.user_row("invite-result", i, user, cx));
            }
        }

        let friends = self.friends.clone();
        let friend_count = friends.as_ref().map_or(0, |f| f.len());
        let mut friend_list = div().flex().flex_col().mx(px(-24.));
        match &friends {
            Some(list) if !list.is_empty() => {
                let mut list = list.clone();
                list.sort_by_key(|u| u.username.to_lowercase());
                for (i, user) in list.iter().enumerate() {
                    friend_list = friend_list.child(self.user_row("invite-friend", i, user, cx));
                }
            }
            _ => {
                friend_list = friend_list.child(
                    div()
                        .min_h(px(128.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_color(t.secondary)
                        .child(if friends.is_none() { "Loading..." } else { "No friends found." }),
                );
            }
        }

        let link = format!("{SITE_URL}/share/{}", self.link.invite_id);
        let expires = humanize_until(self.link.expires_at);
        let copy = link.clone();
        let weak = cx.weak_entity();
        ModalFrame::new(format!("Share {}", self.name)).width(px(544.)).flush_scroll().child(
            div()
                .flex()
                .flex_col()
                .child(
                    div()
                        .p(px(24.))
                        .border_b_1()
                        .border_color(t.surface_5)
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .child(
                            div()
                                .flex()
                                .items_start()
                                .gap(px(8.))
                                .child(div().flex_1().min_w_0().child(InputFrame::new(&self.search).icon("search")))
                                .child(add),
                        )
                        .when(show_results, |el| {
                            el.child(div().rounded(px(12.)).bg(t.surface_4).py(px(4.)).mx(px(-0.)).child(suggestions))
                        }),
                )
                .child(
                    div()
                        .bg(t.surface_2)
                        .px(px(24.))
                        .py(px(16.))
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .mb(px(8.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.base)
                                .child(format!("Your friends - {friend_count}")),
                        )
                        .child(friend_list),
                )
                .child(
                    div()
                        .p(px(24.))
                        .border_t_1()
                        .border_color(t.surface_5)
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .child(div().font_weight(FontWeight::SEMIBOLD).text_color(t.contrast).child("Or use an invite link"))
                        .child(
                            div()
                                .id("invite-link-copy")
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(8.))
                                .h(px(40.))
                                .px(px(16.))
                                .rounded(px(14.))
                                .bg(t.surface_4)
                                .cursor_pointer()
                                .hover(|s| s.opacity(0.9))
                                .on_click(move |_, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()));
                                    let _ = weak.update(cx, |this, cx| {
                                        this.copied = true;
                                        cx.notify();
                                    });
                                })
                                .child(div().truncate().font_weight(FontWeight::SEMIBOLD).text_color(t.base).child(link))
                                .child(icon_sized(if self.copied { "check" } else { "clipboard-copy" }, px(20.), t.secondary)),
                        )
                        .child(
                            div()
                                .text_color(t.base)
                                .child(SharedString::from(format!("Your invite link expires in {expires}."))),
                        ),
                ),
        )
    }
}

/// A rough "in N days/hours/minutes" duration until `time`.
fn humanize_until(time: DateTime<Utc>) -> String {
    let secs = (time - Utc::now()).num_seconds().max(0);
    let (n, unit) = if secs >= 86_400 {
        (secs / 86_400, "day")
    } else if secs >= 3_600 {
        (secs / 3_600, "hour")
    } else {
        ((secs / 60).max(1), "minute")
    };
    format!("{n} {unit}{}", if n == 1 { "" } else { "s" })
}

/// `SharedInstanceRemoveMemberModal`.
struct RemoveMemberModal {
    tab: WeakEntity<ShareTab>,
    member: Member,
    member_count: usize,
}

impl Render for RemoveMemberModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme();
        let tab = self.tab.clone();
        let user_id = self.member.id.clone();
        let username = self.member.username.clone();
        let mut effects = vec![
            "They will no longer receive updates for this shared instance",
            "Any copy they already installed will stay on their device",
            "You can invite them again later",
        ];
        if self.member_count <= 2 {
            effects.push("This is the last user, sharing will be turned off for this instance");
        }
        ModalFrame::new("Revoke access").width(px(470.)).child(
            div()
                .flex()
                .flex_col()
                .gap(px(16.))
                .child(Admonition::new(AdmonitionKind::Warning).child(format!(
                    "If you revoke {username}'s access to this shared instance, you'll need to invite them again before they can receive updates."
                )))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .p(px(12.))
                        .rounded(px(20.))
                        .bg(t.surface_2)
                        .child(
                            Avatar::new(AvatarSource::from_icon(self.member.avatar_url.as_deref()), px(40.))
                                .circle()
                                .tint_by(username.clone()),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .min_w_0()
                                .gap(px(2.))
                                .child(div().truncate().font_weight(FontWeight::MEDIUM).text_color(t.contrast).child(username.clone()))
                                .child(div().text_size(px(14.)).text_color(t.secondary).child(if self.member.via_link {
                                    "Share link"
                                } else {
                                    "Direct invite"
                                })),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .child(div().font_weight(FontWeight::SEMIBOLD).text_color(t.contrast).child("What happens?"))
                        .children(effects.into_iter().map(|effect| {
                            div()
                                .flex()
                                .gap(px(8.))
                                .pl(px(8.))
                                .line_height(px(24.))
                                .text_color(t.base)
                                .child(div().text_color(t.secondary).child("•"))
                                .child(effect)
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
                                .label("Cancel")
                                .icon("x")
                                .kind(ButtonKind::Outlined(None))
                                .on_click(|_, _, cx| close_modal(cx)),
                        )
                        .child(
                            Button::new("revoke-confirm")
                                .label("Revoke access")
                                .icon("user-x")
                                .kind(ButtonKind::Colored(ButtonColor::Orange))
                                .on_click(move |_, _, cx| {
                                    close_modal(cx);
                                    let user_id = user_id.clone();
                                    let _ = tab.update(cx, |this, cx| this.confirm_remove(user_id, cx));
                                }),
                        ),
                ),
        )
    }
}
