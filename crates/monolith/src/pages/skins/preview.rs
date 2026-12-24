//! The 3D skin preview (`SkinPreviewRenderer.vue`). The player model from
//! `crates/theseus/assets/models` is posed with the glTF's own animation clips (`idle`,
//! `idle_sub_*`, `interact`), drawn on the CPU by `modrinth-skin-rendering`, and shown as an image
//! that is re-rendered on a background thread about 30 times a second.

use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use gpui::{
    AppContext as _, Bounds, Context, DispatchPhase, FontWeight, ImageSource, InteractiveElement as _,
    IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels,
    Render, RenderImage, SharedString, Styled, Window, canvas, div, img, prelude::FluentBuilder as _, px,
};
use image::{Frame, RgbaImage};
use modrinth_skin_rendering::glam::camera::rh::{proj, view};
use modrinth_skin_rendering::glam::{Quat, Vec4};
use modrinth_skin_rendering::{
    ArmModel, Camera, Lighting, Mat4, Model, RenderOptions, Scene, SkinTexture, Texture, Vec3, render,
};
use theseus::minecraft_skins::{MinecraftSkinVariant, UrlOrBlob};
use url::Url;

use crate::theme::ActiveTheme as _;
use crate::ui::{TextSize as _, icon_sized};

const FADE: f32 = 0.2;
const RANDOM_INTERVAL: f32 = 8.;
const INTERACT_DURATION: f32 = 0.5;
const FRAME_INTERVAL: Duration = Duration::from_millis(33);
const DRAG_RADIANS_PER_PIXEL: f32 = 0.01;
const DAMAGE_FLASH_COLOR: [f32; 3] = [0xbd as f32 / 255., 0x2f as f32 / 255., 0x2f as f32 / 255.];

/// `useSkinPreviewFit` presets.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Framing {
    Page,
    Modal,
}

struct Padding {
    top: f32,
    right: f32,
    bottom: f32,
    left: f32,
}

impl Framing {
    fn zoom(self) -> f32 {
        match self {
            Self::Page => 0.96,
            Self::Modal => 1.,
        }
    }

    fn padding(self, nametag: bool, badge: bool, subtitle: bool) -> Padding {
        match self {
            Self::Page => Padding {
                top: if badge { 0.28 } else { 0.2_f32.max(if nametag { 0.2 } else { 0. }) },
                right: 0.14,
                bottom: if subtitle { 0.3_f32.max(0.28) } else { 0.3 },
                left: 0.14,
            },
            Self::Modal => Padding { top: if badge { 0.28 } else if nametag { 0.2 } else { 0.1 }, right: 0.1, bottom: 0.18, left: 0.1 },
        }
    }
}

#[derive(Clone, Copy)]
enum Property {
    Translation,
    Rotation,
    Scale,
}

struct Channel {
    node: usize,
    property: Property,
    times: Vec<f32>,
    values: Vec<Vec4>,
}

struct Clip {
    name: String,
    duration: f32,
    channels: Vec<Channel>,
}

type Trs = (Vec3, Quat, Vec3);

/// A player model with its rest pose and animation clips.
pub(super) struct Rig {
    model: Model,
    rest: Vec<Trs>,
    clips: Vec<Clip>,
}

pub(super) static CLASSIC: LazyLock<Rig> =
    LazyLock::new(|| Rig::load(include_bytes!("../../../../theseus/assets/models/classic-player.gltf")));
pub(super) static SLIM: LazyLock<Rig> =
    LazyLock::new(|| Rig::load(include_bytes!("../../../../theseus/assets/models/slim-player.gltf")));

impl Rig {
    fn load(data: &[u8]) -> Self {
        let model = Model::from_gltf(data).expect("bundled player model is valid");
        let gltf::Gltf { document, blob } = gltf::Gltf::from_slice(data).expect("bundled player model is valid");
        let buffers = gltf::import_buffers(&document, None, blob).expect("bundled player model is valid");
        let rest = document
            .nodes()
            .map(|node| {
                let (t, r, s) = node.transform().decomposed();
                (Vec3::from(t), Quat::from_array(r), Vec3::from(s))
            })
            .collect();
        let clips = document
            .animations()
            .map(|animation| {
                let channels: Vec<Channel> = animation
                    .channels()
                    .filter_map(|channel| {
                        let reader = channel.reader(|buffer| Some(&buffers[buffer.index()]));
                        let times: Vec<f32> = reader.read_inputs()?.collect();
                        let (property, values): (Property, Vec<Vec4>) = match reader.read_outputs()? {
                            gltf::animation::util::ReadOutputs::Translations(it) => {
                                (Property::Translation, it.map(|v| Vec4::new(v[0], v[1], v[2], 0.)).collect())
                            }
                            gltf::animation::util::ReadOutputs::Rotations(it) => {
                                (Property::Rotation, it.into_f32().map(Vec4::from_array).collect())
                            }
                            gltf::animation::util::ReadOutputs::Scales(it) => {
                                (Property::Scale, it.map(|v| Vec4::new(v[0], v[1], v[2], 0.)).collect())
                            }
                            gltf::animation::util::ReadOutputs::MorphTargetWeights(_) => return None,
                        };
                        Some(Channel { node: channel.target().node().index(), property, times, values })
                    })
                    .collect();
                let duration = channels.iter().filter_map(|c| c.times.last().copied()).fold(0., f32::max);
                Clip { name: animation.name().unwrap_or_default().to_string(), duration, channels }
            })
            .collect();
        Self { model, rest, clips }
    }

    fn clip(&self, name: &str) -> Option<usize> {
        self.clips.iter().position(|clip| clip.name == name && !clip.channels.is_empty())
    }

    fn sample(&self, clip: usize, time: f32, pose: &mut [Trs]) {
        for channel in &self.clips[clip].channels {
            let Some(value) = sample_channel(channel, time) else { continue };
            let Some(target) = pose.get_mut(channel.node) else { continue };
            match channel.property {
                Property::Translation => target.0 = value.truncate(),
                Property::Rotation => target.1 = Quat::from_vec4(value).normalize(),
                Property::Scale => target.2 = value.truncate(),
            }
        }
    }

    fn pose(&self, spec: &PoseSpec) -> Vec<Trs> {
        let mut base = self.rest.clone();
        if let Some(idle) = self.clip("idle") {
            let duration = self.clips[idle].duration.max(0.001);
            self.sample(idle, spec.base_time.rem_euclid(duration), &mut base);
        }
        let Some((clip, time, weight)) = spec.overlay else { return base };
        let mut overlay = self.rest.clone();
        self.sample(clip, time, &mut overlay);
        base.iter()
            .zip(&overlay)
            .map(|(a, b)| (a.0.lerp(b.0, weight), a.1.slerp(b.1, weight), a.2.lerp(b.2, weight)))
            .collect()
    }

    fn posed_model(&self, spec: &PoseSpec) -> Model {
        let mut model = self.model.clone();
        for (node, (t, r, s)) in model.nodes.iter_mut().zip(self.pose(spec)) {
            node.transform = Mat4::from_scale_rotation_translation(s, r, t);
        }
        model
    }
}

fn sample_channel(channel: &Channel, time: f32) -> Option<Vec4> {
    let times = &channel.times;
    let last = times.len().checked_sub(1)?;
    if time <= times[0] {
        return channel.values.first().copied();
    }
    if time >= times[last] {
        return channel.values.get(last).copied();
    }
    let next = times.partition_point(|&t| t <= time);
    let previous = next - 1;
    let (a, b) = (*channel.values.get(previous)?, *channel.values.get(next)?);
    let f = (time - times[previous]) / (times[next] - times[previous]).max(1e-6);
    Some(match channel.property {
        Property::Rotation => {
            let q = Quat::from_vec4(a).slerp(Quat::from_vec4(b), f);
            Vec4::from(q)
        }
        _ => a.lerp(b, f),
    })
}

#[derive(Clone, Copy, Default)]
struct PoseSpec {
    base_time: f32,
    /// A one-shot clip, its local time, and its blend weight.
    overlay: Option<(usize, f32, f32)>,
}

struct OneShot {
    clip: usize,
    start: f32,
    duration: f32,
    random: bool,
}

/// `useSkinPreviewAnimation`: idle loops, a random `idle_sub_*` every 8 s, `interact` on click,
/// and the click wobble and damage flash.
struct Animator {
    base_start: f32,
    oneshot: Option<OneShot>,
    next_random: f32,
    last_random: Option<usize>,
    impulse_energy: f32,
    impulse_phase: f32,
    flash_remaining: f32,
    flash_cooldown: f32,
    last_update: f32,
}

impl Animator {
    fn new() -> Self {
        Self {
            base_start: 0.,
            oneshot: None,
            next_random: RANDOM_INTERVAL,
            last_random: None,
            impulse_energy: 0.,
            impulse_phase: 0.,
            flash_remaining: 0.,
            flash_cooldown: 0.,
            last_update: 0.,
        }
    }

    fn click(&mut self, now: f32, rig: &Rig) {
        self.impulse_energy = (self.impulse_energy + 1.).min(5.);
        if self.impulse_energy >= 5. && self.flash_cooldown <= 0. {
            self.flash_remaining = 0.2;
            self.flash_cooldown = 0.7;
        }
        let Some(interact) = rig.clip("interact") else { return };
        if self.oneshot.as_ref().is_some_and(|o| o.clip == interact && now < o.start + o.duration) {
            return;
        }
        self.oneshot = Some(OneShot { clip: interact, start: now, duration: INTERACT_DURATION, random: false });
    }

    fn update(&mut self, now: f32, rig: &Rig) -> (PoseSpec, Impulse, f32) {
        let delta = (now - self.last_update).max(0.);
        self.last_update = now;

        if let Some(oneshot) = &self.oneshot
            && now >= oneshot.start + oneshot.duration + FADE
        {
            self.base_start = oneshot.start + oneshot.duration;
            self.oneshot = None;
            self.next_random = now + RANDOM_INTERVAL;
        }
        if self.oneshot.is_none() && now >= self.next_random {
            let subs: Vec<usize> = ["idle_sub_1", "idle_sub_2", "idle_sub_3"]
                .into_iter()
                .filter_map(|name| rig.clip(name))
                .filter(|clip| Some(*clip) != self.last_random)
                .collect();
            if subs.is_empty() {
                self.next_random = now + RANDOM_INTERVAL;
            } else {
                let clip = subs[rand::random::<u32>() as usize % subs.len()];
                self.last_random = Some(clip);
                self.oneshot = Some(OneShot { clip, start: now, duration: rig.clips[clip].duration, random: true });
            }
        }

        let mut spec = PoseSpec { base_time: now - self.base_start, overlay: None };
        if let Some(oneshot) = &self.oneshot {
            let local = now - oneshot.start;
            if local >= oneshot.duration {
                spec.base_time = local - oneshot.duration;
            }
            let fade_in = (local / FADE).min(1.);
            let fade_out = 1. - ((local - oneshot.duration) / FADE).clamp(0., 1.);
            let _ = oneshot.random;
            spec.overlay = Some((oneshot.clip, local.min(oneshot.duration), fade_in.min(fade_out)));
        }

        self.impulse_energy = (self.impulse_energy - 2. * delta).max(0.);
        let impulse = if self.impulse_energy <= 0. {
            Impulse::default()
        } else {
            let intensity = self.impulse_energy / 5.;
            self.impulse_phase += delta * (18. + self.impulse_energy * 7.);
            let shake = self.impulse_phase.sin() * intensity;
            let squash = (self.impulse_phase * 1.7).sin().abs() * intensity;
            Impulse {
                offset_x: shake * 0.035,
                rotation_z: shake * 0.055,
                scale_x: 1. + squash * 0.018,
                scale_y: 1. - squash * 0.025,
            }
        };
        self.flash_cooldown = (self.flash_cooldown - delta).max(0.);
        let flash = if self.flash_remaining > 0. {
            self.flash_remaining = (self.flash_remaining - delta).max(0.);
            0.7 * self.flash_remaining / 0.2
        } else {
            0.
        };
        (spec, impulse, flash)
    }
}

#[derive(Clone, Copy)]
struct Impulse {
    offset_x: f32,
    rotation_z: f32,
    scale_x: f32,
    scale_y: f32,
}

impl Default for Impulse {
    fn default() -> Self {
        Self { offset_x: 0., rotation_z: 0., scale_x: 1., scale_y: 1. }
    }
}

/// The posed model's bounds at the first idle frame, which the original locks its framing to.
#[derive(Clone, Copy)]
struct Fit {
    center: Vec3,
    size: Vec3,
    min: Vec3,
    max: Vec3,
}

struct Loaded {
    rig: &'static Rig,
    skin: Arc<SkinTexture>,
    cape: Option<Arc<Texture>>,
    fit: Fit,
}

fn compute_fit(rig: &Rig, skin: &SkinTexture, cape: Option<&Texture>) -> Fit {
    let scene = Scene::build(&rig.posed_model(&PoseSpec::default()), skin, cape);
    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    for triangle in &scene.triangles {
        for p in triangle.positions {
            min = min.min(p);
            max = max.max(p);
        }
    }
    if !min.is_finite() {
        return Fit { center: Vec3::new(0., 1., 0.), size: Vec3::new(1., 2., 1.), min: Vec3::new(-0.5, 0., -0.5), max: Vec3::new(0.5, 2., 0.5) };
    }
    let center = (min + max) / 2.;
    let half_width = (min.x - center.x).abs().max((max.x - center.x).abs());
    let half_depth = (min.z - center.z).abs().max((max.z - center.z).abs());
    Fit {
        center,
        size: Vec3::new((half_width * 2.).max(0.001), (max.y - min.y).max(0.001), (half_depth * 2.).max(0.001)),
        min,
        max,
    }
}

/// Camera placement and the projected head and feet, as `useSkinPreviewFit` computes them.
#[derive(Clone, Copy)]
struct Framed {
    camera: Camera,
    head_top: f32,
    feet_bottom: f32,
}

const FOV: f32 = 35.;

fn frame(fit: &Fit, framing: Framing, padding: &Padding, width: f32, height: f32, rotation: f32) -> Framed {
    let (width, height) = (width.max(1.), height.max(1.));
    let aspect = width / height;
    let usable_w = (width * (1. - padding.left - padding.right)).max(1.);
    let usable_h = (height * (1. - padding.top - padding.bottom)).max(1.);
    let half_width = ((fit.size.x / 2.).powi(2) + (fit.size.z / 2.).powi(2)).sqrt();
    let half_height = fit.size.y / 2.;
    let vfov = FOV.to_radians();
    let hfov = 2. * ((vfov / 2.).tan() * aspect).atan();
    let padded_w = half_width * (width / usable_w);
    let padded_h = half_height * (height / usable_h);
    let distance = (padded_h / (vfov / 2.).tan()).max(padded_w / (hfov / 2.).tan()) / framing.zoom();
    let visible_half_height = distance * (vfov / 2.).tan();
    let target_y = -(padding.bottom - padding.top) * visible_half_height;
    let camera = Camera {
        position: Vec3::new(0., target_y, distance),
        target: Vec3::new(0., target_y, 0.),
        up: Vec3::Y,
        fov_y_degrees: FOV,
        near: 0.1,
        far: 1000.,
    };

    let view_projection = view_projection(&camera, aspect);
    let (mut top, mut bottom) = (f32::INFINITY, f32::NEG_INFINITY);
    let rotate = Mat4::from_rotation_y(rotation);
    for x in [fit.min.x, fit.max.x] {
        for y in [fit.min.y, fit.max.y] {
            for z in [fit.min.z, fit.max.z] {
                let p = rotate.transform_point3(Vec3::new(x, y, z) - fit.center);
                let clip = view_projection * p.extend(1.);
                let ndc_y = clip.y / clip.w;
                let screen_y = (1. - ndc_y) / 2. * height;
                top = top.min(screen_y);
                bottom = bottom.max(screen_y);
            }
        }
    }
    Framed { camera, head_top: top, feet_bottom: bottom }
}

fn view_projection(camera: &Camera, aspect: f32) -> Mat4 {
    proj::opengl::perspective(camera.fov_y_degrees.to_radians(), aspect, camera.near, camera.far)
        * view::look_at_mat4(camera.position, camera.target, camera.up)
}

struct FrameJob {
    loaded: Arc<Loaded>,
    spec: PoseSpec,
    rotation: f32,
    impulse: Impulse,
    flash: f32,
    camera: Camera,
    width: u32,
    height: u32,
}

/// The directional light from `(-3, 4, -2)` in the original's camera space, where the camera
/// looks down +Z; this renderer's camera looks down -Z.
fn lighting() -> Lighting {
    Lighting { direction: Vec3::new(3., 4., 2.), ..Lighting::default() }
}

fn render_frame(job: FrameJob) -> RenderImage {
    let loaded = &job.loaded;
    let model = loaded.rig.posed_model(&job.spec);
    let mut scene = Scene::build(&model, &loaded.skin, loaded.cape.as_deref());
    let group = Mat4::from_translation(Vec3::new(job.impulse.offset_x, 0., 0.))
        * Mat4::from_rotation_y(job.rotation)
        * Mat4::from_rotation_z(job.impulse.rotation_z)
        * Mat4::from_scale(Vec3::new(job.impulse.scale_x, job.impulse.scale_y, 1.))
        * Mat4::from_translation(-loaded.fit.center);
    scene.transform(&group);
    let supersampling = if job.width * job.height > 400_000 { 1 } else { 2 };
    let texture = render(
        &scene,
        &job.camera,
        &RenderOptions { width: job.width, height: job.height, supersampling, lighting: lighting() },
    );
    let mut pixels: Vec<[u8; 4]> = texture.pixels().to_vec();
    if job.flash > 0. {
        for p in &mut pixels {
            let a = p[3] as f32 / 255.;
            for c in 0..3 {
                let v = p[c] as f32 / 255.;
                p[c] = ((v + (DAMAGE_FLASH_COLOR[c] - v) * job.flash * a) * 255.).round() as u8;
            }
        }
    }
    draw_spotlight(&mut pixels, job.width, job.height, &job.camera, &loaded.fit);

    let mut bytes = Vec::with_capacity(pixels.len() * 4);
    for [r, g, b, a] in pixels {
        bytes.extend_from_slice(&[b, g, r, a]);
    }
    let buffer = RgbaImage::from_raw(job.width, job.height, bytes).expect("frame buffer has the right size");
    RenderImage::new(vec![Frame::new(buffer)])
}

/// The radial shadow under the feet (`createRadialSpotlightShader`), composited under the player.
fn draw_spotlight(pixels: &mut [[u8; 4]], width: u32, height: u32, camera: &Camera, fit: &Fit) {
    let floor = -fit.size.y / 2. - 0.02;
    let radius = fit.size.x.max(fit.size.z).max(1.) * 0.8;
    let view_projection = view_projection(camera, width as f32 / height as f32);
    let inverse = view_projection.inverse();
    let (w, h) = (width as f32, height as f32);
    let (mut x0, mut y0, mut x1, mut y1) = (f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY);
    for (x, z) in [(-radius, -radius), (radius, -radius), (-radius, radius), (radius, radius)] {
        let clip = view_projection * Vec4::new(x, floor, z, 1.);
        if clip.w <= 0. {
            return;
        }
        let (sx, sy) = ((clip.x / clip.w + 1.) / 2. * w, (1. - clip.y / clip.w) / 2. * h);
        x0 = x0.min(sx);
        y0 = y0.min(sy);
        x1 = x1.max(sx);
        y1 = y1.max(sy);
    }
    let smoothstep = |e0: f32, e1: f32, x: f32| {
        let t = ((x - e0) / (e1 - e0)).clamp(0., 1.);
        t * t * (3. - 2. * t)
    };
    let (x0, y0) = (x0.floor().max(0.) as u32, y0.floor().max(0.) as u32);
    let (x1, y1) = (x1.ceil().min(w - 1.) as u32, y1.ceil().min(h - 1.) as u32);
    for py in y0..=y1 {
        for px_ in x0..=x1 {
            let ndc_x = (px_ as f32 + 0.5) / w * 2. - 1.;
            let ndc_y = 1. - (py as f32 + 0.5) / h * 2.;
            let near = inverse * Vec4::new(ndc_x, ndc_y, -1., 1.);
            let far = inverse * Vec4::new(ndc_x, ndc_y, 1., 1.);
            let (near, far) = (near.truncate() / near.w, far.truncate() / far.w);
            let dir = far - near;
            if dir.y.abs() < 1e-6 {
                continue;
            }
            let s = (floor - near.y) / dir.y;
            if s < 0. {
                continue;
            }
            let hit = near + dir * s;
            let dist = (hit.x * hit.x + hit.z * hit.z).sqrt() / radius;
            if dist >= 1. {
                continue;
            }
            let shadow = 1. - smoothstep(0., 7., dist);
            let spot = 1. - smoothstep(0., 1., dist.powf(1.2));
            let alpha = 0.3 * shadow * spot;
            let p = &mut pixels[(py * width + px_) as usize];
            let top = p[3] as f32 / 255.;
            let out = top + alpha * (1. - top);
            if out <= 0. {
                continue;
            }
            for c in 0..3 {
                p[c] = (p[c] as f32 * top / out).round() as u8;
            }
            p[3] = (out * 255.).round() as u8;
        }
    }
}

/// Reads PNG bytes from a skin or cape texture URL (`data:` or `https:`).
pub(super) async fn fetch_texture(url: &Url) -> anyhow::Result<Vec<u8>> {
    if url.scheme() == "data" {
        let data = url.as_str().split_once(',').map(|(_, d)| d).unwrap_or_default();
        use base64::Engine as _;
        return Ok(base64::engine::general_purpose::STANDARD.decode(data)?);
    }
    Ok(reqwest::get(url.clone()).await?.error_for_status()?.bytes().await?.to_vec())
}

#[derive(Clone, PartialEq)]
struct SourceKey {
    texture: String,
    variant: MinecraftSkinVariant,
    cape: Option<String>,
}

struct Drag {
    last_x: Pixels,
    moved: bool,
}

/// What the parent needs to place its own controls, in pixels from the preview's top.
#[derive(Clone, Copy)]
pub struct PreviewLayout {
    pub subtitle_top: Pixels,
}

pub struct SkinPreview {
    framing: Framing,
    pub nametag: Option<SharedString>,
    pub previewing: bool,
    pub has_subtitle: bool,
    source: Option<SourceKey>,
    loaded: Option<Arc<Loaded>>,
    rotation: f32,
    drag: Option<Drag>,
    started: Instant,
    animator: Animator,
    bounds: Option<Bounds<Pixels>>,
    scale_factor: f32,
    frame: Option<Arc<RenderImage>>,
    rendering: bool,
}

impl SkinPreview {
    pub fn new(framing: Framing, cx: &mut Context<Self>) -> Self {
        cx.spawn(async move |this, cx| {
            loop {
                let started = Instant::now();
                let Ok(job) = this.update(cx, |this, _| this.next_job()) else { break };
                if let Some(job) = job {
                    let image = cx.background_spawn(async move { render_frame(job) }).await;
                    let ok = this.update(cx, |this, cx| {
                        if let Some(old) = this.frame.replace(Arc::new(image)) {
                            cx.drop_image(old, None);
                        }
                        this.rendering = false;
                        cx.notify();
                    });
                    if ok.is_err() {
                        break;
                    }
                }
                let elapsed = started.elapsed();
                cx.background_executor().timer(FRAME_INTERVAL.saturating_sub(elapsed).max(Duration::from_millis(4))).await;
            }
        })
        .detach();
        Self {
            framing,
            nametag: None,
            previewing: false,
            has_subtitle: false,
            source: None,
            loaded: None,
            // `initialRotation` π/8; the original adds π because its camera looks the other way.
            rotation: std::f32::consts::PI / 8.,
            drag: None,
            started: Instant::now(),
            animator: Animator::new(),
            bounds: None,
            scale_factor: 1.,
            frame: None,
            rendering: false,
        }
    }

    /// Shows `texture` on the model for `variant`, with an optional cape texture.
    pub fn set_skin(&mut self, texture: &Url, variant: MinecraftSkinVariant, cape: Option<&Url>, cx: &mut Context<Self>) {
        let key = SourceKey { texture: texture.to_string(), variant, cape: cape.map(|c| c.to_string()) };
        if self.source.as_ref() == Some(&key) {
            return;
        }
        self.source = Some(key.clone());
        let texture = texture.clone();
        let cape = cape.cloned();
        let task = crate::backend::run(async move {
            let skin = theseus::minecraft_skins::normalize_skin_texture(&UrlOrBlob::Url(texture)).await?;
            let cape = match cape {
                Some(url) => Some(fetch_texture(&url).await?),
                None => None,
            };
            let skin = SkinTexture::from_png(&skin)?;
            let cape = cape.map(|bytes| Texture::from_png(&bytes)).transpose()?;
            let rig: &'static Rig = match variant {
                MinecraftSkinVariant::Slim => &SLIM,
                MinecraftSkinVariant::Classic => &CLASSIC,
                MinecraftSkinVariant::Unknown => match skin.detect_arm_model() {
                    ArmModel::Slim => &SLIM,
                    ArmModel::Classic => &CLASSIC,
                },
            };
            let fit = compute_fit(rig, &skin, cape.as_ref());
            Ok(Loaded { rig, skin: Arc::new(skin), cape: cape.map(Arc::new), fit })
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                if this.source.as_ref() != Some(&key) {
                    return;
                }
                match result {
                    Ok(loaded) => this.loaded = Some(Arc::new(loaded)),
                    Err(error) => tracing::warn!("Could not load the skin preview: {error:#}"),
                }
                cx.notify();
            })
        })
        .detach();
    }

    fn padding(&self) -> Padding {
        // The original locks its framing once the model loads, so the badge doesn't rescale it.
        self.framing.padding(self.nametag.is_some(), false, self.has_subtitle)
    }

    fn framed(&self) -> Option<Framed> {
        let (loaded, bounds) = (self.loaded.as_ref()?, self.bounds?);
        Some(frame(
            &loaded.fit,
            self.framing,
            &self.padding(),
            f32::from(bounds.size.width),
            f32::from(bounds.size.height),
            std::f32::consts::PI / 8.,
        ))
    }

    pub fn layout(&self) -> Option<PreviewLayout> {
        let framed = self.framed()?;
        Some(PreviewLayout { subtitle_top: px(framed.feet_bottom + 64. + 48.) })
    }

    fn next_job(&mut self) -> Option<FrameJob> {
        if self.rendering {
            return None;
        }
        let loaded = self.loaded.clone()?;
        let bounds = self.bounds?;
        let framed = self.framed()?;
        let now = self.started.elapsed().as_secs_f32();
        let (spec, impulse, flash) = self.animator.update(now, loaded.rig);
        let scale = self.scale_factor;
        let width = (f32::from(bounds.size.width) * scale).round().max(1.) as u32;
        let height = (f32::from(bounds.size.height) * scale).round().max(1.) as u32;
        self.rendering = true;
        Some(FrameJob { loaded, spec, rotation: self.rotation, impulse, flash, camera: framed.camera, width, height })
    }
}

impl Render for SkinPreview {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        self.scale_factor = window.scale_factor();
        let framed = self.framed();
        let dragging = self.drag.is_some();
        let weak = cx.weak_entity();
        let bounds_tracker = canvas(
            {
                let weak = weak.clone();
                move |bounds, _, cx| {
                    let _ = weak.update(cx, |this: &mut Self, cx| {
                        if this.bounds != Some(bounds) {
                            this.bounds = Some(bounds);
                            cx.notify();
                        }
                    });
                }
            },
            move |_, _, window, _| {
                if !dragging {
                    return;
                }
                let on_move = weak.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase != DispatchPhase::Bubble {
                        return;
                    }
                    let _ = on_move.update(cx, |this: &mut Self, cx| {
                        if let Some(drag) = &mut this.drag {
                            let dx = f32::from(event.position.x - drag.last_x);
                            if dx != 0. {
                                drag.last_x = event.position.x;
                                drag.moved = true;
                                this.rotation += dx * DRAG_RADIANS_PER_PIXEL;
                                cx.notify();
                            }
                        }
                    });
                });
                let on_up = weak.clone();
                window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                    if phase != DispatchPhase::Bubble || event.button != MouseButton::Left {
                        return;
                    }
                    let _ = on_up.update(cx, |this: &mut Self, cx| {
                        if let Some(drag) = this.drag.take()
                            && !drag.moved
                            && let Some(loaded) = &this.loaded
                        {
                            let now = this.started.elapsed().as_secs_f32();
                            this.animator.click(now, loaded.rig);
                        }
                        cx.notify();
                    });
                });
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();

        let controls_top = framed.map(|f| px(f.feet_bottom + 64.));
        let head_top = framed.map(|f| px(f.head_top));
        let label = div()
            .flex()
            .items_center()
            .justify_center()
            .gap(px(6.))
            .text_base_tw()
            .font_weight(FontWeight::MEDIUM)
            .text_color(t.base)
            .child(icon_sized("unfold-horizontal", px(20.), t.base))
            .child(fl!("monolith-skins-preview-drag-to-rotate"));

        div()
            .id("skin-preview")
            .relative()
            .size_full()
            .cursor_grab()
            .on_mouse_down(MouseButton::Left, cx.listener(|this, event: &MouseDownEvent, _, cx| {
                this.drag = Some(Drag { last_x: event.position.x, moved: false });
                cx.notify();
            }))
            .child(bounds_tracker)
            .when_some(self.frame.clone(), |el, frame| {
                el.child(img(ImageSource::Render(frame)).absolute().top_0().left_0().size_full())
            })
            .when(self.frame.is_none(), |el| {
                el.child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_color(t.base)
                        .child(fl!("profile-details-label-loading-github-profile")),
                )
            })
            .map(|el| match (controls_top, self.framing) {
                (Some(top), Framing::Page) => {
                    el.child(div().absolute().left_0().right_0().top(top).flex().justify_center().child(label))
                }
                (_, Framing::Modal) => el.child(
                    div().absolute().left_0().right_0().bottom(gpui::relative(0.06)).flex().justify_center().child(label),
                ),
                _ => el,
            })
            .when_some(head_top.filter(|_| self.nametag.is_some() || self.previewing), |el, top| {
                // The nametag sits 16px + 0.75rem above the head; the badge 1rem above the nametag.
                let nametag = self.nametag.clone();
                let nametag_height = if nametag.is_some() { px(28.8 * 1.25 + 8.) } else { px(0.) };
                let bottom_of_nametag = top - px(16.) - px(12.);
                el.when_some(nametag, |el, name| {
                    el.child(
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .top(bottom_of_nametag - nametag_height)
                            .flex()
                            .justify_center()
                            .child(
                                div()
                                    .px(px(12.))
                                    .py(px(4.))
                                    .rounded(px(6.))
                                    .bg(gpui::hsla(0., 0., 0.2, 0.75))
                                    .font_family(super::MINECRAFT_FONT)
                                    .text_size(px(28.8))
                                    .line_height(px(36.))
                                    .text_color(t.gray)
                                    .child(name),
                            ),
                    )
                })
                .when(self.previewing, |el| {
                    el.child(
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .top(bottom_of_nametag - nametag_height - px(16.) - px(34.))
                            .flex()
                            .justify_center()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .px(px(12.))
                                    .py(px(4.))
                                    .rounded_full()
                                    .border_1()
                                    .border_color(t.blue)
                                    .bg(t.blue_bg)
                                    .text_base_tw()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(t.blue)
                                    .child(icon_sized("eye", px(20.), t.blue))
                                    .child(fl!("app-skins-previewing-badge")),
                            ),
                    )
                })
            })
    }
}
