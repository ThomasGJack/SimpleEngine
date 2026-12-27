//! Mer réelle (phase 196) : nappes de vagues refaites à chaque image et éventail qui les dessine
//! jusqu'à l'horizon. Voir `sea_sheets.wgsl` et `sea.wgsl`.

use std::f32::consts::TAU;
use std::sync::Arc;

use glam::{DVec2, DVec3, Mat4, Vec2, Vec3, Vec3Swizzles as _};
use se_sea::coast::Slot;
use se_sea::{ACTIVE, Coast, SeaNow, whitecaps};

use super::WaterSurface;
use super::liquid::{pipeline, to_half};
use crate::GpuContext;
use crate::three::cull::{Frustum, Side};
use crate::three::pipelines::{Later, RenderPipeline};

/// Nappes emboîtées.
const LEVELS: usize = 9;
/// Pas de la plus fine (m), pour 512 points par côté.
const FINEST: f32 = 0.125;
/// Côté des motifs de rides (m), comme dans `sea_data.wgsl`.
const TILES: [f32; 4] = [97.0, 23.0, 6.1, 1.9];
/// Longueurs (m) que porte chaque motif.
const BANDS: [(f32, f32); 4] = [(5.0, 24.0), (1.3, 6.0), (0.3, 1.6), (0.06, 0.36)];
/// Points par côté d'un motif : dix au moins par ride.
const RIPPLE_SIDE: u32 = 256;
/// Points par côté d'un carreau de nappe : seuls ceux que l'image lit sont calculés.
const TILE: u32 = 32;
/// Rangées de carreaux de la plus grande nappe.
const ROWS: usize = 512 / TILE as usize;
/// Rides par motif.
const RIPPLES: usize = 32;
/// Pas (m) d'une nappe qui sait encore porter les plus longues rides.
const CHOP_CELL: f32 = 1.2;
/// Pas (m) qui suffit au contour d'une tache d'écume, avant sa dentelle.
const FOAM_CELL: f32 = 0.5;
/// Plus courte ride encore portée par la pesanteur (m).
const SHORTEST: f32 = 0.004;
const SHEET_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const RIPPLE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rg16Float;
pub(crate) const SPOT_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba32Uint;
/// Instants passés (s) où l'écume d'une crête se retrouve, comme dans `sea_sheets.wgsl`.
const PAST: [f32; 3] = [1.2, 2.8, 5.0];
/// Rayon de la Terre (m) : l'horizon est là où elle se courbe.
const EARTH: f32 = 6_371_000.0;

/// Mer à dessiner.
#[derive(Debug, Clone)]
pub struct SeaView {
    /// La mer, telle que la lisent les bateaux.
    pub now: Arc<SeaNow>,
    /// Instant (s) de `now`, sur l'horloge de l'image.
    pub time: f32,
}

impl PartialEq for SeaView {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.now, &other.now) && self.time == other.time
    }
}

/// Point de vue d'une image.
#[derive(Debug, Clone, Copy)]
pub(crate) struct SeaEye {
    /// Caméra, dans le repère de l'image.
    pub at: Vec3,
    pub view_proj: Mat4,
    /// Origine de l'image dans le monde.
    pub origin: DVec3,
    /// Instant de l'image (s).
    pub time: f32,
    /// Points par côté des nappes.
    pub side: u32,
    /// Taille d'un pixel à un mètre (m).
    pub pixel: f32,
    /// Image dans la suite que l'anticrénelage temporel réunit ; 0 sans lui.
    pub turn: f32,
    /// Pixels de l'image.
    pub size: (u32, u32),
}

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct SeaUniform {
    extent: [f32; 4],
    state: [f32; 4],
    wind: [f32; 4],
    white: [f32; 4],
    coast: [f32; 4],
    grids: [f32; 4],
    fan: [f32; 4],
    mesh: [f32; 4],
    look: [f32; 4],
    tiles: [[f32; 4]; 2],
    fine: [f32; 4],
    sheets: [[[f32; 4]; 3]; LEVELS],
    waves: [[[f32; 4]; 3]; ACTIVE],
    ripples: [[f32; 4]; TILES.len() * RIPPLES],
}

/// Côte envoyée à la carte graphique : l'effet du fond sur chaque vague affichée.
struct CoastMaps {
    coast: Arc<Coast>,
    bed: wgpu::TextureView,
    bends: wgpu::Texture,
    turns: wgpu::Texture,
    /// Vague de chaque couche.
    layers: Vec<Option<u16>>,
}

/// Nappe déjà calculée, que l'image suivante peut reprendre.
#[derive(Debug, Clone, Copy)]
struct KeptSheet {
    /// Coin, dans le monde.
    corner: DVec2,
    /// Instant de ses vagues (s).
    time: f32,
    /// Hauteur significative de la mer à cet instant (m).
    height: f32,
    /// `place` et `lost` de la nappe dans l'uniforme.
    rows: [[f32; 4]; 2],
    /// Carreaux déjà calculés : un bit par colonne, rangée par rangée.
    made: [u32; ROWS],
}

/// Ce qu'une mer garde d'une image à l'autre.
pub(crate) struct SeaItem {
    uniform: wgpu::Buffer,
    side: u32,
    surfaces: Vec<wgpu::TextureView>,
    lips: Vec<wgpu::TextureView>,
    ripples: Vec<wgpu::TextureView>,
    sheets_all: wgpu::TextureView,
    lips_all: wgpu::TextureView,
    ripples_all: wgpu::TextureView,
    maps: Option<CoastMaps>,
    /// Pour l'éventail éclairé d'un coup, puis pour l'éventail seul.
    draw_group: [wgpu::BindGroup; 2],
    shown_group: Option<wgpu::BindGroup>,
    sheet_group: wgpu::BindGroup,
    /// Carreaux à calculer, nappe après nappe, et combien dans chacune.
    tiles: wgpu::Buffer,
    counts: [u32; LEVELS],
    /// Nappes à reprendre, et celles que cette image complète sans les effacer.
    kept: [Option<KeptSheet>; LEVELS],
    more: [bool; LEVELS],
    /// Triangles de l'éventail.
    indices: u32,
}

pub(crate) struct SeaRenderer {
    /// Éventail éclairé d'un coup (MSAA), éventail seul, éclairage seul.
    pub draw_layout: wgpu::BindGroupLayout,
    pub spot_layout: wgpu::BindGroupLayout,
    pub shown_layout: wgpu::BindGroupLayout,
    sheet_layout: wgpu::BindGroupLayout,
    sheets: Later<RenderPipeline>,
    tiles: Later<RenderPipeline>,
    /// Point de l'eau que montre chaque pixel, et sa taille.
    spots: Option<((u32, u32), wgpu::TextureView)>,
    edge: wgpu::Sampler,
    wrap: wgpu::Sampler,
    no_bed: wgpu::TextureView,
    no_paths: wgpu::TextureView,
    fan: Option<((u32, u32), wgpu::Buffer)>,
    ripples: Vec<Ripple>,
    pub items: Vec<SeaItem>,
}

/// Écarts types dépassés par la part `part` d'une loi normale (Hastings, 1955 ; à 0,005 près).
fn rare(part: f32) -> f32 {
    let t = (-2.0 * part.clamp(1e-12, 0.5).ln()).sqrt();
    t - (2.30753 + 0.27061 * t) / (1.0 + 0.99229 * t + 0.04481 * t * t)
}

/// Une ride du motif.
#[derive(Clone, Copy)]
struct Ripple {
    number: Vec2,
    omega: f32,
    phase: f32,
    /// Écart d'angle avec le vent accepté : son énergie suit cos².
    toward: Vec2,
}

fn texture_entry(
    binding: u32,
    visibility: wgpu::ShaderStages,
    view_dimension: wgpu::TextureViewDimension,
) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension,
            multisampled: false,
        },
        count: None,
    }
}

fn uniform_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn sampler_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
        count: None,
    }
}

/// Un carreau par instance.
const TILE_LAYOUT: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
    array_stride: 4,
    step_mode: wgpu::VertexStepMode::Instance,
    attributes: &wgpu::vertex_attr_array![0 => Uint32],
};

/// Shader des nappes.
pub(crate) fn sheets_source() -> String {
    [
        "const PI: f32 = 3.14159265;",
        include_str!("sea_data.wgsl"),
        include_str!("sea_sheets.wgsl"),
    ]
    .join("\n")
}

fn array_texture(
    device: &wgpu::Device,
    label: &str,
    (width, height, layers): (u32, u32, u32),
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: width.max(1),
            height: height.max(1),
            depth_or_array_layers: layers,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | usage,
        view_formats: &[],
    })
}

fn whole(texture: &wgpu::Texture) -> wgpu::TextureView {
    texture.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        ..Default::default()
    })
}

fn write_layer(
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    layer: u32,
    size: [u32; 2],
    data: &[u8],
) {
    let bytes = data.len() as u32 / size[1].max(1);
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d {
                x: 0,
                y: 0,
                z: layer,
            },
            aspect: wgpu::TextureAspect::All,
        },
        data,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(bytes),
            rows_per_image: Some(size[1]),
        },
        wgpu::Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: 1,
        },
    );
}

/// Suite de nombres de [0, 1[ toujours la même.
fn draw(n: u32) -> f32 {
    let mut x = n.wrapping_mul(0x9E37_79B9) ^ 0x51DE_5EA5;
    x = (x ^ (x >> 16)).wrapping_mul(0x85EB_CA6B);
    x = (x ^ (x >> 13)).wrapping_mul(0xC2B2_AE35);
    (x ^ (x >> 16)) as f32 / 4_294_967_296.0
}

/// Rides de tous les motifs : toutes les directions, le vent choisit leur force.
fn ripple_stock() -> Vec<Ripple> {
    let mut stock = Vec::with_capacity(TILES.len() * RIPPLES);
    for (tile, (side, (short, long))) in TILES.into_iter().zip(BANDS).enumerate() {
        for i in 0..RIPPLES {
            let n = (tile * RIPPLES + i) as u32;
            let length = short * (long / short).powf((i as f32 + draw(3 * n)) / RIPPLES as f32);
            let angle = TAU * ((i * 13 % RIPPLES) as f32 + draw(3 * n + 1)) / RIPPLES as f32;
            // Un nombre entier de vagues dans le motif : il se raccorde à lui-même.
            let step = TAU / side;
            let wanted = Vec2::from_angle(angle) * (TAU / length) / step;
            let whole = wanted.round();
            let whole = if whole == Vec2::ZERO { Vec2::X } else { whole };
            let number = whole * step;
            let k = number.length();
            stock.push(Ripple {
                number,
                // Pesanteur et tension de surface (0,073 N/m).
                omega: (9.81 * k + 7.3e-5 * k * k * k).sqrt(),
                phase: TAU * draw(3 * n + 2),
                toward: number / k,
            });
        }
    }
    stock
}

/// Variance des pentes de chaque motif, puis des rides plus fines encore. Cox et Munk (1954)
/// donnent le total ; ce que les vagues de `se_sea` portent déjà, jusqu'à la longueur `shortest`,
/// en est retiré. Le reste se partage également entre les échelles.
fn ripple_slopes(wind: f32, carried: f32, shortest: f32) -> ([f32; 4], f32) {
    // Sous 2 m/s, le vent ne ride plus l'eau.
    let total = (0.003 + 0.00512 * wind) * ((wind - 0.5) / 1.5).clamp(0.0, 1.0);
    let left = (total - carried).max(0.15 * total);
    let longest = shortest.clamp(1.0, BANDS[0].1);
    let whole = (longest / SHORTEST).ln();
    let mut top = longest;
    let bands = BANDS.map(|(short, long)| {
        // Les motifs se recouvrent un peu : chaque échelle ne compte qu'une fois.
        let high = long.min(top);
        let part = (high / short).ln().max(0.0);
        top = top.min(short);
        left * part / whole
    });
    (bands, (left - bands.iter().sum::<f32>()).max(0.0))
}

impl SeaRenderer {
    pub(crate) fn new(gpu: &GpuContext) -> Self {
        let device = &gpu.device;
        let both = wgpu::ShaderStages::VERTEX_FRAGMENT;
        let fragment = wgpu::ShaderStages::FRAGMENT;
        let array = wgpu::TextureViewDimension::D2Array;
        let flat = wgpu::TextureViewDimension::D2;
        let layout = |label, entries: &[wgpu::BindGroupLayoutEntry]| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(label),
                entries,
            })
        };
        // Un shader de fragments ne lit que seize images dans un navigateur : chaque passe ne
        // demande que les siennes.
        let common = [
            uniform_entry(0),
            uniform_entry(1),
            texture_entry(2, both, array),
            sampler_entry(4),
            sampler_entry(5),
        ];
        let bed = texture_entry(3, both, flat);
        let lips = texture_entry(6, wgpu::ShaderStages::VERTEX, array);
        let ripple_tiles = texture_entry(7, fragment, array);
        let spots = wgpu::BindGroupLayoutEntry {
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Uint,
                view_dimension: flat,
                multisampled: false,
            },
            ..texture_entry(8, fragment, flat)
        };
        let with = |label, more: &[wgpu::BindGroupLayoutEntry]| {
            layout(label, &[common.as_slice(), more].concat())
        };
        let draw_layout = with("se_render.sea_layout", &[bed, lips, ripple_tiles]);
        let spot_layout = with("se_render.sea_spot_layout", &[bed, lips]);
        let shown_layout = with("se_render.sea_shown_layout", &[ripple_tiles, spots]);
        let sheet_layout = layout(
            "se_render.sea_sheet_layout",
            &[
                uniform_entry(0),
                texture_entry(1, fragment, array),
                texture_entry(2, fragment, array),
                texture_entry(3, fragment, flat),
                sampler_entry(4),
            ],
        );
        let sheet_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("se_render.sea_sheets"),
                bind_group_layouts: &[Some(&sheet_layout)],
                immediate_size: 0,
            });
        let make = |label: &'static str,
                    (vs, fs): (&'static str, &'static str),
                    buffers: &'static [Option<wgpu::VertexBufferLayout<'static>>],
                    formats: &'static [wgpu::TextureFormat]| {
            let (device, layout) = (device.clone(), sheet_pipeline_layout.clone());
            Later::new(move || {
                let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("se_render.sea_sheets_shader"),
                    source: wgpu::ShaderSource::Wgsl(sheets_source().into()),
                });
                let targets: Vec<_> = formats.iter().map(|f| Some((*f).into())).collect();
                let parts = (&shader, vs, fs);
                pipeline(
                    &device,
                    (label, &layout, buffers),
                    parts,
                    &targets,
                    (None, None, 1),
                )
            })
        };
        let sheets = make(
            "se_render.sea_sheets",
            ("vs_sheet", "fs_sheet"),
            &[Some(TILE_LAYOUT)],
            &[SHEET_FORMAT, SHEET_FORMAT],
        );
        let tiles = make(
            "se_render.sea_ripples",
            ("vs_ripples", "fs_ripples"),
            &[],
            &[RIPPLE_FORMAT; TILES.len()],
        );
        let sampler = |label, mode| {
            device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some(label),
                address_mode_u: mode,
                address_mode_v: mode,
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            })
        };
        let none = |label| {
            let copy = wgpu::TextureUsages::COPY_DST;
            array_texture(device, label, (1, 1, 1), SHEET_FORMAT, copy)
        };
        Self {
            draw_layout,
            spot_layout,
            shown_layout,
            sheet_layout,
            sheets,
            tiles,
            spots: None,
            edge: sampler("se_render.sea_edge", wgpu::AddressMode::ClampToEdge),
            wrap: sampler("se_render.sea_wrap", wgpu::AddressMode::Repeat),
            no_bed: none("se_render.sea_no_bed").create_view(&Default::default()),
            no_paths: whole(&none("se_render.sea_no_paths")),
            fan: None,
            ripples: ripple_stock(),
            items: Vec::new(),
        }
    }

    /// Pipelines des nappes et des rides.
    pub(crate) fn slots(&self) -> [&Later<RenderPipeline>; 2] {
        [&self.sheets, &self.tiles]
    }

    pub(crate) fn ready(&self) -> bool {
        self.slots().iter().all(|slot| slot.ready())
    }

    /// Prépare la mer de rang `index` ; `liquid` : uniforme de son étendue.
    pub(crate) fn prepare(
        &mut self,
        gpu: &GpuContext,
        index: usize,
        water: &WaterSurface,
        eye: &SeaEye,
        liquid: &wgpu::Buffer,
    ) {
        let Some(view) = water.living_sea() else {
            return;
        };
        if self
            .spots
            .as_ref()
            .is_none_or(|(size, _)| *size != eye.size)
        {
            let target = wgpu::TextureUsages::RENDER_ATTACHMENT;
            let (w, h) = eye.size;
            let spots = array_texture(
                &gpu.device,
                "se_render.sea_spots",
                (w, h, 1),
                SPOT_FORMAT,
                target,
            );
            self.spots = Some((eye.size, spots.create_view(&Default::default())));
            for item in &mut self.items {
                item.shown_group = None;
            }
        }
        let rays = (eye.side * 3 / 4).max(96);
        let rings = (eye.side * 5 / 8).max(96);
        if self
            .fan
            .as_ref()
            .is_none_or(|(known, _)| *known != (rays, rings))
        {
            self.fan = Some(((rays, rings), fan_indices(&gpu.device, rays, rings)));
        }
        // Sortie de la liste le temps de la régler.
        let mut items = std::mem::take(&mut self.items);
        while items.len() <= index {
            items.push(self.item(gpu, eye.side, liquid));
        }
        let item = &mut items[index];
        if item.side != eye.side {
            *item = self.item(gpu, eye.side, liquid);
        }
        item.indices = rays * rings * 6;
        let rows = view.now.rows(DVec2::new(eye.origin.x, eye.origin.z));
        let layers = self.follow_coast(gpu, item, view, &rows, liquid);
        if !self.ready() {
            // Rien n'a encore été dessiné.
            item.kept = [None; LEVELS];
        }
        let mut uniform = self.uniform(
            view,
            (water.center, water.size),
            eye,
            &rows,
            &layers,
            (rays, rings),
        );
        item.more = keep_sheets(&mut item.kept, eye, &mut uniform);
        gpu.queue
            .write_buffer(&item.uniform, 0, bytemuck::bytes_of(&uniform));
        let wanted = wanted_tiles(eye, &uniform, water.crest());
        let (tiles, counts) = missing_tiles(&mut item.kept, wanted);
        gpu.queue
            .write_buffer(&item.tiles, 0, bytemuck::cast_slice(&tiles));
        item.counts = counts;
        if item.shown_group.is_none() {
            item.shown_group = self.shown_group(gpu, item, liquid);
        }
        self.items = items;
    }

    fn item(&self, gpu: &GpuContext, side: u32, liquid: &wgpu::Buffer) -> SeaItem {
        let uniform = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("se_render.sea"),
            size: std::mem::size_of::<SeaUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let tiles = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("se_render.sea_tiles"),
            size: u64::from((side / TILE).pow(2)) * LEVELS as u64 * 4,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let make = |label, side, layers: usize, format| {
            let target = wgpu::TextureUsages::RENDER_ATTACHMENT;
            array_texture(
                &gpu.device,
                label,
                (side, side, layers as u32),
                format,
                target,
            )
        };
        let single = |t: &wgpu::Texture| -> Vec<wgpu::TextureView> {
            (0..t.depth_or_array_layers())
                .map(|l| {
                    t.create_view(&wgpu::TextureViewDescriptor {
                        dimension: Some(wgpu::TextureViewDimension::D2),
                        base_array_layer: l,
                        array_layer_count: Some(1),
                        ..Default::default()
                    })
                })
                .collect()
        };
        let surface = make("se_render.sea_surface", side, LEVELS, SHEET_FORMAT);
        let lip = make("se_render.sea_lips", side, LEVELS, SHEET_FORMAT);
        let ripples = make(
            "se_render.sea_ripples",
            RIPPLE_SIDE,
            TILES.len(),
            RIPPLE_FORMAT,
        );
        let (sheets_all, lips_all, ripples_all) = (whole(&surface), whole(&lip), whole(&ripples));
        let targets = (&sheets_all, &lips_all, &ripples_all);
        let draw_group = self.draw_group(gpu, (liquid, &uniform), targets, &self.no_bed);
        let sheet_group = self.sheet_group(gpu, &uniform, None);
        SeaItem {
            draw_group,
            shown_group: None,
            sheet_group,
            uniform,
            side,
            surfaces: single(&surface),
            lips: single(&lip),
            ripples: single(&ripples),
            sheets_all,
            lips_all,
            ripples_all,
            tiles,
            counts: [0; LEVELS],
            kept: [None; LEVELS],
            more: [false; LEVELS],
            maps: None,
            indices: 0,
        }
    }

    fn draw_group(
        &self,
        gpu: &GpuContext,
        (liquid, sea): (&wgpu::Buffer, &wgpu::Buffer),
        (sheets, lips, ripples): (&wgpu::TextureView, &wgpu::TextureView, &wgpu::TextureView),
        bed: &wgpu::TextureView,
    ) -> [wgpu::BindGroup; 2] {
        let resources = [
            (0, liquid.as_entire_binding()),
            (1, sea.as_entire_binding()),
            (2, wgpu::BindingResource::TextureView(sheets)),
            (3, wgpu::BindingResource::TextureView(bed)),
            (4, wgpu::BindingResource::Sampler(&self.edge)),
            (5, wgpu::BindingResource::Sampler(&self.wrap)),
            (6, wgpu::BindingResource::TextureView(lips)),
            (7, wgpu::BindingResource::TextureView(ripples)),
        ];
        let spot = &resources[..resources.len() - 1];
        [
            group(&gpu.device, &self.draw_layout, &resources),
            group(&gpu.device, &self.spot_layout, spot),
        ]
    }

    fn shown_group(
        &self,
        gpu: &GpuContext,
        item: &SeaItem,
        liquid: &wgpu::Buffer,
    ) -> Option<wgpu::BindGroup> {
        let (_, spots) = self.spots.as_ref()?;
        let resources = [
            (0, liquid.as_entire_binding()),
            (1, item.uniform.as_entire_binding()),
            (2, wgpu::BindingResource::TextureView(&item.sheets_all)),
            (4, wgpu::BindingResource::Sampler(&self.edge)),
            (5, wgpu::BindingResource::Sampler(&self.wrap)),
            (7, wgpu::BindingResource::TextureView(&item.ripples_all)),
            (8, wgpu::BindingResource::TextureView(spots)),
        ];
        Some(group(&gpu.device, &self.shown_layout, &resources))
    }

    fn sheet_group(
        &self,
        gpu: &GpuContext,
        sea: &wgpu::Buffer,
        maps: Option<&CoastMaps>,
    ) -> wgpu::BindGroup {
        let views = maps.map(|m| (whole(&m.bends), whole(&m.turns), &m.bed));
        let (bends, turns, bed) = match &views {
            Some((b, t, d)) => (b, t, *d),
            None => (&self.no_paths, &self.no_paths, &self.no_bed),
        };
        let resources = [
            (0, sea.as_entire_binding()),
            (1, wgpu::BindingResource::TextureView(bends)),
            (2, wgpu::BindingResource::TextureView(turns)),
            (3, wgpu::BindingResource::TextureView(bed)),
            (4, wgpu::BindingResource::Sampler(&self.edge)),
        ];
        group(&gpu.device, &self.sheet_layout, &resources)
    }

    /// Envoie la carte de la côte, puis l'effet du fond sur les vagues nouvelles. Renvoie la
    /// couche de chaque vague.
    fn follow_coast(
        &self,
        gpu: &GpuContext,
        item: &mut SeaItem,
        view: &SeaView,
        rows: &[se_sea::Row],
        liquid: &wgpu::Buffer,
    ) -> Vec<usize> {
        let Some(coast) = &view.now.coast else {
            if item.maps.take().is_some() {
                item.kept = [None; LEVELS];
                let targets = (&item.sheets_all, &item.lips_all, &item.ripples_all);
                item.draw_group =
                    self.draw_group(gpu, (liquid, &item.uniform), targets, &self.no_bed);
                item.sheet_group = self.sheet_group(gpu, &item.uniform, None);
            }
            return vec![0; rows.len()];
        };
        if !(item.maps.as_ref()).is_some_and(|m| Arc::ptr_eq(&m.coast, coast)) {
            let maps = coast_maps(gpu, coast);
            let targets = (&item.sheets_all, &item.lips_all, &item.ripples_all);
            item.draw_group = self.draw_group(gpu, (liquid, &item.uniform), targets, &maps.bed);
            item.sheet_group = self.sheet_group(gpu, &item.uniform, Some(&maps));
            item.maps = Some(maps);
            item.kept = [None; LEVELS];
        }
        let Some(maps) = item.maps.as_mut() else {
            return vec![0; rows.len()];
        };
        // Une vague garde sa couche ; celles qui ont disparu laissent la leur.
        for layer in &mut maps.layers {
            if layer.is_some_and(|id| !rows.iter().any(|r| r.id == id)) {
                *layer = None;
            }
        }
        let mut layers = Vec::with_capacity(rows.len());
        let mut fresh = Vec::new();
        for row in rows {
            let known = maps.layers.iter().position(|l| *l == Some(row.id));
            let layer = known.or_else(|| {
                let free = maps.layers.iter().position(Option::is_none)?;
                maps.layers[free] = Some(row.id);
                fresh.push((free, row.slot));
                Some(free)
            });
            layers.push(layer.unwrap_or(0));
        }
        let (size, cell) = coast.paths_size();
        type Texels = (Vec<[u16; 2]>, Vec<[u16; 4]>);
        let made: Vec<Texels> =
            texels_of(&fresh, |slot| bend_texels(&coast.along(slot), size, cell));
        for ((layer, _), (bends, turns)) in fresh.iter().zip(&made) {
            let layer = *layer as u32;
            let texels = bytemuck::cast_slice(bends);
            write_layer(&gpu.queue, &maps.bends, layer, size, texels);
            let texels = bytemuck::cast_slice(turns);
            write_layer(&gpu.queue, &maps.turns, layer, size, texels);
        }
        layers
    }

    fn uniform(
        &self,
        view: &SeaView,
        (center, size): (Vec3, Vec2),
        eye: &SeaEye,
        rows: &[se_sea::Row],
        layers: &[usize],
        (rays, rings): (u32, u32),
    ) -> SeaUniform {
        let sea = &view.now;
        let late = eye.time - view.time;
        let origin = DVec2::new(eye.origin.x, eye.origin.z);
        let wind = sea.wind.length();
        let mut waves = [[[0.0; 4]; 3]; ACTIVE];
        let slope = |r: &se_sea::Row| 0.5 * (r.number.length() * r.amplitude).powi(2);
        for ((slot, row), layer) in waves.iter_mut().zip(rows).zip(layers) {
            let phase = (row.phase - row.omega * late).rem_euclid(TAU);
            let [a, b, c] = PAST.map(|t| Vec2::from_angle(row.omega * t));
            *slot = [
                [row.number.x, row.number.y, row.amplitude, phase],
                [*layer as f32, c.x, c.y, row.number.length().max(1e-5)],
                [a.x, a.y, b.x, b.y],
            ];
        }
        let energy: f32 = rows.iter().map(|r| r.amplitude * r.amplitude / 2.0).sum();
        let carried: f32 = rows.iter().map(slope).sum();
        let shortest = (rows.iter())
            .map(|r| TAU / r.number.length().max(1e-5))
            .fold(f32::MAX, f32::min);
        let (fine, finest) = ripple_slopes(wind, carried, shortest);
        let first = FINEST * 512.0 / eye.side as f32;
        let sheets = std::array::from_fn(|l| {
            let cell = first * (l as f32).exp2();
            // Posée sur les multiples de son pas dans le monde : elle ne frémit pas quand la
            // caméra avance.
            let step = f64::from(cell);
            let at = (origin + eye.at.xz().as_dvec2()) / step;
            let corner = (at.floor() - f64::from(eye.side) / 2.0) * step - origin;
            let kept = |r: &se_sea::Row| {
                let length = TAU / r.number.length().max(1e-5);
                let t = ((length / cell - 2.2) / 2.3).clamp(0.0, 1.0);
                (t * t * (3.0 - 2.0 * t)).powi(2)
            };
            let seen: f32 = rows
                .iter()
                .map(|r| kept(r) * r.amplitude * r.amplitude / 2.0)
                .sum();
            let lost: f32 = rows.iter().map(|r| (1.0 - kept(r)) * slope(r)).sum();
            let chop = if cell < CHOP_CELL { fine[0] } else { 0.0 };
            let curled = (carried - lost).max(0.0) + chop;
            // Rangées de la plus longue à la plus courte, à un cheveu près.
            let count = rows
                .iter()
                .rposition(|r| kept(r) > 0.0)
                .map_or(0, |i| i + 1);
            let whole = rows.iter().take_while(|r| kept(r) >= 1.0).count();
            [
                [corner.x as f32, corner.y as f32, cell, count as f32],
                [
                    lost,
                    (seen / energy.max(1e-12)).sqrt(),
                    curled.sqrt(),
                    (curled / (carried + fine[0]).max(1e-12)).sqrt(),
                ],
                [0.0, whole as f32, 0.0, 0.0],
            ]
        });
        let ripples = self.ripple_rows(sea.wind, fine, shortest, eye.time);
        let cover = whitecaps(wind);
        // Quatre instants marquent la mer de leur écume, dont les traces se recouvrent en partie :
        // chacun en couvre donc moins de la moitié.
        let tall = rare(0.45 * cover);
        let (coast, grids) = sea.coast.as_ref().map_or(([0.0; 4], [0.0; 4]), |c| {
            let (paths, cell) = c.paths_size();
            let ground = c.survey();
            let corner = (ground.origin - origin).as_vec2();
            (
                [corner.x, corner.y, cell, ground.cell],
                [paths[0], paths[1], ground.size[0], ground.size[1]].map(|n| n as f32),
            )
        });
        let height = (eye.at.y - center.y).abs();
        let (fan, step) = fan(eye, height, rings);
        let tile = |side: f32| origin.rem_euclid(DVec2::splat(f64::from(side))).as_vec2();
        let [a, b, c, d] = TILES.map(tile);
        SeaUniform {
            extent: [center.x, center.z, size.x / 2.0, size.y / 2.0],
            state: [center.y, sea.height, sea.length(), sea.middle],
            wind: [sea.wind.x, sea.wind.y, sea.toward.x, sea.toward.y],
            white: [tall, cover, eye.side as f32, eye.pixel],
            coast,
            grids,
            mesh: [
                rays as f32,
                rings as f32,
                step.max(fan[1] / rays as f32),
                finest,
            ],
            fan,
            look: [
                eye.turn,
                finest_level(shortest, first, sea.coast.is_some()),
                0.0,
                0.0,
            ],
            tiles: [[a.x, a.y, b.x, b.y], [c.x, c.y, d.x, d.y]],
            fine,
            sheets,
            waves,
            ripples,
        }
    }

    fn ripple_rows(
        &self,
        wind: Vec2,
        slopes: [f32; 4],
        shortest: f32,
        time: f32,
    ) -> [[f32; 4]; TILES.len() * RIPPLES] {
        let ahead = wind.normalize_or(Vec2::X);
        let mut rows = [[0.0; 4]; TILES.len() * RIPPLES];
        for (tile, part) in self.ripples.chunks(RIPPLES).enumerate() {
            let share = |r: &Ripple| {
                let c = r.toward.dot(ahead);
                // Les vagues de la mer portent déjà les plus longues.
                let length = TAU / r.number.length();
                let left = ((1.4 * shortest.max(1.0) - length) / shortest.max(1.0)).clamp(0.0, 1.0);
                // Presque toutes vont avec le vent, mais aucune direction n'est absente.
                left * if c > 0.0 { c * c + 0.05 } else { 0.05 }
            };
            let total: f32 = part.iter().map(share).sum();
            for (i, r) in part.iter().enumerate() {
                let variance =
                    slopes.get(tile).copied().unwrap_or(0.0) * share(r) / total.max(1e-6);
                let height = (2.0 * variance).sqrt() / r.number.length();
                let phase = (r.phase - r.omega * time).rem_euclid(TAU);
                if let Some(row) = rows.get_mut(tile * RIPPLES + i) {
                    *row = [r.number.x, r.number.y, height, phase];
                }
            }
        }
        rows
    }

    /// Calcule les nappes de toutes les mers, là où l'image les lira.
    pub(crate) fn draw_sheets(&self, encoder: &mut wgpu::CommandEncoder) {
        for item in &self.items {
            let mut first = 0;
            let targets = item.surfaces.iter().zip(&item.lips);
            for (((surface, lip), count), more) in targets.zip(item.counts).zip(item.more) {
                let tiles = first..first + count;
                first += count;
                if tiles.is_empty() {
                    continue;
                }
                let mut pass = sheet_pass(encoder, &[surface, lip], more);
                pass.set_pipeline(self.sheets.get());
                pass.set_bind_group(0, &item.sheet_group, &[]);
                pass.set_vertex_buffer(0, item.tiles.slice(..));
                pass.draw(0..6, tiles);
            }
            // Les quatre motifs d'un coup : la carte graphique attend la fin de chaque passe.
            let motifs: Vec<_> = item.ripples.iter().collect();
            let mut pass = sheet_pass(encoder, &motifs, false);
            pass.set_pipeline(self.tiles.get());
            pass.set_bind_group(0, &item.sheet_group, &[]);
            pass.draw(0..3, 0..1);
        }
    }

    /// Dessine et éclaire d'un coup la mer de rang `index` ; le reste des groupes est déjà en
    /// place.
    pub(crate) fn draw(&self, pass: &mut wgpu::RenderPass<'_>, index: usize) {
        if let Some(item) = self.items.get(index) {
            pass.set_bind_group(1, &item.draw_group[0], &[]);
            self.draw_fan(pass, item);
        }
    }

    fn draw_fan(&self, pass: &mut wgpu::RenderPass<'_>, item: &SeaItem) {
        if let Some((_, fan)) = &self.fan {
            pass.set_index_buffer(fan.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..item.indices, 0, 0..1);
        }
    }

    /// Note quel point de la mer de rang `index` chaque pixel montre, et sa profondeur.
    pub(crate) fn draw_spots(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        depth: &wgpu::TextureView,
        pipeline: &RenderPipeline,
        shared: &wgpu::BindGroup,
        index: usize,
    ) {
        let (Some(item), Some((_, spots))) = (self.items.get(index), &self.spots) else {
            return;
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("se_render.sea_spot_pass"),
            color_attachments: &[Some(cleared(spots))],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, shared, &[]);
        pass.set_bind_group(1, &item.draw_group[1], &[]);
        self.draw_fan(&mut pass, item);
    }

    /// Éclaire ce que [`Self::draw_spots`] vient de noter ; le reste des groupes est déjà en place.
    pub(crate) fn draw_shown(&self, pass: &mut wgpu::RenderPass<'_>, index: usize) {
        if let Some(group) = self.items.get(index).and_then(|i| i.shown_group.as_ref()) {
            pass.set_bind_group(1, group, &[]);
            pass.draw(0..3, 0..1);
        }
    }
}

fn cleared(view: &wgpu::TextureView) -> wgpu::RenderPassColorAttachment<'_> {
    wgpu::RenderPassColorAttachment {
        view,
        depth_slice: None,
        resolve_target: None,
        ops: wgpu::Operations {
            load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
            store: wgpu::StoreOp::Store,
        },
    }
}

/// Rang de la nappe la plus fine à calculer quand rien n'est plus court que `shortest` (m) : seize
/// points par vague, sans dépasser la taille d'une tache d'écume. Près d'une côte, les vagues se
/// serrent et les rouleaux ont besoin de toutes les nappes.
fn finest_level(shortest: f32, first: f32, coast: bool) -> f32 {
    if coast {
        return 0.0;
    }
    ((shortest / 16.0).min(FOAM_CELL) / first)
        .log2()
        .floor()
        .clamp(0.0, LEVELS as f32 - 2.0)
}

/// Temps (s) pendant lequel une nappe lue à `far` mètres au moins montre encore la même mer : ses
/// vagues montent de moins d'un demi-pixel et avancent de moins de quatre. Jamais plus d'un quart
/// de seconde : leur lumière change aussi.
fn sheet_life(far: f32, pixel: f32, [_, height, length, middle]: [f32; 4]) -> f32 {
    let seen = far * pixel;
    let rising = 0.375 * height * middle;
    let marching = length * middle / TAU;
    (0.5 * seen / rising.max(1e-3))
        .min(4.0 * seen / marching.max(1e-3))
        .min(0.25)
}

/// Reprend les nappes de l'image précédente qui valent encore pour celle-ci, à leur place et à leur
/// instant ; les autres sont à refaire. Renvoie celles qui sont reprises.
fn keep_sheets(
    kept: &mut [Option<KeptSheet>; LEVELS],
    eye: &SeaEye,
    sea: &mut SeaUniform,
) -> [bool; LEVELS] {
    let origin = DVec2::new(eye.origin.x, eye.origin.z);
    let camera = origin + eye.at.xz().as_dvec2();
    let above = (eye.at.y - sea.state[0]).abs();
    let (state, finest) = (sea.state, sea.look[1]);
    std::array::from_fn(|l| {
        let sheet = &mut sea.sheets[l];
        let cell = sheet[0][2];
        let half = 0.5 * eye.side as f32 * cell;
        // Aucun point plus proche ne lit cette nappe : `sheet_level` prend la plus fine d'abord.
        let nearest = if l as f32 <= finest { 0.0 } else { 0.42 * half };
        let life = sheet_life(nearest.hypot(above), eye.pixel, state);
        if let Some(old) = &kept[l] {
            let age = eye.time - old.time;
            let moved = (old.corner + f64::from(half) - camera).abs().max_element();
            let same = old.rows[0][2] == cell && (old.height - state[1]).abs() < 0.01 * state[1];
            // Une nappe est lue jusqu'à 84 % de sa demi-largeur : la caméra peut s'écarter un peu.
            if same && age >= 0.0 && age <= life && moved < 0.08 * f64::from(half) {
                *sheet = [old.rows[0], old.rows[1], [age, sheet[2][1], 0.0, 0.0]];
                let corner = (old.corner - origin).as_vec2();
                sheet[0][0] = corner.x;
                sheet[0][1] = corner.y;
                return true;
            }
        }
        kept[l] = Some(KeptSheet {
            corner: origin + DVec2::new(f64::from(sheet[0][0]), f64::from(sheet[0][1])),
            time: eye.time,
            height: state[1],
            rows: [sheet[0], sheet[1]],
            made: [0; ROWS],
        });
        false
    })
}

/// Parmi les carreaux que l'image lira, ceux qui ne sont pas encore calculés ; ils le sont ensuite.
fn missing_tiles(
    kept: &mut [Option<KeptSheet>; LEVELS],
    (mut tiles, _): (Vec<u32>, [u32; LEVELS]),
) -> (Vec<u32>, [u32; LEVELS]) {
    let mut counts = [0; LEVELS];
    tiles.retain(|tile| {
        let level = (tile >> 16) as usize;
        let row = kept
            .get_mut(level)
            .and_then(Option::as_mut)
            .and_then(|sheet| sheet.made.get_mut((tile >> 8 & 255) as usize));
        let bit = 1 << (tile & 31);
        let new = row.is_none_or(|row| {
            let new = *row & bit == 0;
            *row |= bit;
            new
        });
        counts[level] += u32::from(new);
        new
    });
    (tiles, counts)
}

fn sheet_pass<'e>(
    encoder: &'e mut wgpu::CommandEncoder,
    views: &[&wgpu::TextureView],
    more: bool,
) -> wgpu::RenderPass<'e> {
    let target = |view| {
        let mut target = cleared(view);
        if more {
            target.ops.load = wgpu::LoadOp::Load;
        }
        Some(target)
    };
    let targets: Vec<_> = views.iter().map(|v| target(v)).collect();
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("se_render.sea_sheet_pass"),
        color_attachments: &targets,
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    })
}

/// Carreaux que l'image lira, nappe après nappe, et combien dans chacune : ceux dont l'eau peut
/// être à l'écran et que `sheet_level` (`sea.wgsl`) choisira. `crest` : hauteur qu'aucune vague ne
/// dépasse (m).
fn wanted_tiles(eye: &SeaEye, sea: &SeaUniform, crest: f32) -> (Vec<u32>, [u32; LEVELS]) {
    let frustum = Frustum::from_view_proj(eye.view_proj);
    let camera = eye.at.xz();
    let level_y = sea.state[0];
    let first = sea.sheets[0][0][2];
    let high = (eye.at.y - level_y).abs().max(0.3);
    let rank = |step: f32| (step.max(1e-4) / first).log2();
    let by_place = |away: f32| (away.max(1e-3) / (0.42 * eye.side as f32 * first)).log2();
    let (finest, last) = (sea.look[1], LEVELS as f32 - 1.001);
    let mut tiles = Vec::new();
    let counts = std::array::from_fn(|l| {
        let [x, y, cell, _] = sea.sheets[l][0];
        let half = 0.5 * TILE as f32 * cell;
        let before = tiles.len();
        for row in 0..eye.side / TILE {
            for column in 0..eye.side / TILE {
                let at = Vec2::new(column as f32, row as f32) * 2.0 + 1.0;
                let middle = Vec2::new(x, y) + at * half;
                // Une lecture entre deux carreaux prend aux deux.
                let reach = half + cell;
                let away = (middle - camera).abs();
                let nearest = (away - reach).max(Vec2::ZERO);
                let farthest = away + reach;
                let far = farthest.length();
                // Le pas de l'éventail, puis la taille d'un pixel sur l'eau, au plus.
                let mesh = |d: f32| sea.mesh[2] * d.max(sea.fan[2]);
                let slant = far.hypot(eye.at.y - level_y) + crest;
                let pixel = 0.6 * 3.0 * slant * (slant / high).max(1.0) * eye.pixel;
                let low = by_place(nearest.max_element()).clamp(finest, last).floor();
                let top = by_place(farthest.max_element())
                    .max(rank(mesh(far)))
                    .max(rank(pixel))
                    .clamp(finest, last)
                    .ceil();
                if (l as f32) < low || l as f32 > top {
                    continue;
                }
                // Un sommet juste hors du cadre porte encore un triangle qui y entre, et une
                // lèvre avance plus loin que sa place.
                let wide = reach + 2.0 * mesh(far) + crest;
                let center = Vec3::new(middle.x, level_y, middle.y);
                let half = Vec3::new(wide, crest + 0.02 * far, wide);
                if frustum.aabb(center, half) != Side::Outside {
                    tiles.push(column | (row << 8) | ((l as u32) << 16));
                }
            }
        }
        (tiles.len() - before) as u32
    });
    (tiles, counts)
}

fn group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    resources: &[(u32, wgpu::BindingResource<'_>)],
) -> wgpu::BindGroup {
    let entries: Vec<_> = resources
        .iter()
        .map(|(binding, resource)| wgpu::BindGroupEntry {
            binding: *binding,
            resource: resource.clone(),
        })
        .collect();
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("se_render.sea_group"),
        layout,
        entries: &entries,
    })
}

fn coast_maps(gpu: &GpuContext, coast: &Arc<Coast>) -> CoastMaps {
    let copy = wgpu::TextureUsages::COPY_DST;
    let ground = coast.survey();
    let bed = array_texture(
        &gpu.device,
        "se_render.sea_bed",
        (ground.size[0], ground.size[1], 1),
        wgpu::TextureFormat::Rg16Float,
        copy,
    );
    let texels: Vec<[u16; 2]> = (ground.depth.iter().zip(coast.slopes()))
        .map(|(d, s)| [to_half(*d), to_half(*s)])
        .collect();
    write_layer(
        &gpu.queue,
        &bed,
        0,
        ground.size,
        bytemuck::cast_slice(&texels),
    );
    let (size, _) = coast.paths_size();
    let paths = |label, format| {
        let size = (size[0], size[1], ACTIVE as u32);
        array_texture(&gpu.device, label, size, format, copy)
    };
    CoastMaps {
        coast: coast.clone(),
        bed: bed.create_view(&Default::default()),
        bends: paths("se_render.sea_bends", wgpu::TextureFormat::Rg16Float),
        turns: paths("se_render.sea_turns", SHEET_FORMAT),
        layers: vec![None; ACTIVE],
    }
}

/// `f` sur chaque vague, en parallèle là où il y a des fils : un vent qui tourne en amène
/// plusieurs dans la même image.
#[cfg(not(target_arch = "wasm32"))]
fn texels_of<T: Send>(fresh: &[(usize, Slot)], f: impl Fn(Slot) -> T + Sync) -> Vec<T> {
    use rayon::prelude::*;
    fresh.par_iter().map(|(_, slot)| f(*slot)).collect()
}

/// Navigateur : comme l'autre, l'une après l'autre.
#[cfg(target_arch = "wasm32")]
fn texels_of<T>(fresh: &[(usize, Slot)], f: impl Fn(Slot) -> T) -> Vec<T> {
    fresh.iter().map(|(_, slot)| f(*slot)).collect()
}

/// Retard en deux parts, pour garder un millième de radian sur des centaines ; pentes et
/// hauteur.
fn bend_texels(along: &[[f32; 2]], size: [u32; 2], cell: f32) -> (Vec<[u16; 2]>, Vec<[u16; 4]>) {
    let (w, h) = (size[0] as usize, size[1] as usize);
    let late = |x: usize, z: usize| along.get(z * w + x).map_or(0.0, |v| v[0]);
    let bends = along
        .iter()
        .map(|[late, _]| {
            let turns = (late / 8.0).round();
            [to_half(turns), to_half(late - 8.0 * turns)]
        })
        .collect();
    let mut turns = Vec::with_capacity(along.len());
    for z in 0..h {
        for x in 0..w {
            let slope = |a: f32, b: f32, steps: usize| (b - a) / (steps.max(1) as f32 * cell);
            let (x0, x1) = (x.saturating_sub(1), (x + 1).min(w - 1));
            let (z0, z1) = (z.saturating_sub(1), (z + 1).min(h - 1));
            let gain = along.get(z * w + x).map_or(1.0, |v| v[1]);
            turns.push([
                to_half(slope(late(x0, z), late(x1, z), x1 - x0)),
                to_half(slope(late(x, z0), late(x, z1), z1 - z0)),
                to_half(gain),
                0,
            ]);
        }
    }
    (bends, turns)
}

fn fan_indices(device: &wgpu::Device, rays: u32, rings: u32) -> wgpu::Buffer {
    use wgpu::util::DeviceExt as _;
    let mut indices = Vec::with_capacity((rays * rings * 6) as usize);
    for ring in 0..rings {
        for ray in 0..rays {
            let a = ring * (rays + 1) + ray;
            let b = a + rays + 1;
            indices.extend_from_slice(&[a, b, a + 1, a + 1, b, b + 1]);
        }
    }
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("se_render.sea_fan"),
        contents: bytemuck::cast_slice(&indices),
        usage: wgpu::BufferUsages::INDEX,
    })
}

/// Part de l'eau que voit la caméra : premier angle, ouverture, plus petite et plus grande
/// distance ; puis pas entre deux anneaux, en part de la distance.
fn fan(eye: &SeaEye, height: f32, rings: u32) -> ([f32; 4], f32) {
    let inverse = eye.view_proj.inverse();
    let ray = |x: f32, y: f32| {
        let p = inverse.project_point3(Vec3::new(x, y, 0.5));
        (p - eye.at).normalize_or(Vec3::NEG_Y)
    };
    let ahead = ray(0.0, 0.0);
    let corners = [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)].map(|(x, y)| ray(x, y));
    // Les vagues débordent : ce qui est juste hors du cadre peut y monter.
    let steep = corners
        .iter()
        .any(|c| c.xz().length() < 0.35 * c.y.abs() + 0.05);
    let nearest = (0.25 * height).clamp(0.25, 2000.0);
    let horizon = (2.0 * EARTH * (height + 15.0))
        .sqrt()
        .clamp(4000.0, 60_000.0);
    let step = (horizon / nearest).ln() / rings as f32;
    let flat = ahead.xz();
    if steep || flat.length() < 0.2 {
        return ([0.0, TAU, nearest, horizon], step);
    }
    let middle = flat.to_angle();
    let widest = corners
        .iter()
        .map(|c| flat.angle_to(c.xz()).abs())
        .fold(0.0, f32::max);
    let half = widest + 0.08;
    if half > 2.6 {
        return ([0.0, TAU, nearest, horizon], step);
    }
    // Sur les côtés, une lèvre ou une crête toute proche dépasse : l'éventail part d'un peu
    // derrière l'œil grâce au premier anneau.
    ([middle - half, 2.0 * half, nearest, horizon], step)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uniform_matches_the_shader() {
        let size = 12 * 16 + LEVELS * 48 + ACTIVE * 48 + TILES.len() * RIPPLES * 16;
        assert_eq!(std::mem::size_of::<SeaUniform>(), size);
        assert!(size <= 16 * 1024, "limite des navigateurs");
    }

    /// Refait le choix de nappe de `sea.wgsl` en des milliers de points de l'écran : chacun doit
    /// tomber dans un carreau calculé, et la plupart des carreaux sont laissés de côté.
    #[test]
    fn every_tile_the_picture_reads_is_made() {
        for (height, down) in [(1.7, 0.0), (9.0, -0.1), (60.0, -0.5), (400.0, -1.2)] {
            let camera = crate::Camera3d {
                position: Vec3::new(12.0, height, -7.0),
                target: Vec3::new(12.6, height + down, -6.2),
                far: 60_000.0,
                ..Default::default()
            };
            let size = (1920, 1080);
            let eye = SeaEye {
                at: camera.position,
                view_proj: camera.view_projection(16.0 / 9.0),
                origin: DVec3::ZERO,
                time: 0.0,
                side: 512,
                pixel: 2.0 * (0.5 * camera.fov_y).tan() / size.1 as f32,
                turn: 0.0,
                size,
            };
            let mut sea: SeaUniform = bytemuck::Zeroable::zeroed();
            let (fan, step) = fan(&eye, height, 320);
            sea.fan = fan;
            sea.mesh[2] = step.max(fan[1] / 384.0);
            for (l, sheet) in sea.sheets.iter_mut().enumerate() {
                let cell = FINEST * (l as f32).exp2();
                let corner = ((eye.at.xz() / cell).floor() - 256.0) * cell;
                sheet[0] = [corner.x, corner.y, cell, 96.0];
            }
            let (tiles, counts) = wanted_tiles(&eye, &sea, 4.0);
            let made: std::collections::HashSet<u32> = tiles.iter().copied().collect();
            assert_eq!(counts.iter().sum::<u32>() as usize, tiles.len());
            println!("{height} m : {} carreaux sur {}", tiles.len(), 256 * LEVELS);
            assert!(tiles.len() < 256 * LEVELS / 2, "{height} m");
            let inverse = eye.view_proj.inverse();
            for i in 0..40_000u32 {
                let ndc = Vec2::new(draw(2 * i), draw(2 * i + 1)) * 2.0 - 1.0;
                let ray = inverse.project_point3(ndc.extend(0.5)) - eye.at;
                let water = 3.0 * (draw(i) - 0.5);
                let t = (water - eye.at.y) / ray.y;
                if t.is_nan() || t <= 0.0 {
                    continue;
                }
                let p = eye.at.xz() + ray.xz() * t;
                let away = (p - eye.at.xz()).abs();
                let flat = away.length();
                let whole = (ray * t).length();
                let most = 3.0 * whole * (whole / height).max(1.0) * eye.pixel;
                // De la vague vue de face à la plus rasante, puis le sommet de l'éventail.
                let steps = [whole * eye.pixel, most].map(|pixel| 0.6 * pixel);
                for step in [steps[0], steps[1], sea.mesh[2] * flat.max(sea.fan[2])] {
                    let place = away.max_element().max(1e-3) / (0.42 * 512.0 * FINEST);
                    let level = place.max(step.max(1e-4) / FINEST).log2();
                    let level = level.clamp(sea.look[1], LEVELS as f32 - 1.001);
                    // Entre deux nappes, l'image lit les deux.
                    for l in [level.floor() as usize, level.ceil() as usize] {
                        let [x, y, cell, _] = sea.sheets[l][0];
                        let texel = (p - Vec2::new(x, y)) / cell - 0.5;
                        for near in [Vec2::ZERO, Vec2::X, Vec2::Y, Vec2::ONE] {
                            let at = (texel + near).floor();
                            if at.min_element() < 0.0 || at.max_element() > 511.0 {
                                continue;
                            }
                            let tile = (at / TILE as f32).as_uvec2();
                            let key = tile.x | (tile.y << 8) | ((l as u32) << 16);
                            assert!(made.contains(&key), "{height} m, {p}, nappe {l}, {tile}");
                        }
                    }
                }
            }
        }
    }

    /// Une caméra qui avance reprend la plupart des carreaux ; un saut, une autre mer ou une pause
    /// font ce qu'on attend d'eux.
    #[test]
    fn far_sheets_serve_several_pictures() {
        let camera = crate::Camera3d {
            position: Vec3::new(0.0, 9.0, 0.0),
            target: Vec3::new(10.0, 8.0, 0.0),
            far: 60_000.0,
            ..Default::default()
        };
        let mut kept = [None; LEVELS];
        let mut picture = |time: f32, moved: f64, height: f32| {
            let eye = SeaEye {
                at: camera.position,
                view_proj: camera.view_projection(16.0 / 9.0),
                origin: DVec3::new(moved, 0.0, 0.0),
                time,
                side: 512,
                pixel: 2.0 * (0.5 * camera.fov_y).tan() / 1080.0,
                turn: 0.0,
                size: (1920, 1080),
            };
            let mut sea: SeaUniform = bytemuck::Zeroable::zeroed();
            let (fan, step) = fan(&eye, 9.0, 320);
            sea.fan = fan;
            sea.mesh[2] = step.max(fan[1] / 384.0);
            sea.state = [0.0, height, 196.0, 0.65];
            sea.look[1] = finest_level(18.0, FINEST, false);
            for (l, sheet) in sea.sheets.iter_mut().enumerate() {
                let cell = FINEST * (l as f32).exp2();
                let step = f64::from(cell);
                let corner = ((moved / step).floor() - 256.0) * step - moved;
                sheet[0] = [corner as f32, -256.0 * cell, cell, 96.0];
            }
            keep_sheets(&mut kept, &eye, &mut sea);
            let wanted = wanted_tiles(&eye, &sea, 4.0);
            let all = wanted.0.len();
            let (new, _) = missing_tiles(&mut kept, wanted);
            for sheet in &sea.sheets {
                let half = 256.0 * sheet[0][2];
                assert!((sheet[0][0] + half).abs() < 0.09 * half, "nappe décalée");
                assert!((0.0..=0.25).contains(&sheet[2][0]));
            }
            (new.len(), all)
        };
        let (first, all) = picture(0.0, 0.0, 5.0);
        assert_eq!(first, all);
        assert_eq!(picture(0.0, 0.0, 5.0).0, 0, "en pause, rien à refaire");
        let (mut made, mut read) = (0, 0);
        for i in 1..120 {
            let t = i as f32 / 60.0;
            let (new, all) = picture(t, f64::from(t) * 15.0, 5.0);
            made += new;
            read += all;
        }
        println!("{made} carreaux calculés sur {read} lus");
        assert!(made * 2 < read);
        let (new, all) = picture(2.0, 5_000.0, 5.0);
        assert_eq!(new, all, "ailleurs");
        let (new, all) = picture(2.0, 5_000.0, 3.0);
        assert_eq!(new, all, "une autre mer");
    }

    #[test]
    fn ripples_fill_what_cox_and_munk_measured() {
        for wind in [3.0, 8.0, 14.0] {
            for shortest in [2.0, 6.0, 30.0] {
                let (bands, finest) = ripple_slopes(wind, 0.01, shortest);
                let sum = bands.iter().sum::<f32>() + finest;
                let total = 0.003 + 0.00512 * wind;
                assert!((sum + 0.01 - total).abs() < 1e-4, "{wind} {sum}");
            }
        }
        assert_eq!(ripple_slopes(0.0, 0.0, 6.0), ([0.0; 4], 0.0));
    }

    #[test]
    fn rare_crests_follow_the_normal_law() {
        for (part, expected) in [(0.1587, 1.0), (0.02275, 2.0), (0.00135, 3.0)] {
            assert!(
                (rare(part) - expected).abs() < 0.01,
                "{part} {}",
                rare(part)
            );
        }
    }

    #[test]
    fn a_ripple_tile_meets_itself() {
        for (i, r) in ripple_stock().iter().enumerate() {
            let side = TILES[i / RIPPLES];
            let turns = r.number * side / TAU;
            assert!((turns - turns.round()).length() < 1e-3);
        }
    }
}
