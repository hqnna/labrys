//! Port of `ButtonFrame` / `Button` / `IconButton` from `@modrinth/ui`.

use gpui::{
    AnyElement, App, BoxShadow, ClickEvent, ElementId, FontWeight, Hsla, InteractiveElement,
    IntoElement, ParentElement, RenderOnce, SharedString, StatefulInteractiveElement,
    Styled, Window, div, prelude::FluentBuilder as _, px, relative,
};

use super::{TooltipExt as _, anim, icon_sized};
use crate::theme::{ActiveTheme as _, Theme};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ButtonColor {
    #[default]
    Brand,
    Red,
    Orange,
    Green,
    Blue,
}

impl ButtonColor {
    fn fill(self, t: &Theme) -> Hsla {
        match self {
            Self::Brand => t.brand,
            Self::Red => t.red,
            Self::Orange => t.orange,
            Self::Green => t.green,
            Self::Blue => t.blue,
        }
    }

    fn stroke(self, t: &Theme) -> Hsla {
        match self {
            Self::Red => t.red_stroke,
            Self::Orange => t.orange_stroke,
            Self::Blue => t.blue_stroke,
            _ => t.brand_stroke,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ButtonKind {
    #[default]
    Base,
    Colored(ButtonColor),
    Outlined(Option<ButtonColor>),
    Quiet(Option<ButtonColor>),
    /// Quiet at rest; fills with the color on hover (`interaction="filled"`).
    QuietFilled(ButtonColor),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ButtonSize {
    Xs,
    Sm,
    #[default]
    Md,
    Lg,
    Xl,
}

impl ButtonSize {
    /// (height, horizontal padding, gap, radius, text size, icon size)
    fn metrics(self) -> (f32, f32, f32, f32, f32, f32) {
        match self {
            Self::Xs => (28., 6., 4., 8., 14., 16.),
            Self::Sm => (32., 6., 4., 10., 14., 16.),
            Self::Md => (36., 10., 6., 12., 16., 20.),
            Self::Lg => (40., 16., 8., 14., 16., 20.),
            Self::Xl => (48., 14., 8., 16., 16., 24.),
        }
    }
}

/// `duration-150` of the hover and press transitions.
const INTERACTION: std::time::Duration = std::time::Duration::from_millis(150);
/// `active:scale-[0.97]`.
const PRESSED_SCALE: f32 = 0.97;

type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

#[derive(IntoElement)]
pub struct Button {
    id: ElementId,
    label: Option<SharedString>,
    icon: Option<SharedString>,
    trailing_icon: Option<SharedString>,
    kind: ButtonKind,
    size: ButtonSize,
    circular: bool,
    square_left: bool,
    square_right: bool,
    disabled: bool,
    full_width: bool,
    tooltip: Option<SharedString>,
    icon_size: Option<gpui::Pixels>,
    on_click: Option<ClickHandler>,
    custom: Option<AnyElement>,
}

impl Button {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            label: None,
            icon: None,
            trailing_icon: None,
            kind: ButtonKind::Base,
            size: ButtonSize::Md,
            circular: false,
            square_left: false,
            square_right: false,
            disabled: false,
            full_width: false,
            tooltip: None,
            icon_size: None,
            on_click: None,
            custom: None,
        }
    }

    /// A round, icon-only button (`IconButton`), labelled by its tooltip.
    pub fn icon_button(id: impl Into<ElementId>, icon: &str, label: impl AsRef<str>) -> Self {
        Self::new(id).icon(icon).circular(true).tooltip(label.as_ref().to_string())
    }

    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn icon(mut self, icon: &str) -> Self {
        self.icon = Some(icon.to_string().into());
        self
    }

    pub fn trailing_icon(mut self, icon: &str) -> Self {
        self.trailing_icon = Some(icon.to_string().into());
        self
    }

    pub fn icon_size(mut self, size: gpui::Pixels) -> Self {
        self.icon_size = Some(size);
        self
    }

    pub fn kind(mut self, kind: ButtonKind) -> Self {
        self.kind = kind;
        self
    }

    pub fn size(mut self, size: ButtonSize) -> Self {
        self.size = size;
        self
    }

    /// Squares the left corners, for a button that follows another in a `ButtonGroup`.
    pub fn square_left(mut self) -> Self {
        self.square_left = true;
        self
    }

    /// Squares the right corners, for a button that precedes another in a `ButtonGroup`.
    pub fn square_right(mut self) -> Self {
        self.square_right = true;
        self
    }

    pub fn circular(mut self, circular: bool) -> Self {
        self.circular = circular;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn full_width(mut self) -> Self {
        self.full_width = true;
        self
    }

    pub fn tooltip(mut self, tooltip: impl Into<SharedString>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }

    /// Replaces the icon slot with arbitrary content, such as an avatar.
    pub fn custom(mut self, element: impl IntoElement) -> Self {
        self.custom = Some(element.into_any_element());
        self
    }

    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Box::new(f));
        self
    }
}

impl RenderOnce for Button {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.theme().clone();
        let (height, pad_x, gap, radius, text_size, icon_px) = self.size.metrics();
        let icon_px = self.icon_size.unwrap_or(px(icon_px));
        let icon_only = self.label.is_none();

        // Background, text, icon colors and whether hover fills with a color.
        let (bg, fg, icon_fg) = match self.kind {
            ButtonKind::Base => (Some(t.surface_4), t.contrast, t.base),
            ButtonKind::Colored(c) => (Some(c.fill(&t)), t.accent_contrast, t.accent_contrast),
            ButtonKind::Outlined(c) => (
                None,
                c.map_or(t.contrast, |c| c.fill(&t)),
                c.map_or(t.base, |c| c.fill(&t)),
            ),
            ButtonKind::Quiet(c) => {
                let color = c.map_or(t.base, |c| c.fill(&t));
                (None, color, color)
            }
            ButtonKind::QuietFilled(c) => (None, c.fill(&t), c.fill(&t)),
        };
        let hover_bg = match self.kind {
            ButtonKind::Quiet(_) => Some(t.hover(t.surface_4)),
            ButtonKind::QuietFilled(c) => Some(c.fill(&t)),
            _ => bg.map(|bg| t.hover(bg)),
        };
        let hover_fg = match self.kind {
            ButtonKind::QuietFilled(_) => t.accent_contrast,
            _ => t.hover(fg),
        };
        let hover_icon = match self.kind {
            ButtonKind::QuietFilled(_) => t.accent_contrast,
            _ => t.hover(icon_fg),
        };
        let shadows = match self.kind {
            ButtonKind::Base => vec![
                ring(t.surface_5, true),
                BoxShadow::new(px(0.), px(1.), gpui::hsla(0., 0., 0., 0.12)).blur_radius(px(1.)),
            ],
            ButtonKind::Colored(c) => vec![
                ring(c.stroke(&t), false),
                BoxShadow::new(px(0.), px(2.), gpui::hsla(0., 0., 0., 0.04)).blur_radius(px(4.)),
                BoxShadow::new(px(0.), px(5.), gpui::hsla(0., 0., 0., 0.04)).blur_radius(px(8.)),
            ],
            // GPUI paints outset shadows under transparent fills, so outlines use a border.
            ButtonKind::Outlined(_) => vec![],
            _ => vec![],
        };

        let disabled = self.disabled;
        let group: SharedString = format!("btn-{:?}", self.id).into();
        // `transition-[background-color,color,box-shadow,filter,opacity,transform] duration-150
        // ease-out` with `enabled:active:scale-[0.97]`.
        let ix = (!disabled).then(|| anim::interact((self.id.clone(), "ix"), INTERACTION, anim::tw_ease_out, window, cx));
        let (hover, press) = ix.as_ref().map_or((0., 0.), |ix| (ix.hover, ix.press));
        let fg = anim::mix(fg, hover_fg, hover);
        let icon_fg = anim::mix(icon_fg, hover_icon, hover);
        let fill = match (bg, hover_bg) {
            (Some(bg), Some(hover_bg)) => Some(anim::mix(bg, hover_bg, hover)),
            (None, Some(hover_bg)) if hover > 0. => Some(anim::mix(hover_bg.opacity(0.), hover_bg, hover)),
            (bg, _) => bg,
        };
        let radius = if self.circular { px(9999.) } else { px(radius) };
        let inset = relative((1. - anim::lerp(1., PRESSED_SCALE, press)) / 2.);
        let mut chrome = div()
            .absolute()
            .top(inset)
            .bottom(inset)
            .left(inset)
            .right(inset)
            .rounded(radius)
            .when(self.square_left, |el| el.rounded_l(px(0.)))
            .when(self.square_right, |el| el.rounded_r(px(0.)))
            .shadow(shadows);
        if let Some(fill) = fill {
            chrome = chrome.bg(fill);
        }
        let mut el = div()
            .id(self.id)
            .group(group)
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .h(px(height))
            .gap(px(gap))
            .text_size(px(text_size))
            .line_height(px(20.))
            .font_weight(if self.size == ButtonSize::Xl { FontWeight::EXTRA_BOLD } else { FontWeight::SEMIBOLD })
            .text_color(fg)
            .whitespace_nowrap();
        if icon_only {
            el = el.w(px(height));
        } else {
            el = el.px(px(pad_x));
        }
        if self.full_width {
            el = el.w_full();
        }
        // Borders live on the chrome so they scale with it; the button keeps a clear one of the
        // same width so its layout doesn't change.
        if let ButtonKind::Outlined(c) = self.kind {
            chrome = chrome.border_1().border_color(c.map_or(t.surface_5, |c| c.fill(&t)));
            el = el.border_1().border_color(gpui::transparent_black());
        }
        if let ButtonKind::Colored(_) = self.kind {
            chrome = chrome.border_t_1().border_color(gpui::hsla(0., 0., 1., 0.3));
            el = el.border_t_1().border_color(gpui::transparent_black());
        }
        el = el.child(chrome);
        if disabled {
            el = el.opacity(0.5).cursor_not_allowed();
        } else {
            el = el.cursor_pointer();
            el = el.on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation());
            if let Some(on_click) = self.on_click {
                el = el.on_click(move |event, window, cx| {
                    cx.stop_propagation();
                    on_click(event, window, cx)
                });
            }
            // Listeners run last-registered first and stop at `stop_propagation`, so these
            // go last to see every press.
            if let Some(ix) = &ix {
                el = ix.listen(el);
            }
        }
        if let Some(tooltip) = self.tooltip {
            el = el.tooltip_text(tooltip);
        }

        let icon_el = |name: SharedString| icon_sized(&name, icon_px, icon_fg);
        if let Some(custom) = self.custom {
            el = el.child(custom);
        } else if let Some(name) = self.icon.clone() {
            el = el.child(icon_el(name));
        }
        if let Some(label) = self.label {
            el = el.child(label);
        }
        if let Some(name) = self.trailing_icon {
            el = el.child(icon_el(name));
        }
        el
    }
}

/// A 1px ring drawn with a box shadow, like Tailwind's `ring-1`.
pub fn ring(color: Hsla, inset: bool) -> BoxShadow {
    let shadow = BoxShadow::new(px(0.), px(0.), color).spread_radius(px(1.));
    if inset { shadow.inset() } else { shadow }
}
