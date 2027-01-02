//! Phase 106 — Voûte : le ciel et ses nuages, moins cher et sans changer l'image.
//!
//! La lumière de l'air est rangée dans une petite table, refaite quand le soleil bouge. Les
//! nuages sont calculés dans une image plus petite que l'écran (la couche), dont une part
//! seulement est refaite à chaque image ; le reste est repris de l'image précédente, là où le
//! nuage se trouvait. Les nuages devant le décor sont calculés pour un pixel sur quatre, puis
//! ramenés à l'écran en suivant la profondeur.
//!
//! La lumière d'un éclair n'est jamais reprise : elle est ajoutée à la couche au moment de la
//! montrer.
//!
//! Le ciel reflété par l'eau suit le même chemin : une seconde couche, vue par l'image de la
//! caméra dans l'eau.
//!
//! La lumière des nuages est corrigée par quelques vrais rayons à chaque image (phase 159,
//! `bounce.rs`).
//!
//! Une image isolée (capture) n'a pas de précédente : elle garde le calcul complet.

mod bounce;
mod dome;

use self::bounce::{BouncePipelines, Bounces};
use self::dome::Dome;
use crate::three::pipelines::{Job, RenderPipeline};
use glam::{DVec2, DVec3, Mat4, Vec2, Vec3};

use crate::three::clouds::{CloudScene, living_source};
use crate::three::nature::{NatureTargets, Sky, exact_inverse, heavens_source};
use crate::three::pipelines;
use crate::three::post::SkyVault;
use crate::{Camera3d, GpuContext};

/// Table de l'air : angle avec le soleil, hauteur du regard.
const AIR_SIZE: (u32, u32) = (96, 128);
/// Petite image de l'écran qui dit où l'on voit de l'eau (`fs_flooded`).
const FLOOD_SIZE: (u32, u32) = (32, 18);
const COLOR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// Distance d'un nuage, et lumière des éclairs.
const FAR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// Longueur d'un rayon devant le décor. Sur 32 bits : l'arrondi se verrait aux bords.
const REACH: wgpu::TextureFormat = wgpu::TextureFormat::R32Float;
/// Part du nouveau calcul dans un pixel refait : le reste lisse le grain des rayons.
const FRESH: f32 = 0.35;
/// Chemin de la caméra (m) en une image au-delà duquel c'est un autre point de vue.
const JUMP: f64 = 150.0;
/// Champ de la couche des reflets, par rapport à celui de la caméra : les vagues penchent les
/// reflets au-delà de ce que montrerait un miroir. Plus loin encore, l'eau calcule le ciel.
const MIRROR_FIELD: f32 = 1.4;
/// Sur une mer que le vent agite, chaque pixel montre un autre point du ciel que son voisin : la
/// couche peut être six fois moins fine sur chaque côté. Les pentes y sont plus fortes, son champ
/// est donc plus large, et l'eau n'en cherche pas plus loin.
const ROUGH_FIELD: f32 = 2.0;
const ROUGH_DIVISOR: u32 = 6;
/// Le reflet d'une mer agitée est refait une image sur ce nombre : il se lit par direction, et
/// seul le vent déplace les nuages entre deux.
const ROUGH_EVERY: u32 = 16;
/// Rotation (radians) et chemin (m) de la caméra qui le font refaire plus tôt.
const ROUGH_TURN: f32 = 0.06;
const ROUGH_PATH: f64 = 20.0;

/// Eau de l'image qui reflète le ciel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mirror {
    /// Aucune, ou hors de l'image.
    None,
    /// Seulement des liquides versés, bombés : ils reflètent le ciel de tous les côtés.
    Around,
    /// Au moins une peut être lisse.
    Still,
    /// Seulement des mers que le vent agite.
    Rough,
}

impl Mirror {
    fn field(self) -> f32 {
        if self == Self::Rough {
            ROUGH_FIELD
        } else {
            MIRROR_FIELD
        }
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct VaultUniform {
    before_view_proj: [[f32; 4]; 4],
    before_eye: [f32; 4],
    travel: [f32; 4],
    sizes: [f32; 4],
    block: [f32; 4],
    view_proj: [[f32; 4]; 4],
    inv_view_proj: [[f32; 4]; 4],
    eye: [f32; 4],
    anchor: [f32; 4],
    water: [f32; 4],
}

/// Ce que l'image montre du ciel, vu par la Voûte.
pub(crate) struct VaultInput<'a> {
    pub sky: &'a Sky,
    /// Ciel vivant ; `None` : ciel simple.
    pub clouds: Option<&'a CloudScene>,
    pub camera: &'a Camera3d,
    /// Origine de l'image (phase 113).
    pub origin: DVec3,
    /// Taille de l'image, en pixels.
    pub size: (u32, u32),
    pub settings: SkyVault,
    /// Point de vue : écran partagé ou œil d'un casque.
    pub view: usize,
    /// De l'eau est à l'écran : le ciel qu'elle reflète est préparé aussi.
    pub mirror: Mirror,
    /// Hauteur de l'eau la plus haute, vagues comprises ; `None` si elle n'a pas de niveau.
    pub level: Option<f32>,
    /// Profondeur du décor déjà dessinée, et ses échantillons par pixel : le ciel qu'elle cache
    /// n'est pas calculé. `None` : tout le ciel l'est.
    pub depth: Option<(&'a wgpu::TextureView, u32)>,
}

/// Ce que les liquides lisent de la Voûte : uniforme de la couche des reflets, table de l'air,
/// couche, et comment les lire.
pub(crate) struct SkyMirror<'a> {
    pub uniform: &'a wgpu::Buffer,
    /// Les deux parts de la table, en couches d'une même image.
    pub air: &'a wgpu::TextureView,
    pub layer: &'a wgpu::TextureView,
    pub sampler: &'a wgpu::Sampler,
}

/// Groupes communs du ciel et des nuages.
#[derive(Clone, Copy)]
pub(crate) struct SkyGroups<'a> {
    pub nature: &'a wgpu::BindGroup,
    pub clouds: &'a wgpu::BindGroup,
}

impl SkyGroups<'_> {
    fn draw(
        self,
        mut pass: wgpu::RenderPass<'_>,
        pipeline: &RenderPipeline,
        own: &wgpu::BindGroup,
    ) {
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, self.nature, &[]);
        pass.set_bind_group(1, self.clouds, &[]);
        pass.set_bind_group(2, own, &[]);
        pass.draw(0..3, 0..1);
    }
}

/// Ce qui permet de retrouver un nuage de l'image précédente.
#[derive(Debug, Clone, Copy)]
struct Before {
    view_proj: Mat4,
    /// Caméra, depuis l'origine de cette image-là et depuis le centre du monde.
    eye: Vec3,
    world_eye: DVec3,
    forward: Vec3,
    fov: f32,
    to_sun: Vec3,
    /// Chemin de l'air, et temps du ciel simple (s).
    drift: DVec2,
    time: f32,
}

impl Before {
    fn new(input: &VaultInput<'_>, mirror: bool) -> Self {
        let camera = input.camera;
        let aspect = input.size.0 as f32 / input.size.1.max(1) as f32;
        let mut view_proj = camera.view_projection(aspect);
        let mut eye = camera.position;
        if mirror {
            // Œil des reflets : celui de `environment` dans `liquid.wgsl`.
            if input.clouds.is_some() {
                eye.y = 0.0;
            }
            let wider = Vec3::new(1.0 / input.mirror.field(), 1.0 / input.mirror.field(), 1.0);
            view_proj = Mat4::from_scale(wider)
                * view_proj
                * Mat4::from_translation(camera.position)
                * Mat4::from_scale(Vec3::new(1.0, -1.0, 1.0))
                * Mat4::from_translation(-eye);
        }
        Self {
            view_proj,
            eye,
            world_eye: input.origin + eye.as_dvec3(),
            forward: (camera.target - camera.position).normalize_or(Vec3::NEG_Z),
            fov: camera.fov_y,
            to_sun: input.sky.to_sun(),
            // La dérive de la scène est comptée depuis l'origine de l'image.
            drift: input.clouds.map_or(DVec2::ZERO, |c| {
                c.drift[0].as_dvec2() + DVec2::new(input.origin.x, input.origin.z)
            }),
            time: input.sky.time,
        }
    }

    /// [`Self::path`], ou `None` si les deux images ne se suivent pas.
    fn travel(&self, now: &Self, sky: &Sky, living: bool) -> Option<Vec3> {
        let eye = now.world_eye - self.world_eye;
        let turned = self.forward.dot(now.forward) < (0.35 * now.fov).cos();
        let sun = self.to_sun.dot(now.to_sun) < 0.999_9;
        let zoomed = (self.fov / now.fov - 1.0).abs() > 0.1;
        if !eye.is_finite() || eye.length() > JUMP || turned || sun || zoomed {
            return None;
        }
        Some(self.path(now, sky, living))
    }

    /// Le reflet d'une mer agitée fait pour cette image-là vaut encore pour `now`.
    fn still_mirrors(&self, now: &Self) -> bool {
        (now.world_eye - self.world_eye).length() < ROUGH_PATH
            && self.forward.dot(now.forward) > ROUGH_TURN.cos()
            && self.to_sun.dot(now.to_sun) > 0.999_9
            && self.fov == now.fov
    }

    /// Chemin de la caméra vers `now`, vu d'un nuage que le vent pousse.
    fn path(&self, now: &Self, sky: &Sky, living: bool) -> Vec3 {
        let eye = now.world_eye - self.world_eye;
        let air = if living {
            // La dérive se replie parfois : ce pas-là est ignoré, il ne vaut que quelques
            // centimètres.
            let step = (self.drift - now.drift).as_vec2();
            if step.length() < 20.0 {
                step
            } else {
                Vec2::ZERO
            }
        } else {
            // Vitesse des nuages dans `common.wgsl`.
            sky.wind * 3.0 * (now.time - self.time).clamp(0.0, 1.0)
        };
        eye.as_vec3() + Vec3::new(air.x, 0.0, air.y)
    }
}

/// Rayons de deux couches dans la même image, celle du reflet sous l'autre : une carte graphique
/// attend le plus long rayon d'une passe, qu'il y en ait mille ou trente mille. Une seule passe
/// n'attend qu'une fois.
struct Joint {
    size: (u32, u32),
    textures: [wgpu::Texture; 2],
    views: [wgpu::TextureView; 2],
}

/// Ce qu'une couche fait à cette image.
#[derive(Clone, Copy)]
struct Step {
    mirror: bool,
    /// Elle reprend l'image précédente.
    follows: bool,
}

/// Images d'un point de vue, ou de son reflet.
struct View {
    uniform: wgpu::Buffer,
    layer_size: (u32, u32),
    ray_size: (u32, u32),
    /// Côté d'un bloc de la couche dont un seul pixel est refait par image.
    block: u32,
    living: bool,
    layers: [wgpu::TextureView; 2],
    rays: [wgpu::TextureView; 2],
    /// Ce que disent les rayons voisins de chaque rayon (`Around` dans `vault.wgsl`).
    around: [wgpu::TextureView; 3],
    /// Par couche écrite : groupe des rayons, de leurs voisins, de la reprise et de l'écran.
    groups: [[wgpu::BindGroup; 4]; 2],
    /// Rayons dont le ciel se voit, ou eau qui se voit pour un reflet (`hidden.wgsl`).
    open: wgpu::TextureView,
    /// Groupe de la mesure des rebonds, qui ne lit pas son résultat.
    plain: wgpu::BindGroup,
    /// Les groupes lisent la mesure des rebonds.
    bounced: bool,
    current: usize,
    /// Images faites depuis la création.
    count: u32,
    /// Images montrées depuis la dernière faite.
    age: u32,
    before: Option<Before>,
    /// Couche et lumière des éclairs, créée au premier éclair.
    lit: Option<Lit>,
    /// L'image en cours montre `lit`.
    flashing: bool,
    /// Ciel entier que reflète une mer agitée.
    mirrored: Option<wgpu::TextureView>,
}

/// Couche montrée pendant un éclair.
struct Lit {
    layer: wgpu::TextureView,
    group: wgpu::BindGroup,
}

impl View {
    /// Couche à montrer, et son groupe.
    fn shown(&self) -> (&wgpu::TextureView, &wgpu::BindGroup) {
        match &self.lit {
            Some(lit) if self.flashing => (&lit.layer, &lit.group),
            _ => (&self.layers[self.current], &self.groups[self.current][3]),
        }
    }
}

/// Recherche du ciel que le décor cache, pour un nombre d'échantillons par pixel.
struct Hidden {
    samples: u32,
    layout: wgpu::BindGroupLayout,
    pipeline: RenderPipeline,
    flooded: RenderPipeline,
}

/// Nuages devant le décor, à demi-taille.
struct Half {
    size: (u32, u32),
    color: wgpu::TextureView,
    reach: wgpu::TextureView,
}

struct Pipelines {
    air: RenderPipeline,
    rays: RenderPipeline,
    whole: RenderPipeline,
    around: RenderPipeline,
    blend: RenderPipeline,
    lit: RenderPipeline,
    mirrored: RenderPipeline,
    dome: RenderPipeline,
    shader: wgpu::ShaderModule,
    /// Ciel à l'écran, par nombre d'échantillons.
    sky: Vec<(u32, RenderPipeline)>,
}

struct OverPipelines {
    half: RenderPipeline,
    over: RenderPipeline,
    layout: wgpu::BindGroupLayout,
}

/// Ciel et nuages en images continues.
pub(crate) struct Vault {
    layout: wgpu::BindGroupLayout,
    pipeline_layout: wgpu::PipelineLayout,
    /// Uniforme nul : table de l'air, et liquides sans couche de reflets.
    uniform: wgpu::Buffer,
    sampler: wgpu::Sampler,
    dummy: wgpu::TextureView,
    air: [wgpu::TextureView; 2],
    air_whole: wgpu::TextureView,
    air_group: wgpu::BindGroup,
    /// Soleil et sorte de ciel de la table.
    air_key: Option<(Vec3, bool)>,
    /// Ciel simple, ciel vivant.
    pipelines: [Option<Pipelines>; 2],
    over: Option<OverPipelines>,
    hidden: Vec<Hidden>,
    views: Vec<Option<View>>,
    /// Ciel reflété, par point de vue ; `None` sans eau à l'écran.
    mirrors: Vec<Option<View>>,
    /// Nuages que reflètent les liquides versés, par point de vue.
    domes: Vec<Option<Dome>>,
    /// Rayons d'un point de vue et de son reflet, tirés ensemble.
    joint: Option<Joint>,
    half: Option<Half>,
    /// Ciel seul, pour les mesures.
    alone: Option<RenderPipeline>,
    bounce_pipelines: Option<BouncePipelines>,
    /// Rebonds dans les nuages, par point de vue.
    bounces: Vec<Option<Bounces>>,
    /// Point de vue et sorte de ciel de l'image en cours.
    active: Option<(usize, bool)>,
    /// Les liquides de l'image en cours lisent `domes`.
    around: bool,
}

fn extent((width, height): (u32, u32)) -> wgpu::Extent3d {
    wgpu::Extent3d {
        width: width.max(1),
        height: height.max(1),
        depth_or_array_layers: 1,
    }
}

/// Un éclair brille dans les nuages de cette image.
fn flashes(input: &VaultInput<'_>) -> bool {
    input
        .clouds
        .is_some_and(|c| c.flashes.iter().any(|f| f.power > 0.0))
}

fn target(
    device: &wgpu::Device,
    label: &str,
    size: (u32, u32),
    format: wgpu::TextureFormat,
) -> wgpu::TextureView {
    layers(device, label, (size, 1), format).create_view(&wgpu::TextureViewDescriptor::default())
}

/// Image de `count` couches où l'on dessine et que l'on relit.
fn layers(
    device: &wgpu::Device,
    label: &str,
    (size, count): ((u32, u32), u32),
    format: wgpu::TextureFormat,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            depth_or_array_layers: count,
            ..extent(size)
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

fn texture_entry(binding: u32, filterable: bool) -> wgpu::BindGroupLayoutEntry {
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

fn source(living: bool, more: &str) -> String {
    let vault = include_str!("vault.wgsl")
        .replace("= LIVING;", &format!("= {living};"))
        .replace("AIR_WIDTH", &AIR_SIZE.0.to_string())
        .replace("AIR_HEIGHT", &AIR_SIZE.1.to_string());
    [
        include_str!("../nature/common.wgsl"),
        &heavens_source(),
        &living_source(1),
        include_str!("air.wgsl"),
        &vault,
        more,
    ]
    .join("\n")
}

fn module(device: &wgpu::Device, label: &str, source: String) -> wgpu::ShaderModule {
    device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(label),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    })
}

/// Pipeline plein écran vers des images de la Voûte.
fn full_screen(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    (shader, entry): (&wgpu::ShaderModule, &str),
    formats: &[wgpu::TextureFormat],
) -> RenderPipeline {
    let targets: Vec<_> = formats.iter().map(|f| Some((*f).into())).collect();
    pipelines::render(
        device,
        &wgpu::RenderPipelineDescriptor {
            label: Some(entry),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some("vs_vault"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: shader,
                entry_point: Some(entry),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &targets,
            }),
            multiview_mask: None,
            cache: None,
        },
    )
}

fn pass<'e, const N: usize>(
    encoder: &'e mut wgpu::CommandEncoder,
    label: &str,
    targets: [&wgpu::TextureView; N],
) -> wgpu::RenderPass<'e> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(label),
        color_attachments: &targets.map(|view| {
            Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })
        }),
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    })
}

/// Pixel refait dans un bloc de côté `block` à l'image `count` : des pixels éloignés à la suite.
fn turn(count: u32, block: u32) -> (u32, u32) {
    let (mut x, mut y, mut n) = (0, 0, count);
    let mut side = block;
    while side > 1 {
        side /= 2;
        let (a, b) = [(0, 0), (1, 1), (1, 0), (0, 1)][(n % 4) as usize];
        x += a * side;
        y += b * side;
        n /= 4;
    }
    (x, y)
}

fn uniform_buffer(device: &wgpu::Device) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("se_render.vault_uniform"),
        size: std::mem::size_of::<VaultUniform>() as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

impl Vault {
    pub(crate) fn new(
        gpu: &GpuContext,
        nature: &wgpu::BindGroupLayout,
        clouds: &wgpu::BindGroupLayout,
    ) -> Self {
        let device = &gpu.device;
        let mut entries = vec![wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        }];
        entries.extend((1..=5).map(|i| texture_entry(i, true)));
        entries.push(wgpu::BindGroupLayoutEntry {
            binding: 6,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        });
        entries.push(texture_entry(7, true));
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render.vault_layout"),
            entries: &entries,
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("se_render.vault"),
            bind_group_layouts: &[Some(nature), Some(clouds), Some(&layout)],
            immediate_size: 0,
        });
        let uniform = uniform_buffer(device);
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("se_render.vault"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..wgpu::SamplerDescriptor::default()
        });
        let dummy = target(device, "se_render.vault_empty", (1, 1), COLOR);
        let table = layers(device, "se_render.vault_air", (AIR_SIZE, 2), COLOR);
        let air = [0, 1].map(|part| {
            table.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2),
                base_array_layer: part,
                array_layer_count: Some(1),
                ..Default::default()
            })
        });
        let air_whole = table.create_view(&wgpu::TextureViewDescriptor::default());
        let air_group = bind(device, &layout, (&uniform, &sampler), [&dummy; 5], &dummy);
        Self {
            layout,
            pipeline_layout,
            uniform,
            sampler,
            dummy,
            air,
            air_whole,
            air_group,
            air_key: None,
            pipelines: [None, None],
            over: None,
            hidden: Vec::new(),
            views: Vec::new(),
            mirrors: Vec::new(),
            domes: Vec::new(),
            joint: None,
            half: None,
            alone: None,
            bounce_pipelines: None,
            bounces: Vec::new(),
            active: None,
            around: false,
        }
    }

    /// Crée au besoin les pipelines d'une sorte de ciel, pour `samples` échantillons à l'écran.
    pub(crate) fn wake(&mut self, device: &wgpu::Device, living: bool, samples: u32) {
        self.wake_hidden(device, samples);
        let layout = &self.pipeline_layout;
        let set = self.pipelines[usize::from(living)].get_or_insert_with(|| {
            let shader = module(device, "se_render.vault", source(living, ""));
            let make =
                |entry, formats: &[_]| full_screen(device, layout, (&shader, entry), formats);
            let ((air, rays), ((whole, around), (blend, (lit, (mirrored, dome))))) =
                pipelines::both(
                    || {
                        pipelines::both(
                            || make("fs_air", &[COLOR, COLOR]),
                            || make("fs_rays", &[COLOR, FAR]),
                        )
                    },
                    || {
                        pipelines::both(
                            || {
                                pipelines::both(
                                    || make("fs_whole", &[COLOR]),
                                    || make("fs_around", &[COLOR, COLOR, COLOR]),
                                )
                            },
                            || {
                                pipelines::both(
                                    || make("fs_blend", &[COLOR]),
                                    || {
                                        pipelines::both(
                                            || make("fs_lit", &[COLOR]),
                                            || {
                                                pipelines::both(
                                                    || make("fs_mirrored", &[COLOR]),
                                                    || make("fs_dome", &[COLOR]),
                                                )
                                            },
                                        )
                                    },
                                )
                            },
                        )
                    },
                );
            Pipelines {
                air,
                rays,
                whole,
                around,
                blend,
                lit,
                mirrored,
                dome,
                shader,
                sky: Vec::new(),
            }
        });
        if !set.sky.iter().any(|(n, _)| *n == samples) {
            let pipeline = NatureTargets::sky_pipeline(
                device,
                ("se_render.vault_sky", layout),
                (&set.shader, "vs_far", "fs_sky"),
                samples,
            );
            set.sky.push((samples, pipeline));
        }
    }

    /// Crée au besoin la recherche du ciel caché, pour `samples` échantillons à l'écran.
    fn wake_hidden(&mut self, device: &wgpu::Device, samples: u32) {
        if self.hidden.iter().any(|h| h.samples == samples) {
            return;
        }
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render.vault_hidden_layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: samples > 1,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let (kind, count) = if samples > 1 {
            ("texture_depth_multisampled_2d", samples)
        } else {
            ("texture_depth_2d", 1)
        };
        let source = include_str!("hidden.wgsl")
            .replace(": DEPTH;", &format!(": {kind};"))
            .replace("< SAMPLES;", &format!("< {count};"))
            .replace("FLOOD_WIDTH", &FLOOD_SIZE.0.to_string())
            .replace("FLOOD_HEIGHT", &FLOOD_SIZE.1.to_string());
        let shader = module(device, "se_render.vault_hidden", source);
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("se_render.vault_hidden"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let [pipeline, flooded] = ["fs_hidden", "fs_flooded"].map(|entry| {
            let formats = [wgpu::TextureFormat::R8Unorm];
            full_screen(device, &pipeline_layout, (&shader, entry), &formats)
        });
        self.hidden.push(Hidden {
            samples,
            layout,
            pipeline,
            flooded,
        });
    }

    /// Cherche les rayons dont le ciel se voit derrière le décor déjà dessiné dans `depth`, et, avec
    /// `mirrored`, où se voit l'eau.
    fn find_open(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        (depth, samples): (&wgpu::TextureView, u32),
        (view, mirrored): (usize, bool),
    ) {
        let (Some(hidden), Some(Some(own))) = (
            self.hidden.iter().find(|h| h.samples == samples),
            self.views.get(view),
        ) else {
            return;
        };
        let mirror = (self.mirrors.get(view)).and_then(|m| m.as_ref().filter(|_| mirrored));
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render.vault_hidden"),
            layout: &hidden.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(depth),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: own.uniform.as_entire_binding(),
                },
            ],
        });
        let flooded = mirror.map(|m| (&m.open, &hidden.flooded));
        for (open, pipeline) in [Some((&own.open, &hidden.pipeline)), flooded]
            .into_iter()
            .flatten()
        {
            let mut pass = pass(encoder, "se_render.vault_hidden", [open]);
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.draw(0..3, 0..1);
        }
    }

    /// Ajoute à `jobs` les pipelines que le ciel demande dès sa deuxième image.
    pub(crate) fn plan_next(&self, jobs: &mut Vec<Job>) {
        for set in self.pipelines.iter().flatten() {
            for pipeline in [&set.rays, &set.around, &set.blend, &set.dome] {
                let pipeline = pipeline.clone();
                jobs.push(Box::new(move || {
                    let _: &wgpu::RenderPipeline = &pipeline;
                }));
            }
        }
    }

    /// Prépare au besoin les pipelines des rebonds dans les nuages : tout de suite avec `now`, sinon
    /// en rendant ce qu'il faut compiler à côté du jeu.
    pub(crate) fn wake_bounce(
        &mut self,
        device: &wgpu::Device,
        [nature, clouds]: [&wgpu::BindGroupLayout; 2],
        now: bool,
    ) -> Vec<Job> {
        let asked = self.bounce_pipelines.is_some();
        let pipelines = self
            .bounce_pipelines
            .get_or_insert_with(|| BouncePipelines::new(device, [nature, clouds, &self.layout]));
        if now {
            pipelines.finish();
        }
        // Demandés une seule fois : ils attendent peut-être encore leur tour.
        if asked { Vec::new() } else { pipelines.jobs() }
    }

    /// Crée au besoin les pipelines des nuages devant le décor (ciel vivant).
    pub(crate) fn wake_over(
        &mut self,
        device: &wgpu::Device,
        [nature, clouds]: [&wgpu::BindGroupLayout; 2],
    ) {
        if self.over.is_some() {
            return;
        }
        let depth = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render.vault_over_layout"),
            entries: &[
                texture_entry(0, false),
                texture_entry(1, true),
                texture_entry(2, false),
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("se_render.vault_over"),
            bind_group_layouts: &[Some(nature), Some(clouds), Some(&self.layout), Some(&depth)],
            immediate_size: 0,
        });
        let shader = module(
            device,
            "se_render.vault_over",
            source(true, include_str!("over.wgsl")),
        );
        let (half, over) = pipelines::both(
            || full_screen(device, &layout, (&shader, "fs_half"), &[COLOR, REACH]),
            || {
                NatureTargets::veil_pipeline(
                    device,
                    ("se_render.vault_over", &layout),
                    (&shader, "vs_vault", "fs_over"),
                )
            },
        );
        self.over = Some(OverPipelines {
            half,
            over,
            layout: depth,
        });
    }

    /// Image sans Voûte : rien à reprendre à la suivante.
    pub(crate) fn rest(&mut self) {
        self.active = None;
        self.views.clear();
        self.mirrors.clear();
        self.domes.clear();
        self.joint = None;
        self.bounces.clear();
        self.half = None;
    }

    /// Garde les images de `count` points de vue au plus.
    pub(crate) fn keep_views(&mut self, count: usize) {
        self.views.truncate(count);
        self.mirrors.truncate(count);
        self.domes.truncate(count);
        self.bounces.truncate(count);
    }

    /// `true` si l'image en cours montre la Voûte.
    pub(crate) fn active(&self) -> bool {
        self.active.is_some()
    }

    /// Crée au besoin les images du point de vue `input.view`, ou de son reflet.
    fn view(&mut self, device: &wgpu::Device, input: &VaultInput<'_>, mirror: bool) {
        let rough = mirror && input.mirror == Mirror::Rough;
        let coarser = if rough { ROUGH_DIVISOR } else { 1 };
        let divisor = input.settings.resolution.clamp(1, 4) * coarser;
        let part = |n: u32, by: u32| n.max(1).div_ceil(by);
        // Un champ plus large demande plus de pixels pour la même finesse.
        let field = if mirror { input.mirror.field() } else { 1.0 };
        let wide = |n: u32| part((n as f32 * field) as u32, divisor);
        let layer_size = (wide(input.size.0), wide(input.size.1));
        let block = match input.settings.refresh {
            0 | 1 => 1,
            2..=4 => 2,
            _ => 4,
        };
        let living = input.clouds.is_some();
        let views = if mirror {
            &mut self.mirrors
        } else {
            &mut self.views
        };
        if views.len() <= input.view {
            views.resize_with(input.view + 1, || None);
        }
        let ratio = self
            .bounces
            .get(input.view)
            .and_then(|b| b.as_ref())
            .map(|b| &b.ratio);
        let slot = &mut views[input.view];
        if slot.as_ref().is_some_and(|v| {
            (
                v.layer_size,
                v.block,
                v.living,
                v.bounced,
                v.mirrored.is_some(),
            ) == (layer_size, block, living, ratio.is_some(), rough)
        }) {
            return;
        }
        let ray_size = (part(layer_size.0, block), part(layer_size.1, block));
        let layers = [(); 2].map(|()| target(device, "se_render.vault_layer", layer_size, COLOR));
        let rays = [
            target(device, "se_render.vault_rays", ray_size, COLOR),
            target(device, "se_render.vault_far", ray_size, FAR),
        ];
        let around = [(); 3].map(|()| target(device, "se_render.vault_around", ray_size, COLOR));
        let open = target(
            device,
            "se_render.vault_open",
            if mirror { FLOOD_SIZE } else { ray_size },
            wgpu::TextureFormat::R8Unorm,
        );
        let uniform = uniform_buffer(device);
        let own = (&uniform, &self.sampler);
        let [r, m] = &self.air;
        let groups = [0, 1].map(|k: usize| {
            let (new, old) = (&layers[k], &layers[1 - k]);
            [
                [r, m, &open, &self.dummy, old],
                [r, m, &rays[0], &rays[1], old],
                [&around[0], &around[1], &rays[0], &around[2], old],
                [r, m, &rays[0], &rays[1], new],
            ]
            .map(|textures| {
                bind(
                    device,
                    &self.layout,
                    own,
                    textures,
                    ratio.unwrap_or(&self.dummy),
                )
            })
        });
        let plain = bind(device, &self.layout, own, [&self.dummy; 5], &self.dummy);
        *slot = Some(View {
            uniform,
            layer_size,
            ray_size,
            block,
            living,
            layers,
            rays,
            around,
            groups,
            open,
            plain,
            bounced: ratio.is_some(),
            current: 0,
            count: 0,
            age: 0,
            before: None,
            lit: None,
            flashing: false,
            mirrored: rough.then(|| target(device, "se_render.vault_mirrored", layer_size, COLOR)),
        });
    }

    /// Calcule l'air et les nuages de l'image. Les uniformes du ciel et des nuages sont prêts.
    pub(crate) fn prepare(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        shared: SkyGroups<'_>,
        input: &VaultInput<'_>,
    ) {
        let living = input.clouds.is_some();
        self.active = Some((input.view, living));
        let key = Some((input.sky.to_sun(), living));
        if self.air_key != key
            && let Some(pipelines) = &self.pipelines[usize::from(living)]
        {
            self.air_key = key;
            let [r, m] = &self.air;
            let table = pass(encoder, "se_render.vault_air", [r, m]);
            shared.draw(table, &pipelines.air, &self.air_group);
        }
        self.wake_bounces(&gpu.device, input);
        let shown = self.start(gpu, input, false, 0);
        self.measure_bounces(gpu, encoder, shared, input);
        let mirrored = if matches!(input.mirror, Mirror::None | Mirror::Around) {
            if let Some(mirror) = self.mirrors.get_mut(input.view) {
                *mirror = None;
            }
            None
        } else if self.mirror_lasts(&gpu.device, input) {
            None
        } else {
            let below = shown.filter(|s| s.follows).and_then(|_| {
                let view = self.views.get(input.view)?.as_ref()?;
                Some(view.ray_size.1)
            });
            self.start(gpu, input, true, below.unwrap_or(0))
        };
        if let (Some(depth), true) = (input.depth, shown.is_some()) {
            self.find_open(
                &gpu.device,
                encoder,
                depth,
                (input.view, mirrored.is_some()),
            );
        }
        let together = shown.is_some_and(|s| s.follows) && mirrored.is_some_and(|s| s.follows);
        if together {
            self.trace_together(&gpu.device, encoder, shared, input);
        }
        for step in [shown, mirrored].into_iter().flatten() {
            self.finish(encoder, shared, input, step, together);
        }
        self.around = input.mirror == Mirror::Around;
        if self.around {
            self.dome(gpu, encoder, shared, input);
        }
    }

    /// Refait une bande des nuages que reflètent les liquides versés.
    fn dome(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        shared: SkyGroups<'_>,
        input: &VaultInput<'_>,
    ) {
        if self.domes.len() <= input.view {
            self.domes.resize_with(input.view + 1, || None);
        }
        if self.domes[input.view].is_none() {
            self.domes[input.view] = Some(Dome::new(self, &gpu.device));
        }
        if let (Some(pipelines), Some(dome)) = (
            &self.pipelines[usize::from(input.clouds.is_some())],
            &mut self.domes[input.view],
        ) {
            dome.follow(gpu, encoder, (&pipelines.dome, shared), input);
        }
    }

    /// Vrai si le reflet déjà fait sert encore à cette image.
    fn mirror_lasts(&mut self, device: &wgpu::Device, input: &VaultInput<'_>) -> bool {
        if input.mirror != Mirror::Rough {
            return false;
        }
        self.view(device, input, true);
        let flashing = flashes(input);
        let Some(Some(view)) = self.mirrors.get_mut(input.view) else {
            return false;
        };
        let now = Before::new(input, true);
        let lasts = view.block > 1
            && !flashing
            && !view.flashing
            && view.age + 1 < ROUGH_EVERY
            && view.before.is_some_and(|b| b.still_mirrors(&now));
        view.age = if lasts { view.age + 1 } else { 0 };
        lasts
    }

    /// Tire en une passe les rayons du point de vue et de son reflet, puis les range chez eux.
    fn trace_together(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        shared: SkyGroups<'_>,
        input: &VaultInput<'_>,
    ) {
        let living = input.clouds.is_some();
        let (Some(pipelines), Some(Some(view)), Some(Some(mirror))) = (
            &self.pipelines[usize::from(living)],
            self.views.get(input.view),
            self.mirrors.get(input.view),
        ) else {
            return;
        };
        let ((w, h), (below_w, below_h)) = (view.ray_size, mirror.ray_size);
        let size = (w.max(below_w), h + below_h);
        let joint = match &mut self.joint {
            Some(joint) if joint.size == size => joint,
            slot => {
                let textures = [("rays", COLOR), ("far", FAR)].map(|(what, format)| {
                    device.create_texture(&wgpu::TextureDescriptor {
                        label: Some(&format!("se_render.vault_joint_{what}")),
                        size: extent(size),
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format,
                        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                            | wgpu::TextureUsages::COPY_SRC,
                        view_formats: &[],
                    })
                });
                let views =
                    [&textures[0], &textures[1]].map(|t| t.create_view(&Default::default()));
                slot.insert(Joint {
                    size,
                    textures,
                    views,
                })
            }
        };
        let parts = [(view, 0), (mirror, h)];
        {
            let [color, far] = &joint.views;
            let mut rays = pass(encoder, "se_render.vault_rays", [color, far]);
            rays.set_pipeline(&pipelines.rays);
            rays.set_bind_group(0, shared.nature, &[]);
            rays.set_bind_group(1, shared.clouds, &[]);
            for (view, top) in parts {
                let (w, h) = view.ray_size;
                rays.set_viewport(0.0, top as f32, w as f32, h as f32, 0.0, 1.0);
                rays.set_scissor_rect(0, top, w, h);
                rays.set_bind_group(2, &view.groups[view.current][0], &[]);
                rays.draw(0..3, 0..1);
            }
        }
        for (view, top) in parts {
            for (from, to) in joint.textures.iter().zip(&view.rays) {
                encoder.copy_texture_to_texture(
                    wgpu::TexelCopyTextureInfo {
                        origin: wgpu::Origin3d { x: 0, y: top, z: 0 },
                        ..from.as_image_copy()
                    },
                    to.texture().as_image_copy(),
                    extent(view.ray_size),
                );
            }
        }
    }

    /// Crée ou oublie la mesure des rebonds du point de vue, selon les réglages.
    fn wake_bounces(&mut self, device: &wgpu::Device, input: &VaultInput<'_>) {
        if self.bounces.len() <= input.view {
            self.bounces.resize_with(input.view + 1, || None);
        }
        let slot = &mut self.bounces[input.view];
        let wanted = input.clouds.is_some() && input.settings.bounces > 0;
        match &self.bounce_pipelines {
            Some(pipelines) if wanted && pipelines.ready() => {
                slot.get_or_insert_with(|| Bounces::new(device, pipelines))
                    .follow(Before::new(input, false), input.sky);
            }
            _ => *slot = None,
        }
    }

    /// Prépare la couche du point de vue, ou celle de son reflet dans l'eau. `below` : rangées
    /// d'une autre couche au-dessus de ses rayons.
    fn start(
        &mut self,
        gpu: &GpuContext,
        input: &VaultInput<'_>,
        mirror: bool,
        below: u32,
    ) -> Option<Step> {
        let living = input.clouds.is_some();
        self.view(&gpu.device, input, mirror);
        let views = if mirror {
            &mut self.mirrors
        } else {
            &mut self.views
        };
        self.pipelines[usize::from(living)].as_ref()?;
        let view = views.get_mut(input.view)?.as_mut()?;
        let bounces = self.bounces.get(input.view).and_then(|b| b.as_ref());
        let now = Before::new(input, mirror);
        // Un éclair dure quelques centièmes de seconde : repris d'une image à l'autre, il
        // laisserait une traînée. Sa lumière est donc ajoutée à part. Tout recalculer coûterait
        // jusqu'à seize fois plus, et l'image ralentirait à chaque éclair.
        let flashing = flashes(input);
        // Une couche refaite en entier à chaque image contient déjà l'éclair.
        view.flashing = flashing && view.block > 1;
        if view.flashing && view.lit.is_none() {
            let layer = target(&gpu.device, "se_render.vault_lit", view.layer_size, COLOR);
            let [r, m] = &self.air;
            let group = bind(
                &gpu.device,
                &self.layout,
                (&view.uniform, &self.sampler),
                [r, m, &view.rays[0], &view.rays[1], &layer],
                bounces.as_ref().map_or(&self.dummy, |b| &b.ratio),
            );
            view.lit = Some(Lit { layer, group });
        }
        let travel = view
            .before
            .filter(|_| view.block > 1)
            .and_then(|b| b.travel(&now, input.sky, living));
        let before = view.before.replace(now).unwrap_or(now);
        view.current = 1 - view.current;
        view.count = view.count.wrapping_add(1);
        let (x, y) = turn(view.count, view.block);
        let lake = input.mirror == Mirror::Still && input.level.is_some();
        // Le tour se décale à chaque tour des blocs : tous les pixels d'un bloc finissent refaits.
        let hides = if input.depth.is_some() && (!mirror || lake) {
            (1 + (view.count + view.count / (view.block * view.block)) % 8) as f32
        } else {
            0.0
        };
        let uniform = VaultUniform {
            before_view_proj: before.view_proj.to_cols_array_2d(),
            before_eye: before.eye.extend(hides).to_array(),
            travel: travel
                .unwrap_or_default()
                .extend(if travel.is_some() { below as f32 } else { 0.0 })
                .to_array(),
            sizes: [
                view.layer_size.0 as f32,
                view.layer_size.1 as f32,
                view.ray_size.0 as f32,
                view.ray_size.1 as f32,
            ],
            block: [x as f32, y as f32, view.block as f32, FRESH],
            view_proj: now.view_proj.to_cols_array_2d(),
            inv_view_proj: exact_inverse(now.view_proj).to_cols_array_2d(),
            eye: now
                .eye
                .extend(match (mirror, input.mirror) {
                    (false, _) => 0.0,
                    (true, Mirror::Rough) => 2.0,
                    (true, _) => 1.0,
                })
                .to_array(),
            // L'œil d'un reflet n'est pas celui de la caméra.
            anchor: bounces.as_ref().map_or([0.0; 4], |b| {
                (b.anchor + input.camera.position - now.eye)
                    .extend(1.0)
                    .to_array()
            }),
            water: [input.level.unwrap_or(0.0), input.mirror.field(), 0.0, 0.0],
        };
        gpu.queue
            .write_buffer(&view.uniform, 0, bytemuck::bytes_of(&uniform));
        Some(Step {
            mirror,
            follows: travel.is_some(),
        })
    }

    /// Fait avancer la mesure des rebonds, une fois par point de vue.
    fn measure_bounces(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        shared: SkyGroups<'_>,
        input: &VaultInput<'_>,
    ) {
        if let (Some(Some(view)), Some(Some(bounces)), Some(pipelines)) = (
            self.views.get(input.view),
            self.bounces.get_mut(input.view),
            &self.bounce_pipelines,
        ) {
            let effort = input.settings.bounces.min(SkyVault::MOST_BOUNCES);
            bounces.measure(
                gpu,
                encoder,
                (pipelines, shared, &view.plain),
                (effort, input.mirror),
            );
        }
    }

    /// Dessine une couche préparée par [`Self::start`]. `traced` : ses rayons sont déjà tirés.
    fn finish(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        shared: SkyGroups<'_>,
        input: &VaultInput<'_>,
        step: Step,
        traced: bool,
    ) {
        let views = if step.mirror {
            &self.mirrors
        } else {
            &self.views
        };
        let (Some(pipelines), Some(Some(view))) = (
            &self.pipelines[usize::from(input.clouds.is_some())],
            views.get(input.view),
        ) else {
            return;
        };
        let layer = &view.layers[view.current];
        let [ray_group, around_group, blend_group, screen_group] = &view.groups[view.current];
        if !traced && (step.follows || view.flashing) {
            let [color, far] = &view.rays;
            let rays = pass(encoder, "se_render.vault_rays", [color, far]);
            shared.draw(rays, &pipelines.rays, ray_group);
        }
        if step.follows {
            let [low, high, far] = &view.around;
            let around = pass(encoder, "se_render.vault_around", [low, high, far]);
            shared.draw(around, &pipelines.around, around_group);
            let blend = pass(encoder, "se_render.vault_blend", [layer]);
            shared.draw(blend, &pipelines.blend, blend_group);
        } else {
            let whole = pass(encoder, "se_render.vault_whole", [layer]);
            shared.draw(whole, &pipelines.whole, ray_group);
        }
        if let Some(lit) = view.lit.as_ref().filter(|_| view.flashing) {
            let lit = pass(encoder, "se_render.vault_lit", [&lit.layer]);
            shared.draw(lit, &pipelines.lit, screen_group);
        }
        if let Some(whole) = &view.mirrored {
            let whole = pass(encoder, "se_render.vault_mirrored", [whole]);
            shared.draw(whole, &pipelines.mirrored, view.shown().1);
        }
    }

    /// Ciel reflété, pour les liquides de l'image en cours. Sans couche de reflets, l'uniforme
    /// est nul et les liquides calculent le ciel eux-mêmes.
    pub(crate) fn mirror(&self) -> SkyMirror<'_> {
        let view = self
            .active
            .and_then(|(view, _)| self.mirrors.get(view)?.as_ref());
        let dome = (self.active.filter(|_| self.around))
            .and_then(|(view, _)| self.domes.get(view)?.as_ref());
        if let Some(dome) = dome {
            return SkyMirror {
                uniform: &dome.uniform,
                air: &self.air_whole,
                layer: &dome.layer,
                sampler: &self.sampler,
            };
        }
        SkyMirror {
            uniform: view.map_or(&self.uniform, |v| &v.uniform),
            air: &self.air_whole,
            layer: view.map_or(&self.dummy, |v| v.mirrored.as_ref().unwrap_or(v.shown().0)),
            sampler: &self.sampler,
        }
    }

    /// Dessine le ciel dans la passe de la scène.
    pub(crate) fn draw(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        shared: SkyGroups<'_>,
        samples: u32,
    ) {
        let Some((view, living)) = self.active else {
            return;
        };
        let pipeline = self.pipelines[usize::from(living)]
            .iter()
            .flat_map(|p| &p.sky)
            .find(|(n, _)| *n == samples);
        if let (Some((_, pipeline)), Some(Some(view))) = (pipeline, self.views.get(view)) {
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, shared.nature, &[]);
            pass.set_bind_group(1, shared.clouds, &[]);
            pass.set_bind_group(2, view.shown().1, &[]);
            pass.draw(0..3, 0..1);
        }
    }

    /// Dessine le ciel seul dans `target` (Rgba32Float), sans le disque du soleil, pour le mesurer.
    pub(crate) fn draw_alone(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        shared: SkyGroups<'_>,
        target: &wgpu::TextureView,
    ) {
        let (Some(pipelines), Some(Some(view))) = (&self.pipelines[1], self.views.first()) else {
            return;
        };
        let pipeline = self.alone.get_or_insert_with(|| {
            full_screen(
                &gpu.device,
                &self.pipeline_layout,
                (&pipelines.shader, "fs_no_disk"),
                &[wgpu::TextureFormat::Rgba32Float],
            )
        });
        let pass = pass(encoder, "se_render.vault_alone", [target]);
        shared.draw(pass, pipeline, view.shown().1);
    }

    /// Nuages et rideaux de pluie devant le décor, par-dessus `targets` (image, lumière
    /// indirecte, reflet). `depth` : profondeur de la scène, de `size` pixels.
    pub(crate) fn draw_over(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        shared: SkyGroups<'_>,
        targets: [&wgpu::TextureView; 3],
        (depth, size): (&wgpu::TextureView, (u32, u32)),
    ) {
        let Some((view, true)) = self.active else {
            return;
        };
        let (Some(over), Some(Some(view))) = (&self.over, self.views.get(view)) else {
            return;
        };
        let device = &gpu.device;
        let size = (size.0.max(1).div_ceil(2), size.1.max(1).div_ceil(2));
        if self.half.as_ref().is_some_and(|h| h.size != size) {
            self.half = None;
        }
        let half = self.half.get_or_insert_with(|| Half {
            size,
            color: target(device, "se_render.vault_over", size, COLOR),
            reach: target(device, "se_render.vault_reach", size, REACH),
        });
        let group = |color, reach| {
            let entry = |binding, view| wgpu::BindGroupEntry {
                binding,
                resource: wgpu::BindingResource::TextureView(view),
            };
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("se_render.vault_over"),
                layout: &over.layout,
                entries: &[entry(0, depth), entry(1, color), entry(2, reach)],
            })
        };
        let draw = |mut pass: wgpu::RenderPass<'_>, pipeline, own: &wgpu::BindGroup| {
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, shared.nature, &[]);
            pass.set_bind_group(1, shared.clouds, &[]);
            pass.set_bind_group(2, &view.groups[view.current][3], &[]);
            pass.set_bind_group(3, own, &[]);
            pass.draw(0..3, 0..1);
        };
        let rays = pass(encoder, "se_render.vault_half", [&half.color, &half.reach]);
        draw(rays, &over.half, &group(&self.dummy, &self.dummy));
        let veil = NatureTargets::over_pass(encoder, targets);
        draw(veil, &over.over, &group(&half.color, &half.reach));
    }
}

fn bind(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    (uniform, sampler): (&wgpu::Buffer, &wgpu::Sampler),
    textures: [&wgpu::TextureView; 5],
    ratio: &wgpu::TextureView,
) -> wgpu::BindGroup {
    let mut entries = vec![wgpu::BindGroupEntry {
        binding: 0,
        resource: uniform.as_entire_binding(),
    }];
    entries.extend(
        (1..)
            .zip(textures)
            .map(|(binding, view)| wgpu::BindGroupEntry {
                binding,
                resource: wgpu::BindingResource::TextureView(view),
            }),
    );
    entries.push(wgpu::BindGroupEntry {
        binding: 6,
        resource: wgpu::BindingResource::Sampler(sampler),
    });
    entries.push(wgpu::BindGroupEntry {
        binding: 7,
        resource: wgpu::BindingResource::TextureView(ratio),
    });
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("se_render.vault"),
        layout,
        entries: &entries,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_pixel_of_a_block_gets_its_turn() {
        for block in [1, 2, 4] {
            let mut seen: Vec<_> = (0..block * block).map(|i| turn(i, block)).collect();
            seen.sort_unstable();
            seen.dedup();
            assert_eq!(seen.len() as u32, block * block);
            assert!(seen.iter().all(|(x, y)| *x < block && *y < block));
        }
    }
}
