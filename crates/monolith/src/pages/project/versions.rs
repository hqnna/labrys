//! The Versions tab (`ProjectPageVersions.vue`): filter toolbar and the versions table.

use std::rc::Rc;

use gpui::{
    AnyElement, Anchor, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder as _, px,
};
use theseus::data::Version;

use super::{Data, ProjectPage};
use crate::pages::browse::data;
use crate::router::{ProjectTab, Route};
use crate::theme::{ActiveTheme as _, Theme};
use crate::ui::{
    Button, ButtonColor, ButtonKind, ButtonSize, InputFrame, MenuItem, Pagination, TagItem, TooltipExt as _,
    compact_number, format_loader, format_versions_for_display, icon_sized, loader_icon, open_menu,
    platform_color, relative_time,
};

const PAGE_SIZE: usize = 20;

/// (label, kind) — kind picks the direction labels and icons, like `SortMenu.vue`.
fn sort_fields() -> [(String, &'static str); 3] {
    [
        (fl!("project-versions-sort-published"), "date"),
        (fl!("project-versions-sort-downloads"), "numeric"),
        (fl!("label-version-number"), "alphabetical"),
    ]
}

fn direction_label(kind: &str, desc: bool) -> String {
    match (kind, desc) {
        ("date", true) => fl!("content-page-layout-sort-direction-date-descending"),
        ("date", false) => fl!("content-page-layout-sort-direction-date-ascending"),
        ("numeric", true) => fl!("sort-menu-direction-numeric-descending"),
        ("numeric", false) => fl!("sort-menu-direction-numeric-ascending"),
        (_, true) => "Z-A".to_string(),
        (_, false) => "A-Z".to_string(),
    }
}

fn direction_icon(kind: &str, desc: bool) -> &'static str {
    match (kind, desc) {
        ("date", true) => "clock-arrow-down",
        ("date", false) => "clock-arrow-up",
        ("numeric", true) => "arrow-down-wide-narrow",
        ("numeric", false) => "arrow-up-narrow-wide",
        (_, true) => "arrow-up-z-a",
        (_, false) => "arrow-down-a-z",
    }
}

/// Compares version numbers the way `localeCompare(..., { numeric: true })` does.
fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let (mut a, mut b) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (a.peek().copied(), b.peek().copied()) {
            (None, None) => return std::cmp::Ordering::Equal,
            (None, _) => return std::cmp::Ordering::Less,
            (_, None) => return std::cmp::Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let mut na = String::new();
                while let Some(c) = a.peek().copied().filter(char::is_ascii_digit) {
                    na.push(c);
                    a.next();
                }
                let mut nb = String::new();
                while let Some(c) = b.peek().copied().filter(char::is_ascii_digit) {
                    nb.push(c);
                    b.next();
                }
                let ord = na.trim_start_matches('0').len().cmp(&nb.trim_start_matches('0').len()).then(na.cmp(&nb));
                if ord.is_ne() {
                    return ord;
                }
            }
            (Some(x), Some(y)) => {
                let ord = x.to_ascii_lowercase().cmp(&y.to_ascii_lowercase());
                if ord.is_ne() {
                    return ord;
                }
                a.next();
                b.next();
            }
        }
    }
}

fn filtered<'a>(page: &ProjectPage, data: &'a Data, query: &str) -> Vec<&'a Version> {
    let query = query.to_lowercase();
    let mut versions: Vec<&Version> = data
        .versions
        .iter()
        .filter(|v| {
            query.is_empty()
                || v.name.to_lowercase().contains(&query)
                || v.version_number.to_lowercase().contains(&query)
        })
        .filter(|v| page.channel_filter.is_empty() || page.channel_filter.contains(&v.version_type))
        .filter(|v| page.game_version_filter.is_empty() || v.game_versions.iter().any(|g| page.game_version_filter.contains(g)))
        .filter(|v| page.platform_filter.is_empty() || v.loaders.iter().any(|l| page.platform_filter.contains(l)))
        .collect();
    let desc = page.version_sort_desc;
    versions.sort_by(|a, b| {
        let ord = match page.version_sort {
            0 => a.date_published.cmp(&b.date_published),
            1 => a.downloads.cmp(&b.downloads),
            _ => natural_cmp(&a.version_number, &b.version_number),
        };
        if desc { ord.reverse() } else { ord }
    });
    versions
}

#[derive(Clone, Copy)]
enum Filter {
    Channel,
    GameVersion,
    Platform,
}

impl Filter {
    fn list(self, page: &mut ProjectPage) -> &mut Vec<String> {
        match self {
            Self::Channel => &mut page.channel_filter,
            Self::GameVersion => &mut page.game_version_filter,
            Self::Platform => &mut page.platform_filter,
        }
    }
}

fn toggle(page: &mut ProjectPage, filter: Filter, value: &str, cx: &mut Context<ProjectPage>) {
    let list = filter.list(page);
    match list.iter().position(|v| v == value) {
        Some(i) => {
            list.remove(i);
        }
        None => list.push(value.to_string()),
    }
    page.version_page = 1;
    cx.notify();
}

fn filter_button(
    id: &str,
    label: &str,
    filter: Filter,
    options: Vec<(String, String)>,
    selected: &[String],
    cx: &mut Context<ProjectPage>,
) -> AnyElement {
    let weak = cx.weak_entity();
    let selected = selected.to_vec();
    let active = !selected.is_empty();
    let label = if active { format!("{label} ({})", selected.len()) } else { label.to_string() };
    let t = cx.theme().clone();
    let (border, text) = if active { (t.brand, t.brand) } else { (t.surface_5, t.base) };
    div()
        .id(SharedString::from(id.to_string()))
        .flex()
        .items_center()
        .gap(px(10.))
        .h(px(34.))
        .px(px(12.))
        .rounded(px(12.))
        .border_1()
        .border_color(border)
        .text_size(px(14.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(text)
        .cursor_pointer()
        .hover(|s| s.bg(t.surface_4))
        .child(label)
        .child(icon_sized("chevron-down", px(16.), text))
        .on_click(move |event, _, cx| {
            let items = options
                .iter()
                .map(|(value, label)| {
                    let weak = weak.clone();
                    let value_for = value.clone();
                    MenuItem::new(label.clone(), move |_, cx| {
                        let _ = weak.update(cx, |this, cx| toggle(this, filter, &value_for, cx));
                    })
                    .checked(selected.contains(value))
                })
                .collect();
            open_menu(event.position(), Anchor::TopLeft, items, cx);
        })
        .into_any_element()
}

fn channel_indicator(id: SharedString, channel: &str, t: &Theme) -> gpui::Stateful<gpui::Div> {
    let (letter, color) = match channel {
        "beta" => ("B", t.orange),
        "alpha" => ("A", t.red),
        _ => ("R", t.green),
    };
    div()
        .id(id)
        .size(px(36.))
        .flex_none()
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(color.opacity(0.15))
        .text_color(color)
        .text_size(px(14.))
        .font_weight(FontWeight::BOLD)
        .cursor_pointer()
        .child(letter)
}

// Column widths (the original uses an auto table layout; these match it at 1280×800). Published
// fits the usual relative times ("12 months ago", "vor 16 Tagen") on one line, as the auto
// layout's `text-nowrap w-max` cell widens the column to its text.
const W_CHANNEL: f32 = 74.;
const W_GAME: f32 = 115.;
const W_PLATFORM: f32 = 114.;
const W_PUBLISHED: f32 = 116.;
const W_DOWNLOADS: f32 = 100.;
const W_ACTIONS: f32 = 92.;

fn version_row(page: &ProjectPage, data: &Rc<Data>, version: &Version, last: bool, cx: &mut Context<ProjectPage>) -> AnyElement {
    let t = cx.theme().clone();
    let id = version.id.clone();
    let weak = cx.weak_entity();
    let tags = data::tags(cx);
    let groups = match &tags {
        Some(tags) => format_versions_for_display(&version.game_versions, &tags.version_tags()),
        None => version.game_versions.clone(),
    };
    let channel = version.version_type.clone();
    let channel_weak = weak.clone();
    let mut game_tags: Vec<AnyElement> =
        groups.iter().take(5).map(|g| TagItem::new(g.clone()).into_any_element()).collect();
    if groups.len() > 5 {
        game_tags.push(TagItem::new(format!("+{}", groups.len() - 5)).into_any_element());
    }
    let no_loader = data.project_type() == "modpack" && version.loaders.iter().all(|l| l == "minecraft");
    let mut platform_tags: Vec<AnyElement> = if no_loader {
        vec![TagItem::new(fl!("version-section-no-modpack-mod-loader")).into_any_element()]
    } else {
        version
            .loaders
            .iter()
            .take(3)
            .map(|l| {
                let mut tag = TagItem::new(format_loader(l));
                if let Some(icon) = loader_icon(l) {
                    tag = tag.icon(&icon);
                }
                if let Some(color) = platform_color(l, &t) {
                    tag = tag.color(color);
                }
                let weak = weak.clone();
                let l = l.clone();
                tag.on_click(format!("platform-{}-{l}", version.id), move |_, _, cx| {
                    let _ = weak.update(cx, |this, cx| toggle(this, Filter::Platform, &l, cx));
                })
                .into_any_element()
            })
            .collect()
    };
    if !no_loader && version.loaders.len() > 3 {
        platform_tags.push(TagItem::new(format!("+{}", version.loaders.len() - 3)).into_any_element());
    }

    let installed = page.installed(cx);
    let url = format!("{}/version/{}", data.modrinth_url(), version.id);
    let install_weak = weak.clone();
    let install_id = version.id.clone();
    let install = if installed {
        Button::icon_button(SharedString::from(format!("install-{id}")), "check", &fl!("app-project-install-button-already-installed"))
            .kind(ButtonKind::Quiet(Some(ButtonColor::Green)))
            .disabled(true)
    } else {
        Button::icon_button(SharedString::from(format!("install-{id}")), "download", &fl!("files-zip-url-modal-install-button"))
            .kind(ButtonKind::Quiet(Some(ButtonColor::Green)))
            .on_click(move |_, window, cx| {
                let version = install_id.clone();
                let _ = install_weak.update(cx, |this, cx| this.install(Some(version), window, cx));
            })
    };
    let open = Button::icon_button(SharedString::from(format!("open-{id}")), "external", &fl!("button-open-in-browser"))
        .kind(ButtonKind::Quiet(None))
        .circular(true)
        .on_click(move |_, _, _| {
            let _ = open::that_detached(&url);
        });

    let cell = |w: f32| div().flex_none().w(px(w)).pr(px(8.));
    // Clicking a row opens the version's page.
    let route = Route::Project {
        id: page.id.clone(),
        tab: ProjectTab::Version(version.id.clone().into()),
        instance: page.instance.clone(),
    };
    div()
        .id(SharedString::from(format!("version-row-{id}")))
        .cursor_pointer()
        .hover(|s| s.bg(t.surface_3))
        .on_click(move |_, _, cx| crate::shell::navigate(route.clone(), cx))
        .flex()
        .items_center()
        .h(px(61.))
        .pr(px(16.))
        .border_t_1()
        .border_color(t.surface_4)
        .when(last, |el| el.rounded_b(px(15.)))
        .bg(t.surface_2)
        .text_color(t.secondary)
        .child(
            div().flex_none().w(px(W_CHANNEL)).pl(px(16.)).pr(px(8.)).flex().justify_center().child(
                channel_indicator(SharedString::from(format!("channel-{id}")), &channel, &t)
                    .tooltip_text(fl!("project-versions-filter-toggle-tooltip", filter = channel.to_string()))
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        let channel = channel.clone();
                        let _ = channel_weak.update(cx, |this, cx| toggle(this, Filter::Channel, &channel, cx));
                    }),
            ),
        )
        .child(
            div()
                .id(SharedString::from(format!("version-name-{id}")))
                .flex_1()
                .min_w_0()
                .pr(px(8.))
                .tooltip_text(format!("{} - {}", version.version_number, version.name))
                .child(
                    div()
                        .truncate()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.contrast)
                        .child(version.version_number.clone()),
                ),
        )
        .child(cell(W_GAME).child(div().flex().flex_wrap().gap(px(4.)).children(game_tags)))
        .child(cell(W_PLATFORM).child(div().flex().flex_wrap().gap(px(4.)).children(platform_tags)))
        .child(
            cell(W_PUBLISHED).child(
                div()
                    .id(SharedString::from(format!("published-{id}")))
                    .font_weight(FontWeight::MEDIUM)
                    .whitespace_nowrap()
                    .tooltip_text(
                        crate::i18n::format_date(version.date_published, crate::i18n::DateStyle::LongWithTime),
                    )
                    .child(relative_time(version.date_published, true)),
            ),
        )
        .child(
            cell(W_DOWNLOADS).child(
                div()
                    .id(SharedString::from(format!("downloads-{id}")))
                    .font_weight(FontWeight::MEDIUM)
                    .whitespace_nowrap()
                    .tooltip_text(fl!("project-download-count-tooltip", count = (version.downloads as u64)))
                    .child(compact_number(version.downloads as u64)),
            ),
        )
        .child(div().flex_none().w(px(W_ACTIONS - 16.)).flex().justify_end().gap(px(2.)).child(install).child(open))
        .into_any_element()
}

pub fn render(page: &mut ProjectPage, data: &Rc<Data>, _window: &mut Window, cx: &mut Context<ProjectPage>) -> AnyElement {
    let t = cx.theme().clone();
    let query = page.version_search.read(cx).text().to_string();
    let versions = filtered(page, data, &query);
    let page_count = versions.len().div_ceil(PAGE_SIZE).max(1) as u32;
    let current = page.version_page.min(page_count);
    let start = (current as usize - 1) * PAGE_SIZE;
    let visible: Vec<Version> = versions.iter().skip(start).take(PAGE_SIZE).map(|v| (*v).clone()).collect();

    // Filter options from all versions.
    let mut channels: Vec<(String, String)> = Vec::new();
    for c in ["release", "beta", "alpha"] {
        if data.versions.iter().any(|v| v.version_type == c) {
            channels.push((c.to_string(), crate::ui::capitalize(c)));
        }
    }
    let mut game_versions: Vec<String> = Vec::new();
    for v in &data.versions {
        for g in &v.game_versions {
            if !game_versions.contains(g) {
                game_versions.push(g.clone());
            }
        }
    }
    if let Some(tags) = data::tags(cx) {
        let index = |v: &str| tags.game_versions.iter().position(|t| t.version == v).unwrap_or(usize::MAX);
        game_versions.sort_by_key(|v| index(v));
    }
    let mut platforms: Vec<String> = Vec::new();
    for v in &data.versions {
        for l in &v.loaders {
            if !platforms.contains(l) {
                platforms.push(l.clone());
            }
        }
    }

    let weak = cx.weak_entity();
    let sort = page.version_sort;
    let desc = page.version_sort_desc;
    let (sort_label, kind) = sort_fields()[sort].clone();
    let sort_button = Button::new("version-sort")
        .label(sort_label.clone())
        .icon(direction_icon(kind, desc))
        .trailing_icon("chevrons-up-down")
        .size(ButtonSize::Lg)
        .tooltip(fl!("sort-menu-current-mode", field = sort_label, direction = direction_label(kind, desc).to_string()))
        .on_click({
            let weak = weak.clone();
            move |event, _, cx| {
                let mut items: Vec<MenuItem> = sort_fields()
                    .into_iter()
                    .enumerate()
                    .map(|(i, (label, kind))| {
                        let weak = weak.clone();
                        let default_desc = kind != "alphabetical";
                        MenuItem::new(label, move |_, cx| {
                            let _ = weak.update(cx, |this, cx| {
                                if this.version_sort != i {
                                    this.version_sort = i;
                                    this.version_sort_desc = default_desc;
                                }
                                cx.notify();
                            });
                        })
                        .checked(i == sort)
                    })
                    .collect();
                items.push(MenuItem::Divider);
                for d in [true, false] {
                    let weak = weak.clone();
                    items.push(
                        MenuItem::new(direction_label(kind, d), move |_, cx| {
                            let _ = weak.update(cx, |this, cx| {
                                this.version_sort_desc = d;
                                cx.notify();
                            });
                        })
                        .icon(direction_icon(kind, d))
                        .checked(d == desc),
                    );
                }
                open_menu(event.position(), Anchor::TopLeft, items, cx);
            }
        });
    let refresh = Button::icon_button("refresh-versions", "refresh-cw", &fl!("button-refresh"))
        .kind(ButtonKind::Outlined(None))
        .size(ButtonSize::Lg)
        .circular(true)
        .disabled(page.refreshing)
        .on_click({
            let weak = weak.clone();
            move |_, _, cx| {
                let _ = weak.update(cx, |this, cx| this.refresh_versions(cx));
            }
        });

    let toolbar = div()
        .flex()
        .flex_col()
        .gap(px(16.))
        .mb(px(4.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(div().flex_1().min_w(px(192.)).child(InputFrame::new(&page.version_search).icon("search").medium()))
                .child(sort_button)
                .child(refresh),
        )
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(8.))
                        .child(filter_button("filter-channel", &fl!("project-versions-filter-channel"), Filter::Channel, channels, &page.channel_filter, cx))
                        .child(filter_button(
                            "filter-game-version",
                            &fl!("app-library-sort-game-version"),
                            Filter::GameVersion,
                            game_versions.into_iter().map(|g| (g.clone(), g)).collect(),
                            &page.game_version_filter,
                            cx,
                        ))
                        .child(filter_button(
                            "filter-platform",
                            &fl!("label-platform"),
                            Filter::Platform,
                            platforms.into_iter().map(|p| (p.clone(), format_loader(&p))).collect(),
                            &page.platform_filter,
                            cx,
                        )),
                )
                .when(page_count > 1, |el| {
                    let weak = weak.clone();
                    el.child(Pagination::new("versions-pagination", current, page_count, move |p, _, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            this.version_page = p;
                            cx.notify();
                        });
                    }))
                }),
        );

    let header_cell = |label: &str, w: Option<f32>| {
        let el = div().font_weight(FontWeight::SEMIBOLD).pr(px(8.)).truncate().child(label.to_string());
        match w {
            Some(w) => el.flex_none().w(px(w)),
            None => el.flex_1().min_w_0(),
        }
    };
    let header = div()
        .flex()
        .items_center()
        .h(px(48.))
        .pr(px(16.))
        .rounded_t(px(15.))
        .bg(t.surface_3)
        .text_color(t.base)
        .child(div().flex_none().w(px(W_CHANNEL)))
        .child(header_cell(&fl!("version-content-version"), None))
        .child(header_cell(&fl!("app-library-sort-game-version"), Some(W_GAME)))
        .child(header_cell(&fl!("label-platform"), Some(W_PLATFORM)))
        .child(header_cell(&fl!("monolith-project-versions-published"), Some(W_PUBLISHED)))
        .child(header_cell(&fl!("project-versions-sort-downloads"), Some(W_DOWNLOADS)))
        .child(div().flex_none().w(px(W_ACTIONS - 16.)));

    let body: Vec<AnyElement> = if visible.is_empty() {
        vec![
            div()
                .h(px(256.))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(8.))
                .border_t_1()
                .border_color(t.surface_4)
                .rounded_b(px(15.))
                .bg(t.surface_2)
                .text_color(t.secondary)
                .child(icon_sized("search-x", px(32.), t.secondary))
                .child(fl!("instances-updater-modal-no-versions"))
                .into_any_element(),
        ]
    } else {
        let n = visible.len();
        visible.iter().enumerate().map(|(i, v)| version_row(page, data, v, i + 1 == n, cx)).collect()
    };

    div()
        .flex()
        .flex_col()
        .gap(px(12.))
        .child(toolbar)
        .when(!data.versions.is_empty(), |el| {
            el.child(
                div()
                    .flex()
                    .flex_col()
                    .rounded(px(16.))
                    .overflow_hidden()
                    .border_1()
                    .border_color(t.surface_4)
                    .shadow(crate::pages::home::card_shadow())
                    .child(header)
                    .children(body),
            )
        })
        .into_any_element()
}
