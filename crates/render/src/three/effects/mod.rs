//! Effets de la phase 23 : particules simulées sur le GPU, décals projetés, style de
//! l'image (toon, PS1, peint, contours).

mod obstacles;
mod veil;

use crate::three::pipelines::{ComputePipeline, RenderPipeline};
use std::collections::HashMap;

use glam::{Mat4, Vec3};

use super::budget::far_update_period;
use super::camera::Camera3d;
use super::post::{HDR_FORMAT, SceneWrite, scene_targets};
use crate::GpuContext;
use veil::Veil;

pub use obstacles::{
    GROUND_PATCH_SIDE, GroundPatch, MAX_EFFECT_OBSTACLES, Obstacle, ObstacleShape,
};
pub(crate) use obstacles::{ObstacleSet, obstacle_buffer};

const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// Emplacements d'uniformes par émetteur (pas de préchauffage ou de rattrapage + pas de
/// l'image).
const SLOTS: u64 = 128;
/// Pas de rattrapage le plus fin d'une gerbe (s).
const BURST_STEP: f32 = 1.0 / 60.0;
/// Particules triées par paquet (`LOCAL` de `particles_sort.wgsl`).
const SORT_LOCAL: u32 = 512;
/// Particules triées au plus.
const SORT_MAX: u32 = 1 << 20;
const SLOT_SIZE: u64 = 512;
/// Pas de simulation à la création d'un émetteur (l'effet est visible dès la 1ʳᵉ image).
const PREWARM_STEPS: u32 = 24;

/// Forme de la zone d'émission.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EmitterKind {
    /// Un point.
    #[default]
    Point,
    /// Boule.
    Sphere,
    /// Disque horizontal.
    Disk,
}

/// Paramètres d'un émetteur de particules.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ParticleParams {
    /// Émet de nouvelles particules.
    pub enabled: bool,
    /// Capacité (particules vivantes au plus).
    pub max_particles: u32,
    /// Particules par seconde.
    pub rate: f32,
    /// Durée de vie (min, max) en secondes.
    pub lifetime: [f32; 2],
    /// Vitesse initiale (min, max).
    pub speed: [f32; 2],
    /// Direction d'émission (repère de l'émetteur).
    pub direction: Vec3,
    /// Ouverture du cône en degrés.
    pub spread: f32,
    /// Accélération (monde).
    pub gravity: Vec3,
    /// Freinage.
    pub drag: f32,
    /// Vent (m/s) à la hauteur de l'émetteur : les particules prennent sa vitesse (phase 158).
    pub wind: Vec3,
    /// Vent (m/s) 8 m plus haut, pour la fumée qui monte.
    pub wind_above: Vec3,
    /// Tourbillons.
    pub turbulence: f32,
    /// Zone d'émission.
    pub shape: EmitterKind,
    /// Rayon de la zone.
    pub radius: f32,
    /// Taille (début, fin).
    pub size: [f32; 2],
    /// Couleur au début de la vie.
    pub color_start: [f32; 4],
    /// Couleur en fin de vie.
    pub color_end: [f32; 4],
    /// Intensité lumineuse.
    pub intensity: f32,
    /// Mélange additif (sinon transparence).
    pub additive: bool,
    /// Graine.
    pub seed: u32,
    /// Particules lancées d'un coup à l'instant `start` (gerbe d'étincelles, éclats).
    pub burst: u32,
    /// Instant de la gerbe (s, temps de la scène).
    pub start: f32,
    /// La gerbe recommence toutes les `repeat` secondes ; 0 : une seule fois.
    pub repeat: f32,
    /// Les particules touchent le décor ([`Obstacle`], [`GroundPatch`]).
    pub collide: bool,
    /// Part de la vitesse gardée à chaque rebond (0 à 1).
    pub bounce: f32,
    /// Frottement contre le décor (coefficient de Coulomb).
    pub friction: f32,
    /// Éclairée et ombrée par la scène (soleil, lampes, flammes) ; sinon la particule a sa
    /// propre couleur, comme une lueur.
    pub lit: bool,
    /// Traînée (s) : la particule s'étire sur le chemin parcouru pendant cette durée.
    pub streak: f32,
    /// Distance au décor (m) sur laquelle la particule s'efface au lieu d'être coupée net.
    pub soft: f32,
    /// Chemin (m, monde) parcouru par l'émetteur depuis l'image d'avant, vu de sa place : les
    /// particules d'une roue qui file naissent tout du long, pas en paquets.
    pub trail: Vec3,
    /// Bouffées nombreuses et presque transparentes (fumée, poussière, embruns) : réunies dans
    /// une couche à demi-définition, bien moins chère. Sans effet sur une lueur (`additive`).
    pub veil: bool,
}

impl Default for ParticleParams {
    fn default() -> Self {
        Self {
            enabled: true,
            max_particles: 2000,
            rate: 200.0,
            lifetime: [0.8, 1.6],
            speed: [0.5, 1.5],
            direction: Vec3::Y,
            spread: 25.0,
            gravity: Vec3::ZERO,
            drag: 0.0,
            wind: Vec3::ZERO,
            wind_above: Vec3::ZERO,
            turbulence: 0.0,
            shape: EmitterKind::Point,
            radius: 0.2,
            size: [0.25, 0.05],
            color_start: [1.0, 0.8, 0.4, 1.0],
            color_end: [0.8, 0.1, 0.0, 0.0],
            intensity: 1.0,
            additive: true,
            seed: 0,
            burst: 0,
            start: 0.0,
            repeat: 0.0,
            collide: false,
            bounce: 0.4,
            friction: 0.3,
            lit: false,
            streak: 0.0,
            soft: 0.0,
            trail: Vec3::ZERO,
            veil: false,
        }
    }
}

impl ParticleParams {
    /// Passe par la couche des voiles.
    fn veils(&self) -> bool {
        self.veil && !self.additive
    }

    /// Âge de la gerbe à l'instant `time` et numéro de la répétition ; `None` avant le départ.
    fn burst_age(&self, time: f32) -> Option<(f32, u32)> {
        let age = time - self.start;
        if self.burst == 0 || !age.is_finite() || age < 0.0 {
            return None;
        }
        if self.repeat > 0.05 {
            let cycle = (age / self.repeat).floor();
            return Some((age - cycle * self.repeat, cycle as u32));
        }
        Some((age, 0))
    }

    /// Distance que peut atteindre une particule (m).
    #[must_use]
    pub fn reach(&self) -> f32 {
        let life = self.lifetime[1].max(0.0);
        self.radius.max(0.0)
            + self.size[0].max(self.size[1]).max(0.0)
            + life * self.speed[1].abs()
            + 0.5 * life * life * (self.gravity.length() + self.turbulence.abs() * 0.3)
    }
}

/// Particules d'un émetteur, mesurées sur le GPU.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ParticleReport {
    /// Particules vivantes.
    pub alive: u32,
    /// Hauteur (monde, m) de la plus basse.
    pub lowest: f32,
    /// Hauteur de la plus haute.
    pub highest: f32,
    /// Distance de la plus éloignée à l'émetteur (m).
    pub farthest: f32,
    /// Remontent après avoir touché le décor (compte certain : sans rebond, aucune particule
    /// de cet âge ne monterait encore).
    pub rebounding: u32,
    /// Posées, immobiles.
    pub resting: u32,
}

/// Un émetteur dans l'image. `key` doit rester le même d'une image à l'autre (ex. l'ID de
/// l'entité) : les particules vivent sur le GPU entre deux images.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ParticleSystem {
    /// Identifiant stable.
    pub key: u64,
    /// Placement de l'émetteur (modèle → monde).
    pub transform: Mat4,
    /// Paramètres.
    pub params: ParticleParams,
}

/// Forme d'un décal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DecalKind {
    /// Rectangle.
    #[default]
    Square,
    /// Disque.
    Circle,
    /// Éclaboussure.
    Splat,
    /// Fissures.
    Cracks,
    /// Brûlure.
    Scorch,
    /// Trace de pneu : bande le long de Z, plus noire au bord des sculptures.
    Track,
}

/// Décal : boîte unité placée par `transform` (taille comprise), projetée vers −Y local.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DecalInstance {
    /// Boîte unité → monde.
    pub transform: Mat4,
    /// Couleur RGBA (A = opacité) ; mélange multiplicatif.
    pub color: [f32; 4],
    /// Forme.
    pub shape: DecalKind,
    /// Graine des formes irrégulières.
    pub seed: u32,
}

/// Style de l'image.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StyleMode {
    /// Rendu physique.
    #[default]
    Realistic,
    /// Aplats + contours.
    Toon,
    /// Rétro 32 bits.
    Ps1,
    /// Peinture (Kuwahara).
    Painted,
}

/// Réglages du style de l'image.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StyleSettings {
    /// Style.
    pub mode: StyleMode,
    /// Contours en pixels (0 = aucun).
    pub outline: f32,
    /// Couleur des contours.
    pub outline_color: [f32; 3],
    /// Gros pixels (PS1).
    pub pixel_size: u32,
    /// Niveaux par couleur.
    pub color_levels: u32,
    /// Rayon du pinceau (peint).
    pub brush: u32,
}

impl Default for StyleSettings {
    fn default() -> Self {
        Self {
            mode: StyleMode::Realistic,
            outline: 0.0,
            outline_color: [0.0; 3],
            pixel_size: 3,
            color_levels: 24,
            brush: 4,
        }
    }
}

impl StyleSettings {
    /// Le style demande une passe de post-traitement.
    #[must_use]
    pub fn is_active(&self) -> bool {
        self.mode != StyleMode::Realistic || self.outline > 0.0
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct EmitterUniform {
    transform: [[f32; 4]; 4],
    dir_spread: [f32; 4],
    gravity_drag: [f32; 4],
    life_speed: [f32; 4],
    shape: [f32; 4],
    size: [f32; 4],
    color_start: [f32; 4],
    color_end: [f32; 4],
    spawn: [u32; 4],
    time: [f32; 4],
    wind: [f32; 4],
    contact: [f32; 4],
    look: [f32; 4],
    trail: [f32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct CameraUniform {
    view_proj: [[f32; 4]; 4],
    right: [f32; 4],
    up: [f32; 4],
    eye: [f32; 4],
    target_size: [f32; 4],
    inv_view_proj: [[f32; 4]; 4],
}

/// `SortStep` de `particles_sort.wgsl`.
#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct SortStep {
    block: u32,
    mirror: u32,
    pad: [u32; 2],
}

/// Une passe du tri d'un émetteur.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SortPass {
    /// Trie chaque paquet de [`SORT_LOCAL`].
    Local,
    /// Pas entre paquets, réglages à l'emplacement donné.
    Wide(u32),
    /// Finit une fusion dans chaque paquet.
    Merge,
}

/// Passes qui trient `count` éléments (puissance de deux). Les pas entre paquets ne
/// dépendent pas de `count` : leurs réglages sont partagés par tous les émetteurs.
fn sort_passes(count: u32) -> (Vec<SortPass>, Vec<SortStep>) {
    let (mut passes, mut steps) = (vec![SortPass::Local], Vec::new());
    let mut block = SORT_LOCAL * 2;
    while block <= count {
        let mut half = block;
        while half > SORT_LOCAL {
            passes.push(SortPass::Wide(steps.len() as u32));
            steps.push(SortStep {
                block: half,
                mirror: u32::from(half == block),
                pad: [0; 2],
            });
            half /= 2;
        }
        passes.push(SortPass::Merge);
        block *= 2;
    }
    (passes, steps)
}

/// Lumières et profondeur de la scène lues par les effets.
pub(crate) struct SceneInputs<'a> {
    pub(crate) lights: &'a wgpu::Buffer,
    pub(crate) sun_shadows: &'a wgpu::TextureView,
    pub(crate) point_shadows: &'a wgpu::TextureView,
    pub(crate) depth: &'a wgpu::TextureView,
}

/// Ce que [`EffectsRenderer::prepare`] lit d'une image.
pub(crate) struct EffectsInput<'a> {
    pub(crate) camera: &'a Camera3d,
    pub(crate) view_proj: Mat4,
    pub(crate) size: (u32, u32),
    pub(crate) time: f32,
    /// Voir [`crate::Frame3d::drawn_light`].
    pub(crate) drawn_light: f32,
    /// `false` : image isolée, les gerbes repartent de leur départ.
    pub(crate) continuous: bool,
    pub(crate) particles: &'a [ParticleSystem],
    pub(crate) decals: &'a [DecalInstance],
    pub(crate) obstacles: &'a [Obstacle],
    pub(crate) grounds: &'a [GroundPatch],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct DecalSceneUniform {
    view_proj: [[f32; 4]; 4],
    inv_view_proj: [[f32; 4]; 4],
    size: [f32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct DecalGpu {
    model: [[f32; 4]; 4],
    inv_model: [[f32; 4]; 4],
    color: [f32; 4],
    info: [f32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct StyleUniform {
    params: [f32; 4],
    outline: [f32; 4],
    target: [f32; 4],
}

struct GpuEmitter {
    uniforms: wgpu::Buffer,
    particles: wgpu::Buffer,
    obstacles: wgpu::Buffer,
    obstacle_set: ObstacleSet,
    /// Tri du plus loin au plus près (particules transparentes).
    sort: Option<(wgpu::BindGroup, Vec<SortPass>, u32)>,
    /// Répétition de la gerbe en cours.
    cycle: Option<u32>,
    /// Plus rien à simuler ni à dessiner (gerbe finie).
    done: bool,
    sim_group: wgpu::BindGroup,
    draw_group: wgpu::BindGroup,
    capacity: u32,
    cursor: u32,
    accumulator: f32,
    last_time: f32,
    /// Emplacement d'uniforme lu par le dessin.
    draw_slot: u32,
    frame: u32,
    params: ParticleParams,
    /// Position de l'émetteur.
    center: Vec3,
    /// Phase 113 : déplacement de l'origine de l'image pas encore appliqué aux particules.
    shift: Vec3,
}

/// Pipelines du tri des particules.
struct SortPipelines {
    layout: wgpu::BindGroupLayout,
    keys: ComputePipeline,
    local: ComputePipeline,
    wide: ComputePipeline,
    merge: ComputePipeline,
    /// Réglages des pas entre paquets, un emplacement par pas.
    steps: wgpu::Buffer,
}

impl SortPipelines {
    fn new(gpu: &GpuContext) -> Self {
        let device = &gpu.device;
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render.particles_sort_layout"),
            entries: &[
                layout_entry(0, wgpu::ShaderStages::COMPUTE, uniform(true)),
                layout_entry(1, wgpu::ShaderStages::COMPUTE, storage(true)),
                layout_entry(2, wgpu::ShaderStages::COMPUTE, storage(false)),
                layout_entry(3, wgpu::ShaderStages::COMPUTE, uniform(false)),
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("se_render.particles_sort"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("se_render.particles_sort"),
            source: wgpu::ShaderSource::Wgsl(sort_source().into()),
        });
        let pipeline = |entry: &str| {
            crate::three::pipelines::compute(
                device,
                &wgpu::ComputePipelineDescriptor {
                    label: Some(entry),
                    layout: Some(&pipeline_layout),
                    module: &module,
                    entry_point: Some(entry),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    cache: None,
                },
            )
        };
        let (_, table) = sort_passes(SORT_MAX);
        let mut bytes = vec![0u8; table.len() * SLOT_SIZE as usize];
        for (step, slot) in table.iter().zip(bytes.chunks_mut(SLOT_SIZE as usize)) {
            slot[..16].copy_from_slice(bytemuck::bytes_of(step));
        }
        let steps = buffer(
            device,
            "se_render.particles_sort_steps",
            bytes.len() as u64,
            wgpu::BufferUsages::UNIFORM,
        );
        gpu.queue.write_buffer(&steps, 0, &bytes);
        Self {
            keys: pipeline("cs_keys"),
            local: pipeline("cs_sort_local"),
            wide: pipeline("cs_sort_wide"),
            merge: pipeline("cs_sort_merge"),
            layout,
            steps,
        }
    }

    fn run(
        &self,
        pass: &mut wgpu::ComputePass<'_>,
        (group, passes, count): &(wgpu::BindGroup, Vec<SortPass>, u32),
    ) {
        pass.set_bind_group(0, group, &[0]);
        pass.set_pipeline(&self.keys);
        pass.dispatch_workgroups(count.div_ceil(64), 1, 1);
        for step in passes {
            match step {
                SortPass::Local => pass.set_pipeline(&self.local),
                SortPass::Merge => pass.set_pipeline(&self.merge),
                SortPass::Wide(slot) => {
                    pass.set_bind_group(0, group, &[slot * SLOT_SIZE as u32]);
                    pass.set_pipeline(&self.wide);
                }
            }
            pass.dispatch_workgroups(count / SORT_LOCAL, 1, 1);
        }
    }
}

const PARTICLES_COMMON: &str = include_str!("particles_common.wgsl");

/// Sources WGSL des particules : simulation, tri, dessin (validées hors GPU par un test).
fn sim_source() -> String {
    let sim = include_str!("particles_sim.wgsl").replacen(
        "//#obstacles",
        include_str!("obstacles.wgsl"),
        1,
    );
    format!("{PARTICLES_COMMON}\n{sim}")
}

fn sort_source() -> String {
    format!(
        "{PARTICLES_COMMON}\n{}",
        include_str!("particles_sort.wgsl")
    )
}

fn draw_source() -> String {
    let draw = include_str!("particles_draw.wgsl").replacen("//#lights", &lights_source(), 1);
    format!(
        "{PARTICLES_COMMON}\n{draw}\n{}\n{}",
        include_str!("../vitrail/oit.wgsl"),
        format_args!(
            "{}\n{}",
            include_str!("particles_oit.wgsl"),
            include_str!("particles_veil.wgsl")
        )
    )
}

/// Rendu des particules, des décals et du style.
pub struct EffectsRenderer {
    sim_pipeline: ComputePipeline,
    sort_pipelines: SortPipelines,
    oit_pipeline: RenderPipeline,
    veil: Veil,
    scene_layout: wgpu::BindGroupLayout,
    shadow_sampler: wgpu::Sampler,
    /// Caméra, lumières et profondeur de l'image en cours.
    scene_group: Option<wgpu::BindGroup>,
    /// Les émetteurs transparents se mélangent entre eux.
    interleaved: bool,
    /// Pipelines de la passe tardive (particules, décals) par nombre d'échantillons MSAA.
    late: Vec<(u32, LatePipelines)>,
    draw_module: wgpu::ShaderModule,
    decal_module: wgpu::ShaderModule,
    draw_pipeline_layout: wgpu::PipelineLayout,
    decal_pipeline_layout: wgpu::PipelineLayout,
    sim_layout: wgpu::BindGroupLayout,
    draw_layout: wgpu::BindGroupLayout,
    camera_buffer: wgpu::Buffer,
    emitters: HashMap<u64, GpuEmitter>,
    order: Vec<u64>,
    decal_layout: wgpu::BindGroupLayout,
    decal_scene: wgpu::Buffer,
    decal_buffer: wgpu::Buffer,
    decal_capacity: usize,
    decal_count: u32,
    style_pipeline: RenderPipeline,
    style_layout: wgpu::BindGroupLayout,
    style_buffer: wgpu::Buffer,
    /// Phase 94 : distance au-delà de laquelle les émetteurs sont simulés moins souvent.
    far_update: f32,
    /// Phase 94 : simulations d'émetteurs sautées à la dernière image (trop loin).
    far_skipped: u32,
}

fn layout_entry(
    binding: u32,
    visibility: wgpu::ShaderStages,
    ty: wgpu::BindingType,
) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty,
        count: None,
    }
}

fn uniform(dynamic: bool) -> wgpu::BindingType {
    wgpu::BindingType::Buffer {
        ty: wgpu::BufferBindingType::Uniform,
        has_dynamic_offset: dynamic,
        min_binding_size: None,
    }
}

fn storage(read_only: bool) -> wgpu::BindingType {
    wgpu::BindingType::Buffer {
        ty: wgpu::BufferBindingType::Storage { read_only },
        has_dynamic_offset: false,
        min_binding_size: None,
    }
}

fn depth_binding() -> wgpu::BindingType {
    wgpu::BindingType::Texture {
        // Flottant non filtrable : la profondeur de la scène ou sa copie R32Float (MSAA).
        sample_type: wgpu::TextureSampleType::Float { filterable: false },
        view_dimension: wgpu::TextureViewDimension::D2,
        multisampled: false,
    }
}

fn buffer(
    device: &wgpu::Device,
    label: &str,
    size: u64,
    usage: wgpu::BufferUsages,
) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: size.max(16),
        usage: usage | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

/// WGSL : structures des lumières de la scène (celles de `pbr.wgsl`) et lumière reçue par un
/// point d'un milieu (`lights.wgsl`). L'appelant déclare `lights`, `shadow_map`,
/// `point_shadow_map` et `shadow_sampler`.
pub(crate) fn lights_source() -> String {
    let pbr = include_str!("../pbr.wgsl");
    let structs = pbr
        .find("struct PointLightRaw")
        .zip(pbr.find("struct Material {"))
        .and_then(|(from, to)| pbr.get(from..to))
        .unwrap_or_default();
    format!(
        "{structs}\n{}\n{}",
        include_str!("../falloff.wgsl"),
        include_str!("lights.wgsl")
    )
}

/// Échantillonneur des cartes d'ombre lues par `lights.wgsl`.
pub(crate) fn medium_shadow_sampler(device: &wgpu::Device) -> wgpu::Sampler {
    device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("se_render.medium_shadow"),
        address_mode_u: wgpu::AddressMode::Repeat,
        address_mode_v: wgpu::AddressMode::Repeat,
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        compare: Some(wgpu::CompareFunction::LessEqual),
        ..Default::default()
    })
}

/// Pipelines dessinés dans les cibles HDR + normales de la scène (phase 19).
struct LatePipelines {
    additive: RenderPipeline,
    alpha: RenderPipeline,
    decal: RenderPipeline,
}

pub(crate) fn read_depth(compare: wgpu::CompareFunction) -> wgpu::DepthStencilState {
    wgpu::DepthStencilState {
        format: DEPTH_FORMAT,
        depth_write_enabled: Some(false),
        depth_compare: Some(compare),
        stencil: wgpu::StencilState::default(),
        bias: wgpu::DepthBiasState::default(),
    }
}

/// Pipeline plein écran ou d'effet ; `scene = Some(n)` : cibles HDR + normales (normales
/// non écrites) à `n` échantillons, sinon une seule cible `format`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn effect_pipeline(
    device: &wgpu::Device,
    (label, layout): (&str, &wgpu::PipelineLayout),
    (shader, vs, fs): (&wgpu::ShaderModule, &str, &str),
    depth: Option<wgpu::DepthStencilState>,
    blend: Option<wgpu::BlendState>,
    cull: Option<wgpu::Face>,
    format: wgpu::TextureFormat,
    scene: Option<u32>,
) -> RenderPipeline {
    let targets = match scene {
        Some(_) => scene_targets(blend, SceneWrite::Overlay).to_vec(),
        None => vec![Some(wgpu::ColorTargetState {
            format,
            blend,
            write_mask: wgpu::ColorWrites::ALL,
        })],
    };
    crate::three::pipelines::render(
        device,
        &wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some(vs),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState {
                cull_mode: cull,
                ..Default::default()
            },
            depth_stencil: depth,
            multisample: wgpu::MultisampleState {
                count: scene.unwrap_or(1),
                ..Default::default()
            },
            fragment: Some(wgpu::FragmentState {
                module: shader,
                entry_point: Some(fs),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &targets,
            }),
            multiview_mask: None,
            cache: None,
        },
    )
}

impl LatePipelines {
    fn new(fx: &EffectsRenderer, device: &wgpu::Device, samples: u32) -> Self {
        let additive = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::Zero,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
        };
        // Multiplicatif : résultat = destination × couleur du décal.
        let multiply = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::Dst,
                dst_factor: wgpu::BlendFactor::Zero,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::Zero,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
        };
        let particles = |label: &str, blend| {
            effect_pipeline(
                device,
                (label, &fx.draw_pipeline_layout),
                (&fx.draw_module, "vs_particle", "fs_particle"),
                Some(read_depth(wgpu::CompareFunction::LessEqual)),
                Some(blend),
                None,
                HDR_FORMAT,
                Some(samples),
            )
        };
        Self {
            additive: particles("se_render.particles_additive", additive),
            alpha: particles(
                "se_render.particles_alpha",
                wgpu::BlendState::ALPHA_BLENDING,
            ),
            decal: effect_pipeline(
                device,
                ("se_render.decal", &fx.decal_pipeline_layout),
                (&fx.decal_module, "vs_decal", "fs_decal"),
                Some(read_depth(wgpu::CompareFunction::Always)),
                Some(multiply),
                // Faces arrière : la boîte reste visible quand la caméra est dedans.
                Some(wgpu::Face::Front),
                HDR_FORMAT,
                Some(samples),
            ),
        }
    }
}

fn draw_emitter(pass: &mut wgpu::RenderPass<'_>, emitter: &GpuEmitter) {
    pass.set_bind_group(
        0,
        &emitter.draw_group,
        &[emitter.draw_slot * SLOT_SIZE as u32],
    );
    pass.draw(0..emitter.capacity * 6, 0..1);
}

/// Deux émetteurs transparents (ou un transparent et des lueurs) dont les particules
/// peuvent se croiser ?
fn interleaved(systems: &[ParticleSystem], drawn: &[u64]) -> bool {
    let near: Vec<(Vec3, f32, bool)> = systems
        .iter()
        // Les voiles se mêlent déjà dans leur couche.
        .filter(|s| drawn.contains(&s.key) && !s.params.veils())
        .map(|s| {
            (
                s.transform.w_axis.truncate(),
                s.params.reach(),
                s.params.additive,
            )
        })
        .collect();
    near.iter().enumerate().any(|(i, a)| {
        near[i + 1..]
            .iter()
            .any(|b| !(a.2 && b.2) && a.0.distance(b.0) < a.1 + b.1)
    })
}

impl EffectsRenderer {
    /// Crée les pipelines pour une cible au format `target_format`.
    #[must_use]
    pub(crate) fn new(
        gpu: &GpuContext,
        target_format: wgpu::TextureFormat,
        glass_layout: &wgpu::BindGroupLayout,
    ) -> Self {
        let device = &gpu.device;
        let module = |label: &str, source: String| {
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(label),
                source: wgpu::ShaderSource::Wgsl(source.into()),
            })
        };
        let sim = module("se_render.particles_sim", sim_source());
        let draw = module("se_render.particles_draw", draw_source());
        let decal = module("se_render.decal", include_str!("decal.wgsl").to_owned());
        let style = module("se_render.style", include_str!("style.wgsl").to_owned());

        let sim_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render.particles_sim_layout"),
            entries: &[
                layout_entry(0, wgpu::ShaderStages::COMPUTE, uniform(true)),
                layout_entry(1, wgpu::ShaderStages::COMPUTE, storage(false)),
                layout_entry(2, wgpu::ShaderStages::COMPUTE, storage(true)),
            ],
        });
        let draw_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render.particles_draw_layout"),
            entries: &[
                layout_entry(0, wgpu::ShaderStages::VERTEX_FRAGMENT, uniform(true)),
                layout_entry(1, wgpu::ShaderStages::VERTEX, storage(true)),
                layout_entry(2, wgpu::ShaderStages::VERTEX, storage(true)),
            ],
        });
        let shadow_maps = wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Depth,
            view_dimension: wgpu::TextureViewDimension::D2Array,
            multisampled: false,
        };
        let comparison = wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison);
        let scene_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render.particles_scene_layout"),
            entries: &[
                layout_entry(0, wgpu::ShaderStages::VERTEX_FRAGMENT, uniform(false)),
                layout_entry(1, wgpu::ShaderStages::VERTEX_FRAGMENT, uniform(false)),
                layout_entry(2, wgpu::ShaderStages::VERTEX, shadow_maps),
                layout_entry(3, wgpu::ShaderStages::VERTEX, shadow_maps),
                layout_entry(4, wgpu::ShaderStages::VERTEX, comparison),
                layout_entry(5, wgpu::ShaderStages::FRAGMENT, depth_binding()),
            ],
        });
        let sim_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("se_render.particles_sim"),
            bind_group_layouts: &[Some(&sim_layout)],
            immediate_size: 0,
        });
        let sim_pipeline = crate::three::pipelines::compute(
            device,
            &wgpu::ComputePipelineDescriptor {
                label: Some("se_render.particles_sim"),
                layout: Some(&sim_pipeline_layout),
                module: &sim,
                entry_point: Some("cs_simulate"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                cache: None,
            },
        );
        let draw_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("se_render.particles_draw"),
            bind_group_layouts: &[Some(&draw_layout), Some(&scene_layout)],
            immediate_size: 0,
        });
        let camera_buffer = buffer(
            device,
            "se_render.particles_camera",
            std::mem::size_of::<CameraUniform>() as u64,
            wgpu::BufferUsages::UNIFORM,
        );
        let oit_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("se_render.particles_oit"),
            bind_group_layouts: &[Some(&draw_layout), Some(&scene_layout), Some(glass_layout)],
            immediate_size: 0,
        });
        let oit_pipeline = crate::three::vitrail::oit_pipeline(
            device,
            "se_render.particles_oit",
            &oit_layout,
            (&draw, "vs_particle", "fs_particle_oit"),
            None,
        );

        let decal_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render.decal_layout"),
            entries: &[
                layout_entry(0, wgpu::ShaderStages::VERTEX_FRAGMENT, uniform(false)),
                layout_entry(1, wgpu::ShaderStages::VERTEX_FRAGMENT, storage(true)),
                layout_entry(2, wgpu::ShaderStages::FRAGMENT, depth_binding()),
            ],
        });
        let decal_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("se_render.decal"),
                bind_group_layouts: &[Some(&decal_layout)],
                immediate_size: 0,
            });
        let decal_scene = buffer(
            device,
            "se_render.decal_scene",
            std::mem::size_of::<DecalSceneUniform>() as u64,
            wgpu::BufferUsages::UNIFORM,
        );
        let decal_capacity = 16;
        let decal_buffer = buffer(
            device,
            "se_render.decals",
            (decal_capacity * std::mem::size_of::<DecalGpu>()) as u64,
            wgpu::BufferUsages::STORAGE,
        );

        let style_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render.style_layout"),
            entries: &[
                layout_entry(0, wgpu::ShaderStages::FRAGMENT, uniform(false)),
                layout_entry(
                    1,
                    wgpu::ShaderStages::FRAGMENT,
                    wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                ),
                layout_entry(2, wgpu::ShaderStages::FRAGMENT, depth_binding()),
            ],
        });
        let style_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("se_render.style"),
                bind_group_layouts: &[Some(&style_layout)],
                immediate_size: 0,
            });
        let style_pipeline = effect_pipeline(
            device,
            ("se_render.style", &style_pipeline_layout),
            (&style, "vs_style", "fs_style"),
            None,
            None,
            None,
            target_format,
            None,
        );
        let style_buffer = buffer(
            device,
            "se_render.style_uniform",
            std::mem::size_of::<StyleUniform>() as u64,
            wgpu::BufferUsages::UNIFORM,
        );
        let veil = Veil::new(device, (&draw, &draw_pipeline_layout), glass_layout);
        let mut fx = Self {
            sim_pipeline,
            sort_pipelines: SortPipelines::new(gpu),
            oit_pipeline,
            veil,
            scene_layout,
            shadow_sampler: medium_shadow_sampler(device),
            scene_group: None,
            interleaved: false,
            late: Vec::new(),
            draw_module: draw,
            decal_module: decal,
            draw_pipeline_layout,
            decal_pipeline_layout,
            sim_layout,
            draw_layout,
            camera_buffer,
            emitters: HashMap::new(),
            order: Vec::new(),
            far_update: 0.0,
            far_skipped: 0,
            decal_layout,
            decal_scene,
            decal_buffer,
            decal_capacity,
            decal_count: 0,
            style_pipeline,
            style_layout,
            style_buffer,
        };
        fx.ensure_samples(device, 1);
        fx
    }

    /// Crée au besoin les pipelines de particules et de décals pour `samples` échantillons.
    pub fn ensure_samples(&mut self, device: &wgpu::Device, samples: u32) {
        if !self.late.iter().any(|(n, _)| *n == samples) {
            let pipelines = LatePipelines::new(self, device, samples);
            self.late.push((samples, pipelines));
        }
        self.veil.ensure_samples(device, samples);
    }

    fn late_pipelines(&self, samples: u32) -> Option<&LatePipelines> {
        self.late
            .iter()
            .find(|(n, _)| *n == samples)
            .map(|(_, p)| p)
    }

    /// Nombre d'émetteurs gardés sur le GPU.
    #[must_use]
    pub fn emitter_count(&self) -> usize {
        self.emitters.len()
    }

    fn create_emitter(&self, gpu: &GpuContext, params: &ParticleParams, time: f32) -> GpuEmitter {
        let device = &gpu.device;
        let capacity = params.max_particles.clamp(1, 1 << 20);
        let uniforms = buffer(
            device,
            "se_render.emitter_uniforms",
            SLOTS * SLOT_SIZE,
            wgpu::BufferUsages::UNIFORM,
        );
        let particles = buffer(
            device,
            "se_render.particles",
            u64::from(capacity) * 32,
            wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        );
        // Tampon neuf : particules mortes (durée de vie 0).
        gpu.queue
            .write_buffer(&particles, 0, &vec![0u8; capacity as usize * 32]);
        // Ordre de dessin : par défaut, celui du tampon (lueurs additives, voiles).
        let sorted = !params.additive && !params.veil;
        let order_len = if sorted {
            capacity.next_power_of_two().max(SORT_LOCAL)
        } else {
            capacity
        };
        let order = buffer(
            device,
            "se_render.particles_order",
            u64::from(order_len) * 8,
            wgpu::BufferUsages::STORAGE,
        );
        if !sorted {
            let identity: Vec<[u32; 2]> = (0..order_len).map(|i| [0, i]).collect();
            gpu.queue
                .write_buffer(&order, 0, bytemuck::cast_slice(&identity));
        }
        let sort = sorted.then(|| {
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("se_render.particles_sort"),
                layout: &self.sort_pipelines.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                            buffer: &self.sort_pipelines.steps,
                            offset: 0,
                            size: wgpu::BufferSize::new(16),
                        }),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: particles.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: order.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: self.camera_buffer.as_entire_binding(),
                    },
                ],
            });
            (group, sort_passes(order_len).0, order_len)
        });
        let obstacles = obstacle_buffer(device);
        let uniform_binding = wgpu::BindingResource::Buffer(wgpu::BufferBinding {
            buffer: &uniforms,
            offset: 0,
            size: wgpu::BufferSize::new(SLOT_SIZE),
        });
        let sim_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render.emitter_sim"),
            layout: &self.sim_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform_binding.clone(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: particles.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: obstacles.as_entire_binding(),
                },
            ],
        });
        let draw_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render.emitter_draw"),
            layout: &self.draw_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform_binding,
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: particles.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: order.as_entire_binding(),
                },
            ],
        });
        GpuEmitter {
            uniforms,
            particles,
            obstacles,
            obstacle_set: ObstacleSet::default(),
            sort,
            cycle: None,
            done: false,
            sim_group,
            draw_group,
            capacity,
            center: Vec3::ZERO,
            shift: Vec3::ZERO,
            cursor: 0,
            accumulator: 0.0,
            last_time: time,
            draw_slot: 0,
            frame: 0,
            params: *params,
        }
    }

    /// Phase 94 : émetteurs au-delà de `distance` m simulés moins souvent (0 = jamais).
    pub fn set_far_update(&mut self, distance: f32) {
        self.far_update = if distance.is_finite() {
            distance.max(0.0)
        } else {
            0.0
        };
    }

    /// Phase 94 : simulations d'émetteurs lointains sautées à la dernière image.
    #[must_use]
    pub fn far_skipped(&self) -> u32 {
        self.far_skipped
    }

    /// Simule les particules jusqu'à l'instant de l'image, les trie, et prépare les décals.
    /// Phase 113 : l'origine de l'image s'est déplacée de `delta`. Les particules sont décalées
    /// au prochain pas de simulation.
    pub(crate) fn move_origin(&mut self, delta: Vec3) {
        for emitter in self.emitters.values_mut() {
            emitter.shift += delta;
        }
    }

    pub(crate) fn prepare(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        input: &EffectsInput<'_>,
    ) {
        let &EffectsInput {
            camera,
            view_proj,
            size,
            particles,
            decals,
            ..
        } = input;
        let view = camera.view();
        let right = Vec3::new(view.x_axis.x, view.y_axis.x, view.z_axis.x);
        let up = Vec3::new(view.x_axis.y, view.y_axis.y, view.z_axis.y);
        let (w, h) = (size.0.max(1) as f32, size.1.max(1) as f32);
        gpu.queue.write_buffer(
            &self.camera_buffer,
            0,
            bytemuck::bytes_of(&CameraUniform {
                view_proj: view_proj.to_cols_array_2d(),
                right: right.extend(0.0).to_array(),
                up: up.extend(0.0).to_array(),
                eye: camera.position.extend(0.0).to_array(),
                target_size: [w, h, 1.0 / w, 1.0 / h],
                inv_view_proj: view_proj.inverse().to_cols_array_2d(),
            }),
        );

        // Émetteurs : création (préchauffés), mise à jour, retrait de ceux qui ont disparu.
        self.emitters
            .retain(|key, _| particles.iter().any(|p| p.key == *key));
        self.order.clear();
        self.far_skipped = 0;
        for system in particles {
            self.simulate_emitter(gpu, encoder, input, system);
        }
        // Du plus loin au plus près : juste tant que deux émetteurs ne se mélangent pas.
        let distance = |key: &u64| {
            particles.iter().find(|p| p.key == *key).map_or(0.0, |p| {
                p.transform
                    .w_axis
                    .truncate()
                    .distance_squared(camera.position)
            })
        };
        self.order
            .sort_by(|a, b| distance(b).total_cmp(&distance(a)).then(a.cmp(b)));
        self.interleaved = interleaved(particles, &self.order);
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("se_render.particles_sort"),
            timestamp_writes: None,
        });
        for key in &self.order {
            if let Some(sort) = self.emitters.get(key).and_then(|e| e.sort.as_ref()) {
                self.sort_pipelines.run(&mut pass, sort);
            }
        }
        drop(pass);
        self.prepare_decals(gpu, view_proj, size, decals);
    }

    /// Avance un émetteur jusqu'à l'instant de l'image.
    fn simulate_emitter(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        input: &EffectsInput<'_>,
        system: &ParticleSystem,
    ) {
        let (p, time) = (&system.params, input.time);
        let burst = p.burst_age(time);
        let cycle = burst.map(|(_, c)| c);
        let pure_burst = p.burst > 0 && !(p.enabled && p.rate > 0.0);
        let recreate = self.emitters.get(&system.key).is_none_or(|e| {
            e.params.max_particles != p.max_particles
                || e.params.additive != p.additive
                || e.params.veil != p.veil
                || time < e.last_time
                // Une gerbe se rejoue depuis son départ : même image à chaque capture.
                || (p.burst > 0 && (!input.continuous || e.cycle != cycle || e.params.start != p.start))
        });
        let mut steps: Vec<f32> = Vec::new();
        if recreate {
            let mut emitter = self.create_emitter(gpu, p, time);
            emitter.cycle = cycle;
            emitter.last_time = time;
            self.emitters.insert(system.key, emitter);
            match burst {
                Some((age, _)) if pure_burst => {
                    let count = ((age / BURST_STEP).ceil() as u32).clamp(1, SLOTS as u32 - 1);
                    steps.push(0.0);
                    steps.extend((0..count).map(|_| age / count as f32));
                    steps.truncate(SLOTS as usize);
                }
                _ => {
                    let warm = p.lifetime[1].max(0.0);
                    steps.extend((0..PREWARM_STEPS).map(|_| warm / PREWARM_STEPS as f32));
                }
            }
        }
        let far_update = self.far_update;
        let Some(emitter) = self.emitters.get_mut(&system.key) else {
            return;
        };
        // Gerbe pas encore partie ou retombée : rien à calculer ni à dessiner.
        if pure_burst && burst.is_none_or(|(age, _)| age > p.lifetime[1] + 0.1) {
            emitter.params = *p;
            emitter.last_time = time;
            emitter.done = true;
            return;
        }
        emitter.done = false;
        emitter.center = system.transform.w_axis.truncate();
        // Phase 94 : émetteur lointain simulé à 15 Hz puis 7,5 Hz (pas de temps cumulé).
        let shift = std::mem::take(&mut emitter.shift);
        if !recreate && far_update > 0.0 && shift == Vec3::ZERO {
            let distance = input
                .camera
                .position
                .distance(system.transform.w_axis.truncate());
            let period = far_update_period(distance, far_update);
            if period > 0.0 && time >= emitter.last_time && time - emitter.last_time < period {
                emitter.params = *p;
                self.far_skipped += 1;
                self.order.push(system.key);
                return;
            }
        }
        emitter.params = *p;
        if !(recreate && pure_burst) {
            steps.push((time - emitter.last_time).clamp(0.0, 0.25));
        }
        emitter.last_time = time;
        if p.collide {
            let ground = input.grounds.iter().find(|g| g.key == system.key);
            let center = system.transform.w_axis.truncate();
            let set = ObstacleSet::gather(input.obstacles, ground, center, p.reach());
            if set != emitter.obstacle_set {
                gpu.queue
                    .write_buffer(&emitter.obstacles, 0, bytemuck::cast_slice(&set.data));
                emitter.obstacle_set = set;
            }
        }
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("se_render.particles_sim"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.sim_pipeline);
        // Temps de la scène, ou de la gerbe : le hasard ne dépend pas de l'heure du départ.
        let clock = if pure_burst {
            burst.map_or(0.0, |(age, _)| age)
        } else {
            time
        };
        for (slot, dt) in steps.iter().enumerate() {
            emitter.accumulator += if p.enabled { p.rate.max(0.0) * dt } else { 0.0 };
            if recreate && slot == 0 && p.burst > 0 && burst.is_some() {
                emitter.accumulator += p.burst as f32;
            }
            let count = (emitter.accumulator.floor() as u32).min(emitter.capacity);
            emitter.accumulator -= count as f32;
            emitter.accumulator = emitter.accumulator.min(emitter.capacity as f32);
            emitter.frame = emitter.frame.wrapping_add(1);
            let uniform = EmitterUniform {
                transform: system.transform.to_cols_array_2d(),
                dir_spread: p
                    .direction
                    .normalize_or(Vec3::Y)
                    .extend(p.spread.clamp(0.0, 180.0).to_radians().cos())
                    .to_array(),
                gravity_drag: p.gravity.extend(p.drag.max(0.0)).to_array(),
                life_speed: [p.lifetime[0], p.lifetime[1], p.speed[0], p.speed[1]],
                shape: [
                    match p.shape {
                        EmitterKind::Point => 0.0,
                        EmitterKind::Sphere => 1.0,
                        EmitterKind::Disk => 2.0,
                    },
                    p.radius,
                    p.turbulence,
                    // Une particule qui ne reçoit pas de lumière est dessinée telle quelle.
                    if p.lit {
                        p.intensity
                    } else {
                        p.intensity * input.drawn_light
                    },
                ],
                size: [
                    p.size[0],
                    p.size[1],
                    if p.additive { 1.0 } else { 0.0 },
                    if slot == 0 { shift.x } else { 0.0 },
                ],
                color_start: p.color_start,
                color_end: p.color_end,
                spawn: [
                    emitter.cursor,
                    count,
                    emitter.capacity,
                    p.seed.wrapping_mul(31).wrapping_add(emitter.frame),
                ],
                time: [
                    *dt,
                    if recreate && pure_burst {
                        steps[..slot].iter().sum()
                    } else {
                        clock + slot as f32 * 0.37
                    },
                    p.wind_above.x,
                    p.wind_above.z,
                ],
                wind: p.wind.extend(system.transform.w_axis.y).to_array(),
                contact: [
                    p.bounce.clamp(0.0, 1.0),
                    p.friction.clamp(0.0, 10.0),
                    emitter.obstacle_set.count as f32,
                    if p.collide { 1.0 } else { 0.0 },
                ],
                look: [
                    if p.lit { 1.0 } else { 0.0 },
                    p.streak.clamp(0.0, 1.0),
                    p.soft.max(0.0),
                    if slot == 0 { shift.z } else { 0.0 },
                ],
                trail: p.trail.extend(0.0).to_array(),
            };
            emitter.cursor = (emitter.cursor + count) % emitter.capacity;
            let offset = slot as u64 * SLOT_SIZE;
            gpu.queue
                .write_buffer(&emitter.uniforms, offset, bytemuck::bytes_of(&uniform));
            pass.set_bind_group(0, &emitter.sim_group, &[offset as u32]);
            pass.dispatch_workgroups(emitter.capacity.div_ceil(64), 1, 1);
            emitter.draw_slot = slot as u32;
        }
        drop(pass);
        self.order.push(system.key);
    }

    fn prepare_decals(
        &mut self,
        gpu: &GpuContext,
        view_proj: Mat4,
        size: (u32, u32),
        decals: &[DecalInstance],
    ) {
        self.decal_count = decals.len() as u32;
        if decals.is_empty() {
            return;
        }
        if decals.len() > self.decal_capacity {
            self.decal_capacity = decals.len().next_power_of_two();
            self.decal_buffer = buffer(
                &gpu.device,
                "se_render.decals",
                (self.decal_capacity * std::mem::size_of::<DecalGpu>()) as u64,
                wgpu::BufferUsages::STORAGE,
            );
        }
        let raw: Vec<DecalGpu> = decals
            .iter()
            .map(|d| {
                let inv = d.transform.inverse();
                DecalGpu {
                    model: d.transform.to_cols_array_2d(),
                    inv_model: if inv.is_finite() { inv } else { Mat4::ZERO }.to_cols_array_2d(),
                    color: d.color,
                    info: [
                        match d.shape {
                            DecalKind::Square => 0.0,
                            DecalKind::Circle => 1.0,
                            DecalKind::Splat => 2.0,
                            DecalKind::Cracks => 3.0,
                            DecalKind::Scorch => 4.0,
                            DecalKind::Track => 5.0,
                        },
                        (d.seed % 1000) as f32 * 0.731,
                        0.0,
                        0.0,
                    ],
                }
            })
            .collect();
        gpu.queue
            .write_buffer(&self.decal_buffer, 0, bytemuck::cast_slice(&raw));
        gpu.queue.write_buffer(
            &self.decal_scene,
            0,
            bytemuck::bytes_of(&DecalSceneUniform {
                view_proj: view_proj.to_cols_array_2d(),
                inv_view_proj: view_proj.inverse().to_cols_array_2d(),
                size: [size.0 as f32, size.1 as f32, 0.0, 0.0],
            }),
        );
    }

    /// Dessine les décals (passe dont la profondeur est en lecture seule).
    pub fn draw_decals(
        &self,
        gpu: &GpuContext,
        pass: &mut wgpu::RenderPass<'_>,
        depth: &wgpu::TextureView,
        samples: u32,
    ) {
        let Some(late) = self.late_pipelines(samples) else {
            return;
        };
        if self.decal_count == 0 {
            return;
        }
        let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render.decal_group"),
            layout: &self.decal_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.decal_scene.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: self.decal_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(depth),
                },
            ],
        });
        pass.set_pipeline(&late.decal);
        pass.set_bind_group(0, &group, &[]);
        pass.draw(0..36, 0..self.decal_count);
    }

    /// Donne aux particules les lumières et la profondeur de l'image.
    pub(crate) fn bind_scene(&mut self, gpu: &GpuContext, scene: &SceneInputs<'_>) {
        let entry = |binding, resource| wgpu::BindGroupEntry { binding, resource };
        self.scene_group = Some(gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render.particles_scene"),
            layout: &self.scene_layout,
            entries: &[
                entry(0, self.camera_buffer.as_entire_binding()),
                entry(1, scene.lights.as_entire_binding()),
                entry(2, wgpu::BindingResource::TextureView(scene.sun_shadows)),
                entry(3, wgpu::BindingResource::TextureView(scene.point_shadows)),
                entry(4, wgpu::BindingResource::Sampler(&self.shadow_sampler)),
                entry(5, wgpu::BindingResource::TextureView(scene.depth)),
            ],
        }));
    }

    /// Réunit les voiles de l'image dans leur couche, avant la passe tardive.
    pub(crate) fn gather_veils(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        size: (u32, u32),
        depth: &wgpu::TextureView,
    ) {
        self.veil.clear();
        let veils = |e: &&GpuEmitter| e.params.veils();
        let shown = || self.order.iter().filter_map(|key| self.emitters.get(key));
        let Some(scene) = self.scene_group.as_ref() else {
            return;
        };
        if !shown().any(|e| veils(&e)) {
            return;
        }
        let Some(mut pass) =
            self.veil
                .begin(&gpu.device, encoder, size, (&self.camera_buffer, depth))
        else {
            return;
        };
        pass.set_pipeline(&self.veil.fill);
        pass.set_bind_group(1, scene, &[]);
        for emitter in shown().filter(veils) {
            draw_emitter(&mut pass, emitter);
        }
    }

    /// Dessine les particules (après les objets opaques et transparents).
    pub(crate) fn draw_particles(&self, pass: &mut wgpu::RenderPass<'_>, samples: u32) {
        let Some(late) = self.late_pipelines(samples) else {
            return;
        };
        self.draw_emitters(pass, |params| {
            if params.additive {
                &late.additive
            } else {
                &late.alpha
            }
        });
        self.veil.draw(pass, samples);
    }

    /// Verse les particules dans Vitrail (groupe 2 déjà posé par l'appelant).
    pub(crate) fn draw_particles_oit(&self, pass: &mut wgpu::RenderPass<'_>) {
        self.draw_emitters(pass, |_| &self.oit_pipeline);
        self.veil.draw_oit(pass);
    }

    fn draw_emitters<'a>(
        &'a self,
        pass: &mut wgpu::RenderPass<'_>,
        pipeline: impl Fn(&ParticleParams) -> &'a RenderPipeline,
    ) {
        let Some(scene) = self.scene_group.as_ref() else {
            return;
        };
        let emitters = self.order.iter().filter_map(|key| self.emitters.get(key));
        for emitter in emitters.filter(|e| !e.params.veils()) {
            pass.set_pipeline(pipeline(&emitter.params));
            pass.set_bind_group(1, scene, &[]);
            draw_emitter(pass, emitter);
        }
    }

    /// Y a-t-il des particules ou des décals à dessiner ?
    #[must_use]
    pub fn has_late_work(&self) -> bool {
        self.decal_count > 0 || !self.order.is_empty()
    }

    /// Mesure les particules vivantes de l'émetteur `key`, relues du GPU.
    pub(crate) fn probe(&self, gpu: &GpuContext, key: u64) -> Option<ParticleReport> {
        let emitter = self.emitters.get(&key)?;
        let size = u64::from(emitter.capacity) * 32;
        let staging = buffer(
            &gpu.device,
            "se_render.particles_probe",
            size,
            wgpu::BufferUsages::MAP_READ,
        );
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        encoder.copy_buffer_to_buffer(&emitter.particles, 0, &staging, 0, size);
        gpu.queue.submit(std::iter::once(encoder.finish()));
        staging.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        gpu.wait_idle().ok()?;
        let data = staging.slice(..).get_mapped_range().ok()?;
        let p = &emitter.params;
        let mut report = ParticleReport {
            lowest: f32::MAX,
            highest: f32::MIN,
            ..ParticleReport::default()
        };
        for [x, y, z, age, vx, vy, vz, life] in bytemuck::cast_slice::<u8, [f32; 8]>(&data) {
            if *life <= 0.0 {
                continue;
            }
            report.alive += 1;
            report.lowest = report.lowest.min(*y);
            report.highest = report.highest.max(*y);
            report.farthest = report
                .farthest
                .max(Vec3::new(*x, *y, *z).distance(emitter.center));
            let speed = Vec3::new(*vx, *vy, *vz).length();
            report.resting += u32::from(speed < 0.05);
            // Lancée au plus fort vers le haut, elle ne monterait déjà plus.
            report.rebounding += u32::from(*vy > p.speed[1] + p.gravity.y * age + 0.05);
        }
        if report.alive == 0 {
            (report.lowest, report.highest) = (0.0, 0.0);
        }
        Some(report)
    }

    /// Y a-t-il des particules à dessiner ?
    pub(crate) fn has_particles(&self) -> bool {
        !self.order.is_empty()
    }

    /// Des émetteurs transparents se mélangent : les trier un par un ne suffit pas.
    pub(crate) fn interleaved(&self) -> bool {
        self.interleaved
    }

    /// Applique le style : lit `source` (l'image) et la profondeur, écrit dans `target`.
    #[allow(clippy::too_many_arguments)]
    pub fn apply_style(
        &self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        (source, depth): (&wgpu::TextureView, &wgpu::TextureView),
        target: &wgpu::TextureView,
        size: (u32, u32),
        camera: &Camera3d,
        style: &StyleSettings,
    ) {
        let mode = match style.mode {
            StyleMode::Realistic => 0.0,
            StyleMode::Toon => 1.0,
            StyleMode::Ps1 => 2.0,
            StyleMode::Painted => 3.0,
        };
        let [r, g, b] = style.outline_color;
        let near = camera.near.max(1e-4);
        gpu.queue.write_buffer(
            &self.style_buffer,
            0,
            bytemuck::bytes_of(&StyleUniform {
                params: [
                    mode,
                    style.outline.clamp(0.0, 8.0),
                    style.pixel_size.clamp(1, 16) as f32,
                    style.color_levels.clamp(2, 256) as f32,
                ],
                outline: [r, g, b, style.brush.clamp(1, 12) as f32],
                target: [
                    size.0 as f32,
                    size.1 as f32,
                    near,
                    camera.far.max(near * 2.0),
                ],
            }),
        );
        let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render.style_group"),
            layout: &self.style_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.style_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(source),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(depth),
                },
            ],
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("se_render.style_pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.style_pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.draw(0..3, 0..1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gpu_struct_sizes() {
        assert_eq!(std::mem::size_of::<EmitterUniform>(), 272);
        assert!(std::mem::size_of::<EmitterUniform>() as u64 <= SLOT_SIZE);
        assert_eq!(std::mem::size_of::<DecalGpu>(), 160);
        assert_eq!(std::mem::size_of::<StyleUniform>(), 48);
    }
}

#[cfg(test)]
mod shader_tests {
    /// Tous les shaders de la phase 23 sont valides, sans GPU (naga hors ligne).
    #[test]
    fn effect_and_pbr_shaders_validate() {
        let sources = [
            ("sim", super::sim_source()),
            ("sort", super::sort_source()),
            ("draw", super::draw_source()),
            ("veil", super::veil::source()),
            ("decal", include_str!("decal.wgsl").to_owned()),
            ("style", include_str!("style.wgsl").to_owned()),
            (
                "vitrail",
                include_str!("../vitrail/composite.wgsl").to_owned(),
            ),
            ("pbr", crate::three::renderer::pbr_source(None, false)),
            (
                "pbr_lava",
                crate::three::renderer::pbr_source(Some(se_shader::EXAMPLE), false),
            ),
            ("pbr_rt", crate::three::renderer::pbr_source(None, true)),
        ];
        let sources = sources.into_iter().chain(crate::three::volume::sources());
        for (name, src) in sources {
            let module = naga::front::wgsl::parse_str(&src)
                .unwrap_or_else(|e| panic!("{name} : {}", e.emit_to_string(&src)));
            naga::valid::Validator::new(
                naga::valid::ValidationFlags::all(),
                naga::valid::Capabilities::default() | naga::valid::Capabilities::RAY_QUERY,
            )
            .validate(&module)
            .unwrap_or_else(|e| panic!("{name} : {}", e.emit_to_string(&src)));
        }
    }
}
