//! The User profile page (`pages/User.vue` → `layouts/shared/user-profile/layout.vue`, app
//! variant): header, project-type tabs, the user's projects and collections, and a sidebar with
//! organizations and badges. Modrinth+ badges are left out.

use std::rc::Rc;

use chrono::{DateTime, Utc};
use gpui::{
    Anchor, AnyElement, App, AppContext as _, ClipboardItem, Context, Entity, FontWeight,
    InteractiveElement, IntoElement, ParentElement, Render, SharedString, StatefulInteractiveElement,
    Styled, StyledImage as _, Window, div, img, prelude::FluentBuilder as _, px,
};
use serde_json::Value;

use super::Crumb;
use super::project::install::{self, InstallTarget};
use crate::router::{ProjectTab, Route};
use crate::store::Store;
use crate::theme::{ActiveTheme as _, Theme};
use crate::ui::{
    Admonition, AdmonitionKind, Avatar, AvatarSource, Button, ButtonColor, ButtonKind, ButtonSize,
    MenuItem, ModalFrame, Popper, TabsStyle, TagItem, TextSize as _, TooltipExt as _, close_modal, compact_number,
    compact_number_short, icon_sized, open_menu, open_modal, relative_time, sort_tags_for_display,
    spinner, thousands,
};

const SITE_URL: &str = "https://modrinth.com";

/// `MODRINTH_USER_ID` and `OFFICIAL_ACCOUNT_IDS` from `@modrinth/utils` `users.ts`.
const MODRINTH_USER_ID: &str = "2REoufqX";
const OFFICIAL_ACCOUNT_IDS: [&str; 3] = [MODRINTH_USER_ID, "", "GVFjtWTf"];
const SUPPORT_URL: &str = "https://support.modrinth.com";
const SUPPORT_EMAIL: &str = "support@modrinth.com";

/// Display order of project types (`PROJECT_TYPE_ORDER`).
const TYPE_ORDER: [&str; 7] = ["mod", "resourcepack", "datapack", "shader", "modpack", "plugin", "server"];
/// Which type a multi-type project is listed under (`PROJECT_TYPE_PRECEDENCE`).
const TYPE_PRECEDENCE: [&str; 7] = ["server", "modpack", "datapack", "plugin", "shader", "resourcepack", "mod"];

fn type_title(project_type: &str) -> String {
    match project_type {
        "mod" => fl!("app-browse-project-type-mods"),
        "resourcepack" => fl!("project-type-resourcepack-category"),
        "datapack" => fl!("project-type-datapack-category"),
        "shader" => fl!("project-type-shader-category"),
        "modpack" => fl!("project-type-modpack-category"),
        "plugin" => fl!("project-type-plugin-category"),
        "server" => fl!("project-type-server-category"),
        "collection" => fl!("project-type-collection-plural"),
        _ => fl!("project-type-project-category"),
    }
}

/// `parseProjectTypeRouteParam`: `mods` → `mod`, `collections` → `collection`.
fn parse_type_param(param: Option<&str>) -> Option<String> {
    let param = param.filter(|p| !p.is_empty())?;
    let singular = param.strip_suffix('s').unwrap_or(param);
    Some(if singular == "shaderpack" { "shader".into() } else { singular.to_string() })
}

/// A v3 project from `/v3/user/:id/projects`.
#[derive(Clone)]
struct UserProject {
    id: String,
    name: String,
    summary: String,
    icon_url: Option<String>,
    downloads: u64,
    followers: u64,
    updated: Option<DateTime<Utc>>,
    published: Option<DateTime<Utc>>,
    status: String,
    primary_type: String,
    tags: Vec<String>,
    all_tag_count: usize,
    environment: Option<String>,
    is_server: bool,
}

fn str_list(value: &Value, key: &str) -> Vec<String> {
    value.get(key).and_then(Value::as_array).map(|a| a.iter().filter_map(|s| s.as_str().map(str::to_string)).collect()).unwrap_or_default()
}

fn date(value: &Value, key: &str) -> Option<DateTime<Utc>> {
    value.get(key)?.as_str()?.parse().ok()
}

fn string(value: &Value, key: &str) -> Option<String> {
    value.get(key)?.as_str().map(str::to_string)
}

impl UserProject {
    fn parse(value: &Value) -> Option<Self> {
        let is_server = value.get("minecraft_server").is_some_and(|v| !v.is_null());
        let types = str_list(value, "project_types");
        let primary_type = if is_server {
            "server".to_string()
        } else {
            TYPE_PRECEDENCE.iter().find(|t| types.iter().any(|p| p == *t)).map_or("project".into(), |t| t.to_string())
        };
        let mut tags = str_list(value, "categories");
        if !is_server {
            tags.extend(str_list(value, "loaders"));
            tags.extend(str_list(value, "mrpack_loaders"));
        }
        let all_tag_count = tags.len() + str_list(value, "additional_categories").len();
        Some(Self {
            id: string(value, "id")?,
            name: string(value, "name").unwrap_or_default(),
            summary: string(value, "summary").unwrap_or_default(),
            icon_url: string(value, "icon_url").filter(|s| !s.is_empty()),
            downloads: value.get("downloads").and_then(Value::as_u64).unwrap_or_default(),
            followers: value.get("followers").and_then(Value::as_u64).unwrap_or_default(),
            updated: date(value, "updated"),
            published: date(value, "published"),
            status: string(value, "status").unwrap_or_default(),
            primary_type,
            tags,
            all_tag_count,
            environment: str_list(value, "environment").into_iter().next(),
            is_server,
        })
    }

    /// `projectUserSorting`: by status group, then downloads (or publish date).
    fn sort_key(&self) -> (u8, i64) {
        let (order, by_downloads) = match self.status.as_str() {
            "approved" | "scheduled" => (1, true),
            "archived" => (2, true),
            "unlisted" => (3, true),
            "private" => (4, true),
            "processing" => (5, false),
            "withheld" => (6, false),
            "rejected" => (7, false),
            "draft" => (8, false),
            _ => (9, false),
        };
        let value = if by_downloads { self.downloads as i64 } else { self.published.map_or(0, |d| d.timestamp()) };
        (order, -value)
    }
}

struct Collection {
    id: String,
    name: String,
    description: String,
    icon_url: Option<String>,
    projects: usize,
    status: String,
    updated: Option<DateTime<Utc>>,
    created: Option<DateTime<Utc>>,
}

struct Organization {
    name: String,
    slug: String,
    icon_url: Option<String>,
}

struct Data {
    user: Value,
    id: String,
    username: String,
    avatar_url: Option<String>,
    projects: Vec<UserProject>,
    collections: Vec<Collection>,
    organizations: Vec<Organization>,
}

impl Data {
    fn downloads(&self) -> u64 {
        self.projects.iter().map(|p| p.downloads).sum()
    }

    fn project_types(&self) -> Vec<String> {
        let mut types: Vec<String> = Vec::new();
        for t in TYPE_ORDER {
            if self.projects.iter().any(|p| p.primary_type == t) {
                types.push(t.to_string());
            }
        }
        if !self.collections.is_empty() {
            types.push("collection".into());
        }
        types
    }
}

async fn load(user: String) -> anyhow::Result<Data> {
    let profile = theseus::users::get_user_profile(&user).await?;
    let id = string(&profile, "id").ok_or_else(|| anyhow::anyhow!("user not found"))?;
    let (projects, organizations, collections) = futures::join!(
        theseus::users::get_user_projects(&id),
        theseus::users::get_user_organizations(&id),
        theseus::users::get_user_collections(&id),
    );
    let mut projects: Vec<UserProject> = projects
        .ok()
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default()
        .iter()
        .filter_map(UserProject::parse)
        .collect();
    projects.sort_by_key(UserProject::sort_key);
    let mut organizations: Vec<Organization> = organizations
        .ok()
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default()
        .iter()
        .map(|o| Organization {
            name: string(o, "name").unwrap_or_default(),
            slug: string(o, "slug").unwrap_or_default(),
            icon_url: string(o, "icon_url").filter(|s| !s.is_empty()),
        })
        .collect();
    organizations.sort_by(|a, b| a.name.cmp(&b.name));
    let mut collections: Vec<Collection> = collections
        .ok()
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default()
        .iter()
        .map(|c| Collection {
            id: string(c, "id").unwrap_or_default(),
            name: string(c, "name").unwrap_or_default(),
            description: string(c, "description").unwrap_or_default(),
            icon_url: string(c, "icon_url").filter(|s| !s.is_empty()),
            projects: c.get("projects").and_then(Value::as_array).map_or(0, Vec::len),
            status: string(c, "status").unwrap_or_default(),
            updated: date(c, "updated"),
            created: date(c, "created"),
        })
        .collect();
    collections.sort_by(|a, b| b.updated.cmp(&a.updated).then(b.created.cmp(&a.created)));
    Ok(Data {
        username: string(&profile, "username").unwrap_or_else(|| user.clone()),
        avatar_url: string(&profile, "avatar_url").filter(|s| !s.is_empty()),
        id,
        user: profile,
        projects,
        collections,
        organizations,
    })
}

pub struct UserPage {
    store: Entity<Store>,
    user: SharedString,
    project_type: Option<SharedString>,
    data: Option<Rc<Data>>,
    error: bool,
    blocked: Vec<String>,
}

impl UserPage {
    pub fn new(route: Route, store: Entity<Store>, cx: &mut Context<Self>) -> Self {
        cx.observe(&store, |_, _, cx| cx.notify()).detach();
        let Route::User { user, project_type } = route else { unreachable!("UserPage needs Route::User") };
        let mut page = Self { store, user, project_type, data: None, error: false, blocked: Vec::new() };
        page.load(cx);
        page
    }

    pub fn accepts(&mut self, route: &Route, cx: &mut Context<Self>) -> bool {
        let Route::User { user, project_type } = route else { return false };
        if *user != self.user {
            return false;
        }
        self.project_type = project_type.clone();
        cx.notify();
        true
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        self.error = false;
        let user = self.user.to_string();
        let signed_in = self.store.read(cx).modrinth.is_some();
        let task = crate::backend::run(async move {
            let data = load(user).await?;
            let blocked = if signed_in { theseus::users::get_blocked_users().await.unwrap_or_default() } else { Vec::new() };
            Ok((data, blocked))
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                match result {
                    Ok((data, blocked)) => {
                        this.data = Some(Rc::new(data));
                        this.blocked = blocked;
                    }
                    Err(error) => {
                        tracing::error!("Failed to load user profile: {error:#}");
                        this.error = true;
                    }
                }
                cx.notify();
            })
        })
        .detach();
    }

    pub fn breadcrumbs(&self, _cx: &App) -> Vec<Crumb> {
        match &self.data {
            Some(data) => vec![Crumb::new(data.username.clone()).avatar(AvatarSource::from_icon(data.avatar_url.as_deref()))],
            None => vec![Crumb::new(self.user.clone())],
        }
    }

    fn selected_type(&self) -> Option<String> {
        parse_type_param(self.project_type.as_deref())
    }

    fn is_self(&self, data: &Data, cx: &App) -> bool {
        self.store.read(cx).modrinth.as_ref().is_some_and(|creds| creds.user_id == data.id)
    }

    /// Organizations and badges, shown in the app's right sidebar.
    pub fn sidebar(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let data = self.data.clone()?;
        let t = crate::pages::friends::sidebar_tokens(cx.theme());
        let section = |title: &str, body: AnyElement| {
            div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .p(px(16.))
                .border_b_1()
                .border_color(t.sidebar_border)
                .child(
                    div()
                        .text_size(px(18.))
                        .line_height(px(18.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.contrast)
                        .child(title.to_string()),
                )
                .child(body)
                .into_any_element()
        };
        let mut sections = Vec::new();
        if !data.organizations.is_empty() {
            sections.push(section(
                &fl!("profile-label-organizations"),
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(8.))
                    .children(data.organizations.iter().enumerate().map(|(i, org)| {
                        let url = format!("{SITE_URL}/organization/{}", org.slug);
                        div()
                            .id(("user-org", i))
                            .cursor_pointer()
                            .tooltip_text(org.name.clone())
                            .on_click(move |_, _, _| {
                                let _ = open::that_detached(&url);
                            })
                            .child(Avatar::new(AvatarSource::from_icon(org.icon_url.as_deref()), px(48.)))
                    }))
                    .into_any_element(),
            ));
        }
        let badges = earned_badges(&data);
        if !badges.is_empty() {
            sections.push(section(
                &fl!("profile-label-badges"),
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(8.))
                    .children(badges.into_iter().enumerate().map(|(i, badge)| badge_element(i, badge, &t)))
                    .into_any_element(),
            ));
        }
        Some(div().flex().flex_col().children(sections).into_any_element())
    }

    fn more_menu(&self, data: &Rc<Data>, weak: gpui::WeakEntity<Self>, cx: &App) -> Vec<MenuItem> {
        let signed_in = self.store.read(cx).modrinth.is_some();
        let is_self = self.is_self(data, cx);
        let blocked = self.blocked.contains(&data.id);
        let mut items = Vec::new();
        if is_self {
            items.push(
                MenuItem::new(fl!("profile-button-manage-projects"), |_, _| {
                    let _ = open::that_detached(format!("{SITE_URL}/dashboard/projects"));
                })
                .icon("box"),
            );
            items.push(MenuItem::Divider);
        } else {
            let id = data.id.clone();
            items.push(
                MenuItem::new(fl!("button-report"), move |_, _| {
                    let _ = open::that_detached(format!("{SITE_URL}/report?item=user&itemID={id}"));
                })
                .icon("report")
                .tone(|t| t.red),
            );
            let data = data.clone();
            items.push(
                MenuItem::new(if blocked { fl!("profile-button-unblock") } else { fl!("profile-button-block") }, move |window, cx| {
                    if !signed_in {
                        crate::pages::accounts::modrinth_sign_in(window, cx);
                    } else if blocked {
                        let _ = weak.update(cx, |this, cx| this.set_blocked(false, cx));
                    } else {
                        let weak = weak.clone();
                        let username = data.username.clone();
                        open_modal(cx.new(|_| BlockModal { username, page: weak }), cx);
                    }
                })
                .icon("ban")
                .tone(|t| t.red),
            );
        }
        let id = data.id.clone();
        items.push(
            MenuItem::new(fl!("servers-listing-copy-id-label"), move |_, cx| cx.write_to_clipboard(ClipboardItem::new_string(id.clone())))
                .icon("clipboard-copy"),
        );
        let id = data.id.clone();
        items.push(
            MenuItem::new(fl!("labrys-user-copy-permalink"), move |_, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(format!("{SITE_URL}/user/{id}")))
            })
            .icon("clipboard-copy"),
        );
        items
    }

    fn set_blocked(&mut self, block: bool, cx: &mut Context<Self>) {
        let Some(data) = self.data.clone() else { return };
        let id = data.id.clone();
        let task = crate::backend::run(async move {
            if block { theseus::users::block_user(&id).await? } else { theseus::users::unblock_user(&id).await? }
            Ok(())
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                match result {
                    Ok(()) if block => this.blocked.push(data.id.clone()),
                    Ok(()) => this.blocked.retain(|b| b != &data.id),
                    Err(error) => tracing::error!("Failed to update block: {error:#}"),
                }
                cx.notify();
            })
        })
        .detach();
    }

    fn header(&self, data: &Rc<Data>, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme().clone();
        let modrinth_user = data.id == MODRINTH_USER_ID;
        let official = OFFICIAL_ACCOUNT_IDS.contains(&data.id.as_str());
        let bio = string(&data.user, "bio").map(|b| b.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|b| !b.is_empty()).unwrap_or_else(|| {
            if data.projects.is_empty() { fl!("profile-bio-fallback-user").into() } else { fl!("profile-bio-fallback-creator").into() }
        });
        let summary: AnyElement = if modrinth_user {
            official_bio(&t)
        } else {
            div().max_w(px(704.)).text_color(t.base).line_clamp(2).text_ellipsis().child(bio).into_any_element()
        };
        let count = data.projects.len() as u64;
        let downloads = data.downloads();
        let joined = date(&data.user, "created");
        let bullet = || div().size(px(4.)).rounded_full().bg(t.secondary.opacity(0.3));
        let item = |id: &str, icon: &str, text: String, tooltip: Option<String>| {
            div()
                .id(SharedString::from(id.to_string()))
                .flex()
                .items_center()
                .gap(px(8.))
                .whitespace_nowrap()
                .when_some(tooltip, |el, tip| el.tooltip_text(tip))
                .child(icon_sized(icon, px(20.), t.secondary))
                .child(text)
        };
        let downloads_text = compact_number_short(downloads);
        let mut meta = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(px(11.))
            .gap_y(px(8.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(t.secondary)
            .child(item("user-projects", "box", format!("{} {}", compact_number_short(count as u64), fl!("profile-label-project-count", count = count)), None))
            .child(bullet())
            .child(item(
                "user-downloads",
                "download",
                format!("{downloads_text} {}", fl!("profile-label-download-count", count = downloads)),
                (downloads_text != thousands(downloads)).then(|| thousands(downloads)),
            ));
        if let Some(joined) = joined {
            let tooltip = crate::i18n::format_date(joined, crate::i18n::DateStyle::LongWithTime);
            meta = meta.child(bullet()).child(item("user-joined", "calendar", format!("{} {}", fl!("profile-label-joined"), relative_time(joined, false)), Some(tooltip)));
        }

        let menu_data = data.clone();
        let weak = cx.entity().downgrade();
        let more = Button::icon_button("user-more", "more-vertical", &fl!("app-home-jump-back-in-more-options"))
            .kind(ButtonKind::Quiet(None))
            .size(ButtonSize::Xl)
            .circular(true)
            .on_click(move |event, _, cx| {
                let Some(page) = weak.upgrade() else { return };
                let items = page.read(cx).more_menu(&menu_data, page.downgrade(), cx);
                open_menu(event.position(), Anchor::TopRight, items, cx);
            });
        let edit = self.is_self(data, cx).then(|| {
            Button::new("user-edit")
                .label(fl!("app-instance-action-edit"))
                .icon("edit")
                .size(ButtonSize::Xl)
                .on_click(|_, window, cx| crate::pages::settings::open_profile(window, cx))
        });

        div()
            .flex()
            .items_start()
            .gap(px(16.))
            .pb(px(16.))
            .border_b_1()
            .border_color(t.divider)
            .child(
                Avatar::new(AvatarSource::from_icon(data.avatar_url.as_deref()), px(if modrinth_user { 64. } else { 96. }))
                    .circle()
                    .tint_by(data.username.clone()),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .justify_center()
                    .self_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap(px(8.))
                                    .child(
                                        div()
                                            .text_size(px(24.))
                                            .line_height(px(24.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(t.contrast)
                                            .child(data.username.clone()),
                                    )
                                    .when(official, |el| el.child(official_badge(&t))),
                            )
                            .child(summary),
                    )
                    .when(!modrinth_user, |el| el.child(meta)),
            )
            .child(div().flex().flex_none().items_center().gap(px(8.)).children(edit).child(more))
            .into_any_element()
    }

    fn tabs(&self, data: &Data, cx: &mut Context<Self>) -> Option<AnyElement> {
        let types = data.project_types();
        if types.len() < 2 {
            return None;
        }
        let selected = self.selected_type();
        let index = selected.as_ref().and_then(|s| types.iter().position(|t| t == s)).map_or(0, |i| i + 1);
        let mut bar = crate::ui::Tabs::new("user-tabs", index).style(TabsStyle::Nav).tab(fl!("project-type-all"), None);
        for t in &types {
            bar = bar.tab(type_title(t), None);
        }
        let user = self.user.clone();
        let weak = cx.weak_entity();
        Some(
            div()
                .flex()
                .child(bar.on_select(move |i, _, _, cx| {
                    let project_type = (i > 0).then(|| SharedString::from(format!("{}s", types[i - 1])));
                    let route = Route::User { user: user.clone(), project_type };
                    crate::shell::replace_route(route.clone(), cx);
                    let _ = weak.update(cx, |this, cx| this.accepts(&route, cx));
                }))
                .into_any_element(),
        )
    }

    fn project_card(&self, project: &UserProject, index: usize, show_status: bool, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme().clone();
        let group: SharedString = format!("user-card-{index}").into();
        let id: SharedString = project.id.clone().into();
        let environment = project.environment.as_deref().and_then(environment_tag);
        let tags = sort_tags_for_display(&project.tags);
        let max = 4 + usize::from(environment.is_none());
        let visible: Vec<String> = tags.into_iter().filter(|tag| !(project.is_server && crate::ui::is_loader(tag))).take(max).collect();
        let overflow = project.all_tag_count.saturating_sub(visible.len());

        let action = (!project.is_server).then(|| {
            let modpack = project.primary_type == "modpack";
            let installing = install::is_installing(&project.id, None, cx);
            let target = InstallTarget {
                project_id: project.id.clone(),
                project_type: project.primary_type.clone(),
                title: project.name.clone(),
                icon_url: project.icon_url.clone(),
            };
            Button::new(SharedString::from(format!("user-install-{}", project.id)))
                .label(if installing { fl!("app-instance-card-installing") } else if modpack { fl!("app-modal-install-to-play-install-button") } else { fl!("app-user-project-install-to-instance") })
                .icon(if installing { "spinner" } else if modpack { "download" } else { "plus" })
                .kind(ButtonKind::Outlined(Some(ButtonColor::Brand)))
                .disabled(installing)
                .on_click(move |_, window, cx| install::install(target.clone(), None, None, true, window, cx))
        });

        let stat = |icon: &str, value: u64, tooltip: String| {
            div()
                .id(SharedString::from(format!("user-{icon}-{index}")))
                .flex()
                .items_center()
                .gap(px(8.))
                .h(px(20.))
                .font_weight(FontWeight::MEDIUM)
                .tooltip_text(tooltip)
                .child(icon_sized(icon, px(20.), t.secondary))
                .child(compact_number(value))
        };
        let mut tags_row = div().flex().flex_wrap().items_center().gap(px(4.));
        if let Some((icon, label)) = environment {
            tags_row = tags_row.child(TagItem::new(label).icon(icon));
        }
        for tag in &visible {
            tags_row = tags_row.child(TagItem::tag(tag, true, cx));
        }
        if overflow > 0 {
            tags_row = tags_row.child(TagItem::new(format!("+{overflow}")));
        }
        let has_action = action.is_some();
        let status = (show_status && !project.status.is_empty() && project.status != "approved")
            .then(|| crate::ui::capitalize(&project.status));

        div()
            .id(SharedString::from(format!("user-project-{}", project.id)))
            .group(group.clone())
            .flex()
            .gap(px(12.))
            .p(px(16.))
            .rounded(px(16.))
            .border_1()
            .border_color(t.surface_4)
            .bg(t.surface_3)
            .shadow(super::home::card_shadow())
            .text_color(t.base)
            .cursor_pointer()
            .hover(|s| s.bg(t.hover(t.surface_3)).border_color(t.hover(t.surface_4)))
            .on_click(move |_, _, cx| {
                crate::shell::navigate(Route::Project { id: id.clone(), tab: ProjectTab::Description, instance: None }, cx)
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .flex()
                            .gap(px(12.))
                            .child(Avatar::new(AvatarSource::from_icon(project.icon_url.as_deref()), px(64.)).radius(px(12.)))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(8.))
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(8.))
                                            .child(
                                                div()
                                                    .min_w_0()
                                                    .truncate()
                                                    .text_size(px(20.))
                                                    .line_height(px(20.))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(t.contrast)
                                                    .group_hover(group, |s| s.text_decoration_1())
                                                    .child(project.name.clone()),
                                            )
                                            .when_some(status, |el, status| {
                                                el.child(div().text_sm_tw().font_weight(FontWeight::BOLD).text_color(t.secondary).child(status))
                                            }),
                                    )
                                    .child(div().line_height(px(18.)).line_clamp(2).text_ellipsis().child(project.summary.clone())),
                            ),
                    )
                    .child(div().flex_1())
                    .child(tags_row),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_end()
                    .gap(px(12.))
                    .flex_none()
                    .when_some(action, |el, a| el.child(a))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .when(has_action, |el| el.mt(px(8.)))
                            .when(!project.is_server, |el| {
                                el.child(stat("download", project.downloads, fl!("project-download-count-tooltip", count = project.downloads)))
                            })
                            .child(stat("heart", project.followers, fl!("project-follower-count-tooltip", count = project.followers))),
                    )
                    .when_some(project.updated, |el, updated| {
                        el.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .h(px(20.))
                                .child(icon_sized("history", px(20.), t.secondary))
                                .child(crate::ui::capitalize(&relative_time(updated, false))),
                        )
                    }),
            )
            .into_any_element()
    }

    fn collection_card(&self, collection: &Collection, index: usize, show_status: bool, t: &Theme) -> AnyElement {
        let url = format!("{SITE_URL}/collection/{}", collection.id);
        let group: SharedString = format!("user-collection-{index}").into();
        let status = show_status.then(|| match collection.status.as_str() {
            "listed" => Some(("globe", fl!("omorphia-component-badge-label-listed"))),
            "unlisted" => Some(("link", fl!("omorphia-component-badge-label-unlisted"))),
            "private" => Some(("lock", fl!("omorphia-component-badge-label-private"))),
            "rejected" => Some(("x", fl!("omorphia-component-badge-label-rejected"))),
            _ => None,
        }).flatten();
        let count = collection.projects;
        div()
            .id(("user-collection", index))
            .group(group.clone())
            .flex()
            .flex_col()
            .gap(px(16.))
            .p(px(16.))
            .rounded(px(16.))
            .border_1()
            .border_color(t.surface_4)
            .bg(t.surface_3)
            .shadow(super::home::card_shadow())
            .text_color(t.base)
            .cursor_pointer()
            .hover(|s| s.bg(t.hover(t.surface_3)).border_color(t.hover(t.surface_4)))
            .on_click(move |_, _, _| {
                let _ = open::that_detached(&url);
            })
            .child(
                div()
                    .flex()
                    .gap(px(16.))
                    .child(Avatar::new(AvatarSource::from_icon(collection.icon_url.as_deref()), px(64.)))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .min_w_0()
                            .gap(px(8.))
                            .child(
                                div()
                                    .truncate()
                                    .text_lg_tw()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(t.contrast)
                                    .group_hover(group, |s| s.text_decoration_1())
                                    .child(collection.name.clone()),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.))
                                    .child(icon_sized("library", px(16.), t.base))
                                    .child(fl!("profile-label-collection")),
                            ),
                    ),
            )
            .child(div().flex_1().child(collection.description.clone()))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(16.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .child(icon_sized("box", px(16.), t.base))
                            .child(format!("{} {}", compact_number_short(count as u64), fl!("profile-label-project-count", count = count))),
                    )
                    .when_some(status, |el, (icon, label)| {
                        el.child(div().flex().items_center().gap(px(4.)).child(icon_sized(icon, px(16.), t.base)).child(label))
                    }),
            )
            .into_any_element()
    }
}

/// `EmptyState` without its dot pattern.
fn empty_state(icon: &str, heading: &str, description: Option<&str>, action: Option<AnyElement>, t: &Theme) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .items_center()
        .w_full()
        .py(px(64.))
        .px(px(16.))
        .child(icon_sized(icon, px(72.), t.base))
        .child(
            div()
                .mt(px(24.))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(8.))
                .child(div().text_2xl_tw().font_weight(FontWeight::SEMIBOLD).text_color(t.contrast).child(heading.to_string()))
                .when_some(description, |el, d| el.child(div().text_base_tw().text_color(t.base).child(d.to_string()))),
        )
        .when_some(action, |el, a| el.child(div().mt(px(24.)).child(a)))
        .into_any_element()
}

fn environment_tag(environment: &str) -> Option<(&'static str, String)> {
    Some(match environment {
        "client_or_server" | "client_or_server_prefers_both" => ("globe", fl!("project-card-environment-client-or-server")),
        "client_and_server" => ("globe", fl!("project-card-environment-client-and-server")),
        "client_only" | "client_only_server_optional" => ("client", fl!("project-card-environment-client")),
        "server_only" | "server_only_client_optional" => ("server", fl!("servers-access-page-activity-log-filter-action-group-server")),
        "singleplayer_only" => ("user", fl!("project-card-environment-singleplayer")),
        "dedicated_server_only" => ("server", fl!("project-card-environment-dedicated-server")),
        _ => return None,
    })
}

struct Badge {
    file: String,
    name: String,
    about: Vec<String>,
    link: Option<(&'static str, String)>,
}

/// `UserBadges.vue`, without the Modrinth+ and Hosting badges.
fn earned_badges(data: &Data) -> Vec<Badge> {
    const ALPHA_TESTER: u64 = 1 << 4;
    const EARLY_MODPACK: u64 = 1 << 1;
    const EARLY_RESPACK: u64 = 1 << 2;
    const EARLY_PLUGIN: u64 = 1 << 3;
    let role = string(&data.user, "role").unwrap_or_default();
    let bits = data.user.get("badges").and_then(Value::as_u64).unwrap_or_default();
    let joined = date(&data.user, "created");
    let before = |cutoff: &str| {
        let cutoff: DateTime<Utc> = cutoff.parse().expect("valid cutoff");
        joined.is_some_and(|j| j < cutoff)
    };
    let earliest = |project_type: &str, cutoff: &str| {
        let cutoff: DateTime<Utc> = cutoff.parse().expect("valid cutoff");
        data.projects
            .iter()
            .filter(|p| p.primary_type == project_type)
            .filter_map(|p| p.published)
            .min()
            .is_some_and(|d| d < cutoff)
    };
    let pride = data.user.pointer("/campaigns/pride_26/has_badge").and_then(Value::as_bool) == Some(true);
    let mut badges = Vec::new();
    let mut push = |earned: bool, file: &str, name: &str, about: Vec<String>, link: Option<(&'static str, String)>| {
        if earned {
            badges.push(Badge { file: file.into(), name: name.into(), about, link });
        }
    };
    push(role == "admin" || role == "moderator", "staff", &fl!("user-profile-badge-staff-name"), vec![fl!("user-profile-badge-staff-about-1")], None);
    push(
        role == "moderator",
        "moderator",
        &fl!("user-profile-badge-moderator-name"),
        vec![
            fl!("user-profile-badge-moderator-about-1"),
            fl!("user-profile-badge-moderator-about-2"),
        ],
        None,
    );
    push(
        bits & ALPHA_TESTER != 0 || before("2020-11-30T08:00:00Z"),
        "alpha",
        &fl!("user-profile-badge-alpha-name"),
        vec![fl!("user-profile-badge-alpha-about-1")],
        None,
    );
    push(
        before("2022-02-27T08:00:00Z"),
        "beta",
        &fl!("user-profile-badge-beta-name"),
        vec![fl!("user-profile-badge-beta-about-1")],
        Some(("https://modrinth.com/news/article/modrinth-beta/", fl!("user-profile-badge-beta-link"))),
    );
    push(
        pride,
        "pride",
        &fl!("user-profile-badge-pride-name"),
        vec![fl!("user-profile-badge-pride-about-1")],
        Some(("https://modrinth.com/pride?from=badge", fl!("user-profile-badge-pride-link"))),
    );
    push(
        earliest("modpack", "2022-05-23T00:57:00Z") || bits & EARLY_MODPACK != 0,
        "early-modpack",
        &fl!("user-profile-badge-early-modpack-adopter-name"),
        vec![fl!("user-profile-badge-early-modpack-adopter-about-1")],
        None,
    );
    push(
        earliest("resourcepack", "2022-08-27T23:03:00Z") || bits & EARLY_RESPACK != 0,
        "early-resourcepack",
        &fl!("user-profile-badge-early-resourcepack-adopter-name"),
        vec![fl!("user-profile-badge-early-resourcepack-adopter-about-1")],
        None,
    );
    push(
        earliest("plugin", "2022-08-27T23:03:00Z") || bits & EARLY_PLUGIN != 0,
        "early-plugin",
        &fl!("user-profile-badge-early-plugin-adopter-name"),
        vec![fl!("user-profile-badge-early-plugin-adopter-about-1")],
        None,
    );
    push(
        earliest("datapack", "2023-01-08T02:00:00Z"),
        "early-datapack",
        &fl!("user-profile-badge-early-datapack-adopter-name"),
        vec![fl!("user-profile-badge-early-datapack-adopter-about-1")],
        None,
    );
    push(
        earliest("shader", "2023-01-08T02:00:00Z"),
        "early-shaders",
        &fl!("user-profile-badge-early-shader-adopter-name"),
        vec![fl!("user-profile-badge-early-shader-adopter-about-1")],
        None,
    );
    push(
        earliest("server", "2026-03-04T01:33:00Z"),
        "early-servers",
        &fl!("user-profile-badge-early-server-adopter-name"),
        vec![fl!("user-profile-badge-early-server-adopter-about-1").to_string()],
        None,
    );
    let downloads = data.downloads();
    let tiers: [(u64, &str); 7] = [
        (500_000_000, "500m"),
        (250_000_000, "250m"),
        (100_000_000, "100m"),
        (50_000_000, "50m"),
        (25_000_000, "25m"),
        (10_000_000, "10m"),
        (1_000_000, "1m"),
    ];
    if let Some((threshold, file)) = tiers.into_iter().find(|(threshold, _)| downloads >= *threshold) {
        let sum = thousands(threshold);
        badges.push(Badge {
            file: format!("downloads-{file}"),
            name: fl!("labrys-user-badge-downloads-name", count = sum.clone()),
            about: vec![fl!("user-profile-badge-downloads-about-1", download_sum = sum.clone())],
            link: None,
        });
    }
    badges
}

/// The `PageHeaderBadgeItem` for official accounts: a brand pill with a check badge.
fn official_badge(t: &Theme) -> AnyElement {
    let pill = div()
        .flex()
        .items_center()
        .gap(px(4.))
        .px(px(8.))
        .py(px(4.))
        .rounded_full()
        .border_1()
        .border_color(t.brand_highlight)
        .bg(t.brand_highlight)
        .text_sm_tw()
        .line_height(px(14.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(t.brand)
        .whitespace_nowrap()
        .child(icon_sized("badge-check", px(16.), t.brand))
        .child(fl!("profile-official-account"));
    Popper::new("user-official-badge", pill, |_| div().child(fl!("profile-official-account")).into_any_element())
        .into_any_element()
}

/// `profile.official-account.bio`, with the support site and email as links.
fn official_bio(t: &Theme) -> AnyElement {
    let segments = crate::i18n::rich(&fl!("profile-official-account-bio"))
        .into_iter()
        .map(|mut segment| {
            match segment.tag.as_deref() {
                Some("support-link") => segment.text = SUPPORT_URL.to_string(),
                Some("email") => segment.text = SUPPORT_EMAIL.to_string(),
                _ => {}
            }
            segment
        })
        .collect();
    let link = t.link;
    div()
        .max_w(px(704.))
        .text_color(t.base)
        .line_clamp(2)
        .child(crate::i18n::rich_text(
            "user-official-bio",
            segments,
            move |_| gpui::HighlightStyle { color: Some(link), ..Default::default() },
            |tag, _, _| {
                let target = if tag == "email" { format!("mailto:{SUPPORT_EMAIL}") } else { SUPPORT_URL.to_string() };
                let _ = open::that_detached(target);
            },
        ))
        .into_any_element()
}

/// `UserBadge.vue`: the badge art, linking out when it has a link, with the styled popper
/// listing its name, description lines, and link hint.
fn badge_element(index: usize, badge: Badge, t: &Theme) -> AnyElement {
    let link = badge.link.as_ref().map(|(href, _)| *href);
    let link_message = badge.link.map(|(_, message)| message);
    let hover = t.surface_4;
    let trigger = div()
        .id(("user-badge-link", index))
        .size(px(64.))
        .p(px(2.))
        .rounded(px(16.))
        .when_some(link, move |el, href| {
            el.cursor_pointer().hover(move |s| s.bg(hover)).on_click(move |_, _, _| {
                let _ = open::that_detached(href);
            })
        })
        .child(img(format!("badges/{}.svg", badge.file)).size_full().object_fit(gpui::ObjectFit::Contain));
    let (name, about) = (badge.name, badge.about);
    Popper::new(("user-badge", index), trigger, move |t| {
        div()
            .flex()
            .flex_col()
            .max_w(px(352.))
            .gap(px(2.))
            .line_height(px(17.5))
            .child(div().mb(px(4.)).text_color(t.contrast).child(name.clone()))
            .children(about.iter().map(|line| div().text_color(t.base).child(line.clone())))
            .when_some(link_message.clone(), |el, message| {
                el.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .text_xs_tw()
                        .line_height(px(15.))
                        .text_color(t.secondary)
                        .opacity(0.8)
                        .child(message)
                        .child(icon_sized("external", px(12.), t.secondary)),
                )
            })
            .into_any_element()
    })
    .into_any_element()
}

/// `Block {username}` confirmation.
struct BlockModal {
    username: String,
    page: gpui::WeakEntity<UserPage>,
}

impl Render for BlockModal {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let page = self.page.clone();
        ModalFrame::new(fl!("profile-block-user-title", username = self.username.clone()))
            .width(px(500.))
            .child(Admonition::new(AdmonitionKind::Critical).header(fl!("profile-block-user-admonition-title")).child(fl!("labrys-user-block-admonition-body", username = self.username.clone())))
            .actions(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(Button::new("block-cancel").label(fl!("app-library-group-create-cancel")).icon("x").kind(ButtonKind::Outlined(None)).on_click(|_, _, cx| close_modal(cx)))
                    .child(
                        Button::new("block-confirm")
                            .label(fl!("profile-button-block"))
                            .icon("ban")
                            .kind(ButtonKind::Colored(ButtonColor::Red))
                            .on_click(move |_, _, cx| {
                                let _ = page.update(cx, |page, cx| page.set_blocked(true, cx));
                                close_modal(cx);
                            }),
                    ),
            )
    }
}

impl Render for UserPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let root = div().id("user-page").size_full().overflow_y_scroll();
        let Some(data) = self.data.clone() else {
            let body = if self.error {
                let retry = Button::new("user-retry")
                    .label(fl!("servers-play-retry"))
                    .kind(ButtonKind::Colored(ButtonColor::Brand))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.load(cx);
                        cx.notify();
                    }))
                    .into_any_element();
                empty_state("user-x", &fl!("profile-error-not-found"), Some(&fl!("profile-error-load-description")), Some(retry), &t)
            } else {
                div().py(px(48.)).flex().justify_center().child(spinner("user-loading", px(32.), t.secondary)).into_any_element()
            };
            return crate::ui::with_scrollbar(root.child(div().p(px(24.)).child(body)), "user-page-scrollbar", None, crate::ui::ScrollbarStyle::Page, window, cx);
        };

        let is_self = self.is_self(&data, cx);
        let selected = self.selected_type();
        let header = self.header(&data, cx);
        let tabs = self.tabs(&data, cx);
        let show_collections = selected.is_none() || selected.as_deref() == Some("collection");
        let projects: Vec<UserProject> = match selected.as_deref() {
            Some("collection") => Vec::new(),
            Some(kind) => data.projects.iter().filter(|p| p.primary_type == kind).cloned().collect(),
            None => data.projects.clone(),
        };

        let mut content: Vec<AnyElement> = projects
            .iter()
            .enumerate()
            .map(|(i, p)| self.project_card(p, i, is_self, cx))
            .collect();
        if selected.as_deref() != Some("collection") && projects.is_empty() && (selected.is_some() || data.collections.is_empty()) {
            let action = is_self.then(|| {
                Button::new("user-create-project")
                    .label(fl!("profile-button-create-project"))
                    .kind(ButtonKind::Colored(ButtonColor::Brand))
                    .on_click(|_, _, _| {
                        let _ = open::that_detached(format!("{SITE_URL}/dashboard/projects"));
                    })
                    .into_any_element()
            });
            content.push(empty_state(
                "boxes",
                &fl!("profile-label-no-projects"),
                is_self.then_some(&fl!("profile-label-no-projects-auth-description")),
                action,
                &t,
            ));
        }
        if show_collections && !data.collections.is_empty() {
            // `grid-cols-[repeat(auto-fill,minmax(350px,1fr))]` over the main column.
            let width = window.viewport_size().width - crate::shell::NAV_WIDTH - px(1.) - crate::shell::sidebar_width() - crate::ui::PAGE_GUTTER - px(48.);
            let columns = ((width + px(12.)) / px(362.)).floor().max(1.) as usize;
            let card_width = (width - px(12.) * (columns as f32 - 1.)) / columns as f32;
            content.push(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(12.))
                    .children(
                        data.collections
                            .iter()
                            .enumerate()
                            .map(|(i, c)| div().w(card_width).child(self.collection_card(c, i, is_self, &t))),
                    )
                    .into_any_element(),
            );
        }
        if selected.as_deref() == Some("collection") && data.collections.is_empty() {
            let action = is_self.then(|| {
                Button::new("user-create-collection")
                    .label(fl!("profile-button-create-collection"))
                    .kind(ButtonKind::Colored(ButtonColor::Brand))
                    .on_click(|_, _, _| {
                        let _ = open::that_detached(format!("{SITE_URL}/dashboard/collections"));
                    })
                    .into_any_element()
            });
            content.push(empty_state(
                "library",
                &fl!("profile-label-no-collections"),
                is_self.then_some(&fl!("profile-label-no-collections-auth-description")),
                action,
                &t,
            ));
        }

        let root = root.child(
            div()
                .flex()
                .flex_col()
                .gap(px(16.))
                .p(px(24.))
                .child(header)
                .children(tabs)
                .child(div().flex().flex_col().gap(px(12.)).children(content)),
        );
        crate::ui::with_scrollbar(root, "user-page-scrollbar", None, crate::ui::ScrollbarStyle::Page, window, cx)
    }
}
