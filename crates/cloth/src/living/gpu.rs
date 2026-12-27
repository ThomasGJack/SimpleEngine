//! Tissu vivant sur carte graphique : toutes les pièces de tous les porteurs avancent ensemble,
//! avec les étapes de [`super::Loom`] (`loom.wgsl`).

use std::collections::HashMap;
use std::fmt::Write;
use std::sync::{Arc, Mutex, PoisonError};

use glam::{Mat4, Vec3};
use se_render::{GpuContext, GpuTimer};

use super::body::{JOINED, RIM};
use super::cpu::{
    APART, CELL, CREASE, DEEPEST, EDGE, FACING, HALF_AIR, NONE, OVER, PART, PLATE, SEARCH,
    SHORTEST, SLACK, SLID, SPREAD, WAKE, WAKE_REACH, bend_limit, neighbours,
};
use super::{BUCKLED, Body, Breeze, STEP, Shape, Wear};
use crate::ClothError;

/// Groupes de calcul sur une ligne de la grille.
const GROUPS_WIDE: u32 = 1024;
/// Mots d'une fiche.
const RECORD: usize = 77;
/// Mots de la description d'un niveau.
const MESH: usize = 19;
/// Finesses décrites dans une fiche.
const LEVELS: usize = 4;
/// Régions de l'état d'une pièce, d'un corps, et de ses triangles suivis.
const PIECE_REGIONS: u32 = 9;
const BODY_REGIONS: u32 = 4;
const TRACKS: u32 = 7;
const SHADER: &str = include_str!("loom.wgsl");
/// Taille d'un réglage de passe (alignement des décalages dynamiques).
const SLOT: usize = 256;
/// Images sur lesquelles se fait la place moyenne d'un tissu qui se pose.
const SETTLING: u32 = 15;
/// Images de repos après lesquelles les frottements internes de l'étoffe finissent de l'arrêter,
/// durée (images) de cette montée et freinage ajouté (1/s). La seconde ligne n'arrête que les rares
/// plis serrés qui trembleraient sans fin : les autres dorment déjà.
const EASING: [(f32, f32, f32); 2] = [(45.0, 60.0, 8.0), (120.0, 120.0, 60.0)];
/// Place perdue (mots) avant de resserrer les données fixes.
const WASTE: usize = 1 << 22;

/// Tenue suivie par le calcul.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct OutfitId(u64);

/// Où montrer une pièce : tampon de sommets (`Vertex3d`, usage `STORAGE`) et, pour chacun de ses
/// sommets, le sommet du maillage fin qu'il suit.
#[derive(Debug, Clone)]
pub struct Output {
    /// Tampon.
    pub buffer: wgpu::Buffer,
    /// Sommet montré → sommet du tissu.
    pub map: Arc<Vec<u32>>,
}

/// Ce que fait une tenue pendant une image.
#[derive(Debug, Clone)]
pub struct Drive<'a> {
    /// Tenue.
    pub id: OutfitId,
    /// Os à la fin de l'image, dans le repère de la tenue.
    pub bones: &'a [Mat4],
    /// Finesse et air de chaque pièce.
    pub pieces: Vec<(usize, Option<Breeze>)>,
    /// Déplacement du repère de la tenue depuis l'image précédente.
    pub shift: Vec3,
    /// Repose le tissu sur le corps (apparition, téléportation).
    pub reset: bool,
    /// Part (0 à 1) du chemin vers le corps que le tissu fait en 1/60 s : 1, il y est collé.
    pub pull: f32,
    /// Images depuis que ni le corps ni l'air ne bougent : le tissu se pose. 0 : ils bougent.
    pub quiet: u32,
}

/// Mémoire découpée en morceaux rendus et repris.
struct Pool {
    label: &'static str,
    /// Octets d'un élément.
    item: u64,
    buffer: wgpu::Buffer,
    len: u32,
    free: Vec<(u32, u32)>,
}

impl Pool {
    fn new(gpu: &GpuContext, label: &'static str, item: u64, len: u32) -> Self {
        Self {
            label,
            item,
            buffer: Self::make(gpu, label, u64::from(len) * item),
            len,
            free: vec![(0, len)],
        }
    }

    fn make(gpu: &GpuContext, label: &str, size: u64) -> wgpu::Buffer {
        gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size,
            usage: wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::COPY_DST
                | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        })
    }

    /// Réserve `count` éléments ; agrandit le tampon au besoin, dans la limite de la carte.
    fn take(&mut self, gpu: &GpuContext, count: u32) -> Option<u32> {
        loop {
            if let Some(k) = self.free.iter().position(|(_, n)| *n >= count) {
                let (at, n) = self.free[k];
                if n == count {
                    self.free.remove(k);
                } else {
                    self.free[k] = (at + count, n - count);
                }
                return Some(at);
            }
            // Deux fois plus grand, ou tout ce que la carte accepte.
            let limits = gpu.device.limits();
            let most = (limits.max_storage_buffer_binding_size).min(limits.max_buffer_size);
            let most = u32::try_from(most / self.item).unwrap_or(u32::MAX);
            let len = (self.len.saturating_mul(2).min(most)).max(self.len.checked_add(count)?);
            if len > most {
                return None;
            }
            let size = u64::from(len) * self.item;
            let bigger = Self::make(gpu, self.label, size);
            let mut encoder = gpu.device.create_command_encoder(&Default::default());
            encoder.copy_buffer_to_buffer(&self.buffer, 0, &bigger, 0, self.buffer.size());
            gpu.queue.submit([encoder.finish()]);
            self.buffer = bigger;
            let old = self.len;
            self.len = len;
            self.give(old, len - old);
        }
    }

    fn give(&mut self, at: u32, count: u32) {
        let k = self.free.partition_point(|(a, _)| *a < at);
        self.free.insert(k, (at, count));
        if k + 1 < self.free.len() && at + count == self.free[k + 1].0 {
            self.free[k].1 += self.free[k + 1].1;
            self.free.remove(k + 1);
        }
        if k > 0 && self.free[k - 1].0 + self.free[k - 1].1 == at {
            self.free[k - 1].1 += self.free[k].1;
            self.free.remove(k);
        }
    }
}

/// Coupe rangée dans les données fixes.
#[derive(Debug, Clone, Copy, Default)]
struct ShapeAt {
    meshes: [u32; LEVELS],
    rest: u32,
    leash: u32,
}

#[derive(Debug, Clone, Copy, Default)]
struct BodyAt {
    faces: u32,
    ring_start: u32,
    rings: u32,
    open: u32,
    seeds: u32,
    rest: u32,
    skin: u32,
    across: u32,
}

/// Données fixes, partagées par tous ceux qui portent la même chose.
#[derive(Default)]
struct Fixed {
    words: Vec<u32>,
    sent: usize,
    shapes: HashMap<usize, (Arc<Shape>, ShapeAt)>,
    bodies: HashMap<usize, (Arc<Body>, BodyAt)>,
    skins: HashMap<usize, (Arc<Vec<se_render::SkinVertex>>, u32)>,
    lists: HashMap<usize, (Arc<Vec<u32>>, u32)>,
}

/// Triangles à tendre, avec tout ce qu'il faut pour le faire : coins, inverse de repos, inverses
/// des masses, souplesses (chaîne, trame, entre les deux, biais).
fn spans(shape: &Shape, mesh: &super::shape::Mesh) -> Vec<u32> {
    let f = &shape.fabric;
    let [warp, weft] = f.stretch;
    let det = warp * weft - f.coupling * f.coupling;
    let inverse = |i: u32| match shape.held[i as usize] {
        held if held >= 1.0 => 0.0,
        _ => 1.0 / (mesh.area[i as usize] * f.density),
    };
    (mesh.panels.iter())
        .flat_map(|p| {
            let scale = 1.0 / (p.area * STEP * STEP);
            let [a, b, c] = p.corners;
            let [m0, m1, m2, m3] = p.inverse;
            let soft = [weft / det, warp / det, f.coupling / det, 1.0 / f.shear].map(|s| s * scale);
            let numbers = [m0, m1, m2, m3, inverse(a), inverse(b), inverse(c)];
            ([a, b, c].into_iter()).chain(numbers.into_iter().chain(soft).map(f32::to_bits))
        })
        .collect()
}

/// Triangles voisins de chaque triangle, chacun suivi de ses coins : une lecture de moins à attendre.
fn ring_corners(
    rings: &super::Links,
    corners: impl Fn(u32) -> [u32; 3],
) -> impl Iterator<Item = u32> {
    rings.items.iter().flat_map(move |f| {
        let [a, b, c] = corners(*f);
        [*f, a, b, c]
    })
}

fn key<T>(of: &Arc<T>) -> usize {
    Arc::as_ptr(of) as *const () as usize
}

impl Fixed {
    fn push(&mut self, words: impl IntoIterator<Item = u32>) -> u32 {
        let at = self.words.len() as u32;
        self.words.extend(words);
        at
    }

    fn floats(&mut self, values: impl IntoIterator<Item = f32>) -> u32 {
        self.push(values.into_iter().map(f32::to_bits))
    }

    fn shape(&mut self, shape: &Arc<Shape>) -> ShapeAt {
        if let Some((_, at)) = self.shapes.get(&key(shape)) {
            return *at;
        }
        let mut at = ShapeAt {
            rest: self.floats(
                (shape.rest.iter().zip(&shape.held)).flat_map(|(p, held)| [p.x, p.y, p.z, *held]),
            ),
            leash: if shape.leashes.iter().flatten().any(|l| l.1 > 0.0) {
                self.push(
                    (shape.leashes.iter())
                        .flatten()
                        .flat_map(|(i, l)| [*i, l.to_bits()]),
                )
            } else {
                NONE
            },
            meshes: [0; LEVELS],
        };
        for (level, mesh) in shape.levels.iter().enumerate().take(LEVELS) {
            let panels = self.push(mesh.panels.iter().flat_map(|p| {
                let [a, b, c] = p.corners;
                let [m0, m1, m2, m3] = p.inverse.map(f32::to_bits);
                [a, b, c, m0, m1, m2, m3, p.area.to_bits()]
            }));
            // Les deux autres coins de chaque triangle d'un sommet, dans l'ordre.
            let fans: Vec<u32> = (0..mesh.count)
                .flat_map(|i| mesh.around.of(i).iter().map(move |f| (i as u32, *f)))
                .flat_map(|(i, f)| {
                    let [a, b, c] = mesh.panels[f as usize].corners;
                    match i {
                        _ if i == a => [b, c],
                        _ if i == b => [c, a],
                        _ => [a, b],
                    }
                })
                .collect();
            let spans = spans(shape, mesh);
            let head = [
                mesh.count as u32,
                panels,
                self.push(mesh.around.start.iter().copied()),
                self.push(mesh.around.items.iter().copied()),
                self.push(mesh.bends.start.iter().copied()),
                self.push(mesh.bends.items.iter().copied()),
                self.floats(mesh.stiffness.iter().copied()),
                self.push(mesh.rings.start.iter().copied()),
                self.push(ring_corners(&mesh.rings, |f| {
                    mesh.panels[f as usize].corners
                })),
                self.push(mesh.border.iter().map(|b| u32::from(*b))),
                self.floats(mesh.area.iter().copied()),
                mesh.edge.to_bits(),
                shape.fabric.bend.min(bend_limit(shape, mesh)).to_bits(),
                match level.checked_sub(1) {
                    Some(l) => self.push(shape.middles[l].iter().flatten().copied()),
                    None => 0,
                },
                self.push(mesh.batches.iter().copied()),
                mesh.batches.len() as u32 - 1,
                self.push(fans),
                self.push(spans),
                self.push(mesh.across.iter().flatten().copied()),
            ];
            const { assert!(MESH == 19) };
            at.meshes[level] = self.push(head);
        }
        self.shapes.insert(key(shape), (Arc::clone(shape), at));
        at
    }

    fn body(&mut self, body: &Arc<Body>) -> BodyAt {
        if let Some((_, at)) = self.bodies.get(&key(body)) {
            return *at;
        }
        let at = BodyAt {
            faces: self.push(body.faces.iter().flatten().copied()),
            ring_start: self.push(body.rings.start.iter().copied()),
            rings: self.push(ring_corners(&body.rings, |f| body.faces[f as usize])),
            open: self.push(body.open.iter().copied()),
            // Leur place au repos est à côté : la recherche les écarte sans détour.
            seeds: self.push(body.seeds.iter().flat_map(|[v, face]| {
                let at = body.rest[*v as usize].to_array().map(f32::to_bits);
                [*v, *face].into_iter().chain(at)
            })),
            rest: self.floats(
                (body.rest.iter().zip(&body.rest_normals))
                    .flat_map(|(p, n)| [p.x, p.y, p.z, n.x, n.y, n.z]),
            ),
            skin: self.influences(&body.skin),
            across: self.push(body.across.iter().flatten().copied()),
        };
        self.bodies.insert(key(body), (Arc::clone(body), at));
        at
    }

    fn influences(&mut self, skin: &[se_render::SkinVertex]) -> u32 {
        self.push(skin.iter().flat_map(|s| {
            let [a, b, c, d] = s.joints.map(|j| j.min(0xffff));
            let [p, q, r, t] = s.weights.map(f32::to_bits);
            [a | b << 16, c | d << 16, p, q, r, t]
        }))
    }

    fn skin(&mut self, skin: &Arc<Vec<se_render::SkinVertex>>) -> u32 {
        if let Some((_, at)) = self.skins.get(&key(skin)) {
            return *at;
        }
        let at = self.influences(skin);
        self.skins.insert(key(skin), (Arc::clone(skin), at));
        at
    }

    fn list(&mut self, list: &Arc<Vec<u32>>) -> u32 {
        if let Some((_, at)) = self.lists.get(&key(list)) {
            return *at;
        }
        let at = self.push(list.iter().copied());
        self.lists.insert(key(list), (Arc::clone(list), at));
        at
    }
}

struct Piece {
    wear: Wear,
    state: u32,
    tracks: u32,
    grid: u32,
    mask: u32,
    cap: u32,
    level: usize,
    output: Option<(Output, wgpu::BindGroup)>,
}

struct Outfit {
    body: Option<Worn>,
    pieces: Vec<Piece>,
    /// Mot où la carte note la plus grande vitesse de chaque pièce.
    stats: u32,
    /// Région (0 ou 1) où sont les positions.
    flip: u32,
    fresh: bool,
}

struct Worn {
    body: Arc<Body>,
    state: u32,
    grid: u32,
    mask: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Pass {
    from_t: f32,
    to_t: f32,
    flip: u32,
    first_block: u32,
    level: u32,
    step: u32,
    last: u32,
    blocks: u32,
}

/// Pièces que la carte tend à la fois, une par groupe.
const AT_ONCE: usize = 128;

/// Étapes de `loom.wgsl`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    PoseBody,
    PosePiece,
    Refine,
    Clear,
    Sort,
    LookAround,
    Predict,
    Tighten,
    TightenNear,
    TightenWide,
    HoldApart,
    Lay,
    Show,
}

impl Stage {
    /// Mémoires que voit l'étape : toutes ; la grille seulement lue ; les sommets à montrer.
    const fn bindings(self) -> usize {
        match self {
            Self::LookAround => 1,
            Self::Show => 2,
            _ => 0,
        }
    }
}

const STAGES: [(Stage, &str); 13] = [
    (Stage::PoseBody, "pose_body"),
    (Stage::PosePiece, "pose_piece"),
    (Stage::Refine, "refine"),
    (Stage::Clear, "clear"),
    (Stage::Sort, "sort"),
    (Stage::LookAround, "look_around"),
    (Stage::Predict, "predict"),
    (Stage::Tighten, "tighten"),
    (Stage::TightenNear, "tighten_near"),
    // La même étape, avec toute la mémoire de groupe de la carte.
    (Stage::TightenWide, "tighten_near"),
    (Stage::HoldApart, "hold_apart"),
    (Stage::Lay, "lay"),
    (Stage::Show, "show"),
];

/// Groupes d'une étape : première place dans la liste, nombre.
type Span = (u32, u32);

/// Étape, ses réglages, son nombre de groupes et la pièce qu'elle montre.
type Order = (Stage, u32, u32, Option<(OutfitId, usize)>);

/// Travail d'une image : groupes de 64 éléments, et étapes dans l'ordre.
#[derive(Default)]
struct Plan {
    blocks: Vec<[u32; 4]>,
    passes: Vec<u8>,
    steps: Vec<Order>,
}

impl Plan {
    /// Ajoute les groupes de `parts` (fiche, premier élément, nombre).
    fn span(&mut self, parts: impl Iterator<Item = [u32; 3]>, value: u32) -> Span {
        let first = self.blocks.len() as u32;
        for [rec, start, count] in parts {
            let mut at = 0;
            while at < count {
                self.blocks
                    .push([rec, start + at, (count - at).min(64), value]);
                at += 64;
            }
        }
        (first, self.blocks.len() as u32 - first)
    }

    /// Deux parts ajoutées l'une après l'autre, menées par le même lancement.
    fn joined(first: Span, second: Span) -> Span {
        (first.0, first.1 + second.1)
    }

    fn settings(&mut self, pass: Pass) -> u32 {
        let at = self.passes.len() as u32;
        self.passes.extend_from_slice(bytemuck::bytes_of(&pass));
        self.passes.resize(at as usize + SLOT, 0);
        at
    }

    fn stage(&mut self, stage: Stage, span: Span, pass: Pass) {
        if span.1 > 0 {
            let at = self.settings(Pass {
                first_block: span.0,
                blocks: span.1,
                ..pass
            });
            self.steps.push((stage, at, span.1, None));
        }
    }
}

/// Coût d'une étape sur une image, relevé par [`GpuLoom::profile`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StageCost {
    /// Fonction de `loom.wgsl`.
    pub name: &'static str,
    /// Lancements.
    pub launches: u32,
    /// Groupes de 64 éléments.
    pub groups: u32,
    /// Temps de carte graphique (ms).
    pub ms: f64,
}

/// Vitesses relues, dès que la carte les donne.
type Speeds = Arc<Mutex<HashMap<OutfitId, Vec<f32>>>>;

/// Calcul de tous les tissus d'un moteur de rendu.
pub struct GpuLoom {
    layout0: wgpu::BindGroupLayout,
    layout_seek: wgpu::BindGroupLayout,
    layout_shown: wgpu::BindGroupLayout,
    layout1: wgpu::BindGroupLayout,
    pipelines: Vec<wgpu::ComputePipeline>,
    fixed: Fixed,
    data: wgpu::Buffer,
    state: Pool,
    tracks: Pool,
    grid: Pool,
    /// Tampons refaits quand ils sont trop petits : fiches, groupes, os, réglages.
    frame: [wgpu::Buffer; 4],
    outfits: HashMap<OutfitId, Outfit>,
    next: u64,
    /// Sommets qu'un groupe garde dans sa mémoire, voir [`near`].
    near: [u32; 2],
    timer: Option<GpuTimer>,
    speeds: Speeds,
    reading: Arc<std::sync::atomic::AtomicU32>,
    /// Temps de chaque étape, quand on le demande.
    costs: Option<Vec<StageCost>>,
    /// Étapes sautées, pour savoir ce qu'elles coûtent.
    left_out: Vec<String>,
}

/// Mots d'une grille : ses cases, puis quatre par point (sa place et le suivant de sa case).
const fn room(cases: u32, points: u32) -> u32 {
    cases + points * 4
}

/// Sommets que tient la mémoire d'un groupe : une part ordinaire, dont la carte mène beaucoup de
/// groupes à la fois, et la plus grande.
fn near(gpu: &GpuContext) -> [u32; 2] {
    let most = gpu.device.limits().max_compute_workgroup_storage_size;
    [most.min(1 << 15) / 12, most / 12]
}

fn constants(near: u32) -> String {
    let mut out = String::new();
    for (name, value) in [
        ("STEP", STEP),
        ("CELL", CELL),
        ("SLID", SLID),
        ("OVER", OVER),
        ("RIM", RIM),
        ("HALF_AIR", HALF_AIR),
        ("SHORTEST", SHORTEST),
        ("PLATE", PLATE),
        ("WAKE", WAKE),
        ("WAKE_REACH", WAKE_REACH),
        ("SLACK", SLACK),
        ("APART", APART),
        ("FACING", FACING),
        ("PART", PART),
        ("CREASE", CREASE),
        ("EDGE", EDGE),
        ("SPREAD", SPREAD),
        ("DEEPEST", DEEPEST),
        ("BUCKLED", BUCKLED),
        ("TURN", std::f32::consts::TAU),
        ("SETTLING", SETTLING as f32 / 60.0),
    ] {
        let _ = writeln!(out, "const {name}: f32 = {value:?};");
    }
    let _ = writeln!(out, "const GROUPS_WIDE: u32 = {GROUPS_WIDE}u;");
    let _ = writeln!(out, "const SEARCH: u32 = {SEARCH}u;");
    let _ = writeln!(out, "const NEAR: u32 = {near}u;");
    let _ = writeln!(out, "const JOINED: u32 = {JOINED}u;");
    out
}

fn heads(count: u32) -> u32 {
    (count * 2).next_power_of_two().max(64)
}

impl GpuLoom {
    /// Calcul vide.
    #[must_use]
    pub fn new(gpu: &GpuContext) -> Self {
        let device = &gpu.device;
        let entry = |binding: u32, ty, dynamic| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty,
                has_dynamic_offset: dynamic,
                min_binding_size: None,
            },
            count: None,
        };
        let storage = |binding, read_only| {
            entry(
                binding,
                wgpu::BufferBindingType::Storage { read_only },
                false,
            )
        };
        let layout0 = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_cloth.loom0"),
            entries: &[
                entry(0, wgpu::BufferBindingType::Uniform, true),
                storage(1, true),
                storage(2, true),
                storage(3, true),
                storage(4, false),
                storage(5, false),
                storage(6, false),
                storage(7, true),
            ],
        });
        let layout_seek = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_cloth.seek"),
            entries: &[
                entry(0, wgpu::BufferBindingType::Uniform, true),
                storage(1, true),
                storage(2, true),
                storage(3, true),
                storage(4, false),
                storage(5, false),
                storage(6, true),
            ],
        });
        let layout_shown = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_cloth.shown"),
            entries: &[
                entry(0, wgpu::BufferBindingType::Uniform, true),
                storage(1, true),
                storage(2, true),
                storage(3, true),
                storage(4, true),
            ],
        });
        let layout1 = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_cloth.loom1"),
            entries: &[storage(0, false)],
        });
        let [module, wide] = near(gpu).map(|near| {
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("se_cloth.loom"),
                source: wgpu::ShaderSource::Wgsl((constants(near) + SHADER).into()),
            })
        });
        let layouts = [
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("se_cloth.loom"),
                bind_group_layouts: &[Some(&layout0)],
                immediate_size: 0,
            }),
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("se_cloth.loom_seek"),
                bind_group_layouts: &[Some(&layout_seek)],
                immediate_size: 0,
            }),
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("se_cloth.loom_show"),
                bind_group_layouts: &[Some(&layout_shown), Some(&layout1)],
                immediate_size: 0,
            }),
        ];
        let pipelines = STAGES
            .iter()
            .map(|(stage, name)| {
                device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some(name),
                    layout: Some(&layouts[stage.bindings()]),
                    module: match stage {
                        Stage::TightenWide => &wide,
                        _ => &module,
                    },
                    entry_point: Some(name),
                    compilation_options: wgpu::PipelineCompilationOptions {
                        zero_initialize_workgroup_memory: false,
                        ..Default::default()
                    },
                    cache: None,
                })
            })
            .collect();
        let small = |label, usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: 256,
                usage: usage | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let storage = wgpu::BufferUsages::STORAGE;
        Self {
            layout0,
            layout_seek,
            layout_shown,
            layout1,
            pipelines,
            fixed: Fixed::default(),
            data: small("se_cloth.data", storage),
            state: Pool::new(gpu, "se_cloth.state", 16, 1 << 14),
            tracks: Pool::new(gpu, "se_cloth.tracks", 4, 1 << 13),
            grid: Pool::new(gpu, "se_cloth.grid", 4, 1 << 13),
            frame: [
                small("se_cloth.records", storage),
                small("se_cloth.blocks", storage),
                small("se_cloth.bones", storage),
                small("se_cloth.passes", wgpu::BufferUsages::UNIFORM),
            ],
            outfits: HashMap::new(),
            next: 0,
            near: near(gpu),
            timer: GpuTimer::new(gpu),
            speeds: Speeds::default(),
            reading: Arc::default(),
            costs: None,
            left_out: Vec::new(),
        }
    }

    /// Ajoute une tenue, posée à la première image où elle est menée. `None` quand la carte n'a
    /// plus la place.
    ///
    /// # Errors
    /// Tampon de sortie trop petit.
    pub fn add(
        &mut self,
        gpu: &GpuContext,
        body: Option<&Arc<Body>>,
        wears: &[Wear],
        outputs: Vec<Option<Output>>,
    ) -> Result<Option<OutfitId>, ClothError> {
        let mut outputs = outputs.into_iter();
        let mut shown = Vec::new();
        for wear in wears {
            let output = outputs.next().flatten();
            if let Some(out) = &output
                && out.buffer.size() < out.map.len() as u64 * 32
            {
                return Err(ClothError::Mesh {
                    garment: wear.shape.name.clone(),
                    message: format!(
                        "tampon de rendu de {} octets pour {} sommets (32 octets chacun)",
                        out.buffer.size(),
                        out.map.len()
                    ),
                });
            }
            shown.push(output);
        }
        let id = OutfitId(self.next);
        let mut outfit = Outfit {
            body: None,
            pieces: Vec::new(),
            stats: 0,
            flip: 0,
            fresh: true,
        };
        if self.reserve(gpu, &mut outfit, body, wears, shown).is_none() {
            self.release(&outfit);
            return Ok(None);
        }
        self.next += 1;
        self.outfits.insert(id, outfit);
        Ok(Some(id))
    }

    fn reserve(
        &mut self,
        gpu: &GpuContext,
        outfit: &mut Outfit,
        body: Option<&Arc<Body>>,
        wears: &[Wear],
        shown: Vec<Option<Output>>,
    ) -> Option<()> {
        // Au moins un mot, pour que chaque tenue ait sa place.
        let stats = self.grid.take(gpu, LEVELS.max(wears.len()) as u32)?;
        outfit.stats = stats;
        if let Some(body) = body {
            let count = heads(body.seeds.len() as u32);
            let state = self.state.take(gpu, body.count as u32 * BODY_REGIONS)?;
            outfit.body = Some(Worn {
                body: Arc::clone(body),
                state,
                grid: NONE,
                mask: count - 1,
            });
            let grid = self.grid.take(gpu, room(count, body.seeds.len() as u32))?;
            if let Some(worn) = &mut outfit.body {
                worn.grid = grid;
            }
        }
        for (wear, output) in wears.iter().zip(shown) {
            let cap = wear.shape.rest.len() as u32;
            let count = heads(cap);
            let mut piece = Piece {
                wear: wear.clone(),
                state: self.state.take(gpu, cap * PIECE_REGIONS)?,
                tracks: NONE,
                grid: NONE,
                mask: count - 1,
                cap,
                level: 0,
                output: output.map(|out| {
                    let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("se_cloth.loom_show"),
                        layout: &self.layout1,
                        entries: &[wgpu::BindGroupEntry {
                            binding: 0,
                            resource: out.buffer.as_entire_binding(),
                        }],
                    });
                    (out, group)
                }),
            };
            let tracks = self.tracks.take(gpu, cap * TRACKS);
            let grid = tracks.and_then(|_| self.grid.take(gpu, room(count, cap)));
            piece.tracks = tracks.unwrap_or(NONE);
            piece.grid = grid.unwrap_or(NONE);
            outfit.pieces.push(piece);
            grid?;
        }
        Some(())
    }

    fn release(&mut self, outfit: &Outfit) {
        let wears = outfit.pieces.len();
        self.grid.give(outfit.stats, LEVELS.max(wears) as u32);
        if let Some(worn) = &outfit.body {
            let count = worn.body.count as u32 * BODY_REGIONS;
            self.state.give(worn.state, count);
            if worn.grid != NONE {
                let seeds = worn.body.seeds.len() as u32;
                self.grid.give(worn.grid, room(worn.mask + 1, seeds));
            }
        }
        for piece in &outfit.pieces {
            self.state.give(piece.state, piece.cap * PIECE_REGIONS);
            if piece.tracks != NONE {
                self.tracks.give(piece.tracks, piece.cap * TRACKS);
            }
            if piece.grid != NONE {
                self.grid.give(piece.grid, room(piece.mask + 1, piece.cap));
            }
        }
    }

    /// Retire une tenue.
    pub fn remove(&mut self, id: OutfitId) {
        if let Some(outfit) = self.outfits.remove(&id) {
            self.release(&outfit);
        }
        self.speeds
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&id);
        if self.outfits.is_empty() || self.fixed.words.len() > WASTE {
            // Ce que plus personne ne porte s'en va ; le reste est rangé à nouveau à la
            // prochaine image.
            self.fixed = Fixed::default();
        }
    }

    /// Tenues suivies.
    #[must_use]
    pub fn len(&self) -> usize {
        self.outfits.len()
    }

    /// Aucune tenue.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.outfits.is_empty()
    }

    /// Plus grande vitesse (m/s) par rapport au porteur relue pour chaque pièce, une ou deux
    /// images après le calcul.
    #[must_use]
    pub fn speeds(&self, id: OutfitId) -> Option<Vec<f32>> {
        self.speeds
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&id)
            .cloned()
    }

    /// Temps de carte graphique (ms) du dernier calcul mesuré ; `None` si elle ne sait pas le dire.
    #[must_use]
    pub fn gpu_ms(&self) -> Option<f32> {
        self.timer.as_ref()?.last_ms().map(|ms| ms as f32)
    }

    /// Attend la fin du dernier calcul et rend son temps (ms). Bancs.
    pub fn wait(&mut self, gpu: &GpuContext) -> Option<f32> {
        match &mut self.timer {
            Some(timer) => timer.poll(gpu, true).map(|ms| ms as f32),
            None => {
                let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
                None
            }
        }
    }

    /// Saute les étapes de ces noms jusqu'au prochain appel. Bancs : l'horodatage de chaque étape ne
    /// dit pas toujours vrai, le temps qu'une image gagne sans elle, si.
    pub fn leave_out(&mut self, stages: &[&str]) {
        self.left_out = stages.iter().map(|s| (*s).to_string()).collect();
    }

    /// Relève désormais le temps de chaque étape. Bancs : chaque image attend la carte.
    pub fn profile(&mut self, on: bool) {
        let can = (self.timer.is_some()).then(Vec::new);
        self.costs = if on { can } else { None };
    }

    /// Temps des étapes de la dernière image relevée ; `None` sans relevé.
    #[must_use]
    pub fn costs(&self) -> Option<&[StageCost]> {
        self.costs.as_deref()
    }

    /// Avance les tenues de `drives` d'une image de `steps` pas.
    pub fn frame(&mut self, gpu: &GpuContext, drives: &[Drive], steps: u32) {
        let drives: Vec<&Drive> = (drives.iter())
            .filter(|d| self.outfits.contains_key(&d.id))
            .collect();
        if drives.is_empty() {
            return;
        }
        let (records, bones, tasks) = self.records(&drives);
        let plan = self.plan(&tasks, steps);
        self.send(gpu, &records, &bones, &plan);
        self.record(gpu, &plan, &tasks);
        for drive in &drives {
            if let Some(outfit) = self.outfits.get_mut(&drive.id) {
                outfit.fresh = false;
                outfit.flip ^= steps & 1;
                for (piece, (level, _)) in outfit.pieces.iter_mut().zip(&drive.pieces) {
                    piece.level = (*level).min(piece.wear.shape.levels.len() - 1);
                }
            }
        }
    }

    /// Fiches des porteurs et des pièces, os à la suite.
    fn records(&mut self, drives: &[&Drive]) -> (Vec<u32>, Vec<Mat4>, Vec<Task>) {
        let mut records: Vec<u32> = Vec::new();
        let mut bones: Vec<Mat4> = Vec::new();
        let mut tasks = Vec::new();
        for drive in drives {
            let Some(outfit) = self.outfits.get(&drive.id) else {
                continue;
            };
            let first_bone = bones.len() as u32;
            bones.extend_from_slice(drive.bones);
            // Un os absent laisse le sommet au repos.
            let missing = (outfit.pieces.iter().map(|p| &p.wear.skin[..]))
                .chain(outfit.body.iter().map(|w| &w.body.skin[..]))
                .flatten()
                .flat_map(|s| s.joints)
                .max()
                .unwrap_or(0) as usize
                + 1;
            if drive.bones.len() < missing {
                bones.resize(first_bone as usize + missing, Mat4::IDENTITY);
            }
            let reset = drive.reset || outfit.fresh;
            let shift = drive.shift.to_array().map(f32::to_bits);
            let body = outfit.body.as_ref().map_or(NONE, |worn| {
                let at = self.fixed.body(&worn.body);
                let base = records.len();
                records.resize(base + RECORD, 0);
                records[base..base + 17].copy_from_slice(&[
                    worn.state,
                    worn.body.count as u32,
                    worn.grid,
                    worn.mask,
                    at.faces,
                    at.ring_start,
                    at.rings,
                    at.open,
                    at.seeds,
                    at.rest,
                    at.skin,
                    first_bone,
                    u32::from(reset),
                    shift[0],
                    shift[1],
                    shift[2],
                    at.across,
                ]);
                base as u32
            });
            let first = records.len() as u32;
            let place = |k: usize| first + (k * RECORD) as u32;
            let levels: Vec<usize> = (outfit.pieces.iter().enumerate())
                .map(|(k, p)| {
                    let wanted = drive.pieces.get(k).map_or(p.level, |d| d.0);
                    wanted.min(p.wear.shape.levels.len() - 1).min(LEVELS - 1)
                })
                .collect();
            let changed = |k: usize| levels[k] != outfit.pieces[k].level;
            for (k, piece) in outfit.pieces.iter().enumerate() {
                let shape = &piece.wear.shape;
                let at = self.fixed.shape(shape);
                let neighbours = neighbours(k, |i| outfit.pieces.get(i).map(|p| p.wear.under));
                let forget = changed(k) || neighbours.iter().flatten().any(|o| changed(*o));
                let neighbours = neighbours.map(|o| o.map_or(NONE, place));
                let air = drive.pieces.get(k).and_then(|d| d.1);
                let breeze = air.unwrap_or_else(|| Breeze::even(Vec3::ZERO));
                let f = &shape.fabric;
                let mut r = vec![
                    piece.state,
                    piece.cap,
                    piece.tracks,
                    piece.grid,
                    piece.mask,
                    levels[k] as u32,
                    shape.levels.len().min(LEVELS) as u32 - 1,
                    at.rest,
                    at.leash,
                    self.fixed.skin(&piece.wear.skin),
                    first_bone,
                    if piece.wear.starts.is_empty() {
                        NONE
                    } else {
                        body
                    },
                    neighbours[0],
                    neighbours[1],
                    if reset { 1 } else { u32::from(forget) * 2 },
                    self.fixed.list(&piece.wear.starts),
                    at.meshes[0],
                    at.meshes[1],
                    at.meshes[2],
                    at.meshes[3],
                    piece
                        .output
                        .as_ref()
                        .map_or(0, |(out, _)| self.fixed.list(&out.map)),
                    outfit.stats + k as u32,
                    u32::from(air.is_some()),
                    drive.pull.clamp(0.0, 1.0).to_bits(),
                ];
                let mut floats = vec![
                    f.density,
                    f.stretch[0],
                    f.stretch[1],
                    f.coupling,
                    f.shear,
                    f.thickness,
                    f.grip,
                    f.drag,
                ];
                floats.extend(breeze.wind.iter().flat_map(|w| w.to_array()));
                floats.extend(breeze.corners.iter().flat_map(|w| w.to_array()));
                floats.extend(breeze.carried.to_array());
                floats.extend([breeze.flutter, breeze.phase, breeze.sway]);
                floats.extend(drive.shift.to_array());
                floats.push(breeze.turning() * STEP);
                r.extend(floats.iter().map(|v| v.to_bits()));
                r.push(outfit.flip);
                r.extend(&neighbours[2..]);
                let weight = match drive.quiet {
                    0 => 0.0,
                    n => 1.0 / n.min(SETTLING) as f32,
                };
                let slowing: f32 = (EASING.iter())
                    .map(|(after, rise, most)| {
                        ((drive.quiet as f32 - after) / rise).clamp(0.0, 1.0) * most
                    })
                    .sum();
                r.extend([weight.to_bits(), (1.0 - slowing * STEP).to_bits()]);
                debug_assert_eq!(r.len(), RECORD);
                records.extend(r);
                let last = shape.levels.len().min(LEVELS) - 1;
                // Une pièce qui s'affine part de ce que montrait sa finesse d'avant.
                tasks.push(Task {
                    id: drive.id,
                    piece: k,
                    rec: place(k),
                    level: levels[k],
                    finest: last,
                    body: (k == 0 && body != NONE).then_some(body),
                    seeds: outfit
                        .body
                        .as_ref()
                        .map_or(0, |w| w.body.seeds.len() as u32),
                    skin: outfit.body.as_ref().map_or(0, |w| w.body.count as u32),
                    body_grid: outfit
                        .body
                        .as_ref()
                        .map_or([0; 2], |w| [w.grid, w.mask + 1]),
                    grid: [piece.grid, piece.mask + 1],
                    stat: outfit.stats + k as u32,
                    layers: neighbours.map(|o| o != NONE),
                    shape: Arc::clone(shape),
                    shown: piece.output.as_ref().map_or(0, |(o, _)| o.map.len() as u32),
                });
            }
        }
        (records, bones, tasks)
    }

    fn plan(&mut self, tasks: &[Task], steps: u32) -> Plan {
        let mut plan = Plan::default();
        let base = Pass {
            from_t: 0.0,
            to_t: 0.0,
            flip: 0,
            first_block: 0,
            level: 0,
            step: 0,
            last: 0,
            blocks: 0,
        };
        let count = |t: &Task, level: usize| t.shape.levels[level].count as u32;
        let skins = plan.span(tasks.iter().filter_map(|t| Some([t.body?, 0, t.skin])), 0);
        plan.stage(Stage::PoseBody, skins, base);
        let all = plan.span(tasks.iter().map(|t| [t.rec, 0, count(t, t.finest)]), 0);
        plan.stage(Stage::PosePiece, all, base);
        // Cases vides, puis repères de la peau et sommets.
        let grids = tasks.iter().flat_map(|t| {
            let body = t.body.map(|_| t.body_grid);
            [Some(t.grid), body].into_iter().flatten()
        });
        let empty = plan.span(grids.map(|[at, n]| [at, 0, n]), NONE);
        let still = plan.span(tasks.iter().map(|t| [t.stat, 0, 1]), 0);
        plan.stage(Stage::Clear, Plan::joined(empty, still), base);
        let seeds = plan.span(tasks.iter().filter_map(|t| Some([t.body?, 0, t.seeds])), 1);
        let moving = plan.span(tasks.iter().map(|t| [t.rec, 0, count(t, t.level)]), 0);
        plan.stage(Stage::Sort, Plan::joined(seeds, moving), base);
        // Chaque recherche a ses groupes : peau, repli, puis chaque couche voisine.
        let part = |t: &Task| [t.rec, 0, count(t, t.level)];
        let dressed = tasks.iter().filter(|t| t.skin > 0).map(part);
        let mut seek = plan.span(dressed, 0);
        seek = Plan::joined(seek, plan.span(tasks.iter().map(part), 1));
        for k in 0..4 {
            let beside = tasks.iter().filter(|t| t.layers[k]).map(part);
            seek = Plan::joined(seek, plan.span(beside, 2 + k as u32));
        }
        plan.stage(Stage::LookAround, seek, base);
        // Un groupe par pièce : elle se tend en entier, lot après lot.
        // Une pièce trop grande pour y tenir n'y mène que ses maillages grossiers.
        let [small, most] = self.near;
        let how = |t: &Task| {
            let moved = t.level.checked_sub(1).map_or(0, |l| 2 * count(t, l));
            let whole = count(t, t.level).max(moved);
            match () {
                () if whole <= small => Stage::TightenNear,
                () if whole <= most => Stage::TightenWide,
                () if moved <= small => Stage::TightenNear,
                () if moved <= most => Stage::TightenWide,
                () => Stage::Tighten,
            }
        };
        // Deux étapes s'attendent : tant que la carte mène toutes les pièces à la fois, une seule.
        let together = tasks.len() <= AT_ONCE && tasks.iter().any(|t| how(t) == Stage::TightenWide);
        let how = |t: &Task| match how(t) {
            Stage::TightenNear if together => Stage::TightenWide,
            other => other,
        };
        let tighten = [Stage::TightenNear, Stage::TightenWide, Stage::Tighten].map(|stage| {
            let mine = tasks.iter().filter(|t| how(t) == stage);
            (stage, plan.span(mine.map(|t| [t.rec, 0, 1]), 0))
        });
        for n in 0..steps {
            let at = Pass {
                from_t: n as f32 / steps as f32,
                to_t: (n + 1) as f32 / steps as f32,
                flip: n & 1,
                step: n,
                last: u32::from(n + 1 == steps),
                ..base
            };
            plan.stage(Stage::Predict, moving, at);
            for (stage, span) in tighten {
                plan.stage(stage, span, at);
            }
            plan.stage(Stage::HoldApart, moving, at);
        }
        let end = Pass {
            from_t: 1.0,
            to_t: 1.0,
            flip: steps & 1,
            ..base
        };
        let finest = tasks.iter().map(|t| t.finest).max().unwrap_or(0);
        for l in 1..=finest {
            let parts = tasks
                .iter()
                .filter(|t| t.level < l && l <= t.finest)
                .map(|t| {
                    let first = count(t, l - 1);
                    [t.rec, first, count(t, l) - first]
                });
            let span = plan.span(parts, 0);
            plan.stage(
                Stage::Refine,
                span,
                Pass {
                    level: l as u32,
                    ..end
                },
            );
        }
        let shown = tasks.iter().filter(|t| t.shown > 0);
        let laid = plan.span(shown.map(|t| [t.rec, 0, count(t, t.finest)]), 0);
        plan.stage(Stage::Lay, laid, end);
        for t in tasks.iter().filter(|t| t.shown > 0) {
            let span = plan.span(std::iter::once([t.rec, 0, t.shown]), 0);
            plan.stage(Stage::Show, span, end);
            if let Some(last) = plan.steps.last_mut() {
                last.3 = Some((t.id, t.piece));
            }
        }
        plan
    }

    fn send(&mut self, gpu: &GpuContext, records: &[u32], bones: &[Mat4], plan: &Plan) {
        let bytes: &[u8] = bytemuck::cast_slice(&self.fixed.words);
        let data = &mut self.data;
        if (data.size() as usize) < bytes.len() {
            *data = gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("se_cloth.data"),
                size: (bytes.len() as u64).next_power_of_two(),
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.fixed.sent = 0;
        }
        if self.fixed.sent < bytes.len() {
            gpu.queue
                .write_buffer(data, self.fixed.sent as u64, &bytes[self.fixed.sent..]);
            self.fixed.sent = bytes.len();
        }
        let sources: [&[u8]; 4] = [
            bytemuck::cast_slice(records),
            bytemuck::cast_slice(&plan.blocks),
            bytemuck::cast_slice(bones),
            &plan.passes,
        ];
        for (buffer, bytes) in self.frame.iter_mut().zip(sources) {
            if (buffer.size() as usize) < bytes.len() {
                *buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("se_cloth.frame"),
                    size: (bytes.len() as u64).next_power_of_two(),
                    usage: buffer.usage(),
                    mapped_at_creation: false,
                });
            }
            gpu.queue.write_buffer(buffer, 0, bytes);
        }
    }

    fn record(&mut self, gpu: &GpuContext, plan: &Plan, tasks: &[Task]) {
        let [records, blocks, bones, passes] = &self.frame;
        let whole = [
            &self.data,
            records,
            blocks,
            &self.state.buffer,
            &self.tracks.buffer,
            &self.grid.buffer,
            bones,
        ];
        let mut entries = vec![wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                buffer: passes,
                offset: 0,
                size: wgpu::BufferSize::new(size_of::<Pass>() as u64),
            }),
        }];
        entries.extend(
            (whole.iter().enumerate()).map(|(k, b)| wgpu::BindGroupEntry {
                binding: k as u32 + 1,
                resource: b.as_entire_binding(),
            }),
        );
        let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_cloth.loom"),
            layout: &self.layout0,
            entries: &entries,
        });
        let seek = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_cloth.seek"),
            layout: &self.layout_seek,
            entries: &entries[..7],
        });
        let shown = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_cloth.shown"),
            layout: &self.layout_shown,
            entries: &entries[..5],
        });
        let groups = [&group, &seek, &shown];
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("se_cloth.loom"),
            });
        if let Some(timer) = &mut self.timer {
            timer.poll(gpu, false);
            timer.begin(&mut encoder);
        }
        if self.costs.is_some() {
            self.costs = Some(self.time_stages(gpu, &mut encoder, plan, groups));
        } else {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("tissus"),
                timestamp_writes: None,
            });
            let mut current = None;
            for (stage, settings, blocks, output) in &plan.steps {
                if self.skips(*stage) {
                    continue;
                }
                if current != Some(*stage) {
                    let k = STAGES.iter().position(|(s, _)| s == stage).unwrap_or(0);
                    pass.set_pipeline(&self.pipelines[k]);
                    current = Some(*stage);
                }
                let common = groups[stage.bindings()];
                pass.set_bind_group(0, common, &[*settings]);
                if let Some((id, k)) = output {
                    let shown = (self.outfits.get(id)).and_then(|o| o.pieces[*k].output.as_ref());
                    let Some((_, group)) = shown else { continue };
                    pass.set_bind_group(1, group, &[]);
                }
                let wide = (*blocks).min(GROUPS_WIDE);
                pass.dispatch_workgroups(wide, blocks.div_ceil(GROUPS_WIDE), 1);
            }
        }
        if let Some(timer) = &mut self.timer {
            timer.end(&mut encoder);
        }
        let read = self.read_speeds(gpu, &mut encoder, tasks);
        gpu.queue.submit([encoder.finish()]);
        if let Some(timer) = &mut self.timer {
            timer.after_submit();
        }
        if let Some(read) = read {
            read();
        }
        let _ = gpu.device.poll(wgpu::PollType::Poll);
    }

    fn skips(&self, stage: Stage) -> bool {
        let name = STAGES.iter().find(|(s, _)| *s == stage).map(|(_, n)| *n);
        !self.left_out.is_empty() && self.left_out.iter().any(|n| Some(n.as_str()) == name)
    }

    /// Joue les étapes une à une, chacune entre deux horodatages, et attend leurs temps.
    fn time_stages(
        &self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        plan: &Plan,
        groups: [&wgpu::BindGroup; 3],
    ) -> Vec<StageCost> {
        let mut costs: Vec<StageCost> = (STAGES.iter())
            .map(|(_, name)| StageCost {
                name,
                launches: 0,
                groups: 0,
                ms: 0.0,
            })
            .collect();
        let period = f64::from(gpu.queue.get_timestamp_period()) * 1e-6;
        // Une série de requêtes en compte 4096 au plus.
        for steps in plan.steps.chunks(2048) {
            let count = steps.len() as u32 * 2;
            let set = gpu.device.create_query_set(&wgpu::QuerySetDescriptor {
                label: Some("se_cloth.stages"),
                ty: wgpu::QueryType::Timestamp,
                count,
            });
            let buffer = |usage| {
                gpu.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("se_cloth.stages"),
                    size: u64::from(count) * 8,
                    usage,
                    mapped_at_creation: false,
                })
            };
            let resolved = buffer(wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC);
            let read = buffer(wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST);
            for (n, (stage, settings, blocks, output)) in steps.iter().enumerate() {
                let k = STAGES.iter().position(|(s, _)| s == stage).unwrap_or(0);
                let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some(STAGES[k].1),
                    timestamp_writes: Some(wgpu::ComputePassTimestampWrites {
                        query_set: &set,
                        beginning_of_pass_write_index: Some(n as u32 * 2),
                        end_of_pass_write_index: Some(n as u32 * 2 + 1),
                    }),
                });
                pass.set_pipeline(&self.pipelines[k]);
                let common = groups[stage.bindings()];
                pass.set_bind_group(0, common, &[*settings]);
                if let Some((id, k)) = output {
                    let shown = (self.outfits.get(id)).and_then(|o| o.pieces[*k].output.as_ref());
                    let Some((_, group)) = shown else { continue };
                    pass.set_bind_group(1, group, &[]);
                }
                let wide = (*blocks).min(GROUPS_WIDE);
                pass.dispatch_workgroups(wide, blocks.div_ceil(GROUPS_WIDE), 1);
            }
            encoder.resolve_query_set(&set, 0..count, &resolved, 0);
            encoder.copy_buffer_to_buffer(&resolved, 0, &read, 0, resolved.size());
            let done = std::mem::replace(
                encoder,
                gpu.device.create_command_encoder(&Default::default()),
            );
            gpu.queue.submit([done.finish()]);
            read.map_async(wgpu::MapMode::Read, .., |_| {});
            let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
            let Ok(view) = read.get_mapped_range(..) else {
                continue;
            };
            let times: Vec<u64> = bytemuck::pod_collect_to_vec(&view[..]);
            for ((stage, _, blocks, _), t) in steps.iter().zip(times.chunks(2)) {
                let k = STAGES.iter().position(|(s, _)| s == stage).unwrap_or(0);
                costs[k].launches += 1;
                costs[k].groups += blocks;
                costs[k].ms += t[1].saturating_sub(t[0]) as f64 * period;
            }
        }
        costs
    }

    /// Demande les vitesses de l'image, sauf si deux lectures attendent déjà.
    fn read_speeds(
        &self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        tasks: &[Task],
    ) -> Option<impl FnOnce() + use<>> {
        use std::sync::atomic::Ordering;
        if tasks.is_empty() || self.reading.load(Ordering::Acquire) >= 2 {
            return None;
        }
        self.reading.fetch_add(1, Ordering::AcqRel);
        let staging = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("se_cloth.speeds"),
            size: tasks.len() as u64 * 4,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        for (k, t) in tasks.iter().enumerate() {
            let from = u64::from(t.stat) * 4;
            encoder.copy_buffer_to_buffer(&self.grid.buffer, from, &staging, k as u64 * 4, 4);
        }
        let ids: Vec<OutfitId> = tasks.iter().map(|t| t.id).collect();
        let (speeds, reading) = (Arc::clone(&self.speeds), Arc::clone(&self.reading));
        Some(move || {
            let mapped = staging.clone();
            staging.map_async(wgpu::MapMode::Read, .., move |result| {
                if result.is_ok()
                    && let Ok(view) = mapped.get_mapped_range(..)
                {
                    let values: &[f32] = bytemuck::cast_slice(&view);
                    let mut found: HashMap<OutfitId, Vec<f32>> = HashMap::new();
                    for (id, v) in ids.iter().zip(values) {
                        found.entry(*id).or_default().push(*v);
                    }
                    speeds
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .extend(found);
                }
                reading.fetch_sub(1, Ordering::AcqRel);
            });
        })
    }

    /// Relit l'état d'une pièce : positions, vitesses, triangles de peau suivis (peau, autre
    /// membre). Bloquant : essais et outils.
    ///
    /// # Errors
    /// [`ClothError::Gpu`] si la lecture échoue.
    pub fn read(
        &self,
        gpu: &GpuContext,
        id: OutfitId,
        piece: usize,
    ) -> Result<Option<PieceState>, ClothError> {
        let Some(outfit) = self.outfits.get(&id) else {
            return Ok(None);
        };
        let Some(piece) = outfit.pieces.get(piece) else {
            return Ok(None);
        };
        let n = u64::from(piece.cap);
        let staging = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("se_cloth.readback"),
            size: n * 40,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        let region = |k: u64| (u64::from(piece.state) + k * n) * 16;
        encoder.copy_buffer_to_buffer(
            &self.state.buffer,
            region(u64::from(outfit.flip)),
            &staging,
            0,
            n * 16,
        );
        encoder.copy_buffer_to_buffer(&self.state.buffer, region(3), &staging, n * 16, n * 16);
        let tracks = u64::from(piece.tracks) * 4;
        encoder.copy_buffer_to_buffer(&self.tracks.buffer, tracks, &staging, n * 32, n * 8);
        gpu.queue.submit([encoder.finish()]);
        let failed = |e: &dyn std::fmt::Display| ClothError::Gpu(e.to_string());
        let (sender, receiver) = std::sync::mpsc::channel();
        staging.map_async(wgpu::MapMode::Read, .., move |r| {
            let _ = sender.send(r);
        });
        gpu.device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|e| failed(&e))?;
        receiver
            .recv()
            .map_err(|e| failed(&e))?
            .map_err(|e| failed(&e))?;
        let view = staging.get_mapped_range(..).map_err(|e| failed(&e))?;
        let (vectors, tracks) = view.split_at(n as usize * 32);
        let vectors: &[[f32; 4]] = bytemuck::cast_slice(vectors);
        let tracks: &[u32] = bytemuck::cast_slice(tracks);
        let points = |from: usize| -> Vec<Vec3> {
            (vectors[from..from + n as usize].iter())
                .map(|p| Vec3::new(p[0], p[1], p[2]))
                .collect()
        };
        Ok(Some(PieceState {
            x: points(0),
            v: points(n as usize),
            skin: tracks[..n as usize].to_vec(),
            limb: tracks[n as usize..].to_vec(),
        }))
    }
}

/// État relu d'une pièce, sur tous ses sommets fins.
#[derive(Debug, Clone, Default)]
pub struct PieceState {
    /// Positions.
    pub x: Vec<Vec3>,
    /// Vitesses.
    pub v: Vec<Vec3>,
    /// Triangle de peau suivi.
    pub skin: Vec<u32>,
    /// Triangle suivi sur un autre membre.
    pub limb: Vec<u32>,
}

/// Pièce à avancer.
struct Task {
    id: OutfitId,
    piece: usize,
    rec: u32,
    level: usize,
    finest: usize,
    /// Fiche du corps, portée par la première pièce.
    body: Option<u32>,
    seeds: u32,
    skin: u32,
    body_grid: [u32; 2],
    grid: [u32; 2],
    stat: u32,
    /// Couches voisines qui existent.
    layers: [bool; 4],
    shape: Arc<Shape>,
    shown: u32,
}
