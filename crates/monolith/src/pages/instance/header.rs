//! The instance page header (`pages/instance/components/page-header`): icon, name, metadata, actions.

use gpui::{
    AnyElement, Anchor, App, Context, FontWeight, InteractiveElement, IntoElement, MouseButton,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder as _,
    px,
};
use theseus::prelude::InstanceMetadata;

use super::InstancePage;
use crate::theme::ActiveTheme as _;
use crate::ui::{
    Avatar, AvatarSource, Button, ButtonColor, ButtonKind, ButtonSize, MenuItem, TextSize as _, Tooltip,
    icon_sized, loader_label, open_menu, time_ago,
};

pub fn render(page: &mut InstancePage, meta: &InstanceMetadata, _window: &mut Window, cx: &mut Context<InstancePage>) -> AnyElement {
    let t = cx.theme().clone();
    let store = page.store.read(cx);
    let id = page.id.clone();
    let running = store.is_running(&id);
    let installing = store.active_job(&id).is_some()
        || matches!(meta.instance.install_stage.as_str(), "minecraft_installing" | "pack_installing");
    let show_play_time = store.settings.as_ref().is_some_and(|s| s.show_play_time);

    let mut metadata: Vec<AnyElement> = vec![
        meta_item(
            "tag",
            format!(
                "{} {}",
                loader_label(meta.applied_content_set.loader.as_str()),
                meta.applied_content_set.game_version
            ),
            Some("Mod loader and Minecraft version"),
            cx,
        ),
    ];
    let playtime = meta.instance.recent_time_played + meta.instance.submitted_time_played;
    if show_play_time && playtime > 0 {
        metadata.push(meta_item("timer", format_playtime(playtime), Some("Total playtime"), cx));
    }
    metadata.push(match meta.instance.last_played {
        Some(time) => meta_item("clock", time_ago(time), Some("Last played"), cx),
        None => meta_item("clock", "Never played".into(), Some("Last played"), cx),
    });
    // Bullet dividers sit centred in the 26px gaps between items.
    let mut row = div().flex().flex_wrap().items_center().min_w_0();
    for (i, item) in metadata.into_iter().enumerate() {
        if i > 0 {
            row = row.child(
                div()
                    .w(px(26.))
                    .flex()
                    .justify_center()
                    .child(div().size(px(4.)).rounded_full().bg(crate::theme::with_alpha(t.secondary, 0.3))),
            );
        }
        row = row.child(item);
    }

    let primary: Button = if running {
        Button::new("instance-stop")
            .label(if page.stopping { "Stopping..." } else { "Stop" })
            .icon("stop-circle")
            .kind(ButtonKind::Colored(ButtonColor::Red))
            .size(ButtonSize::Xl)
            .disabled(page.stopping)
            .on_click(cx.listener(|this, _, _, cx| this.stop(cx)))
    } else if installing {
        Button::new("instance-installing")
            .label("Installing...")
            .kind(ButtonKind::Colored(ButtonColor::Brand))
            .size(ButtonSize::Xl)
            .disabled(true)
    } else if meta.launch_blocked {
        Button::new("instance-locked")
            .label("Play")
            .icon("play")
            .kind(ButtonKind::Colored(ButtonColor::Brand))
            .size(ButtonSize::Xl)
            .disabled(true)
            .tooltip("This instance has been locked")
    } else if meta.instance.install_stage.as_str() != "installed" {
        Button::new("instance-repair")
            .label("Repair")
            .icon("download")
            .kind(ButtonKind::Colored(ButtonColor::Brand))
            .size(ButtonSize::Xl)
            .on_click(cx.listener(|this, _, _, cx| this.repair(cx)))
    } else if page.starting {
        Button::new("instance-starting")
            .label("Starting...")
            .kind(ButtonKind::Colored(ButtonColor::Brand))
            .size(ButtonSize::Xl)
            .disabled(true)
    } else {
        Button::new("instance-play")
            .label("Play")
            .icon("play")
            .kind(ButtonKind::Colored(ButtonColor::Brand))
            .size(ButtonSize::Xl)
            .on_click(cx.listener(|this, _, _, cx| this.play(cx)))
    };

    let settings_id = id.clone();
    let more = {
        let weak = cx.weak_entity();
        let meta = meta.clone();
        move |event: &gpui::ClickEvent, _: &mut Window, cx: &mut App| {
            open_menu(event.position(), Anchor::TopRight, more_actions(&meta, weak.clone()), cx)
        }
    };
    let context_menu = {
        let weak = cx.weak_entity();
        let id = id.clone();
        move |event: &gpui::MouseDownEvent, _: &mut Window, cx: &mut App| {
            open_menu(event.position, Anchor::TopLeft, instance_actions(&id, running, weak.clone()), cx)
        }
    };

    div()
        .id("instance-header")
        .p(px(24.))
        .pb(px(16.))
        .on_mouse_down(MouseButton::Right, context_menu)
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(16.))
                .pb(px(16.))
                .border_b_1()
                .border_color(t.divider)
                .child(
                    Avatar::new(AvatarSource::from_icon(meta.instance.icon_path.as_deref()), px(64.)).tint_by(id.clone()),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .justify_center()
                        .gap(px(8.))
                        .child(
                            div().flex().items_center().gap(px(8.)).child(
                                div()
                                    .text_size(px(24.))
                                    .line_height(px(24.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(t.contrast)
                                    .truncate()
                                    .child(meta.instance.name.clone()),
                            ),
                        )
                        .child(row),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(primary)
                        .child(
                            Button::icon_button("instance-settings", "settings", "Instance settings")
                                .size(ButtonSize::Xl)
                                .on_click(move |_, window, cx| super::settings::open(&settings_id, window, cx)),
                        )
                        .child(
                            Button::icon_button("instance-more", "more-vertical", "More actions")
                                .kind(ButtonKind::Quiet(None))
                                .size(ButtonSize::Xl)
                                .on_click(more),
                        ),
                ),
        )
        .into_any_element()
}

fn meta_item(icon: &str, label: String, tooltip: Option<&'static str>, cx: &App) -> AnyElement {
    let t = cx.theme();
    div()
        .id(SharedString::from(format!("meta-{icon}")))
        .flex()
        .items_center()
        .gap(px(8.))
        .text_base_tw()
        .line_height(px(16.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(t.secondary)
        .whitespace_nowrap()
        .when_some(tooltip, |el, tip| el.tooltip(Tooltip::text(tip)))
        .child(icon_sized(icon, px(20.), t.secondary))
        .child(label)
        .into_any_element()
}

/// `formatPlaytime`: whole hours, else minutes, else seconds.
fn format_playtime(seconds: u64) -> String {
    let plural = |n: u64, unit: &str| format!("{n} {unit}{}", if n == 1 { "" } else { "s" });
    if seconds >= 3600 {
        plural(seconds / 3600, "hour")
    } else if seconds >= 60 {
        plural(seconds / 60, "minute")
    } else {
        plural(seconds, "second")
    }
}

/// The right-click "Instance actions" menu on the header.
fn instance_actions(id: &str, running: bool, page: gpui::WeakEntity<InstancePage>) -> Vec<MenuItem> {
    let (folder_id, edit_id) = (id.to_string(), id.to_string());
    let mut items = Vec::new();
    if running {
        let page = page.clone();
        items.push(
            MenuItem::new("Stop", move |_, cx| {
                let _ = page.update(cx, |this, cx| this.stop(cx));
            })
            .icon("stop-circle")
            .tone(|t| t.red),
        );
    } else {
        let page = page.clone();
        items.push(
            MenuItem::new("Play", move |_, cx| {
                let _ = page.update(cx, |this, cx| this.play(cx));
            })
            .icon("play")
            .tone(|t| t.brand),
        );
    }
    items.push(MenuItem::Divider);
    items.push(MenuItem::new("Edit", move |window, cx| super::settings::open(&edit_id, window, cx)).icon("edit"));
    items.push(
        MenuItem::new("Open folder", move |_, _| crate::pages::home::open_instance_folder(&folder_id)).icon("folder-open"),
    );
    items
}

/// The header's overflow menu (`page-header/index.vue` `moreActions`).
fn more_actions(meta: &InstanceMetadata, _page: gpui::WeakEntity<InstancePage>) -> Vec<MenuItem> {
    let id = meta.instance.id.clone();
    let (folder_id, icon_id, gen_id, remove_id, dup_id, export_id) =
        (id.clone(), id.clone(), id.clone(), id.clone(), id.clone(), id);
    let has_icon = meta.instance.icon_path.is_some();
    let mut icon_items = vec![
        MenuItem::new(if has_icon { "Replace icon" } else { "Select icon" }, move |_, cx| {
            super::settings::pick_icon(&icon_id, cx)
        })
        .icon("upload"),
        MenuItem::new("Create an icon", move |_, cx| super::settings::customize_icon(&gen_id, cx)).icon("palette"),
    ];
    if has_icon {
        icon_items.push(MenuItem::new("Remove icon", move |_, _| super::settings::remove_icon(&remove_id)).icon("trash"));
    }
    let mut items = vec![
        MenuItem::new("Open folder", move |_, _| crate::pages::home::open_instance_folder(&folder_id)).icon("folder-open"),
        MenuItem::submenu("Edit icon", icon_items).icon("edit"),
        MenuItem::new("Duplicate", move |_, cx| super::settings::duplicate(&dup_id, cx))
            .icon("copy")
            .disabled(meta.instance.install_stage.as_str() != "installed" || meta.quarantined),
    ];
    if !meta.quarantined {
        items.push(MenuItem::new("Export modpack", move |_, cx| super::export::open(&export_id, cx)).icon("package"));
    }
    items
}
