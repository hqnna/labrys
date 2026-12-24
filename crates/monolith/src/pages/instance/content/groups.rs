//! Content groups for the Content tab (`use-content-grouping.ts`, `content-derived-groups.ts`,
//! `ContentGroupHeader.vue`, `ConfirmDeleteGroupModal.vue`).
//!
//! The groups themselves live in theseus (`instance_*_content_group*`); the group-by mode and the
//! collapsed sections are view state the original keeps in localStorage per instance
//! (`content-group-by:<id>`, `content-collapsed-groups:<id>`), stored here in a JSON file.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use gpui::{
    App, Context, FontWeight, IntoElement, ParentElement, Render, SharedString, Styled, Window, div,
    prelude::FluentBuilder as _, px,
};
use serde::{Deserialize, Serialize};
use theseus::prelude::{ContentItem, ProjectType};

use crate::theme::ActiveTheme as _;
use crate::ui::{Avatar, AvatarSource, Button, ButtonColor, ButtonKind, ModalFrame, TextSize as _, close_modal};

pub const UNGROUPED: &str = "ungrouped";
pub const MAX_NAME_LENGTH: usize = 256;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GroupBy {
    None,
    Custom,
    Environment,
}

impl GroupBy {
    pub const ALL: [Self; 3] = [Self::None, Self::Custom, Self::Environment];

    pub fn label(self) -> String {
        match self {
            Self::None => fl!("grouping-none"),
            Self::Custom => fl!("content-page-layout-group-by-custom"),
            Self::Environment => fl!("content-metadata-filter-environment"),
        }
    }
}

/// The content type string theseus stores groups under (the frontend's `ContentType`).
pub fn content_type(t: ProjectType) -> &'static str {
    match t {
        ProjectType::Mod => "mod",
        ProjectType::ResourcePack => "resourcepack",
        ProjectType::DataPack => "datapack",
        ProjectType::ShaderPack => "shader",
    }
}

/// `supportsType`: resource packs can't be grouped (their order matters).
pub fn supports(t: ProjectType) -> bool {
    t != ProjectType::ResourcePack
}

/// `getContentGroupItemKey`.
pub fn item_key(item: &ContentItem) -> String {
    match &item.project {
        Some(project) => format!("project:{}", project.id),
        None => {
            let name = &item.file_name;
            let trimmed = if name.to_lowercase().ends_with(".disabled") { &name[..name.len() - 9] } else { name };
            format!("file:{trimmed}")
        }
    }
}

/// `getEnvironmentFilterValue`, in `ENVIRONMENT_FILTER_VALUES` order.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Env {
    Client,
    Server,
    ClientAndServer,
    Singleplayer,
}

impl Env {
    pub const ALL: [Self; 4] = [Self::Client, Self::Server, Self::ClientAndServer, Self::Singleplayer];

    fn key(self) -> &'static str {
        match self {
            Self::Client => "client",
            Self::Server => "server",
            Self::ClientAndServer => "client_and_server",
            Self::Singleplayer => "singleplayer",
        }
    }

    fn label(self) -> String {
        match self {
            Self::Client => fl!("project-environment-client-only-title"),
            Self::Server => fl!("project-settings-environment-server_only-title"),
            Self::ClientAndServer => fl!("project-card-environment-client-and-server"),
            Self::Singleplayer => fl!("project-environment-singleplayer-only-title"),
        }
    }
}

pub fn environment_of(item: &ContentItem) -> Option<Env> {
    use theseus::prelude::VersionEnvironment as V;
    match item.environment? {
        V::ClientOnly => Some(Env::Client),
        V::ServerOnly | V::DedicatedServerOnly => Some(Env::Server),
        V::ClientAndServer
        | V::ClientOnlyServerOptional
        | V::ServerOnlyClientOptional
        | V::ClientOrServer
        | V::ClientOrServerPrefersBoth => Some(Env::ClientAndServer),
        V::SingleplayerOnly => Some(Env::Singleplayer),
        V::Unknown => None,
    }
}

pub fn environment_section_id(env: Option<Env>) -> String {
    format!("environment:{}", env.map(Env::key).unwrap_or("unknown"))
}

/// One section of the grouped table.
pub struct Section<'a> {
    pub id: String,
    /// The custom group backing this section (`None` for Ungrouped and derived sections).
    pub group_id: Option<String>,
    pub name: String,
    pub items: Vec<&'a ContentItem>,
}

/// `buildDerivedSections('environment', …)`.
pub fn environment_sections<'a>(items: &[&'a ContentItem]) -> Vec<Section<'a>> {
    let mut by_env: HashMap<Option<Env>, Vec<&'a ContentItem>> = HashMap::new();
    for item in items {
        by_env.entry(environment_of(item)).or_default().push(item);
    }
    Env::ALL
        .into_iter()
        .map(Some)
        .chain([None])
        .filter_map(|env| {
            let items = by_env.remove(&env)?;
            Some(Section {
                id: environment_section_id(env),
                group_id: None,
                name: env.map(Env::label).unwrap_or_else(|| fl!("project-environment-unknown-title").to_string()),
                items,
            })
        })
        .collect()
}

#[derive(Default, Serialize, Deserialize)]
struct ViewFile {
    #[serde(default)]
    group_by: HashMap<String, HashMap<String, GroupBy>>,
    #[serde(default)]
    collapsed: HashMap<String, HashSet<String>>,
}

fn view_file() -> Option<PathBuf> {
    Some(dirs::config_dir()?.join("monolith").join("content-view.json"))
}

fn read_file() -> ViewFile {
    view_file()
        .and_then(|path| std::fs::read(path).ok())
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

/// The persisted view state of one instance's Content tab.
#[derive(Default)]
pub struct ViewState {
    /// Group-by mode by content type.
    pub group_by: HashMap<String, GroupBy>,
    /// Collapsed sections, keyed `<type>:<section id>`.
    pub collapsed: HashSet<String>,
}

impl ViewState {
    pub fn load(instance: &str) -> Self {
        let mut file = read_file();
        Self {
            group_by: file.group_by.remove(instance).unwrap_or_default(),
            collapsed: file.collapsed.remove(instance).unwrap_or_default(),
        }
    }

    pub fn save(&self, instance: &str) {
        let Some(path) = view_file() else { return };
        let mut file = read_file();
        file.group_by.insert(instance.to_string(), self.group_by.clone());
        if self.collapsed.is_empty() {
            file.collapsed.remove(instance);
        } else {
            file.collapsed.insert(instance.to_string(), self.collapsed.clone());
        }
        let result = (|| -> anyhow::Result<()> {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(&path, serde_json::to_vec(&file)?)?;
            Ok(())
        })();
        if let Err(error) = result {
            tracing::warn!("Couldn't save the content view state: {error:#}");
        }
    }
}

/// `ConfirmDeleteGroupModal.vue`.
pub struct ConfirmDeleteGroup {
    pub name: String,
    pub on_delete: Box<dyn Fn(&mut App)>,
}

impl Render for ConfirmDeleteGroup {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme();
        ModalFrame::new(fl!("external-files-permissions-card-remove-group"))
            .width(px(500.))
            .child(div().max_w(px(560.)).text_color(t.base).child(format!(
                "Content in \"{}\" will become ungrouped. Nothing will be removed from your instance.",
                self.name
            )))
            .actions(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        Button::new("delete-group-cancel")
                            .label(fl!("app-instance-add-server-cancel"))
                            .icon("x")
                            .kind(ButtonKind::Outlined(None))
                            .on_click(|_, _, cx| close_modal(cx)),
                    )
                    .child(
                        Button::new("delete-group-confirm")
                            .label(fl!("external-files-permissions-card-remove-group"))
                            .icon("trash")
                            .kind(ButtonKind::Colored(ButtonColor::Red))
                            .on_click(cx.listener(|this, _, _, cx| {
                                close_modal(cx);
                                (this.on_delete)(cx);
                            })),
                    ),
            )
    }
}

/// The value carried while rows are dragged between groups.
#[derive(Clone)]
pub struct DraggedRows {
    /// File paths of the dragged rows; the grabbed row first.
    pub paths: Vec<String>,
    pub item: ContentItem,
}

/// `drag-preview.vue`: the grabbed row as a floating card, stacked when several rows move.
pub struct DragPreview {
    pub item: ContentItem,
    pub count: usize,
}

impl Render for DragPreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let item = &self.item;
        let icon = item
            .project
            .as_ref()
            .and_then(|p| p.icon_url.clone())
            .map(|u| AvatarSource::Url(u.into()))
            .or_else(|| {
                item.embedded_metadata
                    .as_ref()
                    .and_then(|m| m.icon_path.clone())
                    .map(|p| AvatarSource::Path(PathBuf::from(p)))
            })
            .unwrap_or(AvatarSource::None);
        let dimmed = !item.enabled;
        let card = |offset: f32| {
            div()
                .absolute()
                .top(px(offset))
                .left(px(offset))
                .w(px(544.))
                .h(px(74.))
                .rounded(px(16.))
                .border_1()
                .border_color(t.surface_5)
                .bg(t.surface_2)
        };
        let version = item
            .version
            .as_ref()
            .map(|v| v.version_number.clone())
            .or_else(|| item.embedded_metadata.as_ref().and_then(|m| m.version.clone()));
        div()
            .font_family(crate::assets::FONT_FAMILY)
            .text_base_tw()
            .relative()
            .w(px(544. + 8.))
            .h(px(74. + 8.))
            .opacity(0.95)
            .when(self.count > 2, |el| el.child(card(8.)))
            .when(self.count > 1, |el| el.child(card(4.)))
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .w(px(544.))
                    .h(px(74.))
                    .flex()
                    .items_center()
                    .gap(px(16.))
                    .px(px(12.))
                    .rounded(px(16.))
                    .border_1()
                    .border_color(t.surface_5)
                    .bg(t.surface_2)
                    .shadow(vec![
                        gpui::BoxShadow::new(px(0.), px(10.), gpui::hsla(0., 0., 0., 0.1)).blur_radius(px(15.)),
                        gpui::BoxShadow::new(px(0.), px(4.), gpui::hsla(0., 0., 0., 0.1)).blur_radius(px(6.)),
                    ])
                    .child(
                        div()
                            .flex()
                            .flex_1()
                            .items_center()
                            .gap(px(12.))
                            .min_w_0()
                            .when(dimmed, |el| el.opacity(0.5))
                            .child(Avatar::new(icon, px(48.)).radius(px(14.)))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.))
                                    .min_w_0()
                                    .child(
                                        div()
                                            .truncate()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(t.contrast)
                                            .child(super::title(item)),
                                    )
                                    .children(item.owner.as_ref().map(|o| {
                                        div().truncate().text_sm_tw().text_color(t.secondary).child(o.name.clone())
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .flex_1()
                            .min_w_0()
                            .when(dimmed, |el| el.opacity(0.5))
                            .children(version.map(|v| {
                                div().truncate().font_weight(FontWeight::SEMIBOLD).text_color(t.contrast).child(v)
                            }))
                            .child(div().truncate().text_color(t.secondary).child(item.file_name.clone())),
                    )
                    .when(self.count > 1, |el| {
                        el.child(
                            div()
                                .absolute()
                                .top(px(-8.))
                                .right(px(-8.))
                                .min_w(px(24.))
                                .h(px(24.))
                                .px(px(6.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded_full()
                                .bg(t.brand)
                                .text_sm_tw()
                                .font_weight(FontWeight::BOLD)
                                .text_color(t.accent_contrast)
                                .child(SharedString::from(self.count.to_string())),
                        )
                    }),
            )
    }
}
