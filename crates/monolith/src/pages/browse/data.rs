//! Tags (shared by Browse and Project pages) and search hits.

use std::sync::Arc;

use chrono::{DateTime, Utc};
use gpui::{App, Context, Global};
use serde::Deserialize;
use theseus::tags::{Category, GameVersion, Loader};

pub struct Tags {
    pub categories: Vec<Category>,
    pub loaders: Vec<Loader>,
    pub game_versions: Vec<GameVersion>,
}

#[derive(Default)]
struct TagCache(Option<Arc<Tags>>);

impl Global for TagCache {}

pub fn tags(cx: &App) -> Option<Arc<Tags>> {
    cx.try_global::<TagCache>().and_then(|c| c.0.clone())
}

/// Loads the tags once and re-renders `cx`'s entity when they arrive.
pub fn request_tags<T: 'static>(cx: &mut Context<T>) {
    if tags(cx).is_some() {
        return;
    }
    let task = crate::backend::run(async {
        Ok(Tags {
            categories: theseus::tags::get_category_tags().await?,
            loaders: theseus::tags::get_loader_tags().await?,
            game_versions: theseus::tags::get_game_version_tags().await?,
        })
    });
    cx.spawn(async move |this, cx| {
        match task.await {
            Ok(tags) => {
                let _ = this.update(cx, |_, cx| {
                    cx.set_global(TagCache(Some(Arc::new(tags))));
                    cx.notify();
                });
            }
            Err(error) => tracing::error!("failed to load tags: {error:#}"),
        }
    })
    .detach();
}

impl Tags {
    pub fn version_tags(&self) -> Vec<crate::ui::GameVersionTag<'_>> {
        self.game_versions
            .iter()
            .map(|v| crate::ui::GameVersionTag { version: &v.version, version_type: &v.version_type, date: &v.date })
            .collect()
    }
}

/// A `/v3/search` hit.
#[derive(Clone, Debug, Deserialize)]
pub struct Hit {
    pub project_id: String,
    pub slug: Option<String>,
    #[serde(default)]
    pub author: String,
    pub organization: Option<String>,
    pub organization_id: Option<String>,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub categories: Vec<String>,
    #[serde(default)]
    pub display_categories: Vec<String>,
    #[serde(default)]
    pub downloads: u64,
    #[serde(default)]
    pub follows: u64,
    pub icon_url: Option<String>,
    pub date_created: Option<DateTime<Utc>>,
    pub date_modified: Option<DateTime<Utc>>,
    #[serde(default)]
    pub loaders: Vec<String>,
    #[serde(default)]
    pub project_loader_fields: serde_json::Map<String, serde_json::Value>,
    #[serde(default)]
    pub minecraft_java_server: Option<serde_json::Value>,
}

impl Hit {
    fn loader_field(&self, field: &str) -> Vec<String> {
        self.project_loader_fields
            .get(field)
            .and_then(|v| v.as_array())
            .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
            .unwrap_or_default()
    }

    /// `tags(displayOnly)` from `results/project.vue`.
    pub fn tags(&self, display_only: bool) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let base = if display_only { &self.display_categories } else { &self.categories };
        for tag in base {
            if !out.contains(tag) {
                out.push(tag.clone());
            }
        }
        for loader in &self.loaders {
            if loader != "mrpack" && !out.contains(loader) {
                out.push(loader.clone());
            }
        }
        if self.loaders.iter().any(|l| l == "mrpack") {
            for loader in self.loader_field("mrpack_loaders") {
                if !out.contains(&loader) {
                    out.push(loader);
                }
            }
        }
        out
    }

    pub fn environment(&self) -> Option<String> {
        self.loader_field("environment").into_iter().next()
    }

    pub fn online_players(&self) -> Option<u64> {
        self.minecraft_java_server.as_ref()?.pointer("/ping/data/players_online")?.as_u64()
    }
}
