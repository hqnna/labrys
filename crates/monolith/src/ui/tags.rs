//! Category and loader tags: labels, icons, platform colors (`tag-messages.ts`, `TagItem.vue`),
//! and the game version grouping used on project pages (`utils/projects.ts`).

use gpui::{
    AnyElement, App, ClickEvent, FontWeight, Hsla, InteractiveElement, IntoElement, ParentElement,
    RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window, div,
    prelude::FluentBuilder as _, px,
};

use super::icon_sized;
use crate::theme::{ActiveTheme as _, Theme, ThemeKind};

fn loader_label(tag: &str) -> Option<String> {
    Some(match tag {
        "babric" => fl!("tag-loader-babric"),
        "bta-babric" => fl!("tag-loader-bta-babric"),
        "bukkit" => fl!("tag-loader-bukkit"),
        "bungeecord" => fl!("tag-loader-bungeecord"),
        "canvas" => fl!("tag-loader-canvas"),
        "datapack" => fl!("tag-loader-datapack"),
        "fabric" => fl!("tag-loader-fabric"),
        "folia" => fl!("tag-loader-folia"),
        "forge" => fl!("tag-loader-forge"),
        "geyser" => fl!("tag-loader-geyser"),
        "iris" => fl!("tag-loader-iris"),
        "java-agent" => fl!("tag-loader-java-agent"),
        "legacy-fabric" => fl!("tag-loader-legacy-fabric"),
        "liteloader" => fl!("tag-loader-liteloader"),
        "minecraft" => fl!("tag-loader-minecraft"),
        "modloader" => fl!("tag-loader-modloader"),
        "mrpack" => fl!("tag-loader-mrpack"),
        "neoforge" => fl!("tag-loader-neoforge"),
        "nilloader" => fl!("tag-loader-nilloader"),
        "optifine" => fl!("tag-loader-optifine"),
        "ornithe" => fl!("tag-loader-ornithe"),
        "paper" => fl!("tag-loader-paper"),
        "purpur" => fl!("tag-loader-purpur"),
        "quilt" => fl!("tag-loader-quilt"),
        "rift" => fl!("tag-loader-rift"),
        "spigot" => fl!("tag-loader-spigot"),
        "sponge" => fl!("tag-loader-sponge"),
        "vanilla" => fl!("tag-loader-vanilla"),
        "velocity" => fl!("tag-loader-velocity"),
        "waterfall" => fl!("tag-loader-waterfall"),
        _ => return None,
    })
}

/// `categoryMessages`: the translated name of each known category tag.
fn category_label(tag: &str) -> Option<String> {
    Some(match tag {
        "128x" => fl!("tag-category-128x"),
        "16x" => fl!("tag-category-16x"),
        "256x" => fl!("tag-category-256x"),
        "32x" => fl!("tag-category-32x"),
        "48x" => fl!("tag-category-48x"),
        "512x+" => fl!("tag-category-512x-"),
        "64x" => fl!("tag-category-64x"),
        "8x-" => fl!("tag-category-8x-"),
        "adventure" => fl!("tag-category-adventure"),
        "adventure-mode" => fl!("tag-category-adventure-mode"),
        "anarchy" => fl!("tag-category-anarchy"),
        "atmosphere" => fl!("tag-category-atmosphere"),
        "audio" => fl!("tag-category-audio"),
        "battle-royale" => fl!("tag-category-battle-royale"),
        "bedwars" => fl!("tag-category-bedwars"),
        "blocks" => fl!("tag-category-blocks"),
        "bloom" => fl!("tag-category-bloom"),
        "bosses" => fl!("tag-category-bosses"),
        "cartoon" => fl!("tag-category-cartoon"),
        "challenging" => fl!("tag-category-challenging"),
        "classes" => fl!("tag-category-classes"),
        "colored-lighting" => fl!("tag-category-colored-lighting"),
        "combat" => fl!("tag-category-combat"),
        "competitive" => fl!("tag-category-competitive"),
        "core-shaders" => fl!("tag-category-core-shaders"),
        "creative-mode" => fl!("tag-category-creative-mode"),
        "creator-community" => fl!("tag-category-creator-community"),
        "crossplay" => fl!("tag-category-crossplay"),
        "cursed" => fl!("tag-category-cursed"),
        "custom-content" => fl!("tag-category-custom-content"),
        "decoration" => fl!("tag-category-decoration"),
        "dungeons" => fl!("tag-category-dungeons"),
        "economy" => fl!("tag-category-economy"),
        "entities" => fl!("tag-category-entities"),
        "environment" => fl!("tag-category-environment"),
        "equipment" => fl!("tag-category-equipment"),
        "factions" => fl!("tag-category-factions"),
        "fantasy" => fl!("tag-category-fantasy"),
        "foliage" => fl!("tag-category-foliage"),
        "fonts" => fl!("tag-category-fonts"),
        "food" => fl!("tag-category-food"),
        "game-mechanics" => fl!("tag-category-game-mechanics"),
        "gens" => fl!("tag-category-gens"),
        "gui" => fl!("tag-category-gui"),
        "hardcore-mode" => fl!("tag-category-hardcore-mode"),
        "high" => fl!("tag-category-high"),
        "items" => fl!("tag-category-items"),
        "keep-inventory" => fl!("tag-category-keep-inventory"),
        "kitchen-sink" => fl!("tag-category-kitchen-sink"),
        "kitpvp" => fl!("tag-category-kitpvp"),
        "library" => fl!("tag-category-library"),
        "lifesteal" => fl!("tag-category-lifesteal"),
        "lightweight" => fl!("tag-category-lightweight"),
        "locale" => fl!("tag-category-locale"),
        "low" => fl!("tag-category-low"),
        "magic" => fl!("tag-category-magic"),
        "management" => fl!("tag-category-management"),
        "media" => fl!("tag-category-media"),
        "medium" => fl!("tag-category-medium"),
        "microgames" => fl!("tag-category-microgames"),
        "minigame" => fl!("tag-category-minigame"),
        "minigames" => fl!("tag-category-minigames"),
        "mmo" => fl!("tag-category-mmo"),
        "mobs" => fl!("tag-category-mobs"),
        "modded" => fl!("tag-category-modded"),
        "models" => fl!("tag-category-models"),
        "multiplayer" => fl!("tag-category-multiplayer"),
        "network" => fl!("tag-category-network"),
        "offline-mode" => fl!("tag-category-offline-mode"),
        "oneblock" => fl!("tag-category-oneblock"),
        "op" => fl!("tag-category-op"),
        "optimization" => fl!("tag-category-optimization"),
        "parkour" => fl!("tag-category-parkour"),
        "path-tracing" => fl!("tag-category-path-tracing"),
        "pbr" => fl!("tag-category-pbr"),
        "personal-worlds" => fl!("tag-category-personal-worlds"),
        "plots" => fl!("tag-category-plots"),
        "pokemon" => fl!("tag-category-pokemon"),
        "potato" => fl!("tag-category-potato"),
        "prison" => fl!("tag-category-prison"),
        "pve" => fl!("tag-category-pve"),
        "pvp" => fl!("tag-category-pvp"),
        "questing" => fl!("tag-category-questing"),
        "quests" => fl!("tag-category-quests"),
        "racing" => fl!("tag-category-racing"),
        "realistic" => fl!("tag-category-realistic"),
        "recording-smp" => fl!("tag-category-recording-smp"),
        "reflections" => fl!("tag-category-reflections"),
        "roleplay" => fl!("tag-category-roleplay"),
        "rpg" => fl!("tag-category-rpg"),
        "screenshot" => fl!("tag-category-screenshot"),
        "semi-realistic" => fl!("tag-category-semi-realistic"),
        "shadows" => fl!("tag-category-shadows"),
        "simplistic" => fl!("tag-category-simplistic"),
        "skyblock" => fl!("tag-category-skyblock"),
        "smp" => fl!("tag-category-smp"),
        "social" => fl!("tag-category-social"),
        "storage" => fl!("tag-category-storage"),
        "survival-mode" => fl!("tag-category-survival-mode"),
        "teams" => fl!("tag-category-teams"),
        "technical" => fl!("tag-category-technical"),
        "technology" => fl!("tag-category-technology"),
        "themed" => fl!("tag-category-themed"),
        "towns" => fl!("tag-category-towns"),
        "transportation" => fl!("tag-category-transportation"),
        "tweaks" => fl!("tag-category-tweaks"),
        "utility" => fl!("tag-category-utility"),
        "vanilla-like" => fl!("tag-category-vanilla-like"),
        "whitelisted" => fl!("tag-category-whitelisted"),
        "world-resets" => fl!("tag-category-world-resets"),
        "worldgen" => fl!("tag-category-worldgen"),
        _ => return None,
    })
}

const SERVER_CATEGORY_ICONS: &[(&str, &str)] = &[
    ("adventure-mode", "compass"),
    ("anarchy", "skull"),
    ("battle-royale", "target"),
    ("bedwars", "bed-double"),
    ("bosses", "crown"),
    ("classes", "badge"),
    ("competitive", "trophy"),
    ("creative-mode", "palette"),
    ("creator-community", "clapperboard"),
    ("crossplay", "gamepad-2"),
    ("custom-content", "blocks"),
    ("dungeons", "castle"),
    ("factions", "flag"),
    ("gens", "pickaxe"),
    ("hardcore-mode", "heart-crack"),
    ("keep-inventory", "backpack"),
    ("kitpvp", "sword"),
    ("lifesteal", "heart-pulse"),
    ("media", "film"),
    ("microgames", "grid-3x3"),
    ("minigames", "dices"),
    ("mmo", "globe"),
    ("network", "network"),
    ("offline-mode", "wifi-off"),
    ("oneblock", "square"),
    ("op", "zap"),
    ("parkour", "footprints"),
    ("personal-worlds", "house"),
    ("plots", "map-pinned"),
    ("pokemon", "paw-print"),
    ("prison", "lock"),
    ("pve", "shield"),
    ("pvp", "swords"),
    ("questing", "scroll-text"),
    ("racing", "gauge"),
    ("recording-smp", "camera"),
    ("roleplay", "theater"),
    ("rpg", "wand-sparkles"),
    ("skyblock", "cloud"),
    ("smp", "users"),
    ("survival-mode", "tree-pine"),
    ("teams", "handshake"),
    ("technical", "terminal"),
    ("towns", "building-2"),
    ("whitelisted", "badge-check"),
    ("world-resets", "refresh-ccw"),
];

/// Category icon files bundled under `icons/tags/categories`.
const CATEGORY_ICON_FILES: &[&str] = &[
    "adventure", "atmosphere", "audio", "backpack", "badge-check", "badge", "bed-double", "blocks",
    "bloom", "building-2", "camera", "cartoon", "castle", "challenging", "clapperboard", "cloud",
    "colored-lighting", "combat", "compass", "core-shaders", "crown", "cursed", "decoration", "dices",
    "economy", "entities", "environment", "equipment", "fantasy", "film", "flag", "foliage", "fonts",
    "food", "footprints", "game-mechanics", "gamepad-2", "gauge", "globe", "grid-3x3", "gui",
    "handshake", "heart-crack", "heart-pulse", "high", "house", "items", "kitchen-sink", "library",
    "lightweight", "locale", "lock", "low", "magic", "management", "map-pinned", "medium", "minigame",
    "mobs", "modded", "models", "multiplayer", "network", "optimization", "palette", "path-tracing",
    "paw-print", "pbr", "pickaxe", "potato", "quests", "realistic", "reflections", "refresh-ccw",
    "screenshot", "scroll-text", "semi-realistic", "shadows", "shield", "simplistic", "skull",
    "social", "square", "storage", "swords", "sword", "target", "technology", "terminal", "theater",
    "themed", "transportation", "tree-pine", "trophy", "tweaks", "users", "utility", "vanilla-like",
    "wand-sparkles", "wifi-off", "worldgen", "zap",
];

pub const DEFAULT_MOD_LOADERS: &[&str] = &["fabric", "forge", "neoforge"];
pub const DEFAULT_SHADER_LOADERS: &[&str] = &["iris", "optifine", "vanilla"];

pub fn is_loader(tag: &str) -> bool {
    loader_label(tag).is_some()
}

fn title_case(tag: &str) -> String {
    tag.split('-')
        .map(|word| {
            let mut chars = word.chars();
            chars.next().map(|c| c.to_uppercase().chain(chars).collect::<String>()).unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// `formatLoader`: the display name of a loader tag.
pub fn format_loader(tag: &str) -> String {
    loader_label(tag).unwrap_or_else(|| capitalize(tag))
}

/// `formatCategory`: the display name of a category tag.
pub fn format_category(tag: &str) -> String {
    category_label(tag).unwrap_or_else(|| title_case(tag))
}

/// `formatTag`: loader names first, then categories.
pub fn format_tag(tag: &str) -> String {
    if is_loader(tag) { format_loader(tag) } else { format_category(tag) }
}

pub fn format_category_header(header: &str) -> String {
    match header {
        "resolutions" => fl!("header-category-resolutions").into(),
        "categories" => fl!("header-category-category").into(),
        "features" => fl!("header-category-feature").into(),
        "performance impact" => fl!("header-category-performance-impact").into(),
        "minecraft_server_community" => fl!("header-category-minecraft-server-community").into(),
        "minecraft_server_features" => fl!("header-category-minecraft-server-features").into(),
        "minecraft_server_gameplay" => fl!("header-category-minecraft-server-gameplay").into(),
        "minecraft_server_meta" => fl!("header-category-minecraft-server-meta").into(),
        other => capitalize(other),
    }
}

pub fn capitalize(s: &str) -> String {
    let mut chars = s.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

pub fn loader_icon(tag: &str) -> Option<String> {
    is_loader(tag).then(|| format!("tags/loaders/{tag}"))
}

pub fn category_icon(tag: &str) -> Option<String> {
    let file = SERVER_CATEGORY_ICONS.iter().find(|(id, _)| *id == tag).map(|(_, f)| *f).unwrap_or(tag);
    CATEGORY_ICON_FILES.contains(&file).then(|| format!("tags/categories/{file}"))
}

/// `getTagIcon`: loader icons first, then categories.
pub fn tag_icon(tag: &str) -> Option<String> {
    loader_icon(tag).or_else(|| category_icon(tag))
}

/// `--color-platform-<loader>`.
pub fn platform_color(loader: &str, t: &Theme) -> Option<Hsla> {
    let dark = t.kind != ThemeKind::Light;
    let hex = match loader {
        "fabric" => if dark { 0xdbb69b } else { 0x8a7b71 },
        "quilt" => if dark { 0xc796f9 } else { 0x8b61b4 },
        "forge" => if dark { 0x959eef } else { 0x5b6197 },
        "neoforge" => if dark { 0xf99e6b } else { 0xdc895c },
        "liteloader" => if dark { 0x7ab0ee } else { 0x4c90de },
        "bukkit" => if dark { 0xf6af7b } else { 0xe78362 },
        "bungeecord" => if dark { 0xd2c080 } else { 0xc69e39 },
        "folia" => if dark { 0xa5e388 } else { 0x6aa54f },
        "paper" => if dark { 0xeeaaaa } else { 0xe67e7e },
        "purpur" => if dark { 0xc3abf7 } else { 0x7763a3 },
        "spigot" => if dark { 0xf1cc84 } else { 0xcd7a21 },
        "velocity" => if dark { 0x83d5ef } else { 0x4b98b0 },
        "waterfall" => if dark { 0x78a4fb } else { 0x5f83cb },
        "sponge" => if dark { 0xf9e580 } else { 0xc49528 },
        "ornithe" => if dark { 0x87c7ff } else { 0x6097ca },
        "bta-babric" => if dark { 0x72cc4a } else { 0x5ba938 },
        "nilloader" => if dark { 0xf45e9a } else { 0xdd5088 },
        _ => return None,
    };
    Some(gpui::rgb(hex).into())
}

/// `sortTagsForDisplay`: categories alphabetically, then default loaders, then other loaders.
pub fn sort_tags_for_display(tags: &[String]) -> Vec<String> {
    let mut categories: Vec<String> = tags.iter().filter(|t| !is_loader(t)).cloned().collect();
    let mut loaders: Vec<String> = tags.iter().filter(|t| is_loader(t)).cloned().collect();
    categories.sort();
    categories.dedup();
    let is_default = |t: &str| DEFAULT_MOD_LOADERS.contains(&t) || DEFAULT_SHADER_LOADERS.contains(&t);
    loaders.sort_by(|a, b| is_default(b).cmp(&is_default(a)).then(a.cmp(b)));
    loaders.dedup();
    categories.into_iter().chain(loaders).collect()
}

type Handler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// `TagItem.vue`: a small pill (surface-4 fill, surface-5 border, 14px secondary text).
#[derive(IntoElement)]
pub struct TagItem {
    id: Option<SharedString>,
    label: SharedString,
    icon: Option<String>,
    color: Option<Hsla>,
    on_click: Option<Handler>,
    prefix: Option<AnyElement>,
}

impl TagItem {
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self { id: None, label: label.into(), icon: None, color: None, on_click: None, prefix: None }
    }

    /// A `TagTagItem`: formatted tag name, loader icon and platform color.
    pub fn tag(tag: &str, hide_non_loader_icon: bool, cx: &App) -> Self {
        let loader = is_loader(tag);
        let mut item = Self::new(format_tag(tag));
        item.icon = if hide_non_loader_icon && !loader { None } else { tag_icon(tag) };
        if loader {
            item.color = platform_color(tag, cx.theme());
        }
        item
    }

    pub fn icon(mut self, icon: &str) -> Self {
        self.icon = Some(icon.to_string());
        self
    }

    pub fn color(mut self, color: Hsla) -> Self {
        self.color = Some(color);
        self
    }

    pub fn prefix(mut self, element: impl IntoElement) -> Self {
        self.prefix = Some(element.into_any_element());
        self
    }

    pub fn on_click(mut self, id: impl Into<SharedString>, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.id = Some(id.into());
        self.on_click = Some(Box::new(f));
        self
    }
}

impl RenderOnce for TagItem {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.theme();
        let color = self.color.unwrap_or(t.secondary);
        let el = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(4.))
            .px(px(8.))
            .py(px(4.))
            .rounded_full()
            .border_1()
            .border_color(t.surface_5)
            .bg(t.surface_4)
            .text_size(px(14.))
            .line_height(px(14.))
            .font_weight(FontWeight::NORMAL)
            .text_color(color)
            .whitespace_nowrap()
            .children(self.prefix)
            .when_some(self.icon, |el, icon| el.child(icon_sized(&icon, px(16.), color)))
            .child(self.label);
        match (self.id, self.on_click) {
            (Some(id), Some(f)) => el.id(id).cursor_pointer().on_click(move |e, w, cx| {
                cx.stop_propagation();
                f(e, w, cx)
            }).into_any_element(),
            _ => el.into_any_element(),
        }
    }
}

/// A game version tag as returned by `tags_get_game_versions` (newest first).
pub struct GameVersionTag<'a> {
    pub version: &'a str,
    pub version_type: &'a str,
    pub date: &'a str,
}

fn parse_mc(version: &str) -> Option<(String, u32)> {
    let mut parts = version.split('.');
    let a = parts.next()?;
    let b = parts.next()?;
    let c = parts.next();
    if parts.next().is_some() || a.parse::<u32>().is_err() || b.parse::<u32>().is_err() {
        return None;
    }
    let minor = match c {
        Some(c) => c.parse::<u32>().ok()?,
        None => 0,
    };
    Some((format!("{a}.{b}"), minor))
}

fn minor_label(major: &str, minor: u32) -> String {
    if minor == 0 { major.to_string() } else { format!("{major}.{minor}") }
}

/// Groups `(major, [minors])` in display order (newest first).
fn group_versions(versions: &[&str], consecutive: bool) -> Vec<(String, Vec<u32>)> {
    let mut ranges: Vec<(String, Vec<u32>)> = Vec::new();
    for version in versions.iter().rev() {
        if let Some((major, minor)) = parse_mc(version) {
            if let Some(range) = ranges
                .iter_mut()
                .find(|(m, minors)| *m == major && (!consecutive || minors.last().map(|l| l + 1) == Some(minor)))
            {
                range.1.push(minor);
            } else {
                ranges.push((major, vec![minor]));
            }
        }
    }
    ranges.reverse();
    ranges
}

fn consecutive_ranges(versions: &[&str], reference: &[&str]) -> Vec<String> {
    let index = |v: &str| reference.iter().position(|r| *r == v).unwrap_or(usize::MAX);
    let mut sorted: Vec<&str> = versions.to_vec();
    sorted.sort_by_key(|v| index(v));
    let mut out = Vec::new();
    let mut start = 0;
    for i in 1..=sorted.len() {
        if i == sorted.len() || index(sorted[i]) != index(sorted[i - 1]).wrapping_add(1) {
            let members = &sorted[start..i];
            let label = format!("{}–{}", members[members.len() - 1], members[0]);
            out.push(match label.as_str() {
                "rd-132211–b1.8.1" => fl!("monolith-ui-tags-all-legacy-versions").into(),
                "a1.0.4–b1.8.1" => fl!("monolith-ui-tags-all-alpha-and-beta-versions").into(),
                "a1.0.4–a1.2.6" => fl!("monolith-ui-tags-all-alpha-versions").into(),
                "b1.0–b1.8.1" => fl!("monolith-ui-tags-all-beta-versions").into(),
                _ if members.len() == 1 => members[0].to_string(),
                _ => label,
            });
            start = i;
        }
    }
    out
}

/// `formatVersionsForDisplay`: "1.21.x", "1.16.3–1.16.5", latest snapshot, legacy ranges.
pub fn format_versions_for_display(game_versions: &[String], all: &[GameVersionTag]) -> Vec<String> {
    let index = |v: &str| all.iter().position(|t| t.version == v).unwrap_or(usize::MAX);
    let kind = |v: &str| all.iter().find(|t| t.version == v).map(|t| t.version_type);
    let mut input: Vec<&str> = game_versions.iter().map(String::as_str).collect();
    input.sort_by_key(|v| index(v));

    let releases: Vec<&str> = input.iter().copied().filter(|v| kind(v) == Some("release")).collect();
    let latest_release_date = releases.first().and_then(|v| all.iter().find(|t| t.version == *v)).map(|t| t.date);
    let latest_snapshot = input.iter().copied().find(|v| {
        all.iter().find(|t| t.version == *v).is_some_and(|t| {
            t.version_type == "snapshot" && latest_release_date.is_none_or(|d| d < t.date)
        })
    });

    let all_releases: Vec<&str> = all.iter().filter(|t| t.version_type == "release").map(|t| t.version).collect();
    let all_grouped = group_versions(&all_releases, false);
    let release_ranges: Vec<String> = group_versions(&releases, true)
        .into_iter()
        .map(|(major, minors)| {
            if minors.len() == 1 {
                return minor_label(&major, minors[0]);
            }
            let full = all_grouped.iter().find(|(m, _)| *m == major);
            if full.is_some_and(|(_, all_minors)| minors.iter().enumerate().all(|(i, m)| all_minors.get(i) == Some(m))) {
                format!("{major}.x")
            } else {
                format!("{}–{}", minor_label(&major, minors[0]), minor_label(&major, minors[minors.len() - 1]))
            }
        })
        .collect();

    let legacy_ref: Vec<&str> =
        all.iter().filter(|t| t.version_type != "snapshot" && t.version_type != "release").map(|t| t.version).collect();
    let legacy: Vec<&str> = input
        .iter()
        .copied()
        .filter(|v| kind(v).is_some_and(|k| k != "snapshot" && k != "release"))
        .collect();
    let legacy_ranges = if legacy.is_empty() { vec![] } else { consecutive_ranges(&legacy, &legacy_ref) };

    let mut output: Vec<String> = Vec::new();
    if release_ranges.is_empty() {
        let snapshots: Vec<&str> = input.iter().copied().filter(|v| kind(v) == Some("snapshot")).collect();
        let snapshot_ref: Vec<&str> = all.iter().filter(|t| t.version_type == "snapshot").map(|t| t.version).collect();
        if snapshots.len() > 3 {
            output.extend(consecutive_ranges(&snapshots, &snapshot_ref));
        } else {
            output.extend(snapshots.iter().map(|s| s.to_string()));
        }
    } else {
        output.extend(release_ranges.iter().cloned());
    }
    output.extend(legacy_ranges);
    if !release_ranges.is_empty()
        && let Some(snapshot) = latest_snapshot
    {
        output.insert(0, snapshot.to_string());
    }
    output
}

/// `useCompactNumber`: full numbers under 10,000, then "38.9K" and "306.38M".
pub fn compact_number(n: u64) -> String {
    crate::i18n::format_compact(n as f64)
}

/// `Intl.NumberFormat` compact notation (one fraction digit): "268.8M", "44K".
/// The page headers' compact numbers ("20.4M"), formatted in the system locale like the original.
pub fn compact_number_short(n: u64) -> String {
    crate::i18n::format_compact_system(n as f64)
}

pub fn thousands(n: u64) -> String {
    crate::i18n::format_number(n as f64)
}

/// `formatRelativeTime` with `numeric: 'auto'`; `short` gives the narrow style ("15d ago").
pub fn relative_time(time: chrono::DateTime<chrono::Utc>, short: bool) -> String {
    crate::i18n::relative_time(time, short)
}
