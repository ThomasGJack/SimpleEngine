//! Pipeline HDR et post-traitement (phase 19).
//!
//! La scène est rendue en HDR (`Rgba16Float`) à la résolution interne (échelle de rendu),
//! avec un second tampon de normales + rugosité, puis traverse une chaîne de passes plein
//! écran : SSAO → éclairage écran (AO, SSR) → TAA → profondeur de champ → flou de mouvement
//! → exposition auto → bloom → composition (tone mapping, étalonnage, LUT, vignette, grain,
//! aberration) → FXAA / SMAA → mise à l'échelle vers la cible.
//!
//! Toutes les passes partagent une seule disposition de groupe (voir `common.wgsl`).

mod lens;
mod settings;

pub use lens::{CameraReading, PhysicalCamera, ThinLens, blur_diameter, exact_aperture};

pub use settings::{
    AntiAliasing, Bloom, Cadence, ColorGrading, ContactShadows, Culling, DepthOfField,
    EFFECT_NAMES, Exposure, FrameBudget, Gi, LightScale, Lueur, LueurMode, MotionBlur, Myriade,
    PostSettings, Quality, RayTracingSettings, Reflections, Relief, ShadowFilter, Shadows,
    SimpleEffect, SkyVault, Ssao, Ssr, Streaming, Tonemap, Transparency, TransparencyMode,
    Vignette,
};

use crate::three::pipelines::RenderPipeline;
use glam::{DMat4, DVec3, Mat4, Vec3, Vec4};

use super::profile::GpuTimer;
use super::raytrace::{bounce_max_source, smooth_source};
use super::renderer::{MotionHistory, VELOCITY_FORMAT};
use crate::{GpuContext, ImageData, RenderError};

/// Format du tampon HDR de la scène.
pub(crate) const HDR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// Format du tampon des normales (xyz monde) + rugosité (w).
pub(crate) const NORMAL_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// Lumière indirecte diffuse comprise dans l'image HDR (rgb) et luminance du reflet qu'elle
/// contient (a) : l'occlusion ambiante et les reflets n'agissent que sur ces parts (phase 121).
pub(crate) const INDIRECT_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// Part de lumière réfléchie par la surface, teintée (rgb).
pub(crate) const SPECULAR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// Ce qu'un pipeline écrit dans les cibles de la scène, en plus de la couleur.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SceneWrite {
    /// Surface éclairée : normale, lumière indirecte, reflet.
    Surface,
    /// Surface sans normale connue : ni occlusion ni reflet ajoutés après coup. Le shader écrit
    /// 0 dans les cibles 2 et 3.
    Flat,
    /// Voile transparent : atténue aussi la lumière indirecte et le reflet de ce qu'il couvre.
    /// Le shader écrit son opacité dans l'alpha des cibles 2 et 3.
    Veil,
    /// Filtre coloré qui couvre toute l'image : multiplie la lumière indirecte et le reflet, comme la
    /// couleur, par ce que le shader écrit dans les cibles 2 et 3. Les rayons, ajoutés après, sont
    /// ainsi teintés eux aussi.
    Filter,
    /// Couleur seule.
    Overlay,
}

/// Cibles des pipelines de la passe HDR : couleur, normale + rugosité, lumière indirecte,
/// reflet.
pub(crate) fn scene_targets(
    blend: Option<wgpu::BlendState>,
    write: SceneWrite,
) -> [Option<wgpu::ColorTargetState>; 4] {
    let mask = |on: bool| {
        if on {
            wgpu::ColorWrites::ALL
        } else {
            wgpu::ColorWrites::empty()
        }
    };
    let surface = |format| {
        Some(wgpu::ColorTargetState {
            format,
            blend: match write {
                SceneWrite::Veil => Some(VEIL_BLEND),
                SceneWrite::Filter => Some(FILTER_BLEND),
                _ => None,
            },
            write_mask: mask(write != SceneWrite::Overlay),
        })
    };
    [
        Some(wgpu::ColorTargetState {
            format: HDR_FORMAT,
            blend,
            write_mask: wgpu::ColorWrites::ALL,
        }),
        Some(wgpu::ColorTargetState {
            format: NORMAL_FORMAT,
            blend: None,
            write_mask: mask(write == SceneWrite::Surface),
        }),
        surface(INDIRECT_FORMAT),
        surface(SPECULAR_FORMAT),
    ]
}

/// Fond × filtre.
const FILTER_BLEND: wgpu::BlendState = {
    let tint = wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::Zero,
        dst_factor: wgpu::BlendFactor::Src,
        operation: wgpu::BlendOperation::Add,
    };
    wgpu::BlendState {
        color: tint,
        alpha: tint,
    }
};
/// Fond × (1 − opacité).
pub(crate) const VEIL_BLEND: wgpu::BlendState = {
    let fade = wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::Zero,
        dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
        operation: wgpu::BlendOperation::Add,
    };
    wgpu::BlendState {
        color: fade,
        alpha: fade,
    }
};
/// Bords et poids du SMAA, et image après le tone mapping sur un écran ordinaire.
const LDR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const AO_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R8Unorm;
/// Phase 96 : AO flouté + Z caméra du texel.
const AO_BLUR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rg16Float;
const EXPOSURE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R16Float;
const DEPTH_COPY_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R32Float;
/// Phase 124 : carrés de vitesse dans la largeur de l'image. Un carré fait 2 % de la largeur,
/// la moitié du flou le plus long.
const MOTION_TILES: u32 = 50;
/// Phase 210 : le même pour un temps de pose réel, dont le flou peut être bien plus long.
const POSE_TILES: u32 = 16;
/// Phase 210 : carrés du flou de l'objectif dans la largeur ; deux carrés couvrent le plus grand
/// rayon ([`LENS_REACH`]).
const LENS_TILES: u32 = 30;
/// Plus grand rayon de flou, en part de la largeur de l'image.
const LENS_REACH: f32 = 0.06;
/// Phase 210 : zones de l'image pour l'éclaircissement local, en pixels.
const ZONE: u32 = 24;
/// Phase 210 : cases de la cellule de l'appareil photo (`camera.wgsl`).
const METER_SIZE: (u32, u32) = (24, 16);
const COMMON: &str = include_str!("common.wgsl");
const CAMERA_STATE: &str = include_str!("camera_state.wgsl");

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct PostUniform {
    view_proj: [[f32; 4]; 4],
    inv_view_proj: [[f32; 4]; 4],
    reproject: [[f32; 4]; 4],
    proj: [[f32; 4]; 4],
    inv_proj: [[f32; 4]; 4],
    view: [[f32; 4]; 4],
    size: [f32; 4],
    out_size: [f32; 4],
    frame: [f32; 4],
    jitter: [f32; 4],
    exposure: [f32; 4],
    exposure2: [f32; 4],
    bloom: [f32; 4],
    grading: [f32; 4],
    grading2: [f32; 4],
    grading_shadows: [f32; 4],
    grading_midtones: [f32; 4],
    grading_highlights: [f32; 4],
    fx: [f32; 4],
    dof: [f32; 4],
    motion: [f32; 4],
    ssao: [f32; 4],
    ssr: [f32; 4],
    misc: [f32; 4],
    pub(crate) light: [f32; 4],
    pub(crate) extra: [f32; 4],
    /// Phase 96 : taille de sortie du post-traitement (l, h, 1/l, 1/h) ; plus grande que
    /// `size` quand l'upscaling temporel agrandit l'image.
    post_size: [f32; 4],
    /// Phase 144 : filtre de couleur du joueur, une ligne de la matrice par vecteur ; le `w`
    /// de la première dit s'il est actif.
    vision: [[f32; 4]; 3],
    /// Phase 210 : appareil photo réel.
    camera: [[f32; 4]; 7],
}

/// Images moyennées par le TAA quand rien ne change (ultra).
const SETTLED_FRAMES: u32 = 64;
/// Images moyennées par le TAA quand seuls le soleil et le ciel changent (ultra).
const POSED_FRAMES: u32 = 16;

/// Matrices et temps d'une image, fournis par [`super::Renderer3d`].
#[derive(Debug, Clone, Copy)]
pub(crate) struct PostFrame {
    pub view: Mat4,
    pub proj: Mat4,
    pub dt: f32,
    pub time: f32,
    pub reset: bool,
    pub jitter_uv: [f32; 2],
    /// Phase 20 : direction de la lumière (monde) et ombres de contact.
    pub light_dir: Vec3,
    /// Voir [`crate::Frame3d::drawn_light`].
    pub drawn_light: f32,
    /// Ombres de contact : (longueur du rayon en mètres, intensité).
    pub contact_shadows: Option<(f32, f32)>,
    pub gi_strength: f32,
    /// Garde l'alpha de la scène jusqu'à la cible (fond transparent demandé).
    pub keep_alpha: bool,
    /// Phase 121 : images de suite de la même vue, entièrement éclairée par rayons (ultra) ;
    /// `None` si la lumière ne vient pas des rayons.
    pub settled: Option<u32>,
    /// Images de suite de la même vue sur les mêmes objets : seuls le soleil et le ciel changent.
    pub posed: u32,
    /// Phase 210 : cd/m² par unité de lumière de l'image.
    pub nits: f32,
}

fn flag(b: bool) -> f32 {
    if b { 1.0 } else { 0.0 }
}

fn tex_entry(binding: u32, filterable: bool) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

fn texture(
    device: &wgpu::Device,
    label: &str,
    size: (u32, u32),
    format: wgpu::TextureFormat,
    samples: u32,
    mips: u32,
) -> wgpu::Texture {
    let mut usage = wgpu::TextureUsages::RENDER_ATTACHMENT;
    if samples == 1 {
        usage |= wgpu::TextureUsages::TEXTURE_BINDING;
    }
    if format == HDR_FORMAT && samples == 1 {
        // Les liquides arrêtés en gardent une copie.
        usage |= wgpu::TextureUsages::COPY_SRC;
    }
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: size.0.max(1),
            height: size.1.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: mips,
        sample_count: samples,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    })
}

fn view(texture: &wgpu::Texture) -> wgpu::TextureView {
    texture.create_view(&wgpu::TextureViewDescriptor::default())
}

/// Dimensions des tampons du post-traitement (phase 96).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TargetLayout {
    /// Résolution interne (scène, profondeur, normales).
    pub size: (u32, u32),
    /// Résolution des passes après la TAA : la sortie quand l'upscaling temporel est actif,
    /// sinon la résolution interne.
    pub post_size: (u32, u32),
    pub msaa: u32,
    pub bloom_levels: u32,
    /// SSAO et SSR calculés en demi-résolution.
    pub half_res: bool,
    /// Phase 124 : vitesse des objets (TAA, flou de mouvement).
    pub motion: bool,
    /// Phase 210 : temps de pose réel (longs flous).
    pub pose: bool,
    /// Phase 210 : flou d'un objectif réel.
    pub lens: bool,
    /// Phase 210 : zones sombres éclaircies.
    pub zones: bool,
}

impl TargetLayout {
    fn motion_tiles(&self) -> u32 {
        if self.pose { POSE_TILES } else { MOTION_TILES }
    }

    pub(crate) fn temporal(&self) -> bool {
        self.post_size != self.size
    }

    fn effect_size(&self) -> (u32, u32) {
        if self.half_res {
            (
                self.size.0.div_ceil(2).max(1),
                self.size.1.div_ceil(2).max(1),
            )
        } else {
            self.size
        }
    }

    fn bloom_mips(&self) -> u32 {
        let half = ((self.post_size.0 / 2).max(1), (self.post_size.1 / 2).max(1));
        let max_mips = 32 - half.0.min(half.1).max(1).leading_zeros();
        self.bloom_levels.min(max_mips).max(1)
    }
}

/// Rectangle de l'image, en pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Area {
    pub low: [u32; 2],
    /// Premiers pixels au-delà.
    pub high: [u32; 2],
}

impl Area {
    pub fn clip(&self, pass: &mut wgpu::RenderPass<'_>) {
        let [width, height] = [0, 1].map(|a| self.high[a] - self.low[a]);
        pass.set_scissor_rect(self.low[0], self.low[1], width, height);
    }

    /// Les mêmes pixels dans l'image réduite de `size`, dont chacun en couvre `side` de côté ; le
    /// dernier d'une rangée prend aussi ce qui reste.
    pub fn reduced(&self, side: u32, size: (u32, u32)) -> Self {
        let size = [size.0, size.1];
        Self {
            low: [0, 1].map(|a| (self.low[a] / side).min(size[a] - 1)),
            high: [0, 1].map(|a| self.high[a].div_ceil(side).clamp(1, size[a])),
        }
    }
}

/// Tampons dimensionnés à la résolution interne (recréés quand elle change).
pub(crate) struct Targets {
    pub msaa: u32,
    layout: TargetLayout,
    pub hdr_ms: Option<wgpu::TextureView>,
    pub normal_ms: Option<wgpu::TextureView>,
    pub indirect_ms: Option<wgpu::TextureView>,
    pub specular_ms: Option<wgpu::TextureView>,
    pub depth: wgpu::TextureView,
    depth_copy: Option<wgpu::TextureView>,
    pub hdr: [wgpu::TextureView; 2],
    pub normal: wgpu::TextureView,
    pub indirect: wgpu::TextureView,
    pub specular: wgpu::TextureView,
    /// Historique de la TAA, à la taille `post_size`.
    history: [wgpu::TextureView; 2],
    /// Images HDR à la taille `post_size` (upscaling temporel seulement).
    post_hdr: Option<[wgpu::TextureView; 2]>,
    ao: [wgpu::TextureView; 2],
    /// Reflets en espace écran (couleur + force), calculés à part en demi-résolution.
    ssr: Option<wgpu::TextureView>,
    ldr: [wgpu::TextureView; 2],
    edges: wgpu::TextureView,
    weights: wgpu::TextureView,
    bloom_mips: Vec<wgpu::TextureView>,
    exposure: [wgpu::TextureView; 2],
    /// Phase 124 : vitesse des objets (image en cours et précédente), à la taille interne.
    velocity: Option<[wgpu::TextureView; 2]>,
    /// Phase 124 : plus grande vitesse par carré de l'image (flou de mouvement).
    /// Plus grande vitesse de chaque carré, puis du carré et de ses voisins.
    velocity_tiles: Option<[wgpu::TextureView; 2]>,
    /// Phase 210 : état de l'appareil photo (image en cours et précédente).
    camera: [wgpu::Texture; 2],
    /// Phase 210 : lumière et poids de chaque case de la cellule.
    meter: wgpu::TextureView,
    lens: Option<LensTargets>,
    zones: Option<wgpu::TextureView>,
    _textures: Vec<wgpu::Texture>,
}

/// Tampons du flou de l'objectif, en demi-résolution.
struct LensTargets {
    /// Image et rayon de flou signé.
    setup: wgpu::TextureView,
    tiles: [wgpu::TextureView; 2],
    far: wgpu::TextureView,
    near: wgpu::TextureView,
}

impl Targets {
    pub(crate) fn new(
        device: &wgpu::Device,
        layout: TargetLayout,
        display: wgpu::TextureFormat,
    ) -> Self {
        let TargetLayout {
            size,
            post_size,
            msaa,
            ..
        } = layout;
        let mut keep = Vec::new();
        let depth_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("se_render.depth"),
            size: wgpu::Extent3d {
                width: size.0.max(1),
                height: size.1.max(1),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: msaa,
            dimension: wgpu::TextureDimension::D2,
            format: super::renderer::DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let depth = depth_texture.create_view(&wgpu::TextureViewDescriptor {
            aspect: wgpu::TextureAspect::DepthOnly,
            ..Default::default()
        });
        keep.push(depth_texture);
        let mut make = |label: &str, s: (u32, u32), f: wgpu::TextureFormat, n: u32, mips: u32| {
            let t = texture(device, label, s, f, n, mips);
            let v = view(&t);
            keep.push(t);
            v
        };
        let (hdr_ms, normal_ms) = if msaa > 1 {
            (
                Some(make("se_render.hdr_ms", size, HDR_FORMAT, msaa, 1)),
                Some(make("se_render.normal_ms", size, NORMAL_FORMAT, msaa, 1)),
            )
        } else {
            (None, None)
        };
        let depth_copy =
            (msaa > 1).then(|| make("se_render.depth_copy", size, DEPTH_COPY_FORMAT, 1, 1));
        let hdr = [
            make("se_render.hdr_a", size, HDR_FORMAT, 1, 1),
            make("se_render.hdr_b", size, HDR_FORMAT, 1, 1),
        ];
        let normal = make("se_render.normal", size, NORMAL_FORMAT, 1, 1);
        let mut surface = |label: &str, format| {
            let ms = (msaa > 1).then(|| make(&format!("{label}_ms"), size, format, msaa, 1));
            (ms, make(label, size, format, 1, 1))
        };
        let (indirect_ms, indirect) = surface("se_render.indirect", INDIRECT_FORMAT);
        let (specular_ms, specular) = surface("se_render.specular", SPECULAR_FORMAT);
        let history = [
            make("se_render.taa_a", post_size, HDR_FORMAT, 1, 1),
            make("se_render.taa_b", post_size, HDR_FORMAT, 1, 1),
        ];
        let post_hdr = layout.temporal().then(|| {
            [
                make("se_render.post_hdr_a", post_size, HDR_FORMAT, 1, 1),
                make("se_render.post_hdr_b", post_size, HDR_FORMAT, 1, 1),
            ]
        });
        let effect = layout.effect_size();
        // AO flouté : r = occlusion, g = Z caméra (retour guidé par la profondeur).
        let ao = [
            make("se_render.ao_raw", effect, AO_FORMAT, 1, 1),
            make("se_render.ao", effect, AO_BLUR_FORMAT, 1, 1),
        ];
        let ssr = layout
            .half_res
            .then(|| make("se_render.ssr", effect, HDR_FORMAT, 1, 1));
        let ldr = [
            make("se_render.ldr_a", post_size, display, 1, 1),
            make("se_render.ldr_b", post_size, display, 1, 1),
        ];
        let edges = make("se_render.smaa_edges", post_size, LDR_FORMAT, 1, 1);
        let weights = make("se_render.smaa_weights", post_size, LDR_FORMAT, 1, 1);
        let exposure = [
            make("se_render.exposure_a", (1, 1), EXPOSURE_FORMAT, 1, 1),
            make("se_render.exposure_b", (1, 1), EXPOSURE_FORMAT, 1, 1),
        ];
        let velocity = layout.motion.then(|| {
            [
                make("se_render.velocity_a", size, VELOCITY_FORMAT, 1, 1),
                make("se_render.velocity_b", size, VELOCITY_FORMAT, 1, 1),
            ]
        });
        let velocity_tiles = layout.motion.then(|| {
            let columns = layout.motion_tiles();
            let rows = (columns * size.1).div_ceil(size.0.max(1));
            ["se_render.velocity_tiles", "se_render.velocity_spread"]
                .map(|label| make(label, (columns, rows), VELOCITY_FORMAT, 1, 1))
        });
        // Bloom à mi-résolution (de la sortie du post-traitement), un niveau de mip par étage.
        let half = ((post_size.0 / 2).max(1), (post_size.1 / 2).max(1));
        let lens = layout.lens.then(|| {
            let rows = (LENS_TILES * half.1).div_ceil(half.0);
            let tiles = (LENS_TILES, rows);
            LensTargets {
                setup: make("se_render.lens_setup", half, HDR_FORMAT, 1, 1),
                tiles: [
                    make("se_render.lens_tiles", tiles, VELOCITY_FORMAT, 1, 1),
                    make("se_render.lens_reach", tiles, VELOCITY_FORMAT, 1, 1),
                ],
                far: make("se_render.lens_far", half, HDR_FORMAT, 1, 1),
                near: make("se_render.lens_near", half, HDR_FORMAT, 1, 1),
            }
        });
        let zones = layout.zones.then(|| {
            let size = (post_size.0.div_ceil(ZONE), post_size.1.div_ceil(ZONE));
            make("se_render.zones", size, EXPOSURE_FORMAT, 1, 1)
        });
        let meter = make("se_render.meter", METER_SIZE, VELOCITY_FORMAT, 1, 1);
        let camera = ["se_render.camera_a", "se_render.camera_b"].map(|label| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: 2,
                    height: 1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: HDR_FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            })
        });
        let levels = layout.bloom_mips();
        let bloom = texture(device, "se_render.bloom", half, HDR_FORMAT, 1, levels);
        let bloom_mips = (0..levels)
            .map(|level| {
                bloom.create_view(&wgpu::TextureViewDescriptor {
                    base_mip_level: level,
                    mip_level_count: Some(1),
                    ..Default::default()
                })
            })
            .collect();
        keep.push(bloom);
        Self {
            msaa,
            layout,
            hdr_ms,
            normal_ms,
            indirect_ms,
            specular_ms,
            depth,
            depth_copy,
            hdr,
            normal,
            indirect,
            specular,
            history,
            post_hdr,
            ao,
            ssr,
            ldr,
            edges,
            weights,
            bloom_mips,
            exposure,
            velocity,
            velocity_tiles,
            camera,
            meter,
            lens,
            zones,
            _textures: keep,
        }
    }

    pub(crate) fn post_depth(&self) -> &wgpu::TextureView {
        self.depth_copy.as_ref().unwrap_or(&self.depth)
    }
}

struct Pipelines {
    ssao: RenderPipeline,
    ssao_blur: RenderPipeline,
    lighting: RenderPipeline,
    taa: RenderPipeline,
    dof: RenderPipeline,
    motion: RenderPipeline,
    motion_tiles: RenderPipeline,
    motion_spread: RenderPipeline,
    /// Phase 210 : appareil photo réel.
    camera: RenderPipeline,
    meter: RenderPipeline,
    zones: RenderPipeline,
    lens_setup: RenderPipeline,
    lens_tiles: RenderPipeline,
    lens_reach: RenderPipeline,
    lens_gather: RenderPipeline,
    lens: RenderPipeline,
    exposure: RenderPipeline,
    bloom_prefilter: RenderPipeline,
    bloom_down: RenderPipeline,
    bloom_up: RenderPipeline,
    /// Phase 210 : reflets internes et traînée de l\'objectif.
    flares: RenderPipeline,
    composite: RenderPipeline,
    fxaa: RenderPipeline,
    smaa_edges: RenderPipeline,
    smaa_weights: RenderPipeline,
    smaa_blend: RenderPipeline,
    final_pass: RenderPipeline,
    /// Phase 96 : reflets en espace écran seuls (demi-résolution).
    ssr: RenderPipeline,
    /// Phase 96 : passe AA, ou composition sans AA, fusionnée avec la passe finale (écrit
    /// directement dans la cible quand il n'y a ni changement de taille ni netteté).
    composite_out: RenderPipeline,
    fxaa_out: RenderPipeline,
    smaa_blend_out: RenderPipeline,
}

/// Où se trouve l'image courante dans la chaîne.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Slot {
    Hdr(usize),
    History(usize),
    /// Image HDR à la taille de sortie (après la TAAU).
    Post(usize),
}

/// Phase 131 : ce qui suit une vue d'une image à l'autre (TAA, exposition, flou). En écran
/// partagé, chaque joueur a le sien.
#[derive(Default)]
pub(crate) struct ViewHistory {
    targets: Option<Targets>,
    frame_index: u32,
    prev_view_proj: Option<Mat4>,
    exposure_cur: usize,
    camera_cur: usize,
    history_cur: usize,
    motion: MotionHistory,
}

impl ViewHistory {
    /// Phase 113 : l'origine de l'image s'est déplacée de `delta`.
    pub(crate) fn move_origin(&mut self, delta: DVec3) {
        move_view(&mut self.prev_view_proj, delta);
        self.motion.move_origin(delta);
    }
}

/// Phase 113 : même vue, pour des positions mesurées depuis une origine déplacée de `delta`.
pub(crate) fn move_view(view_proj: &mut Option<Mat4>, delta: DVec3) {
    if let Some(m) = view_proj {
        *m = (m.as_dmat4() * DMat4::from_translation(delta)).as_mat4();
    }
}

/// Chaîne de post-traitement et tampons de la scène.
pub(crate) struct PostProcessor {
    layout: wgpu::BindGroupLayout,
    uniform: wgpu::Buffer,
    /// Phase 96 : mêmes uniformes avec `size` = taille de sortie du post-traitement, pour
    /// les passes qui suivent la TAAU.
    uniform_post: wgpu::Buffer,
    lin: wgpu::Sampler,
    point: wgpu::Sampler,
    pipelines: Pipelines,
    depth_copy_layout: wgpu::BindGroupLayout,
    depth_copy: RenderPipeline,
    dummy: wgpu::TextureView,
    _dummy_texture: wgpu::Texture,
    lut: Option<(wgpu::TextureView, u32)>,
    _lut_texture: Option<wgpu::Texture>,
    lut_key: Option<String>,
    pub targets: Option<Targets>,
    /// La cible attend des couleurs linéaires (format sRGB, ou flottant en HDR).
    linear_target: bool,
    /// Phase 124 : format de l'image après le tone mapping (flottant en HDR).
    display_format: wgpu::TextureFormat,
    /// Phase 124 : marge des hautes lumières (1 = écran ordinaire).
    headroom: f32,
    frame_index: u32,
    prev_view_proj: Option<Mat4>,
    exposure_cur: usize,
    /// Phase 210 : état de l'appareil photo de la dernière image ; `None` sans appareil.
    camera_cur: usize,
    camera_used: Option<(PhysicalCamera, f32)>,
    /// Phase 210 : textures lues par les passes qui suivent l'éclairage écran (liaisons 11, 12).
    late: [Option<wgpu::TextureView>; 2],
    history_cur: usize,
    /// Phase 124 : objets suivis d'une image à l'autre.
    pub(crate) motion: MotionHistory,
    msaa_supported: Vec<u32>,
    /// Derniers réglages effectivement appliqués (après bornage).
    pub last_settings: PostSettings,
    /// Phase 104 : reflets / AO ray tracés de l'image en cours.
    rt: Option<super::raytrace::HybridOutput>,
    /// Phase 104 : l'image HDR est path tracée (pas d'AO ni de reflets écran par-dessus).
    path_traced: bool,
}

impl PostProcessor {
    pub fn new(gpu: &GpuContext, target_format: wgpu::TextureFormat) -> Result<Self, RenderError> {
        let device = &gpu.device;
        let mut entries = vec![
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
            tex_entry(3, false),
        ];
        entries.extend((4..=13).map(|b| tex_entry(b, true)));
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render.post_layout"),
            entries: &entries,
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("se_render.post_pipeline_layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let module = |label: &str, source: &str| {
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(label),
                source: wgpu::ShaderSource::Wgsl(format!("{COMMON}\n{source}").into()),
            })
        };
        let ssao = module("se_render.ssao", include_str!("ssao.wgsl"));
        let lighting = module(
            "se_render.lighting",
            &include_str!("lighting.wgsl")
                .replacen("//#smooth", &smooth_source(), 1)
                .replacen("//#bounce_max", &bounce_max_source(), 1),
        );
        let taa = module("se_render.taa", include_str!("taa.wgsl"));
        let dof = module("se_render.dof", include_str!("dof.wgsl"));
        let with_camera =
            |label: &str, source: &str| module(label, &format!("{CAMERA_STATE}\n{source}"));
        let motion = with_camera("se_render.motion", include_str!("motion.wgsl"));
        let camera = module("se_render.camera", include_str!("camera.wgsl"));
        let lens = with_camera("se_render.lens", include_str!("lens.wgsl"));
        let exposure = module("se_render.exposure", include_str!("exposure.wgsl"));
        let bloom = module("se_render.bloom", include_str!("bloom.wgsl"));
        let composite = with_camera("se_render.composite", include_str!("composite.wgsl"));
        let aa = module("se_render.aa", include_str!("aa.wgsl"));
        let final_module = module("se_render.final", include_str!("final.wgsl"));
        let pipe_to = |m: &wgpu::ShaderModule,
                       entry: &str,
                       formats: &[wgpu::TextureFormat],
                       blend: Option<wgpu::BlendState>| {
            let targets: Vec<_> = formats
                .iter()
                .map(|&format| {
                    Some(wgpu::ColorTargetState {
                        format,
                        blend,
                        write_mask: wgpu::ColorWrites::ALL,
                    })
                })
                .collect();
            crate::three::pipelines::render(
                device,
                &wgpu::RenderPipelineDescriptor {
                    label: Some(entry),
                    layout: Some(&pipeline_layout),
                    vertex: wgpu::VertexState {
                        module: m,
                        entry_point: Some("vs_full"),
                        compilation_options: wgpu::PipelineCompilationOptions::default(),
                        buffers: &[],
                    },
                    primitive: wgpu::PrimitiveState::default(),
                    depth_stencil: None,
                    multisample: wgpu::MultisampleState::default(),
                    fragment: Some(wgpu::FragmentState {
                        module: m,
                        entry_point: Some(entry),
                        compilation_options: wgpu::PipelineCompilationOptions::default(),
                        targets: &targets,
                    }),
                    multiview_mask: None,
                    cache: None,
                },
            )
        };
        let pipe =
            |m: &wgpu::ShaderModule,
             entry: &str,
             format: wgpu::TextureFormat,
             blend: Option<wgpu::BlendState>| { pipe_to(m, entry, &[format], blend) };
        let additive = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent::REPLACE,
        };
        // Phase 124 : une cible flottante est une sortie HDR (linéaire, au-delà de 1).
        let hdr_target = target_format == HDR_FORMAT;
        let display_format = if hdr_target { HDR_FORMAT } else { LDR_FORMAT };
        let pipelines = Pipelines {
            ssao: pipe(&ssao, "fs_ssao", AO_FORMAT, None),
            ssao_blur: pipe(&ssao, "fs_ssao_blur", AO_BLUR_FORMAT, None),
            lighting: pipe(&lighting, "fs_lighting", HDR_FORMAT, None),
            taa: pipe(&taa, "fs_taa", HDR_FORMAT, None),
            dof: pipe(&dof, "fs_dof", HDR_FORMAT, None),
            motion: pipe(&motion, "fs_motion", HDR_FORMAT, None),
            motion_tiles: pipe(&motion, "fs_tiles", VELOCITY_FORMAT, None),
            motion_spread: pipe(&motion, "fs_spread", VELOCITY_FORMAT, None),
            camera: pipe(&camera, "fs_camera", HDR_FORMAT, None),
            meter: pipe(&camera, "fs_meter", VELOCITY_FORMAT, None),
            zones: pipe(&camera, "fs_zones", EXPOSURE_FORMAT, None),
            lens_setup: pipe(&lens, "fs_lens_setup", HDR_FORMAT, None),
            lens_tiles: pipe(&lens, "fs_lens_tiles", VELOCITY_FORMAT, None),
            lens_reach: pipe(&lens, "fs_lens_reach", VELOCITY_FORMAT, None),
            lens_gather: pipe_to(&lens, "fs_lens_gather", &[HDR_FORMAT, HDR_FORMAT], None),
            lens: pipe(&lens, "fs_lens", HDR_FORMAT, None),
            exposure: pipe(&exposure, "fs_exposure", EXPOSURE_FORMAT, None),
            bloom_prefilter: pipe(&bloom, "fs_prefilter", HDR_FORMAT, None),
            bloom_down: pipe(&bloom, "fs_down", HDR_FORMAT, None),
            bloom_up: pipe(&bloom, "fs_up", HDR_FORMAT, Some(additive)),
            flares: pipe(&bloom, "fs_flares", HDR_FORMAT, Some(additive)),
            composite: pipe(&composite, "fs_composite", display_format, None),
            fxaa: pipe(&aa, "fs_fxaa", display_format, None),
            smaa_edges: pipe(&aa, "fs_smaa_edges", LDR_FORMAT, None),
            smaa_weights: pipe(&aa, "fs_smaa_weights", LDR_FORMAT, None),
            smaa_blend: pipe(&aa, "fs_smaa_blend", display_format, None),
            final_pass: pipe(&final_module, "fs_final", target_format, None),
            ssr: pipe(&lighting, "fs_ssr", HDR_FORMAT, None),
            composite_out: pipe(&composite, "fs_composite_out", target_format, None),
            fxaa_out: pipe(&aa, "fs_fxaa_out", target_format, None),
            smaa_blend_out: pipe(&aa, "fs_smaa_blend_out", target_format, None),
        };

        let depth_copy_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render.depth_copy_layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Depth,
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: true,
                },
                count: None,
            }],
        });
        let copy_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("se_render.depth_copy"),
            source: wgpu::ShaderSource::Wgsl(include_str!("depth_copy.wgsl").into()),
        });
        let copy_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("se_render.depth_copy_pipeline_layout"),
            bind_group_layouts: &[Some(&depth_copy_layout)],
            immediate_size: 0,
        });
        let depth_copy = crate::three::pipelines::render(
            device,
            &wgpu::RenderPipelineDescriptor {
                label: Some("se_render.depth_copy"),
                layout: Some(&copy_layout),
                vertex: wgpu::VertexState {
                    module: &copy_module,
                    entry_point: Some("vs_copy"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &[],
                },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &copy_module,
                    entry_point: Some("fs_copy"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[Some(DEPTH_COPY_FORMAT.into())],
                }),
                multiview_mask: None,
                cache: None,
            },
        );

        let uniform_buffer = |label: &str| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: std::mem::size_of::<PostUniform>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let uniform = uniform_buffer("se_render.post_uniform");
        let uniform_post = uniform_buffer("se_render.post_uniform_out");
        let sampler = |label: &str, filter: wgpu::FilterMode| {
            device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some(label),
                mag_filter: filter,
                min_filter: filter,
                ..Default::default()
            })
        };
        let dummy_texture = texture(device, "se_render.post_dummy", (1, 1), HDR_FORMAT, 1, 1);
        let dummy = view(&dummy_texture);
        // Sans cette option, un appareil refuse ×2 même si sa carte l'accepte.
        let any_count = (gpu.device.features())
            .contains(wgpu::Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES);
        let msaa_supported = [1u32, 2, 4]
            .into_iter()
            .filter(|&n| n != 2 || any_count)
            .filter(|&n| {
                n == 1
                    || [
                        HDR_FORMAT,
                        NORMAL_FORMAT,
                        INDIRECT_FORMAT,
                        SPECULAR_FORMAT,
                        super::renderer::DEPTH_FORMAT,
                    ]
                    .iter()
                    .all(|f| {
                        gpu.adapter
                            .get_texture_format_features(*f)
                            .flags
                            .sample_count_supported(n)
                    })
            })
            .collect();
        Ok(Self {
            layout,
            uniform,
            uniform_post,
            lin: sampler("se_render.post_linear", wgpu::FilterMode::Linear),
            point: sampler("se_render.post_point", wgpu::FilterMode::Nearest),
            pipelines,
            depth_copy_layout,
            depth_copy,
            dummy,
            _dummy_texture: dummy_texture,
            lut: None,
            _lut_texture: None,
            lut_key: None,
            targets: None,
            linear_target: target_format.is_srgb() || hdr_target,
            display_format,
            headroom: 1.0,
            frame_index: 0,
            prev_view_proj: None,
            exposure_cur: 0,
            camera_cur: 0,
            camera_used: None,
            late: [None, None],
            history_cur: 0,
            motion: MotionHistory::default(),
            msaa_supported,
            last_settings: PostSettings::default(),
            rt: None,
            path_traced: false,
        })
    }

    /// MSAA réellement utilisable (le plus grand nombre supporté ≤ demandé).
    pub fn msaa_for(&self, requested: u32) -> u32 {
        self.msaa_supported
            .iter()
            .copied()
            .filter(|&n| n <= requested)
            .max()
            .unwrap_or(1)
    }

    /// Numéro de l'image courante (gigue TAA).
    pub fn frame_index(&self) -> u32 {
        self.frame_index
    }

    /// Remet le numéro d'image à 0 : une image isolée (capture) ne dépend ainsi pas du
    /// nombre d'images rendues avant elle (gigue, bruit des ombres et de Myriade).
    pub(crate) fn reset_frame_index(&mut self) {
        self.frame_index = 0;
    }

    /// Phase 131 : échange l'historique en cours avec celui d'une autre vue.
    pub(crate) fn swap_history(&mut self, other: &mut ViewHistory) {
        use std::mem::swap;
        swap(&mut self.targets, &mut other.targets);
        swap(&mut self.frame_index, &mut other.frame_index);
        swap(&mut self.prev_view_proj, &mut other.prev_view_proj);
        swap(&mut self.exposure_cur, &mut other.exposure_cur);
        swap(&mut self.camera_cur, &mut other.camera_cur);
        swap(&mut self.history_cur, &mut other.history_cur);
        swap(&mut self.motion, &mut other.motion);
    }

    /// Phase 113 : l'origine de l'image s'est déplacée de `delta`.
    pub(crate) fn move_origin(&mut self, delta: DVec3) {
        move_view(&mut self.prev_view_proj, delta);
        self.motion.move_origin(delta);
    }

    /// Phase 124 : marge des hautes lumières ; reste à 1 si la cible n'est pas flottante.
    pub(crate) fn set_headroom(&mut self, headroom: f32) {
        self.headroom = if self.display_format == HDR_FORMAT && headroom.is_finite() {
            headroom.clamp(1.0, 125.0)
        } else {
            1.0
        };
    }

    /// Phase 124 : caméra de l'image précédente, si un historique existe.
    pub(crate) fn previous_view_proj(&self) -> Option<Mat4> {
        self.prev_view_proj
    }

    /// Phase 124 : texture de vitesse `index` et profondeur lisible de la scène.
    pub(crate) fn velocity_target(
        &self,
        index: usize,
    ) -> Option<(&wgpu::TextureView, &wgpu::TextureView)> {
        let targets = self.targets.as_ref()?;
        Some((&targets.velocity.as_ref()?[index], targets.post_depth()))
    }

    /// Clé de la LUT chargée (chemin), `None` sans LUT.
    pub fn lut_key(&self) -> Option<&str> {
        self.lut_key.as_deref()
    }

    /// Charge (ou retire avec `None`) la LUT d'étalonnage : bande de N tuiles N×N.
    pub fn set_lut(
        &mut self,
        gpu: &GpuContext,
        key: Option<&str>,
        image: Option<&ImageData>,
    ) -> Result<(), RenderError> {
        let Some(image) = image else {
            self.lut = None;
            self._lut_texture = None;
            self.lut_key = None;
            return Ok(());
        };
        let n = image.height();
        if n < 2 || image.width() != n * n {
            return Err(RenderError::InvalidLut {
                width: image.width(),
                height: image.height(),
            });
        }
        let texture = super::renderer::upload_rgba_format(
            gpu,
            "se_render.lut",
            image,
            wgpu::TextureFormat::Rgba8Unorm,
        )?;
        self.lut = Some((view(&texture), n));
        self._lut_texture = Some(texture);
        self.lut_key = key.map(str::to_owned);
        Ok(())
    }

    /// Des tampons existent déjà.
    pub fn has_targets(&self) -> bool {
        self.targets.is_some()
    }

    /// Les tampons ont déjà cette disposition.
    pub fn has_layout(&self, layout: TargetLayout) -> bool {
        self.targets.as_ref().is_some_and(|t| t.layout == layout)
    }

    /// Format de l'image finale avant la surface.
    pub fn display_format(&self) -> wgpu::TextureFormat {
        self.display_format
    }

    /// Prépare les tampons pour une disposition donnée (résolutions, MSAA, bloom) ; `spare` : des
    /// tampons créés d'avance, pris s'ils conviennent. Renvoie ceux qui ne servent plus.
    pub fn ensure_targets(
        &mut self,
        device: &wgpu::Device,
        layout: TargetLayout,
        spare: Option<Targets>,
    ) -> Option<Targets> {
        if !self.has_layout(layout) {
            let next = (spare.filter(|t| t.layout == layout))
                .unwrap_or_else(|| Targets::new(device, layout, self.display_format));
            let old = self.targets.replace(next);
            // Historique neuf : la TAA repart de l'image courante.
            self.prev_view_proj = None;
            self.motion.clear();
            return old;
        }
        None
    }

    #[allow(clippy::too_many_arguments)]
    fn group(
        &self,
        device: &wgpu::Device,
        targets: &Targets,
        uniform: &wgpu::Buffer,
        src: &wgpu::TextureView,
        aux1: Option<&wgpu::TextureView>,
        aux2: Option<&wgpu::TextureView>,
        aux3: Option<&wgpu::TextureView>,
    ) -> wgpu::BindGroup {
        fn tex(binding: u32, v: &wgpu::TextureView) -> wgpu::BindGroupEntry<'_> {
            wgpu::BindGroupEntry {
                binding,
                resource: wgpu::BindingResource::TextureView(v),
            }
        }
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render.post_group"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.lin),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.point),
                },
                tex(3, targets.post_depth()),
                tex(4, &targets.normal),
                tex(5, src),
                tex(6, aux1.unwrap_or(&self.dummy)),
                tex(7, aux2.unwrap_or(&self.dummy)),
                tex(8, aux3.unwrap_or(&self.dummy)),
                tex(9, &targets.indirect),
                tex(10, &targets.specular),
                tex(
                    11,
                    self.rt
                        .as_ref()
                        .and_then(|rt| rt.smooth.as_ref())
                        .or(self.late[0].as_ref())
                        .unwrap_or(&self.dummy),
                ),
                tex(
                    12,
                    self.rt
                        .as_ref()
                        .and_then(|rt| rt.bounce.as_ref())
                        .map(|b| &b[0])
                        .or(self.late[1].as_ref())
                        .unwrap_or(&self.dummy),
                ),
                tex(
                    13,
                    self.rt
                        .as_ref()
                        .and_then(|rt| rt.bounce.as_ref())
                        .map_or(&self.dummy, |b| &b[1]),
                ),
            ],
        })
    }

    fn pass(
        encoder: &mut wgpu::CommandEncoder,
        pipeline: &RenderPipeline,
        target: &wgpu::TextureView,
        group: &wgpu::BindGroup,
        load: bool,
    ) {
        Self::pass_to(encoder, pipeline, &[target], group, load);
    }

    /// Comme [`Self::pass`], vers plusieurs cibles.
    fn pass_to(
        encoder: &mut wgpu::CommandEncoder,
        pipeline: &RenderPipeline,
        targets: &[&wgpu::TextureView],
        group: &wgpu::BindGroup,
        load: bool,
    ) {
        let attachments: Vec<_> = targets
            .iter()
            .map(|&view| {
                Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: if load {
                            wgpu::LoadOp::Load
                        } else {
                            wgpu::LoadOp::Clear(wgpu::Color::BLACK)
                        },
                        store: wgpu::StoreOp::Store,
                    },
                })
            })
            .collect();
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("se_render.post_pass"),
            color_attachments: &attachments,
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, group, &[]);
        pass.draw(0..3, 0..1);
    }

    fn uniform(
        &self,
        s: &PostSettings,
        f: &PostFrame,
        (size, post_size): ((u32, u32), (u32, u32)),
        out: (u32, u32),
        reset: bool,
    ) -> PostUniform {
        let rt_ao = self.rt.as_ref().is_some_and(|r| r.ao.is_some());
        let rt_refl = self.rt.as_ref().is_some_and(|r| r.reflections.is_some());
        let rt_half = self.rt.as_ref().is_some_and(|r| r.half);
        let rt_smooth = self.rt.as_ref().is_some_and(|r| r.smooth.is_some());
        let rt_bounce = self.rt.as_ref().is_some_and(|r| r.bounce.is_some());
        let rt_flags = (u32::from(rt_refl)
            | (u32::from(rt_ao) << 1)
            | (u32::from(rt_half) << 2)
            | (u32::from(rt_smooth) << 3)
            | (u32::from(rt_bounce) << 4)) as f32;
        let view_proj = f.proj * f.view;
        let prev = self.prev_view_proj.unwrap_or(view_proj);
        let m = |m: Mat4| m.to_cols_array_2d();
        let sz = |s: (u32, u32)| {
            let (w, h) = (s.0.max(1) as f32, s.1.max(1) as f32);
            [w, h, 1.0 / w, 1.0 / h]
        };
        let tone = |[r, g, b]: [f32; 3], w: f32| [r, g, b, w];
        let light_view = (f.view * f.light_dir.normalize_or(Vec3::NEG_Y).extend(0.0)).truncate();
        PostUniform {
            view_proj: m(view_proj),
            inv_view_proj: m(view_proj.inverse()),
            reproject: m(reprojection(prev, view_proj)),
            proj: m(f.proj),
            inv_proj: m(f.proj.inverse()),
            view: m(f.view),
            size: sz(size),
            out_size: sz(out),
            frame: [f.time, f.dt.max(0.0), self.frame_index as f32, flag(reset)],
            jitter: {
                let encoded = 1.055 * self.headroom.powf(1.0 / 2.4) - 0.055;
                [
                    f.jitter_uv[0],
                    f.jitter_uv[1],
                    self.headroom,
                    encoded.max(1.0),
                ]
            },
            exposure: [
                flag(s.exposure.auto),
                s.exposure.compensation,
                s.exposure.min_ev,
                s.exposure.max_ev,
            ],
            exposure2: [
                match s.light_scale {
                    LightScale::Classic => s.exposure.speed,
                    LightScale::Real => -s.exposure.speed,
                },
                0.0,
                0.0,
                // Vue immobile par rayons : poids de cette image dans la moyenne (`taa.wgsl`).
                // Négatif : quelque chose change, mais la lumière vient quand même des rayons ;
                // au-dessus de -1, seuls le soleil et le ciel changent.
                match f.settled {
                    None => 0.0,
                    Some(0) => -1.0 / (f.posed + 1).min(POSED_FRAMES) as f32,
                    Some(n) => 1.0 / (n + 1).min(SETTLED_FRAMES) as f32,
                },
            ],
            bloom: [
                s.bloom.intensity,
                s.bloom.threshold,
                s.bloom.radius,
                flag(s.bloom.enabled),
            ],
            grading: [
                s.color_grading.contrast,
                s.color_grading.saturation,
                s.color_grading.temperature,
                s.color_grading.tint,
            ],
            grading2: [
                flag(s.color_grading.enabled),
                flag(self.lut.is_some() && s.color_grading.lut.is_some()),
                s.color_grading.lut_strength,
                match s.tonemap {
                    Tonemap::None => 0.0,
                    Tonemap::Reinhard => 1.0,
                    Tonemap::Aces => 2.0,
                    Tonemap::Agx => 3.0,
                },
            ],
            grading_shadows: tone(s.color_grading.shadows, s.color_grading.vibrance),
            grading_midtones: tone(s.color_grading.midtones, s.color_grading.hue.to_radians()),
            grading_highlights: tone(s.color_grading.highlights, f.drawn_light),
            fx: [
                if s.vignette.enabled {
                    s.vignette.intensity.clamp(0.0, 1.0)
                } else {
                    0.0
                },
                s.vignette.smoothness.clamp(0.0, 1.0),
                if s.grain.enabled {
                    s.grain.intensity.clamp(0.0, 1.0)
                } else {
                    0.0
                },
                if s.chromatic_aberration.enabled {
                    s.chromatic_aberration.intensity.clamp(0.0, 1.0)
                } else {
                    0.0
                },
            ],
            dof: [
                s.depth_of_field.focus_distance,
                s.depth_of_field.focus_range,
                s.depth_of_field.max_blur,
                flag(s.depth_of_field.enabled),
            ],
            motion: {
                let pose = s.camera.is_some_and(|c| c.motion_blur);
                let samples = s.motion_blur.samples;
                [
                    s.motion_blur.intensity,
                    if pose { samples.max(24) } else { samples } as f32,
                    flag(s.motion_blur.enabled || pose),
                    2.0 / if pose { POSE_TILES } else { MOTION_TILES } as f32,
                ]
            },
            ssao: [
                s.ssao.radius,
                s.ssao.intensity.clamp(0.0, 4.0),
                s.ssao.samples as f32,
                flag(rt_ao || (s.ssao.enabled && !self.path_traced)),
            ],
            ssr: [
                s.ssr.intensity.clamp(0.0, 1.0),
                s.ssr.max_distance,
                s.ssr.steps as f32,
                flag(s.ssr.enabled && !rt_refl && !self.path_traced),
            ],
            misc: [
                s.sharpen,
                flag(self.linear_target),
                flag(f.keep_alpha),
                self.lut.as_ref().map_or(16.0, |(_, n)| *n as f32),
            ],
            light: Vec4::from((
                light_view,
                flag(f.contact_shadows.is_some() && !self.path_traced),
            ))
            .to_array(),
            extra: {
                let (length, intensity) = f.contact_shadows.unwrap_or((0.0, 0.0));
                // w : phase 104, effets ray tracés (1 reflets, 2 AO, 4 mi-résolution).
                [length, f.gi_strength, intensity, rt_flags]
            },
            post_size: sz(post_size),
            vision: {
                let [r, g, b] = s.color_matrix;
                let active = s.color_matrix != se_color::IDENTITY;
                [tone(r, flag(active)), tone(g, 0.0), tone(b, 0.0)]
            },
            camera: s.camera.map_or([[0.0; 4]; 7], |c| {
                c.uniform(
                    c.focal(f.proj.x_axis.x),
                    f.nits,
                    s.tonemap.middle_gray(),
                    LENS_REACH * post_size.0 as f32,
                    lens_taps(s.quality),
                )
            }),
        }
    }

    /// Copie la profondeur MSAA de la scène en R32Float (no-op sans MSAA).
    pub(crate) fn copy_depth(&self, device: &wgpu::Device, encoder: &mut wgpu::CommandEncoder) {
        let Some(targets) = self.targets.as_ref() else {
            return;
        };
        if targets.msaa > 1
            && let Some(copy) = targets.depth_copy.as_ref()
        {
            let group = self.depth_copy_group(device, targets);
            Self::pass(encoder, &self.depth_copy, copy, &group, false);
        }
    }

    /// [`Self::copy_depth`] dans les seules zones `areas`, le reste étant déjà à jour.
    pub(crate) fn copy_depth_in(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        areas: &[Area],
    ) {
        let Some(targets) = self.targets.as_ref().filter(|t| t.msaa > 1) else {
            return;
        };
        let Some(copy) = targets.depth_copy.as_ref() else {
            return;
        };
        let group = self.depth_copy_group(device, targets);
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("se_render.depth_copy_part"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: copy,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.depth_copy);
        pass.set_bind_group(0, &group, &[]);
        for area in areas {
            area.clip(&mut pass);
            pass.draw(0..3, 0..1);
        }
    }

    fn depth_copy_group(&self, device: &wgpu::Device, targets: &Targets) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render.depth_copy_group"),
            layout: &self.depth_copy_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&targets.depth),
            }],
        })
    }

    /// Phase 104 : G-buffer de l'image (profondeur lisible, normales + rugosité, HDR résolu,
    /// taille interne) pour les passes ray tracées.
    pub(crate) fn gbuffer(&self) -> Option<super::raytrace::GBuffer<'_>> {
        self.targets.as_ref().map(|t| super::raytrace::GBuffer {
            depth: t.post_depth(),
            normal: &t.normal,
            hdr: &t.hdr[0],
            specular: &t.specular,
            indirect: &t.indirect,
            velocity: t
                .velocity
                .as_ref()
                .map(|v| &v[self.motion.current])
                .filter(|_| self.motion.live[self.motion.current]),
            size: t.layout.size,
        })
    }

    /// Phase 210 : réglages utilisés par l'appareil photo de la dernière image ; attend la carte
    /// graphique. `None` sans appareil réel.
    pub(crate) fn camera_reading(&self, gpu: &GpuContext) -> Option<CameraReading> {
        let (camera, focal) = self.camera_used.as_ref()?;
        let texture = &self.targets.as_ref()?.camera[self.camera_cur];
        let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("se_render.camera_read"),
            size: 256,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(256),
                    rows_per_image: None,
                },
            },
            texture.size(),
        );
        gpu.queue.submit([encoder.finish()]);
        let slice = buffer.slice(..16);
        let (sent, received) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = sent.send(r);
        });
        gpu.device.poll(wgpu::PollType::wait_indefinitely()).ok()?;
        received.recv().ok()?.ok()?;
        let bytes = slice.get_mapped_range().ok()?;
        let mut texels = [[0.0; 4]; 2];
        for (value, pair) in texels.iter_mut().flatten().zip(bytes.as_chunks::<2>().0) {
            *value = lens::half_to_f32(u16::from_le_bytes(*pair));
        }
        Some(CameraReading::decode(texels, *focal, camera))
    }

    /// Taille interne des tampons (0 × 0 avant la première image).
    pub(crate) fn internal_size(&self) -> (u32, u32) {
        self.targets.as_ref().map_or((0, 0), |t| t.layout.size)
    }

    /// Dernière image lissée par la TAA, avant l'exposition. À ne lire que si la TAA tourne et si la
    /// vue continue celle d'avant.
    pub(crate) fn last_image(&self) -> Option<&wgpu::TextureView> {
        self.targets.as_ref().map(|t| &t.history[self.history_cur])
    }

    /// Phase 104 : résultats ray tracés à utiliser par la prochaine [`Self::run`].
    pub(crate) fn set_ray_traced(
        &mut self,
        hybrid: Option<super::raytrace::HybridOutput>,
        path_traced: bool,
    ) {
        self.rt = hybrid;
        self.path_traced = path_traced;
    }

    /// Image HDR résolue, lumière indirecte et reflet : cibles d'un voile plein écran.
    pub(crate) fn veil_targets(&self) -> Option<[&wgpu::TextureView; 3]> {
        self.targets
            .as_ref()
            .map(|t| [&t.hdr[0], &t.indirect, &t.specular])
    }

    /// Profondeur de la scène lisible comme flottant (copie R32Float en MSAA) et image HDR
    /// résolue, pour les passes qui se dessinent par-dessus la scène (brouillard, pluie).
    pub(crate) fn scene_views(&self) -> Option<(&wgpu::TextureView, &wgpu::TextureView)> {
        self.targets.as_ref().map(|t| (t.post_depth(), &t.hdr[0]))
    }

    /// Enregistre toute la chaîne, de l'image HDR de la scène jusqu'à `target`.
    ///
    /// `timer` reçoit une marque après chaque groupe de passes (profil de Tamis).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn run(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        target_size: (u32, u32),
        settings: &PostSettings,
        frame: &PostFrame,
        mut timer: Option<&mut GpuTimer>,
    ) {
        // Avant de prendre les cibles : la copie les lit dans `self`.
        self.copy_depth(&gpu.device, encoder);
        let Some(targets) = self.targets.take() else {
            return;
        };
        let mut mark = |encoder: &mut wgpu::CommandEncoder, label: &'static str| {
            if let Some(t) = timer.as_deref_mut() {
                t.mark(encoder, label);
            }
        };
        let device = &gpu.device;
        let reset = frame.reset || self.prev_view_proj.is_none();
        let layout = targets.layout;
        let sizes = (layout.size, layout.post_size);
        // Le SSR à part (demi-résolution) ne sert que si des reflets ray tracés ne le remplacent
        // pas ; `uniform` lit encore `self.rt` et `self.path_traced`, pris juste après.
        let path_traced = self.path_traced;
        let rt_refl_on = self.rt.as_ref().is_some_and(|r| r.reflections.is_some());
        let ssr_split =
            settings.ssr.enabled && !rt_refl_on && !path_traced && targets.ssr.is_some();
        let mut uniform = self.uniform(settings, frame, sizes, target_size, reset);
        self.path_traced = false;
        // y : SSR calculé à part (aux2), z : AO en demi-résolution (suréchantillonnage
        // guidé par la profondeur).
        uniform.exposure2[1] = flag(ssr_split);
        uniform.exposure2[2] = flag(layout.half_res);
        gpu.queue
            .write_buffer(&self.uniform, 0, bytemuck::bytes_of(&uniform));
        let temporal = layout.temporal();
        if temporal {
            let mut out = uniform;
            out.size = out.post_size;
            gpu.queue
                .write_buffer(&self.uniform_post, 0, bytemuck::bytes_of(&out));
        }
        // Uniformes des passes qui tournent à la taille de sortie du post-traitement.
        let u_post = if temporal {
            &self.uniform_post
        } else {
            &self.uniform
        };
        let u_in = &self.uniform;

        let mut history_cur = self.history_cur;
        let mut exposure_cur = self.exposure_cur;
        let mut camera_cur = self.camera_cur;
        self.late = [None, None];
        let p = &self.pipelines;
        let mut slot = Slot::Hdr(0);
        let view_of = |t: &Targets, s: Slot| -> wgpu::TextureView {
            match s {
                Slot::Hdr(i) => t.hdr[i].clone(),
                Slot::History(i) => t.history[i].clone(),
                Slot::Post(i) => t
                    .post_hdr
                    .as_ref()
                    .map_or_else(|| t.hdr[i].clone(), |h| h[i].clone()),
            }
        };
        // Tampon libre pour la passe suivante, à la même taille que l'image courante.
        let free_after = |s: Slot| match s {
            Slot::Hdr(0) => Slot::Hdr(1),
            Slot::Hdr(_) => Slot::Hdr(0),
            Slot::Post(0) => Slot::Post(1),
            Slot::Post(_) => Slot::Post(0),
            Slot::History(_) if temporal => Slot::Post(0),
            Slot::History(_) => Slot::Hdr(0),
        };

        // Phase 104 : l'AO et les reflets ray tracés remplacent SSAO et SSR ; une image path
        // tracée n'en reçoit aucun (sa lumière est déjà complète).
        // Gardé jusqu'à l'éclairage, qui lit aussi les reflets des surfaces lisses.
        let rt = self.rt.clone();
        let rt_ao = rt.as_ref().and_then(|r| r.ao.clone());
        let rt_refl = rt.as_ref().and_then(|r| r.reflections.clone());
        let ssao = settings.ssao.enabled && rt_ao.is_none() && !path_traced;
        let ssr = settings.ssr.enabled && rt_refl.is_none() && !path_traced;
        let contact = frame.contact_shadows.is_some() && !path_traced;
        if ssao {
            let g = self.group(device, &targets, u_in, &targets.hdr[0], None, None, None);
            Self::pass(encoder, &p.ssao, &targets.ao[0], &g, false);
            let g = self.group(device, &targets, u_in, &targets.ao[0], None, None, None);
            Self::pass(encoder, &p.ssao_blur, &targets.ao[1], &g, false);
            mark(encoder, "post : SSAO");
        }
        if let (true, Some(ssr_tex)) = (ssr_split, targets.ssr.as_ref()) {
            let g = self.group(device, &targets, u_in, &targets.hdr[0], None, None, None);
            Self::pass(encoder, &p.ssr, ssr_tex, &g, false);
            mark(encoder, "post : SSR (demi-résolution)");
        }
        if ssao || ssr || contact || rt_ao.is_some() || rt_refl.is_some() {
            let g = self.group(
                device,
                &targets,
                u_in,
                &targets.hdr[0],
                Some(rt_ao.as_ref().unwrap_or(&targets.ao[1])),
                rt_refl
                    .as_ref()
                    .or(ssr_split.then_some(targets.ssr.as_ref()).flatten()),
                rt.as_ref().map(|r| &r.meta),
            );
            Self::pass(encoder, &p.lighting, &targets.hdr[1], &g, false);
            slot = Slot::Hdr(1);
            mark(encoder, "post : éclairage écran (AO, SSR, contact)");
        }
        self.rt = None;
        // Phase 124 : vitesse des objets de cette image et de la précédente (texture neutre,
        // nulle, si rien ne bouge).
        let velocity_of = |index: usize| {
            targets
                .velocity
                .as_ref()
                .filter(|_| self.motion.live[index])
                .map(|v| &v[index])
        };
        let velocity = velocity_of(self.motion.current);
        let past_velocity = velocity_of(1 - self.motion.current);
        if settings.anti_aliasing == AntiAliasing::Taa {
            let prev = history_cur;
            let cur = 1 - prev;
            let src = view_of(&targets, slot);
            let g = self.group(
                device,
                &targets,
                u_in,
                &src,
                Some(&targets.history[prev]),
                velocity,
                past_velocity,
            );
            Self::pass(encoder, &p.taa, &targets.history[cur], &g, false);
            history_cur = cur;
            slot = Slot::History(cur);
            mark(
                encoder,
                if temporal {
                    "post : TAAU (upscaling temporel)"
                } else {
                    "post : TAA"
                },
            );
        }
        // Après la TAA(U), les passes tournent à la taille de sortie du post-traitement.
        let u_after = if matches!(slot, Slot::History(_)) {
            u_post
        } else {
            u_in
        };
        // Phase 210 : la cellule et l'autofocus d'abord, les flous s'en servent.
        if let Some(camera) = &settings.camera {
            let prev = camera_cur;
            camera_cur = 1 - prev;
            let views = [prev, camera_cur].map(|i| view(&targets.camera[i]));
            let src = view_of(&targets, slot);
            let g = self.group(device, &targets, u_after, &src, None, None, None);
            Self::pass(encoder, &p.meter, &targets.meter, &g, false);
            let read = self.group(
                device,
                &targets,
                u_after,
                &targets.meter,
                Some(&views[0]),
                None,
                None,
            );
            Self::pass(encoder, &p.camera, &views[1], &read, false);
            let zones = targets.zones.as_ref().filter(|_| camera.shadow_lift > 0.0);
            if let Some(zones) = zones {
                Self::pass(encoder, &p.zones, zones, &g, false);
            }
            let [_, state] = views;
            self.late = [Some(state), zones.cloned()];
            mark(encoder, "post : appareil photo (mesure)");
        }
        self.camera_used = settings.camera.map(|c| (c, c.focal(frame.proj.x_axis.x)));
        let pose = settings.camera.is_some_and(|c| c.motion_blur);
        let motion_blur = settings.motion_blur.enabled || pose;
        let lens = targets
            .lens
            .as_ref()
            .filter(|_| settings.camera.is_some_and(|c| c.depth_blur));
        let blur = settings.depth_of_field.enabled || lens.is_some() || (motion_blur && !reset);
        if let Some(lens) = lens {
            let src = view_of(&targets, slot);
            let out = free_after(slot);
            let group =
                |src, aux1, aux2| self.group(device, &targets, u_after, src, aux1, aux2, None);
            let g = group(&src, None, None);
            Self::pass(encoder, &p.lens_setup, &lens.setup, &g, false);
            let g = group(&lens.setup, None, None);
            Self::pass(encoder, &p.lens_tiles, &lens.tiles[0], &g, false);
            let g = group(&lens.tiles[0], None, None);
            Self::pass(encoder, &p.lens_reach, &lens.tiles[1], &g, false);
            let g = group(&lens.setup, Some(&lens.tiles[1]), None);
            Self::pass_to(encoder, &p.lens_gather, &[&lens.far, &lens.near], &g, false);
            let g = group(&src, Some(&lens.far), Some(&lens.near));
            Self::pass(encoder, &p.lens, &view_of(&targets, out), &g, false);
            slot = out;
        } else if settings.depth_of_field.enabled {
            let src = view_of(&targets, slot);
            let out = free_after(slot);
            let g = self.group(device, &targets, u_after, &src, None, None, None);
            Self::pass(encoder, &p.dof, &view_of(&targets, out), &g, false);
            slot = out;
        }
        if let (true, Some([tiles, spread])) =
            (motion_blur && !reset, targets.velocity_tiles.as_ref())
        {
            let src = view_of(&targets, slot);
            let out = free_after(slot);
            let g = self.group(device, &targets, u_after, &src, None, velocity, None);
            Self::pass(encoder, &p.motion_tiles, tiles, &g, false);
            let g = self.group(device, &targets, u_after, &src, Some(tiles), None, None);
            Self::pass(encoder, &p.motion_spread, spread, &g, false);
            let g = self.group(
                device,
                &targets,
                u_after,
                &src,
                Some(spread),
                velocity,
                None,
            );
            Self::pass(encoder, &p.motion, &view_of(&targets, out), &g, false);
            slot = out;
        }
        if blur {
            mark(encoder, "post : flous (profondeur de champ, mouvement)");
        }
        let color = view_of(&targets, slot);
        if settings.exposure.auto {
            let prev = exposure_cur;
            let cur = 1 - prev;
            let g = self.group(
                device,
                &targets,
                u_after,
                &color,
                Some(&targets.exposure[prev]),
                None,
                None,
            );
            Self::pass(encoder, &p.exposure, &targets.exposure[cur], &g, false);
            exposure_cur = cur;
        }
        let bloom_on = settings.bloom.enabled && settings.bloom.intensity > 0.0;
        if bloom_on {
            let mips = &targets.bloom_mips;
            let g = self.group(device, &targets, u_after, &color, None, None, None);
            Self::pass(encoder, &p.bloom_prefilter, &mips[0], &g, false);
            for i in 1..mips.len() {
                let g = self.group(device, &targets, u_after, &mips[i - 1], None, None, None);
                Self::pass(encoder, &p.bloom_down, &mips[i], &g, false);
            }
            for i in (0..mips.len().saturating_sub(1)).rev() {
                let g = self.group(device, &targets, u_after, &mips[i + 1], None, None, None);
                Self::pass(encoder, &p.bloom_up, &mips[i], &g, true);
            }
            // Un niveau grossier : les reflets d'un objectif sont hors de sa mise au point.
            let flares = settings
                .camera
                .is_some_and(|c| c.flare > 0.0 || c.streak > 0.0);
            if flares && let Some(source) = mips[1..].iter().take(3).next_back() {
                let g = self.group(device, &targets, u_after, source, None, None, None);
                Self::pass(encoder, &p.flares, &mips[0], &g, true);
            }
        }
        if settings.exposure.auto || bloom_on {
            mark(encoder, "post : exposition et bloom");
        }
        // Phase 91 : une image isolée (capture, première image) n'a pas d'historique pour
        // la TAA ; elle reçoit le SMAA à la place, sinon elle sortirait sans anticrénelage.
        let aa = match settings.anti_aliasing {
            AntiAliasing::Taa if reset => AntiAliasing::Smaa,
            other => other,
        };
        // Phase 96 : sans changement de taille ni netteté, la dernière passe écrit
        // directement dans la cible (la passe finale disparaît).
        let post_out = if matches!(slot, Slot::History(_) | Slot::Post(_)) {
            layout.post_size
        } else {
            layout.size
        };
        let fused = post_out == target_size && settings.sharpen <= 0.0;
        let lut = self.lut.as_ref().map(|(v, _)| v);
        let g = self.group(
            device,
            &targets,
            u_after,
            &color,
            bloom_on.then(|| &targets.bloom_mips[0]),
            settings
                .exposure
                .auto
                .then(|| &targets.exposure[exposure_cur]),
            lut,
        );
        let no_aa = matches!(aa, AntiAliasing::None | AntiAliasing::Taa);
        if fused && no_aa {
            Self::pass(encoder, &p.composite_out, target, &g, false);
        } else {
            Self::pass(encoder, &p.composite, &targets.ldr[0], &g, false);
        }
        let mut ldr = 0;
        match aa {
            AntiAliasing::Fxaa => {
                let g = self.group(device, &targets, u_after, &targets.ldr[0], None, None, None);
                if fused {
                    Self::pass(encoder, &p.fxaa_out, target, &g, false);
                } else {
                    Self::pass(encoder, &p.fxaa, &targets.ldr[1], &g, false);
                }
                ldr = 1;
            }
            AntiAliasing::Smaa => {
                let g = self.group(device, &targets, u_after, &targets.ldr[0], None, None, None);
                Self::pass(encoder, &p.smaa_edges, &targets.edges, &g, false);
                let g = self.group(device, &targets, u_after, &targets.edges, None, None, None);
                Self::pass(encoder, &p.smaa_weights, &targets.weights, &g, false);
                let g = self.group(
                    device,
                    &targets,
                    u_after,
                    &targets.ldr[0],
                    Some(&targets.weights),
                    None,
                    None,
                );
                if fused {
                    Self::pass(encoder, &p.smaa_blend_out, target, &g, false);
                } else {
                    Self::pass(encoder, &p.smaa_blend, &targets.ldr[1], &g, false);
                }
                ldr = 1;
            }
            AntiAliasing::None | AntiAliasing::Taa => {}
        }
        if !fused {
            let g = self.group(
                device,
                &targets,
                u_after,
                &targets.ldr[ldr],
                None,
                None,
                None,
            );
            Self::pass(encoder, &p.final_pass, target, &g, false);
        }
        mark(encoder, "post : composition, AA et sortie");

        self.history_cur = history_cur;
        self.exposure_cur = exposure_cur;
        self.camera_cur = camera_cur;
        self.late = [None, None];
        self.prev_view_proj = Some(frame.proj * frame.view);
        self.frame_index = self.frame_index.wrapping_add(1);
        self.last_settings = settings.clone();
        self.targets = Some(targets);
    }
}

/// Phase 210 : taps du flou de l'objectif, par couche.
fn lens_taps(quality: Quality) -> f32 {
    match quality {
        Quality::Low => 22.0,
        Quality::Medium => 32.0,
        Quality::High => 48.0,
        Quality::Ultra => 80.0,
    }
}

/// Phase 105 : NDC de l'image courante → NDC de l'image précédente, calculé en 64 bits.
///
/// Passer par la position monde en 32 bits (vue inverse, puis vue précédente) perdait
/// quelques centièmes de pixel, différents d'une ligne à l'autre. L'historique du TAA, relu
/// à chaque image, les accumulait : les arêtes verticales avaient des dents de scie même
/// caméra immobile. Vue inchangée : exactement l'identité.
fn reprojection(previous: Mat4, current: Mat4) -> Mat4 {
    if previous == current {
        return Mat4::IDENTITY;
    }
    let m = (previous.as_dmat4() * current.as_dmat4().inverse()).as_mat4();
    if m.is_finite() { m } else { Mat4::IDENTITY }
}

/// Gigue sous-pixel de la TAA (suite de Halton 2, 3 sur `phases` images), en pixels
/// (−0.5..0.5). La TAAU en demande plus (phase 96) : à échelle `s`, chaque pixel de sortie
/// doit recevoir un échantillon proche ≈ 8 / s² images.
#[must_use]
pub(crate) fn taa_jitter(frame: u32, phases: u32) -> [f32; 2] {
    fn halton(mut i: u32, base: u32) -> f32 {
        let mut f = 1.0;
        let mut r = 0.0;
        while i > 0 {
            f /= base as f32;
            r += f * (i % base) as f32;
            i /= base;
        }
        r
    }
    let i = frame % phases.max(1) + 1;
    [halton(i, 2) - 0.5, halton(i, 3) - 0.5]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Camera3d;

    #[test]
    fn reprojection_is_exact_for_a_still_camera() {
        let view_proj = |x: f32| {
            Camera3d {
                far: 2000.0,
                ..Camera3d::look_at(Vec3::new(x, 1.7, 0.0), Vec3::ZERO)
            }
            .view_projection(16.0 / 9.0)
        };
        let now = view_proj(-514.0);
        assert_eq!(reprojection(now, now), Mat4::IDENTITY);
        // Caméra qui avance : même résultat qu'en passant par le point du monde.
        let before = view_proj(-514.5);
        let world = Vec3::new(-400.0, 12.0, 30.0);
        let ndc = now.project_point3(world);
        let got = reprojection(before, now).project_point3(ndc);
        assert!(
            got.truncate()
                .distance(before.project_point3(world).truncate())
                < 1e-4
        );
    }

    #[test]
    fn uniform_matches_wgsl_size() {
        // 6 matrices + 31 vecteurs, comme `struct Post` dans common.wgsl.
        assert_eq!(std::mem::size_of::<PostUniform>(), 6 * 64 + 31 * 16);
    }

    #[test]
    fn jitter_stays_inside_pixel() {
        for f in 0..16 {
            let [x, y] = taa_jitter(f, 8);
            assert!((-0.5..0.5).contains(&x) && (-0.5..0.5).contains(&y));
        }
        assert_ne!(taa_jitter(0, 8), taa_jitter(1, 8));
        // TAAU : plus de positions distinctes avant de boucler.
        let distinct: std::collections::HashSet<_> = (0..32)
            .map(|f| {
                let [x, y] = taa_jitter(f, 32);
                ((x * 1e4) as i32, (y * 1e4) as i32)
            })
            .collect();
        assert_eq!(distinct.len(), 32);
    }
}
