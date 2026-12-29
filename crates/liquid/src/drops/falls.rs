//! Là où une nappe tombe d'un bord, l'eau devient un volume : elle quitte le bord, s'étire, se brise
//! et rejoint la nappe d'en bas, qui la reprend.
//!
//! En solo, ce volume est vraiment pris à la nappe, puis rendu à ce qui le reçoit. En ligne, le
//! serveur garde les quantités dans la nappe et chaque joueur calcule la chute qu'il voit.

use std::collections::BTreeMap;
use std::ops::Range;

use glam::{Vec2, Vec3};
use se_ecs::component::Component;
use se_ecs::entity::Entity;
use se_ecs::prelude::Resource;
use se_ecs::world::World;
use se_ecs::{LiquidFlow, Transform3d};

use super::full::Full;
use super::solver::Coil;
use super::{LiquidDetail, LiquidDrops, LiquidEye, Spout};
use crate::flow::{FlowField, FlowSheet, FlowView, PATCH_SIDE, Wet};

/// Dénivelé sous lequel l'eau suit la pente (m), et part d'une case.
const LEAST_DROP: f32 = 0.12;
const STEEP: f32 = 1.2;
/// Lame plus mince que cela : elle ruisselle contre la paroi (m).
const FILM: f32 = 0.004;
/// Chutes cherchées autour de l'œil (m, puis cases au plus), et calculées à la fois au plus.
const REACH: f32 = 40.0;
const REACH_CELLS: f32 = 160.0;
const MOST: usize = 6;
/// Ticks entre deux recherches des bords.
const SEARCH: u32 = 10;
/// Cellules dans l'épaisseur de la lame, au mieux et au moins.
const BEST: f32 = 3.0;
pub(super) const WORST: f32 = 1.5;
/// Place prise par une chute, rapportée à l'eau qui est en l'air.
const LOOSE: f32 = 1.5;
/// Épaisseur au bord d'une chute, rapportée à la hauteur critique (Rouse, 1936).
const BRINK: f32 = 0.715;
/// Hauteur ou largeur à l'écran sous laquelle la nappe suffit (pixels) ; une chute déjà ouverte
/// reste jusqu'à la moitié, pour ne pas clignoter à la limite.
const SMALL: f32 = 24.0;
/// Un bec change de forme par pas de cette part : à chaque tick, il ferait relever les parois.
const NOTCH: f32 = 0.12;

/// Chute qui sort du bord nommé.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Fall {
    flow: Entity,
    /// Axe franchi, sens, rang du bord sur cet axe, première case le long du bord.
    edge: (u8, bool, i32, i32),
}

/// Bord droit d'où une nappe peut tomber.
#[derive(Debug, Clone, Copy)]
struct Lip {
    name: Fall,
    /// Cases le long du bord.
    count: i32,
}

#[derive(Resource, Default)]
pub(super) struct Falls {
    lips: Vec<Lip>,
    wait: u32,
    /// Forme donnée à chaque bec.
    shapes: BTreeMap<Fall, Shape>,
}

/// Bord dont l'eau tombe en ce moment en volume complet : la nappe s'y interrompt.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OpenLip {
    /// Axe franchi : 0 pour X, 1 pour Z.
    pub axis: u8,
    /// Le bord est entre les cases `rank - 1` et `rank` de cet axe.
    pub rank: i64,
    /// Première case le long du bord, et la fin.
    pub along: [i64; 2],
    /// `true` si l'eau tombe vers les rangs croissants.
    pub onward: bool,
    /// Demi-épaisseur de la lame à son départ (m).
    pub radius: f32,
}

impl OpenLip {
    /// `true` si les cases voisines `a` et `b` (X, Z) sont de part et d'autre du bord.
    #[must_use]
    pub fn parts(&self, a: (i64, i64), b: (i64, i64)) -> bool {
        let turned = |(x, z): (i64, i64)| if self.axis == 0 { (x, z) } else { (z, x) };
        let ((a, near), (b, far)) = (turned(a), turned(b));
        let within = |n: i64| (self.along[0]..self.along[1]).contains(&n);
        (a < self.rank) != (b < self.rank) && within(near) && within(far)
    }

    /// De combien la nappe avance sur la chute, au coin `corner` de la case `cell` (X, Z) : elle
    /// recouvre la naissance de la lame. `None` ailleurs qu'au bord.
    #[must_use]
    pub fn joins(&self, cell: (i64, i64), corner: (i64, i64)) -> Option<Vec2> {
        let turned = |(x, z): (i64, i64)| if self.axis == 0 { (x, z) } else { (z, x) };
        let ((rank, along), (line, _)) = (turned(cell), turned(corner));
        let above = (rank < self.rank) == self.onward;
        let sign = if self.onward { 1.0 } else { -1.0 };
        let out = if self.axis == 0 { Vec2::X } else { Vec2::Y };
        (above && line == self.rank && (self.along[0]..self.along[1]).contains(&along))
            .then_some(out * sign * self.radius)
    }
}

/// Bords de l'étendue `flow` d'où l'eau tombe en volume complet.
#[must_use]
pub fn open_lips(world: &World, flow: Entity) -> Vec<OpenLip> {
    let Some(falls) = world.get_resource::<Falls>() else {
        return Vec::new();
    };
    (falls.lips.iter())
        .filter(|lip| lip.name.flow == flow)
        .filter_map(|lip| {
            let shape = falls.shapes.get(&lip.name)?;
            let (axis, onward, rank, first) = lip.name.edge;
            Some(OpenLip {
                axis,
                rank: i64::from(rank),
                along: [i64::from(first), i64::from(first + lip.count)],
                onward,
                radius: shape.radius,
            })
        })
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Shape {
    at: Vec3,
    half: Vec3,
    velocity: Vec3,
    radius: f32,
}

/// Une nappe, calculée ici ou reçue du serveur.
enum Water {
    Own(FlowView),
    Seen(FlowSheet),
}

/// Une case : altitudes du sol et de la surface, courant.
#[derive(Clone, Copy)]
struct Cell {
    bed: f32,
    surface: f32,
    flow: Vec2,
}

impl Water {
    fn origin(&self) -> Vec3 {
        match self {
            Self::Own(view) => view.origin(),
            Self::Seen(sheet) => sheet.origin,
        }
    }

    fn cell(&self) -> f32 {
        match self {
            Self::Own(view) => view.grid().cell(),
            Self::Seen(sheet) => sheet.cell,
        }
    }

    fn size(&self) -> [u32; 2] {
        match self {
            Self::Own(view) => view.grid().size(),
            Self::Seen(sheet) => sheet.size,
        }
    }

    /// Altitude du sol des cases d'un rectangle, rangées par Z puis X ; NaN là où elle est inconnue.
    fn beds(&self, wide: &Range<i32>, deep: &Range<i32>) -> Vec<f32> {
        let mut out = vec![f32::NAN; wide.len() * deep.len()];
        let mut set = |x: i32, z: i32, bed: f32| {
            if wide.contains(&x) && deep.contains(&z) {
                out[(z - deep.start) as usize * wide.len() + (x - wide.start) as usize] = bed;
            }
        };
        match self {
            Self::Own(view) => {
                for z in deep.clone() {
                    for x in wide.clone() {
                        set(x, z, view.grid().bed(x as u32, z as u32));
                    }
                }
            }
            Self::Seen(sheet) => {
                for (key, patch) in sheet.patches.iter().filter(|(key, _)| key.level == 0) {
                    let side = PATCH_SIDE as i32;
                    let (x0, z0) = (i32::from(key.x) * side, i32::from(key.z) * side);
                    for (n, bed) in (0_i32..).zip(&patch.bed) {
                        if patch.wet[n as usize] != Wet::Dry {
                            set(x0 + n % side, z0 + n / side, *bed);
                        }
                    }
                }
            }
        }
        out
    }

    /// Case (`x`, `z`), si elle existe et si on la connaît finement.
    fn at(&self, x: i32, z: i32) -> Option<Cell> {
        let [w, h] = self.size().map(|n| i32::try_from(n).unwrap_or(i32::MAX));
        if !(0..w).contains(&x) || !(0..h).contains(&z) {
            return None;
        }
        match self {
            Self::Own(view) => {
                let (grid, x, z) = (view.grid(), x as u32, z as u32);
                Some(Cell {
                    bed: grid.bed(x, z),
                    surface: grid.surface(x, z),
                    flow: Vec2::from(grid.velocity(x, z)),
                })
            }
            Self::Seen(sheet) => {
                let (patch, i) = sheet.value(0, i64::from(x), i64::from(z))?;
                if patch.key.level > 0 || patch.wet[i] == Wet::Dry {
                    return None;
                }
                let wet = patch.wet[i] == Wet::Wet;
                Some(Cell {
                    bed: patch.bed[i],
                    surface: if wet { patch.height[i] } else { patch.bed[i] },
                    flow: Vec2::from(patch.flow[i]),
                })
            }
        }
    }
}

impl Fall {
    /// Case `n` du bord : celle d'en haut, puis celle d'en bas.
    fn cells(&self, n: i32) -> [(i32, i32); 2] {
        let (axis, onward, rank, first) = self.edge;
        let pair = if onward {
            [rank - 1, rank]
        } else {
            [rank, rank - 1]
        };
        pair.map(|k| {
            if axis == 0 {
                (k, first + n)
            } else {
                (first + n, k)
            }
        })
    }

    /// Sens de la chute.
    fn way(&self) -> Vec2 {
        let sign = if self.edge.1 { 1.0 } else { -1.0 };
        if self.edge.0 == 0 {
            Vec2::new(sign, 0.0)
        } else {
            Vec2::new(0.0, sign)
        }
    }
}

/// Les bords de `water` autour de `eye`, d'un seul tenant et de même hauteur.
fn search(flow: Entity, water: &Water, eye: Vec3, out: &mut Vec<Lip>) {
    let cell = water.cell();
    let least = LEAST_DROP.max(STEEP * cell);
    let middle = (eye - water.origin()) / cell;
    let reach = (REACH / cell).ceil().min(REACH_CELLS) as i32;
    let size = water.size().map(|n| i32::try_from(n).unwrap_or(i32::MAX));
    let span = |at: f32, count: i32| {
        let at = at.floor().clamp(-1e9, 1e9) as i32;
        (at - reach).clamp(0, count)..(at + reach).clamp(0, count)
    };
    let (wide, deep) = (span(middle.x, size[0]), span(middle.z, size[1]));
    let beds = water.beds(&wide, &deep);
    let row = wide.len();
    for axis in [0_u8, 1] {
        let (across, along) = if axis == 0 {
            (wide.clone(), deep.clone())
        } else {
            (deep.clone(), wide.clone())
        };
        for rank in across.start.max(1)..across.end {
            let mut run: Option<(Lip, f32)> = None;
            for n in along.clone() {
                let sides = [rank - 1, rank].map(|k| {
                    let (x, z) = if axis == 0 { (k, n) } else { (n, k) };
                    beds[(z - deep.start) as usize * row + (x - wide.start) as usize]
                });
                let found = match sides {
                    // Un sol inconnu n'a pas d'altitude : la comparaison est fausse.
                    [a, b] if (a - b).abs() > least => Some((a > b, a.max(b))),
                    _ => None,
                };
                run = match (run, found) {
                    (Some((mut lip, top)), Some((onward, bed)))
                        if lip.name.edge.1 == onward && (top - bed).abs() < 0.5 * LEAST_DROP =>
                    {
                        lip.count += 1;
                        Some((lip, bed))
                    }
                    (before, found) => {
                        out.extend(before.map(|(lip, _)| lip));
                        found.map(|(onward, bed)| {
                            let edge = (axis, onward, rank, n);
                            let name = Fall { flow, edge };
                            (Lip { name, count: 1 }, bed)
                        })
                    }
                };
            }
            out.extend(run.map(|(lip, _)| lip));
        }
    }
}

/// Ce qui passe un bord : la forme du bec, le débit (m³/s), la hauteur de chute, et la case du
/// milieu en bas.
struct Spill {
    name: Fall,
    shape: Shape,
    rate: f32,
    cells: Vec<(u32, u32, f32)>,
    /// Côté des cellules du volume (m).
    fine: f32,
    pixels: f32,
}

fn spill_of(
    lip: &Lip,
    water: &Water,
    gravity: f32,
    budget: usize,
    eye: &se_detail::Eye,
) -> Option<Spill> {
    let cell = water.cell();
    let way = lip.name.way();
    let (mut rate, mut pace, mut deep, mut drop) = (0.0, 0.0, 0.0_f32, 0.0_f32);
    let (mut first, mut last, mut top) = (i32::MAX, i32::MIN, 0.0);
    let mut cells = Vec::new();
    for n in 0..lip.count {
        let [up, down] = lip.name.cells(n);
        let (Some(a), Some(b)) = (water.at(up.0, up.1), water.at(down.0, down.1)) else {
            continue;
        };
        let (depth, speed) = (a.surface - a.bed, a.flow.dot(way));
        // L'eau d'en bas est montée jusqu'au bord : ce n'est plus une chute.
        let fall = a.bed - b.surface;
        if depth < FILM || speed <= 0.0 || fall < 0.5 * LEAST_DROP {
            continue;
        }
        let one = depth * speed * cell;
        rate += one;
        // Au bord d'une chute, l'eau calme n'a plus que 0,715 fois sa hauteur critique (Rouse,
        // 1936) ; la case du bord, plus large que ce creux, la donne trop mince et trop rapide.
        let behind = (2 * up.0 - down.0, 2 * up.1 - down.1);
        let through = depth * speed;
        let coming = water
            .at(behind.0, behind.1)
            .map_or(speed, |c| c.flow.dot(way));
        let critical = (through * through / gravity).cbrt();
        pace += one * coming.max(through / (BRINK * critical));
        deep = deep.max(depth);
        drop = drop.max(fall);
        top = a.bed;
        (first, last) = (first.min(n), last.max(n));
        cells.push((down.0 as u32, down.1 as u32, one));
    }
    if rate <= 0.0 {
        return None;
    }
    let speed = pace / rate;
    let wide = (last - first + 1) as f32 * cell;
    let radius = (rate / (speed * wide) / 2.0).min(0.45 * wide);
    if 2.0 * radius < FILM {
        return None;
    }
    // Assez fin pour la lame, mais pas plus que ce que la scène peut calculer.
    // Ce qui est en l'air à la fois, et ce qui rebondit au pied.
    let volume = LOOSE * rate * (2.0 * drop / gravity).sqrt();
    let room = budget as f32 / 2.0;
    let fine = (2.0 * radius / BEST).max((volume / room).cbrt());
    if fine > 2.0 * radius / WORST {
        return None;
    }
    let [up, down] = lip.name.cells(0);
    let edge =
        (Vec2::new(up.0 as f32, up.1 as f32) + Vec2::new(down.0 as f32, down.1 as f32)) / 2.0;
    let along = if lip.name.edge.0 == 0 {
        Vec2::Y
    } else {
        Vec2::X
    };
    // Elle naît au ras du bord, sous la nappe : plus loin, la pierre se verrait nue entre les deux.
    let middle = (edge + 0.5 + along * (first + last) as f32 / 2.0) * cell;
    let at = water.origin() + Vec3::new(middle.x, top + radius, middle.y);
    let half = along * (wide / 2.0 - radius).max(0.0);
    let pixels = eye.pixels(at.as_dvec3(), wide / 2.0, wide.min(drop));
    Some(Spill {
        name: lip.name,
        shape: Shape {
            at,
            half: Vec3::new(half.x, 0.0, half.y),
            velocity: Vec3::new(way.x, 0.0, way.y) * speed,
            radius,
        },
        rate,
        cells,
        fine,
        pixels,
    })
}

impl Shape {
    /// `true` si `other` se dessine et coule presque comme elle.
    fn is_near(&self, other: &Self) -> bool {
        let near = |a: f32, b: f32| (a - b).abs() <= NOTCH * a.abs().max(b.abs());
        self.half.distance(other.half) < NOTCH * self.radius.max(0.01)
            && self.at.distance(other.at) < self.radius
            && near(self.radius, other.radius)
            && near(self.velocity.length(), other.velocity.length())
    }
}

/// Ouvre un bec à chaque bord d'où une nappe tombe. `takes` : l'eau en est retirée à la nappe.
pub(super) fn step(world: &mut World, (dt, gravity): (f32, Vec3), takes: bool) {
    let mut falls = world.remove_resource::<Falls>().unwrap_or_default();
    let eye = world.get_resource::<LiquidEye>().and_then(|e| e.0);
    let budget = match world.get_resource::<LiquidDetail>() {
        Some(LiquidDetail::Full { cells, .. }) => *cells,
        _ => 0,
    };
    let mut spills = Vec::new();
    if let Some(eye) = eye
        && budget > 0
    {
        let mut waters: Vec<(Entity, String, Water)> = world
            .query::<(Entity, &LiquidFlow, &FlowField)>()
            .iter(world)
            .filter(|(_, _, field)| field.is_ready())
            .map(|(e, flow, field)| (e, flow.liquid.clone(), Water::Own(field.view().clone())))
            .collect();
        if !takes {
            let mut seen = world.query::<(Entity, &FlowSheet)>();
            waters.extend(
                (seen.iter(world)).map(|(e, s)| (e, s.liquid.clone(), Water::Seen(s.clone()))),
            );
        }
        waters.sort_by_key(|(e, ..)| *e);
        if falls.wait == 0 {
            falls.lips.clear();
            for (entity, _, water) in &waters {
                search(*entity, water, eye.place().as_vec3(), &mut falls.lips);
            }
            falls.wait = SEARCH;
        }
        falls.wait -= 1;
        for (entity, liquid, water) in &waters {
            spills.extend(
                (falls.lips.iter())
                    .filter(|lip| lip.name.flow == *entity)
                    .filter_map(|lip| spill_of(lip, water, gravity.length(), budget, &eye))
                    .filter(|s| {
                        let open = falls.shapes.contains_key(&s.name);
                        s.pixels > if open { SMALL / 2.0 } else { SMALL }
                    })
                    .map(|s| (s, liquid.clone())),
            );
        }
        // Les plus visibles d'abord ; à égalité, toujours dans le même ordre.
        spills.sort_by(|(a, _), (b, _)| {
            (b.pixels.total_cmp(&a.pixels)).then_with(|| a.name.cmp(&b.name))
        });
        spills.truncate(MOST);
    }
    let mut known: BTreeMap<Fall, Entity> = world
        .query::<(Entity, &Fall)>()
        .iter(world)
        .map(|(e, f)| (*f, e))
        .collect();
    let old = std::mem::take(&mut falls.shapes);
    for (mut spill, liquid) in spills {
        if takes {
            let Some(mut field) = world.get_mut::<FlowField>(spill.name.flow) else {
                continue;
            };
            let taken: f64 = (spill.cells.iter())
                .map(|(x, z, one)| -field.grid_mut().pour(*x, *z, -f64::from(one * dt)))
                .sum();
            spill.rate = (taken / f64::from(dt)) as f32;
        }
        if spill.rate <= 0.0 {
            continue;
        }
        let shape = match old.get(&spill.name) {
            Some(before) if before.is_near(&spill.shape) => *before,
            _ => spill.shape,
        };
        falls.shapes.insert(spill.name, shape);
        let entity = known.remove(&spill.name).unwrap_or_else(|| {
            let at = Transform3d {
                translation: shape.at,
                ..Transform3d::default()
            };
            world
                .spawn((at, spill.name, LiquidDrops::new(&liquid)))
                .id()
        });
        let Some(mut drops) = world.get_mut::<LiquidDrops>(entity) else {
            continue;
        };
        let full = drops.full.get_or_insert_with(|| Full::new(spill.fine));
        full.give(f64::from(spill.rate) * f64::from(dt));
        drops.spout = Some(Spout {
            owner: 0,
            at: shape.at,
            velocity: shape.velocity,
            radius: shape.radius,
            half: shape.half,
            rate: spill.rate,
            open: true,
            steady: false,
            coil: Coil::default(),
        });
        drops.calm = 0.0;
    }
    // Une chute tarie finit de tomber, puis disparaît.
    for entity in known.into_values() {
        if (world.get::<LiquidDrops>(entity)).is_none_or(LiquidDrops::is_empty) {
            world.despawn(entity);
        }
    }
    world.insert_resource(falls);
}
