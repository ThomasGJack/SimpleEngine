//! Phase 174 : gravats et petits objets de décor sur la carte graphique.
//!
//! Chaque morceau est un corps rigide en forme de boîte : il tombe, roule, s'empile et se pose sur
//! le sol et le décor. Rien ne revient de la carte graphique : ces morceaux ne décident de rien
//! dans le jeu, le serveur ne les connaît pas. Le calcul est expliqué dans `sim.wgsl`.

mod draw;

use std::sync::Arc;

use glam::{Quat, Vec3};

use crate::GpuContext;
use crate::three::pipelines::ComputePipeline;

pub(crate) use draw::RubbleRenderer;
pub use draw::RubbleView;

/// Objets du décor que les morceaux touchent, au plus.
pub const MOST_SOLIDS: usize = 4096;
/// Morceaux d'un calcul, au plus : au-delà, un tampon dépasse ce que toute carte accepte.
pub const MOST_PIECES: u32 = 80_000;
/// Appuis qu'un morceau peut porter ; comme `SLOTS` dans `sim.wgsl`.
const SLOTS: u64 = 10;
/// Octets d'un morceau et d'un appui.
const BODY: u64 = 128;
const CONTACT: u64 = 160;
/// Cases d'un bloc de la somme ; comme `BLOCK` dans `sim.wgsl`.
const BLOCK: u32 = 256;
/// Cases du décor, au plus, et leurs rangs.
const ROOM_CELLS: usize = 32 * 1024;
const ROOM_ENTRIES: usize = 128 * 1024;
/// Mots d'un objet du décor.
const SOLID_WORDS: usize = 20;
/// Pas par seconde.
const STEP_RATE: f32 = 360.0;
/// Pas par image, au plus.
const MOST_STEPS: u32 = 12;
/// Vitesse d'un morceau, au plus (m/s).
const MOST_SPEED: f32 = 60.0;

/// Un morceau qui naît.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Piece {
    /// Centre, depuis le coin de la zone (m).
    pub at: Vec3,
    /// Orientation.
    pub turn: Quat,
    /// Demi-côtés (m).
    pub half: Vec3,
    /// Vitesse (m/s).
    pub velocity: Vec3,
    /// Rotation (rad/s).
    pub spin: Vec3,
    /// Masse volumique (kg/m³).
    pub density: f32,
}

/// Un objet du décor, en forme de boîte.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RubbleSolid {
    /// Centre, depuis le coin de la zone (m).
    pub at: Vec3,
    /// Orientation.
    pub turn: Quat,
    /// Demi-côtés (m).
    pub half: Vec3,
    /// Vitesse (m/s).
    pub velocity: Vec3,
    /// Rotation (rad/s).
    pub spin: Vec3,
}

/// Taille d'un calcul.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RubbleRoom {
    /// Morceaux au plus.
    pub pieces: u32,
    /// Plus grande demi-diagonale d'un morceau (m).
    pub reach: f32,
    /// Points du relief par axe ; zéro : pas de sol.
    pub floor: [u32; 2],
    /// Coin du relief, depuis celui de la zone, et écart entre deux points (m).
    pub floor_corner: Vec3,
    /// Écart entre deux points (m).
    pub floor_step: f32,
    /// Frottement des morceaux entre eux et sur le décor.
    pub friction: f32,
    /// Pesanteur (m/s²).
    pub gravity: f32,
}

/// Ce qui change à chaque image.
#[derive(Debug, Clone, Copy)]
pub struct RubbleFrame<'a> {
    /// Temps écoulé (s).
    pub dt: f32,
    /// Hauteur du sol, ligne par ligne ; vide : inchangée.
    pub floor: &'a [f32],
    /// Décor ; `None` : inchangé.
    pub solids: Option<&'a [RubbleSolid]>,
    /// Morceaux qui naissent. Quand la place manque, ils remplacent les plus anciens.
    pub births: &'a [Piece],
}

/// État d'un morceau, relu pour les essais.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PieceSample {
    /// Centre, depuis le coin de la zone (m).
    pub at: Vec3,
    /// Orientation.
    pub turn: Quat,
    /// Demi-côtés (m).
    pub half: Vec3,
    /// Vitesse (m/s).
    pub velocity: Vec3,
    /// Rotation (rad/s).
    pub spin: Vec3,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct SimUniform {
    count: [u32; 4],
    grid: [u32; 4],
    time: [f32; 4],
    soft: [f32; 4],
    scale: [f32; 4],
    floor: [f32; 4],
    floor_size: [u32; 4],
    room: [f32; 4],
    room_size: [u32; 4],
    decor_at: [u32; 4],
    firm: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct RawBody {
    at: [f32; 4],
    turn: [f32; 4],
    velocity: [f32; 4],
    spin: [f32; 4],
    half: [f32; 4],
    ease: [f32; 4],
    warm: [[f32; 4]; 2],
}

/// Cases du décor autour des objets.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct SolidGrid {
    corner: Vec3,
    cell: f32,
    size: [u32; 3],
    count: u32,
}

/// De quoi calculer n'importe quel tas.
struct Engine {
    layout: wgpu::BindGroupLayout,
    told_layout: wgpu::BindGroupLayout,
    passes: Passes,
}

struct Passes {
    count: ComputePipeline,
    sum_blocks: ComputePipeline,
    sum_all: ComputePipeline,
    sum_cells: ComputePipeline,
    place: ComputePipeline,
    find: ComputePipeline,
    tell: ComputePipeline,
    recall: ComputePipeline,
    begin: ComputePipeline,
    open: ComputePipeline,
    advance: ComputePipeline,
    rest: ComputePipeline,
    turn_over: ComputePipeline,
    finish: ComputePipeline,
}

/// Un tas de morceaux, sur la carte graphique.
pub struct RubblePool {
    room: RubbleRoom,
    engine: Arc<Engine>,
    sim: wgpu::Buffer,
    bodies: wgpu::Buffer,
    cells: wgpu::Buffer,
    /// Nombre de groupes à lancer pour tous les appuis de l'image.
    told: wgpu::Buffer,
    contacts: wgpu::Buffer,
    pushes: wgpu::Buffer,
    decor: wgpu::Buffer,
    group: wgpu::BindGroup,
    told_group: wgpu::BindGroup,
    /// Bits de la grille par axe.
    bits: [u32; 3],
    /// Morceaux en place, et celui que la prochaine naissance remplace.
    alive: u32,
    next: u32,
    solids: SolidGrid,
}

/// Bits par axe d'une grille d'environ quatre cases par morceau, plate comme un champ de gravats.
fn grid_bits(pieces: u32) -> [u32; 3] {
    let all = (pieces.max(64) * 4).next_power_of_two().ilog2().max(11);
    let y = (all - 1) / 3;
    let z = (all - y) / 2;
    [all - y - z, y, z]
}

impl RubblePool {
    /// Prépare un tas vide. `None` : la carte graphique n'a pas ce qu'il faut.
    #[must_use]
    pub fn new(gpu: &GpuContext, room: RubbleRoom) -> Option<Self> {
        if !Self::fits(gpu, &room) {
            return None;
        }
        // Dans le navigateur, wgpu reste sur un seul fil : ses types n'y sont pas `Send`.
        #[cfg_attr(target_arch = "wasm32", allow(clippy::arc_with_non_send_sync))]
        let engine = Arc::new(Engine::new(&gpu.device));
        Some(Self::on(gpu, engine, room))
    }

    /// Vrai si cette carte graphique peut calculer un tas de cette taille.
    fn fits(gpu: &GpuContext, room: &RubbleRoom) -> bool {
        let limits = gpu.device.limits();
        let flags = gpu.adapter.get_downlevel_capabilities().flags;
        flags.contains(
            wgpu::DownlevelFlags::COMPUTE_SHADERS | wgpu::DownlevelFlags::INDIRECT_EXECUTION,
        ) && (1..=MOST_PIECES).contains(&room.pieces)
            && room.reach > 0.0
            && limits.max_compute_invocations_per_workgroup >= 256
            && limits.max_storage_buffers_per_shader_stage >= 7
            && limits.max_storage_buffer_binding_size >= u64::from(room.pieces) * SLOTS * CONTACT
    }

    fn on(gpu: &GpuContext, engine: Arc<Engine>, room: RubbleRoom) -> Self {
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
        let pieces = u64::from(room.pieces);
        let bits = grid_bits(room.pieces);
        let cells = 1u64 << bits.iter().sum::<u32>();
        let points = u64::from(room.floor[0]) * u64::from(room.floor[1]);
        let words = ROOM_CELLS + 1 + ROOM_ENTRIES + MOST_SOLIDS * SOLID_WORDS;
        let sim = buffer(
            "rubble.sim",
            size_of::<SimUniform>() as u64,
            wgpu::BufferUsages::UNIFORM,
        );
        let bodies = buffer("rubble.bodies", pieces * BODY, store);
        let cells = buffer(
            "rubble.cells",
            // La table, ses blocs, puis la liste des appuis et ses deux compteurs.
            (cells + 1 + cells / u64::from(BLOCK) + 2 + pieces * SLOTS) * 4,
            store,
        );
        let told = buffer("rubble.told", 12, store | wgpu::BufferUsages::INDIRECT);
        let order = buffer("rubble.order", pieces * 16, store);
        let contacts = buffer("rubble.contacts", pieces * SLOTS * CONTACT, store);
        let pushes = buffer("rubble.pushes", pieces * 32, store);
        let decor = buffer("rubble.decor", (points + words as u64) * 4, store);
        let all = [&sim, &bodies, &cells, &order, &contacts, &pushes, &decor];
        let entries: Vec<_> = (0..)
            .zip(all)
            .map(|(binding, b)| wgpu::BindGroupEntry {
                binding,
                resource: b.as_entire_binding(),
            })
            .collect();
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("rubble.group"),
            layout: &engine.layout,
            entries: &entries,
        });
        let told_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("rubble.told_group"),
            layout: &engine.told_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: told.as_entire_binding(),
            }],
        });
        Self {
            room,
            engine,
            sim,
            bodies,
            cells,
            told,
            contacts,
            pushes,
            decor,
            group,
            told_group,
            bits,
            alive: 0,
            next: 0,
            solids: SolidGrid::default(),
        }
    }

    /// Taille du calcul.
    #[must_use]
    pub fn room(&self) -> &RubbleRoom {
        &self.room
    }

    /// Morceaux en place.
    #[must_use]
    pub fn pieces(&self) -> u32 {
        self.alive
    }

    /// Enregistre l'avance d'une image dans `encoder`.
    pub fn advance(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        frame: &RubbleFrame<'_>,
    ) {
        self.furnish(gpu, frame);
        self.born(gpu, frame.births);
        if self.alive == 0 || frame.dt <= 0.0 {
            return;
        }
        let dt = frame.dt.min(0.05);
        let steps = ((dt * STEP_RATE).round() as u32).clamp(1, MOST_STEPS);
        self.tune(gpu, dt, steps);

        let list = u64::from(self.list_start());
        encoder.clear_buffer(&self.cells, 0, Some((list + 2) * 4));
        encoder.clear_buffer(&self.pushes, 0, None);
        let p = &self.engine.passes;
        let few = Some(self.blocks().div_ceil(64));
        let wide = Some(self.alive.div_ceil(256));
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("rubble"),
            timestamp_writes: None,
        });
        pass.set_bind_group(0, &self.group, &[]);
        pass.set_bind_group(1, &self.told_group, &[]);
        let mut run = |pipeline: &ComputePipeline, groups: Option<u32>| {
            pass.set_pipeline(pipeline);
            match groups {
                Some(groups) => pass.dispatch_workgroups(groups, 1, 1),
                None => pass.dispatch_workgroups_indirect(&self.told, 0),
            }
        };
        run(&p.count, wide);
        run(&p.sum_blocks, few);
        run(&p.sum_all, Some(1));
        run(&p.sum_cells, few);
        run(&p.place, wide);
        run(&p.find, Some(self.alive.div_ceil(64)));
        run(&p.tell, Some(1));
        run(&p.recall, None);
        run(&p.begin, wide);
        for step in 1..=steps {
            run(&p.open, None);
            run(&p.advance, wide);
            run(&p.rest, None);
            run(
                if step == steps {
                    &p.finish
                } else {
                    &p.turn_over
                },
                wide,
            );
        }
    }

    /// Rang de la liste des appuis dans `cells` : après la table et ses blocs.
    fn list_start(&self) -> u32 {
        (1 << self.bits.iter().sum::<u32>()) + 1 + self.blocks()
    }

    fn blocks(&self) -> u32 {
        (1 << self.bits.iter().sum::<u32>()) / BLOCK
    }

    fn tune(&self, gpu: &GpuContext, dt: f32, steps: u32) {
        let h = dt / steps as f32;
        // Un appui souple (« soft step ») : ferme, sans rebond, à la cadence des pas. Plus ferme
        // encore contre le sol et le décor, qui portent tout le tas.
        let spring = |hertz: f32| {
            let omega = std::f32::consts::TAU * hertz;
            let a1 = 20.0 + h * omega;
            let a2 = h * omega * a1;
            [omega / a1, a2 / (1.0 + a2), 4.0, self.room.friction]
        };
        let fastest = 0.25 / h;
        let [x, y, z] = self.bits;
        let points = self.room.floor[0] * self.room.floor[1];
        let grounded = self.room.floor.iter().all(|n| *n >= 2);
        let lists = points + ROOM_CELLS as u32 + 1;
        let sim = SimUniform {
            count: [self.alive, (1 << x) - 1, (1 << y) - 1, (1 << z) - 1],
            grid: [x, x + y, 1 << (x + y + z), self.blocks()],
            time: [h, 1.0 / h, self.room.gravity, dt],
            soft: spring(fastest.min(60.0)),
            scale: [
                2.0 * self.room.reach,
                self.room.reach,
                MOST_SPEED,
                0.02 * self.room.reach,
            ],
            floor: self
                .room
                .floor_corner
                .extend(if grounded { self.room.floor_step } else { 0.0 })
                .to_array(),
            floor_size: [
                self.room.floor[0],
                self.room.floor[1],
                self.list_start(),
                self.room.pieces * SLOTS as u32,
            ],
            room: self.solids.corner.extend(self.solids.cell).to_array(),
            room_size: [
                self.solids.size[0],
                self.solids.size[1],
                self.solids.size[2],
                self.solids.count,
            ],
            decor_at: [points, lists, lists + ROOM_ENTRIES as u32, 0],
            firm: spring(fastest.min(75.0)),
        };
        gpu.queue
            .write_buffer(&self.sim, 0, bytemuck::bytes_of(&sim));
    }

    /// Envoie le sol et le décor qui ont changé.
    fn furnish(&mut self, gpu: &GpuContext, frame: &RubbleFrame<'_>) {
        let points = self.room.floor[0] as usize * self.room.floor[1] as usize;
        let floor = &frame.floor[..frame.floor.len().min(points)];
        if !floor.is_empty() {
            gpu.queue
                .write_buffer(&self.decor, 0, bytemuck::cast_slice(floor));
        }
        let Some(solids) = frame.solids else {
            return;
        };
        let solids = &solids[..solids.len().min(MOST_SOLIDS)];
        let (grid, starts, entries) = sort_solids(solids, 2.0 * self.room.reach);
        self.solids = grid;
        if solids.is_empty() {
            return;
        }
        let raw: Vec<[f32; SOLID_WORDS]> = solids.iter().map(raw_solid).collect();
        let write = |at: usize, bytes: &[u8]| {
            (gpu.queue).write_buffer(&self.decor, ((points + at) * 4) as u64, bytes);
        };
        write(0, bytemuck::cast_slice(&starts));
        write(ROOM_CELLS + 1, bytemuck::cast_slice(&entries));
        write(
            ROOM_CELLS + 1 + ROOM_ENTRIES,
            bytemuck::cast_slice(raw.as_flattened()),
        );
    }

    fn born(&mut self, gpu: &GpuContext, births: &[Piece]) {
        let room = self.room.pieces as usize;
        // Plus de naissances que de place : seules les dernières comptent.
        let births = &births[births.len().saturating_sub(room)..];
        let mut left = births;
        while !left.is_empty() {
            let at = self.next as usize;
            let (now, after) = left.split_at(left.len().min(room - at));
            left = after;
            let raw: Vec<RawBody> = (at..)
                .zip(now)
                .map(|(i, p)| raw_body(p, i, self.room.reach))
                .collect();
            let first = at as u64;
            gpu.queue
                .write_buffer(&self.bodies, first * BODY, bytemuck::cast_slice(&raw));
            // Ses anciens appuis ne sont pas les siens.
            let blank = vec![0u8; now.len() * (SLOTS * CONTACT) as usize];
            gpu.queue
                .write_buffer(&self.contacts, first * SLOTS * CONTACT, &blank);
            self.next = ((at + now.len()) % room) as u32;
            self.alive = self.alive.max((at + now.len()) as u32);
        }
    }

    /// Relit les morceaux et attend le résultat : pour les essais et les mesures, jamais en jeu.
    ///
    /// # Errors
    /// Lecture refusée par la carte graphique.
    pub fn read(&self, gpu: &GpuContext) -> Result<Vec<PieceSample>, String> {
        if self.alive == 0 {
            return Ok(Vec::new());
        }
        let raw = super::grains::fetch(gpu, &self.bodies, u64::from(self.alive) * BODY)?;
        let vec = |v: &[f32]| Vec3::new(v[0], v[1], v[2]);
        Ok(raw
            .as_chunks::<{ BODY as usize / 4 }>()
            .0
            .iter()
            .map(|b| PieceSample {
                at: vec(&b[0..]),
                turn: Quat::from_xyzw(b[4], b[5], b[6], b[7]),
                half: vec(&b[16..]),
                velocity: vec(&b[8..]),
                spin: vec(&b[12..]),
            })
            .collect())
    }
}

fn raw_body(p: &Piece, index: usize, reach: f32) -> RawBody {
    // Une boîte trop grande sortirait des cases voisines : ramenée à la taille permise.
    let half = p.half.max(Vec3::splat(1e-3));
    let half = half * (reach / half.length()).min(1.0);
    let mass = 8.0 * half.element_product() * p.density.max(1.0);
    let s = half * half;
    let inertia = Vec3::new(s.y + s.z, s.z + s.x, s.x + s.y) * (mass / 3.0);
    let seed = (index as u32).wrapping_mul(0x9e37_79b9) >> 8;
    RawBody {
        at: p.at.extend(half.length()).to_array(),
        turn: p.turn.normalize().to_array(),
        velocity: p.velocity.extend(1.0 / mass).to_array(),
        spin: p.spin.extend(0.0).to_array(),
        half: half.extend(seed as f32 / (1u32 << 24) as f32).to_array(),
        ease: (1.0 / inertia).extend(0.0).to_array(),
        warm: [[0.0; 4]; 2],
    }
}

fn raw_solid(s: &RubbleSolid) -> [f32; SOLID_WORDS] {
    let mut out = [0.0; SOLID_WORDS];
    let rows = [
        s.at.extend(0.0),
        s.turn.into(),
        s.half.extend(0.0),
        s.velocity.extend(0.0),
        s.spin.extend(0.0),
    ];
    for (to, from) in out.as_chunks_mut::<4>().0.iter_mut().zip(rows) {
        *to = from.to_array();
    }
    out
}

/// Range les objets du décor dans des cases : celles qu'un morceau de diamètre `width` dont le
/// centre s'y trouve pourrait toucher. Renvoie la grille, le début de chaque liste et les listes.
fn sort_solids(solids: &[RubbleSolid], width: f32) -> (SolidGrid, Vec<u32>, Vec<u32>) {
    let around = |s: &RubbleSolid| {
        let m = glam::Mat3::from_quat(s.turn);
        let size =
            m.x_axis.abs() * s.half.x + m.y_axis.abs() * s.half.y + m.z_axis.abs() * s.half.z;
        let size = size + Vec3::splat(width);
        (s.at - size, s.at + size)
    };
    let empty = (Vec3::INFINITY, Vec3::NEG_INFINITY);
    let (low, high) = solids
        .iter()
        .map(around)
        .fold(empty, |(low, high), (a, b)| (low.min(a), high.max(b)));
    if solids.is_empty() || !(high - low).is_finite() {
        return (SolidGrid::default(), Vec::new(), Vec::new());
    }
    let span = high - low;
    let mut cell = width.max(0.5);
    // Des cases de plus en plus larges, jusqu'à tenir dans la place prévue.
    loop {
        let size = (span / cell).ceil().max(Vec3::ONE).as_uvec3();
        let cells = size.as_u64vec3().element_product();
        if cells <= ROOM_CELLS as u64 {
            let mut lists = vec![Vec::new(); cells as usize];
            let mut total = 0;
            for (i, s) in (0u32..).zip(solids) {
                let (a, b) = around(s);
                let of = |p: Vec3| ((p - low) / cell).as_uvec3().min(size - 1);
                let (a, b) = (of(a), of(b));
                for z in a.z..=b.z {
                    for y in a.y..=b.y {
                        for x in a.x..=b.x {
                            lists[((z * size.y + y) * size.x + x) as usize].push(i);
                            total += 1;
                        }
                    }
                }
            }
            if total <= ROOM_ENTRIES || cells == 1 {
                let mut starts = vec![0u32];
                let mut entries = Vec::with_capacity(total);
                for list in lists {
                    entries.extend(list);
                    starts.push(entries.len() as u32);
                }
                let grid = SolidGrid {
                    corner: low,
                    cell,
                    size: size.to_array(),
                    count: solids.len() as u32,
                };
                return (grid, starts, entries);
            }
        }
        cell *= 1.5;
    }
}

impl Engine {
    fn new(device: &wgpu::Device) -> Self {
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let store = |read_only| wgpu::BufferBindingType::Storage { read_only };
        let mut entries = vec![entry(0, wgpu::BufferBindingType::Uniform)];
        entries.extend((1..=5).map(|b| entry(b, store(false))));
        entries.push(entry(6, store(true)));
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render.rubble_layout"),
            entries: &entries,
        });
        // À part : le compte ne peut pas être écrit et servir d'ordre dans le même calcul.
        let told_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render.rubble_told_layout"),
            entries: &[entry(0, store(false))],
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("se_render.rubble"),
            source: wgpu::ShaderSource::Wgsl(include_str!("sim.wgsl").into()),
        });
        let whole = |groups: &[Option<&wgpu::BindGroupLayout>]| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("se_render.rubble_pipeline_layout"),
                bind_group_layouts: groups,
                immediate_size: 0,
            })
        };
        let usual = whole(&[Some(&layout)]);
        let telling = whole(&[Some(&layout), Some(&told_layout)]);
        let make_on = |whole: &wgpu::PipelineLayout, entry: &str| {
            crate::three::pipelines::compute(
                device,
                &wgpu::ComputePipelineDescriptor {
                    label: Some(entry),
                    layout: Some(whole),
                    module: &module,
                    entry_point: Some(entry),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    cache: None,
                },
            )
        };
        let make = |entry: &str| make_on(&usual, entry);
        let passes = Passes {
            count: make("cs_count"),
            sum_blocks: make("cs_sum_blocks"),
            sum_all: make("cs_sum_all"),
            sum_cells: make("cs_sum_cells"),
            place: make("cs_place"),
            find: make("cs_find"),
            tell: make_on(&telling, "cs_tell"),
            recall: make("cs_recall"),
            begin: make("cs_begin"),
            open: make("cs_open"),
            advance: make("cs_advance"),
            rest: make("cs_rest"),
            turn_over: make("cs_turn_over"),
            finish: make("cs_finish"),
        };
        Self {
            layout,
            told_layout,
            passes,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_solid_is_listed_wherever_a_piece_can_touch_it() {
        let solid = |at: Vec3, half: Vec3| RubbleSolid {
            at,
            turn: Quat::from_rotation_y(0.4),
            half,
            velocity: Vec3::ZERO,
            spin: Vec3::ZERO,
        };
        let solids = [
            solid(Vec3::ZERO, Vec3::new(40.0, 0.5, 40.0)),
            solid(Vec3::new(3.0, 1.0, -7.0), Vec3::splat(0.3)),
            solid(Vec3::new(-20.0, 6.0, 9.0), Vec3::new(0.2, 6.0, 5.0)),
        ];
        let (grid, starts, entries) = sort_solids(&solids, 0.6);
        assert!(starts.len() <= ROOM_CELLS + 1 && entries.len() <= ROOM_ENTRIES);
        for (i, s) in solids.iter().enumerate() {
            for corner in 0..8 {
                let pick = |bit: u32| if corner >> bit & 1 == 1 { 1.0 } else { -1.0 };
                let p = s.at + s.turn * (s.half * Vec3::new(pick(0), pick(1), pick(2)));
                let c = ((p - grid.corner) / grid.cell).as_uvec3();
                let c = ((c.z * grid.size[1] + c.y) * grid.size[0] + c.x) as usize;
                let list = &entries[starts[c] as usize..starts[c + 1] as usize];
                assert!(list.contains(&(i as u32)), "objet {i}, coin {corner}");
            }
        }
    }

    #[test]
    fn the_grid_is_never_smaller_than_one_block() {
        for pieces in [1, 64, 5000, 50_000, MOST_PIECES] {
            let bits = grid_bits(pieces);
            let cells = 1u32 << bits.iter().sum::<u32>();
            assert!(
                cells >= 4 * pieces && cells.is_multiple_of(BLOCK),
                "{bits:?}"
            );
        }
    }
}
