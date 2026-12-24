//! `EditSkinModal.vue`: add or edit a skin's texture, arm style, and cape.

use std::sync::Arc;

use base64::Engine as _;
use gpui::{
    AppContext as _, Context, Entity, FontWeight, ImageSource, InteractiveElement, IntoElement, ParentElement,
    PathPromptOptions, Render, RenderImage, SharedString, StatefulInteractiveElement, Styled, WeakEntity, Window, div,
    img, prelude::FluentBuilder as _, px,
};
use image::{Frame, RgbaImage};
use modrinth_skin_rendering::{ArmModel, SkinTexture, Texture};
use theseus::minecraft_skins::{self as skins, Bytes, Cape, MinecraftSkinVariant, Skin, SkinSource};
use url::Url;

use super::preview::{Framing, SkinPreview, fetch_texture};
use super::SkinsPage;
use crate::theme::ActiveTheme as _;
use crate::ui::{Button, ButtonColor, ButtonKind, ModalFrame, TextSize as _, TooltipExt as _, close_modal, icon_sized};

fn data_url(bytes: &[u8]) -> Url {
    Url::parse(&format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)))
        .expect("a base64 data URL is valid")
}

/// The front of a cape texture (`magical-cape-transform`): the 10×16 area at (1, 1), as BGRA.
/// GPUI scales images smoothly, so the texels are enlarged here with nearest-neighbor to 120×192,
/// sharp at the 60×96 thumbnail on 2× displays, like the original's `image-rendering: pixelated`.
fn cape_front(png: &[u8]) -> anyhow::Result<RenderImage> {
    const OUT_W: u32 = 120;
    let texture = Texture::from_png(png)?;
    let scale = (texture.width() / 64).max(1);
    let zoom = OUT_W.div_ceil(10 * scale).max(1);
    let (w, h) = (10 * scale * zoom, 16 * scale * zoom);
    let mut bytes = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let [r, g, b, a] = texture.get(scale + x / zoom, scale + y / zoom);
            bytes.extend_from_slice(&[b, g, r, a]);
        }
    }
    let buffer = RgbaImage::from_raw(w, h, bytes).ok_or_else(|| anyhow::anyhow!("bad cape size"))?;
    Ok(RenderImage::new(vec![Frame::new(buffer)]))
}

pub struct SkinEditModal {
    page: WeakEntity<SkinsPage>,
    skin: Option<Skin>,
    upload: Option<Vec<u8>>,
    capes: Vec<Cape>,
    cape_images: Vec<(uuid::Uuid, Arc<RenderImage>)>,
    demo: bool,
    variant: MinecraftSkinVariant,
    cape: Option<uuid::Uuid>,
    preview: Entity<SkinPreview>,
    saving: bool,
}

impl SkinEditModal {
    pub fn new(
        page: WeakEntity<SkinsPage>,
        skin: Option<Skin>,
        upload: Option<Vec<u8>>,
        mut capes: Vec<Cape>,
        demo: bool,
        cx: &mut Context<Self>,
    ) -> Self {
        capes.sort_by_key(|c| c.name.to_lowercase());
        let variant = match (&skin, &upload) {
            (Some(skin), _) => skin.variant,
            (None, Some(bytes)) => match SkinTexture::from_png(bytes).map(|s| s.detect_arm_model()) {
                Ok(ArmModel::Slim) => MinecraftSkinVariant::Slim,
                _ => MinecraftSkinVariant::Classic,
            },
            (None, None) => MinecraftSkinVariant::Classic,
        };
        let cape = skin.as_ref().and_then(|s| s.cape_id).filter(|id| capes.iter().any(|c| c.id == *id));
        let preview = cx.new(|cx| SkinPreview::new(Framing::Modal, cx));
        for c in &capes {
            let (id, url) = (c.id, (*c.texture).clone());
            let task = crate::backend::run(async move { Ok(fetch_texture(&url).await?) });
            cx.spawn(async move |this, cx| {
                let Ok(bytes) = task.await else { return };
                let Ok(image) = cape_front(&bytes) else { return };
                let _ = this.update(cx, |this, cx| {
                    this.cape_images.push((id, Arc::new(image)));
                    cx.notify();
                });
            })
            .detach();
        }
        let mut this =
            Self { page, skin, upload, capes, cape_images: Vec::new(), demo, variant, cape, preview, saving: false };
        this.sync_preview(cx);
        this
    }

    fn texture_url(&self) -> Option<Url> {
        match (&self.upload, &self.skin) {
            (Some(bytes), _) => Some(data_url(bytes)),
            (None, Some(skin)) => Some((*skin.texture).clone()),
            (None, None) => None,
        }
    }

    fn sync_preview(&mut self, cx: &mut Context<Self>) {
        let Some(texture) = self.texture_url() else { return };
        let cape = self.cape.and_then(|id| self.capes.iter().find(|c| c.id == id)).map(|c| (*c.texture).clone());
        let variant = self.variant;
        self.preview.update(cx, |p, cx| p.set_skin(&texture, variant, cape.as_ref(), cx));
    }

    fn has_edits(&self) -> bool {
        match &self.skin {
            None => true,
            Some(skin) => self.upload.is_some() || self.variant != skin.variant || self.cape != skin.cape_id,
        }
    }

    fn save_tooltip(&self) -> Option<String> {
        if self.saving {
            Some(fl!("app-skins-modal-saving-tooltip"))
        } else if self.demo {
            Some(fl!("app-skins-modal-demo-save-tooltip"))
        } else if self.skin.is_none() && self.upload.is_none() {
            Some(fl!("app-skins-modal-upload-skin-first-tooltip"))
        } else if self.skin.is_some() && !self.has_edits() {
            Some(fl!("app-skins-modal-make-edit-first-tooltip"))
        } else {
            None
        }
    }

    fn replace_texture(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: None });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            let result = crate::backend::run(async move { Ok(skins::get_dragged_skin_data(&path).await?.to_vec()) }).await;
            let _ = this.update(cx, |this, cx| match result {
                Ok(bytes) => {
                    this.upload = Some(bytes);
                    this.sync_preview(cx);
                    cx.notify();
                }
                Err(error) => crate::pages::instance::show_error(&fl!("servers-manage-handle-error-title"), &error, cx),
            });
        })
        .detach();
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        if self.save_tooltip().is_some() {
            return;
        }
        self.saving = true;
        cx.notify();
        let skin = self.skin.clone();
        let upload = self.upload.clone();
        let variant = self.variant;
        let cape = self.cape.and_then(|id| self.capes.iter().find(|c| c.id == id)).cloned();
        let task = crate::backend::run(async move {
            match skin {
                None => {
                    let bytes = upload.unwrap_or_default();
                    let new = Skin {
                        texture_key: Arc::from(""),
                        name: None,
                        section: None,
                        variant,
                        cape_id: cape.as_ref().map(|c| c.id),
                        texture: Arc::new(data_url(&bytes)),
                        source: SkinSource::Custom,
                        is_equipped: false,
                    };
                    skins::save_custom_skin(new, Bytes::from(bytes), variant, cape, true).await?;
                    Ok(false)
                }
                Some(skin) => {
                    let replace = upload.is_some();
                    let bytes = match upload {
                        Some(bytes) => bytes,
                        None => fetch_texture(&skin.texture).await?,
                    };
                    let equipped = skin.is_equipped;
                    let updated = skins::save_custom_skin(skin, Bytes::from(bytes), variant, cape, replace).await?;
                    if equipped {
                        skins::equip_skin(updated).await?;
                    }
                    Ok(equipped)
                }
            }
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.saving = false;
                match result {
                    Ok(applied) => {
                        close_modal(cx);
                        let _ = this.page.update(cx, |page, cx| {
                            page.reload(cx);
                            if applied {
                                page.schedule_flush(cx);
                            }
                        });
                    }
                    Err(error) => crate::pages::instance::show_error(&fl!("servers-manage-handle-error-title"), &error, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn select_cape(&mut self, cape: Option<uuid::Uuid>, cx: &mut Context<Self>) {
        self.cape = cape;
        self.sync_preview(cx);
        cx.notify();
    }
}

fn section_title(text: String, cx: &gpui::App) -> impl IntoElement {
    div().mb(px(8.)).text_base_tw().font_weight(FontWeight::SEMIBOLD).text_color(cx.theme().contrast).child(text)
}

impl Render for SkinEditModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let editing = self.skin.is_some();
        let can_edit_model = !self.skin.as_ref().is_some_and(|s| matches!(s.source, SkinSource::Default));

        let radio = |id: &'static str, label: String, value: MinecraftSkinVariant, cx: &mut Context<Self>| {
            let on = self.variant == value;
            div()
                .id(id)
                .flex()
                .items_center()
                .gap(px(8.))
                .p(px(8.))
                .rounded(px(12.))
                .font_weight(FontWeight::MEDIUM)
                .cursor_pointer()
                .text_color(if on { t.contrast } else { t.base })
                .when(on, |el| el.bg(t.surface_4))
                .hover(|s| s.bg(t.surface_4))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.variant = value;
                    this.sync_preview(cx);
                    cx.notify();
                }))
                .child(if on {
                    icon_sized("radio-button-checked", px(20.), t.brand)
                } else {
                    icon_sized("radio-button", px(20.), t.base)
                })
                .child(label)
        };

        let cape_frame = |id: SharedString, on: bool| {
            div()
                .id(id)
                .p(px(3.))
                .rounded(px(8.))
                .cursor_pointer()
                .bg(if on { t.brand } else { t.surface_4 })
                .hover(|s| s.opacity(0.9))
        };
        let mut capes: Vec<gpui::AnyElement> = vec![cape_frame("cape-none".into(), self.cape.is_none())
            .tooltip_text(fl!("app-skins-modal-no-cape-tooltip"))
            .on_click(cx.listener(|this, _, _, cx| this.select_cape(None, cx)))
            .child(
                div()
                    .w(px(60.))
                    .h(px(96.))
                    .rounded(px(5.))
                    .bg(t.surface_4)
                    .when(self.cape.is_none(), |el| el.bg(t.surface_4.blend(t.brand_highlight)))
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(4.))
                    .text_xs_tw()
                    .text_color(if self.cape.is_none() { t.brand } else { t.base })
                    .child(icon_sized("x", px(12.), if self.cape.is_none() { t.brand } else { t.base }))
                    .child(fl!("app-skins-modal-none-cape-option")),
            )
            .into_any_element()];
        for cape in &self.capes {
            let id = cape.id;
            let image = self.cape_images.iter().find(|(c, _)| *c == id).map(|(_, i)| i.clone());
            capes.push(
                cape_frame(SharedString::from(format!("cape-{id}")), self.cape == Some(id))
                    .tooltip_text(if cape.name.is_empty() { fl!("app-skins-modal-cape-section").to_string() } else { cape.name.to_string() })
                    .on_click(cx.listener(move |this, _, _, cx| this.select_cape(Some(id), cx)))
                    .child(
                        div().w(px(60.)).h(px(96.)).rounded(px(5.)).overflow_hidden().bg(t.surface_4).when_some(image, |el, image| {
                            el.child(img(ImageSource::Render(image)).size_full().rounded(px(5.)))
                        }),
                    )
                    .into_any_element(),
            );
        }

        let tooltip = self.save_tooltip();
        ModalFrame::new(if editing { fl!("app-skins-modal-edit-title") } else { fl!("app-skins-modal-add-title") })
            .child(
                div()
                    .flex()
                    .gap(px(24.))
                    .child(div().flex_none().w(px(256.)).h(px(400.)).child(self.preview.clone()))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(16.))
                            .min_w(px(208.))
                            .w(px(208.))
                            .when(editing && can_edit_model, |el| {
                                el.child(
                                    div().child(section_title(fl!("app-skins-modal-texture-section"), cx)).child(
                                        Button::new("replace-texture")
                                            .label(fl!("app-skins-modal-replace-texture-button"))
                                            .icon("upload")
                                            .on_click(cx.listener(|this, _, window, cx| this.replace_texture(window, cx))),
                                    ),
                                )
                            })
                            .when(can_edit_model, |el| {
                                el.child(
                                    div().child(section_title(fl!("app-skins-modal-arm-style-section"), cx)).child(
                                        div()
                                            .flex()
                                            .gap(px(4.))
                                            .child(radio("arm-wide", fl!("app-skins-modal-arm-style-wide"), MinecraftSkinVariant::Classic, cx))
                                            .child(radio("arm-slim", fl!("app-skins-modal-arm-style-slim"), MinecraftSkinVariant::Slim, cx)),
                                    ),
                                )
                            })
                            .child(div().child(section_title(fl!("app-skins-modal-cape-section"), cx)).child(div().flex().flex_wrap().gap(px(8.)).children(capes))),
                    ),
            )
            .actions(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        Button::new("skin-modal-cancel")
                            .label(fl!("app-instance-add-server-cancel"))
                            .icon("x")
                            .kind(ButtonKind::Outlined(None))
                            .disabled(self.saving)
                            .on_click(|_, _, cx| close_modal(cx)),
                    )
                    .child(
                        Button::new("skin-modal-save")
                            .label(if editing { fl!("app-skins-modal-save-skin-button") } else { fl!("app-skins-modal-add-skin-button") })
                            .icon(if self.saving { "spinner" } else if editing { "save" } else { "check" })
                            .kind(ButtonKind::Colored(ButtonColor::Brand))
                            .disabled(tooltip.is_some())
                            .when_some(tooltip, |b, t| b.tooltip(t))
                            .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
                    ),
            )
    }
}
