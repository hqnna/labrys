//! `servers-modal.vue`: the synced server list with search, status filters and pings, and the
//! "Edit server" modal for one entry.

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui::{
    Anchor, AnyElement, App, AppContext as _, Bounds, ClipboardItem, Context, Entity, FontWeight, InteractiveElement,
    IntoElement, ParentElement, Pixels, Render, StatefulInteractiveElement, Styled, WeakEntity, Window,
    canvas, div, prelude::FluentBuilder as _, px, relative,
};
use theseus::instance::SyncedServer;
use theseus::worlds::{ProtocolVersion, ServerStatus};

use super::SyncingSettings;
use crate::theme::ActiveTheme as _;
use crate::ui::{
    Avatar, AvatarSource, Button, ButtonColor, ButtonKind, InputEvent, InputFrame, MenuItem, ModalFrame, TextInput,
    close_modal, icon_sized, open_menu, open_modal, spinner,
};

/// `LEGACY_PROTOCOL`: the fallback ping for servers that don't answer a modern one.
const LEGACY_PROTOCOL: ProtocolVersion = ProtocolVersion::legacy(74);
/// The columns are 45% / 25% / 22% / 6rem of the 928px table, which overflows it, so the browser
/// shrinks every column by the same factor.
const COLUMN_SCALE: f32 = 928. / (0.92 * 928. + 96.);

/// `show`: reloads the list first and opens the modal only if that worked.
pub fn open(parent: WeakEntity<SyncingSettings>, cx: &mut App) {
    let task = crate::backend::run(theseus::instance::list_synced_servers());
    cx.spawn(async move |cx| {
        let result = task.await;
        cx.update(|cx| match result {
            Ok(servers) => {
                let modal = cx.new(|cx| ServersModal::new(servers, parent, cx));
                open_modal(modal, cx);
            }
            Err(error) => crate::ui::notify_error(cx, &error),
        })
    })
    .detach();
}

/// `getWorldDisplayName`: the name without `§` codes, or the address when it's blank.
fn display_name(server: &SyncedServer) -> String {
    let mut clean = String::new();
    let mut chars = server.name.chars();
    while let Some(c) = chars.next() {
        if c == '§' {
            chars.next();
        } else {
            clean.push(c);
        }
    }
    let clean = clean.trim();
    if clean.is_empty() { server.address.clone() } else { clean.to_string() }
}

#[derive(Default)]
struct ServerData {
    refreshing: bool,
    status: Option<ServerStatus>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Filter {
    Online,
    Offline,
}

pub struct ServersModal {
    parent: WeakEntity<SyncingSettings>,
    servers: Vec<SyncedServer>,
    data: HashMap<String, ServerData>,
    search: Entity<TextInput>,
    filters: Vec<Filter>,
    /// Pings started by `refresh_all` that haven't answered yet.
    all_pending: usize,
    removing: bool,
}

impl ServersModal {
    fn new(servers: Vec<SyncedServer>, parent: WeakEntity<SyncingSettings>, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| TextInput::new("", cx));
        cx.subscribe(&search, |_, _, _: &InputEvent, cx| cx.notify()).detach();
        let mut this = Self {
            parent,
            servers,
            data: HashMap::new(),
            search,
            filters: Vec::new(),
            all_pending: 0,
            removing: false,
        };
        this.refresh_all(cx);
        this
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let task = crate::backend::run(theseus::instance::list_synced_servers());
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                match result {
                    Ok(servers) => this.servers = servers,
                    Err(error) => crate::ui::notify_error(cx, &error),
                }
                let _ = this.parent.update(cx, |parent, cx| parent.load(cx));
                cx.notify();
            })
        })
        .detach();
    }

    /// `refreshServerData`: a modern ping, then the legacy one if that fails.
    fn refresh(&mut self, address: String, cx: &mut Context<Self>) {
        self.ping(address, false, cx);
    }

    fn ping(&mut self, address: String, part_of_all: bool, cx: &mut Context<Self>) {
        self.data.entry(address.clone()).or_default().refreshing = true;
        cx.notify();
        let task = crate::backend::run(async move {
            match theseus::worlds::get_server_status(&address, None).await {
                Ok(status) => Ok((address, Some(status))),
                Err(_) => {
                    let status = theseus::worlds::get_server_status(&address, Some(LEGACY_PROTOCOL)).await.ok();
                    Ok((address, status))
                }
            }
        });
        cx.spawn(async move |this, cx| {
            let Ok((address, status)) = task.await else { return };
            let _ = this.update(cx, |this, cx| {
                let data = this.data.entry(address).or_default();
                data.refreshing = false;
                data.status = status;
                if part_of_all {
                    this.all_pending = this.all_pending.saturating_sub(1);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `refreshAllSyncedServers`.
    fn refresh_all(&mut self, cx: &mut Context<Self>) {
        if self.all_pending > 0 || self.servers.is_empty() {
            return;
        }
        let mut addresses: Vec<String> = Vec::new();
        for server in &self.servers {
            if !addresses.contains(&server.address) {
                addresses.push(server.address.clone());
            }
        }
        self.all_pending = addresses.len();
        for address in addresses {
            self.ping(address, true, cx);
        }
    }

    fn remove(&mut self, id: String, cx: &mut Context<Self>) {
        if self.removing {
            return;
        }
        self.removing = true;
        let task = crate::backend::run(async move { theseus::instance::remove_synced_server(&id).await.map(|_| id) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                this.removing = false;
                match result {
                    Ok(id) => {
                        this.servers.retain(|s| s.id != id);
                        let _ = this.parent.update(cx, |parent, cx| parent.load(cx));
                    }
                    Err(error) => crate::ui::notify_error(cx, &error),
                }
                cx.notify();
            })
        })
        .detach();
    }

    fn edit(&mut self, server: SyncedServer, cx: &mut Context<Self>) {
        let list = cx.weak_entity();
        let modal = cx.new(|cx| EditServerModal::new(server, list, cx));
        open_modal(modal, cx);
    }

    /// `syncedServerMenuOptions`.
    fn menu(&self, server: &SyncedServer, cx: &mut Context<Self>) -> Vec<MenuItem> {
        let weak = cx.weak_entity();
        let (refresh, edit, remove) = (weak.clone(), weak.clone(), weak);
        let address = server.address.clone();
        let copy = server.address.clone();
        let edited = server.clone();
        let id = server.id.clone();
        vec![
            MenuItem::new(fl!("button-refresh"), move |_, cx| {
                let address = address.clone();
                let _ = refresh.update(cx, |this, cx| this.refresh(address, cx));
            })
            .icon("refresh-cw"),
            MenuItem::new(fl!("app-settings-synced-options-multiplayer-servers-copy-address"), move |_, cx| cx.write_to_clipboard(ClipboardItem::new_string(copy.clone())))
                .icon("clipboard-copy"),
            MenuItem::new(fl!("button-edit"), move |_, cx| {
                let server = edited.clone();
                let _ = edit.update(cx, |this, cx| this.edit(server, cx));
            })
            .icon("edit"),
            MenuItem::Divider,
            MenuItem::new(fl!("button-remove"), move |_, cx| {
                let id = id.clone();
                let _ = remove.update(cx, |this, cx| this.remove(id, cx));
            })
            .icon("trash")
            .tone(|t| t.red)
            .disabled(self.removing),
        ]
    }

    fn row(&self, index: usize, server: &SyncedServer, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme().clone();
        let data = self.data.get(&server.address);
        let refreshing = data.is_some_and(|d| d.refreshing);
        let status = data.and_then(|d| d.status.as_ref());
        let name = display_name(server);
        let favicon = status
            .and_then(|s| s.favicon.as_ref())
            .map(|u| AvatarSource::Url(u.to_string().into()))
            .unwrap_or(AvatarSource::None);
        let status_el = div()
            .flex()
            .items_center()
            .gap(px(6.))
            .font_weight(FontWeight::MEDIUM)
            .child(if refreshing {
                spinner(("synced-server-refreshing", index), px(16.), t.secondary).into_any_element()
            } else if status.is_some() {
                icon_sized("signal", px(16.), t.green).into_any_element()
            } else {
                // The svg's red cross can't be painted by a single-colour icon, so it's layered on top.
                div()
                    .relative()
                    .size(px(16.))
                    .flex_none()
                    .child(icon_sized("no-signal", px(16.), t.secondary))
                    .child(icon_sized("no-signal-cross", px(16.), t.red).absolute().top_0().left_0())
                    .into_any_element()
            })
            .child(if refreshing {
                fl!("monolith-settings-syncing-servers-loading")
            } else if let Some(status) = status {
                fl!("app-settings-synced-options-multiplayer-servers-players-online", count = status.players.as_ref().map_or(0, |p| p.online))
            } else {
                fl!("app-settings-synced-options-multiplayer-servers-filter-offline").to_string()
            });
        let version = status.and_then(|s| s.version.as_ref()).map(|v| v.name.clone()).filter(|v| !v.is_empty());
        let bounds: Rc<Cell<Bounds<Pixels>>> = Default::default();
        let at = bounds.clone();
        let menu_server = server.clone();
        div()
            .flex()
            .items_center()
            .h(px(64.))
            .bg(if index % 2 == 0 { t.surface_2 } else { t.surface_1_5 })
            .border_t_1()
            .border_color(t.surface_4)
            .text_color(t.secondary)
            .child(
                div().w(relative(0.45 * COLUMN_SCALE)).min_w_0().pl(px(16.)).pr(px(8.)).child(
                    div()
                        .flex()
                        .min_w_0()
                        .items_center()
                        .gap(px(12.))
                        .child(Avatar::new(favicon, px(32.)).radius(px(8.)).tint_by(server.address.clone()))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .min_w_0()
                                .child(div().truncate().font_weight(FontWeight::SEMIBOLD).text_color(t.contrast).child(name))
                                .child(div().truncate().text_size(px(14.)).line_height(px(20.)).child(server.address.clone())),
                        ),
                ),
            )
            .child(div().w(relative(0.25 * COLUMN_SCALE)).min_w_0().pr(px(8.)).child(status_el))
            .child(div().flex_1().min_w_0().pr(px(8.)).child(div().truncate().child(version.unwrap_or_else(|| "—".into()))))
            .child(
                div().flex().flex_none().w(px(96. * COLUMN_SCALE)).pr(px(16.)).justify_end().child(
                    div()
                        .relative()
                        .child(
                            Button::icon_button(("synced-server-more", index), "more-vertical", fl!("app-settings-synced-options-multiplayer-servers-more-options"))
                                .kind(ButtonKind::Quiet(None))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let items = this.menu(&menu_server, cx);
                                    let b = at.get();
                                    open_menu(gpui::point(b.right(), b.bottom() + px(8.)), Anchor::TopRight, items, cx);
                                })),
                        )
                        .child({
                            let cell = bounds.clone();
                            canvas(move |b, _, _| cell.set(b), |_, _, _, _| {}).absolute().top_0().left_0().size_full()
                        }),
                ),
            )
            .into_any_element()
    }

    fn pill(&self, id: &'static str, label: String, active: bool, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let t = cx.theme().clone();
        div()
            .id(id)
            .px(px(12.))
            .py(px(6.))
            .rounded(px(12.))
            .border_1()
            .text_size(px(14.))
            .line_height(px(20.))
            .font_weight(FontWeight::MEDIUM)
            .cursor_pointer()
            .map(|el| {
                if active {
                    el.border_color(t.brand).bg(t.brand_highlight).text_color(t.brand)
                } else {
                    el.border_color(t.surface_5).text_color(t.base).hover(|s| s.bg(t.surface_3))
                }
            })
            .child(label)
    }
}

impl Render for ServersModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let count = self.servers.len();
        let placeholder = fl!("app-settings-synced-options-multiplayer-servers-search", count = count);
        self.search.update(cx, |input, _| input.set_placeholder(placeholder));
        let query = self.search.read(cx).text().trim().to_lowercase();
        let rows: Vec<(usize, SyncedServer)> = self
            .servers
            .iter()
            .filter(|server| {
                let online = self.data.get(&server.address).is_some_and(|d| d.status.is_some());
                self.filters.is_empty()
                    || self.filters.contains(if online { &Filter::Online } else { &Filter::Offline })
            })
            .filter(|server| {
                query.is_empty()
                    || server.name.to_lowercase().contains(&query)
                    || display_name(server).to_lowercase().contains(&query)
                    || server.address.to_lowercase().contains(&query)
            })
            .cloned()
            .enumerate()
            .collect();

        let filter_pill = |this: &Self, filter: Filter, id: &'static str, label: String, cx: &mut Context<Self>| {
            this.pill(id, label, this.filters.contains(&filter), cx).on_click(cx.listener(move |this, _, _, cx| {
                if let Some(i) = this.filters.iter().position(|f| *f == filter) {
                    this.filters.remove(i);
                } else {
                    this.filters.push(filter);
                }
                cx.notify();
            }))
        };
        let all = self.pill("synced-servers-all", fl!("app-settings-game-options-choice-all"), self.filters.is_empty(), cx).on_click(cx.listener(|this, _, _, cx| {
            this.filters.clear();
            cx.notify();
        }));
        let online = filter_pill(self, Filter::Online, "synced-servers-online", fl!("app-settings-synced-options-multiplayer-servers-filter-online"), cx);
        let offline = filter_pill(self, Filter::Offline, "synced-servers-offline", fl!("app-settings-synced-options-multiplayer-servers-filter-offline"), cx);
        let refreshing = self.all_pending > 0;
        let toolbar = div()
            .flex()
            .flex_none()
            .flex_col()
            .gap(px(16.))
            .px(px(24.))
            .py(px(16.))
            .border_b_1()
            .border_color(t.surface_4)
            .child(InputFrame::new(&self.search).icon("search").medium())
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(icon_sized("filter", px(20.), t.secondary))
                            .child(div().flex().flex_wrap().items_center().gap(px(6.)).child(all).child(online).child(offline)),
                    )
                    .child(
                        Button::new("synced-servers-refresh")
                            .label(fl!("button-refresh"))
                            .custom(if refreshing {
                                spinner("synced-servers-refreshing", px(20.), t.base).into_any_element()
                            } else {
                                icon_sized("refresh-cw", px(20.), t.base).into_any_element()
                            })
                            .kind(ButtonKind::Quiet(None))
                            .disabled(refreshing || count == 0)
                            .on_click(cx.listener(|this, _, _, cx| this.refresh_all(cx))),
                    ),
            );

        let centered = |text: String| {
            div().flex().flex_1().items_center().justify_center().p(px(32.)).text_center().text_color(t.secondary).child(text)
        };
        let body: AnyElement = if count == 0 {
            centered(fl!("app-settings-synced-options-multiplayer-servers-empty")).into_any_element()
        } else if rows.is_empty() {
            centered(fl!("app-settings-synced-options-multiplayer-servers-no-results")).into_any_element()
        } else {
            let header_cell = |label: String| div().font_weight(FontWeight::SEMIBOLD).truncate().child(label);
            let header = div()
                .flex()
                .flex_none()
                .items_center()
                .h(px(48.))
                .bg(t.surface_3)
                .text_color(t.secondary)
                .child(div().w(relative(0.45 * COLUMN_SCALE)).pl(px(16.)).pr(px(8.)).child(header_cell(fl!("app-library-filter-instance-type-server"))))
                .child(div().w(relative(0.25 * COLUMN_SCALE)).pr(px(8.)).child(header_cell(fl!("app-settings-synced-options-multiplayer-servers-status"))))
                .child(div().flex_1().pr(px(8.)).child(header_cell(fl!("app-java-detection-columns-version"))))
                .child(div().flex().flex_none().w(px(96. * COLUMN_SCALE)).pr(px(16.)).justify_end().child(header_cell(fl!("app-java-detection-columns-actions"))));
            let rows: Vec<AnyElement> = rows.iter().map(|(i, server)| self.row(*i, server, cx)).collect();
            crate::ui::with_scrollbar(
                div().id("synced-servers-table").flex_1().min_h_0().overflow_y_scroll().child(header).children(rows),
                "synced-servers-table-scrollbar",
                None,
                crate::ui::ScrollbarStyle::Native,
                window,
                cx,
            )
            .into_any_element()
        };
        let max_h = px(600.).min(window.viewport_size().height - px(272.));
        ModalFrame::new(fl!("app-settings-synced-options-multiplayer-servers-editor-title"))
            .width(px(928.))
            .flush()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .w_full()
                    .max_h(max_h)
                    .child(toolbar)
                    .child(div().flex().flex_col().flex_1().min_h_0().overflow_hidden().child(body))
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .items_center()
                            .px(px(24.))
                            .py(px(16.))
                            .border_t_1()
                            .border_color(t.surface_4)
                            .child(
                                div()
                                    .font_weight(FontWeight::MEDIUM)
                                    .line_height(px(19.))
                                    .text_color(t.base)
                                    .child(format!("{} {}", crate::i18n::format_number(count as f64), crate::i18n::project_type_sentence("server", count as f64))),
                            ),
                    ),
            )
    }
}

/// The "Edit server" modal (`editServerModal`).
pub struct EditServerModal {
    server: SyncedServer,
    list: WeakEntity<ServersModal>,
    name: Entity<TextInput>,
    address: Entity<TextInput>,
    saving: bool,
}

impl EditServerModal {
    fn new(server: SyncedServer, list: WeakEntity<ServersModal>, cx: &mut Context<Self>) -> Self {
        let name = cx.new(|cx| {
            let mut input = TextInput::new("", cx);
            input.set_text(server.name.clone(), cx);
            input
        });
        let address = cx.new(|cx| {
            let mut input = TextInput::new("", cx);
            input.set_text(server.address.clone(), cx);
            input
        });
        cx.subscribe(&address, |_, _, _: &InputEvent, cx| cx.notify()).detach();
        Self { server, list, name, address, saving: false }
    }

    /// `saveSyncedServer`.
    fn save(&mut self, cx: &mut Context<Self>) {
        let address = self.address.read(cx).text().to_string();
        if self.saving || address.is_empty() {
            return;
        }
        let server = SyncedServer { name: self.name.read(cx).text().to_string(), address, ..self.server.clone() };
        self.saving = true;
        cx.notify();
        let saved = server.clone();
        let task = crate::backend::run(async move { theseus::instance::update_synced_server(server).await });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                this.saving = false;
                match result {
                    Ok(()) => {
                        let _ = this.list.update(cx, |list, cx| {
                            if let Some(current) = list.servers.iter_mut().find(|s| s.id == saved.id) {
                                *current = saved.clone();
                            }
                            list.refresh(saved.address.clone(), cx);
                            list.reload(cx);
                        });
                        close_modal(cx);
                    }
                    Err(error) => crate::ui::notify_error(cx, &error),
                }
                cx.notify();
            })
        })
        .detach();
    }
}

impl Render for EditServerModal {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let saving = self.saving;
        let field = |label: String, input: &Entity<TextInput>| {
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(t.contrast)
                .child(div().line_height(px(19.)).child(label))
                .child(div().font_weight(FontWeight::NORMAL).child(InputFrame::new(input).clearable(false)))
        };
        let empty_address = self.address.read(cx).text().is_empty();
        let actions = div()
            .flex()
            .justify_end()
            .gap(px(8.))
            .child(
                Button::new("edit-server-cancel")
                    .label(fl!("app-java-detection-cancel"))
                    .icon("x")
                    .kind(ButtonKind::Outlined(None))
                    .on_click(|_, _, cx| close_modal(cx)),
            )
            .child(
                Button::new("edit-server-save")
                    .label(fl!("button-save-changes"))
                    .custom(if saving {
                        spinner("edit-server-saving", px(20.), t.accent_contrast).into_any_element()
                    } else {
                        icon_sized("save", px(20.), t.accent_contrast).into_any_element()
                    })
                    .kind(ButtonKind::Colored(ButtonColor::Brand))
                    .disabled(empty_address || saving)
                    .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
            );
        ModalFrame::new(fl!("instance-edit-server-title"))
            .width(px(500.))
            .closable(!saving)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .child(field(fl!("app-settings-synced-options-multiplayer-servers-name"), &self.name))
                    .child(field(fl!("app-settings-synced-options-multiplayer-servers-address"), &self.address)),
            )
            .actions(actions)
    }
}
