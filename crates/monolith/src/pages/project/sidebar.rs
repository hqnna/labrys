//! The project info sidebar (`ProjectSidebarCompatibility`, `Links`, `Tags`, `Creators`, `Details`).

use gpui::{
    AnyElement, App, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, prelude::FluentBuilder as _, px,
};

use super::{Data, ProjectPage};
use crate::pages::browse::data;
use crate::theme::{ActiveTheme as _, Theme};
use crate::ui::{
    Avatar, AvatarSource, TagItem, Tooltip, capitalize, format_category, format_loader,
    format_versions_for_display, icon_sized, loader_icon, platform_color, relative_time,
};

fn section(body: impl IntoElement, t: &Theme) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(12.))
        .p(px(16.))
        .border_b_1()
        .border_color(t.divider)
        .child(body)
        .into_any_element()
}

fn title(text: &str, t: &Theme) -> impl IntoElement {
    div()
        .text_size(px(18.))
        .line_height(px(18.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(t.contrast)
        .child(text.to_string())
}

fn subheading(text: &str, t: &Theme) -> impl IntoElement {
    div().line_height(px(16.)).text_color(t.base).child(text.to_string())
}

fn tag_row(tags: Vec<AnyElement>) -> impl IntoElement {
    div().flex().flex_wrap().gap(px(4.)).children(tags)
}

/// `EnvironmentTags.vue`: labels for v3 environment values.
pub(super) fn environment_tags(environments: &[String]) -> Vec<(&'static str, &'static str)> {
    const TAGS: [(&str, &str, &[&str]); 6] = [
        ("client", "Client-side", &["client_only", "client_only_server_optional", "client_or_server", "client_or_server_prefers_both"]),
        ("server", "Server-side", &["server_only", "server_only_client_optional", "client_or_server", "client_or_server_prefers_both"]),
        ("server", "Dedicated servers only", &["dedicated_server_only"]),
        ("user", "Singleplayer only", &["singleplayer_only"]),
        ("user", "Singleplayer", &["server_only"]),
        (
            "monitor-smartphone",
            "Client and server",
            &["client_and_server", "client_only_server_optional", "server_only_client_optional", "client_or_server_prefers_both"],
        ),
    ];
    TAGS.iter()
        .filter(|(_, _, envs)| environments.iter().any(|e| envs.contains(&e.as_str())))
        .map(|(icon, label, _)| (*icon, *label))
        .collect()
}

fn compatibility(d: &Data, t: &Theme, cx: &App) -> Option<AnyElement> {
    let project = &d.project;
    if project.versions.is_empty() || d.project_type() == "minecraft_java_server" {
        return None;
    }
    let mut body = div().flex().flex_col().gap(px(12.)).child(title("Compatibility", t));

    let versions = match data::tags(cx) {
        Some(tags) => format_versions_for_display(&project.game_versions, &tags.version_tags()),
        None => project.game_versions.clone(),
    };
    body = body.child(
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(subheading("Minecraft: Java Edition", t))
            .child(tag_row(versions.into_iter().map(|v| TagItem::new(v).into_any_element()).collect())),
    );

    if d.project_type() != "resourcepack" {
        let mrpack = d.v3_str_list("mrpack_loaders");
        let is_modpack = d.v3_str_list("project_types").iter().any(|p| p == "modpack");
        let no_loader = (is_modpack && mrpack.len() == 1 && mrpack[0] == "minecraft")
            || (d.v3.get("mrpack_loaders").is_some() && mrpack.is_empty());
        let tags: Vec<AnyElement> = if no_loader {
            vec![TagItem::new("No mod loader").into_any_element()]
        } else {
            project
                .loaders
                .iter()
                .map(|l| {
                    let mut tag = TagItem::new(format_loader(l));
                    if let Some(icon) = loader_icon(l) {
                        tag = tag.icon(&icon);
                    }
                    if let Some(color) = platform_color(l, t) {
                        tag = tag.color(color);
                    }
                    tag.into_any_element()
                })
                .collect()
        };
        body = body.child(div().flex().flex_col().gap(px(12.)).child(subheading("Platforms", t)).child(tag_row(tags)));
    }

    let environments = d.v3_str_list("environment");
    let types = d.v3_str_list("project_types");
    let show_envs = types.iter().any(|p| p == "mod" || p == "modpack") && environments.iter().any(|e| e != "unknown");
    if show_envs {
        let tags = environment_tags(&environments)
            .into_iter()
            .map(|(icon, label)| TagItem::new(label).icon(icon).into_any_element())
            .collect();
        body = body.child(
            div().flex().flex_col().gap(px(12.)).child(subheading("Supported environments", t)).child(tag_row(tags)),
        );
    }
    Some(section(body, t))
}

fn link_row(id: String, icon: AnyElement, label: String, url: String, t: &Theme) -> AnyElement {
    let group: SharedString = format!("link-{id}").into();
    div()
        .id(SharedString::from(format!("sidebar-link-{id}")))
        .group(group.clone())
        .flex()
        .items_center()
        .gap(px(8.))
        .w_auto()
        .line_height(px(19.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(t.base)
        .cursor_pointer()
        .hover(|s| s.text_decoration_1())
        .on_click(move |_, _, _| {
            let _ = open::that_detached(&url);
        })
        .child(icon)
        .child(label)
        .child(icon_sized("external", px(16.), t.base))
        .into_any_element()
}

fn links(d: &Data, t: &Theme) -> Option<AnyElement> {
    let p = &d.project;
    let mut rows: Vec<AnyElement> = Vec::new();
    let plain = [
        ("issues", "issues", "Report issues", p.issues_url.clone()),
        ("source", "code", "View source", p.source_url.clone()),
        ("wiki", "wiki", "Visit wiki", p.wiki_url.clone()),
        ("discord", "external/discord", "Join Discord server", p.discord_url.clone()),
        ("site", "globe", "Visit website", d.link_url("site")),
        ("store", "store", "Visit store page", d.link_url("store")),
    ];
    for (id, icon, label, url) in plain {
        if let Some(url) = url.filter(|u| !u.is_empty()) {
            rows.push(link_row(id.into(), icon_sized(icon, px(16.), t.base).into_any_element(), label.into(), url, t));
        }
    }
    let donations = p.donation_urls.clone().unwrap_or_default();
    if !rows.is_empty() && !donations.is_empty() {
        rows.push(div().my(px(2.)).h(px(1.)).w_full().bg(t.divider).into_any_element());
    }
    for (i, donation) in donations.into_iter().enumerate() {
        let (icon, label) = match donation.id.as_str() {
            "bmac" => ("external/bmac", "Buy Me a Coffee"),
            "patreon" => ("external/patreon", "Donate on Patreon"),
            "ko-fi" => ("external/kofi", "Donate on Ko-fi"),
            "paypal" => ("external/paypal", "Donate on PayPal"),
            "open-collective" => ("external/opencollective", "Donate on Open Collective"),
            "github" => ("heart", "Sponsor on GitHub"),
            _ => ("currency", "Donate"),
        };
        rows.push(link_row(
            format!("donation-{i}"),
            icon_sized(icon, px(16.), t.base).into_any_element(),
            label.into(),
            donation.url,
            t,
        ));
    }
    if rows.is_empty() {
        return None;
    }
    Some(section(
        div().flex().flex_col().gap(px(12.)).child(title("Links", t)).child(div().flex().flex_col().gap(px(12.)).children(rows)),
        t,
    ))
}

fn tags(d: &Data, t: &Theme) -> Option<AnyElement> {
    let all: Vec<&String> = d.project.categories.iter().chain(d.project.additional_categories.iter()).collect();
    if all.is_empty() {
        return None;
    }
    Some(section(
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(title("Tags", t))
            .child(tag_row(all.into_iter().map(|c| TagItem::new(format_category(c)).into_any_element()).collect())),
        t,
    ))
}

fn creators(d: &Data, t: &Theme) -> AnyElement {
    let mut rows: Vec<AnyElement> = Vec::new();
    if let Some(org) = &d.organization {
        let url = format!("https://modrinth.com/organization/{}", org.slug);
        rows.push(
            div()
                .id("creator-org")
                .group("creator-org")
                .flex()
                .items_center()
                .gap(px(8.))
                .cursor_pointer()
                .on_click(move |_, _, _| {
                    let _ = open::that_detached(&url);
                })
                .child(Avatar::new(AvatarSource::from_icon(org.icon_url.as_deref()), px(32.)).radius(px(8.)))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .line_height(px(19.))
                        .child(
                            div()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(t.base)
                                .group_hover("creator-org", |s| s.text_decoration_1())
                                .child(org.name.clone()),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(4.))
                                .text_size(px(14.))
                                .line_height(px(17.))
                                .text_color(t.secondary)
                                .child(icon_sized("organization", px(14.), t.secondary))
                                .child("Organization"),
                        ),
                )
                .into_any_element(),
        );
        if !d.members.is_empty() {
            rows.push(div().my(px(2.)).h(px(1.)).w_full().bg(t.divider).into_any_element());
        }
    }
    for (i, member) in d.members.iter().enumerate() {
        let url = format!("https://modrinth.com/user/{}", member.user.username);
        let group: SharedString = format!("creator-{i}").into();
        rows.push(
            div()
                .id(SharedString::from(format!("creator-member-{i}")))
                .group(group.clone())
                .flex()
                .items_center()
                .gap(px(8.))
                .cursor_pointer()
                .on_click(move |_, _, _| {
                    let _ = open::that_detached(&url);
                })
                .child(Avatar::new(AvatarSource::from_icon(member.user.avatar_url.as_deref()), px(32.)).circle())
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .min_w_0()
                        .line_height(px(19.))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(4.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(t.base)
                                .group_hover(group, |s| s.text_decoration_1())
                                .child(div().truncate().child(member.user.username.clone()))
                                .when(member.is_owner, |el| {
                                    el.child(
                                        div()
                                            .id(SharedString::from(format!("owner-{i}")))
                                            .tooltip(Tooltip::text("Project owner"))
                                            .child(icon_sized("crown", px(16.), t.orange)),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .text_size(px(14.))
                                .line_height(px(17.))
                                .text_color(t.secondary)
                                .child(member.role.clone()),
                        ),
                )
                .into_any_element(),
        );
    }
    section(
        div().flex().flex_col().gap(px(12.)).child(title("Creators", t)).child(div().flex().flex_col().gap(px(12.)).children(rows)),
        t,
    )
}

fn license_label(id: &str) -> String {
    if id == "LicenseRef-All-Rights-Reserved" {
        "ARR".into()
    } else if id.contains("LicenseRef") {
        id.replace("LicenseRef-", "").replace('-', " ")
    } else {
        id.to_string()
    }
}

fn details(d: &Data, t: &Theme) -> AnyElement {
    let p = &d.project;
    let row = |id: &str, icon: &str, content: AnyElement, tooltip: Option<String>| {
        div()
            .id(SharedString::from(format!("detail-{id}")))
            .flex()
            .items_start()
            .gap(px(8.))
            .line_height(px(18.))
            .when_some(tooltip, |el, tip| el.tooltip(Tooltip::text(tip)))
            .child(div().mt(px(1.)).child(icon_sized(icon, px(16.), t.base)))
            .child(content)
    };
    let long_date = |d: chrono::DateTime<chrono::Utc>| {
        d.with_timezone(&chrono::Local).format("%B %-d, %Y at %-I:%M %p").to_string()
    };

    let license = license_label(if p.license.id.is_empty() { &p.license.name } else { &p.license.id });
    let license_el = match p.license.url.clone().filter(|u| !u.is_empty()) {
        Some(url) => div()
            .flex()
            .gap(px(4.))
            .child("Licensed")
            .child(
                div()
                    .id("license-link")
                    .text_color(t.link)
                    .cursor_pointer()
                    .hover(|s| s.text_decoration_1())
                    .on_click(move |_, _, _| {
                        let _ = open::that_detached(&url);
                    })
                    .child(license),
            )
            .into_any_element(),
        // `canOpenLicenseModal`: SPDX licenses (and ARR) open their text in a modal.
        None if p.license.id == "LicenseRef-All-Rights-Reserved" || !p.license.id.contains("LicenseRef") => {
            let (id, name) = (p.license.id.clone(), p.license.name.clone());
            let (icon, project) = (p.icon_url.clone(), p.title.clone());
            div()
                .flex()
                .gap(px(4.))
                .child("Licensed")
                .child(
                    div()
                        .id("license-modal-link")
                        .text_color(t.link)
                        .cursor_pointer()
                        .hover(|s| s.text_decoration_1())
                        .on_click(move |_, _, cx| {
                            let modal = LicenseModal::new(id.clone(), name.clone(), icon.clone(), project.clone(), cx);
                            crate::ui::open_modal(modal, cx);
                        })
                        .child(license),
                )
                .into_any_element()
        }
        None => div().child(format!("Licensed {license}")).into_any_element(),
    };
    let mut rows = vec![row("license", "book-text", license_el, None).into_any_element()];
    let published = p.approved.unwrap_or(p.published);
    let verb = if p.approved.is_some() { "Published" } else { "Created" };
    rows.push(
        row(
            "published",
            "calendar",
            div().child(capitalize(&format!("{verb} {}", relative_time(published, false)))).into_any_element(),
            Some(long_date(published)),
        )
        .into_any_element(),
    );
    if !p.versions.is_empty() {
        rows.push(
            row(
                "updated",
                "version",
                div().child(capitalize(&format!("Updated {}", relative_time(p.updated, false)))).into_any_element(),
                Some(long_date(p.updated)),
            )
            .into_any_element(),
        );
    }
    section(
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(title("Details", t))
            .child(div().flex().flex_col().gap(px(12.)).text_color(t.base).children(rows)),
        t,
    )
}

pub fn render(d: &Data, cx: &mut gpui::Context<ProjectPage>) -> AnyElement {
    // Inside the sidebar, borders use the translucent brand-gradient tokens.
    let mut t = cx.theme().clone();
    t.surface_4 = t.sidebar_button;
    t.surface_5 = t.sidebar_border;
    t.divider = t.sidebar_border;
    let mut sections: Vec<AnyElement> = Vec::new();
    sections.extend(compatibility(d, &t, cx));
    sections.extend(links(d, &t));
    sections.extend(tags(d, &t));
    sections.push(creators(d, &t));
    sections.push(details(d, &t));
    div().flex().flex_col().text_color(t.base).children(sections).into_any_element()
}

/// The license-text modal of `ProjectSidebarDetails.vue`.
struct LicenseModal {
    name: String,
    icon_url: Option<String>,
    project: String,
    /// `None` while loading, `Some(None)` when it couldn't be retrieved.
    body: Option<Option<crate::ui::MarkdownDoc>>,
}

impl LicenseModal {
    fn new(id: String, name: String, icon_url: Option<String>, project: String, cx: &mut gpui::App) -> gpui::Entity<Self> {
        use gpui::AppContext as _;
        cx.new(|cx| {
            let task = crate::backend::run(async move {
                let client = reqwest::Client::builder().user_agent(crate::USER_AGENT).build()?;
                let value: serde_json::Value = client
                    .get(format!("https://api.modrinth.com/v2/tag/license/{id}"))
                    .send()
                    .await?
                    .error_for_status()?
                    .json()
                    .await?;
                Ok(value.get("body").and_then(|b| b.as_str()).unwrap_or_default().to_string())
            });
            cx.spawn(async move |this, cx| {
                let body = task.await.ok().filter(|b| !b.is_empty());
                this.update(cx, |this: &mut Self, cx| {
                    this.body = Some(body.map(|b| crate::ui::MarkdownDoc::parse(&b)));
                    cx.notify();
                })
            })
            .detach();
            Self { name, icon_url, project, body: None }
        })
    }
}

impl gpui::Render for LicenseModal {
    fn render(&mut self, window: &mut gpui::Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let t = cx.theme();
        let header = if self.name.is_empty() { "License".to_string() } else { self.name.clone() };
        let title = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                crate::ui::Avatar::new(crate::ui::AvatarSource::from_icon(self.icon_url.as_deref()), px(32.))
                    .tint_by(self.project.clone()),
            )
            .child(div().text_size(px(18.)).font_weight(gpui::FontWeight::EXTRA_BOLD).text_color(t.contrast).child(header.clone()));
        let width = px(960.).min(window.viewport_size().width - px(96.)) - px(48.);
        let body: AnyElement = match &self.body {
            None => div().text_color(t.base).child("Loading license text...").into_any_element(),
            Some(Some(doc)) => crate::ui::MarkdownView::new("license-text", doc, width).into_any_element(),
            Some(None) => div().text_color(t.base).child("License text could not be retrieved.").into_any_element(),
        };
        crate::ui::ModalFrame::new(header).title_element(title).width(px(960.)).child(body)
    }
}
