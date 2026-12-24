//! Shared messages from `packages/ui/src/utils/common-messages.ts`.

/// `normalizeProjectType`: the message key for a project type.
fn key(project_type: &str) -> &'static str {
    match project_type {
        "datapack" | "data_pack" => "datapack",
        "mod" => "mod",
        "modpack" => "modpack",
        "plugin" => "plugin",
        "resourcepack" | "resource_pack" => "resourcepack",
        "shader" | "shaderpack" => "shader",
        "server" | "minecraft_java_server" => "server",
        _ => "project",
    }
}

/// `getProjectTypeTitleMessage`: "Resource Pack" / "Resource Packs".
pub fn project_type_title(project_type: &str, count: impl Into<f64>) -> String {
    let count = count.into();
    match key(project_type) {
        "datapack" => fl!("project-type-datapack-capital", count = count),
        "mod" => fl!("project-type-mod-capital", count = count),
        "modpack" => fl!("project-type-modpack-capital", count = count),
        "plugin" => fl!("project-type-plugin-capital", count = count),
        "resourcepack" => fl!("project-type-resourcepack-capital", count = count),
        "shader" => fl!("project-type-shader-capital", count = count),
        "server" => fl!("project-type-server-capital", count = count),
        _ => fl!("project-type-project-capital", count = count),
    }
}

/// `formatProjectTypeSentence`: "resource pack" / "resource packs".
pub fn project_type_sentence(project_type: &str, count: impl Into<f64>) -> String {
    let count = count.into();
    match key(project_type) {
        "datapack" => fl!("project-type-datapack-lowercase", count = count),
        "mod" => fl!("project-type-mod-lowercase", count = count),
        "modpack" => fl!("project-type-modpack-lowercase", count = count),
        "plugin" => fl!("project-type-plugin-lowercase", count = count),
        "resourcepack" => fl!("project-type-resourcepack-lowercase", count = count),
        "shader" => fl!("project-type-shader-lowercase", count = count),
        "server" => fl!("project-type-server-lowercase", count = count),
        _ => fl!("project-type-project-lowercase", count = count),
    }
}
