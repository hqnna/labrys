//! The Skins page (`pages/Skins.vue`, `components/ui/skin/*`): a 3D preview of the selected skin,
//! the saved and default skin grids, the add/edit modal, equip, delete, and the demo state shown
//! without a Minecraft account.

mod edit;
mod preview;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, ExternalPaths, FontWeight, InteractiveElement, IntoElement,
    ObjectFit, ParentElement, PathPromptOptions, Render, SharedString, StatefulInteractiveElement, Styled,
    StyledImage as _, Window, div, img, linear_color_stop, linear_gradient, prelude::FluentBuilder as _, px,
};
use theseus::minecraft_skins::{self as skins, Cape, MinecraftSkinVariant, Skin, SkinSource};
use uuid::Uuid;

use super::Crumb;
use crate::store::Store;
use crate::theme::ActiveTheme as _;
use crate::ui::{
    Button, ButtonColor, ButtonKind, ButtonSize, InputAppearance, InputEvent, InputFrame, TextInput, TextSize as _,
    TooltipExt as _, icon_sized, open_modal,
};

pub use preview::{Framing, SkinPreview};

/// The bundled Minecraft font family, used for the nametag.
pub(crate) const MINECRAFT_FONT: &str = "Minecraft";

const PENDING_REFRESH_DELAY: Duration = Duration::from_millis(11_000);
const DEFAULT_SECTION: &str = "Default skins";
/// Shown only to donors of a Pride fundraiser, a campaign Labrys omits.
const PRIDE_SECTION: &str = "Modrinth Pride";
/// `helpers/skins.ts` `DEFAULT_MODELS`: the variant each default character is listed with.
const DEFAULT_MODELS: &[(&str, MinecraftSkinVariant)] = &[
    ("Steve", MinecraftSkinVariant::Classic),
    ("Alex", MinecraftSkinVariant::Slim),
    ("Zuri", MinecraftSkinVariant::Classic),
    ("Sunny", MinecraftSkinVariant::Classic),
    ("Noor", MinecraftSkinVariant::Slim),
    ("Makena", MinecraftSkinVariant::Slim),
    ("Kai", MinecraftSkinVariant::Classic),
    ("Efe", MinecraftSkinVariant::Slim),
    ("Ari", MinecraftSkinVariant::Classic),
];

pub(super) fn skins_match(a: Option<&Skin>, b: Option<&Skin>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => {
            std::mem::discriminant(&a.source) == std::mem::discriminant(&b.source)
                && a.texture_key == b.texture_key
                && a.variant == b.variant
                && a.cape_id == b.cape_id
        }
        _ => false,
    }
}

fn skin_key(skin: &Skin) -> String {
    format!("{}+{:?}+{:?}+{:?}", skin.texture_key, skin.variant, skin.cape_id, std::mem::discriminant(&skin.source))
}

fn is_rate_limited(error: &anyhow::Error) -> bool {
    let message = format!("{error:#}");
    message.contains("429 Too Many Requests") || message.contains("client error (429")
}

struct Section {
    key: String,
    title: String,
    saved: bool,
    skins: Vec<Skin>,
}

/// The value carried while a saved skin is dragged: its `skin_key`.
struct DraggedSkin(String);

/// A saved-skin reorder in progress (`vuedraggable` over `draggableSavedSkins`).
struct SkinDrag {
    key: String,
    /// The saved skins in their live order, the dragged one moved to where it is hovering.
    order: Vec<Skin>,
}

/// `canDragSavedSkin`.
fn can_drag(skin: &Skin) -> bool {
    matches!(skin.source, SkinSource::Custom | SkinSource::CustomExternal)
}

/// The `fallback-class` clone that follows the pointer: the card at `opacity: 0.9`.
struct SkinDragPreview {
    render: Option<PathBuf>,
    width: gpui::Pixels,
}

impl Render for SkinDragPreview {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme();
        let height = self.width * 40. / 31.;
        let shade = gpui::hsla(225. / 360., 0.1, 0.16, 0.2);
        div()
            .relative()
            .w(self.width)
            .h(height)
            .opacity(0.9)
            .rounded(px(20.))
            .overflow_hidden()
            .border_1()
            .border_color(t.surface_5)
            .bg(t.surface_4)
            .cursor_grabbing()
            .when_some(self.render.clone(), |el, path| {
                el.child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_end()
                        .justify_center()
                        .child(img(path).w_full().h(height * 0.95).mb(px(1.5)).object_fit(ObjectFit::Contain)),
                )
            })
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded(px(19.))
                    .bg(linear_gradient(180., linear_color_stop(gpui::transparent_black(), 0.), linear_color_stop(shade, 1.))),
            )
    }
}

pub struct SkinsPage {
    store: Entity<Store>,
    search: Entity<TextInput>,
    preview: Entity<SkinPreview>,
    skins: Vec<Skin>,
    capes: Vec<Cape>,
    selected: Option<Skin>,
    original: Option<Skin>,
    /// The selected Minecraft profile the skins were loaded for.
    user: Option<Uuid>,
    loaded_once: bool,
    applying: bool,
    collapsed: HashSet<String>,
    hovered: Option<String>,
    renders: HashMap<String, PathBuf>,
    rendering: HashSet<String>,
    refresh_generation: u64,
    drag: Option<SkinDrag>,
}

impl SkinsPage {
    pub fn new(store: Entity<Store>, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| TextInput::new(fl!("app-skins-search-placeholder"), cx));
        cx.subscribe(&search, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Changed) {
                cx.notify();
            }
        })
        .detach();
        let preview = cx.new(|cx| {
            let mut preview = SkinPreview::new(Framing::Page, cx);
            preview.has_subtitle = true;
            preview
        });
        cx.observe(&store, |this, store, cx| {
            let user = store.read(cx).active_account().map(|a| a.offline_profile.id);
            if user != this.user {
                this.user = user;
                this.reload(cx);
            }
            this.sync_preview(cx);
            cx.notify();
        })
        .detach();
        let user = store.read(cx).active_account().map(|a| a.offline_profile.id);
        let mut this = Self {
            store,
            search,
            preview,
            skins: Vec::new(),
            capes: Vec::new(),
            selected: None,
            original: None,
            user,
            loaded_once: false,
            applying: false,
            collapsed: HashSet::new(),
            hovered: None,
            renders: HashMap::new(),
            rendering: HashSet::new(),
            refresh_generation: 0,
            drag: None,
        };
        this.reload(cx);
        this
    }

    pub fn breadcrumbs(&self, _cx: &gpui::App) -> Vec<Crumb> {
        vec![Crumb::new(fl!("app-skins-title")).icon("shirt")]
    }

    fn signed_in(&self) -> bool {
        self.user.is_some()
    }

    pub(super) fn reload(&mut self, cx: &mut Context<Self>) {
        let task = crate::backend::run(async {
            let (skins, capes) = futures::join!(skins::get_available_skins(), skins::get_available_capes());
            Ok((skins?, capes.unwrap_or_default()))
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                match result {
                    Ok((skins, capes)) => {
                        this.skins = skins;
                        this.capes = capes;
                        this.selected = this.skins.iter().find(|s| s.is_equipped).cloned();
                        this.original = this.selected.clone();
                    }
                    Err(error) => tracing::warn!("Could not load skins: {error:#}"),
                }
                this.loaded_once = true;
                this.sync_preview(cx);
                cx.notify();
            })
        })
        .detach();
    }

    fn cape_url(&self, skin: &Skin) -> Option<url::Url> {
        let id = skin.cape_id?;
        self.capes.iter().find(|c| c.id == id).map(|c| (*c.texture).clone())
    }

    fn pending(&self) -> bool {
        !skins_match(self.selected.as_ref(), self.original.as_ref())
    }

    fn sync_preview(&mut self, cx: &mut Context<Self>) {
        let nametag = if self.store.read(cx).settings.as_ref().is_some_and(|s| s.hide_nametag_skins_page) {
            None
        } else {
            self.store.read(cx).active_account().map(|a| SharedString::from(a.offline_profile.name.clone()))
        };
        let pending = self.pending();
        let selected = self.selected.clone();
        let cape = selected.as_ref().and_then(|s| self.cape_url(s));
        self.preview.update(cx, |preview, cx| {
            preview.nametag = nametag;
            preview.previewing = pending;
            if let Some(skin) = &selected {
                preview.set_skin(&skin.texture, skin.variant, cape.as_ref(), cx);
            }
            cx.notify();
        });
    }

    fn select(&mut self, skin: Skin, cx: &mut Context<Self>) {
        self.selected = Some(skin);
        self.sync_preview(cx);
        cx.notify();
    }

    fn reset(&mut self, cx: &mut Context<Self>) {
        self.selected = self.original.clone();
        self.sync_preview(cx);
        cx.notify();
    }

    fn apply(&mut self, cx: &mut Context<Self>) {
        let Some(skin) = self.selected.clone() else { return };
        if !self.signed_in() || !self.pending() || self.applying {
            return;
        }
        self.applying = true;
        cx.notify();
        let to_equip = skin.clone();
        let task = crate::backend::run(async move { skins::equip_skin(to_equip).await });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                this.applying = false;
                match result {
                    Ok(()) => {
                        this.set_locally_equipped(&skin);
                        this.schedule_flush(cx);
                    }
                    Err(error) if is_rate_limited(&error) => crate::pages::instance::show_error(
                        &fl!("app-skins-rate-limit-title"),
                        &anyhow::anyhow!(
                            fl!("app-skins-rate-limit-text")
                        ),
                        cx,
                    ),
                    Err(error) => crate::pages::instance::show_error(&fl!("notification-error-title"), &error, cx),
                }
                this.sync_preview(cx);
                cx.notify();
            })
        })
        .detach();
    }

    fn set_locally_equipped(&mut self, equipped: &Skin) {
        for skin in &mut self.skins {
            skin.is_equipped = skins_match(Some(skin), Some(equipped));
        }
        let local = self.skins.iter().find(|s| s.is_equipped).cloned().unwrap_or_else(|| equipped.clone());
        self.original = Some(local.clone());
        self.selected = Some(local);
    }

    /// Sends the debounced skin change after the backend's window, then reloads (`schedulePendingSkinRefresh`).
    pub(super) fn schedule_flush(&mut self, cx: &mut Context<Self>) {
        self.refresh_generation += 1;
        let generation = self.refresh_generation;
        let profile = self.user;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PENDING_REFRESH_DELAY).await;
            let current = this.update(cx, |this, _| this.refresh_generation == generation).unwrap_or(false);
            if !current {
                return;
            }
            let result = crate::backend::run(async move {
                match profile {
                    Some(id) => skins::flush_pending_skin_change_for_profile(id).await,
                    None => skins::flush_pending_skin_change().await,
                }
            })
            .await;
            let _ = this.update(cx, |this, cx| {
                if let Err(error) = result {
                    crate::pages::instance::show_error(&fl!("notification-error-title"), &error, cx);
                    this.schedule_flush(cx);
                    return;
                }
                this.store.update(cx, |store, cx| store.refresh_accounts(cx));
                this.reload(cx);
            });
        })
        .detach();
    }

    fn open_add_skin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: None });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            let _ = this.update_in(cx, |this, window, cx| this.add_skin_from_path(path, window, cx));
        })
        .detach();
    }

    fn add_skin_from_path(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let task = crate::backend::run(async move { Ok(skins::get_dragged_skin_data(&path).await?.to_vec()) });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| match result {
                Ok(bytes) => this.open_editor(None, Some(bytes), window, cx),
                Err(error) => crate::pages::instance::show_error(&fl!("app-skins-dropped-file-error-title"), &error, cx),
            });
        })
        .detach();
    }

    fn open_editor(&mut self, skin: Option<Skin>, upload: Option<Vec<u8>>, _window: &mut Window, cx: &mut Context<Self>) {
        let page = cx.weak_entity();
        let capes = self.capes.clone();
        let demo = !self.signed_in();
        let modal = cx.new(|cx| edit::SkinEditModal::new(page, skin, upload, capes, demo, cx));
        open_modal(modal, cx);
    }

    fn confirm_delete(&mut self, skin: Skin, cx: &mut Context<Self>) {
        let page = cx.weak_entity();
        let modal = cx.new(|_| super::placeholder::ConfirmModal {
            title: fl!("app-skins-delete-modal-title").into(),
            body: fl!("app-skins-delete-modal-description").into(),
            confirm: fl!("app-settings-game-options-keybind-key-delete").into(),
            on_confirm: Box::new(move |_, cx| {
                let skin = skin.clone();
                let page = page.clone();
                let task = crate::backend::run(async move { skins::remove_custom_skin(skin).await });
                cx.spawn(async move |cx| {
                    let result = task.await;
                    let _ = page.update(cx, |page, cx| {
                        if let Err(error) = result {
                            crate::pages::instance::show_error(&fl!("notification-error-title"), &error, cx);
                        }
                        page.reload(cx);
                    });
                })
                .detach();
            }),
        });
        open_modal(modal, cx);
    }

    /// `VirtualSkinSectionList` sections: saved skins, then default skin packs, filtered by `query`.
    fn sections(&self, query: &str) -> Vec<Section> {
        let saved: Vec<Skin> = match &self.drag {
            Some(drag) => drag.order.clone(),
            None => self.saved_skins(),
        };
        let mut defaults: Vec<&Skin> = self
            .skins
            .iter()
            .filter(|s| matches!(s.source, SkinSource::Default))
            .filter(|s| s.section.as_deref() != Some(PRIDE_SECTION))
            .filter(|s| match s.name.as_deref().and_then(|n| DEFAULT_MODELS.iter().find(|(m, _)| *m == n)) {
                Some((_, variant)) => s.variant == *variant,
                None => true,
            })
            .collect();
        let order = |s: &&Skin| match s.name.as_deref() {
            Some("Steve") => 0,
            Some("Alex") => 1,
            _ => 2,
        };
        defaults.sort_by_key(order);
        let mut packs: Vec<(String, Vec<Skin>)> = Vec::new();
        for skin in defaults {
            let section = skin.section.as_deref().unwrap_or(DEFAULT_SECTION).to_string();
            match packs.iter_mut().find(|(name, _)| *name == section) {
                Some((_, list)) => list.push(skin.clone()),
                None => packs.push((section, vec![skin.clone()])),
            }
        }
        packs.sort_by_key(|(name, _)| if name == DEFAULT_SECTION { 0 } else { 1 });

        let query = query.trim().to_lowercase();
        std::iter::once(Section { key: "saved".into(), title: fl!("app-skins-section-saved-skins").into(), saved: true, skins: saved })
            .chain(packs.into_iter().map(|(title, skins)| Section {
                key: format!("default:{title}"),
                title: match title.as_str() {
                    DEFAULT_SECTION => fl!("app-skins-section-default-skins"),
                    PRIDE_SECTION => fl!("app-skins-section-modrinth-pride"),
                    _ => title.clone(),
                },
                saved: false,
                skins,
            }))
            .map(|mut section| {
                if !query.is_empty() && !section.title.to_lowercase().contains(&query) {
                    section.skins.retain(|s| s.name.as_deref().is_some_and(|n| n.to_lowercase().contains(&query)));
                }
                section
            })
            .filter(|section| !section.skins.is_empty())
            .collect()
    }

    fn saved_skins(&self) -> Vec<Skin> {
        self.skins.iter().filter(|s| !matches!(s.source, SkinSource::Default)).cloned().collect()
    }

    /// `canReorderSavedSkins`: not while searching, and only with two or more saved skins.
    fn can_reorder(&self, cx: &App) -> bool {
        self.search.read(cx).text().trim().is_empty() && self.saved_skins().iter().filter(|s| can_drag(s)).count() > 1
    }

    fn begin_drag(&mut self, key: String, cx: &mut Context<Self>) {
        self.hovered = None;
        self.drag = Some(SkinDrag { key, order: self.saved_skins() });
        cx.notify();
    }

    /// Sortable with `swapThreshold: 1`: entering another card moves the dragged one to its slot.
    fn drag_over(&mut self, target: &str, cx: &mut Context<Self>) {
        let Some(drag) = &mut self.drag else { return };
        if drag.key == target {
            return;
        }
        let (Some(from), Some(to)) = (
            drag.order.iter().position(|s| skin_key(s) == drag.key),
            drag.order.iter().position(|s| skin_key(s) == target),
        ) else {
            return;
        };
        let skin = drag.order.remove(from);
        drag.order.insert(to, skin);
        cx.notify();
    }

    /// `onSavedSkinDragEnd`: persists the new order unless it is unchanged.
    fn end_drag(&mut self, cx: &mut Context<Self>) {
        let Some(drag) = self.drag.take() else { return };
        cx.notify();
        let before: Vec<String> = self.saved_skins().iter().filter(|s| can_drag(s)).map(skin_key).collect();
        let after: Vec<Skin> = drag.order.into_iter().filter(can_drag).collect();
        if after.iter().map(skin_key).eq(before) {
            return;
        }
        self.reorder_saved_skins(after, cx);
    }

    /// `reorderSavedSkins`: applies the order locally, saves external skins as custom ones
    /// (`preserveExternalSkins`), then stores the custom order with `set_custom_skin_order`.
    fn reorder_saved_skins(&mut self, ordered: Vec<Skin>, cx: &mut Context<Self>) {
        let previous = self.skins.clone();
        let (previous_selected, previous_original) = (self.selected.clone(), self.original.clone());
        let keys: HashSet<Arc<str>> = ordered.iter().map(|s| s.texture_key.clone()).collect();
        let remaining = previous
            .iter()
            .filter(|s| !matches!(s.source, SkinSource::Default) && !keys.contains(&s.texture_key))
            .cloned();
        let defaults: Vec<Skin> = previous.iter().filter(|s| matches!(s.source, SkinSource::Default)).cloned().collect();
        let next_saved: Vec<Skin> = ordered.into_iter().chain(remaining).collect();
        self.skins = next_saved.iter().cloned().chain(defaults.iter().cloned()).collect();

        let capes = self.capes.clone();
        let to_persist = next_saved.clone();
        let task = crate::backend::run(async move {
            let mut persisted = Vec::with_capacity(to_persist.len());
            for skin in to_persist {
                if !matches!(skin.source, SkinSource::CustomExternal) {
                    persisted.push(skin);
                    continue;
                }
                let texture = skins::normalize_skin_texture(&skins::UrlOrBlob::Url((*skin.texture).clone())).await?;
                let cape = skin.cape_id.and_then(|id| capes.iter().find(|c| c.id == id).cloned());
                let equipped = skin.is_equipped;
                let variant = skin.variant;
                let mut saved = skins::save_custom_skin(skin, texture, variant, cape, false).await?;
                saved.source = SkinSource::Custom;
                saved.is_equipped = equipped;
                persisted.push(saved);
            }
            let order = persisted
                .iter()
                .filter(|s| matches!(s.source, SkinSource::Custom))
                .map(|s| s.texture_key.to_string())
                .collect();
            skins::set_custom_skin_order(order).await?;
            Ok(persisted)
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                match result {
                    Ok(persisted) => {
                        let ignoring_source = |a: &Skin, b: &Skin| {
                            a.texture_key == b.texture_key && a.variant == b.variant && a.cape_id == b.cape_id
                        };
                        for (old, new) in next_saved.iter().zip(&persisted) {
                            if std::mem::discriminant(&old.source) == std::mem::discriminant(&new.source) {
                                continue;
                            }
                            if this.selected.as_ref().is_some_and(|s| ignoring_source(s, old)) {
                                this.selected = Some(new.clone());
                            }
                            if this.original.as_ref().is_some_and(|s| ignoring_source(s, old)) {
                                this.original = Some(new.clone());
                            }
                        }
                        this.skins = persisted.into_iter().chain(defaults).collect();
                    }
                    Err(error) => {
                        this.skins = previous;
                        this.selected = previous_selected;
                        this.original = previous_original;
                        crate::ui::notify(
                            cx,
                            crate::ui::Toast::new(crate::ui::ToastKind::Error, fl!("app-skins-reorder-error-title"))
                                .text(format!("{error:#}")),
                        );
                        this.reload(cx);
                    }
                }
                this.sync_preview(cx);
                cx.notify();
            })
        })
        .detach();
    }

    fn ensure_render(&mut self, skin: &Skin, cx: &mut Context<Self>) {
        let key = skin_key(skin);
        if self.renders.contains_key(&key) || !self.rendering.insert(key.clone()) {
            return;
        }
        let skin = skin.clone();
        let cape = self.cape_url(&skin);
        let task = crate::backend::run(async move { skins::render_skin_preview(&skin, cape.as_ref()).await });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                this.rendering.remove(&key);
                match result {
                    Ok(path) => {
                        this.renders.insert(key, path);
                    }
                    Err(error) => tracing::warn!("Could not load skin preview: {error:#}"),
                }
                cx.notify();
            })
        })
        .detach();
    }
}

impl SkinsPage {
    fn skin_card(&mut self, skin: &Skin, section: &Section, width: gpui::Pixels, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme().clone();
        self.ensure_render(skin, cx);
        let key = format!("{}:{}", section.key, skin_key(skin));
        let selected = skins_match(self.selected.as_ref(), Some(skin));
        let active = self.pending() && skins_match(self.original.as_ref(), Some(skin));
        let hovered = self.drag.is_none() && self.hovered.as_deref() == Some(key.as_str());
        let draggable = section.saved && can_drag(skin) && self.can_reorder(cx);
        let is_dragged = self.drag.as_ref().is_some_and(|d| d.key == skin_key(skin));
        let render = self.renders.get(&skin_key(skin)).cloned();
        let height = width * 40. / 31.;
        let border = if selected {
            crate::theme::with_alpha(t.base, 0.4)
        } else if hovered {
            t.surface_5
        } else {
            t.surface_4
        };
        let bg = if selected {
            crate::theme::brightness(t.surface_3, 1.1)
        } else if hovered {
            t.surface_4
        } else {
            t.surface_3
        };
        let shade = gpui::hsla(225. / 360., 0.1, 0.16, 0.2);
        let select_skin = skin.clone();
        let edit_skin = skin.clone();
        let delete_skin = skin.clone();
        let hover_key = key.clone();
        let saved = section.saved;
        let equipped = skin.is_equipped;
        let name = skin.name.clone().filter(|_| !saved);

        div()
            .id(SharedString::from(format!("skin-{key}")))
            .relative()
            .flex_none()
            .w(width)
            .h(height)
            .rounded(px(20.))
            .overflow_hidden()
            .border_1()
            .border_color(border)
            .bg(bg)
            .shadow(vec![
                gpui::BoxShadow::new(px(0.), px(1.), gpui::hsla(0., 0., 0., if hovered { 0.25 } else { 0.25 }))
                    .blur_radius(px(if hovered { 2. } else { 1. })),
                gpui::BoxShadow::new(px(0.), px(1.), gpui::hsla(0., 0., 0., 0.15)).blur_radius(px(if hovered { 4. } else { 2. })),
            ])
            .cursor_pointer()
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                if *hovered {
                    this.hovered = Some(hover_key.clone());
                } else if this.hovered.as_deref() == Some(hover_key.as_str()) {
                    this.hovered = None;
                }
                cx.notify();
            }))
            .on_click(cx.listener(move |this, _, _, cx| this.select(select_skin.clone(), cx)))
            .when(draggable, |el| {
                let target = skin_key(skin);
                let preview = render.clone();
                let page = cx.weak_entity();
                el.on_drag(DraggedSkin(skin_key(skin)), move |dragged, _, _, cx| {
                    let key = dragged.0.clone();
                    let _ = page.update(cx, |this, cx| this.begin_drag(key, cx));
                    cx.new(|_| SkinDragPreview { render: preview.clone(), width })
                })
                .on_drag_move(cx.listener(move |this, event: &gpui::DragMoveEvent<DraggedSkin>, _, cx| {
                    if event.bounds.contains(&event.event.position) {
                        this.drag_over(&target, cx);
                    }
                }))
                .on_drop(cx.listener(|this, _: &DraggedSkin, _, cx| this.end_drag(cx)))
            })
            .when(is_dragged, |el| el.opacity(0.35))
            .when_some(name, |el, name| el.tooltip_text(name.to_string()))
            .child(match render {
                Some(path) => div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_end()
                    .justify_center()
                    .child(img(path).w_full().h(height * 0.95).mb(px(1.5)).object_fit(ObjectFit::Contain))
                    .into_any_element(),
                None => div()
                    .absolute()
                    .inset_0()
                    .rounded(px(19.))
                    .bg(linear_gradient(145., linear_color_stop(t.surface_2, 0.), linear_color_stop(t.surface_3, 1.)))
                    .into_any_element(),
            })
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded(px(19.))
                    .bg(linear_gradient(180., linear_color_stop(gpui::transparent_black(), 0.), linear_color_stop(shade, 1.))),
            )
            .when(active && !selected, |el| {
                el.child(
                    div()
                        .absolute()
                        .top(px(12.))
                        .right(px(12.))
                        .size(px(12.))
                        .rounded_full()
                        .border_2()
                        .border_color(t.surface_3)
                        .bg(t.green),
                )
            })
            .when(selected, |el| {
                el.child(
                    div()
                        .absolute()
                        .top(px(12.))
                        .right(px(12.))
                        .size(px(24.))
                        .rounded_full()
                        .bg(t.contrast)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon_sized("check", px(16.), t.surface_1)),
                )
            })
            .when(hovered, |el| {
                el.child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .bottom(px(12.))
                        .px(px(12.))
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(
                            Button::new(SharedString::from(format!("skin-edit-{key}")))
                                .label(fl!("app-instance-action-edit"))
                                .icon("edit")
                                .kind(ButtonKind::Colored(ButtonColor::Brand))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.open_editor(Some(edit_skin.clone()), None, window, cx);
                                })),
                        )
                        .when(saved && !equipped, |el| {
                            el.child(
                                Button::icon_button(SharedString::from(format!("skin-delete-{key}")), "trash", &fl!("app-skins-delete-button"))
                                    .kind(ButtonKind::Colored(ButtonColor::Red))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.confirm_delete(delete_skin.clone(), cx);
                                    })),
                            )
                        }),
                )
            })
            .into_any_element()
    }

    fn section(&mut self, index: usize, section: &Section, width: gpui::Pixels, cols: usize, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme().clone();
        let searching = !self.search.read(cx).text().trim().is_empty();
        let open = searching || !self.collapsed.contains(&section.key);
        let card_width = (width - px(12.) * (cols as f32 - 1.)) / cols as f32;
        let cards: Vec<AnyElement> =
            if open { section.skins.iter().map(|skin| self.skin_card(skin, section, card_width, cx)).collect() } else { Vec::new() };
        let key = section.key.clone();
        let group = SharedString::from(format!("skin-section-{}", section.key));
        div()
            .flex()
            .flex_col()
            .pt(px(if index == 0 { 4. } else { 24. }))
            .child(
                div()
                    .id(group.clone())
                    .group(group.clone())
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !this.collapsed.remove(&key) {
                            this.collapsed.insert(key.clone());
                        }
                        cx.notify();
                    }))
                    .child(
                        icon_sized(if open { "chevron-up" } else { "chevron-down" }, px(24.), t.base)
                            .group_hover(group.clone(), |s| s.text_color(t.contrast)),
                    )
                    .child(
                        div()
                            .text_xl_tw()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.base)
                            .group_hover(group.clone(), |s| s.text_color(t.contrast))
                            .child(section.title.clone()),
                    ),
            )
            .when(open, |el| el.child(div().pt(px(8.)).flex().flex_wrap().gap(px(12.)).children(cards)))
            .into_any_element()
    }

    fn preview_column(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme().clone();
        let layout = self.preview.read(cx).layout();
        let pending = self.pending();
        let signed_in = self.signed_in();
        let subtitle: AnyElement = if pending {
            div()
                .flex()
                .items_center()
                .justify_center()
                .gap(px(6.))
                .child(
                    Button::new("skin-reset")
                        .label(fl!("profile-restrict-user-reset-button"))
                        .icon("rotate-counter-clockwise")
                        .size(ButtonSize::Lg)
                        .disabled(self.applying)
                        .on_click(cx.listener(|this, _, _, cx| this.reset(cx))),
                )
                .child(
                    Button::new("skin-apply")
                        .label(fl!("app-skins-apply-button"))
                        .icon(if self.applying { "spinner" } else { "check" })
                        .kind(ButtonKind::Colored(ButtonColor::Brand))
                        .size(ButtonSize::Lg)
                        .disabled(!signed_in || self.applying)
                        .when(!signed_in, |b| b.tooltip(fl!("app-skins-demo-apply-tooltip")))
                        .on_click(cx.listener(|this, _, _, cx| this.apply(cx))),
                )
                .into_any_element()
        } else {
            let selected = self.selected.clone();
            Button::new("skin-edit-selected")
                .label(fl!("app-skins-edit-button"))
                .icon("edit")
                .size(ButtonSize::Lg)
                .disabled(selected.is_none())
                .on_click(cx.listener(move |this, _, window, cx| {
                    if let Some(skin) = selected.clone() {
                        this.open_editor(Some(skin), None, window, cx);
                    }
                }))
                .into_any_element()
        };
        div()
            .flex()
            .flex_col()
            .child(div().text_2xl_tw().font_weight(FontWeight::SEMIBOLD).text_color(t.contrast).child(fl!("app-skins-title")))
            .child(
                div()
                    .relative()
                    .ml(px(20.))
                    .mt(px(12.))
                    .h(window.viewport_size().height * 0.8 - px(16.))
                    .child(self.preview.clone())
                    .when_some(layout, |el, layout| {
                        el.child(div().absolute().left_0().right_0().top(layout.subtitle_top).flex().justify_center().child(subtitle))
                    }),
            )
            .into_any_element()
    }

    fn demo_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme().clone();
        div()
            .w_full()
            .max_w(px(1024.))
            .mx_auto()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .p(px(16.))
            .rounded(px(20.))
            .border_1()
            .border_color(t.surface_5)
            .bg(t.surface_3)
            .shadow(crate::pages::home::card_shadow())
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .items_start()
                    .gap(px(12.))
                    .child(icon_sized("info", px(24.), t.blue))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .min_w_0()
                            .gap(px(4.))
                            .child(
                                div()
                                    .text_size(px(18.))
                                    .line_height(px(24.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(t.contrast)
                                    .child(fl!("app-skins-demo-title")),
                            )
                            .child(div().text_base_tw().text_color(t.base).child(fl!("app-skins-demo-description"))),
                    ),
            )
            .child(
                Button::new("skins-sign-in")
                    .label(fl!("app-skins-sign-in-button"))
                    .icon("windows")
                    .kind(ButtonKind::Colored(ButtonColor::Brand))
                    .on_click(|_, window, cx| crate::pages::accounts::minecraft_sign_in(window, cx)),
            )
            .into_any_element()
    }
}

impl Render for SkinsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // A drag released outside every drop target still ends the reorder.
        if self.drag.is_some() && !cx.has_active_drag() {
            self.end_drag(cx);
        }
        let viewport = window.viewport_size();
        let page_width = viewport.width - crate::shell::NAV_WIDTH - crate::shell::sidebar_width() - crate::ui::PAGE_GUTTER;
        let content = page_width - px(48.);
        let left = (content - px(40.)) / 3.5;
        let right = left * 2.5;
        let cols = match f32::from(viewport.width) {
            w if w >= 2050. => 6,
            w if w >= 1750. => 5,
            w if w >= 1300. => 4,
            _ => 3,
        };
        let query = self.search.read(cx).text().to_string();
        let sections = self.sections(&query);
        let section_elements: Vec<AnyElement> =
            sections.iter().enumerate().map(|(i, s)| self.section(i, s, right, cols, cx)).collect();
        let signed_in = self.signed_in();
        let show_demo = !signed_in && self.loaded_once;
        let t = cx.theme().clone();

        div()
            .relative()
            .size_full()
            .flex()
            .on_drop(cx.listener(|this, _: &DraggedSkin, _, cx| this.end_drag(cx)))
            .child(div().flex_none().w(left).pt(px(24.)).pl(px(24.)).child(self.preview_column(window, cx)))
            .child(
                crate::ui::with_scrollbar(div()
                    .id("skins-list")
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_y_scroll()
                    .child(
                        div()
                            .id("skins-drop")
                            .w(right + px(64.))
                            .pl(px(40.))
                            .pt(px(24.))
                            .pr(px(24.))
                            .pb(px(if show_demo { 136. } else { 24. }))
                            .flex()
                            .flex_col()
                            .gap(px(16.))
                            .rounded(px(20.))
                            .drag_over::<ExternalPaths>(move |style, _, _, _| {
                                style.bg(crate::theme::with_alpha(t.surface_1, 0.8)).border_2().border_color(t.brand)
                            })
                            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                                if let Some(path) = paths.paths().iter().find(|p| {
                                    p.extension().is_some_and(|e| e.to_string_lossy().eq_ignore_ascii_case("png"))
                                }) {
                                    this.add_skin_from_path(path.clone(), window, cx);
                                }
                            }))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_end()
                                    .gap(px(8.))
                                    .child(
                                        InputFrame::new(&self.search)
                                            .icon("search")
                                            .medium()
                                            .appearance(InputAppearance::Transparent)
                                            .width(px(288.)),
                                    )
                                    .child(
                                        Button::new("skins-add")
                                            .label(fl!("app-skins-modal-add-skin-button"))
                                            .icon("plus")
                                            .kind(ButtonKind::Colored(ButtonColor::Brand))
                                            .size(ButtonSize::Lg)
                                            .on_click(cx.listener(|this, _, window, cx| this.open_add_skin(window, cx))),
                                    ),
                            )
                            .child(div().flex().flex_col().children(section_elements)),
                    ), "skins-list-scrollbar", None, crate::ui::ScrollbarStyle::Page, window, cx),
            )
            .when(show_demo, |el| {
                // Clear of the page's scrollbar gutter, as the card is sticky inside the page.
                el.child(div().absolute().left(px(24.)).right(px(24.) + crate::ui::PAGE_GUTTER).bottom(px(24.)).child(self.demo_card(cx)))
            })
    }
}
