//! Remembers the window's size, position and maximized state between runs,
//! like the original's `app-window-state.json`. Wayland doesn't let apps place
//! their windows, so the position only takes effect on X11.

use std::path::PathBuf;

use gpui::{App, Bounds, Pixels, Window, WindowBounds, point, px, size};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
struct SavedState {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    maximized: bool,
}

fn path() -> Option<PathBuf> {
    Some(dirs::config_dir()?.join("monolith").join("window-state.json"))
}

/// The bounds to open the main window with: the saved ones, or `default`
/// centered on the primary display.
pub fn initial(default: gpui::Size<Pixels>, cx: &App) -> WindowBounds {
    let saved = path()
        .and_then(|path| std::fs::read(path).ok())
        .and_then(|bytes| serde_json::from_slice::<SavedState>(&bytes).ok())
        .filter(|state| state.width >= 100. && state.height >= 100.);
    match saved {
        Some(state) => {
            let bounds = Bounds::new(point(px(state.x), px(state.y)), size(px(state.width), px(state.height)));
            if state.maximized { WindowBounds::Maximized(bounds) } else { WindowBounds::Windowed(bounds) }
        }
        None => WindowBounds::Windowed(Bounds::centered(None, default, cx)),
    }
}

/// Saves the window's current bounds. Called whenever they change.
pub fn save(window: &Window) {
    let (bounds, maximized) = match window.window_bounds() {
        WindowBounds::Windowed(bounds) => (bounds, false),
        WindowBounds::Maximized(bounds) | WindowBounds::Fullscreen(bounds) => (bounds, true),
    };
    let state = SavedState {
        x: bounds.origin.x.into(),
        y: bounds.origin.y.into(),
        width: bounds.size.width.into(),
        height: bounds.size.height.into(),
        maximized,
    };
    let Some(path) = path() else { return };
    let result = std::fs::create_dir_all(path.parent().unwrap())
        .and_then(|()| std::fs::write(&path, serde_json::to_vec(&state).unwrap_or_default()));
    if let Err(error) = result {
        tracing::warn!("Failed to save the window state: {error}");
    }
}
