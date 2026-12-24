//! `keybinds.ts`: Minecraft key tokens (`key.keyboard.w`, `key.mouse.left`) from GPUI input,
//! their display labels, and the conflict grouping.

use gpui::{Keystroke, MouseButton, NavigationDirection};

/// `keyboardCodeTokens` for the keys GPUI names: the Minecraft identifier of a key name.
fn keyboard_identifier(key: &str) -> Option<String> {
    let mut chars = key.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        if c.is_ascii_alphabetic() {
            return Some(c.to_ascii_lowercase().to_string());
        }
        if c.is_ascii_digit() {
            return Some(c.to_string());
        }
    }
    if let Some(n) = key.strip_prefix('f').and_then(|n| n.parse::<u32>().ok())
        && (1..=25).contains(&n)
    {
        return Some(format!("f{n}"));
    }
    let token = match key {
        "escape" => "escape",
        "-" => "minus",
        "=" => "equal",
        "backspace" => "backspace",
        "tab" => "tab",
        "[" => "left.bracket",
        "]" => "right.bracket",
        "enter" => "enter",
        ";" => "semicolon",
        "'" => "apostrophe",
        "`" => "grave.accent",
        "\\" => "backslash",
        "," => "comma",
        "." => "period",
        "/" => "slash",
        "space" => "space",
        "capslock" => "caps.lock",
        "numlock" => "num.lock",
        "scrolllock" => "scroll.lock",
        "printscreen" => "print.screen",
        "pause" => "pause",
        "home" => "home",
        "up" => "up",
        "pageup" => "page.up",
        "left" => "left",
        "right" => "right",
        "end" => "end",
        "down" => "down",
        "pagedown" => "page.down",
        "insert" => "insert",
        "delete" => "delete",
        "menu" => "menu",
        "shift" => "left.shift",
        "control" => "left.control",
        "alt" => "left.alt",
        "platform" => "left.win",
        _ => return None,
    };
    Some(token.to_string())
}

/// `minecraftKeyTokenFromKeyboardEvent`. A modifier tapped on its own arrives as a keystroke
/// named after it, without a side, so it maps to the left key.
pub fn token_from_keystroke(keystroke: &Keystroke) -> Option<String> {
    keyboard_identifier(&keystroke.key).map(|id| format!("key.keyboard.{id}"))
}

/// `minecraftMouseTokenFromButton`.
pub fn token_from_mouse(button: MouseButton) -> String {
    match button {
        MouseButton::Left => "key.mouse.left".into(),
        MouseButton::Middle => "key.mouse.middle".into(),
        MouseButton::Right => "key.mouse.right".into(),
        MouseButton::Navigate(NavigationDirection::Back) => "key.mouse.4".into(),
        MouseButton::Navigate(NavigationDirection::Forward) => "key.mouse.5".into(),
    }
}

fn keyboard_label(identifier: &str) -> String {
    let named = |id: &str| -> Option<String> {
        Some(match id {
            "escape" => fl!("app-settings-game-options-keybind-key-escape"),
            "minus" => "-".into(),
            "equal" => "=".into(),
            "backspace" => fl!("app-settings-game-options-keybind-key-backspace"),
            "tab" => fl!("app-settings-game-options-keybind-key-tab"),
            "left.bracket" => "[".into(),
            "right.bracket" => "]".into(),
            "enter" => fl!("app-settings-game-options-keybind-key-enter"),
            "left.control" => fl!("app-settings-game-options-keybind-key-left-control"),
            "semicolon" => ";".into(),
            "apostrophe" => "'".into(),
            "grave.accent" => "`".into(),
            "left.shift" => fl!("app-settings-game-options-keybind-key-left-shift"),
            "backslash" => "\\".into(),
            "comma" => ",".into(),
            "period" => ".".into(),
            "slash" => "/".into(),
            "right.shift" => fl!("app-settings-game-options-keybind-key-right-shift"),
            "left.alt" => fl!("app-settings-game-options-keybind-key-left-alt"),
            "space" => fl!("app-settings-game-options-keybind-key-space"),
            "caps.lock" => fl!("app-settings-game-options-keybind-key-caps-lock"),
            "num.lock" => fl!("app-settings-game-options-keybind-key-num-lock"),
            "scroll.lock" => fl!("app-settings-game-options-keybind-key-scroll-lock"),
            "keypad.subtract" => "-".into(),
            "keypad.add" => "+".into(),
            "keypad.decimal" => ".".into(),
            "keypad.equal" => "=".into(),
            "keypad.enter" => fl!("app-settings-game-options-keybind-key-enter"),
            "right.control" => fl!("app-settings-game-options-keybind-key-right-control"),
            "keypad.divide" => "/".into(),
            "keypad.multiply" => "*".into(),
            "print.screen" => fl!("app-settings-game-options-keybind-key-print-screen"),
            "right.alt" => fl!("app-settings-game-options-keybind-key-right-alt"),
            "pause" => fl!("app-settings-game-options-keybind-key-pause"),
            "home" => fl!("app-settings-game-options-keybind-key-home"),
            "up" => fl!("app-settings-game-options-keybind-key-arrow-up"),
            "page.up" => fl!("app-settings-game-options-keybind-key-page-up"),
            "left" => fl!("app-settings-game-options-keybind-key-arrow-left"),
            "right" => fl!("app-settings-game-options-keybind-key-arrow-right"),
            "end" => fl!("app-settings-game-options-keybind-key-end"),
            "down" => fl!("app-settings-game-options-keybind-key-arrow-down"),
            "page.down" => fl!("app-settings-game-options-keybind-key-page-down"),
            "insert" => fl!("app-settings-game-options-keybind-key-insert"),
            "delete" => fl!("app-settings-game-options-keybind-key-delete"),
            "menu" => fl!("app-settings-game-options-keybind-key-menu"),
            "left.win" => fl!("app-settings-game-options-keybind-key-left-super"),
            "right.win" => fl!("app-settings-game-options-keybind-key-right-super"),
            _ => return None,
        })
    };
    if identifier == "unknown" {
        return fl!("app-settings-game-options-keybind-key-unbound").into();
    }
    let single = identifier.len() == 1;
    if single && identifier.chars().all(|c| c.is_ascii_lowercase()) {
        return identifier.to_uppercase();
    }
    if single && identifier.chars().all(|c| c.is_ascii_digit()) {
        return identifier.into();
    }
    if let Some(n) = identifier.strip_prefix('f').and_then(|n| n.parse::<u32>().ok())
        && (1..=25).contains(&n)
    {
        return identifier.to_uppercase();
    }
    if let Some(key) = identifier.strip_prefix("keypad.") {
        let key = named(identifier).unwrap_or_else(|| key.to_string());
        return fl!("app-settings-game-options-keybind-key-keypad-key", key = key);
    }
    if let Some(label) = named(identifier) {
        return label.into();
    }
    identifier
        .split('.')
        .map(|part| {
            let mut chars = part.chars();
            chars.next().map(|c| c.to_uppercase().collect::<String>() + chars.as_str()).unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn modifier_label(modifier: &str) -> String {
    match modifier.to_uppercase().as_str() {
        "CONTROL" | "CTRL" => fl!("app-settings-game-options-keybind-modifier-control").into(),
        "SHIFT" => fl!("app-settings-game-options-keybind-modifier-shift").into(),
        "ALT" => fl!("app-settings-game-options-keybind-modifier-alt").into(),
        "META" | "SUPER" => fl!("app-settings-game-options-keybind-modifier-super").into(),
        _ => modifier.to_string(),
    }
}

/// `formatMinecraftKeybind` (non-macOS labels).
pub fn format_keybind(value: &str) -> String {
    let (key, modifier) = match value.find(':') {
        Some(i) => (&value[..i], Some(&value[i + 1..])),
        None => (value, None),
    };
    let label = if let Some(id) = key.strip_prefix("key.keyboard.") {
        keyboard_label(id)
    } else if key == "key.mouse.left" {
        fl!("app-settings-game-options-keybind-mouse-left").into()
    } else if key == "key.mouse.right" {
        fl!("app-settings-game-options-keybind-mouse-right").into()
    } else if key == "key.mouse.middle" {
        fl!("app-settings-game-options-keybind-mouse-middle").into()
    } else if let Some(button) = key.strip_prefix("key.mouse.") {
        fl!("app-settings-game-options-keybind-mouse-button", button = button)
    } else if let Some(code) = key.strip_prefix("scancode.") {
        fl!("app-settings-game-options-keybind-scancode", code = code)
    } else {
        fl!("app-settings-game-options-keybind-key-unknown").into()
    };
    match modifier {
        Some(modifier) if !modifier.is_empty() && key != "key.keyboard.unknown" => {
            let mut parts: Vec<String> =
                modifier.split(['+', ':']).filter(|p| !p.is_empty()).map(modifier_label).collect();
            parts.push(label);
            parts.join(" + ")
        }
        _ => label,
    }
}

/// `minecraftKeybindConflictKey`: debug keys only clash with other debug keys.
pub fn conflict_key(option_id: &str, value: &str) -> Option<String> {
    let normalized = value.trim().to_lowercase();
    if normalized.is_empty() || normalized == "key.keyboard.unknown" || option_id == "key.debug.modifier" {
        return None;
    }
    if option_id.starts_with("key.debug.") && option_id != "key.debug.overlay" {
        return Some(format!("debug:{normalized}"));
    }
    Some(format!("direct:{normalized}"))
}
