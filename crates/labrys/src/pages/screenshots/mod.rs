//! The screenshots page (`components/ui/screenshots-page/*`), shared by the global
//! `/screenshots` route and the Instance page's Screenshots tab: a searchable, sortable grid
//! grouped by date, instance or custom group, with selection, a viewer, copy, show in folder,
//! export, and delete.

mod editor;
mod viewer;

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex};

use chrono::{Datelike as _, Local};
use futures::StreamExt as _;
use gpui::{
    Anchor, AnyElement, App, AppContext as _, ClickEvent, ClipboardItem, Context, Entity, FontWeight, Image,
    ImageFormat, InteractiveElement, IntoElement, MouseButton, ObjectFit, ParentElement, Render, SharedString,
    StatefulInteractiveElement, Styled, StyledImage as _, Window, div, img, linear_color_stop, linear_gradient,
    prelude::FluentBuilder as _, px, AnimationExt as _,
};
use theseus::event::{AppEvent, InstancePayloadType};
use theseus::instance::{InstanceScreenshot, ScreenshotGroup, ScreenshotKey};

use crate::router::{InstanceTab, Route};
use crate::store::Store;
use crate::theme::ActiveTheme as _;
use crate::ui::{
    AvatarSource, Button, ButtonColor, ButtonKind, ButtonSize, InputEvent, InputFrame, MenuItem, TextInput,
    TextSize as _, TooltipExt as _, icon_sized, open_menu, open_modal,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum SortField {
    Date,
    Name,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum GroupBy {
    None,
    Custom,
    Instance,
    Date,
}

impl GroupBy {
    fn label(self) -> String {
        match self {
            Self::None => fl!("grouping-none"),
            Self::Custom => fl!("app-screenshots-group-custom"),
            Self::Instance => fl!("app-screenshots-group-instance"),
            Self::Date => fl!("app-screenshots-group-date"),
        }
    }
}

#[derive(Clone, Copy)]
struct Prefs {
    sort: SortField,
    ascending: bool,
    group: GroupBy,
}

/// Sort and grouping per scope (global or instance), kept for the session like the original's storage.
static PREFS: LazyLock<Mutex<HashMap<bool, Prefs>>> = LazyLock::new(Default::default);

fn key_of(s: &InstanceScreenshot) -> ScreenshotKey {
    ScreenshotKey { instance_id: s.instance_id.clone(), file_name: s.file_name.clone() }
}

struct Group {
    id: String,
    title: String,
    custom_id: Option<String>,
    shots: Vec<InstanceScreenshot>,
}

/// `getDateGroup`: Today, Yesterday, This week (from Sunday), This month, then "<Month> <Year>".
fn date_group(created: chrono::DateTime<chrono::Utc>) -> (String, String) {
    let created = created.with_timezone(&Local).date_naive();
    let today = Local::now().date_naive();
    let week_start = |d: chrono::NaiveDate| d - chrono::Days::new(d.weekday().num_days_from_sunday() as u64);
    if created == today {
        ("date:today".into(), fl!("app-screenshots-group-today").into())
    } else if Some(created) == today.pred_opt() {
        ("date:yesterday".into(), fl!("app-screenshots-group-yesterday").into())
    } else if week_start(created) == week_start(today) {
        (format!("date:week:{}", week_start(created)), fl!("app-screenshots-group-this-week").into())
    } else if (created.year(), created.month()) == (today.year(), today.month()) {
        (format!("date:month:{}", created.format("%Y-%m")), fl!("app-screenshots-group-this-month").into())
    } else {
        (format!("date:month:{}", created.format("%Y-%m")), crate::i18n::format_date(created.and_hms_opt(12, 0, 0).unwrap_or_default().and_utc(), crate::i18n::DateStyle::MonthYear))
    }
}

pub struct ScreenshotsPage {
    store: Entity<Store>,
    instance_id: Option<String>,
    show_heading: bool,
    search: Entity<TextInput>,
    shots: Vec<InstanceScreenshot>,
    groups: Vec<ScreenshotGroup>,
    loaded: bool,
    error: Option<String>,
    prefs: Prefs,
    collapsed: HashSet<String>,
    selected: HashSet<ScreenshotKey>,
    copied: HashSet<ScreenshotKey>,
    busy: bool,
    /// The custom group whose title is being edited in place (`InlineEditableText`).
    editing: Option<TitleEdit>,
    /// `activeDrag`: the screenshots being dragged, the grabbed one first.
    drag: Option<Vec<ScreenshotKey>>,
    /// `activeDropGroupId`.
    drop_group: Option<String>,
    hover_open_generation: u64,
    /// `highlightedScreenshotId`: a just-saved edit, pulsing for a moment.
    highlighted: Option<ScreenshotKey>,
    highlight_generation: u64,
    /// `revealScreenshot`: scroll the highlighted card to the middle of the grid once it is laid out.
    reveal_pending: bool,
    reveal_bounds: Rc<Cell<Option<gpui::Bounds<gpui::Pixels>>>>,
    scroll: gpui::ScrollHandle,
}

/// `MAX_INSTANCE_GROUP_NAME_LENGTH`.
const MAX_GROUP_NAME_LENGTH: usize = 256;
/// `GROUP_HOVER_OPEN_DELAY`: a collapsed group opens after hovering it this long while dragging.
const GROUP_HOVER_OPEN_DELAY: std::time::Duration = std::time::Duration::from_millis(750);

struct TitleEdit {
    group_id: String,
    original: String,
    input: Entity<TextInput>,
    invalid: bool,
    saving: bool,
    _subscriptions: Vec<gpui::Subscription>,
}

/// The value carried while dragging screenshot cards.
struct DraggedShots(Vec<ScreenshotKey>);

/// `drag-preview.vue` in a `DragPreviewStack`: the grabbed card at 90% opacity, with two
/// stacked layers and a count badge when several screenshots move together.
struct ShotDragPreview {
    path: PathBuf,
    width: gpui::Pixels,
    count: usize,
}

impl Render for ShotDragPreview {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme();
        let height = self.width * 9. / 16.;
        let layer = |inset: f32, top: f32, bg: gpui::Hsla, border: gpui::Hsla, opacity: f32| {
            div()
                .absolute()
                .left(px(inset))
                .right(px(inset))
                .top(px(top))
                .bottom(px(-top))
                .rounded(px(12.))
                .border_1()
                .border_color(border)
                .bg(bg)
                .opacity(opacity)
                .shadow(vec![gpui::BoxShadow::new(px(0.), px(4.), gpui::hsla(0., 0., 0., 0.1)).blur_radius(px(6.))])
        };
        let many = self.count > 1;
        div()
            .relative()
            .w(self.width)
            .h(height)
            .when(many, |el| {
                el.child(layer(12., 8., t.surface_2, t.surface_5, 0.6)).child(layer(6., 4., t.surface_3, t.surface_4, 0.8))
            })
            .child(
                div()
                    .relative()
                    .size_full()
                    .rounded(px(12.))
                    .overflow_hidden()
                    .border_1()
                    .border_color(t.surface_5)
                    .bg(t.surface_2)
                    .opacity(0.9)
                    .shadow(vec![
                        gpui::BoxShadow::new(px(0.), px(10.), gpui::hsla(0., 0., 0., 0.1)).blur_radius(px(15.)),
                        gpui::BoxShadow::new(px(0.), px(4.), gpui::hsla(0., 0., 0., 0.1)).blur_radius(px(6.)),
                    ])
                    .child(img(self.path.clone()).size_full().object_fit(ObjectFit::Cover)),
            )
            .when(many, |el| {
                el.child(
                    div()
                        .absolute()
                        .top(px(-8.))
                        .right(px(-8.))
                        .px(px(8.))
                        .rounded_full()
                        .border_1()
                        .border_color(t.surface_5)
                        .bg(t.surface_4)
                        .text_sm_tw()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.secondary)
                        .child(self.count.to_string()),
                )
            })
    }
}

impl ScreenshotsPage {
    /// `instance_id: None` shows every instance's screenshots (the global page); `Some` scopes the
    /// page to one instance, as the Instance page's Screenshots tab does. `show_heading` adds the
    /// "Screenshots" title.
    pub fn new(instance_id: Option<String>, show_heading: bool, store: Entity<Store>, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| TextInput::new(fl!("app-screenshots-search-label"), cx));
        cx.subscribe(&search, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Changed) {
                cx.notify();
            }
        })
        .detach();
        let global = instance_id.is_none();
        let prefs = PREFS.lock().unwrap().get(&global).copied().unwrap_or(Prefs {
            sort: SortField::Date,
            ascending: false,
            group: GroupBy::Date,
        });

        let (tx, mut rx) = futures::channel::mpsc::unbounded::<String>();
        crate::backend::runtime().spawn(async move {
            let mut events = theseus::EventState::get().subscribe();
            loop {
                match events.recv().await {
                    Ok(AppEvent::Instance(payload)) if matches!(payload.event, InstancePayloadType::ScreenshotsUpdated) => {
                        if tx.unbounded_send(payload.instance_id).is_err() {
                            break;
                        }
                    }
                    Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
                if tx.is_closed() {
                    break;
                }
            }
        });
        cx.spawn(async move |this, cx| {
            while let Some(instance) = rx.next().await {
                let ok = this.update(cx, |this, cx| {
                    if this.instance_id.as_ref().is_none_or(|id| *id == instance) {
                        this.reload(cx);
                    }
                });
                if ok.is_err() {
                    break;
                }
            }
        })
        .detach();

        let mut this = Self {
            store,
            instance_id,
            show_heading,
            search,
            shots: Vec::new(),
            groups: Vec::new(),
            loaded: false,
            error: None,
            prefs,
            collapsed: HashSet::new(),
            selected: HashSet::new(),
            copied: HashSet::new(),
            busy: false,
            editing: None,
            highlighted: None,
            highlight_generation: 0,
            reveal_pending: false,
            reveal_bounds: Rc::default(),
            scroll: gpui::ScrollHandle::new(),
            drag: None,
            drop_group: None,
            hover_open_generation: 0,
        };
        this.reload(cx);
        this
    }

    /// Switches an embedded page to another instance.
    #[allow(dead_code, reason = "for the Instance page's Screenshots tab")]
    pub fn set_instance(&mut self, instance_id: Option<String>, cx: &mut Context<Self>) {
        if self.instance_id != instance_id {
            self.instance_id = instance_id;
            self.selected.clear();
            self.reload(cx);
        }
    }

    fn global(&self) -> bool {
        self.instance_id.is_none()
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let id = self.instance_id.clone();
        let task = crate::backend::run(async move {
            let shots = match id {
                Some(id) => theseus::instance::list_screenshots(&id).await?,
                None => theseus::instance::list_synced_screenshots().await?,
            };
            let groups = theseus::instance::list_screenshot_groups().await.unwrap_or_default();
            Ok((shots, groups))
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                match result {
                    Ok((shots, groups)) => {
                        let keys: HashSet<_> = shots.iter().map(key_of).collect();
                        this.selected.retain(|k| keys.contains(k));
                        this.shots = shots;
                        this.groups = groups;
                        this.error = None;
                        if let Some(key) = this.highlighted.clone() {
                            let list = this.filtered(cx);
                            let searching = !this.search.read(cx).text().trim().is_empty();
                            if let Some(group) = this.grouped(&list, searching).into_iter().find(|g| g.shots.iter().any(|s| key_of(s) == key)) {
                                this.collapsed.remove(&group.id);
                            }
                        }
                    }
                    Err(error) => this.error = Some(format!("{error:#}")),
                }
                this.loaded = true;
                cx.notify();
            })
        })
        .detach();
    }

    fn set_prefs(&mut self, f: impl FnOnce(&mut Prefs), cx: &mut Context<Self>) {
        f(&mut self.prefs);
        PREFS.lock().unwrap().insert(self.global(), self.prefs);
        cx.notify();
    }

    /// Whether the search lists `s`, leaving aside a just-saved edit being revealed.
    pub(super) fn matches_search(&self, s: &InstanceScreenshot, cx: &App) -> bool {
        let query = self.search.read(cx).text().trim().to_lowercase();
        query.is_empty() || s.file_name.to_lowercase().contains(&query) || s.instance_name.to_lowercase().contains(&query)
    }

    /// Whether the list has loaded `key`.
    pub(super) fn has_loaded(&self, key: &ScreenshotKey) -> bool {
        self.shots.iter().any(|s| key_of(s) == *key)
    }

    /// Search and sort applied, in display order; the viewer pages through this list.
    fn filtered(&self, cx: &App) -> Vec<InstanceScreenshot> {
        let mut list: Vec<_> = self
            .shots
            .iter()
            // `revealedScreenshotId`: a just-saved edit stays listed whatever the search.
            .filter(|s| self.highlighted.as_ref() == Some(&key_of(s)) || self.matches_search(s, cx))
            .cloned()
            .collect();
        let sign = if self.prefs.ascending { 1 } else { -1 };
        list.sort_by(|a, b| {
            let order = match self.prefs.sort {
                SortField::Name => a.file_name.to_lowercase().cmp(&b.file_name.to_lowercase()),
                SortField::Date => a.created_at.cmp(&b.created_at),
            };
            if sign < 0 { order.reverse() } else { order }
        });
        list
    }

    fn grouped(&self, list: &[InstanceScreenshot], searching: bool) -> Vec<Group> {
        match self.prefs.group {
            GroupBy::None => {
                vec![Group { id: "all".into(), title: fl!("app-screenshots-group-all-screenshots").into(), custom_id: None, shots: list.to_vec() }]
            }
            GroupBy::Instance => {
                let mut groups: Vec<Group> = Vec::new();
                for shot in list {
                    match groups.iter_mut().find(|g| g.id == format!("instance:{}", shot.instance_id)) {
                        Some(group) => group.shots.push(shot.clone()),
                        None => groups.push(Group {
                            id: format!("instance:{}", shot.instance_id),
                            title: shot.instance_name.clone(),
                            custom_id: None,
                            shots: vec![shot.clone()],
                        }),
                    }
                }
                groups.sort_by_key(|g| g.title.to_lowercase());
                groups
            }
            GroupBy::Custom => {
                let mut groups: Vec<Group> = self
                    .groups
                    .iter()
                    .map(|g| Group {
                        id: format!("custom:{}", g.id),
                        title: g.name.clone(),
                        custom_id: Some(g.id.clone()),
                        shots: list.iter().filter(|s| s.group_id.as_deref() == Some(g.id.as_str())).cloned().collect(),
                    })
                    .collect();
                let valid: HashSet<&str> = self.groups.iter().map(|g| g.id.as_str()).collect();
                groups.push(Group {
                    id: "custom:ungrouped".into(),
                    title: fl!("grouping-ungrouped").into(),
                    custom_id: None,
                    shots: list.iter().filter(|s| s.group_id.as_deref().is_none_or(|g| !valid.contains(g))).cloned().collect(),
                });
                if searching {
                    groups.retain(|g| !g.shots.is_empty());
                }
                groups
            }
            GroupBy::Date => {
                let mut groups: Vec<Group> = Vec::new();
                for shot in list {
                    let (id, title) = date_group(shot.created_at);
                    match groups.iter_mut().find(|g| g.id == id) {
                        Some(group) => group.shots.push(shot.clone()),
                        None => groups.push(Group { id, title, custom_id: None, shots: vec![shot.clone()] }),
                    }
                }
                let sign = if self.prefs.sort == SortField::Date && self.prefs.ascending { 1 } else { -1 };
                groups.sort_by_key(|g| g.shots.iter().map(|s| s.created_at).max().map(|t| t.timestamp() * sign));
                groups
            }
        }
    }
}

/// `EmptyState.vue`: dotted backdrop, 72px icon, heading, description, and action buttons.
fn empty_state(icon: &str, heading: &str, description: &str, actions: Vec<AnyElement>, cx: &App) -> AnyElement {
    let t = cx.theme();
    div()
        .relative()
        .mx_auto()
        .w_full()
        .max_w(px(448.))
        .flex()
        .flex_col()
        .items_center()
        .px(px(16.))
        .pt(px(160.))
        .pb(px(63.))
        .child(empty_dot_pattern())
        .child(icon_sized(icon, px(72.), t.base))
        .child(
            div()
                .mt(px(24.))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(8.))
                .child(crate::ui::heading(heading.to_string(), cx))
                .child(div().text_base_tw().text_color(t.base).text_center().child(description.to_string())),
        )
        .when(!actions.is_empty(), |el| {
            el.child(div().mt(px(24.)).flex().flex_wrap().justify_center().gap(px(8.)).children(actions))
        })
        .into_any_element()
}

/// `EmptyState.vue` `.dot-pattern`: `#d9d9d9` dots every 9px under a `closest-side` radial mask,
/// at `opacity: 0.1` in dark themes. A dot only half covers its pixel, hence the 0.045 peak.
fn empty_dot_pattern() -> impl IntoElement {
    let (w, h) = (px(415.), px(478.));
    div().absolute().top(px(-31.)).left(gpui::relative(0.5)).ml(-w / 2.).w(w).h(h).child(
        gpui::canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                let dot = gpui::rgb(0xd9d9d9);
                let (half_w, half_h) = (bounds.size.width / 2., bounds.size.height / 2.);
                let mut y = px(4.5);
                while y < bounds.size.height {
                    let mut x = px(4.5);
                    while x < bounds.size.width {
                        let (dx, dy) = ((x - half_w) / half_w, (y - half_h) / half_h);
                        let mask = 1. - (dx * dx + dy * dy).sqrt();
                        if mask > 0. {
                            let mut color: gpui::Hsla = dot.into();
                            color.a = 0.045 * mask;
                            window.paint_quad(gpui::fill(
                                gpui::Bounds::new(
                                    bounds.origin + gpui::point(x - px(0.5), y - px(0.5)),
                                    gpui::size(px(1.), px(1.)),
                                ),
                                color,
                            ));
                        }
                        x += px(9.);
                    }
                    y += px(9.);
                }
            },
        )
        .size_full(),
    )
}

static RAIL_VISIBLE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static RAIL_WATCHING: std::sync::Once = std::sync::Once::new();

/// Whether the left rail shows the Screenshots button: the global synced option `screenshots`
/// ("Show all screenshots in sidebar"). Checked every second, since the settings modal changes it
/// in the backend without an event.
pub fn rail_visible(cx: &mut App) -> bool {
    use std::sync::atomic::Ordering;
    RAIL_WATCHING.call_once(|| {
        cx.spawn(async move |cx| {
            loop {
                let task = crate::backend::run(async { theseus::instance::get_global_synced_options().await });
                if let Ok(options) = task.await
                    && RAIL_VISIBLE.swap(options.screenshots, Ordering::Relaxed) != options.screenshots
                {
                    let _ = cx.update(|cx| cx.refresh_windows());
                }
                cx.background_executor().timer(std::time::Duration::from_secs(1)).await;
            }
        })
        .detach();
    });
    RAIL_VISIBLE.load(Ordering::Relaxed)
}

pub(crate) fn show_error(error: &anyhow::Error, cx: &mut App) {
    crate::pages::instance::show_error(&fl!("notification-error-title"), error, cx);
}

impl ScreenshotsPage {
    pub(super) fn copy(&mut self, shot: &InstanceScreenshot, cx: &mut Context<Self>) {
        let key = key_of(shot);
        let path = shot.path.clone();
        cx.spawn(async move |this, cx| {
            let bytes = cx.background_spawn(async move { std::fs::read(path) }).await;
            let _ = this.update(cx, |this, cx| match bytes {
                Ok(bytes) => {
                    cx.write_to_clipboard(ClipboardItem::new_image(&Image::from_bytes(ImageFormat::Png, bytes)));
                    this.copied.insert(key.clone());
                    cx.notify();
                    cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(std::time::Duration::from_secs(2)).await;
                        let _ = this.update(cx, |this, cx| {
                            this.copied.remove(&key);
                            cx.notify();
                        });
                    })
                    .detach();
                }
                Err(error) => show_error(&error.into(), cx),
            });
        })
        .detach();
    }

    pub(super) fn is_copied(&self, shot: &InstanceScreenshot) -> bool {
        self.copied.contains(&key_of(shot))
    }

    /// `instance_open_screenshot`: reveals the file in the system file manager.
    pub(super) fn show_in_folder(shot: &InstanceScreenshot) {
        let key = key_of(shot);
        let _ = crate::backend::run(async move {
            let path = theseus::instance::get_screenshot_path(&key).await?;
            open::that_detached(path.parent().map(PathBuf::from).unwrap_or(path))?;
            Ok(())
        });
    }

    pub(super) fn request_delete(&mut self, shot: InstanceScreenshot, after: Option<Box<dyn Fn(&mut App)>>, cx: &mut Context<Self>) {
        let page = cx.weak_entity();
        let modal = cx.new(|_| super::placeholder::ConfirmModal {
            title: fl!("app-screenshots-delete-title").into(),
            body: fl!("app-screenshots-delete-description", name = shot.file_name.clone()).into(),
            confirm: fl!("app-settings-game-options-keybind-key-delete").into(),
            on_confirm: Box::new(move |_, cx| {
                let keys = vec![key_of(&shot)];
                let page = page.clone();
                let task = crate::backend::run(async move { theseus::instance::delete_screenshots(&keys).await });
                if let Some(after) = &after {
                    after(cx);
                }
                cx.spawn(async move |cx| {
                    let result = task.await;
                    let _ = page.update(cx, |page, cx| {
                        if let Err(error) = result {
                            show_error(&error, cx);
                        }
                        page.reload(cx);
                    });
                })
                .detach();
            }),
        });
        open_modal(modal, cx);
    }

    fn selected_shots(&self) -> Vec<InstanceScreenshot> {
        self.shots.iter().filter(|s| self.selected.contains(&key_of(s))).cloned().collect()
    }

    fn toggle_selected(&mut self, shot: &InstanceScreenshot, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let key = key_of(shot);
        if !self.selected.remove(&key) {
            self.selected.insert(key);
        }
        cx.notify();
    }

    fn run_bulk(
        &mut self,
        task: impl std::future::Future<Output = anyhow::Result<()>> + 'static,
        clear: bool,
        cx: &mut Context<Self>,
    ) {
        self.busy = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                match result {
                    Ok(()) if clear => this.selected.clear(),
                    Ok(()) => {}
                    Err(error) => show_error(&error, cx),
                }
                this.reload(cx);
            });
        })
        .detach();
    }

    fn delete_selected(&mut self, cx: &mut Context<Self>) {
        let keys: Vec<_> = self.selected.iter().cloned().collect();
        let count = keys.len();
        let page = cx.weak_entity();
        let modal = cx.new(|_| super::placeholder::ConfirmModal {
            title: fl!("app-screenshots-selection-delete-title").into(),
            body: fl!("app-screenshots-selection-delete-description", count = count).into(),
            confirm: fl!("app-settings-game-options-keybind-key-delete").into(),
            on_confirm: Box::new(move |_, cx| {
                let keys = keys.clone();
                let _ = page.update(cx, |page, cx| {
                    let task = crate::backend::run(async move { theseus::instance::delete_screenshots(&keys).await });
                    page.run_bulk(task, true, cx);
                });
            }),
        });
        open_modal(modal, cx);
    }

    fn export_selected(&mut self, cx: &mut Context<Self>) {
        let keys: Vec<_> = self.selected.iter().cloned().collect();
        let name = match &self.instance_id {
            Some(id) => fl!(
                "app-screenshots-selection-instance-export-filename",
                instance = self.store.read(cx).instance(id).map(|i| i.instance.name.clone()).unwrap_or_default()
            ),
            None => fl!("app-screenshots-selection-global-export-filename"),
        };
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/"));
        let path = cx.prompt_for_new_path(&home, Some(&name));
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(path))) = path.await else { return };
            let _ = this.update(cx, |this, cx| {
                let task = crate::backend::run(async move { theseus::instance::export_screenshots(&keys, path).await });
                this.run_bulk(task, false, cx);
            });
        })
        .detach();
    }

    fn create_group(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let existing: HashSet<String> = self.groups.iter().map(|g| g.name.trim().to_lowercase()).collect();
        let mut n = self.groups.len() + 1;
        while existing.contains(&fl!("grouping-default-name", number = n).to_lowercase()) {
            n += 1;
        }
        let name = fl!("grouping-default-name", number = n);
        let ids: Vec<String> = self.selected_shots().into_iter().map(|s| s.id).collect();
        self.busy = true;
        let task = crate::backend::run(async move { theseus::instance::create_screenshot_group(name, ids).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = false;
                match result {
                    Ok(group) => {
                        this.selected.clear();
                        this.set_prefs(|p| p.group = GroupBy::Custom, cx);
                        this.groups.retain(|g| g.id != group.id);
                        this.groups.insert(0, group.clone());
                        this.start_title_edit(&group, window, cx);
                    }
                    Err(error) => show_error(&error, cx),
                }
                this.reload(cx);
            });
        })
        .detach();
    }

    /// `InlineEditableText.startEditing`: focuses an in-place field with the name selected.
    fn start_title_edit(&mut self, group: &ScreenshotGroup, window: &mut Window, cx: &mut Context<Self>) {
        if self.editing.as_ref().is_some_and(|e| e.group_id == group.id) {
            return;
        }
        let input = cx.new(|cx| {
            let mut input = TextInput::new("", cx);
            input.set_text(group.name.clone(), cx);
            input.select_text(cx);
            input
        });
        let changed = cx.subscribe(&input, |this, _, event: &InputEvent, cx| match event {
            InputEvent::Submit => this.apply_title(None, cx),
            InputEvent::Changed => cx.notify(),
        });
        let focus = gpui::Focusable::focus_handle(input.read(cx), cx);
        window.focus(&focus, cx);
        let blur = cx.on_blur(&focus, window, |this, window, cx| this.apply_title(Some(window), cx));
        self.editing = Some(TitleEdit {
            group_id: group.id.clone(),
            original: group.name.clone(),
            input,
            invalid: false,
            saving: false,
            _subscriptions: vec![changed, blur],
        });
        cx.notify();
    }

    fn cancel_title_edit(&mut self, cx: &mut Context<Self>) {
        if self.editing.as_ref().is_some_and(|e| !e.saving) {
            self.editing = None;
            cx.notify();
        }
    }

    /// `applyValue`: an unchanged name just closes the field; an invalid or rejected one keeps
    /// it open with a red underline.
    fn apply_title(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>) {
        let Some(edit) = &mut self.editing else { return };
        if edit.saving {
            return;
        }
        let name = edit.input.read(cx).text().trim().to_string();
        if name == edit.original {
            self.editing = None;
            cx.notify();
            return;
        }
        if name.is_empty() || name.chars().count() > MAX_GROUP_NAME_LENGTH {
            edit.invalid = true;
            if let Some(window) = window {
                let focus = gpui::Focusable::focus_handle(edit.input.read(cx), cx);
                window.focus(&focus, cx);
            }
            cx.notify();
            return;
        }
        edit.saving = true;
        edit.invalid = false;
        let id = edit.group_id.clone();
        let task = crate::backend::run(async move { theseus::instance::rename_screenshot_group(id, name).await });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(group) => {
                        if let Some(existing) = this.groups.iter_mut().find(|g| g.id == group.id) {
                            *existing = group;
                        }
                        this.editing = None;
                    }
                    Err(_) => {
                        if let Some(edit) = &mut this.editing {
                            edit.saving = false;
                            edit.invalid = true;
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `handleDragStart`: dragging a selected card takes the whole selection along.
    fn begin_drag(&mut self, keys: Vec<ScreenshotKey>, cx: &mut Context<Self>) {
        self.drag = Some(keys);
        self.drop_group = None;
        cx.notify();
    }

    fn dragged_shots(&self) -> Vec<InstanceScreenshot> {
        let Some(keys) = &self.drag else { return Vec::new() };
        keys.iter().filter_map(|k| self.shots.iter().find(|s| key_of(s) == *k).cloned()).collect()
    }

    /// `canDropScreenshotsOnGroup`: only where at least one dragged screenshot would move.
    fn can_drop_on(&self, group: &Group) -> bool {
        let dragged = self.dragged_shots();
        match self.prefs.group {
            GroupBy::Custom => {
                let target = group.custom_id.as_deref();
                dragged.iter().any(|s| s.group_id.as_deref() != target)
            }
            GroupBy::Instance => group
                .id
                .strip_prefix("instance:")
                .is_some_and(|target| dragged.iter().any(|s| s.instance_id != target)),
            _ => false,
        }
    }

    /// `handleDragOver`, plus the delayed opening of a collapsed group under the pointer.
    fn set_drop_group(&mut self, id: Option<String>, cx: &mut Context<Self>) {
        if self.drop_group == id {
            return;
        }
        self.drop_group = id.clone();
        self.hover_open_generation += 1;
        let generation = self.hover_open_generation;
        cx.notify();
        let Some(id) = id.filter(|id| self.collapsed.contains(id)) else { return };
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(GROUP_HOVER_OPEN_DELAY).await;
            let _ = this.update(cx, |this, cx| {
                if this.hover_open_generation == generation && this.drop_group.as_deref() == Some(id.as_str()) {
                    this.collapsed.remove(&id);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// `handleDragEnd`: assigns the custom group, or moves the files to the target instance.
    fn drop_on(&mut self, group_id: Option<String>, cx: &mut Context<Self>) {
        let dragged = self.dragged_shots();
        let target = group_id.and_then(|id| {
            let searching = !self.search.read(cx).text().trim().is_empty();
            let list = self.filtered(cx);
            self.grouped(&list, searching).into_iter().find(|g| g.id == id)
        });
        let allowed = target.as_ref().is_some_and(|group| self.can_drop_on(group));
        self.end_drag(cx);
        let Some(group) = target.filter(|_| allowed) else { return };
        match self.prefs.group {
            GroupBy::Custom => {
                let updates: Vec<_> = dragged
                    .into_iter()
                    .filter(|s| s.group_id != group.custom_id)
                    .map(|s| theseus::instance::ScreenshotGroupMembershipUpdate {
                        screenshot_id: s.id,
                        group_id: group.custom_id.clone(),
                    })
                    .collect();
                let task = crate::backend::run(async move { theseus::instance::set_screenshot_group_memberships(updates).await });
                self.run_bulk(task, true, cx);
            }
            GroupBy::Instance => {
                let Some(target) = group.id.strip_prefix("instance:").map(str::to_string) else { return };
                let keys: Vec<_> = dragged.iter().filter(|s| s.instance_id != target).map(key_of).collect();
                let task = crate::backend::run(async move {
                    theseus::instance::move_screenshots(&keys, &target).await?;
                    Ok(())
                });
                self.run_bulk(task, true, cx);
            }
            _ => {}
        }
    }

    fn end_drag(&mut self, cx: &mut Context<Self>) {
        if self.drag.take().is_some() | self.drop_group.take().is_some() {
            self.hover_open_generation += 1;
            cx.notify();
        }
    }

    fn ungroup_selected(&mut self, cx: &mut Context<Self>) {
        let updates = self
            .selected_shots()
            .into_iter()
            .filter(|s| s.group_id.is_some())
            .map(|s| theseus::instance::ScreenshotGroupMembershipUpdate { screenshot_id: s.id, group_id: None })
            .collect();
        let task = crate::backend::run(async move { theseus::instance::set_screenshot_group_memberships(updates).await });
        self.run_bulk(task, true, cx);
    }

    fn delete_group(&mut self, id: String, cx: &mut Context<Self>) {
        let page = cx.weak_entity();
        let modal = cx.new(|_| super::placeholder::ConfirmModal {
            title: fl!("external-files-permissions-card-remove-group").into(),
            body: fl!("app-screenshots-group-delete-description").into(),
            confirm: fl!("app-settings-game-options-keybind-key-delete").into(),
            on_confirm: Box::new(move |_, cx| {
                let id = id.clone();
                let _ = page.update(cx, |page, cx| {
                    let task = crate::backend::run(async move { theseus::instance::delete_screenshot_group(id).await });
                    page.run_bulk(task, false, cx);
                });
            }),
        });
        open_modal(modal, cx);
    }

    fn open_viewer(&mut self, shot: &InstanceScreenshot, cx: &mut Context<Self>) -> Option<Entity<viewer::Viewer>> {
        let list = self.filtered(cx);
        let index = list.iter().position(|s| key_of(s) == key_of(shot))?;
        let page = cx.entity();
        let global = self.global();
        let viewer = cx.new(|cx| viewer::Viewer::new(page, list, index, global, cx));
        open_modal(viewer.clone(), cx);
        Some(viewer)
    }

    /// `editScreenshot`: the viewer opened straight into edit mode.
    fn open_editor(&mut self, shot: &InstanceScreenshot, cx: &mut Context<Self>) {
        crate::ui::close_menu(cx);
        if let Some(viewer) = self.open_viewer(shot, cx) {
            viewer.update(cx, |viewer, cx| viewer.edit(true, cx));
        }
    }

    /// `saveEditMutation.onSuccess`: reload, then reveal and highlight the saved screenshot.
    pub(super) fn edit_saved(&mut self, saved: &InstanceScreenshot, cx: &mut Context<Self>) {
        cx.remove_asset::<gpui::ImgResourceLoader>(&gpui::Resource::Path(saved.path.clone().into()));
        self.highlighted = Some(key_of(saved));
        self.highlight_generation += 1;
        self.reveal_pending = true;
        self.reveal_bounds.set(None);
        let generation = self.highlight_generation;
        self.reload(cx);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(2400)).await;
            let _ = this.update(cx, |this, cx| {
                if this.highlight_generation == generation {
                    this.highlighted = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn more_menu(&mut self, shot: &InstanceScreenshot, position: gpui::Point<gpui::Pixels>, context: bool, cx: &mut Context<Self>) {
        let weak = cx.weak_entity();
        let mut items = Vec::new();
        if context {
            let (w, s) = (weak.clone(), shot.clone());
            items.push(
                MenuItem::new(fl!("app-screenshots-edit"), move |_, cx| {
                    let _ = w.update(cx, |this, cx| this.open_editor(&s, cx));
                })
                .icon("edit"),
            );
            let (w, s) = (weak.clone(), shot.clone());
            items.push(
                MenuItem::new(fl!("app-screenshots-copy"), move |_, cx| {
                    let _ = w.update(cx, |this, cx| this.copy(&s, cx));
                })
                .icon("clipboard-copy"),
            );
        }
        let s = shot.clone();
        items.push(MenuItem::new(fl!("app-screenshots-show-in-folder"), move |_, _| Self::show_in_folder(&s)).icon("folder-open"));
        if self.global() {
            let id = shot.instance_id.clone();
            let icon = self.store.read(cx).instance(&id).and_then(|i| i.instance.icon_path.clone());
            items.push(
                MenuItem::new(fl!("app-screenshots-go-to-instance"), move |_, cx| {
                    crate::shell::navigate(Route::Instance { id: id.clone(), tab: InstanceTab::Content }, cx)
                })
                .avatar(AvatarSource::from_icon(icon.as_deref()), px(16.), false),
            );
        }
        items.push(MenuItem::Divider);
        let (w, s) = (weak, shot.clone());
        items.push(
            MenuItem::new(fl!("app-settings-game-options-keybind-key-delete"), move |_, cx| {
                let _ = w.update(cx, |this, cx| this.request_delete(s.clone(), None, cx));
            })
            .icon("trash")
            .tone(|t| t.red),
        );
        open_menu(position, Anchor::TopLeft, items, cx);
    }
}

impl ScreenshotsPage {
    fn sort_menu(&self, event: &ClickEvent, cx: &mut Context<Self>) {
        let weak = cx.weak_entity();
        let field_item = |label: String, field: SortField| {
            let weak = weak.clone();
            MenuItem::new(label, move |_, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.set_prefs(
                        |p| {
                            if p.sort != field {
                                p.sort = field;
                                p.ascending = field == SortField::Name;
                            }
                        },
                        cx,
                    )
                });
            })
            .checked(self.prefs.sort == field)
        };
        let mut items = vec![field_item(fl!("app-screenshots-sort-date"), SortField::Date), field_item(fl!("files-table-header-name"), SortField::Name), MenuItem::Divider];
        let (first, second) = match self.prefs.sort {
            SortField::Name => (("A-Z".to_string(), true), ("Z-A".to_string(), false)),
            SortField::Date => ((fl!("content-page-layout-sort-direction-date-descending"), false), (fl!("content-page-layout-sort-direction-date-ascending"), true)),
        };
        for (label, ascending) in [first, second] {
            let weak = weak.clone();
            items.push(
                MenuItem::new(label, move |_, cx| {
                    let _ = weak.update(cx, |this, cx| this.set_prefs(|p| p.ascending = ascending, cx));
                })
                .checked(self.prefs.ascending == ascending),
            );
        }
        open_menu(event.position(), Anchor::TopRight, items, cx);
    }

    fn group_menu(&self, event: &ClickEvent, cx: &mut Context<Self>) {
        let weak = cx.weak_entity();
        let options: Vec<GroupBy> = [GroupBy::None, GroupBy::Custom, GroupBy::Instance, GroupBy::Date]
            .into_iter()
            .filter(|g| *g != GroupBy::Instance || self.global())
            .collect();
        let items = options
            .into_iter()
            .map(|option| {
                let weak = weak.clone();
                MenuItem::new(option.label(), move |_, cx| {
                    let _ = weak.update(cx, |this, cx| this.set_prefs(|p| p.group = option, cx));
                })
                .checked(self.prefs.group == option)
            })
            .collect();
        open_menu(event.position(), Anchor::TopRight, items, cx);
    }

    fn toolbar(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme().clone();
        let count = self.shots.len();
        self.search.update(cx, |input, _| {
            input.set_placeholder(fl!("app-screenshots-search-placeholder", count = count))
        });
        let (sort_label, sort_icon) = match (self.prefs.sort, self.prefs.ascending) {
            (SortField::Date, false) => (fl!("app-screenshots-sort-date"), "clock-arrow-down"),
            (SortField::Date, true) => (fl!("app-screenshots-sort-date"), "clock-arrow-up"),
            (SortField::Name, true) => (fl!("files-table-header-name"), "arrow-down-a-z"),
            (SortField::Name, false) => (fl!("files-table-header-name"), "arrow-up-z-a"),
        };
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .when(self.show_heading, |el| {
                        el.child(div().text_2xl_tw().font_weight(FontWeight::SEMIBOLD).text_color(t.contrast).child(fl!("app-screenshots-heading")))
                    })
                    .child(div().flex_1())
                    .child(
                        div().when(self.show_heading, |el| el.my(px(-4.))).child(
                            Button::new("screenshots-new-group")
                                .label(fl!("grouping-new-group"))
                                .icon("square-plus")
                                .kind(ButtonKind::Outlined(None))
                                .size(ButtonSize::Lg)
                                .on_click(cx.listener(|this, _, window, cx| this.create_group(window, cx))),
                        ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().flex_1().min_w(px(192.)).child(InputFrame::new(&self.search).icon("search").medium()))
                    .child(
                        Button::new("screenshots-sort")
                            .label(sort_label)
                            .icon(sort_icon)
                            .trailing_icon("chevrons-up-down")
                            .size(ButtonSize::Lg)
                            .on_click(cx.listener(|this, event, _, cx| this.sort_menu(event, cx))),
                    )
                    .child(
                        Button::new("screenshots-group")
                            .label(self.prefs.group.label())
                            .icon("list-tree")
                            .trailing_icon("chevrons-up-down")
                            .size(ButtonSize::Lg)
                            .on_click(cx.listener(|this, event, _, cx| this.group_menu(event, cx))),
                    ),
            )
            .into_any_element()
    }

    fn card(&self, shot: &InstanceScreenshot, width: gpui::Pixels, show_instance: bool, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme().clone();
        let key = key_of(shot);
        let selected = self.selected.contains(&key);
        let selection_active = !self.selected.is_empty();
        let copied = self.copied.contains(&key);
        let group: SharedString = format!("shot-{}-{}", shot.instance_id, shot.file_name).into();
        let height = width * 9. / 16.;
        let subtitle = if show_instance {
            shot.instance_name.clone()
        } else {
            crate::i18n::format_date(shot.created_at, crate::i18n::DateStyle::MediumWithTime)
        };
        let (s1, s2, s3, s4, s5, s6) = (shot.clone(), shot.clone(), shot.clone(), shot.clone(), shot.clone(), shot.clone());
        let highlighted = self.highlighted.as_ref() == Some(&key);
        let can_drag = self.prefs.group == GroupBy::Custom || (self.global() && self.prefs.group == GroupBy::Instance);
        let dragged = self.drag.as_ref().is_some_and(|keys| keys.contains(&key));
        div()
            .id(group.clone())
            .group(group.clone())
            .relative()
            .flex_none()
            .w(width)
            .h(height)
            .when(can_drag, |el| {
                let mut keys = vec![key.clone()];
                if selected {
                    keys.extend(self.selected_shots().iter().map(key_of).filter(|k| *k != key));
                }
                let page = cx.weak_entity();
                let path = shot.path.clone();
                el.cursor(gpui::CursorStyle::OpenHand).on_drag(DraggedShots(keys), move |dragged, _, _, cx| {
                    let keys = dragged.0.clone();
                    let count = keys.len();
                    let _ = page.update(cx, |this, cx| this.begin_drag(keys, cx));
                    cx.new(|_| ShotDragPreview { path: path.clone(), width, count })
                })
            })
            .when(dragged, |el| el.opacity(0.5))
            .rounded(px(12.))
            .overflow_hidden()
            .border_1()
            .border_color(if highlighted {
                t.brand
            } else if selected {
                t.contrast
            } else {
                t.surface_5
            })
            .bg(t.surface_4)
            .shadow(vec![gpui::BoxShadow::new(px(0.), px(1.), gpui::hsla(0., 0., 0., 0.05)).blur_radius(px(2.))])
            .when(highlighted, |el| {
                el.shadow(vec![gpui::BoxShadow::new(px(0.), px(0.), t.brand).spread_radius(px(2.))])
            })
            .when(!can_drag, |el| el.cursor_pointer())
            .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                if !this.selected.is_empty() || event.modifiers().shift {
                    this.toggle_selected(&s1, cx);
                } else {
                    this.open_viewer(&s1, cx);
                }
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.more_menu(&s2, event.position, true, cx);
                }),
            )
            .child(img(shot.path.clone()).absolute().inset_0().size_full().object_fit(ObjectFit::Cover))
            .when(highlighted, |el| {
                let cell = self.reveal_bounds.clone();
                el.child(
                    gpui::canvas(move |bounds, _, _| cell.set(Some(bounds)), |_, _, _, _| {})
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full(),
                )
            })
            .when(selected, |el| el.child(div().absolute().inset_0().bg(gpui::hsla(0., 0., 1., 0.06))))
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .pt(px(120.).min(height))
                    .p(px(12.))
                    .flex()
                    .items_end()
                    .justify_between()
                    .gap(px(8.))
                    .bg(linear_gradient(0., linear_color_stop(t.surface_1, 0.), linear_color_stop(gpui::transparent_black(), 1.)))
                    .opacity(0.)
                    .group_hover(group.clone(), |s| s.opacity(1.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .min_w_0()
                            .child(
                                div()
                                    .text_sm_tw()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(t.contrast)
                                    .truncate()
                                    .child(shot.file_name.clone()),
                            )
                            .child(div().text_xs_tw().text_color(t.secondary).truncate().child(subtitle)),
                    )
                    .when(!selection_active, |el| {
                        el.child(
                            div()
                                .flex()
                                .flex_none()
                                .gap(px(4.))
                                .child(
                                    Button::icon_button(SharedString::from(format!("{group}-edit")), "edit", &fl!("app-screenshots-edit"))
                                        .kind(ButtonKind::Base)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.open_editor(&s6, cx);
                                        })),
                                )
                                .child(
                                    Button::icon_button(
                                        SharedString::from(format!("{group}-copy")),
                                        if copied { "check" } else { "clipboard-copy" },
                                        &if copied { fl!("app-screenshots-copied") } else { fl!("app-screenshots-copy") },
                                    )
                                    .kind(ButtonKind::Base)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.copy(&s3, cx);
                                    })),
                                )
                                .child(
                                    Button::icon_button(SharedString::from(format!("{group}-more")), "more-horizontal", &fl!("app-screenshots-more-actions"))
                                        .kind(ButtonKind::Base)
                                        .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                                            cx.stop_propagation();
                                            this.more_menu(&s4, event.position(), false, cx);
                                        })),
                                ),
                        )
                    }),
            )
            .child(
                div()
                    .id(SharedString::from(format!("{group}-select")))
                    .absolute()
                    .top_0()
                    .right(px(2.))
                    .size(px(50.))
                    .pt(px(16.))
                    .flex()
                    .justify_center()
                    .tooltip_text(format!("{} {}", if selected { fl!("labrys-screenshots-deselect").to_string() } else { fl!("app-java-detection-select") }, shot.file_name))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.toggle_selected(&s5, cx);
                    }))
                    .child(
                        div()
                            .size(px(24.))
                            .rounded_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .map(|el| {
                                if selected {
                                    el.bg(t.contrast).child(icon_sized("check", px(16.), t.surface_1))
                                } else {
                                    el.border_2().border_color(t.base).opacity(0.).group_hover(group.clone(), |s| s.opacity(1.))
                                }
                            }),
                    ),
            )
            .map(|card| {
                if highlighted {
                    // `animate-pulse`: opacity 1 → 0.5 → 1 every 2s.
                    card.with_animation(
                        SharedString::from(format!("{group}-pulse")),
                        gpui::Animation::new(std::time::Duration::from_secs(2)).repeat(),
                        |card, delta| card.opacity(1. - 0.5 * (delta * std::f32::consts::PI).sin()),
                    )
                    .into_any_element()
                } else {
                    card.into_any_element()
                }
            })
    }

    fn section(&self, group: &Group, width: gpui::Pixels, cols: usize, searching: bool, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme().clone();
        let hide_header = self.prefs.group == GroupBy::None;
        let open = hide_header || searching || !self.collapsed.contains(&group.id);
        let card_width = (width - px(12.) * (cols as f32 - 1.)) / cols as f32;
        let show_instance = self.global() && self.prefs.group != GroupBy::Instance;
        let cards: Vec<AnyElement> =
            if open { group.shots.iter().map(|s| self.card(s, card_width, show_instance, cx)).collect() } else { Vec::new() };
        let id = group.id.clone();
        let header_group: SharedString = format!("shots-header-{}", group.id).into();
        let custom = group.custom_id.clone().and_then(|id| self.groups.iter().find(|g| g.id == id).cloned());
        let editing = self.editing.as_ref().filter(|e| Some(&e.group_id) == group.custom_id.as_ref());
        let drop_target = matches!(self.prefs.group, GroupBy::Custom | GroupBy::Instance);
        let show_outline = self.drop_group.as_deref() == Some(group.id.as_str()) && self.can_drop_on(group);

        let title: AnyElement = match editing {
            // `InlineEditableText` while editing: the field sizes to its text, underlined in
            // contrast (red when the name is rejected), on the header's bottom edge.
            Some(edit) => {
                let text = edit.input.read(cx).text().to_string();
                div()
                    .id(SharedString::from(format!("{header_group}-title-edit")))
                    .relative()
                    .h(px(40.))
                    .min_w(px(12.))
                    .max_w(px(384.))
                    .flex()
                    .items_center()
                    .border_b_1()
                    .border_color(if edit.invalid { t.red } else { t.contrast })
                    .text_base_tw()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.base)
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .on_action(cx.listener(|this, _: &crate::ui::Dismiss, _, cx| this.cancel_title_edit(cx)))
                    .child(
                        div()
                            .whitespace_nowrap()
                            .text_color(gpui::transparent_black())
                            .child(if text.is_empty() { " ".to_string() } else { text }),
                    )
                    .child(div().absolute().inset_0().flex().items_center().child(edit.input.clone()))
                    .into_any_element()
            }
            None => div()
                .text_base_tw()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(t.base)
                .truncate()
                .group_hover(header_group.clone(), |s| s.text_color(t.contrast))
                .child(group.title.clone())
                .into_any_element(),
        };

        let drop_id = group.id.clone();
        let over_id = group.id.clone();
        div()
            .id(SharedString::from(format!("shots-group-{}", group.id)))
            .relative()
            .flex()
            .flex_col()
            .w_full()
            .pb(px(12.))
            .when(drop_target, |el| {
                el.on_drag_move(cx.listener(move |this, event: &gpui::DragMoveEvent<DraggedShots>, _, cx| {
                    let inside = event.bounds.contains(&event.event.position);
                    if inside {
                        this.set_drop_group(Some(over_id.clone()), cx);
                    } else if this.drop_group.as_deref() == Some(over_id.as_str()) {
                        this.set_drop_group(None, cx);
                    }
                }))
                .on_drop(cx.listener(move |this, _: &DraggedShots, _, cx| this.drop_on(Some(drop_id.clone()), cx)))
            })
            .when(show_outline, |el| {
                el.child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left(px(-8.))
                        .right(px(-8.))
                        .rounded(px(12.))
                        .border_2()
                        .border_dashed()
                        .border_color(t.contrast)
                        .opacity(0.4),
                )
            })
            .when(!hide_header, |el| {
                el.child(
                    div()
                        .id(header_group.clone())
                        .group(header_group.clone())
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .h(px(40.))
                        .border_b_1()
                        .border_color(t.surface_5)
                        .child(
                            div()
                                .id(SharedString::from(format!("{header_group}-toggle")))
                                .flex()
                                .min_w_0()
                                .items_center()
                                .gap(px(8.))
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if !this.collapsed.remove(&id) {
                                        this.collapsed.insert(id.clone());
                                    }
                                    cx.notify();
                                }))
                                .child(
                                    icon_sized(if open { "chevron-up" } else { "chevron-down" }, px(20.), t.secondary)
                                        .group_hover(header_group.clone(), |s| s.text_color(t.base)),
                                )
                                .child(title)
                                .when(!group.shots.is_empty(), |el| {
                                    el.child(
                                        div()
                                            .flex_none()
                                            .px(px(8.))
                                            .rounded_full()
                                            .border_1()
                                            .border_color(t.surface_3)
                                            .bg(t.surface_2)
                                            .text_sm_tw()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(t.base)
                                            .child(group.shots.len().to_string()),
                                    )
                                }),
                        )
                        .child(div().flex_1())
                        .when_some(custom, |el, custom| {
                            let (rename, delete) = (custom.clone(), custom.id.clone());
                            el.child(
                                div()
                                    .flex()
                                    .opacity(0.)
                                    .group_hover(header_group.clone(), |s| s.opacity(1.))
                                    .child(
                                        Button::icon_button(SharedString::from(format!("{header_group}-edit")), "edit", &fl!("app-screenshots-group-edit"))
                                            .kind(ButtonKind::Quiet(None))
                                            .size(ButtonSize::Sm)
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                cx.stop_propagation();
                                                this.start_title_edit(&rename, window, cx)
                                            })),
                                    )
                                    .child(
                                        Button::icon_button(SharedString::from(format!("{header_group}-delete")), "trash", &fl!("external-files-permissions-card-remove-group"))
                                            .kind(ButtonKind::Quiet(None))
                                            .size(ButtonSize::Sm)
                                            .on_click(cx.listener(move |this, _, _, cx| this.delete_group(delete.clone(), cx))),
                                    ),
                            )
                        }),
                )
            })
            .when(open && cards.is_empty() && group.custom_id.is_some(), |el| {
                el.child(
                    div()
                        .mt(px(10.))
                        .min_h(px(45.))
                        .pl(px(2.))
                        .pt(px(4.))
                        .text_base_tw()
                        .text_color(t.secondary)
                        .opacity(0.8)
                        .child(fl!("app-screenshots-group-empty")),
                )
            })
            .when(open && !cards.is_empty(), |el| {
                el.child(div().when(!hide_header, |el| el.mt(px(10.))).flex().flex_wrap().gap(px(12.)).children(cards))
            })
            .into_any_element()
    }

    fn selection_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme().clone();
        let count = self.selected.len();
        let grouped = self.selected_shots().iter().any(|s| s.group_id.is_some());
        let busy = self.busy;
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .p(px(8.))
            .pl(px(16.))
            .rounded(px(20.))
            .border_1()
            .border_color(t.surface_5)
            .bg(t.surface_3)
            .shadow(vec![gpui::BoxShadow::new(px(0.), px(16.), gpui::hsla(0., 0., 0., 0.32)).blur_radius(px(48.))])
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.contrast)
                    .child(fl!("content-selection-bar-selected-count-simple", count = count)),
            )
            .child(
                Button::new("selection-clear")
                    .label(fl!("filter-bar-clear"))
                    .kind(ButtonKind::Quiet(None))
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.selected.clear();
                        cx.notify();
                    })),
            )
            .child(div().w(px(32.)))
            .child(
                Button::new("selection-group")
                    .label(fl!("grouping-group"))
                    .icon("square-plus")
                    .kind(ButtonKind::Quiet(None))
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, window, cx| this.create_group(window, cx))),
            )
            .when(grouped, |el| {
                el.child(
                    Button::new("selection-ungroup")
                        .label(fl!("grouping-ungroup"))
                        .icon("minus")
                        .kind(ButtonKind::Quiet(None))
                        .disabled(busy)
                        .on_click(cx.listener(|this, _, _, cx| this.ungroup_selected(cx))),
                )
            })
            .child(
                Button::new("selection-export")
                    .label(fl!("app-screenshots-selection-export-zip"))
                    .icon("file-archive")
                    .kind(ButtonKind::Quiet(None))
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, _, cx| this.export_selected(cx))),
            )
            .child(div().w(px(1.)).h(px(24.)).bg(t.surface_5))
            .child(
                Button::new("selection-delete")
                    .label(fl!("app-settings-game-options-keybind-key-delete"))
                    .icon("trash")
                    .kind(ButtonKind::QuietFilled(ButtonColor::Red))
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, _, cx| this.delete_selected(cx))),
            )
            .into_any_element()
    }
}

impl Render for ScreenshotsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.drag.is_some() && !cx.has_active_drag() {
            self.end_drag(cx);
        }
        let viewport = window.viewport_size();
        let width = viewport.width - crate::shell::NAV_WIDTH - crate::shell::sidebar_width() - crate::ui::PAGE_GUTTER - px(48.);
        let cols = if viewport.width >= px(1536.) {
            4
        } else if viewport.width >= px(640.) {
            2
        } else {
            1
        };
        let searching = !self.search.read(cx).text().trim().is_empty();
        let list = self.filtered(cx);
        let groups = self.grouped(&list, searching);
        let has_shots = !self.shots.is_empty();

        let body: AnyElement = if let Some(error) = self.error.clone() {
            empty_state(
                "image-off",
                &fl!("app-screenshots-error-heading"),
                &error,
                vec![
                    Button::new("screenshots-retry")
                        .label(fl!("servers-play-retry"))
                        .kind(ButtonKind::Outlined(None))
                        .on_click(cx.listener(|this, _, _, cx| this.reload(cx)))
                        .into_any_element(),
                ],
                cx,
            )
        } else if !self.loaded {
            div().into_any_element()
        } else if !has_shots {
            empty_state(
                "camera",
                &fl!("app-screenshots-empty-heading"),
                &fl!("app-screenshots-empty-description"),
                Vec::new(),
                cx,
            )
        } else if list.is_empty() {
            empty_state(
                "filter-x",
                &fl!("app-screenshots-no-results-heading"),
                &fl!("app-screenshots-no-results-description"),
                Vec::new(),
                cx,
            )
        } else {
            let sections: Vec<AnyElement> = groups.iter().map(|g| self.section(g, width, cols, searching, cx)).collect();
            div().flex().flex_col().children(sections).into_any_element()
        };

        if self.reveal_pending {
            match self.reveal_bounds.get() {
                // Centre the card in the grid's viewport, as `scrollTo({ top })` does.
                Some(card) => {
                    let viewport = self.scroll.bounds();
                    let offset = self.scroll.offset();
                    let max = self.scroll.max_offset();
                    let delta = card.center().y - viewport.center().y;
                    let y = (offset.y - delta).clamp(-max.y, px(0.));
                    self.scroll.set_offset(gpui::point(offset.x, y));
                    self.reveal_pending = false;
                }
                None => window.request_animation_frame(),
            }
        }
        let toolbar = has_shots.then(|| self.toolbar(cx));
        let selection = (!self.selected.is_empty()).then(|| self.selection_bar(cx));
        div()
            .relative()
            .size_full()
            .on_drop(cx.listener(|this, _: &DraggedShots, _, cx| this.end_drag(cx)))
            .child(crate::ui::with_scrollbar(
                div()
                    .id("screenshots-scroll")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .child(
                        div()
                            .p(px(24.))
                            .pb(px(if selection.is_some() { 96. } else { 24. }))
                            .flex()
                            .flex_col()
                            .gap(px(16.))
                            .when(!has_shots && self.loaded, |el| el.min_h(viewport.height - px(70.)).justify_center().pb(viewport.height * 0.2))
                            .children(toolbar)
                            .child(body),
                    ),
                "screenshots-scrollbar",
                Some(&self.scroll),
                // The instance tab sits inside the instance page, which already has the page gutter.
                if self.instance_id.is_none() { crate::ui::ScrollbarStyle::Page } else { crate::ui::ScrollbarStyle::Native },
                window,
                cx,
            ))
            .when_some(selection, |el, bar| {
                el.child(div().absolute().left_0().right_0().bottom(px(24.)).flex().justify_center().child(bar))
            })
    }
}
