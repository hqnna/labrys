//! Search filter types and the `new_filters` expression (`packages/ui/src/utils/search.ts`).

use super::data::Tags;
use crate::ui::{DEFAULT_MOD_LOADERS, DEFAULT_SHADER_LOADERS, format_category, format_category_header, format_loader};

#[derive(Clone, Debug)]
pub enum OptionValue {
    /// `field:value`, combined with OR (`IN [...]`) or AND (`=` each).
    Field { field: String, value: String, or: bool },
    Environment,
}

#[derive(Clone, Debug)]
pub struct FilterOption {
    pub id: String,
    pub label: String,
    pub icon: Option<String>,
    pub value: OptionValue,
    /// Non-release game versions, shown with "Show all versions".
    pub snapshot: bool,
    pub sub: Vec<FilterOption>,
    pub matches_sub: bool,
}

impl FilterOption {
    fn field(id: &str, label: impl Into<String>, icon: Option<String>, value: &str, or: bool) -> Self {
        let (field, val) = value.split_once(':').unwrap_or((value, ""));
        Self {
            id: id.to_string(),
            label: label.into(),
            icon,
            value: OptionValue::Field { field: field.into(), value: val.into(), or },
            snapshot: false,
            sub: Vec::new(),
            matches_sub: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Display {
    /// Chips, collapsing after 8 when at least 3 more are hidden.
    Chips,
    /// Chips with only the default values visible until expanded.
    Expandable(&'static [&'static str]),
    /// Searchable grid (game versions).
    Select,
    /// The project picker ("Depends on" / "Included content").
    Project,
    /// Options with sub-options (advanced).
    Nested,
}

#[derive(Clone, Debug)]
pub struct FilterType {
    pub id: String,
    pub name: String,
    pub options: Vec<FilterOption>,
    pub display: Display,
    pub include: bool,
    pub exclude: bool,
    pub advanced: bool,
}

impl FilterType {
    pub fn is_loader(&self) -> bool {
        self.id.ends_with("_loader")
    }

    pub fn is_category(&self) -> bool {
        self.id.starts_with("category_")
    }

    pub fn option(&self, id: &str) -> Option<&FilterOption> {
        self.options.iter().find_map(|o| if o.id == id { Some(o) } else { o.sub.iter().find(|s| s.id == id) })
    }

    /// `filterPriority`: version > loader > environment > the rest.
    pub fn priority(&self) -> i32 {
        if self.id == "game_version" {
            3
        } else if self.is_loader() {
            2
        } else if self.id == "environment" {
            1
        } else {
            0
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct FilterValue {
    pub kind: String,
    pub option: String,
    pub negative: bool,
}

impl FilterValue {
    pub fn new(kind: &str, option: &str, negative: bool) -> Self {
        Self { kind: kind.into(), option: option.into(), negative }
    }
}

pub fn search_project_type(project_type: &str) -> &str {
    if project_type == "server" { "minecraft_java_server" } else { project_type }
}

fn exclusion_targets(project_type: &str) -> &'static [&'static str] {
    match project_type {
        "mod" => &["plugin", "datapack"],
        "plugin" => &["mod", "datapack"],
        "datapack" => &["mod", "plugin"],
        _ => &[],
    }
}

fn project_type_plural(t: &str) -> String {
    match t {
        "mod" => fl!("project-type-mod-category"),
        "plugin" => fl!("project-type-plugin-category"),
        "datapack" => fl!("project-type-datapack-category"),
        "resourcepack" => fl!("project-type-resourcepack-category"),
        "shader" => fl!("project-type-shader-category"),
        "modpack" => fl!("project-type-modpack-category"),
        _ => fl!("project-type-project-category"),
    }
}

fn category_sort_key(header: &str, name: &str) -> (String, usize, String) {
    let perf = ["potato", "low", "medium", "high", "screenshot"];
    let rank = if header == "performance impact" {
        perf.iter().position(|p| *p == name).unwrap_or(99)
    } else if name == "pokemon" {
        0
    } else {
        1
    };
    let label = if header == "performance impact" { String::new() } else { format_category(name).to_lowercase() };
    (header.to_string(), rank, label)
}

/// The filter types shown for `project_type`, in display order.
pub fn filter_types(project_type: &str, tags: &Tags) -> Vec<FilterType> {
    let pt = project_type;
    fn category_type(c: &str) -> &str {
        if c == "minecraft_java_server" { "server" } else { c }
    }
    let mut categories: Vec<_> = tags
        .categories
        .iter()
        .filter(|c| {
            let ct = category_type(&c.project_type);
            ct == pt || (ct == "mod" && (pt == "plugin" || pt == "datapack"))
        })
        .collect();
    categories.sort_by_key(|c| category_sort_key(&c.header, &c.name));

    let mut types: Vec<FilterType> = Vec::new();
    for category in categories {
        let id = format!("category_{}_{}", category.project_type, category.header);
        let resolutions = category.header == "resolutions";
        let option = FilterOption::field(
            &category.name,
            format_category(&category.name),
            crate::ui::category_icon(&category.name),
            &format!("categories:{}", category.name),
            resolutions,
        );
        match types.iter_mut().find(|t| t.id == id) {
            Some(t) => t.options.push(option),
            None => types.push(FilterType {
                id,
                name: format_category_header(&category.header),
                options: vec![option],
                display: Display::Chips,
                include: true,
                exclude: true,
                advanced: false,
            }),
        }
    }

    if pt != "server" {
        types.push(FilterType {
            id: "compatible_dependency_project_ids".into(),
            name: if pt == "modpack" { fl!("search-filter_type-included_content").into() } else { fl!("search-filter_type-compatible_dependency_project_ids").into() },
            options: Vec::new(),
            display: Display::Project,
            include: true,
            exclude: false,
            advanced: false,
        });
    }

    if pt == "mod" || pt == "modpack" {
        types.push(FilterType {
            id: "environment".into(),
            name: fl!("search-filter_type-environment").into(),
            options: vec![
                FilterOption {
                    value: OptionValue::Environment,
                    ..FilterOption::field("client", fl!("search-filter_type-environment-client"), Some("client".into()), "", false)
                },
                FilterOption {
                    value: OptionValue::Environment,
                    ..FilterOption::field("server", fl!("search-filter_type-environment-server"), Some("server".into()), "", false)
                },
            ],
            display: Display::Chips,
            include: true,
            exclude: false,
            advanced: false,
        });
    }

    if pt != "server" {
        types.push(FilterType {
            id: "game_version".into(),
            name: fl!("search-filter_type-game_version").into(),
            options: tags
                .game_versions
                .iter()
                .map(|v| FilterOption {
                    snapshot: v.version_type != "release",
                    ..FilterOption::field(&v.version, v.version.clone(), None, &format!("game_versions:{}", v.version), true)
                })
                .collect(),
            display: Display::Select,
            include: true,
            exclude: false,
            advanced: false,
        });
    }

    let loader_options = |pred: &dyn Fn(&theseus::tags::Loader) -> bool| -> Vec<FilterOption> {
        tags.loaders
            .iter()
            .filter(|l| pred(l))
            .map(|l| {
                FilterOption::field(&l.name, format_loader(&l.name), crate::ui::loader_icon(&l.name), &format!("categories:{}", l.name), true)
            })
            .collect()
    };
    let supports = |l: &theseus::tags::Loader, t: &str| l.supported_project_types.iter().any(|s| s == t);
    match pt {
        "mod" => types.push(FilterType {
            id: "mod_loader".into(),
            name: fl!("search-filter_type-mod_loader").into(),
            options: loader_options(&|l| supports(l, "mod") && !supports(l, "plugin") && !supports(l, "datapack")),
            display: Display::Expandable(DEFAULT_MOD_LOADERS),
            include: true,
            exclude: true,
            advanced: false,
        }),
        "modpack" => types.push(FilterType {
            id: "modpack_loader".into(),
            name: fl!("search-filter_type-mod_loader").into(),
            options: loader_options(&|l| supports(l, "modpack")),
            display: Display::Chips,
            include: true,
            exclude: true,
            advanced: false,
        }),
        "shader" => types.push(FilterType {
            id: "shader_loader".into(),
            name: fl!("search-filter_type-mod_loader").into(),
            options: loader_options(&|l| supports(l, "shader")),
            display: Display::Expandable(DEFAULT_SHADER_LOADERS),
            include: true,
            exclude: true,
            advanced: false,
        }),
        _ => {}
    }

    if pt != "server" {
        let file_types: &[(&str, &str, &[&str])] = &[
            ("required-resource-pack", &fl!("version-file-type-required-resource-pack"), &["datapack"]),
            ("optional-resource-pack", &fl!("version-file-type-optional-resource-pack"), &["datapack"]),
            ("sources-jar", &fl!("version-file-type-sources-jar"), &["mod", "plugin"]),
            ("dev-jar", &fl!("version-file-type-dev-jar"), &["mod", "plugin"]),
            ("javadoc-jar", &fl!("version-file-type-javadoc-jar"), &["mod", "plugin"]),
            ("signature", &fl!("monolith-browse-filters-signature"), &["mod", "resourcepack", "datapack", "shader", "modpack", "plugin", "server"]),
        ];
        types.push(FilterType {
            id: "license".into(),
            name: fl!("search-filter_type-project_details").into(),
            options: vec![
                FilterOption::field("open_source", fl!("search-filter_type-license-osi_approved"), Some("scale".into()), "open_source:true", false),
                FilterOption {
                    sub: file_types
                        .iter()
                        .filter(|(_, _, types)| types.contains(&pt))
                        .map(|(id, label, _)| FilterOption::field(id, *label, None, &format!("file_types:{id}"), true))
                        .collect(),
                    matches_sub: true,
                    ..FilterOption::field("additional_files", fl!("search-filter_type-file_types"), Some("file-plus".into()), "file_types:any", true)
                },
            ],
            display: Display::Nested,
            include: true,
            exclude: true,
            advanced: true,
        });
    }

    let disclosure = |id: &str, label: &str, icon: &str, sub: Vec<FilterOption>| FilterOption {
        sub,
        ..FilterOption::field(id, label, Some(icon.into()), &format!("disclosure_types:{id}"), true)
    };
    let sub = |prefix: &str, items: &[(&str, &str)]| -> Vec<FilterOption> {
        items
            .iter()
            .map(|(id, label)| {
                let full = format!("{prefix}_{id}");
                FilterOption::field(&full, *label, None, &format!("disclosure_types:{full}"), true)
            })
            .collect()
    };
    let mut disclosures = vec![
        disclosure("ai_content", &fl!("search-filter_type-advanced-disclosure-ai_content"), "sparkles", sub("ai_content", &[("code", &fl!("monolith-browse-filters-ai-code")), ("assets", &fl!("monolith-browse-filters-ai-assets")), ("text", &fl!("monolith-browse-filters-ai-text"))])),
        disclosure("ai_functionality", &fl!("search-filter_type-advanced-disclosure-ai_functionality"), "brain-cog", vec![]),
        disclosure("advertisements", &fl!("search-filter_type-advanced-disclosure-advertisements"), "megaphone", vec![]),
        disclosure("epilepsy_triggers", &fl!("search-filter_type-advanced-disclosure-epilepsy_triggers"), "eye", vec![]),
    ];
    if ["mod", "plugin", "modpack", "server"].contains(&pt) {
        disclosures.push(disclosure(
            "telemetry",
            &fl!("search-filter_type-advanced-disclosure-telemetry"),
            "radio-tower",
            sub("telemetry", &[("opt_in", &fl!("project-settings-disclosures-telemetry-consent-opt-in")), ("opt_out", &fl!("project-settings-disclosures-telemetry-consent-opt-out")), ("always_active", &fl!("project-settings-disclosures-telemetry-consent-always-active"))]),
        ));
    }
    if ["mod", "plugin", "modpack"].contains(&pt) {
        disclosures.push(disclosure("system_interactions", &fl!("search-filter_type-advanced-disclosure-system_interactions"), "monitor-cog", vec![]));
    }
    disclosures.push(disclosure("paid_features", &fl!("search-filter_type-advanced-disclosure-paid_features"), "circle-dollar-sign", vec![]));
    disclosures.push(disclosure("archived", &fl!("search-filter_type-advanced-disclosure-archived"), "archive", vec![]));
    for target in exclusion_targets(pt) {
        disclosures.push(FilterOption::field(
            target,
            project_type_plural(target),
            None,
            &format!("all_project_types:{}", search_project_type(target)),
            false,
        ));
    }
    types.push(FilterType {
        id: "advanced".into(),
        name: fl!("search-filter_type-disclosures").into(),
        options: disclosures,
        display: Display::Nested,
        include: false,
        exclude: true,
        advanced: true,
    });
    types
}

/// Quotes a value like `formatSearchFilterValue`.
fn quote(value: &str) -> String {
    if value == "true" || value == "false" { value.to_string() } else { format!("`{value}`") }
}

fn environment_groups(client: bool, server: bool) -> Vec<&'static str> {
    match (client, server) {
        (true, true) => vec![
            "client_only_server_optional",
            "server_only_client_optional",
            "client_and_server",
            "client_or_server",
            "client_or_server_prefers_both",
        ],
        (true, false) => vec!["client_only", "client_only_server_optional", "client_or_server_prefers_both", "client_or_server"],
        (false, true) => vec![
            "server_only",
            "dedicated_server_only",
            "server_only_client_optional",
            "client_or_server_prefers_both",
            "client_or_server",
        ],
        _ => vec![],
    }
}

/// Builds the `new_filters` expression for the given filter values.
pub fn new_filters(project_type: &str, types: &[FilterType], values: &[FilterValue], excluded_ids: &[String]) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut or_groups: Vec<(String, Vec<String>)> = Vec::new();
    let mut negative: Vec<(String, Vec<String>)> = Vec::new();
    let push = |groups: &mut Vec<(String, Vec<String>)>, field: &str, value: &str| match groups.iter_mut().find(|(f, _)| f == field) {
        Some((_, values)) => values.push(value.to_string()),
        None => groups.push((field.to_string(), vec![value.to_string()])),
    };

    for value in values {
        if value.kind == "compatible_dependency_project_ids" {
            let field = if project_type == "modpack" {
                "compatible_dependency_project_ids"
            } else {
                "required_dependency_project_ids"
            };
            parts.push(format!("{field} = {}", quote(&value.option)));
            continue;
        }
        let Some(kind) = types.iter().find(|t| t.id == value.kind) else { continue };
        if kind.id == "advanced" && exclusion_targets(project_type).contains(&value.option.as_str()) {
            continue;
        }
        let Some(option) = kind.option(&value.option) else { continue };
        let matched: Vec<&FilterOption> =
            if option.matches_sub && !option.sub.is_empty() { option.sub.iter().collect() } else { vec![option] };
        for m in matched {
            let OptionValue::Field { field, value: val, or } = &m.value else { continue };
            if value.negative {
                push(&mut negative, field, val);
            } else if *or {
                push(&mut or_groups, field, val);
            } else {
                parts.push(format!("{field} = {}", quote(val)));
            }
        }
    }
    for (field, values) in or_groups {
        if values.len() == 1 {
            parts.push(format!("{field} = {}", quote(&values[0])));
        } else {
            parts.push(format!("{field} IN [{}]", values.iter().map(|v| quote(v)).collect::<Vec<_>>().join(", ")));
        }
    }
    if !excluded_ids.is_empty() {
        push(&mut negative, "project_id", "");
        if let Some((_, vals)) = negative.iter_mut().find(|(f, _)| f == "project_id") {
            vals.retain(|v| !v.is_empty());
            vals.extend(excluded_ids.iter().cloned());
        }
    }
    for (field, values) in negative {
        parts.push(format!("{field} NOT IN [{}]", values.iter().map(|v| quote(v)).collect::<Vec<_>>().join(", ")));
    }

    let client = values.iter().any(|v| v.kind == "environment" && v.option == "client");
    let server = values.iter().any(|v| v.kind == "environment" && v.option == "server");
    let env = environment_groups(client, server);
    if !env.is_empty() {
        let conditions: Vec<String> = env.iter().map(|e| format!("environment = {}", quote(e))).collect();
        parts.push(format!("({})", conditions.join(" OR ")));
    }

    parts.push(format!("project_types = {}", quote(search_project_type(project_type))));

    let excluded: Vec<String> = values
        .iter()
        .filter(|v| v.kind == "advanced" && exclusion_targets(project_type).contains(&v.option.as_str()))
        .map(|v| quote(search_project_type(&v.option)))
        .collect();
    if !excluded.is_empty() {
        parts.push(format!("all_project_types NOT IN [{}]", excluded.join(", ")));
    }
    parts.join(" AND ")
}

/// Percent-encodes a query component like `encodeURIComponent`.
pub fn encode(value: &str) -> String {
    let mut out = String::new();
    for b in value.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}
