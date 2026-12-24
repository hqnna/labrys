//! The Quickplay tab (`features/instances/pages/quickplay-page`): servers and singleplayer worlds.

use std::collections::HashMap;

use gpui::{
    AnyElement, Anchor, App, AppContext as _, ClipboardItem, Context, Entity, FontWeight, InteractiveElement,
    IntoElement, MouseButton, ParentElement, Render, SharedString, Styled, Window,
    div, prelude::FluentBuilder as _, px,
};
use theseus::worlds::{ProtocolVersion, ServerPackStatus, ServerStatus, SingleplayerGameMode, World, WorldDetails};

use crate::theme::ActiveTheme as _;
use crate::ui::{
    Avatar, AvatarSource, Button, ButtonColor, ButtonKind, ButtonSize, Checkbox, Dropdown, InputEvent,
    InputFrame, MenuItem, ModalFrame, TabsStyle, TextInput, TextSize as _, TooltipExt as _, close_modal, format_number,
    icon_sized, open_menu, open_modal, spinner, time_ago,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Servers,
    Worlds,
}

enum Status {
    Loading,
    Online(Box<ServerStatus>),
    Offline,
}

pub struct WorldsTab {
    id: String,
    worlds: Option<Vec<World>>,
    protocol: Option<ProtocolVersion>,
    statuses: HashMap<String, Status>,
    tab: Tab,
    tab_chosen: bool,
    search: Entity<TextInput>,
    filters: Vec<&'static str>,
    refreshing: bool,
    /// The world being launched (`Starting...` on its button).
    starting: Option<String>,
}

fn world_key(world: &World) -> String {
    match &world.details {
        WorldDetails::Singleplayer { path, .. } => format!("world:{path}"),
        WorldDetails::Server { address, index, .. } => format!("server:{index}:{address}"),
    }
}

impl WorldsTab {
    pub fn new(id: String, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| TextInput::new(fl!("filter-bar-search-placeholder"), cx));
        cx.subscribe(&search, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Changed) {
                cx.notify();
            }
        })
        .detach();
        let listen_id = id.clone();
        super::listen(cx, move |this: &mut Self, event, cx| {
            if super::is_instance_event(event, &listen_id) {
                this.reload(false, cx);
            }
        });
        let store = crate::shell::store(cx);
        cx.observe(&store, |_, _, cx| cx.notify()).detach();
        let mut tab = Self {
            id,
            worlds: None,
            protocol: None,
            statuses: HashMap::new(),
            tab: Tab::Servers,
            tab_chosen: false,
            search,
            filters: Vec::new(),
            refreshing: false,
            starting: None,
        };
        tab.reload(true, cx);
        tab
    }

    fn reload(&mut self, ping: bool, cx: &mut Context<Self>) {
        let id = self.id.clone();
        let task = crate::backend::run(async move {
            let worlds = theseus::worlds::get_instance_worlds(&id).await?;
            let protocol = theseus::worlds::get_instance_protocol_version(&id).await.ok().flatten();
            Ok((worlds, protocol))
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                match result {
                    Ok((worlds, protocol)) => {
                        this.protocol = protocol;
                        if !this.tab_chosen {
                            let has_servers = worlds.iter().any(|w| matches!(w.details, WorldDetails::Server { .. }));
                            let has_worlds = worlds.iter().any(|w| matches!(w.details, WorldDetails::Singleplayer { .. }));
                            this.tab = if !has_servers && has_worlds { Tab::Worlds } else { Tab::Servers };
                        }
                        this.worlds = Some(worlds);
                        if ping {
                            this.ping_all(cx);
                        }
                    }
                    Err(error) => {
                        tracing::error!("Failed to load worlds: {error:#}");
                        this.worlds = Some(Vec::new());
                    }
                }
                this.refreshing = false;
                cx.notify();
            })
        })
        .detach();
    }

    fn ping_all(&mut self, cx: &mut Context<Self>) {
        let addresses: Vec<String> = self
            .worlds
            .iter()
            .flatten()
            .filter_map(|w| match &w.details {
                WorldDetails::Server { address, .. } => Some(address.clone()),
                _ => None,
            })
            .collect();
        for address in addresses {
            self.ping(address, cx);
        }
    }

    fn ping(&mut self, address: String, cx: &mut Context<Self>) {
        self.statuses.insert(address.clone(), Status::Loading);
        let protocol = self.protocol.clone();
        let target = address.clone();
        let task = crate::backend::run(async move { theseus::worlds::get_server_status(&target, protocol).await });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                this.statuses.insert(
                    address,
                    match result {
                        Ok(status) => Status::Online(Box::new(status)),
                        Err(_) => Status::Offline,
                    },
                );
                cx.notify();
            })
        })
        .detach();
    }

    /// `joinWorld`: locked instances can't be joined; errors go to the error modal.
    fn play(&mut self, world: &World, cx: &mut Context<Self>) {
        let blocked = crate::shell::store(cx).read(cx).instance(&self.id).is_none_or(|m| m.launch_blocked);
        if blocked || !super::require_minecraft_account(cx) {
            return;
        }
        let quick = match &world.details {
            WorldDetails::Singleplayer { path, .. } => theseus::instance::QuickPlayType::Singleplayer(path.clone()),
            WorldDetails::Server { address, .. } => {
                theseus::instance::QuickPlayType::Server(theseus::server_address::ServerAddress::Unresolved(address.clone()))
            }
        };
        self.launch(world_key(world), quick, cx);
    }

    fn launch(&mut self, key: String, quick: theseus::instance::QuickPlayType, cx: &mut Context<Self>) {
        let id = self.id.clone();
        self.starting = Some(key);
        cx.notify();
        let task = crate::backend::run(async move { theseus::instance::run(&id, quick).await });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                this.starting = None;
                if let Err(error) = result {
                    crate::ui::show_error(&error, crate::ui::ErrorContext { instance_id: Some(this.id.clone()) }, cx);
                }
                cx.notify();
            })
        })
        .detach();
    }

    fn after<T: Send + 'static>(&self, title: String, fut: impl std::future::Future<Output = anyhow::Result<T>> + Send + 'static, cx: &mut Context<Self>) {
        let task = crate::backend::run(fut);
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                if let Err(error) = result {
                    super::show_error(&title, &error, cx);
                }
                this.reload(false, cx);
            })
        })
        .detach();
    }

    /// `WorldItem`'s "Create shortcut": a launcher entry that joins this server or world.
    fn shortcut_item(&self, world: &World, server: Option<String>, singleplayer: Option<String>, cx: &App) -> Option<MenuItem> {
        let blocked = crate::shell::store(cx).read(cx).instance(&self.id).is_none_or(|m| m.launch_blocked);
        if blocked {
            return None;
        }
        let (name, id) = (world_name(world), self.id.clone());
        Some(
            MenuItem::new(fl!("instance-worlds-create_shortcut"), move |_, cx| {
                super::header::create_shortcut(name.clone(), id.clone(), server.clone(), singleplayer.clone(), cx)
            })
            .icon("external"),
        )
    }

    fn world_menu(&self, world: &World, cx: &mut Context<Self>) -> Vec<MenuItem> {
        let weak = cx.weak_entity();
        let mut items = Vec::new();
        match &world.details {
            WorldDetails::Server { address, index, .. } => {
                let (a, w) = (address.clone(), weak.clone());
                items.push(
                    MenuItem::new(fl!("button-refresh"), move |_, cx| {
                        let _ = w.update(cx, |this, cx| this.ping(a.clone(), cx));
                    })
                    .icon("updated"),
                );
                let a = address.clone();
                items.push(
                    MenuItem::new(fl!("instance-worlds-copy_address"), move |_, cx| cx.write_to_clipboard(ClipboardItem::new_string(a.clone())))
                        .icon("clipboard-copy"),
                );
                let (w, edited) = (weak.clone(), world.clone());
                items.push(
                    MenuItem::new(fl!("app-instance-action-edit"), move |_, cx| {
                        let _ = w.update(cx, |this, cx| this.open_server_form(Some(edited.clone()), cx));
                    })
                    .icon("edit"),
                );
                items.extend(self.shortcut_item(world, Some(address.clone()), None, cx));
                items.push(MenuItem::Divider);
                let (w, index, name) = (weak.clone(), *index, world_name(world));
                items.push(
                    MenuItem::new(fl!("app-synced-content-desync-remove"), move |_, cx| {
                        let w = w.clone();
                        confirm(
                            fl!("app-instance-worlds-remove-server-modal-remove-button"),
                            fl!("app-instance-worlds-remove-server-modal-warning-header", name = name.clone()),
                            fl!("monolith-instance-worlds-this-server-will-be-removed-from").into(),
                            fl!("app-instance-worlds-remove-server-modal-remove-button"),
                            move |cx| {
                                let _ = w.update(cx, |this, cx| {
                                    let id = this.id.clone();
                                    this.after(fl!("monolith-instance-worlds-couldnt-remove-the-server"), async move {
                                        theseus::worlds::remove_server_from_instance(&id, index).await
                                    }, cx);
                                });
                            },
                            cx,
                        );
                    })
                    .icon("trash")
                    .tone(|t| t.red),
                );
            }
            WorldDetails::Singleplayer { path, locked, .. } => {
                let (id, p) = (self.id.clone(), path.clone());
                items.push(
                    MenuItem::new(fl!("app-library-instance-action-open-folder"), move |_, _| {
                        let (id, p) = (id.clone(), p.clone());
                        let _ = crate::backend::run(async move {
                            let dir = theseus::instance::get_full_path(&id).await?.join("saves").join(p);
                            open::that_detached(dir)?;
                            Ok(())
                        });
                    })
                    .icon("folder-open"),
                );
                let (w, edited) = (weak.clone(), world.clone());
                items.push(
                    MenuItem::new(fl!("app-instance-action-edit"), move |_, cx| {
                        let _ = w.update(cx, |this, cx| this.open_world_form(edited.clone(), cx));
                    })
                    .icon("edit")
                    .disabled(*locked),
                );
                items.extend(self.shortcut_item(world, None, Some(path.clone()), cx));
                items.push(MenuItem::Divider);
                let (w, p, name) = (weak.clone(), path.clone(), world_name(world));
                items.push(
                    MenuItem::new(fl!("app-library-instance-action-delete"), move |_, cx| {
                        let (w, p) = (w.clone(), p.clone());
                        confirm(
                            fl!("app-instance-worlds-delete-world-modal-delete-button"),
                            fl!("app-instance-worlds-delete-world-modal-warning-header", name = name.clone()),
                            fl!("app-instance-worlds-delete-world-modal-warning-body").into(),
                            fl!("app-instance-worlds-delete-world-modal-delete-button"),
                            move |cx| {
                                let p = p.clone();
                                let _ = w.update(cx, |this, cx| {
                                    let id = this.id.clone();
                                    this.after(fl!("monolith-instance-worlds-couldnt-delete-the-world"), async move {
                                        let dir = theseus::instance::get_full_path(&id).await?;
                                        theseus::worlds::delete_world(&dir, &p).await
                                    }, cx);
                                });
                            },
                            cx,
                        );
                    })
                    .icon("trash")
                    .tone(|t| t.red)
                    .disabled(*locked),
                );
            }
        }
        items
    }

    fn open_server_form(&mut self, editing: Option<World>, cx: &mut Context<Self>) {
        let weak = cx.weak_entity();
        let view = cx.new(|cx| ServerForm::new(editing, weak, cx));
        open_modal(view, cx);
    }

    fn open_world_form(&mut self, world: World, cx: &mut Context<Self>) {
        let weak = cx.weak_entity();
        let view = cx.new(|cx| WorldForm::new(world, weak, cx));
        open_modal(view, cx);
    }

    fn browse_servers(&self, cx: &mut App) {
        crate::shell::navigate(
            crate::router::Route::Browse { project_type: "server".into(), instance: Some(self.id.clone()) },
            cx,
        );
    }

    fn item(&self, world: &World, running: bool, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme().clone();
        let key = world_key(world);
        let name = world_name(world);
        let status = match &world.details {
            WorldDetails::Server { address, .. } => self.statuses.get(address),
            _ => None,
        };
        let icon = match (&world.details, status) {
            (WorldDetails::Server { .. }, Some(Status::Online(s))) if s.favicon.is_some() => {
                AvatarSource::Url(s.favicon.as_ref().map(|u| u.to_string()).unwrap_or_default().into())
            }
            _ => world_icon(world),
        };

        let kind_label: AnyElement = match (&world.details, status) {
            (WorldDetails::Singleplayer { .. }, _) => div()
                .flex()
                .items_center()
                .gap(px(4.))
                .child(icon_sized("user", px(16.), t.secondary))
                .child(fl!("project-card-environment-singleplayer"))
                .into_any_element(),
            (WorldDetails::Server { .. }, Some(Status::Loading)) => div()
                .flex()
                .items_center()
                .gap(px(4.))
                .child(spinner(SharedString::from(format!("ping-{key}")), px(20.), t.secondary))
                .child(fl!("profile-details-label-loading-github-profile"))
                .into_any_element(),
            (WorldDetails::Server { .. }, Some(Status::Online(s))) => div()
                .flex()
                .items_center()
                .gap(px(4.))
                .child(
                    div()
                        .id(SharedString::from(format!("signal-{key}")))
                        .tooltip_text(format!("{}ms", s.ping.unwrap_or(0)))
                        .child(icon_sized("signal", px(20.), t.green)),
                )
                .child(fl!(
                    "app-settings-synced-options-multiplayer-servers-players-online",
                    count = s.players.as_ref().map(|p| p.online.max(0) as u64).unwrap_or(0)
                ))
                .into_any_element(),
            (WorldDetails::Server { .. }, _) => div()
                .flex()
                .items_center()
                .gap(px(4.))
                .child(icon_sized("no-signal", px(20.), t.secondary))
                .child(fl!("app-world-world-item-offline"))
                .into_any_element(),
        };

        let middle: AnyElement = match (&world.details, status) {
            (WorldDetails::Singleplayer { hardcore: true, .. }, _) => div()
                .flex()
                .items_center()
                .gap(px(4.))
                .text_color(t.red)
                .child(icon_sized("skull", px(16.), t.red))
                .child(fl!("instance-worlds-hardcore"))
                .into_any_element(),
            (WorldDetails::Singleplayer { game_mode, .. }, _) => {
                let (icon, label) = match game_mode {
                    SingleplayerGameMode::Survival => ("pickaxe", fl!("instance-worlds-game_mode-survival")),
                    SingleplayerGameMode::Creative => ("blocks", fl!("instance-worlds-game_mode-creative")),
                    SingleplayerGameMode::Adventure => ("compass", fl!("instance-worlds-game_mode-adventure")),
                    SingleplayerGameMode::Spectator => ("eye", fl!("instance-worlds-game_mode-spectator")),
                };
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .child(icon_sized(icon, px(16.), t.secondary))
                    .child(label)
                    .into_any_element()
            }
            (WorldDetails::Server { .. }, Some(Status::Loading)) => div()
                .flex()
                .items_center()
                .gap(px(4.))
                .child(spinner(SharedString::from(format!("motd-{key}")), px(20.), t.secondary))
                .child(fl!("profile-details-label-loading-github-profile"))
                .into_any_element(),
            (WorldDetails::Server { .. }, Some(Status::Online(s))) => div()
                .font_weight(FontWeight::NORMAL)
                .line_height(px(20.))
                .text_color(t.secondary)
                .line_clamp(2)
                .child(motd_text(s).unwrap_or_else(|| fl!("instance-worlds-a_minecraft_server").into()))
                .into_any_element(),
            (WorldDetails::Server { .. }, _) => div()
                .font_weight(FontWeight::NORMAL)
                .line_height(px(20.))
                .text_color(t.red)
                .child(fl!("instance-worlds-cant_connect"))
                .into_any_element(),
        };

        let starting = self.starting.as_deref() == Some(key.as_str());
        let play: AnyElement = if running {
            let id = self.id.clone();
            Button::new(SharedString::from(format!("stop-{key}")))
                .label(fl!("app-library-instance-stop"))
                .icon("stop-circle")
                .kind(ButtonKind::Colored(ButtonColor::Red))
                .size(ButtonSize::Lg)
                .on_click(move |_, _, _| crate::pages::home::stop_instance(&id))
                .into_any_element()
        } else {
            let w = world.clone();
            let locked = matches!(world.details, WorldDetails::Singleplayer { locked: true, .. });
            let mut b = Button::new(SharedString::from(format!("play-{key}")))
                .label(fl!("app-library-instance-play"))
                .icon(if starting { "spinner" } else { "play" })
                .kind(ButtonKind::Colored(ButtonColor::Brand))
                .size(ButtonSize::Lg)
                .disabled(starting || self.starting.is_some() || locked)
                .on_click(cx.listener(move |this, _, _, cx| this.play(&w, cx)));
            if locked {
                b = b.tooltip(fl!("instance-worlds-world_in_use"));
            }
            b.into_any_element()
        };

        let menu_world = world.clone();
        let ctx_world = world.clone();
        let group: SharedString = format!("world-{key}").into();
        div()
            .id(group.clone())
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                    let items = this.world_menu(&ctx_world, cx);
                    open_menu(event.position, Anchor::TopLeft, items, cx);
                }),
            )
            .flex()
            .items_center()
            .gap(px(8.))
            .min_h(px(80.))
            .p(px(12.))
            .rounded(px(20.))
            .bg(t.surface_3)
            .border_1()
            .border_color(t.surface_4)
            .shadow(crate::pages::home::card_shadow())
            .child(Avatar::new(icon, px(56.)).radius(px(14.)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .justify_center()
                    .gap(px(2.))
                    .min_w_0()
                    .flex_1()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(
                                div()
                                    .text_lg_tw()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(t.contrast)
                                    .truncate()
                                    .child(name),
                            )
                            .child(
                                div()
                                    .text_base_tw()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(t.secondary)
                                    .whitespace_nowrap()
                                    .child(kind_label),
                            ),
                    )
                    .child(div().text_base_tw().text_color(t.secondary).child(match world.last_played {
                        Some(time) => time_ago(time),
                        None => fl!("app-world-world-item-not-played-yet").into(),
                    })),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .justify_center()
                    .text_center()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.secondary)
                    .child(middle),
            )
            .child(
                div().flex().gap(px(4.)).justify_end().child(play).child(
                    Button::icon_button(SharedString::from(format!("more-{key}")), "more-vertical", &fl!("instance-worlds-more-options"))
                        .kind(ButtonKind::Quiet(None))
                        .size(ButtonSize::Lg)
                        .on_click(cx.listener(move |this, event: &gpui::ClickEvent, _, cx| {
                            let items = this.world_menu(&menu_world, cx);
                            open_menu(event.position(), Anchor::TopRight, items, cx);
                        })),
                ),
            )
            .into_any_element()
    }
}

fn world_icon(world: &World) -> AvatarSource {
    let Some(icon) = &world.icon else { return AvatarSource::None };
    if let Some(path) = icon.as_ref().left() {
        AvatarSource::Path(path.clone())
    } else if let Some(url) = icon.as_ref().right() {
        AvatarSource::Url(url.to_string().into())
    } else {
        AvatarSource::None
    }
}

fn world_name(world: &World) -> String {
    if world.name.is_empty() {
        match &world.details {
            WorldDetails::Singleplayer { path, .. } => path.clone(),
            WorldDetails::Server { address, .. } => address.clone(),
        }
    } else {
        world.name.clone()
    }
}

/// Plain text of a server's MOTD (`description` is a chat component or a string).
fn motd_text(status: &ServerStatus) -> Option<String> {
    fn collect(value: &serde_json::Value, out: &mut String) {
        match value {
            serde_json::Value::String(s) => out.push_str(s),
            serde_json::Value::Object(map) => {
                if let Some(text) = map.get("text") {
                    collect(text, out);
                }
                if let Some(serde_json::Value::Array(extra)) = map.get("extra") {
                    for part in extra {
                        collect(part, out);
                    }
                }
            }
            serde_json::Value::Array(parts) => parts.iter().for_each(|p| collect(p, out)),
            _ => {}
        }
    }
    let raw = status.description.as_ref()?;
    let value: serde_json::Value = serde_json::from_str(raw.get()).ok()?;
    let mut text = String::new();
    collect(&value, &mut text);
    // Strip legacy § formatting codes.
    let mut clean = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '§' {
            chars.next();
        } else {
            clean.push(c);
        }
    }
    let clean = clean.lines().map(str::trim).collect::<Vec<_>>().join("\n");
    (!clean.trim().is_empty()).then_some(clean)
}

fn confirm(
    title: String,
    heading: String,
    body: String,
    confirm: String,
    on_confirm: impl Fn(&mut App) + 'static,
    cx: &mut App,
) {
    let view = cx.new(|_| crate::pages::placeholder::ConfirmModal {
        title: title.into(),
        body: format!("{heading}\n\n{body}").into(),
        confirm: confirm.into(),
        on_confirm: Box::new(move |_, cx| on_confirm(cx)),
    });
    open_modal(view, cx);
}

impl Render for WorldsTab {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let Some(worlds) = self.worlds.clone() else {
            return div().flex().justify_center().py(px(48.)).child(spinner("worlds-loading", px(32.), t.secondary)).into_any_element();
        };
        let running = crate::shell::store(cx).read(cx).is_running(&self.id);
        let servers: Vec<&World> = worlds.iter().filter(|w| matches!(w.details, WorldDetails::Server { .. })).collect();
        let singles: Vec<&World> =
            worlds.iter().filter(|w| matches!(w.details, WorldDetails::Singleplayer { .. })).collect();
        let active = if self.tab == Tab::Servers { &servers } else { &singles };
        let query = self.search.read(cx).text().to_lowercase();

        let mut filter_options: Vec<(&'static str, String)> = Vec::new();
        let online = |w: &World| match &w.details {
            WorldDetails::Server { address, .. } => matches!(self.statuses.get(address), Some(Status::Online(_))),
            _ => false,
        };
        if self.tab == Tab::Servers && servers.iter().any(|w| online(w)) && servers.iter().any(|w| !online(w)) {
            filter_options.push(("online", fl!("app-instance-worlds-filter-online")));
            filter_options.push(("offline", fl!("app-world-world-item-offline")));
        }
        let shown: Vec<&World> = active
            .iter()
            .copied()
            .filter(|w| query.is_empty() || world_name(w).to_lowercase().contains(&query))
            .filter(|w| {
                let want_on = self.filters.contains(&"online");
                let want_off = self.filters.contains(&"offline");
                want_on == want_off || (want_on && online(w)) || (want_off && !online(w))
            })
            .collect();

        let mut content = div().flex().flex_col().gap(px(16.));
        if !worlds.is_empty() {
            let weak = cx.weak_entity();
            let tabs = crate::ui::Tabs::new("quickplay-tabs", if self.tab == Tab::Servers { 0 } else { 1 })
                .style(TabsStyle::Toolbar)
                .tab(fl!("app-browse-project-type-servers"), None)
                .tab(fl!("app-instance-worlds-tab-worlds"), None)
                .on_select(move |i, _, _, cx| {
                    let _ = weak.update(cx, |this, cx| {
                        this.tab = if i == 0 { Tab::Servers } else { Tab::Worlds };
                        this.tab_chosen = true;
                        this.filters.clear();
                        cx.notify();
                    });
                });
            let count = active.len();
            self.search.update(cx, |input, _| {
                input.set_placeholder(if self.tab == Tab::Servers {
                    fl!("app-instance-worlds-search-servers-placeholder", count = count)
                } else {
                    fl!("app-instance-worlds-search-worlds-placeholder", count = count)
                })
            });
            let mut toolbar = div().flex().flex_col().gap(px(16.)).child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .child(tabs)
                    .when(self.tab == Tab::Servers && !servers.is_empty(), |el| {
                        el.child(
                            div()
                                .ml_auto()
                                .flex()
                                .gap(px(8.))
                                .child(
                                    Button::new("browse-servers")
                                        .label(fl!("app-instance-worlds-browse-servers"))
                                        .icon("compass")
                                        .kind(ButtonKind::Outlined(None))
                                        .size(ButtonSize::Lg)
                                        .on_click(cx.listener(|this, _, _, cx| this.browse_servers(cx))),
                                )
                                .child(
                                    Button::new("add-server")
                                        .label(fl!("instance-add-server-add-server"))
                                        .icon("plus")
                                        .kind(ButtonKind::Colored(ButtonColor::Brand))
                                        .size(ButtonSize::Lg)
                                        .on_click(cx.listener(|this, _, _, cx| this.open_server_form(None, cx))),
                                ),
                        )
                    }),
            );
            if count > 0 {
                let mut search_row = div().flex().flex_col().child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(div().flex_1().min_w(px(192.)).child(InputFrame::new(&self.search).icon("search").medium()))
                        .child(
                            Button::icon_button("worlds-refresh", "refresh-cw", &if self.refreshing { fl!("label-refreshing") } else { fl!("button-refresh") })
                                .kind(ButtonKind::Outlined(None))
                                .size(ButtonSize::Lg)
                                .disabled(self.refreshing)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.refreshing = true;
                                    this.reload(true, cx);
                                })),
                        ),
                );
                if !filter_options.is_empty() {
                    let chips: Vec<AnyElement> = filter_options
                        .iter()
                        .map(|(fid, label)| {
                            let on = self.filters.contains(fid);
                            let fid = *fid;
                            Button::new(SharedString::from(format!("qf-{fid}")))
                                .label(label.clone())
                                .size(ButtonSize::Sm)
                                .kind(if on { ButtonKind::Base } else { ButtonKind::Outlined(None) })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if let Some(pos) = this.filters.iter().position(|f| *f == fid) {
                                        this.filters.remove(pos);
                                    } else {
                                        this.filters.push(fid);
                                    }
                                    cx.notify();
                                }))
                                .into_any_element()
                        })
                        .collect();
                    search_row = search_row.child(div().flex().flex_wrap().gap(px(8.)).pt(px(16.)).children(chips));
                }
                toolbar = toolbar.child(search_row);
            }
            content = content.child(toolbar);
        }

        if !active.is_empty() {
            let items: Vec<AnyElement> = shown.iter().map(|w| self.item(w, running, cx)).collect();
            content = content.child(div().flex().flex_col().gap(px(8.)).w_full().children(items));
        } else if self.tab == Tab::Servers {
            content = content.child(super::empty_state(
                "server",
                &fl!("app-instance-worlds-no-servers-heading"),
                &fl!("app-instance-worlds-no-servers-description"),
                vec![
                    Button::new("empty-add-server")
                        .label(fl!("instance-add-server-add-server"))
                        .icon("plus")
                        .kind(ButtonKind::Outlined(None))
                        .size(ButtonSize::Lg)
                        .on_click(cx.listener(|this, _, _, cx| this.open_server_form(None, cx)))
                        .into_any_element(),
                    Button::new("empty-browse-servers")
                        .label(fl!("app-instance-worlds-browse-servers"))
                        .icon("compass")
                        .kind(ButtonKind::Colored(ButtonColor::Brand))
                        .size(ButtonSize::Lg)
                        .on_click(cx.listener(|this, _, _, cx| this.browse_servers(cx)))
                        .into_any_element(),
                ],
                cx,
            ));
        } else {
            content = content.child(super::empty_state(
                "world",
                &fl!("app-instance-worlds-no-worlds-heading"),
                &fl!("app-instance-worlds-no-worlds-description"),
                Vec::new(),
                cx,
            ));
        }
        content.into_any_element()
    }
}

/// `AddServerModal.vue` / `EditServerModal.vue` with `ServerForm.vue`.
struct ServerForm {
    editing: Option<(usize, String)>,
    name: Entity<TextInput>,
    address: Entity<TextInput>,
    pack: ServerPackStatus,
    hide_from_home: bool,
    tab: gpui::WeakEntity<WorldsTab>,
}

impl ServerForm {
    fn new(editing: Option<World>, tab: gpui::WeakEntity<WorldsTab>, cx: &mut Context<Self>) -> Self {
        let name = cx.new(|cx| TextInput::new(fl!("instance-server-modal-placeholder-name"), cx));
        let address = cx.new(|cx| TextInput::new("example.modrinth.gg", cx));
        let mut pack = ServerPackStatus::Prompt;
        let mut hide_from_home = false;
        let mut edit = None;
        if let Some(world) = editing {
            if let WorldDetails::Server { index, address: addr, pack_status, .. } = &world.details {
                name.update(cx, |i, cx| i.set_text(world.name.clone(), cx));
                address.update(cx, |i, cx| i.set_text(addr.clone(), cx));
                pack = *pack_status;
                edit = Some((*index, addr.clone()));
                hide_from_home = matches!(world.display_status, theseus::worlds::DisplayStatus::Hidden);
            }
        }
        for input in [&name, &address] {
            cx.subscribe(input, |_, _, _: &InputEvent, cx| cx.notify()).detach();
        }
        Self { editing: edit, name, address, pack, hide_from_home, tab }
    }

    fn submit(&mut self, play: bool, cx: &mut Context<Self>) {
        let name = self.name.read(cx).text().trim().to_string();
        let name = if name.is_empty() { fl!("instance-server-modal-placeholder-name").to_string() } else { name };
        let address = self.address.read(cx).text().trim().to_string();
        if address.is_empty() {
            return;
        }
        let pack = self.pack;
        let editing = self.editing.clone();
        let hide = self.hide_from_home;
        close_modal(cx);
        let _ = self.tab.update(cx, |tab, cx| {
            let id = tab.id.clone();
            let addr = address.clone();
            tab.after(
                if editing.is_some() { fl!("monolith-instance-worlds-couldnt-edit-the-server") } else { fl!("monolith-instance-worlds-couldnt-add-the-server") },
                async move {
                    match editing {
                        Some((index, _)) => {
                            theseus::worlds::edit_server_in_instance(&id, index, name, addr.clone(), pack).await?
                        }
                        None => {
                            theseus::worlds::add_server_to_instance(&id, name, addr.clone(), pack, None, None).await?;
                        }
                    }
                    let status = if hide { theseus::worlds::DisplayStatus::Hidden } else { theseus::worlds::DisplayStatus::Normal };
                    theseus::worlds::set_world_display_status(&id, theseus::worlds::WorldType::Server, &addr, status).await
                },
                cx,
            );
            if play {
                let quick = theseus::instance::QuickPlayType::Server(
                    theseus::server_address::ServerAddress::Unresolved(address.clone()),
                );
                tab.launch(format!("server:new:{address}"), quick, cx);
            }
        });
    }
}

impl Render for ServerForm {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let label = |text: String| {
            div().text_lg_tw().font_weight(FontWeight::SEMIBOLD).text_color(t.contrast).child(text)
        };
        let packs = [ServerPackStatus::Enabled, ServerPackStatus::Disabled, ServerPackStatus::Prompt];
        let selected = packs.iter().position(|p| std::mem::discriminant(p) == std::mem::discriminant(&self.pack));
        let can_submit = !self.address.read(cx).text().trim().is_empty();
        let editing = self.editing.is_some();
        ModalFrame::new(if editing { fl!("instance-edit-server-title") } else { fl!("instance-add-server-title") })
            .width(px(500.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(24.))
                    .child(div().flex().flex_col().gap(px(8.)).child(label(fl!("instance-edit-world-name"))).child(InputFrame::new(&self.name)))
                    .child(div().flex().flex_col().gap(px(8.)).child(label(fl!("instance-server-modal-address"))).child(InputFrame::new(&self.address)))
                    .child(
                        div().flex().flex_col().gap(px(8.)).child(label(fl!("instance-server-modal-resource-pack"))).child(
                            Dropdown::new(
                                "server-pack",
                                vec![fl!("instance-add-server-resource-pack-enabled").into(), fl!("instance-add-server-resource-pack-disabled").into(), fl!("instance-add-server-resource-pack-prompt").into()],
                                selected,
                            )
                            .width(px(452.))
                            .on_select({
                                let weak = cx.weak_entity();
                                move |i, _, cx| {
                                    let _ = weak.update(cx, |this, cx| {
                                        this.pack = packs[i];
                                        cx.notify();
                                    });
                                }
                            }),
                        ),
                    )
                    .child(
                        Checkbox::new("hide-from-home", self.hide_from_home)
                            .label(fl!("instance-edit-world-hide-from-home"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.hide_from_home = !this.hide_from_home;
                                cx.notify();
                            })),
                    ),
            )
            .actions(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .p(px(8.))
                    .child(Button::new("server-cancel").label(fl!("app-instance-add-server-cancel")).icon("x").on_click(|_, _, cx| close_modal(cx)))
                    .when(!editing, |el| {
                        el.child(
                            Button::new("server-add-play")
                                .label(fl!("instance-add-server-add-and-play"))
                                .icon("play")
                                .disabled(!can_submit)
                                .on_click(cx.listener(|this, _, _, cx| this.submit(true, cx))),
                        )
                    })
                    .child(
                        Button::new("server-submit")
                            .label(if editing { fl!("sharing-invite-players-modal-save-button") } else { fl!("instance-add-server-add-server") })
                            .icon(if editing { "save" } else { "plus" })
                            .kind(ButtonKind::Colored(ButtonColor::Brand))
                            .disabled(!can_submit)
                            .on_click(cx.listener(|this, _, _, cx| this.submit(false, cx))),
                    ),
            )
    }
}

/// `EditWorldModal.vue`: rename, reset icon, hide from Home.
struct WorldForm {
    world: World,
    name: Entity<TextInput>,
    hide_from_home: bool,
    tab: gpui::WeakEntity<WorldsTab>,
}

impl WorldForm {
    fn new(world: World, tab: gpui::WeakEntity<WorldsTab>, cx: &mut Context<Self>) -> Self {
        let name = cx.new(|cx| TextInput::new(fl!("instance-edit-world-placeholder-name"), cx));
        name.update(cx, |i, cx| i.set_text(world.name.clone(), cx));
        let hide_from_home = matches!(world.display_status, theseus::worlds::DisplayStatus::Hidden);
        Self { world, name, hide_from_home, tab }
    }

    fn path(&self) -> String {
        match &self.world.details {
            WorldDetails::Singleplayer { path, .. } => path.clone(),
            WorldDetails::Server { address, .. } => address.clone(),
        }
    }
}

impl Render for WorldForm {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let icon = world_icon(&self.world);
        ModalFrame::new(fl!("instance-edit-world-title"))
            .width(px(500.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(24.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(16.))
                            .child(Avatar::new(icon, px(64.)).radius(px(14.)))
                            .child(Button::new("world-reset-icon").label(fl!("instance-edit-world-reset-icon")).icon("rotate-counter-clockwise").on_click(
                                cx.listener(|this, _, _, cx| {
                                    let path = this.path();
                                    let _ = this.tab.update(cx, |tab, cx| {
                                        let id = tab.id.clone();
                                        tab.after(fl!("monolith-instance-worlds-couldnt-reset-the-icon"), async move {
                                            let dir = theseus::instance::get_full_path(&id).await?;
                                            theseus::worlds::reset_world_icon(&dir, &path).await
                                        }, cx);
                                    });
                                    this.world.icon = None;
                                    cx.notify();
                                }),
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .child(div().text_lg_tw().font_weight(FontWeight::SEMIBOLD).text_color(t.contrast).child(fl!("instance-edit-world-name")))
                            .child(InputFrame::new(&self.name)),
                    )
                    .child(
                        Checkbox::new("world-hide", self.hide_from_home).label(fl!("instance-edit-world-hide-from-home")).on_click(cx.listener(
                            |this, _, _, cx| {
                                this.hide_from_home = !this.hide_from_home;
                                cx.notify();
                            },
                        )),
                    ),
            )
            .actions(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .p(px(8.))
                    .child(Button::new("world-cancel").label(fl!("app-instance-add-server-cancel")).icon("x").on_click(|_, _, cx| close_modal(cx)))
                    .child(
                        Button::new("world-save")
                            .label(fl!("sharing-invite-players-modal-save-button"))
                            .icon("save")
                            .kind(ButtonKind::Colored(ButtonColor::Brand))
                            .on_click(cx.listener(|this, _, _, cx| {
                                let name = this.name.read(cx).text().trim().to_string();
                                let path = this.path();
                                let hide = this.hide_from_home;
                                close_modal(cx);
                                let _ = this.tab.update(cx, |tab, cx| {
                                    let id = tab.id.clone();
                                    tab.after(fl!("monolith-instance-worlds-couldnt-save-the-world"), async move {
                                        let dir = theseus::instance::get_full_path(&id).await?;
                                        if !name.is_empty() {
                                            theseus::worlds::rename_world(&dir, &path, &name).await?;
                                        }
                                        let status = if hide {
                                            theseus::worlds::DisplayStatus::Hidden
                                        } else {
                                            theseus::worlds::DisplayStatus::Normal
                                        };
                                        theseus::worlds::set_world_display_status(&id, theseus::worlds::WorldType::Singleplayer, &path, status).await
                                    }, cx);
                                });
                            })),
                    ),
            )
    }
}
