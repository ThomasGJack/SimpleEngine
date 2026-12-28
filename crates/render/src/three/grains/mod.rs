//! Phase 176 : grains de sable, de neige et de boue calculés sur la carte graphique, autour du
//! joueur. Le calcul est celui de la référence sur processeur (`se_grains`), expliqué là-bas.
//!
//! Le sol au repos reste un relief ordinaire. Là où quelque chose le remue, son dessus est retiré
//! et des grains naissent à sa place ([`GrainFrame::births`]) ; quand ils se sont posés, le relief
//! remonte et les recouvre. Rien ne revient de la carte graphique : la forme du sol est décidée
//! par le serveur.

mod draw;

use std::sync::Arc;

use glam::{Quat, Vec3};
use wgpu::util::DeviceExt;

use crate::GpuContext;
use crate::three::pipelines::ComputePipeline;

pub(crate) use draw::GrainRenderer;
pub use draw::GrainView;

/// Grains par cellule au repos.
pub const PER_CELL: f32 = 8.0;
/// Solides qui touchent la matière, au plus.
pub const MOST_SOLIDS: usize = 48;
/// Grains nés par image, au plus.
pub const MOST_BIRTHS: usize = 16384;
/// Pas par image, au plus.
const MOST_STEPS: u32 = 128;
/// Pas entre deux rangements : un grain avance d'un quart de cellule par pas au plus.
const TIDY: u32 = 4;
/// Paquets de grains au plus, et octets de la fenêtre de chacun.
const BATCHES: u32 = 4096;
const WINDOW: u64 = 512 * 32;
/// Carreaux de nœuds au plus, et octets de chacun.
const TILES: u32 = 12288;
const NODES: u64 = 64 * 32;
/// Octets d'un grain.
const GRAIN: u64 = 112;
/// Traction qu'une pâte supporte, en part de son seuil : voir `se_grains::Matter::pressure`.
const STICKY: f32 = 3.0;
/// Images entre deux déplacements de la grille d'une pâte.
const WANDER: u32 = 6;
/// Repos au bout duquel un grain redevient du sol (s).
const LIFETIME: f32 = 4.0;
/// Part de la durée limite prise pour un pas.
const COURANT: f32 = 0.5;
/// Part de cellule qu'un grain parcourt en un pas, au plus ; comme `most` dans `sim.wgsl`.
const STRIDES: f32 = 0.24;
/// Écart entre deux numéros de pas dans leur tampon.
const STRIDE: u64 = 256;

/// Loi d'une matière, voir `se_grains::Nature`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GrainLaw {
    /// Tangente du frottement, ce qu'il gagne avec la vitesse, diamètre d'un grain (m).
    Dry {
        /// Tangente de l'angle de frottement.
        slope: f32,
        /// Gain au plus.
        rush: f32,
        /// Diamètre (m).
        size: f32,
    },
    /// Neige qui se tasse et se casse.
    Snow {
        /// Pente de l'état critique.
        critical: f32,
        /// Pression de tassement (Pa).
        crush: f32,
        /// Durcissement.
        harden: f32,
        /// Traction supportée (Pa).
        tension: f32,
        /// Dilatation qui casse.
        tear: f32,
    },
    /// Pâte qui coule au-delà d'un seuil (Bingham).
    Paste {
        /// Seuil (Pa).
        yield_stress: f32,
        /// Viscosité (Pa·s).
        viscosity: f32,
    },
}

/// Matière d'un calcul.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GrainMatter {
    /// Masse volumique (kg/m³).
    pub density: f32,
    /// Modules de compression et de cisaillement (Pa).
    pub bulk: f32,
    /// Module de cisaillement (Pa).
    pub shear: f32,
    /// Loi.
    pub law: GrainLaw,
}

impl GrainMatter {
    /// Vitesse du son (m/s) : elle borne la durée d'un pas.
    #[must_use]
    pub fn sound(&self) -> f32 {
        ((self.bulk + 4.0 / 3.0 * self.shear) / self.density).sqrt()
    }
}

/// Forme d'un solide, voir `se_grains::Shape`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GrainShape {
    /// Rayon.
    Ball(f32),
    /// Demi-côtés et arrondi.
    Block(Vec3, f32),
    /// Roue d'axe X : rayon et demi-largeur.
    Wheel(f32, f32),
    /// Gélule d'axe Y : rayon et demi-longueur.
    Capsule(f32, f32),
}

/// Solide qui pousse les grains, au début de l'image.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GrainSolid {
    /// Forme.
    pub shape: GrainShape,
    /// Centre, depuis le coin de la zone (m).
    pub at: Vec3,
    /// Orientation.
    pub turn: Quat,
    /// Vitesse (m/s).
    pub velocity: Vec3,
    /// Rotation (rad/s).
    pub spin: Vec3,
    /// Frottement contre lui.
    pub friction: f32,
}

/// Taille d'un calcul.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GrainRoom {
    /// Côté d'une cellule (m).
    pub cell: f32,
    /// Étendue de la zone, en carreaux de quatre cellules.
    pub tiles: [u32; 3],
    /// Grains au plus.
    pub grains: u32,
    /// Points du fond par axe, et leur écart (m).
    pub floor: [u32; 2],
    /// Écart entre deux points du fond (m).
    pub floor_step: f32,
    /// Frottement contre le fond ; négatif : la matière y colle.
    pub floor_friction: f32,
}

/// Ce qui change à chaque image. Les places partent du coin de la zone.
#[derive(Debug, Clone, Copy)]
pub struct GrainFrame<'a> {
    /// Temps écoulé (s).
    pub dt: f32,
    /// Déplacement du coin de la zone depuis l'image d'avant (m).
    pub shift: Vec3,
    /// Hauteur du fond, ligne par ligne.
    pub floor: &'a [f32],
    /// Grains qui naissent : place et tassement.
    pub births: &'a [[f32; 4]],
    /// Solides.
    pub solids: &'a [GrainSolid],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct SimUniform {
    tiles: [u32; 4],
    limits: [u32; 4],
    scale: [f32; 4],
    stiff: [f32; 4],
    tuning: [f32; 4],
    law: [f32; 4],
    law_end: [f32; 4],
    shift: [f32; 4],
    floor: [f32; 4],
    offset: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct SolidUniform {
    at: [f32; 4],
    turn: [f32; 4],
    velocity: [f32; 4],
    spin: [f32; 4],
    size: [f32; 4],
}

/// État d'un grain, relu pour les essais.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GrainSample {
    /// Place depuis le coin de la zone (m).
    pub at: Vec3,
    /// Vitesse (m/s).
    pub velocity: Vec3,
    /// Tassement acquis (logarithme).
    pub packed: f32,
}

/// De quoi calculer n'importe quelle zone.
struct Engine {
    layout: wgpu::BindGroupLayout,
    order_layout: wgpu::BindGroupLayout,
    passes: Passes,
}

struct Passes {
    birth: ComputePipeline,
    count: ComputePipeline,
    reserve: ComputePipeline,
    place: ComputePipeline,
    order: ComputePipeline,
    sorted: ComputePipeline,
    gather: ComputePipeline,
    resolve: ComputePipeline,
    scatter: ComputePipeline,
}

/// Grains d'une matière dans une zone, sur la carte graphique.
pub struct GrainPool {
    room: GrainRoom,
    matter: GrainMatter,
    engine: Arc<Engine>,
    sim: wgpu::Buffer,
    steps: wgpu::Buffer,
    solids: wgpu::Buffer,
    grains: [wgpu::Buffer; 2],
    blocks: wgpu::Buffer,
    book: wgpu::Buffer,
    feed: wgpu::Buffer,
    orders: wgpu::Buffer,
    /// Selon le tampon où sont les grains.
    groups: [wgpu::BindGroup; 2],
    order_group: wgpu::BindGroup,
    current: usize,
    /// Images calculées.
    images: u32,
    /// Solides de l'image d'avant : quand l'un d'eux s'en va, ce qu'il retenait doit bouger.
    held: usize,
    restless: bool,
    /// Repos au bout duquel un grain redevient du sol (s).
    lifetime: f32,
    /// Grains et leur nombre, tels que [`Self::remember`] les a trouvés.
    start: Option<[wgpu::Buffer; 2]>,
    /// Horodatages, voir [`Self::time_parts`].
    clock: Option<Clock>,
}

/// Horodatage de chaque calcul d'une image, pour les bancs.
struct Clock {
    marks: wgpu::QuerySet,
    out: wgpu::Buffer,
    /// Partie mesurée par chaque paire d'horodatages.
    parts: Vec<usize>,
}

/// Parties d'une image mesurées par [`GrainPool::parts`].
pub const GRAIN_PARTS: [&str; 4] = ["rangement", "efforts", "nœuds", "avance"];
/// Horodatages au plus : une image en demande au plus huit par pas.
const MOST_MARKS: u32 = MOST_STEPS * 8;

impl GrainPool {
    /// Prépare un calcul vide. `None` : la carte graphique n'a pas ce qu'il faut.
    #[must_use]
    pub fn new(gpu: &GpuContext, matter: GrainMatter, room: GrainRoom) -> Option<Self> {
        if !Self::fits(gpu, &room) {
            return None;
        }
        // Dans le navigateur, wgpu reste sur un seul fil : ses types n'y sont pas `Send`.
        #[cfg_attr(target_arch = "wasm32", allow(clippy::arc_with_non_send_sync))]
        let engine = Arc::new(Engine::new(&gpu.device));
        Some(Self::on(gpu, engine, matter, room))
    }

    /// Vrai si cette carte graphique peut calculer une zone de cette taille.
    fn fits(gpu: &GpuContext, room: &GrainRoom) -> bool {
        let limits = gpu.device.limits();
        let flags = gpu.adapter.get_downlevel_capabilities().flags;
        let points = u64::from(room.floor[0]) * u64::from(room.floor[1]);
        let most = u64::from(room.grains) * GRAIN;
        flags.contains(wgpu::DownlevelFlags::COMPUTE_SHADERS)
            && limits.max_compute_workgroup_storage_size >= 16384
            && limits.max_compute_invocations_per_workgroup >= 256
            && limits.max_storage_buffers_per_shader_stage >= 8
            && limits.max_storage_buffer_binding_size >= most.max(u64::from(BATCHES) * WINDOW)
            && room.grains.div_ceil(256) <= limits.max_compute_workgroups_per_dimension
            && room.tiles.iter().all(|t| *t >= 4)
            && points >= 4
    }

    fn on(gpu: &GpuContext, engine: Arc<Engine>, matter: GrainMatter, room: GrainRoom) -> Self {
        let points = u64::from(room.floor[0]) * u64::from(room.floor[1]);
        let most = u64::from(room.grains) * GRAIN;
        let device = &gpu.device;
        let buffer = |label, size: u64, usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage: usage | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            })
        };
        let store = wgpu::BufferUsages::STORAGE;
        let uniform = wgpu::BufferUsages::UNIFORM;
        let count: u64 = room.tiles.iter().map(|t| u64::from(*t)).product();
        let sim = buffer("grains.sim", size_of::<SimUniform>() as u64, uniform);
        let steps = buffer("grains.steps", STRIDE * u64::from(MOST_STEPS), uniform);
        let solids_size = (MOST_SOLIDS * size_of::<SolidUniform>()) as u64;
        let solids = buffer("grains.solids", solids_size, uniform);
        let grains = [
            buffer("grains.a", most, store),
            buffer("grains.b", most, store),
        ];
        let blocks = buffer("grains.blocks", count * 16, store);
        let book = buffer(
            "grains.book",
            24 + u64::from(3 * BATCHES + TILES) * 4,
            store,
        );
        let windows = buffer("grains.windows", u64::from(BATCHES) * WINDOW, store);
        let flows = buffer("grains.flows", u64::from(TILES) * NODES, store);
        let feed = buffer("grains.feed", (points + 4 * MOST_BIRTHS as u64) * 4, store);
        let orders = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("grains.orders"),
            contents: bytemuck::bytes_of(&[0u32; 24]),
            usage: store | wgpu::BufferUsages::INDIRECT,
        });
        let group = |from: usize| {
            let step = wgpu::BufferBinding {
                buffer: &steps,
                offset: 0,
                size: wgpu::BufferSize::new(16),
            };
            let all = [
                whole(0, &sim),
                (1, step),
                whole(2, &solids),
                whole(3, &grains[from]),
                whole(4, &grains[1 - from]),
                whole(5, &blocks),
                whole(6, &book),
                whole(7, &windows),
                whole(8, &flows),
                whole(9, &feed),
            ]
            .map(|(binding, b)| wgpu::BindGroupEntry {
                binding,
                resource: wgpu::BindingResource::Buffer(b),
            });
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("grains.group"),
                layout: &engine.layout,
                entries: &all,
            })
        };
        let groups = [group(0), group(1)];
        let order_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("grains.orders"),
            layout: &engine.order_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: orders.as_entire_binding(),
            }],
        });
        Self {
            room,
            matter,
            engine,
            sim,
            steps,
            solids,
            grains,
            blocks,
            book,
            feed,
            orders,
            groups,
            order_group,
            current: 0,
            images: 0,
            held: 0,
            restless: false,
            lifetime: LIFETIME,
            start: None,
            clock: None,
        }
    }

    /// Mesure le temps de chaque partie du calcul, pour les bancs. Faux si la carte graphique ne
    /// sait pas horodater.
    pub fn time_parts(&mut self, gpu: &GpuContext) -> bool {
        if !crate::GpuTimer::supported(gpu) {
            return false;
        }
        self.clock = Some(Clock {
            marks: gpu.device.create_query_set(&wgpu::QuerySetDescriptor {
                label: Some("grains.clock"),
                ty: wgpu::QueryType::Timestamp,
                count: MOST_MARKS,
            }),
            out: gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("grains.clock"),
                size: u64::from(MOST_MARKS) * 8,
                usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            }),
            parts: Vec::new(),
        });
        true
    }

    /// Temps (ms) de chaque partie de la dernière image, dans l'ordre de [`GRAIN_PARTS`]. Attend
    /// la carte graphique.
    ///
    /// # Errors
    /// Lecture refusée, ou [`Self::time_parts`] pas appelé.
    pub fn parts(&self, gpu: &GpuContext) -> Result<[f64; 4], String> {
        let clock = self.clock.as_ref().ok_or("temps non mesurés")?;
        let mut sums = [0.0; 4];
        if clock.parts.is_empty() {
            return Ok(sums);
        }
        let raw = fetch(gpu, &clock.out, clock.parts.len() as u64 * 16)?;
        let period = f64::from(gpu.queue.get_timestamp_period()) * 1e-6;
        let (pairs, _) = raw.as_chunks::<4>();
        for (part, pair) in clock.parts.iter().zip(pairs) {
            let [a, b, c, d] = pair.map(|v| u64::from(v.to_bits()));
            sums[*part] += (c | d << 32).saturating_sub(a | b << 32) as f64 * period;
        }
        Ok(sums)
    }

    /// Taille du calcul.
    #[must_use]
    pub fn room(&self) -> &GrainRoom {
        &self.room
    }

    /// Volume d'un grain (m³).
    #[must_use]
    pub fn grain_volume(&self) -> f32 {
        self.room.cell.powi(3) / PER_CELL
    }

    /// Garde les grains au repos `seconds` secondes avant d'en refaire du sol.
    pub fn keep_for(&mut self, seconds: f32) {
        self.lifetime = seconds;
    }

    /// Calcule tous les grains, même ceux qui dorment loin de ce qui bouge : pour comparer.
    pub fn compute_all(&mut self, all: bool) {
        self.restless = all;
    }

    /// Garde l'état présent, une seule fois, pour y revenir avec [`Self::rewind`].
    pub fn remember(&mut self, gpu: &GpuContext) {
        if self.start.is_some() {
            return;
        }
        let copy = |size| {
            gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("grains.start"),
                size,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            })
        };
        let start = [copy(self.grains[0].size()), copy(4)];
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        encoder.copy_buffer_to_buffer(&self.grains[self.current], 0, &start[0], 0, None);
        encoder.copy_buffer_to_buffer(&self.book, 0, &start[1], 0, 4);
        gpu.queue.submit([encoder.finish()]);
        self.start = Some(start);
    }

    /// Revient à l'état gardé, sans rien recréer. Faux si aucun ne l'est.
    pub fn rewind(&mut self, gpu: &GpuContext) -> bool {
        let Some([grains, count]) = &self.start else {
            return false;
        };
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        encoder.copy_buffer_to_buffer(grains, 0, &self.grains[self.current], 0, None);
        encoder.copy_buffer_to_buffer(count, 0, &self.book, 0, 4);
        gpu.queue.submit([encoder.finish()]);
        // La première image réveille tout.
        self.held = usize::MAX;
        true
    }

    /// Pas nécessaires pour `dt` secondes si rien ne va plus vite que `speed` (m/s).
    #[must_use]
    pub fn steps_for(&self, dt: f32, speed: f32) -> u32 {
        // La grille suit la matière : seul le son compte vraiment, tant qu'un grain reste dans la
        // part de cellule permise. La somme des deux, d'usage, sert de borne basse.
        let (cell, sound) = (self.room.cell, self.matter.sound());
        let heard = COURANT * cell / (sound + 0.25 * speed);
        let moved = STRIDES * cell / speed.max(1e-3);
        let longest = heard.min(moved).max(COURANT * cell / (sound + speed));
        (dt / longest).ceil().clamp(1.0, MOST_STEPS as f32) as u32
    }

    /// Enregistre l'avance d'une image dans `encoder`.
    pub fn advance(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        frame: &GrainFrame<'_>,
    ) {
        let solids = &frame.solids[..frame.solids.len().min(MOST_SOLIDS)];
        let births = &frame.births[..frame.births.len().min(MOST_BIRTHS)];
        let speed = solids
            .iter()
            .map(pace)
            .fold(2.0, f32::max)
            .min(self.matter.sound());
        let steps = self.steps_for(frame.dt.min(0.05), speed);
        let step = frame.dt.min(0.05) / steps as f32;
        let all = self.restless || solids.len() < self.held;
        self.held = solids.len();
        self.upload(gpu, frame, (solids, births), (step, steps, all));
        self.images = self.images.wrapping_add(1);

        if !births.is_empty() {
            let groups = (births.len() as u32).div_ceil(256);
            self.run(
                encoder,
                0,
                &[(&self.engine.passes.birth, Run::Groups(groups))],
            );
        }
        if let Some(clock) = &mut self.clock {
            clock.parts.clear();
        }
        let p = &Arc::clone(&self.engine).passes;
        for at in 0..steps {
            if at.is_multiple_of(TIDY) {
                encoder.clear_buffer(&self.blocks, 0, None);
                encoder.clear_buffer(&self.book, 4, Some(20));
                self.timed(
                    encoder,
                    (at, 0),
                    &[
                        (&p.order, Run::Order),
                        (&p.count, Run::Told(0)),
                        (&p.order, Run::Order),
                        (&p.reserve, Run::Told(1)),
                        (&p.order, Run::Order),
                        (&p.place, Run::Told(0)),
                        (&p.sorted, Run::Order),
                    ],
                );
                self.current = 1 - self.current;
            }
            let step = [
                (&p.gather, Run::Told(6)),
                (&p.resolve, Run::Told(3)),
                (&p.scatter, Run::Told(7)),
            ];
            if self.clock.is_some() {
                for (part, one) in step.into_iter().enumerate() {
                    self.timed(encoder, (at, part + 1), &[one]);
                }
            } else {
                self.run(encoder, at, &step);
            }
        }
        if let Some(clock) = &self.clock {
            let marks = clock.parts.len() as u32 * 2;
            encoder.resolve_query_set(&clock.marks, 0..marks, &clock.out, 0);
        }
    }

    /// Comme [`Self::run`], en notant le temps pris par la partie `part` si on le demande.
    fn timed(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        (at, part): (u32, usize),
        passes: &[(&ComputePipeline, Run)],
    ) {
        let next = self.clock.as_ref().map(|c| c.parts.len() as u32 * 2);
        let next = next.filter(|n| n + 2 <= MOST_MARKS);
        self.pass(encoder, (at, next), passes);
        if next.is_some()
            && let Some(clock) = &mut self.clock
        {
            clock.parts.push(part);
        }
    }

    fn run(&self, encoder: &mut wgpu::CommandEncoder, at: u32, passes: &[(&ComputePipeline, Run)]) {
        self.pass(encoder, (at, None), passes);
    }

    fn pass(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        (at, mark): (u32, Option<u32>),
        passes: &[(&ComputePipeline, Run)],
    ) {
        let marks = self.clock.as_ref().zip(mark);
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("grains"),
            timestamp_writes: marks.map(|(clock, mark)| wgpu::ComputePassTimestampWrites {
                query_set: &clock.marks,
                beginning_of_pass_write_index: Some(mark),
                end_of_pass_write_index: Some(mark + 1),
            }),
        });
        let offset = (u64::from(at) * STRIDE) as u32;
        pass.set_bind_group(0, &self.groups[self.current], &[offset]);
        for (pipeline, run) in passes {
            pass.set_pipeline(pipeline);
            match run {
                Run::Groups(n) => pass.dispatch_workgroups(*n, 1, 1),
                Run::Order => {
                    pass.set_bind_group(1, &self.order_group, &[]);
                    pass.dispatch_workgroups(1, 1, 1);
                }
                Run::Told(slot) => pass.dispatch_workgroups_indirect(&self.orders, slot * 12),
            }
        }
    }

    fn upload(
        &self,
        gpu: &GpuContext,
        frame: &GrainFrame<'_>,
        (solids, births): (&[GrainSolid], &[[f32; 4]]),
        (step, steps, all): (f32, u32, bool),
    ) {
        let (room, m) = (&self.room, &self.matter);
        let points = room.floor[0] * room.floor[1];
        let toward = |time: f32| 1.0 - (-step / time).exp();
        // Mêmes réglages que `Tuning::of` de la référence.
        let (kind, law, last, parting, blend, crowd, join) = match m.law {
            GrainLaw::Dry { slope, rush, size } => {
                (0.0, [slope, rush, size, 0.0], 0.0, 0.0, 0.02, 0.08, 0.01)
            }
            GrainLaw::Snow {
                critical,
                crush,
                harden,
                tension,
                tear,
            } => (
                1.0,
                [critical, crush, harden, tension],
                tear,
                0.0,
                0.02,
                0.08,
                0.01,
            ),
            GrainLaw::Paste {
                yield_stress,
                viscosity,
            } => (
                2.0,
                [yield_stress, viscosity, 0.0, 0.0],
                0.0,
                STICKY * yield_stress / m.bulk,
                0.1,
                0.0,
                0.01,
            ),
        };
        // Comme `Heap::wander`, mais à intervalles réguliers.
        let draw = |ratio: f64| (f64::from(self.images / WANDER) * ratio).fract() as f32;
        let offset = match m.law {
            GrainLaw::Paste { .. } => [
                draw(0.754_877_666),
                draw(0.569_840_29),
                draw(0.438_579_02),
                0.0,
            ],
            GrainLaw::Dry { .. } | GrainLaw::Snow { .. } => [0.0; 4],
        };
        let sim = SimUniform {
            tiles: [room.tiles[0], room.tiles[1], room.tiles[2], room.grains],
            limits: [BATCHES, TILES, solids.len() as u32, births.len() as u32],
            scale: [room.cell, step, 9.81, m.density],
            stiff: [m.bulk, m.shear, m.sound(), room.floor_friction],
            tuning: [1.0 - toward(blend), toward(0.001), crowd, toward(join)],
            law,
            law_end: [last, parting, f32::from(u8::from(all)), self.lifetime],
            shift: frame.shift.extend(kind).to_array(),
            floor: [
                room.floor[0] as f32,
                room.floor[1] as f32,
                room.floor_step,
                points as f32,
            ],
            offset,
        };
        let queue = &gpu.queue;
        queue.write_buffer(&self.sim, 0, bytemuck::bytes_of(&sim));
        let mut clocks = vec![0u8; (u64::from(steps) * STRIDE) as usize];
        for (i, slot) in clocks
            .as_chunks_mut::<{ STRIDE as usize }>()
            .0
            .iter_mut()
            .enumerate()
        {
            let time = i as f32 * step;
            let index = i as u32;
            slot[..4].copy_from_slice(&time.to_le_bytes());
            slot[4..8].copy_from_slice(&index.to_le_bytes());
            let span = TIDY.min(steps - index) as f32 * step;
            slot[8..12].copy_from_slice(&span.to_le_bytes());
        }
        queue.write_buffer(&self.steps, 0, &clocks);
        let solids: Vec<SolidUniform> = solids.iter().map(solid).collect();
        if !solids.is_empty() {
            queue.write_buffer(&self.solids, 0, bytemuck::cast_slice(&solids));
        }
        let floor = &frame.floor[..frame.floor.len().min(points as usize)];
        queue.write_buffer(&self.feed, 0, bytemuck::cast_slice(floor));
        if !births.is_empty() {
            // Le premier rangement déplace tous les grains, nouveaux compris.
            let births: Vec<[f32; 4]> = births
                .iter()
                .map(|b| {
                    let at = Vec3::new(b[0], b[1], b[2]) + frame.shift;
                    at.extend(b[3]).to_array()
                })
                .collect();
            queue.write_buffer(
                &self.feed,
                u64::from(points) * 4,
                bytemuck::cast_slice(&births),
            );
        }
    }

    /// Paquets de grains, et ceux d'entre eux qui bougent. Attend la carte graphique : pour les
    /// essais et les mesures.
    ///
    /// # Errors
    /// Lecture refusée par la carte graphique.
    pub fn stirred(&self, gpu: &GpuContext) -> Result<[u32; 2], String> {
        let book = fetch(gpu, &self.book, 24)?;
        let at = |i: usize| book.get(i).map_or(0, |v| v.to_bits());
        Ok([at(1), at(5)])
    }

    /// Relit les grains et attend le résultat : pour les essais et les mesures, jamais en jeu.
    ///
    /// # Errors
    /// Lecture refusée par la carte graphique.
    pub fn read(&self, gpu: &GpuContext) -> Result<Vec<GrainSample>, String> {
        let count = fetch(gpu, &self.book, 4)?;
        let count = count
            .first()
            .map_or(0, |c| c.to_bits())
            .min(self.room.grains);
        if count == 0 {
            return Ok(Vec::new());
        }
        let raw = fetch(gpu, &self.grains[self.current], u64::from(count) * GRAIN)?;
        let (grains, _) = raw.as_chunks::<{ GRAIN as usize / 4 }>();
        Ok(grains
            .iter()
            .filter(|g| g[27] >= 0.0)
            .map(|g| GrainSample {
                at: Vec3::new(g[0], g[1], g[2]),
                velocity: Vec3::new(g[4], g[5], g[6]),
                packed: g[7],
            })
            .collect())
    }
}

/// Nombre de groupes d'un calcul.
enum Run {
    Groups(u32),
    /// Écrit les ordres.
    Order,
    /// Suit l'ordre de ce rang.
    Told(u64),
}

pub(super) fn fetch(gpu: &GpuContext, from: &wgpu::Buffer, size: u64) -> Result<Vec<f32>, String> {
    let out = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("grains.read"),
        size,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    encoder.copy_buffer_to_buffer(from, 0, &out, 0, size);
    gpu.queue.submit([encoder.finish()]);
    out.map_async(wgpu::MapMode::Read, .., |_| {});
    gpu.device
        .poll(wgpu::PollType::wait_indefinitely())
        .map_err(|e| e.to_string())?;
    let bytes = out.get_mapped_range(..).map_err(|e| e.to_string())?;
    Ok(bytemuck::pod_collect_to_vec(&bytes))
}

fn whole(binding: u32, buffer: &wgpu::Buffer) -> (u32, wgpu::BufferBinding<'_>) {
    (binding, buffer.as_entire_buffer_binding())
}

fn reach(shape: &GrainShape) -> f32 {
    match *shape {
        GrainShape::Ball(radius) => radius,
        GrainShape::Block(half, _) => half.length(),
        GrainShape::Wheel(radius, half) => radius.hypot(half),
        GrainShape::Capsule(radius, half) => radius + half,
    }
}

/// Vitesse la plus forte d'un solide là où il touche la matière. Une roue la touche par le bas :
/// en roulant, son dessus va deux fois plus vite qu'elle, son dessous ne bouge presque pas.
fn pace(s: &GrainSolid) -> f32 {
    let GrainShape::Wheel(radius, half) = s.shape else {
        return s.velocity.length() + s.spin.length() * reach(&s.shape);
    };
    let [axle, up, along] = [Vec3::X, Vec3::Y, Vec3::Z].map(|a| s.turn * a);
    (0..24)
        .map(|i| (i as f32 * std::f32::consts::TAU / 24.0).sin_cos())
        .map(|(sin, cos)| up * cos + along * sin)
        .filter(|way| way.y <= 0.05)
        .flat_map(|way| [way * radius + axle * half, way * radius - axle * half])
        .map(|arm| (s.velocity + s.spin.cross(arm)).length())
        .fold(s.velocity.length(), f32::max)
}

fn solid(s: &GrainSolid) -> SolidUniform {
    let (kind, size) = match s.shape {
        GrainShape::Ball(radius) => (0.0, [radius, 0.0, 0.0, 0.0]),
        GrainShape::Block(half, round) => (1.0, half.extend(round).to_array()),
        GrainShape::Wheel(radius, half) => (2.0, [radius, half, 0.0, 0.0]),
        GrainShape::Capsule(radius, half) => (3.0, [radius, half, 0.0, 0.0]),
    };
    SolidUniform {
        at: s.at.extend(kind).to_array(),
        turn: s.turn.to_array(),
        velocity: s.velocity.extend(s.friction).to_array(),
        spin: s.spin.extend(reach(&s.shape)).to_array(),
        size,
    }
}

fn storage(binding: u32, read_only: bool) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    let uniform = |binding, has_dynamic_offset| wgpu::BindGroupLayoutEntry {
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset,
            min_binding_size: None,
        },
        ..storage(binding, false)
    };
    let mut entries = vec![uniform(0, false), uniform(1, true), uniform(2, false)];
    entries.extend((3..=8).map(|b| storage(b, false)));
    entries.push(storage(9, true));
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("se_render.grains_layout"),
        entries: &entries,
    })
}

impl Engine {
    fn new(device: &wgpu::Device) -> Self {
        let layout = layout(device);
        let order_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render.grains_orders"),
            entries: &[storage(0, false)],
        });
        let passes = passes(device, &layout, &order_layout);
        Self {
            layout,
            order_layout,
            passes,
        }
    }
}

fn passes(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    orders: &wgpu::BindGroupLayout,
) -> Passes {
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("se_render.grains"),
        source: wgpu::ShaderSource::Wgsl(include_str!("sim.wgsl").into()),
    });
    let of = |groups: &[Option<&wgpu::BindGroupLayout>]| {
        device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("se_render.grains_pipeline_layout"),
            bind_group_layouts: groups,
            immediate_size: 0,
        })
    };
    let (plain, telling) = (of(&[Some(layout)]), of(&[Some(layout), Some(orders)]));
    let make = |entry: &str| {
        let tells = matches!(entry, "cs_order" | "cs_sorted");
        crate::three::pipelines::compute(
            device,
            &wgpu::ComputePipelineDescriptor {
                label: Some(entry),
                layout: Some(if tells { &telling } else { &plain }),
                module: &module,
                entry_point: Some(entry),
                // Chaque calcul remplit lui-même sa mémoire de groupe, à plusieurs fils.
                compilation_options: wgpu::PipelineCompilationOptions {
                    zero_initialize_workgroup_memory: false,
                    ..Default::default()
                },
                cache: None,
            },
        )
    };
    Passes {
        birth: make("cs_birth"),
        count: make("cs_count"),
        reserve: make("cs_reserve"),
        place: make("cs_place"),
        order: make("cs_order"),
        sorted: make("cs_sorted"),
        gather: make("cs_gather"),
        resolve: make("cs_resolve"),
        scatter: make("cs_scatter"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rolling_wheel_is_slow_where_it_touches() {
        let wheel = |speed: f32, spin: f32| GrainSolid {
            shape: GrainShape::Wheel(0.33, 0.1),
            at: Vec3::ZERO,
            turn: Quat::IDENTITY,
            velocity: Vec3::Z * speed,
            spin: Vec3::X * spin,
            friction: 0.7,
        };
        // Elle roule : au plus à hauteur du moyeu, la vitesse vaut √2 fois la sienne.
        let rolls = pace(&wheel(3.0, 3.0 / 0.33));
        assert!((rolls - 3.0 * 2f32.sqrt()).abs() < 0.2, "{rolls}");
        // Elle patine sur place : tout son tour va aussi vite.
        let spins = pace(&wheel(0.0, 20.0));
        assert!((spins - 6.6).abs() < 0.1, "{spins}");
    }
}
