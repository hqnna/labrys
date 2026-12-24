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
    let named = |id: &str| -> Option<&'static str> {
        Some(match id {
            "escape" => "Escape",
            "minus" => "-",
            "equal" => "=",
            "backspace" => "Backspace",
            "tab" => "Tab",
            "left.bracket" => "[",
            "right.bracket" => "]",
            "enter" => "Enter",
            "left.control" => "Left Ctrl",
            "semicolon" => ";",
            "apostrophe" => "'",
            "grave.accent" => "`",
            "left.shift" => "Left Shift",
            "backslash" => "\\",
            "comma" => ",",
            "period" => ".",
            "slash" => "/",
            "right.shift" => "Right Shift",
            "left.alt" => "Left Alt",
            "space" => "Space",
            "caps.lock" => "Caps Lock",
            "num.lock" => "Num Lock",
            "scroll.lock" => "Scroll Lock",
            "keypad.subtract" => "-",
            "keypad.add" => "+",
            "keypad.decimal" => ".",
            "keypad.equal" => "=",
            "keypad.enter" => "Enter",
            "right.control" => "Right Ctrl",
            "keypad.divide" => "/",
            "keypad.multiply" => "*",
            "print.screen" => "Print Screen",
            "right.alt" => "Right Alt",
            "pause" => "Pause",
            "home" => "Home",
            "up" => "Up Arrow",
            "page.up" => "Page Up",
            "left" => "Left Arrow",
            "right" => "Right Arrow",
            "end" => "End",
            "down" => "Down Arrow",
            "page.down" => "Page Down",
            "insert" => "Insert",
            "delete" => "Delete",
            "menu" => "Menu",
            "left.win" => "Left Super",
            "right.win" => "Right Super",
            _ => return None,
        })
    };
    if identifier == "unknown" {
        return "Unbound".into();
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
        let key = named(identifier).map(str::to_string).unwrap_or_else(|| key.to_string());
        return format!("Numpad {key}");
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
        "CONTROL" | "CTRL" => "Ctrl".into(),
        "SHIFT" => "Shift".into(),
        "ALT" => "Alt".into(),
        "META" | "SUPER" => "Super".into(),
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
        "Left Mouse".into()
    } else if key == "key.mouse.right" {
        "Right Mouse".into()
    } else if key == "key.mouse.middle" {
        "Middle Mouse".into()
    } else if let Some(button) = key.strip_prefix("key.mouse.") {
        format!("Mouse {button}")
    } else if let Some(code) = key.strip_prefix("scancode.") {
        format!("Scancode {code}")
    } else {
        "Unknown key".into()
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
