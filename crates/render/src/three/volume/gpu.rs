//! Ressources GPU d'un volume et enregistrement de ses pas de simulation.

use crate::three::pipelines::ComputePipeline;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use glam::Vec3;

use super::super::effects::{ObstacleSet, obstacle_buffer};
use super::super::lighting::PointLight;
use super::super::lueur::half_to_f32;
use super::super::post::Quality;
use super::pipelines::{Pipelines, SLOT};
use super::{
    BURST_LIFE, GasState, VolumeGrid, VolumeParams, VolumeReport, VolumeScene, VolumeSystem, gas,
};
use crate::GpuContext;

/// Paquets de cellules (`CLUSTERS` de `sim.wgsl`).
const CLUSTERS: [u32; 3] = [4, 6, 4];
const CLUSTER_COUNT: usize = (CLUSTERS[0] * CLUSTERS[1] * CLUSTERS[2]) as usize;
const CLUSTER_BYTES: u64 = 80;
/// Seize tranches de six entiers (`layers` de `light.wgsl`).
const LAYER_BYTES: u64 = 16 * 6 * 4;
/// Pas enregistrés par lot de commandes.
const BATCH: u32 = 32;
/// Itérations de pression (rouge + noir) par pas ; la solution du pas précédent sert de départ.
const PRESSURE_ITERATIONS: u32 = 12;
/// Itérations au départ et pendant une explosion.
const PRESSURE_ITERATIONS_START: u32 = 80;
/// Sur-relaxation de la pression.
const RELAXATION: f32 = 1.7;
/// Part de combustible dans la boule d'une explosion au départ.
const BURST_FRACTION: f32 = 0.09;
/// Force des tourbillons d'une fumée sans feu, pour une turbulence de 1 (1/s).
const SWIRL: f32 = 3.2;
/// Force des tourbillons d'un feu pour une turbulence de 1, rapportée à √(g / longueur du feu) :
/// un feu cinq fois plus puissant est le même, en plus grand et plus lent.
const FIRE_SWIRL: f32 = 0.57;
/// Finesse (longueur du feu / côté d'une cellule) de la qualité basse, où commence le calage.
const SWIRL_FINENESS: f32 = 6.0;
/// Vitesse des tourbillons que laisse la détonation (m/s).
const BURST_SPEED: f32 = 36.0;
/// Éclairement (unités du moteur) auquel la lumière des flammes s'éteint.
const LIGHT_CUTOFF: f32 = 0.004;

/// `VolumeParams` de `common.wgsl`.
#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct StepUniform {
    mesh: MeshUniform,
    past: MeshUniform,
    dims: [u32; 4],
    time: [f32; 4],
    source: [f32; 4],
    feed: [f32; 4],
    fuel: [f32; 4],
    misc: [f32; 4],
    wind: [f32; 4],
    look: [f32; 4],
    light: [f32; 4],
    units: [f32; 4],
    glow: [f32; 4],
    air: [f32; 4],
}

/// `Mesh` de `common.wgsl`.
#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct MeshUniform {
    origin_h: [f32; 4],
    lo: [f32; 4],
    hi: [f32; 4],
    growth: [f32; 4],
    base: [f32; 4],
}

impl From<&VolumeGrid> for MeshUniform {
    fn from(g: &VolumeGrid) -> Self {
        let row = |v: Vec3| v.extend(0.0).to_array();
        Self {
            origin_h: g.origin.extend(g.cell).to_array(),
            lo: row(g.fine[0]),
            hi: row(g.fine[1]),
            growth: row(g.growth),
            base: row(g.base()),
        }
    }
}

/// `Cluster` de `sim.wgsl`.
#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Cluster {
    center: [f32; 4],
    emission: [f32; 4],
    escaped: [f32; 4],
    power: [f32; 4],
    peak: [f32; 4],
}

/// Ce qui change d'une image à l'autre.
pub(super) struct StepParams {
    pub(super) params: VolumeParams,
    /// Position de la source (monde).
    pub(super) source: Vec3,
    pub(super) obstacles: ObstacleSet,
    /// Lumière que ce volume a donnée à la scène (à ne pas compter deux fois).
    pub(super) light: Vec3,
}

const FREE: u8 = 0;
const MAPPING: u8 = 1;
const MAPPED: u8 = 2;

/// État laissé par une autre grille : la source a bougé, ou le détail a changé.
struct Inherited {
    grid: VolumeGrid,
    /// Vitesse affichée, vitesse d'où part le prochain pas, scalaires.
    fields: [wgpu::TextureView; 3],
    /// Sa pression sert de départ (même volume, seulement déplacé).
    pressure: bool,
}

pub(super) struct GpuVolume {
    pub(super) grid: VolumeGrid,
    pub(super) cycle: u32,
    /// Détail pour lequel la grille est faite.
    pub(super) detail: Quality,
    /// Âge de l'effet au premier pas (s).
    pub(super) first_age: f32,
    /// Pas simulés.
    pub(super) steps: u32,
    /// Du temps a été sauté (fenêtre en retard) : état non reproductible.
    pub(super) skipped: bool,
    /// Temps écoulé depuis le dernier pas (s), pour l'affichage.
    pub(super) fraction: f32,
    /// La lumière dans la fumée est à recalculer pour cette image.
    pub(super) relight: bool,
    params: VolumeParams,
    /// Position de la source (monde).
    source: Vec3,
    source_cells: u32,
    source_height: f32,
    obstacles: Option<ObstacleSet>,
    uniforms: wgpu::Buffer,
    draw_uniform: wgpu::Buffer,
    obstacle_buffer: wgpu::Buffer,
    clusters: wgpu::Buffer,
    /// Boîte de ce qu'il y a à voir, tranche par tranche.
    layers: wgpu::Buffer,
    data: wgpu::BindGroup,
    start: wgpu::BindGroup,
    force: wgpu::BindGroup,
    project: wgpu::BindGroup,
    advect: wgpu::BindGroup,
    correct: wgpu::BindGroup,
    result: wgpu::BindGroup,
    draw: wgpu::BindGroup,
    /// Vitesse et scalaires de l'état affiché.
    fields: [wgpu::TextureView; 2],
    /// Vitesse d'où part le prochain pas.
    velocity: wgpu::TextureView,
    /// Pas à venir dont la pression part de zéro.
    rough: u32,
    /// État repris d'une autre grille.
    inherited: Option<Inherited>,
    /// Vitesse et scalaires de travail, et texture vide.
    work: [wgpu::TextureView; 2],
    unused: wgpu::TextureView,
    light_view: wgpu::TextureView,
    readback: wgpu::Buffer,
    state: Arc<AtomicU8>,
    /// Instant (âge) des mesures en cours de relecture, puis relues.
    pending_age: f32,
    /// Éclat demandé quand la mesure a été prise.
    pending_brightness: f32,
    report: Option<VolumeReport>,
}

/// Mélange par les tourbillons plus petits qu'une cellule : fumées et explosions, puis feux, dont la
/// grille est plus fine et reçoit les forces de `swirl`.
const EDDIES: f32 = 0.15;
const FIRE_EDDIES: f32 = 0.05;
/// Combustible et air d'un feu se mêlent autant de fois plus vite que la seule poussée d'Archimède ne
/// les brasserait dans une cellule. Avec les forces de `swirl`, ce sont les seuls réglages
/// numériques du feu : ils sont calés sur les panaches de McCaffrey.
const MIXING_SPEED: f32 = 3.0;
/// Retard du mélange dans les grosses cellules (voir `mixing_time`).
const UNMIXED: f32 = 1.4;
/// Longueur du feu de 60 kW sur 0,40 m, en diamètres de son foyer.
const SWIRL_SLENDER: f32 = 0.776;

/// Longueur d'un feu en diamètres de son foyer, rapportée à celle du feu de 60 kW sur 0,40 m.
fn slender(p: &VolumeParams) -> f32 {
    gas::fire_length(p.heat_kw) / (2.0 * p.radius.max(1e-3)) / SWIRL_SLENDER
}

/// Un feu qui brûle en continu, et non une fumée seule ou une explosion.
fn is_fire(p: &VolumeParams) -> bool {
    p.heat_kw > 0.0 && p.burst_kg <= 0.0
}

/// Force des tourbillons × côté d'une cellule, dans la flamme et dans le panache (m/s).
///
/// Plus les cellules sont fines, plus la flamme en réclame et moins le panache en a besoin : les
/// exposants viennent des essais à 4, 6 et 8 cellules par longueur de feu (docs/decisions.md). Sous
/// 6 cellules, la grille mélange déjà trop toute seule : le panache n'en reçoit presque plus.
fn swirl(p: &VolumeParams, cell: f32) -> [f32; 2] {
    let turbulence = p.turbulence.clamp(0.0, 1.0);
    if !is_fire(p) {
        return [SWIRL * turbulence * cell; 2];
    }
    let length = gas::fire_length(p.heat_kw);
    let finer = (length / cell / SWIRL_FINENESS).clamp(0.5, 1.7);
    let force = FIRE_SWIRL * turbulence * (9.81 / length).sqrt() * cell;
    // Une flamme haute et étroite (torche) aspire l'air par moins de cellules qu'un large foyer.
    let narrow = slender(p).powf(1.6).clamp(0.9, 1.2);
    // Au-delà de 8 cellules par longueur de feu, la flamme en réclame encore, le panache moins.
    let extra = (finer * SWIRL_FINENESS / 8.0).max(1.0).powi(2);
    let plume = (0.5 * finer.powf(-1.2)).min(0.6 * finer) / extra;
    [
        0.95 * force * finer.powi(4).min(3.1 * extra) * narrow,
        force * plume,
    ]
}

/// Durée du mélange du combustible et de l'air dans une cellule, rapportée au temps que met la
/// poussée d'Archimède à la traverser. De grosses cellules (feu lointain) les étalent l'un dans
/// l'autre trop tôt, et la flamme serait trop courte : elles attendent davantage.
fn mixing_time(p: &VolumeParams, cell: f32) -> f32 {
    if !is_fire(p) {
        return 1.0;
    }
    let coarser = SWIRL_FINENESS * cell / gas::fire_length(p.heat_kw);
    // Au-dessus d'un large foyer, l'air met plus de temps à gagner le milieu de la flamme.
    let wide = slender(p).recip().clamp(1.0, 1.6).powf(0.8);
    coarser.clamp(1.0, 2.0).powf(UNMIXED) * wide / MIXING_SPEED
}

/// Itérations de pression par pas. Elles portent la pression d'une cellule à sa voisine : une grille
/// deux fois plus grossière (feu lointain) en demande deux fois moins pour la même distance.
fn pressure_iterations(p: &VolumeParams, cell: f32) -> u32 {
    let fineness = gas::fire_length(p.heat_kw) / cell;
    if is_fire(p) && fineness < 0.99 * SWIRL_FINENESS {
        (PRESSURE_ITERATIONS as f32 * fineness / 8.0).ceil() as u32
    } else {
        PRESSURE_ITERATIONS
    }
}

/// Unités des sommes entières de `sim.wgsl` : la plus grande masse attendue tient largement
/// dans 32 bits.
fn units(p: &VolumeParams) -> [f32; 4] {
    // Combustible brûlé en 30 s, bien plus que ce que la grille garde.
    let fuel = p.burst_kg.max(0.0) * 2.0 + p.heat_kw.max(0.0) * 1000.0 / gas::FUEL_HEAT * 30.0;
    let smoke = p.smoke_rate.max(0.0) * 0.001 * 120.0;
    let warm = gas::enthalpy((p.smoke_temperature + 273.15 - gas::AIR_TEMPERATURE).max(0.0));
    [
        // Une fumée tiède chauffe l'air qu'elle traverse, sans créer plus que son enthalpie.
        fuel * gas::FUEL_HEAT / gas::AIR_HEAT_CAPACITY + smoke * 1000.0 * warm.max(1.0),
        fuel * p.soot_yield.clamp(0.0, 0.5) + smoke,
        fuel,
        fuel,
    ]
    .map(|most| 1.0e9 / most.max(1e-6))
}

fn groups(cells: u32) -> u32 {
    cells.div_ceil(4)
}

impl GpuVolume {
    #[allow(clippy::too_many_lines)]
    pub(super) fn new(
        gpu: &GpuContext,
        pipelines: &Pipelines,
        grid: VolumeGrid,
        system: &VolumeSystem,
        (first_age, cycle): (f32, u32),
    ) -> Self {
        let params = system.params;
        let device = &gpu.device;
        let texture = |label: &str, dims: [u32; 3]| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d {
                        width: dims[0],
                        height: dims[1],
                        depth_or_array_layers: dims[2],
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D3,
                    format: wgpu::TextureFormat::Rgba16Float,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING
                        | wgpu::TextureUsages::STORAGE_BINDING
                        | wgpu::TextureUsages::COPY_SRC
                        | wgpu::TextureUsages::COPY_DST,
                    view_formats: &[],
                })
                .create_view(&wgpu::TextureViewDescriptor::default())
        };
        let velocity: [_; 3] =
            std::array::from_fn(|_| texture("se_render.volume_velocity", grid.dims));
        let scalars: [_; 3] =
            std::array::from_fn(|_| texture("se_render.volume_scalars", grid.dims));
        let light_view = texture("se_render.volume_light", grid.dims.map(|d| d / 2));
        let unused = texture("se_render.volume_unused", [1; 3]);
        let unused_out: [_; 2] =
            std::array::from_fn(|_| texture("se_render.volume_unused", [1; 3]));
        let buffer = |label: &str, size: u64, usage: wgpu::BufferUsages| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage: usage | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            })
        };
        let cells = u64::from(grid.cells());
        let storage = wgpu::BufferUsages::STORAGE;
        let uniforms = buffer(
            "se_render.volume_steps",
            u64::from(BATCH) * SLOT,
            wgpu::BufferUsages::UNIFORM,
        );
        let draw_uniform = buffer("se_render.volume_params", SLOT, wgpu::BufferUsages::UNIFORM);
        let coef = buffer("se_render.volume_coefficients", cells * 16, storage);
        let pressure = buffer("se_render.volume_pressure", cells * 4, storage);
        let state_cells = buffer("se_render.volume_cells", cells * 16, storage);
        let clusters = buffer(
            "se_render.volume_clusters",
            CLUSTER_COUNT as u64 * CLUSTER_BYTES,
            storage | wgpu::BufferUsages::COPY_SRC,
        );
        let layers = buffer("se_render.volume_layers", LAYER_BYTES, storage);
        let totals = buffer("se_render.volume_totals", 64, storage);
        let obstacle_buffer = obstacle_buffer(device);
        let entry = |binding, resource| wgpu::BindGroupEntry { binding, resource };
        let data = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render.volume_data"),
            layout: &pipelines.data_layout,
            entries: &[
                entry(
                    0,
                    wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: &uniforms,
                        offset: 0,
                        size: wgpu::BufferSize::new(SLOT),
                    }),
                ),
                entry(1, wgpu::BindingResource::Sampler(&pipelines.linear)),
                entry(2, coef.as_entire_binding()),
                entry(3, pressure.as_entire_binding()),
                entry(4, state_cells.as_entire_binding()),
                entry(5, obstacle_buffer.as_entire_binding()),
                entry(6, clusters.as_entire_binding()),
                entry(7, pipelines.planck.as_entire_binding()),
                entry(8, totals.as_entire_binding()),
            ],
        });
        let group = |views| pipelines.grid_group(gpu, views);
        let [v0, v1, v2] = &velocity;
        let [s0, s1, s2] = &scalars;
        let [o0, o1] = &unused_out;
        let draw = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render.volume_draw"),
            layout: &pipelines.draw_layout,
            entries: &[
                entry(0, draw_uniform.as_entire_binding()),
                entry(1, pipelines.view.as_entire_binding()),
                entry(2, pipelines.planck.as_entire_binding()),
                entry(3, wgpu::BindingResource::Sampler(&pipelines.linear)),
                entry(4, wgpu::BindingResource::TextureView(v0)),
                entry(5, wgpu::BindingResource::TextureView(s0)),
                entry(6, wgpu::BindingResource::TextureView(&light_view)),
                entry(7, layers.as_entire_binding()),
            ],
        });
        let source_height = (1.2 * grid.cell).max(0.15 * params.radius);
        let mut volume = Self {
            grid,
            cycle,
            detail: Quality::Low,
            first_age,
            steps: 0,
            skipped: false,
            fraction: 0.0,
            relight: true,
            params,
            source: system.position,
            source_cells: 0,
            source_height,
            obstacles: None,
            start: group([v2, s1, &unused, v1, s0, &unused]),
            force: group([v1, s0, &unused, v2, s1, &unused]),
            project: group([v2, s1, &unused, v0, o1, &unused]),
            advect: group([v0, s1, &unused, v2, s2, &unused]),
            correct: group([v0, s1, s2, v1, s0, v2]),
            result: group([v0, s0, &unused, o0, o1, &unused]),
            uniforms,
            draw_uniform,
            obstacle_buffer,
            clusters,
            layers,
            data,
            draw,
            fields: [v0.clone(), s0.clone()],
            velocity: v1.clone(),
            inherited: None,
            work: [v2.clone(), s2.clone()],
            rough: 0,
            unused: unused.clone(),
            light_view,
            readback: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("se_render.volume_readback"),
                size: CLUSTER_COUNT as u64 * CLUSTER_BYTES,
                usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            state: Arc::new(AtomicU8::new(FREE)),
            pending_age: 0.0,
            pending_brightness: 0.0,
            report: None,
        };
        volume.source_cells = volume.count_source_cells();
        volume
    }

    /// Le gaz reste où il est ; ses positions sont mesurées depuis une origine déplacée de
    /// `delta`.
    pub(super) fn move_origin(&mut self, delta: Vec3) {
        self.grid.origin -= delta;
        self.source -= delta;
        if let Some(report) = self.report.as_mut() {
            report.light_position -= delta;
        }
    }

    /// Même volume dans une autre grille, où le gaz garde sa place dans le monde : la source a
    /// bougé, ou le détail a changé.
    pub(super) fn moved_to(
        &self,
        gpu: &GpuContext,
        pipelines: &Pipelines,
        system: &VolumeSystem,
        grid: VolumeGrid,
    ) -> Self {
        // Le pas dépend du détail : même nombre de pas, même âge.
        let first_age = self.age() - self.steps as f32 * grid.step;
        let mut next = Self::new(gpu, pipelines, grid, system, (first_age, self.cycle));
        next.steps = self.steps;
        next.skipped = true;
        next.report = self.report;
        next.rough = 3;
        next.inherited = Some(Inherited {
            grid: self.grid,
            fields: self.states(),
            pressure: false,
        });
        next
    }

    /// Déplace la grille sans en créer d'autre : torche tenue en main, voiture en feu.
    pub(super) fn slide(&mut self, grid: VolumeGrid) {
        self.skipped = true;
        self.inherited = Some(Inherited {
            grid: self.grid,
            fields: self.states(),
            pressure: true,
        });
        self.grid = grid;
    }

    /// Vitesse affichée, vitesse d'où part le prochain pas, scalaires.
    fn states(&self) -> [wgpu::TextureView; 3] {
        let [shown, scalars] = self.fields.clone();
        [shown, self.velocity.clone(), scalars]
    }

    /// Relit l'état d'une autre grille aux mêmes places du monde.
    fn inherit(
        &mut self,
        gpu: &GpuContext,
        pipelines: &Pipelines,
        step: &StepParams,
        groups: [u32; 3],
    ) {
        let uniform = self.uniform(step, self.steps);
        let Some(from) = self.inherited.take() else {
            return;
        };
        gpu.queue
            .write_buffer(&self.uniforms, 0, bytemuck::bytes_of(&uniform));
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("se_render.volume_inherit"),
            });
        let [work_velocity, work_scalars] = &self.work;
        let [shown, moving, scalars] = &from.fields;
        let copy = |encoder: &mut wgpu::CommandEncoder, a: &wgpu::TextureView, b| {
            let b: &wgpu::TextureView = b;
            encoder.copy_texture_to_texture(
                a.texture().as_image_copy(),
                b.texture().as_image_copy(),
                a.texture().size(),
            );
        };
        // Les scalaires ne sont remplacés qu'à la fin : les deux passes les lisent.
        for (velocity, into) in [(shown, &self.fields[0]), (moving, &self.velocity)] {
            let group = pipelines.grid_group(
                gpu,
                [
                    velocity,
                    scalars,
                    &self.unused,
                    work_velocity,
                    work_scalars,
                    &self.unused,
                ],
            );
            {
                let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some("se_render.volume_inherit"),
                    timestamp_writes: None,
                });
                pass.set_pipeline(&pipelines.sim.inherit);
                pass.set_bind_group(0, &self.data, &[0]);
                pass.set_bind_group(1, &group, &[]);
                pass.dispatch_workgroups(groups[0], groups[1], groups[2]);
            }
            copy(&mut encoder, work_velocity, into);
        }
        copy(&mut encoder, work_scalars, &self.fields[1]);
        {
            // Obstacles de la nouvelle place, puis pression reprise comme point de départ.
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("se_render.volume_inherit"),
                timestamp_writes: None,
            });
            pass.set_bind_group(0, &self.data, &[0]);
            pass.set_bind_group(1, &self.advect, &[]);
            pass.set_pipeline(&pipelines.sim.obstacles);
            pass.dispatch_workgroups(groups[0], groups[1], groups[2]);
            pass.set_pipeline(&pipelines.sim.settle);
            pass.dispatch_workgroups(groups[0], groups[1], groups[2]);
        }
        gpu.queue.submit(std::iter::once(encoder.finish()));
    }

    /// La source est-elle la même (hors réglages lus à chaque pas) ?
    pub(super) fn same_source(&self, p: &VolumeParams) -> bool {
        let a = &self.params;
        a.radius == p.radius
            && a.burst_kg == p.burst_kg
            && a.ground == p.ground
            && a.start == p.start
            && a.prewarm == p.prewarm
            && a.repeat == p.repeat
            && a.seed == p.seed
            && (p.burst_kg <= 0.0 || a.soot_yield == p.soot_yield)
    }

    /// Âge de l'état calculé (s).
    pub(super) fn age(&self) -> f32 {
        self.first_age + self.steps as f32 * self.grid.step
    }

    /// Saute `steps` pas (fenêtre restée longtemps en arrière-plan).
    pub(super) fn skip(&mut self, steps: u32) {
        self.first_age += steps as f32 * self.grid.step;
        self.skipped = true;
    }

    /// Source finie et grille vidée : plus rien à calculer ni à dessiner.
    pub(super) fn asleep(&self, p: &VolumeParams, age: f32) -> bool {
        !super::feeding(p, age)
            && self.report.is_some_and(|r| {
                r.time > 1.0 && r.time < BURST_LIFE && r.smoke < 1e-6 && r.enthalpy < 100.0
            })
    }

    pub(super) fn draw_group(&self) -> &wgpu::BindGroup {
        &self.draw
    }

    /// Dernière mesure ; sa lumière suit l'éclat de l'image, même quand le gaz n'avance pas.
    pub(super) fn report(&self) -> Option<VolumeReport> {
        self.report.map(|r| VolumeReport {
            light: r.light * self.params.brightness,
            ..r
        })
    }

    /// Centre de la source dans le repère de la grille.
    fn source(&self) -> Vec3 {
        let at = self.source - self.grid.origin;
        // Posée au sol : le bas de la grille.
        let y = if self.params.ground { 0.0 } else { at.y };
        Vec3::new(at.x, y, at.z)
    }

    /// Cellules dans le foyer : la puissance s'y répartit sans perte (même test que `cs_force`).
    fn count_source_cells(&self) -> u32 {
        let source = self.source();
        let radius = self.source_radius();
        // Positions des centres, axe par axe.
        let centers = |axis: usize| -> Vec<f32> {
            (0..self.grid.dims[axis])
                .map(|i| self.grid.place(Vec3::splat(i as f32 + 0.5))[axis] - source[axis])
                .collect()
        };
        let [xs, ys, zs] = [0, 1, 2].map(centers);
        let layers = ys
            .iter()
            .filter(|up| (0.0..=self.source_height).contains(*up))
            .count();
        let disc = xs
            .iter()
            .flat_map(|x| zs.iter().map(move |z| x.hypot(*z)))
            .filter(|d| *d <= radius)
            .count();
        ((layers * disc) as u32).max(1)
    }

    fn source_radius(&self) -> f32 {
        // Au moins les quatre cellules du centre.
        self.params.radius.max(self.grid.cell)
    }

    fn uniform(&self, step: &StepParams, index: u32) -> StepUniform {
        let p = &step.params;
        let age = self.first_age + index as f32 * self.grid.step;
        let on = super::feeding(p, age);
        let share = |rate: f32| {
            if on {
                rate.max(0.0) * self.grid.step / self.source_cells as f32
            } else {
                0.0
            }
        };
        // Explosion : tout le combustible au premier pas, dans une boule riche.
        let burst = p.burst_kg > 0.0 && index == 0 && self.first_age < self.grid.step;
        let ball = (3.0 * p.burst_kg.max(0.0)
            / (BURST_FRACTION * gas::AIR_DENSITY * 4.0 * std::f32::consts::PI))
            .cbrt()
            .max(1.5 * self.grid.cell);
        let ball_cells = 4.0 / 3.0 * std::f32::consts::PI * ball.powi(3) / self.grid.cell.powi(3);
        let mut source = self.source();
        if p.burst_kg > 0.0 && p.ground {
            source.y = 0.0;
        }
        // Au sol, seule la moitié haute de la boule est dans la grille.
        let halves = if p.ground { 2.0 } else { 1.0 };
        let mut past = MeshUniform::from(self.inherited.as_ref().map_or(&self.grid, |i| &i.grid));
        // Unité de la quantité de mouvement : tout l'air de la zone lancé à 40 m/s tient dans 32 bits.
        let size = self.grid.size();
        past.lo[3] = 1.0e9 / (size.x * size.y * size.z * gas::AIR_DENSITY * 40.0);
        past.hi[3] = if is_fire(p) { FIRE_EDDIES } else { EDDIES };
        let swirl = swirl(p, self.grid.cell);
        StepUniform {
            mesh: MeshUniform::from(&self.grid),
            past,
            dims: [
                self.grid.dims[0],
                self.grid.dims[1],
                self.grid.dims[2],
                step.obstacles.count,
            ],
            time: [
                self.grid.step,
                age,
                RELAXATION,
                (p.seed % 997) as f32 * 3.17,
            ],
            source: source.extend(self.source_radius()).to_array(),
            feed: [
                share(p.heat_kw * 1000.0 / gas::FUEL_HEAT),
                share(p.smoke_rate * 0.001),
                if burst {
                    p.burst_kg * halves / ball_cells
                } else {
                    0.0
                },
                ball,
            ],
            fuel: [
                gas::FUEL_HEAT / gas::AIR_HEAT_CAPACITY,
                gas::FUEL_OXYGEN,
                p.soot_yield.clamp(0.0, 0.5),
                // Mélange du combustible et de l'air sous la taille d'une cellule : temps que met
                // la poussée d'Archimède à la traverser (FDS).
                (2.0 * self.grid.cell / 9.81).sqrt() * mixing_time(p, self.grid.cell),
            ],
            misc: [
                gas::enthalpy((p.smoke_temperature + 273.15 - gas::AIR_TEMPERATURE).max(0.0)),
                if burst { BURST_SPEED } else { 0.0 },
                self.source_height,
                if p.ground { 1.0 } else { 0.0 },
            ],
            wind: p
                .wind
                .extend(if p.burst_kg > 0.0 {
                    ball
                } else {
                    self.source_radius()
                })
                .to_array(),
            look: p
                .albedo
                .clamp(Vec3::ZERO, Vec3::ONE)
                .extend(p.brightness.max(0.0))
                .to_array(),
            units: units(p),
            glow: [
                gas::soot_temperature(p.soot_yield, p.burst_kg > 0.0),
                index as f32,
                swirl[0],
                swirl[1],
            ],
            air: [
                p.roughness.clamp(1e-4, 3.0),
                if p.wind_height > 0.0 {
                    let z0 = p.roughness.clamp(1e-4, 3.0);
                    1.0 / (p.wind_height / z0).ln_1p()
                } else {
                    0.0
                },
                // Le vent se compte depuis le sol sous la source.
                source.y,
                if self.inherited.as_ref().is_some_and(|i| i.pressure) {
                    1.0
                } else {
                    0.0
                },
            ],
            light: step
                .light
                .min(Vec3::splat(1e9))
                .extend(self.fraction)
                .to_array(),
        }
    }

    /// Simule `steps` pas, puis mesure le volume. `wait` : attend les mesures. `record` : note
    /// chaque pas, couche par couche.
    pub(super) fn simulate(
        &mut self,
        gpu: &GpuContext,
        pipelines: &Pipelines,
        step: &StepParams,
        steps: u32,
        wait: bool,
        record: Option<(&ComputePipeline, &wgpu::BindGroup)>,
    ) {
        self.params = step.params;
        if self.source != step.source {
            self.source = step.source;
            self.source_cells = self.count_source_cells();
        }
        let mut moved = self.obstacles.as_ref() != Some(&step.obstacles);
        if moved {
            gpu.queue.write_buffer(
                &self.obstacle_buffer,
                0,
                bytemuck::cast_slice(&step.obstacles.data),
            );
        }
        let mut first = self.obstacles.is_none();
        if moved {
            self.obstacles = Some(step.obstacles.clone());
        }
        let [x, y, z] = self.grid.dims.map(groups);
        if self.inherited.is_some() {
            self.inherit(gpu, pipelines, step, [x, y, z]);
            (first, moved) = (false, false);
        }
        let rough = self.rough;
        self.rough = rough.saturating_sub(steps);
        let half = self.grid.dims[0].div_ceil(2).div_ceil(4);
        let mut left = steps;
        let mut start = true;
        while left > 0 || (start && first) {
            let batch = left.min(BATCH);
            for i in 0..batch.max(1) {
                let uniform = self.uniform(step, self.steps + i);
                gpu.queue.write_buffer(
                    &self.uniforms,
                    u64::from(i) * SLOT,
                    bytemuck::bytes_of(&uniform),
                );
            }
            let mut encoder = gpu
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("se_render.volume"),
                });
            {
                let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some("se_render.volume_sim"),
                    timestamp_writes: None,
                });
                let sim = &pipelines.sim;
                let run = |pass: &mut wgpu::ComputePass<'_>,
                           slot: u32,
                           pipeline: &ComputePipeline,
                           group: &wgpu::BindGroup,
                           size: [u32; 3]| {
                    pass.set_pipeline(pipeline);
                    pass.set_bind_group(0, &self.data, &[slot * SLOT as u32]);
                    pass.set_bind_group(1, group, &[]);
                    pass.dispatch_workgroups(size[0], size[1], size[2]);
                };
                let all = [x, y, z];
                if start && first {
                    run(&mut pass, 0, &sim.init, &self.start, all);
                } else if start && moved {
                    run(&mut pass, 0, &sim.obstacles, &self.start, all);
                }
                for i in 0..batch {
                    run(&mut pass, i, &sim.force, &self.force, all);
                    run(&mut pass, i, &sim.divergence, &self.project, all);
                    let burst = self.params.burst_kg > 0.0 && self.steps + i < 15;
                    let iterations = if self.steps + i < 3 || i < rough || burst {
                        PRESSURE_ITERATIONS_START
                    } else {
                        pressure_iterations(&self.params, self.grid.cell)
                    };
                    for _ in 0..iterations {
                        run(&mut pass, i, &sim.red, &self.project, [half, y, z]);
                        run(&mut pass, i, &sim.black, &self.project, [half, y, z]);
                    }
                    run(&mut pass, i, &sim.project, &self.project, all);
                    run(&mut pass, i, &sim.total_before, &self.advect, all);
                    run(&mut pass, i, &sim.advect, &self.advect, all);
                    run(&mut pass, i, &sim.correct, &self.correct, all);
                    run(&mut pass, i, &sim.total_after, &self.force, all);
                    run(&mut pass, i, &sim.total_ratio, &self.force, [1; 3]);
                    if let Some((pipeline, trace)) = record {
                        pass.set_pipeline(pipeline);
                        pass.set_bind_group(0, &self.data, &[i * SLOT as u32]);
                        pass.set_bind_group(1, &self.result, &[]);
                        pass.set_bind_group(2, trace, &[]);
                        pass.dispatch_workgroups(1, self.grid.dims[1], 1);
                    }
                }
                start = false;
                left -= batch;
                if left == 0 && batch > 0 {
                    run(&mut pass, batch - 1, &sim.reduce, &self.result, CLUSTERS);
                }
            }
            self.steps += batch;
            let measure = left == 0 && batch > 0 && self.state.load(Ordering::Acquire) == FREE;
            if measure {
                encoder.copy_buffer_to_buffer(
                    &self.clusters,
                    0,
                    &self.readback,
                    0,
                    CLUSTER_COUNT as u64 * CLUSTER_BYTES,
                );
            }
            gpu.queue.submit(std::iter::once(encoder.finish()));
            if measure {
                self.pending_age = self.age();
                self.pending_brightness = self.params.brightness;
                self.state.store(MAPPING, Ordering::Release);
                let state = Arc::clone(&self.state);
                self.readback
                    .slice(..)
                    .map_async(wgpu::MapMode::Read, move |r| {
                        state.store(if r.is_ok() { MAPPED } else { FREE }, Ordering::Release);
                    });
            }
            if batch == 0 {
                break;
            }
        }
        if wait && self.state.load(Ordering::Acquire) == MAPPING {
            #[cfg(not(target_arch = "wasm32"))]
            let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
            self.read();
        }
        // État lu par l'éclairage et l'affichage de l'image.
        let shown = self.uniform(step, self.steps.max(1));
        // Sa propre lampe, telle qu'elle vient d'être mesurée : le nuage ne s'en éclaire pas,
        // il compte déjà ses flammes une à une.
        let lamp = self.lamp().map_or(step.light, |(place, _)| place);
        let shown = StepUniform {
            feed: [0.0; 4],
            light: lamp.min(Vec3::splat(1e9)).extend(self.fraction).to_array(),
            ..shown
        };
        gpu.queue
            .write_buffer(&self.draw_uniform, 0, bytemuck::bytes_of(&shown));
    }

    /// Relit les mesures arrivées, sans attendre.
    pub(super) fn poll(&mut self, gpu: &GpuContext) {
        if self.state.load(Ordering::Acquire) == MAPPING {
            let _ = gpu.device.poll(wgpu::PollType::Poll);
        }
        self.read();
    }

    fn read(&mut self) {
        if self.state.load(Ordering::Acquire) != MAPPED {
            return;
        }
        if let Ok(data) = self.readback.slice(..).get_mapped_range() {
            let clusters: &[Cluster] = bytemuck::cast_slice(&data);
            let mut r = VolumeReport {
                time: self.pending_age,
                cells: self.grid.cells(),
                ..VolumeReport::default()
            };
            let (mut place, mut weight) = (Vec3::ZERO, 0.0);
            for c in clusters {
                r.heat_release += c.power[0];
                r.radiated += c.power[1];
                r.divergence = r.divergence.max(c.power[2]);
                r.flame_volume += c.power[3];
                r.flame_tip = r.flame_tip.max(c.peak[0]);
                r.rise_speed = r.rise_speed.max(c.peak[1]);
                r.hottest = r.hottest.max(c.peak[2]);
                r.smoke += c.emission[3];
                r.enthalpy += c.escaped[3];
                let light = Vec3::new(c.escaped[0], c.escaped[1], c.escaped[2]);
                r.light += light;
                let w = light.element_sum();
                place += Vec3::new(c.center[0], c.center[1], c.center[2]) * w;
                weight += w;
            }
            r.flame_height = self.flame_height(clusters);
            if weight > 0.0 {
                r.light_position = self.grid.origin + place / weight;
            }
            // Lumière d'un éclat de 1 : l'heure change parfois sans que le gaz avance.
            r.light /= self.pending_brightness.max(1e-6);
            self.report = Some(r);
        }
        self.readback.unmap();
        self.state.store(FREE, Ordering::Release);
    }

    /// Hauteur (m, au-dessus de la source) sous laquelle 90 % de la chaleur est dégagée.
    fn flame_height(&self, clusters: &[Cluster]) -> f32 {
        let [nx, ny, _] = CLUSTERS.map(|c| c as usize);
        let mut layers = [0.0f32; CLUSTERS[1] as usize];
        for (i, c) in clusters.iter().enumerate() {
            layers[(i / nx) % ny] += c.power[0].max(0.0);
        }
        let wanted = 0.9 * layers.iter().sum::<f32>();
        if wanted <= 0.0 {
            return 0.0;
        }
        let face = |i: usize| {
            let cell = i as u32 * self.grid.dims[1] / ny as u32;
            self.grid.place(Vec3::splat(cell as f32)).y
        };
        let mut below = 0.0;
        let mut top = self.grid.size().y;
        for (i, heat) in layers.iter().enumerate() {
            if below + heat >= wanted {
                let part = (wanted - below) / heat;
                top = face(i) + part * (face(i + 1) - face(i));
                break;
            }
            below += heat;
        }
        (top - self.source().y).max(0.0)
    }

    /// Position et intensité de la lampe tirée des flammes, s'il y en a.
    fn lamp(&self) -> Option<(Vec3, Vec3)> {
        let r = self.report()?;
        let intensity = r.light.max_element();
        (intensity > 1e-3 && r.light_position.is_finite() && intensity.is_finite())
            .then_some((r.light_position, r.light))
    }

    /// Lumière des flammes pour la scène.
    pub(super) fn light(&self, system: &VolumeSystem) -> Option<PointLight> {
        let (position, light) = self.lamp()?;
        let intensity = light.max_element();
        Some(PointLight {
            position,
            color: light / intensity,
            intensity,
            range: (intensity / LIGHT_CUTOFF).sqrt().clamp(2.0, 120.0),
            shadows: system.params.light_shadows,
            ..Default::default()
        })
    }

    /// État du gaz aux points `points` (monde), relu du GPU ; `None` hors de la grille.
    pub(super) fn probe(&self, gpu: &GpuContext, points: &[Vec3]) -> Vec<Option<GasState>> {
        let [w, h, d] = self.grid.dims;
        let row = (w * 8).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let slice = u64::from(row * h);
        let size = slice * u64::from(d);
        let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("se_render.volume_probe"),
            size: size * 2,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        for (i, view) in self.fields.iter().enumerate() {
            encoder.copy_texture_to_buffer(
                view.texture().as_image_copy(),
                wgpu::TexelCopyBufferInfo {
                    buffer: &buffer,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: size * i as u64,
                        bytes_per_row: Some(row),
                        rows_per_image: Some(h),
                    },
                },
                view.texture().size(),
            );
        }
        gpu.queue.submit(std::iter::once(encoder.finish()));
        buffer.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        #[cfg(not(target_arch = "wasm32"))]
        let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
        let Ok(data) = buffer.slice(..).get_mapped_range() else {
            return vec![None; points.len()];
        };
        let texel = |field: u64, c: [u32; 3]| -> [f32; 4] {
            let at = field * size
                + slice * u64::from(c[2])
                + u64::from(row * c[1])
                + u64::from(c[0] * 8);
            let at = at as usize;
            std::array::from_fn(|k| {
                half_to_f32(u16::from_le_bytes([data[at + 2 * k], data[at + 2 * k + 1]]))
            })
        };
        points
            .iter()
            .map(|p| {
                let q = self.grid.index(*p - self.grid.origin);
                if q.min_element() < 0.0 || !q.is_finite() {
                    return None;
                }
                let c = q.to_array().map(|v| v as u32);
                if c[0] >= w || c[1] >= h || c[2] >= d {
                    return None;
                }
                let next = |axis: usize| {
                    let mut n = c;
                    n[axis] = (n[axis] + 1).min(self.grid.dims[axis] - 1);
                    n
                };
                let (own, s) = (texel(0, c), texel(1, c));
                let temperature = gas::AIR_TEMPERATURE + gas::temperature_excess(s[0]);
                Some(GasState {
                    temperature,
                    // Chaque composante est sur la face basse de la cellule.
                    velocity: Vec3::from(std::array::from_fn(|a| {
                        0.5 * (own[a] + texel(0, next(a))[a])
                    })),
                    smoke: s[1] * gas::AIR_DENSITY * gas::AIR_TEMPERATURE / temperature,
                })
            })
            .collect()
    }

    pub(super) fn light_pass(
        &self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        pipelines: &Pipelines,
        scene: &VolumeScene<'_>,
    ) {
        if self.steps == 0 {
            return;
        }
        // Le premier emplacement du lot garde les réglages d'un pas : ceux de l'affichage le
        // remplacent (copie ordonnée après la simulation, déjà soumise).
        encoder.copy_buffer_to_buffer(&self.draw_uniform, 0, &self.uniforms, 0, SLOT);
        encoder.clear_buffer(&self.layers, 0, None);
        let entry = |binding, resource| wgpu::BindGroupEntry { binding, resource };
        let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render.volume_light"),
            layout: &pipelines.light_layout,
            entries: &[
                entry(0, scene.lights.as_entire_binding()),
                entry(1, wgpu::BindingResource::TextureView(scene.sun_shadows)),
                entry(2, wgpu::BindingResource::TextureView(scene.point_shadows)),
                entry(3, wgpu::BindingResource::Sampler(&pipelines.shadow)),
                entry(4, wgpu::BindingResource::TextureView(&self.light_view)),
                entry(5, self.layers.as_entire_binding()),
            ],
        });
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("se_render.volume_light"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&pipelines.sim.light);
        pass.set_bind_group(0, &self.data, &[0]);
        pass.set_bind_group(1, &self.result, &[]);
        pass.set_bind_group(2, &group, &[]);
        let [x, y, z] = self.grid.dims.map(|d| (d / 2).div_ceil(4));
        pass.dispatch_workgroups(x, y, z);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gpu_struct_sizes() {
        assert_eq!(std::mem::size_of::<StepUniform>(), 352);
        assert_eq!(std::mem::size_of::<Cluster>() as u64, CLUSTER_BYTES);
    }
}
