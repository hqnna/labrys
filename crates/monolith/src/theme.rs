//! Color and size tokens, transcribed from Modrinth's `packages/assets/styles/variables.css`.

use gpui::{App, Global, Hsla, Rgba, rgb, rgba};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ThemeKind {
    Dark,
    Light,
    Oled,
}

#[derive(Clone, Debug)]
pub struct Theme {
    pub kind: ThemeKind,
    pub surface_1: Hsla,
    pub surface_1_5: Hsla,
    pub surface_2: Hsla,
    pub surface_2_5: Hsla,
    pub surface_3: Hsla,
    pub surface_4: Hsla,
    pub surface_5: Hsla,
    /// `--color-contrast`, Tailwind `text-contrast`.
    pub contrast: Hsla,
    /// `--color-base`, Tailwind `text-primary`.
    pub base: Hsla,
    /// `--color-secondary`, Tailwind `text-secondary`.
    pub secondary: Hsla,
    pub brand: Hsla,
    pub brand_highlight: Hsla,
    pub brand_shadow: Hsla,
    pub brand_stroke: Hsla,
    pub accent_contrast: Hsla,
    pub button_border: Hsla,
    pub button_bg_selected: Hsla,
    pub button_text_selected: Hsla,
    pub checkbox_bg: Hsla,
    pub avatar_outline: Hsla,
    pub scrollbar: Hsla,
    pub divider: Hsla,
    pub red: Hsla,
    pub orange: Hsla,
    pub green: Hsla,
    pub blue: Hsla,
    pub purple: Hsla,
    pub gray: Hsla,
    pub red_highlight: Hsla,
    pub orange_highlight: Hsla,
    pub green_highlight: Hsla,
    pub blue_highlight: Hsla,
    pub purple_highlight: Hsla,
    pub red_bg: Hsla,
    pub orange_bg: Hsla,
    pub green_bg: Hsla,
    pub blue_bg: Hsla,
    pub red_stroke: Hsla,
    pub orange_stroke: Hsla,
    pub blue_stroke: Hsla,
    pub link: Hsla,
    /// `--hover-brightness`: buttons brighten by this factor on hover.
    pub hover_brightness: f32,
    /// Right sidebar tint (`--brand-gradient-bg`), bottom and top stops.
    pub sidebar_gradient: (Hsla, Hsla),
    pub sidebar_button: Hsla,
    pub sidebar_border: Hsla,
    pub sidebar_fade: Hsla,
}

fn c(hex: u32) -> Hsla {
    rgb(hex).into()
}

fn ca(r: u8, g: u8, b: u8, a: f32) -> Hsla {
    Rgba {
        r: r as f32 / 255.,
        g: g as f32 / 255.,
        b: b as f32 / 255.,
        a,
    }
    .into()
}

impl Theme {
    pub fn dark() -> Self {
        Self {
            kind: ThemeKind::Dark,
            surface_1: c(0x16181c),
            surface_1_5: c(0x1a1c20),
            surface_2: c(0x1d1f23),
            surface_2_5: c(0x222429),
            surface_3: c(0x27292e),
            surface_4: c(0x34363c),
            surface_5: c(0x42444a),
            contrast: c(0xffffff),
            base: c(0xb0bac5),
            secondary: c(0x96a2b0),
            brand: c(0x1bd96a),
            brand_highlight: ca(27, 217, 106, 0.25),
            brand_shadow: ca(27, 217, 106, 0.7),
            brand_stroke: c(0x0e6d35),
            accent_contrast: c(0x000000),
            button_border: ca(193, 190, 209, 0.12),
            button_bg_selected: ca(27, 217, 106, 0.25),
            button_text_selected: c(0x1bd96a),
            checkbox_bg: c(0x1d1f23),
            avatar_outline: ca(255, 255, 255, 0.15),
            scrollbar: c(0x42444a),
            divider: c(0x34363c),
            red: c(0xff496e),
            orange: c(0xffa347),
            green: c(0x1bd96a),
            blue: c(0x4f9cff),
            purple: c(0xc78aff),
            gray: c(0x9fa4b3),
            red_highlight: ca(255, 73, 110, 0.25),
            orange_highlight: ca(255, 163, 71, 0.25),
            green_highlight: ca(27, 217, 106, 0.25),
            blue_highlight: ca(79, 156, 255, 0.25),
            purple_highlight: ca(199, 138, 255, 0.25),
            red_bg: ca(255, 73, 110, 0.2),
            orange_bg: ca(255, 163, 71, 0.2),
            green_bg: ca(27, 217, 106, 0.2),
            blue_bg: ca(79, 156, 255, 0.2),
            red_stroke: c(0x8b3145),
            orange_stroke: c(0x8b5e32),
            blue_stroke: c(0x335a8e),
            link: c(0x4f9cff),
            hover_brightness: 1.25,
            sidebar_gradient: (ca(14, 35, 19, 0.2), ca(55, 137, 73, 0.1)),
            sidebar_button: ca(255, 255, 255, 0.08),
            sidebar_border: ca(155, 255, 160, 0.08),
            sidebar_fade: c(0x171d1e),
        }
    }

    pub fn oled() -> Self {
        Self {
            kind: ThemeKind::Oled,
            surface_1: c(0x000000),
            surface_1_5: c(0x050506),
            surface_2: c(0x09090a),
            surface_2_5: c(0x0c0d11),
            surface_3: c(0x101013),
            surface_4: c(0x1b1b20),
            surface_5: c(0x35363c),
            checkbox_bg: c(0x1b1b20),
            avatar_outline: ca(255, 255, 255, 0.05),
            scrollbar: c(0x35363c),
            divider: c(0x1b1b20),
            sidebar_gradient: (ca(22, 66, 51, 0.15), ca(55, 137, 73, 0.1)),
            ..Self::dark()
        }
    }

    pub fn light() -> Self {
        Self {
            kind: ThemeKind::Light,
            surface_1: c(0xebebeb),
            surface_1_5: c(0xededed),
            surface_2: c(0xf5f5f5),
            surface_2_5: c(0xeef1f5),
            surface_3: c(0xf8f8f8),
            surface_4: c(0xffffff),
            surface_5: c(0xdddddd),
            contrast: c(0x1a202c),
            base: c(0x2c2e31),
            secondary: c(0x484d54),
            brand: c(0x00af5c),
            brand_highlight: ca(0, 175, 92, 0.25),
            brand_shadow: ca(0, 175, 92, 0.7),
            brand_stroke: c(0x0a7141),
            accent_contrast: c(0xffffff),
            button_border: ca(161, 161, 161, 0.35),
            button_bg_selected: c(0x00af5c),
            button_text_selected: c(0xffffff),
            checkbox_bg: c(0xffffff),
            avatar_outline: ca(0, 0, 0, 0.1),
            scrollbar: c(0x96a2b0),
            divider: c(0xdddddd),
            red: c(0xcb2245),
            orange: c(0xe08325),
            green: c(0x00af5c),
            blue: c(0x1f68c0),
            purple: c(0x8e32f3),
            gray: c(0x595b61),
            red_highlight: ca(203, 34, 69, 0.25),
            orange_highlight: ca(224, 131, 37, 0.25),
            green_highlight: ca(0, 175, 92, 0.25),
            blue_highlight: ca(31, 104, 192, 0.25),
            purple_highlight: ca(142, 50, 243, 0.25),
            red_bg: ca(203, 34, 69, 0.1),
            orange_bg: ca(224, 131, 37, 0.1),
            green_bg: ca(0, 175, 92, 0.1),
            blue_bg: ca(31, 104, 192, 0.1),
            red_stroke: c(0x9a1739),
            orange_stroke: c(0xa44419),
            blue_stroke: c(0x184174),
            link: c(0x1f68c0),
            hover_brightness: 0.9,
            sidebar_gradient: (ca(68, 182, 138, 0.175), ca(58, 250, 112, 0.125)),
            sidebar_button: ca(255, 255, 255, 0.5),
            sidebar_border: ca(32, 64, 32, 0.15),
            sidebar_fade: c(0xd0ece0),
        }
    }

    pub fn from_setting(theme: &theseus::prelude::Theme) -> Self {
        match theme {
            theseus::prelude::Theme::Light => Self::light(),
            theseus::prelude::Theme::Oled => Self::oled(),
            _ => Self::dark(),
        }
    }

    /// Applies `filter: brightness(--hover-brightness)` to a color.
    pub fn hover(&self, color: Hsla) -> Hsla {
        brightness(color, self.hover_brightness)
    }

    /// The modal backdrop gradient (top, bottom).
    pub fn modal_backdrop(&self) -> (Hsla, Hsla) {
        (ca(29, 48, 43, 0.52), ca(14, 21, 26, 0.95))
    }
}

/// Multiplies each RGB channel by `factor`, like CSS `filter: brightness()`.
pub fn brightness(color: Hsla, factor: f32) -> Hsla {
    let rgba: Rgba = color.into();
    Rgba {
        r: (rgba.r * factor).min(1.),
        g: (rgba.g * factor).min(1.),
        b: (rgba.b * factor).min(1.),
        a: rgba.a,
    }
    .into()
}

pub fn with_alpha(color: Hsla, alpha: f32) -> Hsla {
    Hsla { a: alpha, ..color }
}

impl Global for Theme {}

pub trait ActiveTheme {
    fn theme(&self) -> &Theme;
}

impl ActiveTheme for App {
    fn theme(&self) -> &Theme {
        self.global::<Theme>()
    }
}

#[allow(dead_code)]
pub fn transparent() -> Hsla {
    rgba(0x00000000).into()
}
