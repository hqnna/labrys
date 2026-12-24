//! Port of `Avatar.vue`: rounded image with a cube fallback and an id-based tint.

use std::path::PathBuf;

use gpui::{
    App, Hsla, ImageSource, StyledImage as _, IntoElement, ParentElement, Pixels, RenderOnce, SharedString, Styled,
    Window, div, img,
};

use crate::theme::{ActiveTheme as _, Theme};

#[derive(Clone)]
pub enum AvatarSource {
    None,
    Url(SharedString),
    Path(PathBuf),
}

impl AvatarSource {
    pub fn from_icon(path: Option<&str>) -> Self {
        match path {
            None | Some("") => Self::None,
            Some(p) if p.starts_with("http://") || p.starts_with("https://") => {
                Self::Url(p.to_string().into())
            }
            Some(p) => Self::Path(PathBuf::from(p)),
        }
    }
}

#[derive(IntoElement)]
pub struct Avatar {
    source: AvatarSource,
    size: Pixels,
    radius: Option<Pixels>,
    circle: bool,
    tint_by: Option<SharedString>,
    raised: bool,
    grayscale: bool,
}

impl Avatar {
    pub fn new(source: AvatarSource, size: Pixels) -> Self {
        Self { source, size, radius: None, circle: false, tint_by: None, raised: false, grayscale: false }
    }

    pub fn circle(mut self) -> Self {
        self.circle = true;
        self
    }

    pub fn radius(mut self, radius: Pixels) -> Self {
        self.radius = Some(radius);
        self
    }

    pub fn tint_by(mut self, key: impl Into<SharedString>) -> Self {
        self.tint_by = Some(key.into());
        self
    }

    pub fn raised(mut self) -> Self {
        self.raised = true;
        self
    }

    /// Draws the image in grayscale, like the `grayscale` class on offline friends.
    pub fn grayscale(mut self, grayscale: bool) -> Self {
        self.grayscale = grayscale;
        self
    }
}

/// The faint per-id hue tint: `color-mix(in oklch, button-bg, oklch(50% 75% hue) 5%)`.
pub fn tint(theme: &Theme, base: Hsla, key: &str) -> Hsla {
    let mut hash: i32 = 0;
    for ch in key.encode_utf16() {
        hash = (hash << 5).wrapping_sub(hash).wrapping_add(ch as i32);
    }
    let hue = (hash.unsigned_abs() % 360) as f32 / 360.;
    let accent: gpui::Rgba = gpui::hsla(hue, 0.75, 0.5, 1.).into();
    let base_rgb: gpui::Rgba = base.into();
    let _ = theme;
    gpui::Rgba {
        r: base_rgb.r * 0.95 + accent.r * 0.05,
        g: base_rgb.g * 0.95 + accent.g * 0.05,
        b: base_rgb.b * 0.95 + accent.b * 0.05,
        a: 1.,
    }
    .into()
}

impl RenderOnce for Avatar {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.theme();
        let size = self.size;
        let radius = if self.circle {
            size / 2.
        } else {
            self.radius.unwrap_or(size * (16. / 96.))
        };
        let mut bg = if self.raised { t.surface_3 } else { t.surface_4 };
        if let Some(key) = &self.tint_by {
            bg = tint(t, bg, key);
        }
        let outline = t.avatar_outline;
        let fallback = move || {
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(super::icon_sized("cube-fallback", size, gpui::rgb(0x9a9a9a).into()))
                .into_any_element()
        };
        let source: Option<ImageSource> = match self.source {
            AvatarSource::None => None,
            AvatarSource::Url(url) => Some(url.to_string().as_str().into()),
            AvatarSource::Path(path) => Some(path.into()),
        };
        div()
            .flex_none()
            .size(size)
            .rounded(radius)
            .bg(bg)
            .overflow_hidden()
            .relative()
            .child(match source {
                Some(source) => img(source)
                    .size(size)
                    .rounded(radius)
                    .object_fit(gpui::ObjectFit::Contain)
                    .grayscale(self.grayscale)
                    .with_fallback(fallback)
                    .into_any_element(),
                None => fallback(),
            })
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded(radius)
                    .border_1()
                    .border_color(outline),
            )
    }
}
