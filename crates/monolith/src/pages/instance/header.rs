//! The instance page header (`pages/instance/components/page-header`): icon, name, metadata, actions.

use gpui::{
    AnyElement, Anchor, App, Context, FontWeight, InteractiveElement, IntoElement, MouseButton,
    ParentElement, SharedString, Styled, Window, div, prelude::FluentBuilder as _,
    px,
};
use theseus::prelude::InstanceMetadata;

use super::InstancePage;
use crate::theme::ActiveTheme as _;
use crate::ui::{
    Avatar, AvatarSource, Button, ButtonColor, ButtonKind, ButtonSize, MenuItem, TextSize as _, TooltipExt as _,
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
            Some(fl!("instance-metadata-loader-tooltip")),
            cx,
        ),
    ];
    let playtime = meta.instance.recent_time_played + meta.instance.submitted_time_played;
    if show_play_time && playtime > 0 {
        metadata.push(meta_item("timer", format_playtime(playtime), Some(fl!("instance-metadata-playtime-tooltip")), cx));
    }
    metadata.push(match meta.instance.last_played {
        Some(time) => meta_item("clock", time_ago(time), Some(fl!("instance-last-played")), cx),
        None => meta_item("clock", fl!("instance-playtime-never-played").into(), Some(fl!("instance-last-played")), cx),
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
            .label(if page.stopping { fl!("instance-action-stopping") } else { fl!("button-stop") })
            .icon("stop-circle")
            .kind(ButtonKind::Colored(ButtonColor::Red))
            .size(ButtonSize::Xl)
            .disabled(page.stopping)
            .on_click(cx.listener(|this, _, _, cx| this.stop(cx)))
    } else if installing {
        Button::new("instance-installing")
            .label(fl!("label-installing"))
            .kind(ButtonKind::Colored(ButtonColor::Brand))
            .size(ButtonSize::Xl)
            .disabled(true)
    } else if meta.launch_blocked {
        Button::new("instance-locked")
            .label(fl!("button-play"))
            .icon("play")
            .kind(ButtonKind::Colored(ButtonColor::Brand))
            .size(ButtonSize::Xl)
            .disabled(true)
            .tooltip(fl!("instance-locked-play-tooltip"))
    } else if meta.instance.install_stage.as_str() != "installed" {
        Button::new("instance-repair")
            .label(fl!("instance-action-repair"))
            .icon("download")
            .kind(ButtonKind::Colored(ButtonColor::Brand))
            .size(ButtonSize::Xl)
            .on_click(cx.listener(|this, _, _, cx| this.repair(cx)))
    } else if page.starting {
        Button::new("instance-starting")
            .label(fl!("instance-action-starting"))
            .kind(ButtonKind::Colored(ButtonColor::Brand))
            .size(ButtonSize::Xl)
            .disabled(true)
    } else {
        Button::new("instance-play")
            .label(fl!("button-play"))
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
        let content_locked = meta.content_locked;
        move |event: &gpui::MouseDownEvent, _: &mut Window, cx: &mut App| {
            open_menu(event.position, Anchor::TopLeft, instance_actions(&id, running, content_locked, weak.clone()), cx)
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
                            Button::icon_button("instance-settings", "settings", fl!("instance-action-settings"))
                                .size(ButtonSize::Xl)
                                .on_click(move |_, window, cx| super::settings::open(&settings_id, window, cx)),
                        )
                        .child(
                            Button::icon_button("instance-more", "more-vertical", fl!("instance-action-more-actions"))
                                .kind(ButtonKind::Quiet(None))
                                .size(ButtonSize::Xl)
                                .on_click(more),
                        ),
                ),
        )
        .into_any_element()
}

fn meta_item(icon: &str, label: String, tooltip: Option<String>, cx: &App) -> AnyElement {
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
        .when_some(tooltip, |el, tip| el.tooltip_text(tip))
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
fn instance_actions(id: &str, running: bool, content_locked: bool, page: gpui::WeakEntity<InstancePage>) -> Vec<MenuItem> {
    let (folder_id, edit_id) = (id.to_string(), id.to_string());
    let mut items = Vec::new();
    if running {
        let page = page.clone();
        items.push(
            MenuItem::new(fl!("button-stop"), move |_, cx| {
                let _ = page.update(cx, |this, cx| this.stop(cx));
            })
            .icon("stop-circle")
            .tone(|t| t.red),
        );
    } else if !content_locked {
        let page = page.clone();
        items.push(
            MenuItem::new(fl!("button-play"), move |_, cx| {
                let _ = page.update(cx, |this, cx| this.play(cx));
            })
            .icon("play")
            .tone(|t| t.brand),
        );
    }
    items.push(MenuItem::Divider);
    items.push(MenuItem::new(fl!("button-edit"), move |window, cx| super::settings::open(&edit_id, window, cx)).icon("edit"));
    items.push(
        MenuItem::new(fl!("button-open-folder"), move |_, _| crate::pages::home::open_instance_folder(&folder_id)).icon("folder-open"),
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
        MenuItem::new(if has_icon { fl!("instance-settings-tabs-general-edit-icon-replace") } else { fl!("instance-settings-tabs-general-edit-icon-select") }, move |_, cx| {
            super::settings::pick_icon(&icon_id, cx)
        })
        .icon("upload"),
        MenuItem::new(fl!("instance-settings-tabs-general-edit-icon-create"), move |_, cx| super::settings::customize_icon(&gen_id, cx)).icon("palette"),
    ];
    if has_icon {
        icon_items.push(MenuItem::new(fl!("instance-settings-tabs-general-edit-icon-remove"), move |_, _| super::settings::remove_icon(&remove_id)).icon("trash"));
    }
    let mut items = vec![
        MenuItem::new(fl!("button-open-folder"), move |_, _| crate::pages::home::open_instance_folder(&folder_id)).icon("folder-open"),
        MenuItem::submenu(fl!("instance-settings-tabs-general-edit-icon"), icon_items).icon("edit"),
        MenuItem::new(fl!("instance-settings-tabs-general-duplicate-button"), move |_, cx| super::settings::duplicate(&dup_id, cx))
            .icon("copy")
            .disabled(meta.instance.install_stage.as_str() != "installed" || meta.quarantined),
    ];
    if !meta.quarantined {
        items.push(MenuItem::new(fl!("instance-action-export-modpack"), move |_, cx| super::export::open(&export_id, cx)).icon("package"));
    }
    if !meta.launch_blocked {
        let (name, id) = (meta.instance.name.clone(), meta.instance.id.clone());
        items.push(
            MenuItem::new(fl!("instance-action-create-shortcut"), move |_, cx| create_shortcut(name.clone(), id.clone(), None, None, cx))
                .icon("external"),
        );
    }
    if meta.shared_instance.as_ref().is_some_and(|s| s.role == theseus::prelude::SharedInstanceRole::Member) {
        let id = meta.instance.id.clone();
        items.push(MenuItem::Divider);
        items.push(
            MenuItem::new(fl!("button-report"), move |_, cx| super::admonitions::report(&id, false, cx))
                .icon("report")
                .tone(|t| t.red),
        );
    }
    items
}

/// `createInstanceShortcut` + `plugin:shortcuts|create_instance_shortcut` (Linux): asks where to
/// save "Monolith - <name>", then writes a `.desktop` entry that runs
/// `monolith modrinth://launch/instance/<id>[?server=…|?singleplayer_world=…]`, which the deep link
/// handler turns into a launch. Toasts "Shortcut created" / "Error creating shortcut".
pub fn create_shortcut(name: String, id: String, server: Option<String>, world: Option<String>, cx: &mut App) {
    let directory = dirs::desktop_dir()
        .filter(|d| d.is_dir())
        .or_else(dirs::home_dir)
        .unwrap_or_else(|| std::path::PathBuf::from("."));
    let receiver = cx.prompt_for_new_path(&directory, Some(&format!("Monolith - {name}")));
    cx.spawn(async move |cx| {
        let path = match receiver.await {
            Ok(Ok(Some(path))) => path,
            Ok(Err(error)) => {
                cx.update(|cx| crate::ui::notify_error(cx, &error));
                return;
            }
            _ => return,
        };
        let result = crate::backend::run(write_shortcut(name, id, server, world, path)).await;
        cx.update(|cx| match result {
            Ok(_) => crate::ui::notify(cx, crate::ui::Toast::new(crate::ui::ToastKind::Success, fl!("instance-worlds-shortcut-created"))),
            Err(error) => crate::ui::notify(
                cx,
                crate::ui::Toast::new(crate::ui::ToastKind::Error, fl!("app-instance-shortcut-creation-error")).text(format!("{error:#}")),
            ),
        });
    })
    .detach();
}

/// The shortcut's deep link (`instance_launch_url`).
fn launch_url(id: &str, server: Option<String>, world: Option<String>) -> url::Url {
    let mut url = url::Url::parse("modrinth://launch/instance").expect("static launch URL should parse");
    url.path_segments_mut().expect("launch URL should support path segments").push(id);
    if let Some(server) = server {
        url.query_pairs_mut().append_pair("server", &server);
    } else if let Some(world) = world {
        url.query_pairs_mut().append_pair("singleplayer_world", &world);
    }
    url
}

async fn write_shortcut(
    name: String,
    id: String,
    server: Option<String>,
    world: Option<String>,
    mut path: std::path::PathBuf,
) -> anyhow::Result<std::path::PathBuf> {
    use std::os::unix::fs::PermissionsExt as _;
    if server.is_some() && world.is_some() {
        anyhow::bail!("shortcut cannot launch both a server and a singleplayer world");
    }
    // `shortcut_path_with_extension`.
    if path.extension().is_none_or(|ext| ext != "desktop")
        && let Some(file_name) = path.file_name()
    {
        let mut file_name = file_name.to_os_string();
        file_name.push(".desktop");
        path.set_file_name(file_name);
    }
    let escape = |s: &str| s.replace('\\', "\\\\").replace('\n', "\\n").replace('\r', "");
    let quote = |s: &str| {
        format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\"").replace('$', "\\$").replace('`', "\\`"))
    };
    let existed = tokio::fs::try_exists(&path).await.unwrap_or(false);
    let contents = format!(
        "[Desktop Entry]\nType=Application\nName={}\nExec=monolith {}\nIcon=monolith\nTerminal=false\nCategories=Game;\n",
        escape(&format!("Launch {name}")),
        quote(launch_url(&id, server, world).as_str()),
    );
    let result: anyhow::Result<()> = async {
        tokio::fs::write(&path, contents).await?;
        let mut permissions = tokio::fs::metadata(&path).await?.permissions();
        permissions.set_mode(0o755);
        tokio::fs::set_permissions(&path, permissions).await?;
        Ok(())
    }
    .await;
    if let Err(error) = result {
        // `cleanup_shortcut_artifact`: don't leave a half-written new file behind.
        if !existed {
            let _ = tokio::fs::remove_file(&path).await;
        }
        return Err(error);
    }
    Ok(path)
}
