//! Icons, branding, and fonts compiled into the binary.

use std::borrow::Cow;

use anyhow::Result;
use gpui::{App, AssetSource, SharedString};

#[derive(rust_embed::RustEmbed)]
#[folder = "../../assets"]
#[include = "icons/*.svg"]
#[include = "brand/*.svg"]
#[include = "fonts/**/*.otf"]
#[include = "fonts/*.ttf"]
#[include = "instance-icons/*.png"]
#[include = "illustrations/*.png"]
#[include = "badges/*.svg"]
pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        Ok(Self::get(path).map(|file| file.data))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        Ok(Self::iter()
            .filter(|p| p.starts_with(path))
            .map(SharedString::from)
            .collect())
    }
}

/// The UI font family; Modrinth's `--font-standard` starts with Inter.
pub const FONT_FAMILY: &str = "Inter";

pub fn load_fonts(cx: &App) -> Result<()> {
    let fonts = Assets::iter()
        .filter(|path| path.starts_with("fonts/"))
        .filter_map(|path| Assets::get(&path).map(|file| file.data))
        .collect();
    cx.text_system().add_fonts(fonts)
}
