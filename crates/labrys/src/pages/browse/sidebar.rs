//! The filter sidebar (`BrowseSidebar.vue`, `FilterSection.vue`, `FilterChip.vue`,
//! `SearchableOptions.vue`, `NestedFilterChips.vue`, `LockedValue.vue`).

use gpui::{
    AnyElement, Context, Entity, FontWeight, Hsla, InteractiveElement, IntoElement, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder as _, px,
};

use super::BrowsePage;
use super::filters::{Display, FilterOption, FilterType};
use crate::theme::{ActiveTheme as _, Theme};
use crate::ui::{Avatar, AvatarSource, Button, ButtonKind, ButtonSize, TextInput, Toggle, TooltipExt as _, icon_sized, platform_color};

const CHIP_QUICK_COUNT: usize = 8;
const CHIP_MIN_HIDDEN_COUNT: usize = 3;
const VERSION_QUICK_COUNT: usize = 7;

#[derive(Clone, Copy, PartialEq)]
enum ChipState {
    Off,
    Included,
    Excluded,
}

fn chip_colors(state: ChipState, t: &Theme) -> (Hsla, Option<Hsla>, Hsla) {
    match state {
        ChipState::Off => (t.surface_5, None, t.base),
        ChipState::Included => (t.brand, Some(t.brand_highlight), t.brand),
        ChipState::Excluded => (t.red, Some(t.red_highlight), t.red),
    }
}

fn label_el(label: &str, state: ChipState) -> impl IntoElement {
    div().truncate().when(state == ChipState::Excluded, |el| el.line_through()).child(label.to_string())
}

fn section(id: &str, title: &str, clearable: bool, action: Option<AnyElement>, body: AnyElement, t: &Theme, cx: &mut Context<BrowsePage>) -> AnyElement {
    let kind = id.to_string();
    div()
        .px(px(16.))
        .py(px(8.))
        .child(
            div()
                .mb(px(8.))
                .h(px(24.))
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(16.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.contrast)
                        .child(title.to_string()),
                )
                .children(action)
                .when(clearable, |el| {
                    el.child(
                        div()
                            .id(SharedString::from(format!("clear-{id}")))
                            .flex_none()
                            .whitespace_nowrap()
                            .px(px(4.))
                            .rounded(px(4.))
                            .text_size(px(14.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.secondary)
                            .cursor_pointer()
                            .hover(|s| s.text_color(t.contrast))
                            .on_click(cx.listener(move |this, _, _, cx| this.clear_section(&kind, cx)))
                            .child(fl!("filter-bar-clear")),
                    )
                }),
        )
        .child(body)
        .into_any_element()
}

fn toggle_button(id: SharedString, label: String, t: &Theme) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .h(px(28.))
        .px(px(8.))
        .rounded(px(8.))
        .text_size(px(14.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(t.secondary)
        .whitespace_nowrap()
        .cursor_pointer()
        .hover(|s| s.bg(t.surface_4).text_color(t.contrast))
        .child(label)
}

/// A `FilterChip`, split into toggle and exclude buttons when `excludable`.
fn filter_chip(
    kind: &FilterType,
    option: &FilterOption,
    state: ChipState,
    show_icon: bool,
    t: &Theme,
    cx: &mut Context<BrowsePage>,
) -> AnyElement {
    let (border, bg, fg) = chip_colors(state, t);
    let icon_color = if kind.is_loader() { platform_color(&option.id, t).unwrap_or(t.secondary) } else { t.secondary };
    let kind_id = kind.id.clone();
    let option_id = option.id.clone();
    let id_base = format!("chip-{}-{}", kind.id, option.id);
    if kind.exclude && kind.include {
        let (k1, o1) = (kind_id.clone(), option_id.clone());
        let (k2, o2) = (kind_id, option_id);
        return div()
            .flex()
            .flex_none()
            .h(px(28.))
            .max_w_full()
            .rounded(px(8.))
            .border_1()
            .border_color(border)
            .when_some(bg, |el, bg| el.bg(bg))
            .overflow_hidden()
            .text_size(px(14.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(fg)
            .child(
                div()
                    .id(SharedString::from(id_base.clone()))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .px(px(8.))
                    .min_w_0()
                    .cursor_pointer()
                    .rounded_l(px(7.))
                    .when(state == ChipState::Off, |el| el.hover(|s| s.bg(t.surface_4).text_color(t.contrast)))
                    .when(show_icon, |el| {
                        el.when_some(option.icon.clone(), |el, icon| {
                            el.child(icon_sized(&icon, px(16.), if state == ChipState::Off { icon_color } else { fg }))
                        })
                    })
                    .child(label_el(&option.label, state))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let negative = this.option_state(&k1, &o1, cx) == Some(true);
                        if negative {
                            this.toggle_option(&k1, &o1, true, cx)
                        } else {
                            this.toggle_option(&k1, &o1, false, cx)
                        }
                    })),
            )
            .child(
                div()
                    .id(SharedString::from(format!("{id_base}-exclude")))
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(px(28.))
                    .border_l_1()
                    .border_color(border)
                    .cursor_pointer()
                    .text_color(if state == ChipState::Off { t.secondary } else { fg })
                    .rounded_r(px(7.))
                    .hover(|s| s.bg(t.surface_4).text_color(t.red))
                    .tooltip_text(fl!("browse-filters-exclude", option = option.label.clone()))
                    .child(icon_sized("ban", px(16.), if state == ChipState::Off { t.secondary } else { fg }))
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle_option(&k2, &o2, true, cx))),
            )
            .into_any_element();
    }
    let negative = !kind.include;
    let leading = match state {
        ChipState::Included => Some(("check".to_string(), fg)),
        ChipState::Excluded => Some(("ban".to_string(), fg)),
        ChipState::Off if negative => Some(("ban".to_string(), t.secondary)),
        ChipState::Off => option.icon.clone().filter(|_| show_icon).map(|i| (i, icon_color)),
    };
    let radio = kind.id == "environment" && false;
    let _ = radio;
    div()
        .id(SharedString::from(id_base))
        .flex()
        .flex_none()
        .items_center()
        .gap(px(6.))
        .h(px(28.))
        .px(px(8.))
        .rounded(px(8.))
        .border_1()
        .border_color(border)
        .when_some(bg, |el, bg| el.bg(bg))
        .text_size(px(14.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(fg)
        .whitespace_nowrap()
        .cursor_pointer()
        .when(state == ChipState::Off, |el| el.hover(|s| s.bg(t.surface_4).text_color(t.contrast)))
        .when_some(leading, |el, (icon, color)| el.child(icon_sized(&icon, px(16.), color)))
        .child(label_el(&option.label, state))
        .on_click(cx.listener(move |this, _, _, cx| this.toggle_option(&kind_id, &option_id, negative, cx)))
        .into_any_element()
}

fn state_of(page: &BrowsePage, kind: &str, option: &str, cx: &gpui::App) -> ChipState {
    match page.option_state(kind, option, cx) {
        None => ChipState::Off,
        Some(false) => ChipState::Included,
        Some(true) => ChipState::Excluded,
    }
}

fn chips(page: &BrowsePage, kind: &FilterType, t: &Theme, cx: &mut Context<BrowsePage>) -> AnyElement {
    let expanded = page.expanded.contains(&kind.id);
    let quick = |i: usize, option: &FilterOption| match kind.display {
        Display::Expandable(defaults) => defaults.contains(&option.id.as_str()),
        _ => i < CHIP_QUICK_COUNT,
    };
    let hidden: Vec<usize> = kind
        .options
        .iter()
        .enumerate()
        .filter(|(i, o)| !quick(*i, o) && state_of(page, &kind.id, &o.id, cx) == ChipState::Off)
        .map(|(i, _)| i)
        .collect();
    let collapsible = hidden.len() >= CHIP_MIN_HIDDEN_COUNT;
    let show_icon = !kind.is_category();
    let mut children: Vec<AnyElement> = Vec::new();
    for (i, option) in kind.options.iter().enumerate() {
        if collapsible && !expanded && hidden.contains(&i) {
            continue;
        }
        let state = state_of(page, &kind.id, &option.id, cx);
        children.push(filter_chip(kind, option, state, show_icon, t, cx));
    }
    if collapsible {
        let id = kind.id.clone();
        let label = if expanded { fl!("button-show-less") } else { fl!("button-show-more-count", count = hidden.len()) };
        children.push(
            toggle_button(SharedString::from(format!("more-{}", kind.id)), label, t)
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !this.expanded.remove(&id) {
                        this.expanded.insert(id.clone());
                    }
                    cx.notify();
                }))
                .into_any_element(),
        );
    }
    div().flex().flex_wrap().gap(px(6.)).children(children).into_any_element()
}

/// The small search field used in the sidebar (`Input size="small"`).
fn small_search(input: &Entity<TextInput>, window: &Window, t: &Theme, cx: &gpui::App) -> AnyElement {
    let focus = gpui::Focusable::focus_handle(input.read(cx), cx);
    let focused = focus.is_focused(window);
    div()
        .id(SharedString::from(format!("sidebar-search-{}", input.entity_id())))
        .flex()
        .items_center()
        .gap(px(6.))
        .h(px(32.))
        .px(px(12.))
        .rounded(px(12.))
        .border_1()
        .border_color(t.surface_5)
        .bg(t.surface_4)
        .text_size(px(14.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(if focused { t.contrast } else { t.base })
        .cursor(gpui::CursorStyle::IBeam)
        .on_click(move |_, window, cx| window.focus(&focus, cx))
        .shadow(if focused {
            vec![gpui::BoxShadow::new(px(0.), px(0.), t.brand_shadow).spread_radius(px(4.))]
        } else {
            vec![]
        })
        .child(icon_sized("search", px(16.), if focused { t.contrast } else { t.secondary }).opacity(if focused { 1. } else { 0.6 }))
        .child(div().flex_1().min_w_0().child(input.clone()))
        .into_any_element()
}

fn locked(page: &BrowsePage, kind: &FilterType, t: &Theme, cx: &mut Context<BrowsePage>) -> AnyElement {
    let labels: Vec<String> = page
        .provided(cx)
        .into_iter()
        .filter(|p| p.kind == kind.id)
        .map(|p| kind.option(&p.option).map(|o| o.label.clone()).unwrap_or(p.option))
        .collect();
    let tooltip = if kind.id == "game_version" {
        fl!("search-filter-locked-instance-game-version-title")
    } else if kind.is_loader() {
        fl!("search-filter-locked-instance-loader-title")
    } else {
        fl!("search-filter-locked-instance")
    };
    let id = kind.id.clone();
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(6.))
        .children(labels.into_iter().enumerate().map(|(i, label)| {
            div()
                .id(SharedString::from(format!("locked-{}-{i}", kind.id)))
                .flex()
                .items_center()
                .gap(px(6.))
                .h(px(28.))
                .px(px(8.))
                .rounded(px(8.))
                .border_1()
                .border_color(t.brand)
                .bg(t.brand_highlight)
                .text_size(px(14.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(t.brand)
                .tooltip_text(tooltip.clone())
                .child(icon_sized("lock", px(16.), t.brand))
                .child(label)
        }))
        .child(
            toggle_button(SharedString::from(format!("unlock-{}", kind.id)), String::new(), t)
                .gap(px(4.))
                .child(icon_sized("lock-open", px(16.), t.secondary))
                .child(fl!("browse-filters-unlock"))
                .on_click(cx.listener(move |this, _, _, cx| this.unlock(&id, cx))),
        )
        .into_any_element()
}

fn game_versions(page: &BrowsePage, kind: &FilterType, window: &mut Window, t: &Theme, cx: &mut Context<BrowsePage>) -> AnyElement {
    let query = page.version_search.read(cx).text().trim().to_lowercase();
    let selected: Vec<String> =
        page.selected.iter().filter(|v| v.kind == kind.id && !v.negative).map(|v| v.option.clone()).collect();
    let releases: Vec<&FilterOption> = kind.options.iter().filter(|o| !o.snapshot).collect();
    let expanded = page.versions_expanded;
    let visible: Vec<&FilterOption> = if expanded {
        releases.clone()
    } else {
        releases
            .iter()
            .enumerate()
            .filter(|(i, o)| *i < VERSION_QUICK_COUNT || selected.contains(&o.id))
            .map(|(_, o)| *o)
            .collect()
    };
    let has_more = releases.len() > visible.len() || expanded;
    // Expanded, the grid scrolls once it is taller than its cap, and the scrollbar's 12px
    // narrows the four columns (`grid-cols-4` in a `ScrollFade`).
    let max_h = (window.viewport_size().height * 0.5).min(px(480.));
    let rows = visible.len().div_ceil(4) as f32;
    let scrolls = expanded && px(28.) * rows + px(6.) * (rows - 1.) > max_h;
    let gutter = if scrolls { crate::ui::PAGE_GUTTER } else { px(0.) };
    let cell_w = (crate::shell::sidebar_width() - px(32.) - px(18.) - gutter) / 4.;
    let kind_id = kind.id.clone();
    let mut cells: Vec<AnyElement> = visible
        .iter()
        .map(|option| {
            let on = selected.contains(&option.id);
            let (k, o) = (kind_id.clone(), option.id.clone());
            div()
                .id(SharedString::from(format!("gv-{}", option.id)))
                .flex()
                .items_center()
                .justify_center()
                .w(cell_w)
                .h(px(28.))
                .px(px(4.))
                .rounded(px(8.))
                .border_1()
                .border_color(if on { t.brand } else { t.surface_5 })
                .when(on, |el| el.bg(t.brand_highlight))
                .text_size(px(14.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(if on { t.brand } else { t.base })
                .cursor_pointer()
                .when(!on, |el| el.hover(|s| s.bg(t.surface_4).text_color(t.contrast)))
                .on_click(cx.listener(move |this, _, _, cx| this.toggle_option(&k, &o, false, cx)))
                .child(div().truncate().child(option.label.clone()))
                .into_any_element()
        })
        .collect();
    if has_more && !expanded {
        cells.push(
            toggle_button("gv-more".into(), fl!("browse-filters-more").into(), t)
                .w(cell_w)
                .justify_center()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.versions_expanded = true;
                    cx.notify();
                }))
                .into_any_element(),
        );
    }
    let grid = div().flex().flex_wrap().gap(px(6.)).children(cells);
    let grid: AnyElement = if expanded {
        // `-mr-1 pr-1`: 4px between the cells and the scrollbar.
        let scroller = div().id("gv-scroll").max_h(max_h).overflow_y_scroll().mr(px(-4.)).pr(px(4.)).child(grid);
        crate::ui::with_scrollbar(scroller, "gv-scroll-scrollbar", None, crate::ui::ScrollbarStyle::Native, window, cx).into_any_element()
    } else {
        grid.into_any_element()
    };
    let matches: Vec<&FilterOption> = if query.is_empty() {
        Vec::new()
    } else {
        kind.options.iter().filter(|o| o.label.to_lowercase().contains(&query) && !selected.contains(&o.id)).take(8).collect()
    };
    let snapshots_selected: Vec<&FilterOption> =
        kind.options.iter().filter(|o| o.snapshot && selected.contains(&o.id)).collect();
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(small_search(&page.version_search, window, t, cx))
        .when(!query.is_empty(), |el| {
            el.child(
                div()
                    .flex()
                    .flex_col()
                    .p(px(4.))
                    .rounded(px(12.))
                    .border_1()
                    .border_color(t.surface_5)
                    .bg(t.surface_4)
                    .when(matches.is_empty(), |el| {
                        el.child(div().px(px(8.)).py(px(6.)).text_size(px(14.)).text_color(t.secondary).child(fl!("label-no-results-found")))
                    })
                    .children(matches.iter().map(|option| {
                        let (k, o) = (kind_id.clone(), option.id.clone());
                        div()
                            .id(SharedString::from(format!("gv-match-{}", option.id)))
                            .px(px(8.))
                            .py(px(6.))
                            .rounded(px(8.))
                            .text_size(px(14.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.contrast)
                            .cursor_pointer()
                            .hover(|s| s.bg(t.surface_5))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.version_search.update(cx, |input, cx| input.set_text("", cx));
                                this.toggle_option(&k, &o, false, cx);
                            }))
                            .child(option.label.clone())
                    })),
            )
        })
        .child(grid)
        .when(expanded, |el| {
            el.child(
                div().child(
                    toggle_button("gv-less".into(), fl!("button-show-less").into(), t).on_click(cx.listener(|this, _, _, cx| {
                        this.versions_expanded = false;
                        cx.notify();
                    })),
                ),
            )
        })
        .when(!snapshots_selected.is_empty(), |el| {
            el.child(div().flex().flex_wrap().gap(px(6.)).children(snapshots_selected.iter().map(|option| {
                let (k, o) = (kind_id.clone(), option.id.clone());
                div()
                    .id(SharedString::from(format!("gv-extra-{}", option.id)))
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .h(px(28.))
                    .pl(px(8.))
                    .pr(px(6.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(t.brand)
                    .bg(t.brand_highlight)
                    .text_size(px(14.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.brand)
                    .cursor_pointer()
                    .tooltip_text(fl!("browse-filters-remove", option = option.label.to_string()))
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle_option(&k, &o, false, cx)))
                    .child(option.label.clone())
                    .child(icon_sized("x", px(16.), t.brand))
            })))
        })
        .into_any_element()
}

fn dependency_picker(page: &BrowsePage, window: &mut Window, t: &Theme, cx: &mut Context<BrowsePage>) -> AnyElement {
    let results = page.dep_results.clone();
    let selected = page.dep_names.clone();
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(small_search(&page.dep_search, window, t, cx))
        .when(!results.is_empty(), |el| {
            el.child(
                div()
                    .flex()
                    .flex_col()
                    .p(px(4.))
                    .rounded(px(12.))
                    .border_1()
                    .border_color(t.surface_5)
                    .bg(t.surface_4)
                    .children(results.into_iter().map(|hit| {
                        let id = SharedString::from(format!("dep-{}", hit.project_id));
                        let icon = hit.icon_url.clone();
                        let name = hit.name.clone();
                        div()
                            .id(id)
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .px(px(8.))
                            .py(px(6.))
                            .rounded(px(8.))
                            .text_size(px(14.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.contrast)
                            .cursor_pointer()
                            .hover(|s| s.bg(t.surface_5))
                            .child(Avatar::new(AvatarSource::from_icon(icon.as_deref()), px(24.)).radius(px(6.)))
                            .child(div().truncate().child(name))
                            .on_click(cx.listener(move |this, _, _, cx| this.add_dependency(&hit, cx)))
                    })),
            )
        })
        .children(selected.into_iter().map(|(id, name, icon)| {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .p(px(6.))
                .rounded(px(12.))
                .border_1()
                .border_color(t.surface_5)
                .text_size(px(14.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(t.contrast)
                .child(Avatar::new(AvatarSource::from_icon(icon.as_deref()), px(24.)).radius(px(6.)))
                .child(div().flex_1().min_w_0().truncate().child(name))
                .child(
                    Button::icon_button(SharedString::from(format!("dep-remove-{id}")), "x", &fl!("app-synced-content-desync-remove"))
                        .kind(ButtonKind::Quiet(None))
                        .size(ButtonSize::Xs)
                        .on_click(cx.listener(move |this, _, _, cx| this.remove_dependency(&id, cx))),
                )
        }))
        .into_any_element()
}

fn nested(page: &BrowsePage, kind: &FilterType, t: &Theme, cx: &mut Context<BrowsePage>) -> AnyElement {
    let negative = !kind.include;
    let active_state = if negative { ChipState::Excluded } else { ChipState::Included };
    let mut children: Vec<AnyElement> = Vec::new();
    for option in &kind.options {
        let state = state_of(page, &kind.id, &option.id, cx);
        let active = state == active_state;
        if option.sub.is_empty() {
            let mut chip_kind = kind.clone();
            chip_kind.exclude = negative;
            children.push(filter_chip(&chip_kind, option, if active { active_state } else { ChipState::Off }, true, t, cx));
            continue;
        }
        let sub_active = option.sub.iter().filter(|s| state_of(page, &kind.id, &s.id, cx) == active_state).count();
        let any = active || sub_active > 0;
        let (border, bg, fg) = chip_colors(if any { active_state } else { ChipState::Off }, t);
        let open = page.nested_open.as_deref() == Some(option.id.as_str());
        let (k, o) = (kind.id.clone(), option.id.clone());
        let toggle_id = option.id.clone();
        let leading = if any {
            Some((if negative { "ban" } else { "check" }.to_string(), fg))
        } else if negative {
            Some(("ban".to_string(), t.secondary))
        } else {
            option.icon.clone().map(|i| (i, t.secondary))
        };
        children.push(
            div()
                .flex()
                .flex_none()
                .h(px(28.))
                .rounded(px(8.))
                .border_1()
                .border_color(border)
                .when_some(bg, |el, bg| el.bg(bg))
                .overflow_hidden()
                .text_size(px(14.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(fg)
                .child(
                    div()
                        .id(SharedString::from(format!("nested-{}", option.id)))
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .pl(px(8.))
                        .pr(px(6.))
                        .cursor_pointer()
                        .rounded_l(px(7.))
                        .when(!any, |el| el.hover(|s| s.bg(t.surface_4).text_color(t.contrast)))
                        .when_some(leading, |el, (icon, color)| el.child(icon_sized(&icon, px(16.), color)))
                        .child(label_el(&option.label, if negative && active { ChipState::Excluded } else { ChipState::Off }))
                        .when(!active && sub_active > 0, |el| {
                            el.child(div().opacity(0.8).child(format!("{sub_active}/{}", option.sub.len())))
                        })
                        .on_click(cx.listener(move |this, _, _, cx| this.toggle_option(&k, &o, negative, cx))),
                )
                .child(
                    div()
                        .id(SharedString::from(format!("nested-open-{}", option.id)))
                        .flex()
                        .items_center()
                        .justify_center()
                        .w(px(28.))
                        .border_l_1()
                        .border_color(border)
                        .cursor_pointer()
                        .rounded_r(px(7.))
                        .hover(|s| s.bg(t.surface_4))
                        .child(
                            icon_sized("chevron-down", px(16.), if any { fg } else { t.secondary }).with_transformation(
                                gpui::Transformation::rotate(gpui::radians(if open { std::f32::consts::PI } else { 0. })),
                            ),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.nested_open = if this.nested_open.as_deref() == Some(toggle_id.as_str()) {
                                None
                            } else {
                                Some(toggle_id.clone())
                            };
                            cx.notify();
                        })),
                )
                .into_any_element(),
        );
        if open {
            let subs: Vec<AnyElement> = option
                .sub
                .iter()
                .map(|sub| {
                    let on = active || state_of(page, &kind.id, &sub.id, cx) == active_state;
                    let (border, bg, fg) = chip_colors(if on { active_state } else { ChipState::Off }, t);
                    let (k, o) = (kind.id.clone(), sub.id.clone());
                    div()
                        .id(SharedString::from(format!("sub-{}", sub.id)))
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .h(px(28.))
                        .px(px(8.))
                        .rounded(px(8.))
                        .border_1()
                        .border_color(border)
                        .when_some(bg, |el, bg| el.bg(bg))
                        .text_size(px(14.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(fg)
                        .cursor_pointer()
                        .when(!on, |el| el.hover(|s| s.bg(t.surface_4).text_color(t.contrast)))
                        .when(on, |el| el.child(icon_sized(if negative { "ban" } else { "check" }, px(16.), fg)))
                        .child(label_el(&sub.label, if negative && on { ChipState::Excluded } else { ChipState::Off }))
                        .on_click(cx.listener(move |this, _, _, cx| this.toggle_option(&k, &o, negative, cx)))
                        .into_any_element()
                })
                .collect();
            children.push(
                div()
                    .w_full()
                    .pl(px(12.))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(px(6.))
                            .py(px(2.))
                            .pl(px(12.))
                            .border_l_2()
                            .border_color(t.surface_5)
                            .children(subs),
                    )
                    .into_any_element(),
            );
        }
    }
    div().flex().flex_wrap().gap(px(6.)).children(children).into_any_element()
}

fn divider(t: &Theme) -> AnyElement {
    div().mx(px(16.)).my(px(8.)).h(px(1.)).bg(t.surface_5).into_any_element()
}

fn section_for(page: &BrowsePage, kind: &FilterType, window: &mut Window, t: &Theme, cx: &mut Context<BrowsePage>) -> AnyElement {
    let locked_now = page.is_locked(&kind.id, cx);
    let overridden = page.is_overridden(&kind.id, cx);
    let body = if locked_now {
        locked(page, kind, t, cx)
    } else {
        match kind.display {
            Display::Select => game_versions(page, kind, window, t, cx),
            Display::Project => dependency_picker(page, window, t, cx),
            Display::Nested => nested(page, kind, t, cx),
            Display::Chips | Display::Expandable(_) => chips(page, kind, t, cx),
        }
    };
    let action = overridden.then(|| {
        let id = kind.id.clone();
        Button::icon_button(SharedString::from(format!("relock-{}", kind.id)), "refresh-cw", &fl!("search-filter-locked-instance-sync"))
            .kind(ButtonKind::Quiet(None))
            .size(ButtonSize::Xs)
            .on_click(cx.listener(move |this, _, _, cx| this.relock(&id, cx)))
            .into_any_element()
    });
    let clearable = !overridden && !locked_now && page.selected_count(&kind.id) > 0;
    section(&kind.id, &kind.name, clearable, action, body, t, cx)
}

pub fn render(page: &mut BrowsePage, window: &mut Window, cx: &mut Context<BrowsePage>) -> AnyElement {
    let t = cx.theme().clone();
    let mut types = page.filter_types(cx);
    types.sort_by_key(|k| std::cmp::Reverse(k.priority()));
    let compat: Vec<&FilterType> = types.iter().filter(|k| !k.advanced && k.priority() > 0).collect();
    let content: Vec<&FilterType> = types.iter().filter(|k| !k.advanced && k.priority() == 0).collect();
    let advanced: Vec<&FilterType> = types.iter().filter(|k| k.advanced).collect();

    let toggle_label = if page.instance().is_some() {
        Some(fl!("labrys-browse-sidebar-hide-installed-content").to_string())
    } else if page.project_type() == "modpack" {
        Some(fl!("app-browse-hide-installed-modpacks"))
    } else {
        None
    };

    let mut root = div().flex().flex_col().pb(px(8.)).pt(px(4.));
    let mut first_group = true;
    let mut lead: Vec<AnyElement> = Vec::new();
    if let Some(label) = toggle_label {
        let on = page.hide_installed();
        lead.push(
            div()
                .px(px(16.))
                .py(px(8.))
                .child(
                    div()
                        .id("hide-installed")
                        .flex()
                        .h(px(24.))
                        .items_center()
                        .justify_between()
                        .gap(px(12.))
                        .cursor_pointer()
                        .text_size(px(16.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.contrast)
                        .child(label)
                        .child(Toggle::new("hide-installed-toggle", on).on_click(cx.listener(move |this, _, _, cx| {
                            this.set_hide_installed(!on, cx)
                        })))
                        .on_click(cx.listener(move |this, _, _, cx| this.set_hide_installed(!on, cx))),
                )
                .into_any_element(),
        );
    }
    if !compat.is_empty() || !lead.is_empty() {
        root = root.children(lead);
        for kind in compat {
            root = root.child(section_for(page, kind, window, &t, cx));
        }
        first_group = false;
    }
    if !content.is_empty() {
        if !first_group {
            root = root.child(divider(&t));
        }
        for kind in content {
            root = root.child(section_for(page, kind, window, &t, cx));
        }
        first_group = false;
    }
    if !advanced.is_empty() {
        if !first_group {
            root = root.child(divider(&t));
        }
        let open = page.advanced_open;
        let ids: Vec<String> = advanced.iter().map(|k| k.id.clone()).collect();
        let included = page.selected.iter().filter(|v| ids.contains(&v.kind) && !v.negative).count();
        let excluded = page.selected.iter().filter(|v| ids.contains(&v.kind) && v.negative).count();
        let badge = |count: usize, color: Hsla, bg: Hsla| {
            div()
                .px(px(6.))
                .py(px(2.))
                .rounded_full()
                .border_1()
                .border_color(color)
                .bg(bg)
                .text_size(px(12.))
                .line_height(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color)
                .child(count.to_string())
        };
        let mut body = div().flex().flex_col().gap(px(12.)).pt(px(8.));
        if open {
            for kind in &advanced {
                body = body.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .child(
                            div()
                                .text_size(px(14.))
                                .line_height(px(20.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.secondary)
                                .child(kind.name.clone()),
                        )
                        .when(kind.id == "advanced", |el| {
                            el.child(
                                div()
                                    .flex()
                                    .gap(px(8.))
                                    .opacity(0.8)
                                    .text_size(px(14.))
                                    .text_color(t.secondary)
                                    .child(div().mt(px(2.)).child(icon_sized("info", px(16.), t.secondary)))
                                    .child(fl!("browse-advanced-filters-persistence-note")),
                            )
                        })
                        .child(section_body_nested(page, kind, &t, cx)),
                );
            }
        }
        root = root.child(
            div()
                .px(px(16.))
                .py(px(8.))
                .child(
                    div()
                        .id("advanced-toggle")
                        .group("advanced-toggle")
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.advanced_open = !this.advanced_open;
                            cx.notify();
                        }))
                        .child(
                            div()
                                .flex()
                                .flex_1()
                                .items_center()
                                .gap(px(6.))
                                .text_size(px(16.))
                                .line_height(px(24.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.contrast)
                                .child(fl!("browse-filters-advanced"))
                                .when(!open && included > 0, |el| el.child(badge(included, t.brand, t.brand_highlight)))
                                .when(!open && excluded > 0, |el| el.child(badge(excluded, t.red, t.red_highlight))),
                        )
                        .child(
                            icon_sized("chevron-down", px(20.), t.base)
                                .group_hover("advanced-toggle", |s| s.text_color(t.contrast))
                                .with_transformation(gpui::Transformation::rotate(gpui::radians(
                                    if open { std::f32::consts::PI } else { 0. },
                                ))),
                        ),
                )
                .when(open, |el| el.child(body)),
        );
    }
    root.into_any_element()
}

fn section_body_nested(page: &BrowsePage, kind: &FilterType, t: &Theme, cx: &mut Context<BrowsePage>) -> AnyElement {
    nested(page, kind, t, cx)
}
