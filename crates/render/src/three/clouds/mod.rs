//! Phase 159 : nuages du ciel vivant (cumulus, stratus, cirrus, cumulonimbus, rideaux de
//! pluie). Une marche de rayon traverse un volume décrit par deux cartes vues de dessus, l'une
//! fine autour de la caméra, l'autre large ; la lumière suit les fonctions de phase de
//! [`optics`], d'où le halo et l'arc-en-ciel. Une carte d'ombre donne la part du soleil qui
//! atteint le sol.

mod optics;

use crate::three::pipelines::{ComputePipeline, RenderPipeline};
use std::sync::Arc;

use glam::{Mat4, Vec2, Vec3};
use wgpu::util::DeviceExt;

use crate::GpuContext;
use crate::three::nature::{NatureTargets, Sky, heavens_source, sun_transmittance};
use crate::three::pipelines;
use crate::three::rain::WetWheel;

/// Côté du bruit 3D.
const NOISE_SIDE: u32 = 128;
/// Côté de la carte d'ombre.
const SHADOW_SIDE: u32 = 512;
/// Images pour refaire toute la carte d'ombre, bande par bande.
const SHADOW_BANDS: u32 = 8;
/// Carte de l'eau au sol, sous la carte d'ombre dans la même texture : carrés par côté, cases par
/// côté d'un carré et côté d'un carré (m).
const WATER_TILES: u32 = 4;
const WATER_CELLS: u32 = 128;
/// Côté (m) d'un carré de [`GroundTile`].
pub const WATER_TILE: f32 = 64.0;
/// Éclairs montrés à la fois.
pub const MAX_FLASHES: usize = 4;
/// Part de la lumière que renvoie le sol sous les nuages.
const GROUND_ALBEDO: f32 = 0.18;

/// Nuages qui montent, vus de dessus.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CloudMap {
    /// Centre (X, Z) en m.
    pub center: Vec2,
    /// Demi-côté (m).
    pub half: f32,
    /// Points par côté.
    pub side: u32,
    /// Par point, rangés par Z puis X : épaisseur au-dessus de la base (km), matière (0 à 1),
    /// pluie (mm/h), enclume (0 à 1).
    pub texels: Arc<Vec<[f32; 4]>>,
    /// Change quand `texels` change : la carte n'est renvoyée au GPU qu'à ce moment.
    pub revision: u64,
}

/// Couche de stratus.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct StratusLayer {
    /// Part du ciel couverte (0 à 1).
    pub cover: f32,
    /// Base (m).
    pub base: f32,
    /// Sommet (m).
    pub top: f32,
    /// Pluie qui en tombe (mm/h).
    pub rain: f32,
}

/// Lumière d'un éclair dans les nuages.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct CloudFlash {
    /// Position (m).
    pub position: Vec3,
    /// Force (0 à 1 environ).
    pub power: f32,
    /// Pied de l'éclair (X, Z) s'il touche le sol.
    pub foot: Option<Vec2>,
    /// Graine de sa forme (0 à 1).
    pub seed: f32,
}

/// Eau au sol d'un carré de [`WATER_TILE`] mètres.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct GroundTile {
    /// Numéro du carré dans le monde (X, Z).
    pub place: [i32; 2],
    /// Change quand `texels` change.
    pub revision: u64,
    /// 128 × 128 cases, par Z puis X : niveau de l'eau (mm) au-dessus du sol moyen, défauts du sol
    /// (mm), film (0 à 1), hauteur du sol dans le monde (m).
    pub texels: Arc<Vec<[f32; 4]>>,
}

/// Bras d'essuie-glace qui balaie une vitre.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct WiperArm {
    /// Pied du bras (m).
    pub pivot: Vec3,
    /// Axe autour duquel il monte (unitaire).
    pub axis: Vec3,
    /// Du pied au bout, au repos (m).
    pub arm: Vec3,
    /// Angle le plus grand (rad).
    pub most: f32,
    /// Où il en est de son aller-retour (0 à 1).
    pub turn: f32,
    /// Allers-retours par seconde.
    pub speed: f32,
}

/// Eau laissée au sol par la pluie (phase 194).
#[derive(Debug, Clone, PartialEq)]
pub struct GroundWater {
    /// Place de l'origine de l'image dans le monde (X, Z), modulo 4096 m, et sa hauteur.
    pub origin: Vec3,
    /// Carrés connus.
    pub tiles: Vec<GroundTile>,
    /// Niveau (mm) de l'eau sur une route plate, là où aucun carré n'est connu.
    pub pond: f32,
    /// Pluie qui frappe un mur, pour 1 mm/h au sol, dans la direction du vent (X, Z).
    pub walls: Vec2,
    /// Gouttes assez grosses pour faire un rond, par m² et par seconde.
    pub rings: f32,
    /// Roues qui lèvent de l'eau.
    pub wheels: Vec<WetWheel>,
    /// Essuie-glaces en mouvement : les quatre premiers comptent.
    pub wipers: Vec<WiperArm>,
    /// Du monde vers la boîte (−1 à 1) d'un habitacle où est la caméra : il n'y pleut pas.
    pub cabin: Option<Mat4>,
    /// Pluie qui tombe ici (mm/h).
    pub rain: f32,
    /// Buée sur les vitres (0 à 1).
    pub mist: f32,
}

impl Default for GroundWater {
    fn default() -> Self {
        Self {
            origin: Vec3::ZERO,
            tiles: Vec::new(),
            pond: -100.0,
            walls: Vec2::ZERO,
            rings: 0.0,
            wheels: Vec::new(),
            wipers: Vec::new(),
            cabin: None,
            rain: 0.0,
            mist: 0.0,
        }
    }
}

/// Nuages d'une image.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CloudScene {
    /// Base des cumulus et des orages (m).
    pub base: f32,
    /// Altitude où il gèle (m).
    pub freezing: f32,
    /// Couche de stratus.
    pub stratus: StratusLayer,
    /// Part du ciel couverte de cirrus (0 à 1).
    pub cirrus: f32,
    /// Altitude des cirrus (m).
    pub cirrus_altitude: f32,
    /// Sommet des plus hauts nuages (m) : les enclumes occupent les 1500 derniers mètres.
    pub top: f32,
    /// Chemin déjà parcouru par l'air (X, Z), en bas et en haut (m).
    pub drift: [Vec2; 2],
    /// Carte fine autour de la caméra.
    pub near: CloudMap,
    /// Carte large.
    pub far: CloudMap,
    /// Sol mouillé par la pluie : part du film d'eau (0 à 1), en première composante.
    pub wet: CloudMap,
    /// Flaques et film autour de la caméra.
    pub water: GroundWater,
    /// `true` s'il pleut quelque part sur les cartes.
    pub raining: bool,
    /// Éclairs en cours : les [`MAX_FLASHES`] premiers comptent.
    pub flashes: Vec<CloudFlash>,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct CloudUniform {
    near_map: [f32; 4],
    far_map: [f32; 4],
    wet_map: [f32; 4],
    stratus: [f32; 4],
    cirrus: [f32; 4],
    drift: [f32; 4],
    sun: [f32; 4],
    toward: [f32; 4],
    sky: [f32; 4],
    ground: [f32; 4],
    water: [f32; 4],
    water_near: [f32; 4],
    walls: [f32; 4],
    eye: [f32; 4],
    glass: [f32; 4],
    wipers: [[f32; 4]; 3 * WIPERS],
    flashes: [[f32; 4]; MAX_FLASHES],
    bolts: [[f32; 4]; MAX_FLASHES],
}

/// Demi-côté (m) du lieu où le soleil doit être caché partout pour que [`CloudScene::sun_left`] le dise.
const SHADED_PLACE: f32 = 800.0;

impl CloudScene {
    /// Part du soleil que les nuages laissent au lieu entier autour de `eye` : 1 dès qu'un coin est
    /// au soleil, 0 sous une couche fermée ou un gros nuage d'orage. Pour la lumière des rebonds et
    /// des reflets, qui ne lit pas l'ombre des nuages point par point.
    #[must_use]
    pub fn sun_left(&self, eye: Vec3, to_sun: Vec3) -> f32 {
        let hidden = |part: f32| {
            let t = ((part - 0.9) / 0.1).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        };
        let layer = 1.0 - hidden(self.stratus.cover);
        // Là où le soleil entre dans les nuages, comme `cloud_shadow`.
        let slant = Vec2::new(to_sun.x, to_sun.z) / to_sun.y.max(0.05);
        let above = Vec2::new(eye.x, eye.z) + slant * (self.base - eye.y);
        let mut thick = 0.0;
        for k in 0..9 {
            let side = Vec2::new((k % 3) as f32 - 1.0, (k / 3) as f32 - 1.0) * SHADED_PLACE;
            let [height, matter, ..] = self.near.at(above + side);
            // 600 m de nuage dense ne laissent plus passer aucun rayon.
            thick += (height * matter / 0.6).min(1.0) / 9.0;
        }
        layer * (1.0 - hidden(thick))
    }
}

impl CloudMap {
    /// Point de la carte le plus proche de `place`, vide en dehors.
    fn at(&self, place: Vec2) -> [f32; 4] {
        let uv = (place - self.center) / (2.0 * self.half.max(1e-3)) + 0.5;
        let cell = (uv * self.side as f32).floor();
        if cell.min_element() < 0.0 || cell.max_element() >= self.side as f32 {
            return [0.0; 4];
        }
        let index = cell.y as usize * self.side as usize + cell.x as usize;
        self.texels.get(index).copied().unwrap_or_default()
    }
}

/// Nombre à demi-précision (0 à 65504), ce qu'une texture filtrable sait garder.
fn half(x: f32) -> u16 {
    let x = x.clamp(0.0, 65_504.0);
    if x < 6.0e-5 {
        return (x * 16_777_216.0).round() as u16;
    }
    // L'arrondi peut passer à l'exposant suivant : l'addition s'en occupe.
    let bits = x.to_bits() + 0x1000;
    ((bits >> 13) - (112 << 10)) as u16
}

/// [`half`] avec un signe.
fn signed_half(x: f32) -> u16 {
    half(x.abs()) | if x < 0.0 { 0x8000 } else { 0 }
}

struct MapTexture {
    texture: wgpu::Texture,
    side: u32,
    revision: Option<u64>,
}

impl MapTexture {
    fn new(device: &wgpu::Device, side: u32) -> Self {
        Self {
            texture: device.create_texture(&wgpu::TextureDescriptor {
                label: Some("se_render.cloud_map"),
                size: wgpu::Extent3d {
                    width: side,
                    height: side,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba16Float,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            }),
            side,
            revision: None,
        }
    }

    /// Envoie `map` si elle a changé. Renvoie `true` si la texture a été recréée.
    fn update(&mut self, gpu: &GpuContext, map: &CloudMap) -> bool {
        let side = map.side.max(1);
        let grown = side != self.side;
        if grown {
            *self = Self::new(&gpu.device, side);
        }
        if self.revision == Some(map.revision) || map.texels.len() != (side * side) as usize {
            return grown;
        }
        self.revision = Some(map.revision);
        let data: Vec<[u16; 4]> = map.texels.iter().map(|t| t.map(half)).collect();
        gpu.queue.write_texture(
            self.texture.as_image_copy(),
            bytemuck::cast_slice(&data),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(side * 8),
                rows_per_image: None,
            },
            self.texture.size(),
        );
        grown
    }

    fn view(&self) -> wgpu::TextureView {
        self.texture
            .create_view(&wgpu::TextureViewDescriptor::default())
    }
}

/// Ce qui ne sert qu'à un ciel vivant, créé au premier qui se montre.
struct Engine {
    shader: wgpu::ShaderModule,
    pipeline_layout: wgpu::PipelineLayout,
    pipelines: Vec<(u32, RenderPipeline)>,
    /// Nuages devant le décor, sans la Voûte, et la disposition de leur profondeur.
    over: Option<(RenderPipeline, wgpu::BindGroupLayout)>,
    shadow: ComputePipeline,
    shadow_out: wgpu::BindGroup,
    /// Texture de l'ombre, et ce que montre chaque carré de l'eau au sol.
    texture: wgpu::Texture,
    shown: Vec<Option<([i32; 2], u64)>>,
    write_group: wgpu::BindGroup,
}

impl Engine {
    /// Envoie les carrés d'eau au sol qui ont changé, chacun à sa place dans une carte qui se
    /// répète tous les 256 m.
    fn show_water(&mut self, gpu: &GpuContext, water: &GroundWater) {
        for tile in &water.tiles {
            let [x, z] = tile.place.map(|c| c.rem_euclid(WATER_TILES as i32) as u32);
            let slot = (z * WATER_TILES + x) as usize;
            let state = Some((tile.place, tile.revision));
            let count = (WATER_CELLS * WATER_CELLS) as usize;
            if self.shown.get(slot) == Some(&state) || tile.texels.len() != count {
                continue;
            }
            self.shown[slot] = state;
            let data: Vec<[u16; 4]> = tile.texels.iter().map(|t| t.map(signed_half)).collect();
            gpu.queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    origin: wgpu::Origin3d {
                        x: x * WATER_CELLS,
                        y: SHADOW_SIDE + z * WATER_CELLS,
                        z: 0,
                    },
                    ..self.texture.as_image_copy()
                },
                bytemuck::cast_slice(&data),
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(WATER_CELLS * 8),
                    rows_per_image: None,
                },
                wgpu::Extent3d {
                    width: WATER_CELLS,
                    height: WATER_CELLS,
                    depth_or_array_layers: 1,
                },
            );
        }
    }
}

/// Textures du groupe des nuages : vides (1 × 1) tant qu'aucun ciel vivant ne se montre.
struct Views {
    near: MapTexture,
    far: MapTexture,
    wet: MapTexture,
    noise: wgpu::TextureView,
    shadow: wgpu::TextureView,
    phases: wgpu::Buffer,
}

/// Dessine les nuages du ciel vivant et prête leur ombre au reste de la scène.
pub(crate) struct CloudRenderer {
    layout: wgpu::BindGroupLayout,
    group: wgpu::BindGroup,
    uniform: wgpu::Buffer,
    samplers: [wgpu::Sampler; 2],
    views: Views,
    engine: Option<Engine>,
    active: bool,
    /// Une carte a changé de taille : les groupes sont à refaire.
    grown: bool,
    frame: u32,
    /// Dernière carte d'ombre complète ou en cours de reprise.
    shadow: Option<ShadowState>,
}

/// Ce qui rend une carte d'ombre inutilisable pour l'image suivante.
#[derive(Debug, Clone, Copy)]
struct ShadowState {
    /// Centre de la carte vu de l'air qui dérive : les nuages n'y bougent pas.
    anchor: Vec2,
    half: f32,
    toward: Vec3,
    band: u32,
}

impl ShadowState {
    /// Bande à refaire après `self` pour dessiner `next` ; `None` : la carte entière.
    fn next_band(&self, next: &Self) -> Option<u32> {
        let same = self.anchor.distance(next.anchor) < 1.0
            && self.half == next.half
            && self.toward.dot(next.toward) > 0.999_96;
        same.then_some((self.band + 1) % SHADOW_BANDS)
    }
}

/// Liaisons de l'état des nuages, de leur ombre et de son échantillonneur dans le groupe des
/// nuages.
const OWN_BINDINGS: [u32; 3] = [0, 7, 5];

/// WGSL : état des nuages et fonction `cloud_shadow`, au groupe et aux liaisons donnés.
pub(crate) fn data_source(group: u32, [data, shadow, edge]: [u32; 3]) -> String {
    include_str!("data.wgsl")
        .replace("@group(CLOUDS)", &format!("@group({group})"))
        .replace("B_DATA", &data.to_string())
        .replace("B_SHADOW", &shadow.to_string())
        .replace("B_EDGE", &edge.to_string())
}

/// WGSL : `cloud_shadow` avec le groupe des nuages en `group`.
pub(crate) fn shade_source(group: u32) -> String {
    data_source(group, OWN_BINDINGS)
}

/// WGSL : ombre et vue des nuages (`living_sky`), avec le groupe des nuages en `group`.
/// À placer derrière `nature/common.wgsl`.
pub(crate) fn living_source(group: u32) -> String {
    let living = crate::live_wgsl("living.wgsl", include_str!("living.wgsl"))
        .replace("@group(CLOUDS)", &format!("@group({group})"));
    format!("{}\n{living}", shade_source(group))
}

fn sky_source(more: &str) -> String {
    [
        include_str!("../nature/common.wgsl"),
        &heavens_source(),
        &living_source(1),
        more,
    ]
    .join("\n")
}

/// Disposition du groupe des nuages.
fn group_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    let visibility = wgpu::ShaderStages::VERTEX_FRAGMENT | wgpu::ShaderStages::COMPUTE;
    let texture = |binding, view_dimension| wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension,
            multisampled: false,
        },
        count: None,
    };
    let sampler = |binding| wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
        count: None,
    };
    let buffer = |binding, ty| wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Buffer {
            ty,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    };
    let entries = [
        buffer(0, wgpu::BufferBindingType::Uniform),
        texture(1, wgpu::TextureViewDimension::D2),
        texture(2, wgpu::TextureViewDimension::D2),
        texture(3, wgpu::TextureViewDimension::D3),
        sampler(4),
        sampler(5),
        buffer(6, wgpu::BufferBindingType::Storage { read_only: true }),
        texture(7, wgpu::TextureViewDimension::D2),
    ];
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("se_render.clouds_layout"),
        entries: &entries,
    })
}

/// Texture que remplit un shader de calcul, avec la disposition et le groupe pour l'écrire.
fn storage(
    device: &wgpu::Device,
    label: &str,
    size: wgpu::Extent3d,
    format: wgpu::TextureFormat,
) -> (wgpu::Texture, wgpu::BindGroupLayout, wgpu::BindGroup) {
    let volume = size.depth_or_array_layers > 1;
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: if volume {
            wgpu::TextureDimension::D3
        } else {
            wgpu::TextureDimension::D2
        },
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::STORAGE_BINDING
            | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some(label),
        entries: &[wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::StorageTexture {
                access: wgpu::StorageTextureAccess::WriteOnly,
                format,
                view_dimension: if volume {
                    wgpu::TextureViewDimension::D3
                } else {
                    wgpu::TextureViewDimension::D2
                },
            },
            count: None,
        }],
    });
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some(label),
        layout: &layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::TextureView(&view),
        }],
    });
    (texture, layout, group)
}

/// Calcule une fois pour toutes le bruit 3D.
fn bake_noise(gpu: &GpuContext) -> wgpu::TextureView {
    let device = &gpu.device;
    let size = wgpu::Extent3d {
        width: NOISE_SIDE,
        height: NOISE_SIDE,
        depth_or_array_layers: NOISE_SIDE,
    };
    let (texture, layout, group) = storage(
        device,
        "se_render.cloud_noise",
        size,
        wgpu::TextureFormat::Rgba8Unorm,
    );
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("se_render.cloud_noise"),
        source: wgpu::ShaderSource::Wgsl(include_str!("noise.wgsl").into()),
    });
    let pipeline = compute(device, &module, "cs_noise", &[Some(&layout)]);
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    {
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &group, &[]);
        let n = NOISE_SIDE / 4;
        pass.dispatch_workgroups(n, n, n);
    }
    gpu.queue.submit([encoder.finish()]);
    texture.create_view(&wgpu::TextureViewDescriptor::default())
}

fn compute(
    device: &wgpu::Device,
    module: &wgpu::ShaderModule,
    entry: &str,
    groups: &[Option<&wgpu::BindGroupLayout>],
) -> ComputePipeline {
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some(entry),
        bind_group_layouts: groups,
        immediate_size: 0,
    });
    pipelines::compute(
        device,
        &wgpu::ComputePipelineDescriptor {
            label: Some(entry),
            layout: Some(&layout),
            module,
            entry_point: Some(entry),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            cache: None,
        },
    )
}

impl CloudRenderer {
    pub(crate) fn new(gpu: &GpuContext) -> Self {
        let device = &gpu.device;
        let sampler = |mode| {
            device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("se_render.clouds"),
                address_mode_u: mode,
                address_mode_v: mode,
                address_mode_w: mode,
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..wgpu::SamplerDescriptor::default()
            })
        };
        let samplers = [
            sampler(wgpu::AddressMode::Repeat),
            sampler(wgpu::AddressMode::ClampToEdge),
        ];
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("se_render.clouds_uniform"),
            size: std::mem::size_of::<CloudUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let empty = |dimension, view| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("se_render.no_clouds"),
                    size: wgpu::Extent3d::default(),
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension,
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&wgpu::TextureViewDescriptor {
                    dimension: Some(view),
                    ..wgpu::TextureViewDescriptor::default()
                })
        };
        let views = Views {
            near: MapTexture::new(device, 1),
            far: MapTexture::new(device, 1),
            wet: MapTexture::new(device, 1),
            noise: empty(wgpu::TextureDimension::D3, wgpu::TextureViewDimension::D3),
            shadow: empty(wgpu::TextureDimension::D2, wgpu::TextureViewDimension::D2),
            phases: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("se_render.cloud_phases"),
                size: 16,
                usage: wgpu::BufferUsages::STORAGE,
                mapped_at_creation: false,
            }),
        };
        let layout = group_layout(device);
        let group = bind(device, &layout, &uniform, &samplers, (&views, true));
        Self {
            layout,
            group,
            uniform,
            samplers,
            views,
            engine: None,
            active: false,
            grown: false,
            frame: 0,
            shadow: None,
        }
    }

    /// Disposition et groupe des nuages (`cloud_shadow`, `living_sky`).
    pub(crate) fn shared(&self) -> (&wgpu::BindGroupLayout, &wgpu::BindGroup) {
        (&self.layout, &self.group)
    }

    /// État des nuages, carte d'ombre et échantillonneur, pour le groupe de la scène.
    pub(crate) fn shade(&self) -> (&wgpu::Buffer, &wgpu::TextureView, &wgpu::Sampler) {
        (&self.uniform, &self.views.shadow, &self.samplers[1])
    }

    /// `true` si l'image montre un ciel vivant.
    pub(crate) fn active(&self) -> bool {
        self.active
    }

    /// Crée au besoin ce que demande un ciel vivant. Renvoie `true` si la carte d'ombre est
    /// nouvelle. `nature` : disposition du groupe commun du ciel ; `samples` : échantillons à
    /// l'écran, `None` si la Voûte s'occupe de l'image (phase 106).
    pub(crate) fn wake(
        &mut self,
        gpu: &GpuContext,
        nature: &wgpu::BindGroupLayout,
        samples: Option<u32>,
    ) -> bool {
        let new = self.engine.is_none();
        if new {
            self.engine = Some(self.start(gpu, nature));
        }
        if let (Some(engine), Some(samples)) = (&mut self.engine, samples)
            && !engine.pipelines.iter().any(|(n, _)| *n == samples)
        {
            let pipeline = NatureTargets::sky_pipeline(
                &gpu.device,
                ("se_render.living_sky", &engine.pipeline_layout),
                (&engine.shader, "vs_living", "fs_living"),
                samples,
            );
            engine.pipelines.push((samples, pipeline));
        }
        if let (Some(engine), Some(_)) = (&mut self.engine, samples) {
            engine.over.get_or_insert_with(|| {
                let source = sky_source(include_str!("over.wgsl"));
                let shader = gpu
                    .device
                    .create_shader_module(wgpu::ShaderModuleDescriptor {
                        label: Some("se_render.clouds_over"),
                        source: wgpu::ShaderSource::Wgsl(source.into()),
                    });
                NatureTargets::over_pipeline(&gpu.device, &shader, [nature, &self.layout])
            });
        }
        new
    }

    fn start(&mut self, gpu: &GpuContext, nature: &wgpu::BindGroupLayout) -> Engine {
        let device = &gpu.device;
        self.views.noise = bake_noise(gpu);
        self.views.phases = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("se_render.cloud_phases"),
            contents: bytemuck::cast_slice(&optics::phase_table()),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let (texture, shadow_layout, shadow_out) = storage(
            device,
            "se_render.cloud_shadow",
            wgpu::Extent3d {
                width: SHADOW_SIDE,
                height: SHADOW_SIDE + WATER_TILES * WATER_CELLS,
                depth_or_array_layers: 1,
            },
            wgpu::TextureFormat::Rgba16Float,
        );
        self.views.shadow = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let module = |label, more: &str| {
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(label),
                source: wgpu::ShaderSource::Wgsl(sky_source(more).into()),
            })
        };
        let shadow = compute(
            device,
            &module("se_render.cloud_shadow", include_str!("shadow.wgsl")),
            "cs_shadow",
            &[Some(nature), Some(&self.layout), Some(&shadow_layout)],
        );
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("se_render.living_sky"),
            bind_group_layouts: &[Some(nature), Some(&self.layout)],
            immediate_size: 0,
        });
        self.group = self.bind(device, true);
        Engine {
            over: None,
            shader: module("se_render.living_sky", include_str!("draw.wgsl")),
            pipeline_layout,
            pipelines: Vec::new(),
            shadow,
            shadow_out,
            texture,
            shown: vec![None; (WATER_TILES * WATER_TILES) as usize],
            write_group: self.bind(device, false),
        }
    }

    fn bind(&self, device: &wgpu::Device, shaded: bool) -> wgpu::BindGroup {
        bind(
            device,
            &self.layout,
            &self.uniform,
            &self.samplers,
            (&self.views, shaded),
        )
    }

    /// Numéro de l'image précédente, d'où se déduit le bruit de la suivante.
    pub(crate) fn seed(&mut self, frame: u32) {
        self.frame = frame;
    }

    /// Image sans ciel vivant : pas d'ombre de nuage.
    pub(crate) fn rest(&mut self, gpu: &GpuContext) {
        self.shadow = None;
        if std::mem::take(&mut self.active) {
            let none: CloudUniform = bytemuck::Zeroable::zeroed();
            gpu.queue
                .write_buffer(&self.uniform, 0, bytemuck::bytes_of(&none));
        }
    }

    /// Envoie les cartes des nuages et de l'eau au sol qui ont changé. À appeler avant de remettre au
    /// GPU le début de l'image : les convertir pendant qu'il attend la suite le laisserait sans rien
    /// faire. Sans effet au second appel d'une même image.
    pub(crate) fn send(&mut self, gpu: &GpuContext, scene: &CloudScene) {
        let near = self.views.near.update(gpu, &scene.near);
        let far = self.views.far.update(gpu, &scene.far);
        self.grown |= self.views.wet.update(gpu, &scene.wet) || near || far;
        if let Some(engine) = &mut self.engine {
            engine.show_water(gpu, &scene.water);
        }
    }

    /// Envoie les cartes et calcule l'ombre. `nature` : groupe commun du ciel ; `steps` : pas de
    /// la marche ; `moving` : l'image suit la précédente.
    pub(crate) fn prepare(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        nature: &wgpu::BindGroup,
        (sky, scene, eye): (&Sky, &CloudScene, Vec3),
        (steps, moving): (u32, bool),
    ) {
        self.active = true;
        self.frame = if moving { self.frame % 64 + 1 } else { 0 };
        let mut uniform = uniform_of(sky, scene, eye, (steps, self.frame));
        let [x, y, z, _] = uniform.toward;
        let mut state = ShadowState {
            anchor: scene.near.center - scene.drift[0],
            half: scene.near.half,
            toward: Vec3::new(x, y, z),
            band: 0,
        };
        // Vue de l'air qui dérive, l'ombre ne change que lentement : une bande par image suffit.
        let band = (self.shadow.filter(|_| moving)).and_then(|last| last.next_band(&state));
        state.band = band.unwrap_or(0);
        self.shadow = Some(state);
        let rows = SHADOW_SIDE / if band.is_some() { SHADOW_BANDS } else { 1 };
        uniform.wet_map[3] = (state.band * rows) as f32;
        gpu.queue
            .write_buffer(&self.uniform, 0, bytemuck::bytes_of(&uniform));
        self.send(gpu, scene);
        if std::mem::take(&mut self.grown) {
            self.group = self.bind(&gpu.device, true);
            let write = self.bind(&gpu.device, false);
            if let Some(engine) = &mut self.engine {
                engine.write_group = write;
            }
        }
        let Some(engine) = &mut self.engine else {
            return;
        };
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("se_render.cloud_shadow"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&engine.shadow);
        pass.set_bind_group(0, nature, &[]);
        pass.set_bind_group(1, &engine.write_group, &[]);
        pass.set_bind_group(2, &engine.shadow_out, &[]);
        pass.dispatch_workgroups(SHADOW_SIDE / 8, rows / 8, 1);
    }

    /// Nuages et rideaux de pluie devant le décor, par-dessus `targets` (image, lumière
    /// indirecte et reflet) ; `depth` :
    /// profondeur de la scène.
    pub(crate) fn draw_over(
        &self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        nature: &wgpu::BindGroup,
        (targets, depth): ([&wgpu::TextureView; 3], &wgpu::TextureView),
    ) {
        let engine = self.engine.as_ref().filter(|_| self.active);
        let Some((over, depth_layout)) = engine.and_then(|e| e.over.as_ref()) else {
            return;
        };
        let depth = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render.clouds_depth"),
            layout: depth_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(depth),
            }],
        });
        let mut pass = NatureTargets::over_pass(encoder, targets);
        pass.set_pipeline(over);
        pass.set_bind_group(0, nature, &[]);
        pass.set_bind_group(1, &self.group, &[]);
        pass.set_bind_group(2, &depth, &[]);
        pass.draw(0..3, 0..1);
    }

    /// Dessine le ciel seul dans `target`, tel qu'à l'écran ou (`reference`) goutte à goutte.
    pub(crate) fn draw_alone(
        &self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        nature: (&wgpu::BindGroupLayout, &wgpu::BindGroup),
        (target, format): (&wgpu::TextureView, wgpu::TextureFormat),
        reference: bool,
    ) {
        let (more, vs, fs) = if reference {
            (
                concat!(
                    include_str!("paths.wgsl"),
                    "\n",
                    include_str!("reference.wgsl")
                ),
                "vs_reference",
                "fs_reference",
            )
        } else {
            (include_str!("draw.wgsl"), "vs_living", "fs_no_disk")
        };
        let shader = gpu
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("se_render.sky_alone"),
                source: wgpu::ShaderSource::Wgsl(sky_source(more).into()),
            });
        let pipeline = NatureTargets::alone_pipeline(
            &gpu.device,
            (&shader, vs, fs),
            [nature.0, &self.layout],
            format,
        );
        let mut pass = NatureTargets::over_pass(encoder, [target]);
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, nature.1, &[]);
        pass.set_bind_group(1, &self.group, &[]);
        pass.draw(0..3, 0..1);
    }

    /// Dessine le ciel et ses nuages dans la passe de la scène.
    pub(crate) fn draw(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        nature: &wgpu::BindGroup,
        samples: u32,
    ) {
        let pipelines = self.engine.iter().flat_map(|e| &e.pipelines);
        if let Some((_, pipeline)) = pipelines.into_iter().find(|(n, _)| *n == samples) {
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, nature, &[]);
            pass.set_bind_group(1, &self.group, &[]);
            pass.draw(0..3, 0..1);
        }
    }
}

fn bind(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    uniform: &wgpu::Buffer,
    [wrap, edge]: &[wgpu::Sampler; 2],
    (views, shaded): (&Views, bool),
) -> wgpu::BindGroup {
    let (near, far) = (views.near.view(), views.far.view());
    // Le shader qui écrit la carte d'ombre ne peut pas la lire : il lit le sol mouillé à sa place.
    let wet = views.wet.view();
    let entry = |binding, resource| wgpu::BindGroupEntry { binding, resource };
    let texture = wgpu::BindingResource::TextureView;
    let entries = [
        entry(0, uniform.as_entire_binding()),
        entry(1, texture(&near)),
        entry(2, texture(&far)),
        entry(3, texture(&views.noise)),
        entry(4, wgpu::BindingResource::Sampler(wrap)),
        entry(5, wgpu::BindingResource::Sampler(edge)),
        entry(6, views.phases.as_entire_binding()),
        entry(7, texture(if shaded { &views.shadow } else { &wet })),
    ];
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("se_render.clouds_group"),
        layout,
        entries: &entries,
    })
}

fn uniform_of(
    sky: &Sky,
    scene: &CloudScene,
    eye: Vec3,
    (steps, frame): (u32, u32),
) -> CloudUniform {
    let light = sky.light();
    let toward = (-light.direction).normalize_or(Vec3::Y);
    // Aux nuages, le soleil a traversé moins d'air qu'au sol.
    let day = sky.to_sun().y > -0.02;
    let sun = if day {
        sun_transmittance(toward).sqrt() * light.intensity
            / sun_transmittance(toward).max_element().max(1e-3)
    } else {
        light.color * light.intensity
    };
    let ambient = sky.diffuse_light();
    let ground =
        (ambient + light.color * light.intensity * toward.y / std::f32::consts::PI) * GROUND_ALBEDO;
    let map = |m: &CloudMap, w: f32| [m.center.x, m.center.y, m.half.max(1.0), w];
    let mut flashes = [[0.0; 4]; MAX_FLASHES];
    let mut bolts = [[0.0; 4]; MAX_FLASHES];
    for ((out, bolt), flash) in flashes.iter_mut().zip(&mut bolts).zip(&scene.flashes) {
        *out = flash.position.extend(flash.power).to_array();
        if let Some(foot) = flash.foot {
            *bolt = [foot.x, foot.y, flash.seed, 1.0];
        }
    }
    let (low, high) = (scene.drift[0], scene.drift[1]);
    CloudUniform {
        near_map: map(&scene.near, scene.base),
        far_map: map(&scene.far, scene.freezing),
        wet_map: map(&scene.wet, 0.0),
        stratus: [
            scene.stratus.cover,
            scene.stratus.base,
            scene.stratus.top,
            scene.stratus.rain,
        ],
        cirrus: [
            scene.cirrus,
            scene.cirrus_altitude,
            scene.top - 1500.0,
            scene.top,
        ],
        drift: [low.x, low.y, high.x, high.y],
        sun: sun.extend(steps as f32).to_array(),
        toward: toward.extend(1.0).to_array(),
        sky: ambient.extend(frame as f32).to_array(),
        ground: ground
            .extend(if scene.raining { 1.0 } else { 0.0 })
            .to_array(),
        water: [
            scene.water.origin.x,
            scene.water.origin.z,
            scene.water.pond,
            // Part des cases de 25 cm où une goutte vient de tomber, par couche.
            1.0 - (-scene.water.rings * RING_LIFE * 0.0625 / RING_LAYERS).exp(),
        ],
        water_near: water_near(&scene.water, eye),
        walls: [
            scene.water.walls.x,
            scene.water.walls.y,
            sky.time.rem_euclid(1024.0),
            scene.water.origin.y,
        ],
        eye: eye.extend(0.0).to_array(),
        glass: [scene.water.rain, scene.water.mist, 0.0, 0.0],
        wipers: wiper_rows(&scene.water.wipers),
        flashes,
        bolts,
    }
}

/// Durée (s) d'un rond et couches de ronds, comme dans `data.wgsl`.
const RING_LIFE: f32 = 0.37;
const RING_LAYERS: f32 = 3.0;

/// Essuie-glaces envoyés au GPU.
const WIPERS: usize = 4;

fn wiper_rows(arms: &[WiperArm]) -> [[f32; 4]; 3 * WIPERS] {
    let mut out = [[0.0; 4]; 3 * WIPERS];
    for (rows, w) in out.as_chunks_mut::<3>().0.iter_mut().zip(arms) {
        let flat = w.arm - w.axis * w.arm.dot(w.axis);
        *rows = [
            w.pivot.extend(flat.length()).to_array(),
            w.axis.extend(w.most.max(0.01)).to_array(),
            // Partie entière : vitesse en centièmes de passage par seconde.
            (flat.normalize_or_zero())
                .extend((w.speed.clamp(0.1, 4.0) * 100.0).round() + w.turn.clamp(0.0, 0.999))
                .to_array(),
        ];
    }
    out
}

/// Centre (X, Z) et demi-côté (m) de la zone où les carrés d'eau sont tous connus.
fn water_near(water: &GroundWater, eye: Vec3) -> [f32; 4] {
    let at = Vec2::new(eye.x + water.origin.x, eye.z + water.origin.z);
    let home = (at / WATER_TILE).floor();
    let center = (home + 0.5) * WATER_TILE - Vec2::new(water.origin.x, water.origin.z);
    let period = 4096 / WATER_TILE as i32;
    let known = |dx: f32, dz: f32| {
        let want = home + Vec2::new(dx, dz);
        water.tiles.iter().any(|t| {
            let same = |c: i32, w: f32| (c - w as i32).rem_euclid(period) == 0;
            same(t.place[0], want.x) && same(t.place[1], want.y)
        })
    };
    let ring = (-1..=1).all(|z| (-1..=1).all(|x| known(x as f32, z as f32)));
    let half = match (ring, known(0.0, 0.0)) {
        (true, _) => 1.5 * WATER_TILE,
        (false, true) => 0.5 * WATER_TILE,
        _ => 0.0,
    };
    // La lecture va jusqu'à la case voisine.
    [center.x, center.y, (half - 1.0).max(0.0), 0.0]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Seul un ciel fermé partout alentour éteint le soleil des rebonds et des reflets.
    #[test]
    fn a_closed_sky_leaves_no_sun() {
        let left = |cover: f32, texel: [f32; 4], side: u32| {
            let texels = (0..side * side)
                .map(|i| if i % side < side / 2 { texel } else { [0.0; 4] })
                .collect::<Vec<_>>();
            CloudScene {
                base: 1000.0,
                stratus: StratusLayer {
                    cover,
                    ..StratusLayer::default()
                },
                near: CloudMap {
                    half: 8000.0,
                    side,
                    texels: Arc::new(texels),
                    ..CloudMap::default()
                },
                ..CloudScene::default()
            }
        };
        let noon = Vec3::Y;
        assert_eq!(left(0.0, [0.0; 4], 64).sun_left(Vec3::ZERO, noon), 1.0);
        assert_eq!(left(0.5, [0.0; 4], 64).sun_left(Vec3::ZERO, noon), 1.0);
        assert_eq!(left(1.0, [0.0; 4], 64).sun_left(Vec3::ZERO, noon), 0.0);
        let storm = left(0.0, [8.0, 1.0, 20.0, 0.0], 64);
        let under = Vec3::new(-4000.0, 0.0, 0.0);
        assert!(storm.sun_left(under, noon) < 1e-3);
        // À son bord, la rue d'en face est au soleil.
        assert_eq!(storm.sun_left(Vec3::ZERO, noon), 1.0);
        // Le soleil bas passe sous le nuage.
        let low = Vec3::new(1.0, 0.2, 0.0).normalize();
        assert_eq!(storm.sun_left(Vec3::new(-2000.0, 0.0, 0.0), low), 1.0);
    }

    #[test]
    fn half_precision_keeps_the_value() {
        for x in [0.0f32, 1e-5, 0.1, 0.5, 1.0, 2.0, 7.77, 100.0, 1023.6] {
            let h = half(x);
            let (e, m) = (i32::from(h >> 10), f32::from(h & 0x3ff));
            let back = if e == 0 {
                m / 16_777_216.0
            } else {
                (1.0 + m / 1024.0) * 2f32.powi(e - 15)
            };
            assert!((back - x).abs() <= x * 0.001 + 1e-7, "{x} devient {back}");
        }
    }
}
