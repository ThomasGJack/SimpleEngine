//! Étendues qui coulent dans le monde du jeu : lecture du décor, sources, vannes, pluie.

use std::collections::BTreeMap;
use std::sync::Arc;

use glam::{Vec2, Vec3};
use se_command::entity_by_id;
use se_ecs::component::Component;
use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_ecs::{
    Climate, EntityId, Environment, FlowEdge, LiquidFlow, LiquidGate, LiquidSource, LiquidSurge,
    LiquidTank, LivingSky, LocalTransform, Parent, Transform3d, Weather,
};
use se_physics::{CollisionLayer, Physics3d, RigidBody3d, Scenery3d};
use se_terrain::TerrainSolids;

use super::bed::{Bounds, read_bed, region_of};
use super::erode::{self, Task};
use super::grid::{Edge, FlowGrid, Flowing, Ints, Swell, UNITS};
use super::silt::{Silt, SiltVolumes, wash_load};
use super::wake;
use crate::drops::{LiquidDrops, MAX_DROPS};
use crate::flow_authoring::{plate_height, plates_of};
use crate::tank::pour_into;
use crate::{Cache, Candidate, LiquidReport, Sheet, Solid, Stream};

/// Viscosité (Pa·s) à partir de laquelle un liquide avale un corps sans gerbe.
const SPLASHES: f64 = 0.05;
/// Plus grosse gerbe, en gouttes (m³).
const BIGGEST_SPLASH: f32 = 0.008;
/// Ticks entre deux examens d'un décor qui change.
const SETTLE: u32 = 4;
/// Pluie d'une météo de précipitations 1 (mm/h) : une forte averse.
const DOWNPOUR: f64 = 20.0;
/// Hauteur de pluie ajoutée d'un coup (m) : entre deux ajouts, l'eau calme peut dormir.
const SPRINKLE: f64 = 5e-5;

/// Vanne posée : ses arêtes et ce qu'elle valait.
#[derive(Debug, Clone, PartialEq)]
struct Placed {
    gate: LiquidGate,
    at: Transform3d,
    faces: Vec<(u32, u32, usize)>,
}

/// L'eau d'une étendue à la fin d'un tick : lecture seule, partagée sans copie.
#[derive(Debug, Clone)]
pub struct FlowView {
    pub(super) grid: Arc<FlowGrid>,
    /// Coin le plus petit, à l'altitude de l'entité.
    pub(super) origin: Vec3,
}

/// État d'une étendue [`LiquidFlow`] : l'eau, case par case.
#[derive(Component, Debug, Clone)]
pub struct FlowField {
    pub(super) view: FlowView,
    /// Le liquide de départ est versé.
    pub(super) filled: bool,
    /// Décor lu : révision, puis objets triés.
    revision: Option<u64>,
    /// La physique a eu un tick pour lire la scène.
    met: bool,
    scenery: Vec<[u32; 6]>,
    wait: u32,
    /// Reste de débit de chaque source (m³), plus petit qu'une unité de hauteur.
    owed: BTreeMap<Entity, f64>,
    /// Pluie moins absorption qui attend (m).
    sky: f64,
    gates: BTreeMap<Entity, Placed>,
    /// Corps plongés.
    afloat: wake::Afloat,
    /// Reste des gouttes reçues (m³).
    late: f64,
    /// Cases dont le sol est le terrain nu.
    pub(super) bare: Vec<bool>,
    /// Grains que l'eau porte.
    pub(super) silt: Silt,
    /// Une rivière devenue régulière.
    steady: Steady,
    /// Où en est le tour d'une crue (voir [`Self::flood`]).
    pub(super) flood_turn: u8,
}

/// Suit une rivière jusqu'à ce qu'elle ne change plus, puis la laisse couler sans la calculer.
#[derive(Debug, Clone, Default)]
struct Steady {
    clock: u32,
    /// Épaisseurs et grains portés au dernier examen.
    depth: Vec<Ints>,
    afloat: f64,
    /// Examens de suite sans changement.
    calm: u32,
    /// Ce qui l'alimentait quand elle s'est figée.
    frozen: Option<Vec<u32>>,
    /// Ticks depuis qu'elle est versée : tant qu'elle prend sa place, elle n'use pas son lit.
    young: u32,
    /// Elle a trouvé son cours.
    settled: bool,
}

/// Ticks entre deux examens d'une rivière.
const LOOK: u32 = 100;
/// Niveau qui ne bouge plus (m) d'un examen à l'autre.
const LEVEL: f32 = 0.01;
/// Cases d'un carreau qui peuvent encore frémir : pied d'une cascade, clapot de la rive.
const RIPPLES: usize = 12;
/// Examens calmes avant de la figer.
const PATIENCE: u32 = 3;
/// Ticks après lesquels une rivière que la pluie ou les marées agitent use quand même son lit.
const YOUTH: u32 = 12_000;

impl Steady {
    /// Après un tick calculé : faut-il figer la rivière, alimentée par `fed` ?
    fn watch(&mut self, grid: &FlowGrid, afloat: impl Fn() -> f64, fed: &[u32]) -> bool {
        self.clock += 1;
        if self.clock < LOOK {
            return false;
        }
        self.clock = 0;
        let grains = afloat();
        let quiet = self.depth.len() == grid.depth.len()
            && grid.change(&self.depth, LEVEL) <= RIPPLES
            && (grains - self.afloat).abs() <= 0.05 * self.afloat.max(0.01);
        self.afloat = grains;
        self.depth.clone_from(&grid.depth);
        self.calm = if quiet { self.calm + 1 } else { 0 };
        if self.calm < PATIENCE {
            return false;
        }
        *self = Self {
            frozen: Some(fed.to_vec()),
            settled: true,
            ..Self::default()
        };
        true
    }
}

/// Ce que le liquide fait en un point.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FlowSample {
    /// Altitude de la surface (m).
    pub surface: f32,
    /// Altitude du sol (m).
    pub bed: f32,
    /// Courant (X, Z) en m/s.
    pub velocity: Vec2,
    /// Pente de la surface (X, Z).
    pub slope: Vec2,
}

impl FlowSample {
    /// Épaisseur de liquide (m).
    #[must_use]
    pub fn depth(&self) -> f32 {
        self.surface - self.bed
    }
}

impl FlowView {
    /// Grille de calcul.
    #[must_use]
    pub fn grid(&self) -> &FlowGrid {
        &self.grid
    }

    /// Coin le plus petit de l'étendue ; les hauteurs de la grille partent de son altitude.
    #[must_use]
    pub fn origin(&self) -> Vec3 {
        self.origin
    }

    /// Case sous un point du monde.
    #[must_use]
    pub fn cell_at(&self, p: Vec3) -> Option<(u32, u32)> {
        let x = ((p.x - self.origin.x) / self.grid.cell()).floor();
        let z = ((p.z - self.origin.z) / self.grid.cell()).floor();
        let [w, h] = self.grid.size();
        (x >= 0.0 && z >= 0.0 && x < w as f32 && z < h as f32).then_some((x as u32, z as u32))
    }

    /// `true` si un muret ou une vanne sépare l'eau de deux cases voisines, coins compris.
    fn is_apart(&self, a: (u32, u32), b: (u32, u32)) -> bool {
        let along_x = |z: u32| a.0 != b.0 && self.grid.is_walled(a.0.min(b.0), z, 0);
        let along_z = |x: u32| a.1 != b.1 && self.grid.is_walled(x, a.1.min(b.1), 1);
        // D'un coin à l'autre, l'eau peut passer d'un côté ou de l'autre.
        (along_x(a.1) || along_z(b.0)) && (along_z(a.0) || along_x(b.1))
    }

    /// `true` si l'eau va de `a` à `b` sans passer au sec. La recherche s'arrête au bout de
    /// quelques milliers de cases : plus loin, deux points n'ont plus rien à se dire.
    pub(crate) fn joined(&self, a: Vec3, b: Vec3) -> bool {
        const MOST: usize = 4096;
        let (Some(from), Some(to)) = (self.cell_at(a), self.cell_at(b)) else {
            return false;
        };
        let wet = |(x, z): (u32, u32)| self.grid.depth(x, z) > 0.0;
        if !wet(from) || !wet(to) {
            return false;
        }
        let [w, h] = self.grid.size();
        // Au plus court d'abord : dans une même flaque, la recherche va presque tout droit.
        let far = |(x, z): (u32, u32)| x.abs_diff(to.0) + z.abs_diff(to.1);
        let mut open = std::collections::BinaryHeap::from([(std::cmp::Reverse(far(from)), from)]);
        let mut seen = std::collections::HashSet::from([from]);
        while let Some((_, (x, z))) = open.pop() {
            if (x, z) == to {
                return true;
            }
            if seen.len() > MOST {
                return false;
            }
            let around = [
                (x.wrapping_sub(1), z),
                (x + 1, z),
                (x, z.wrapping_sub(1)),
                (x, z + 1),
            ];
            for next in around {
                let open_way = next.0 < w && next.1 < h && wet(next);
                if open_way && !self.is_apart((x, z), next) && seen.insert(next) {
                    open.push((std::cmp::Reverse(far(next)), next));
                }
            }
        }
        false
    }

    /// Surface et courant en un point, interpolés entre les cases mouillées. `None` au sec.
    #[must_use]
    pub fn sample(&self, p: Vec3) -> Option<FlowSample> {
        let here = self.cell_at(p)?;
        if self.grid.depth(here.0, here.1) <= 0.0 {
            return None;
        }
        let cell = self.grid.cell();
        let fx = (p.x - self.origin.x) / cell - 0.5;
        let fz = (p.z - self.origin.z) / cell - 0.5;
        let (x0, z0) = (fx.floor(), fz.floor());
        let (tx, tz) = (fx - x0, fz - z0);
        let [w, h] = self.grid.size();
        let (mut surface, mut velocity, mut total) = (0.0, Vec2::ZERO, 0.0);
        for (dx, dz) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
            let x = (x0 + dx).clamp(0.0, (w - 1) as f32) as u32;
            let z = (z0 + dz).clamp(0.0, (h - 1) as f32) as u32;
            if self.grid.depth(x, z) <= 0.0 || self.is_apart(here, (x, z)) {
                continue;
            }
            let weight =
                (if dx > 0.0 { tx } else { 1.0 - tx }) * (if dz > 0.0 { tz } else { 1.0 - tz });
            surface += weight * self.grid.surface(x, z);
            velocity += weight * Vec2::from(self.grid.velocity(x, z));
            total += weight;
        }
        if total <= 1e-6 {
            return None;
        }
        let level = |x: Option<u32>, z: Option<u32>| match (x, z) {
            (Some(x), Some(z))
                if x < w
                    && z < h
                    && self.grid.depth(x, z) > 0.0
                    && !self.is_apart(here, (x, z)) =>
            {
                Some(self.grid.surface(x, z))
            }
            _ => None,
        };
        let middle = self.grid.surface(here.0, here.1);
        // Pente entre les voisines mouillées ; au bord, d'un seul côté.
        let tilt = |before: Option<f32>, after: Option<f32>| match (before, after) {
            (Some(a), Some(b)) => (b - a) / (2.0 * cell),
            (Some(a), None) => (middle - a) / cell,
            (None, Some(b)) => (b - middle) / cell,
            (None, None) => 0.0,
        };
        let (x, z) = here;
        Some(FlowSample {
            surface: self.origin.y + surface / total,
            bed: self.origin.y + self.grid.bed(x, z),
            velocity: velocity / total,
            slope: Vec2::new(
                tilt(
                    level(x.checked_sub(1), Some(z)),
                    level(Some(x + 1), Some(z)),
                ),
                tilt(
                    level(Some(x), z.checked_sub(1)),
                    level(Some(x), Some(z + 1)),
                ),
            ),
        })
    }
}

impl FlowField {
    /// Champ sec aux dimensions de `flow`.
    ///
    /// # Errors
    /// Taille ou case refusée.
    pub fn new(flow: &LiquidFlow, center: Vec3) -> Result<Self, String> {
        if !flow.size.iter().all(|s| s.is_finite() && *s > 0.0) {
            return Err(format!(
                "« size » de l'étendue : deux longueurs positives attendues, reçu {:?}",
                flow.size
            ));
        }
        let (cells, cell, origin) = Self::layout(flow, center);
        Ok(Self::restored(FlowGrid::new(cells, cell)?, origin, false))
    }

    /// Champ dont le décor reste à lire.
    pub(super) fn restored(grid: FlowGrid, origin: Vec3, filled: bool) -> Self {
        let [w, h] = grid.size();
        Self {
            bare: vec![false; (w * h) as usize],
            silt: Silt::default(),
            steady: Steady::default(),
            flood_turn: 0,
            view: FlowView {
                grid: Arc::new(grid),
                origin,
            },
            filled,
            revision: None,
            met: false,
            scenery: Vec::new(),
            wait: 0,
            owed: BTreeMap::new(),
            sky: 0.0,
            gates: BTreeMap::new(),
            afloat: BTreeMap::new(),
            late: 0.0,
        }
    }

    /// Vue partagée de l'eau. À rendre avant le tick suivant : sinon la grille est recopiée.
    #[must_use]
    pub fn view(&self) -> &FlowView {
        &self.view
    }

    /// Voir [`FlowView::grid`].
    #[must_use]
    pub fn grid(&self) -> &FlowGrid {
        &self.view.grid
    }

    pub(crate) fn grid_mut(&mut self) -> &mut FlowGrid {
        Arc::make_mut(&mut self.view.grid)
    }

    /// Voir [`FlowView::sample`].
    #[must_use]
    pub fn sample(&self, p: Vec3) -> Option<FlowSample> {
        self.view.sample(p)
    }

    /// `true` si le champ correspond encore aux réglages.
    fn fits(&self, flow: &LiquidFlow, center: Vec3) -> bool {
        Self::layout(flow, center) == (self.grid().size(), self.grid().cell(), self.view.origin)
    }

    fn layout(flow: &LiquidFlow, center: Vec3) -> ([u32; 2], f32, Vec3) {
        let cells = flow
            .size
            .map(|s| (s / flow.cell).round().clamp(1.0, 1e6) as u32);
        let half = Vec2::new(cells[0] as f32, cells[1] as f32) * flow.cell / 2.0;
        (cells, flow.cell, center - Vec3::new(half.x, 0.0, half.y))
    }

    /// Relit le décor qui a changé.
    fn examine(&mut self, world: &World, eroding: bool) {
        self.wait = self.wait.saturating_sub(1);
        let Some(physics) = world.get_resource::<Physics3d>() else {
            // Sans physique, le sol est plat.
            self.revision.get_or_insert(0);
            return;
        };
        let revision = physics.scenery_revision();
        // Au premier tick, la physique n'a pas encore lu la scène.
        let early = revision == 0 && !std::mem::replace(&mut self.met, true);
        let first = self.revision.is_none();
        if early || self.revision == Some(revision) || (self.wait > 0 && !first) {
            return;
        }
        self.wait = SETTLE;
        self.revision = Some(revision);
        let mut scenery: Vec<(Bounds, Scenery3d)> = physics
            .scenery(|_| true)
            .into_iter()
            .map(|s| (Bounds::of(&s), s))
            .collect();
        scenery.sort_by_key(|(b, _)| b.key());
        // Le sol que cette eau creuse, elle le connaît déjà : seul un terrain relu compte.
        let reloads = (world.get_resource::<TerrainSolids>()).map_or(0, |s| s.reloads() as u32);
        let mut keys: Vec<[u32; 6]> = (scenery.iter())
            .map(|(b, s)| {
                let mut key = b.key();
                if eroding && s.layer == CollisionLayer::Terrain {
                    (key[1], key[4]) = (reloads, reloads);
                }
                key
            })
            .collect();
        keys.sort_unstable();
        let regions = if first {
            let [w, h] = self.grid().size();
            vec![[0..w, 0..h]]
        } else {
            changed(&self.scenery, &keys)
                .iter()
                .map(|b| region_of(self.grid(), self.view.origin, b))
                .collect()
        };
        let origin = self.view.origin;
        for region in &regions {
            let grid = Arc::make_mut(&mut self.view.grid);
            read_bed(grid, origin, &scenery, region, &mut self.bare);
        }
        if !regions.is_empty() {
            self.silt.forget_soil();
            // Relire un muret efface la vanne posée dessus.
            self.gates.clear();
        }
        self.scenery = keys;
    }

    /// `true` : la rivière, figée et que rien ne touche, n'a rien à calculer. Sinon elle repart.
    fn is_resting(&mut self, fed: &[u32]) -> bool {
        let Some(known) = &self.steady.frozen else {
            return false;
        };
        if known == fed && !self.view.grid.is_touched() {
            return true;
        }
        self.steady.frozen = None;
        self.grid_mut().thaw();
        false
    }

    /// `true` si la rivière a trouvé son cours : elle peut user son lit.
    pub(super) fn has_settled(&self) -> bool {
        self.steady.settled
    }

    pub(super) fn set_settled(&mut self, settled: bool) {
        self.steady.settled = settled;
    }

    /// `true` si la rivière coule sans être calculée.
    #[must_use]
    pub fn is_steady(&self) -> bool {
        self.steady.frozen.is_some()
    }

    /// Verse les rivières du terrain à leur niveau ordinaire.
    fn pour_rivers(&mut self, solids: Option<&TerrainSolids>) {
        let (cell, size, origin) = (self.grid().cell(), self.grid().size(), self.view.origin);
        let corner = Vec2::new(origin.x, origin.z);
        let Some(levels) = solids.and_then(|s| s.live_water(corner, size, cell)) else {
            return;
        };
        let grid = self.grid_mut();
        for z in 0..size[1] {
            for x in 0..size[0] {
                let level = levels[(z * size[0] + x) as usize] - origin.y;
                let missing = level - grid.surface(x, z);
                if level.is_finite() && missing > 0.0 {
                    let area = f64::from(cell) * f64::from(cell);
                    grid.pour(x, z, f64::from(missing) * area);
                }
            }
        }
    }

    fn pour_start(&mut self, flow: &LiquidFlow) {
        self.filled = true;
        let (cell, origin) = (self.grid().cell(), self.view.origin);
        for pool in &flow.pools {
            self.grid_mut().fill(pool.level - origin.y, |x, z| {
                let px = origin.x + (x as f32 + 0.5) * cell;
                let pz = origin.z + (z as f32 + 0.5) * cell;
                (pool.min[0]..=pool.max[0]).contains(&px)
                    && (pool.min[1]..=pool.max[1]).contains(&pz)
            });
        }
    }

    /// Cases d'un disque ; au moins celle du centre.
    fn disc(&self, at: Vec3, radius: f32) -> Vec<(u32, u32)> {
        let cell = self.grid().cell();
        let reach = (radius.clamp(0.0, 50.0) / cell).ceil() as i64;
        let Some((cx, cz)) = self.view.cell_at(at) else {
            return Vec::new();
        };
        let [w, h] = self.grid().size().map(i64::from);
        let mut cells = Vec::new();
        for z in (i64::from(cz) - reach).max(0)..=(i64::from(cz) + reach).min(h - 1) {
            for x in (i64::from(cx) - reach).max(0)..=(i64::from(cx) + reach).min(w - 1) {
                let dx = self.view.origin.x + (x as f32 + 0.5) * cell - at.x;
                let dz = self.view.origin.z + (z as f32 + 0.5) * cell - at.z;
                if dx.hypot(dz) <= radius {
                    cells.push((x as u32, z as u32));
                }
            }
        }
        if cells.is_empty() {
            cells.push((cx, cz));
        }
        cells
    }

    /// Verse (ou aspire, si négatif) `volume` m³ autour d'un point ; renvoie ce qui est passé.
    pub fn pour(&mut self, at: Vec3, radius: f32, volume: f64) -> f64 {
        let cells = self.disc(at, radius);
        let mut left = volume;
        for (i, (x, z)) in cells.iter().enumerate() {
            left -= self
                .grid_mut()
                .pour(*x, *z, left / (cells.len() - i) as f64);
        }
        volume - left
    }

    /// Matière que l'eau a prise au terrain et pas encore rendue.
    #[must_use]
    pub fn silt(&self) -> SiltVolumes {
        self.silt.volumes(self.grid().cell())
    }

    /// `true` si le sol est connu : l'eau peut arriver.
    pub(crate) fn is_ready(&self) -> bool {
        self.revision.is_some()
    }

    /// Reçoit une goutte ; ce qui est plus petit qu'une unité de hauteur attend la suivante.
    pub(crate) fn receive(&mut self, at: Vec3, volume: f64) {
        let owed = self.late + volume;
        self.late = owed - self.pour(at, 0.0, owed);
    }

    /// Pose ou déplace les vannes.
    fn set_gates(&mut self, gates: &[(Entity, LiquidGate, Transform3d)]) {
        let gone: Vec<Entity> = self
            .gates
            .keys()
            .filter(|e| !gates.iter().any(|(g, ..)| g == *e))
            .copied()
            .collect();
        for entity in gone {
            if let Some(old) = self.gates.remove(&entity) {
                for (x, z, axis) in old.faces {
                    self.grid_mut().set_wall(x, z, axis, None, None);
                }
            }
        }
        for (entity, gate, at) in gates {
            let same = self.gates.get(entity);
            if same.is_some_and(|p| p.gate == *gate && p.at == *at) {
                continue;
            }
            let faces = match same {
                // Même place, seule l'ouverture change.
                Some(p) if p.at == *at && p.gate.width == gate.width => p.faces.clone(),
                _ => {
                    for (x, z, axis) in same.map(|p| p.faces.clone()).unwrap_or_default() {
                        self.grid_mut().set_wall(x, z, axis, None, None);
                    }
                    self.crossed(gate, at)
                }
            };
            let foot = at.translation.y - self.view.origin.y;
            let opening = gate.opening.clamp(0.0, 1.0);
            let (sill, lid) = if opening <= 0.0 {
                (Some(foot + gate.height.max(0.0)), None)
            } else {
                (None, Some(foot + gate.height.max(0.0) * opening))
            };
            for (x, z, axis) in &faces {
                self.grid_mut().set_wall(*x, *z, *axis, sill, lid);
            }
            let placed = Placed {
                gate: *gate,
                at: *at,
                faces,
            };
            self.gates.insert(*entity, placed);
        }
    }

    /// Arêtes entre deux cases situées de part et d'autre d'une vanne.
    fn crossed(&self, gate: &LiquidGate, at: &Transform3d) -> Vec<(u32, u32, usize)> {
        let along = at.quat() * Vec3::X;
        let along = Vec2::new(along.x, along.z).normalize_or(Vec2::X);
        let across = along.perp();
        let cell = self.grid().cell();
        let center = Vec2::new(at.translation.x, at.translation.z);
        let half = gate.width.max(0.0) / 2.0;
        // Côté et place le long de la plaque d'un centre de case.
        let place = |x: u32, z: u32| {
            let p = Vec2::new(
                self.view.origin.x + (x as f32 + 0.5) * cell,
                self.view.origin.z + (z as f32 + 0.5) * cell,
            ) - center;
            (p.dot(across), p.dot(along))
        };
        let reach = Vec3::new(half + cell, 0.0, half + cell);
        let bounds = Bounds {
            min: at.translation - reach,
            max: at.translation + reach,
        };
        let [xs, zs] = region_of(self.grid(), self.view.origin, &bounds);
        let mut faces = Vec::new();
        for z in zs {
            for x in xs.clone() {
                let (side, along) = place(x, z);
                for (axis, (dx, dz)) in [(1, 0), (0, 1)].into_iter().enumerate() {
                    let (next, beyond) = place(x + dx, z + dz);
                    if (side < 0.0) == (next < 0.0) {
                        continue;
                    }
                    let cut = along + (beyond - along) * side / (side - next);
                    if cut.abs() <= half + cell * 0.01 {
                        faces.push((x, z, axis));
                    }
                }
            }
        }
        faces
    }

    /// Un tick de crue. Toute la rivière bouge : le travail se partage entre quatre ticks. L'eau
    /// avance un tick sur deux, de deux ticks (la grille raccourcit d'elle-même un pas trop
    /// long) ; entre les deux, tantôt les grains la suivent, tantôt les berges changent.
    fn flood(
        &mut self,
        world: &mut World,
        flow: (&LiquidFlow, f32),
        flowing: Flowing,
        sky: f64,
        dt: f32,
    ) {
        self.steady.settled = true;
        let task = match self.flood_turn {
            1 => Some(Task::Grains),
            3 => Some(Task::Banks),
            _ => None,
        };
        self.flood_turn = (self.flood_turn + 1) % 4;
        match task {
            None => self.step(flow.0, flowing, sky, 2.0 * dt),
            Some(task) if flow.1 > 0.0 => {
                erode::step(world, self, flow, &flowing, (task, 4.0 * dt));
            }
            Some(_) => {}
        }
    }

    fn step(&mut self, flow: &LiquidFlow, flowing: Flowing, sky: f64, dt: f32) {
        let base = self.view.origin.y;
        self.grid_mut().set_edges(flow.edges.map(|edge| match edge {
            FlowEdge::Open => Edge::Open,
            FlowEdge::Wall => Edge::Wall,
            FlowEdge::Level(level) => Edge::Level(level - base),
            FlowEdge::Swell(swell) => Edge::Swell(Swell {
                level: swell.level - base,
                height: swell.height,
                period: swell.period,
            }),
        }));
        self.sky += (sky - f64::from(flow.absorption.max(0.0))) / 3.6e6 * f64::from(dt);
        if self.sky.abs() >= SPRINKLE {
            let whole = (self.sky * f64::from(UNITS)).trunc();
            self.sky -= whole / f64::from(UNITS);
            self.grid_mut().sprinkle(whole as i32);
        }
        self.grid_mut().step(flowing, dt);
    }
}

/// Boîtes présentes dans une seule des deux listes triées, réunies quand elles se touchent.
fn changed(old: &[[u32; 6]], new: &[[u32; 6]]) -> Vec<Bounds> {
    let (mut i, mut j) = (0, 0);
    let mut out: Vec<Bounds> = Vec::new();
    let mut push = |key: [u32; 6]| {
        let v = key.map(f32::from_bits);
        let mut b = Bounds {
            min: Vec3::new(v[0], v[1], v[2]),
            max: Vec3::new(v[3], v[4], v[5]),
        };
        while let Some(at) = out.iter().position(|o| {
            o.min.x <= b.max.x && o.max.x >= b.min.x && o.min.z <= b.max.z && o.max.z >= b.min.z
        }) {
            b = b.union(out.swap_remove(at));
        }
        out.push(b);
    };
    while i < old.len() || j < new.len() {
        match (old.get(i), new.get(j)) {
            (Some(a), Some(b)) if a == b => (i, j) = (i + 1, j + 1),
            (Some(a), Some(b)) if a < b => {
                push(*a);
                i += 1;
            }
            (Some(a), None) => {
                push(*a);
                i += 1;
            }
            (_, Some(b)) => {
                push(*b);
                j += 1;
            }
            (None, None) => break,
        }
    }
    out
}

/// Ce qui alimente une rivière et la façonne : tant que rien n'y change, elle reste la même.
fn fed_by(
    field: &FlowField,
    flow: &LiquidFlow,
    sources: &[(Entity, Option<EntityId>, LiquidSource, Vec3)],
    sky: f64,
) -> Vec<u32> {
    let mut out = vec![
        (sky as f32).to_bits(),
        flow.absorption.to_bits(),
        flow.roughness.to_bits(),
        flow.erosion.to_bits(),
    ];
    for edge in flow.edges {
        out.push(match edge {
            FlowEdge::Open => 0,
            FlowEdge::Wall => 1,
            FlowEdge::Level(level) => level.to_bits(),
            FlowEdge::Swell(swell) => swell.height.to_bits(),
        });
    }
    for (_, _, source, at) in sources {
        if source.open && field.view.cell_at(*at).is_some() {
            out.extend([source.rate, source.radius, at.x, at.z].map(f32::to_bits));
        }
    }
    out
}

/// Fait avancer les crues et donne à leurs sources le débit du moment. Renvoie leur place et
/// l'accélération de l'usure et leur débit, en nombre de fois l'ordinaire.
fn surge(
    world: &mut World,
    sources: &mut [(Entity, Option<EntityId>, LiquidSource, Vec3)],
    dt: f32,
) -> Vec<(Vec3, f32, f32)> {
    let mut any = Vec::new();
    for (entity, _, source, at) in sources {
        let Some(mut surge) = world.get_mut::<LiquidSurge>(*entity) else {
            continue;
        };
        surge.age += dt;
        let usual = source.rate;
        source.rate = surge.rate(usual);
        let times = source.rate / usual.max(1e-3);
        any.push((*at, surge.wear.max(f32::MIN_POSITIVE), times));
        if surge.is_over() {
            world.entity_mut(*entity).remove::<LiquidSurge>();
        }
    }
    any
}

type Source<'a> = (Entity, Option<EntityId>, &'a LiquidSource, Vec3);

/// Un corps qui tombe dans l'eau en soulève une gerbe, prise à l'étendue.
fn splash(
    world: &mut World,
    field: &mut FlowField,
    (entity, flow): (Entity, &LiquidFlow),
    entry: &wake::Entry,
) {
    let speed = world
        .get::<RigidBody3d>(entry.entity)
        .map_or(Vec3::ZERO, |b| b.velocity);
    let [quiet, full] = crate::drops::SPLASH;
    let force = ((-speed.y - quiet) / (full - quiet)).clamp(0.0, 1.0);
    let disc = std::f32::consts::PI * entry.radius * entry.radius;
    let raised = (0.15 * entry.volume.min(disc * 0.3) * force).min(BIGGEST_SPLASH);
    if raised < 1e-5 {
        return;
    }
    let mut drops = world
        .entity_mut(entity)
        .take::<LiquidDrops>()
        .filter(|d| d.liquid == flow.liquid || !d.is_empty())
        .unwrap_or_else(|| LiquidDrops::new(&flow.liquid));
    if drops.liquid == flow.liquid && drops.drops.len() < MAX_DROPS / 2 {
        let reach = entry.radius + field.grid().cell();
        let taken = -field.pour(entry.at, reach, -f64::from(raised));
        if taken > 0.0 {
            drops.splash(entry.at, taken, speed, entry.radius);
        }
    }
    world.entity_mut(entity).insert(drops);
}

/// Eau reçue du ciel et de la neige qui fond (mm/h). La neige qui tombe reste au sol.
fn from_the_sky(
    env: &Environment,
    sky: Option<&LivingSky>,
    climate: Option<&Climate>,
    flow: &LiquidFlow,
    center: Vec3,
) -> f64 {
    let rain = if let Some(sky) = sky {
        // Averses et orages ne mouillent que là où ils passent : moyenne de cinq endroits.
        let now = se_sky::SkyNow::new(sky, env);
        let [w, h] = flow.size.map(|s| f64::from(s) * 0.3);
        let places = [(0.0, 0.0), (w, h), (-w, h), (w, -h), (-w, -h)];
        let falls = places.map(|(x, z)| {
            let here = now.sample(f64::from(center.x) + x, f64::from(center.z) + z);
            if here.snowing {
                0.0
            } else {
                f64::from(here.rain)
            }
        });
        falls.iter().sum::<f64>() / falls.len() as f64
    } else if env.weather == Weather::Snow {
        0.0
    } else {
        f64::from(env.weather.precipitation()) * DOWNPOUR
    };
    let melt = match (climate, env.year) {
        (Some(c), Some(y)) if y.seconds_per_day > 0.0 => {
            f64::from(c.melt) * 3600.0 / f64::from(y.seconds_per_day)
        }
        _ => 0.0,
    };
    rain + melt
}

/// Un pas de toutes les étendues.
pub(crate) fn step_flows(
    world: &mut World,
    cache: &mut Cache,
    bodies: &[Candidate],
    (dt, gravity): (f32, f32),
    report: &mut LiquidReport,
) -> Vec<Stream> {
    let mut query = world.query::<(Entity, Option<&EntityId>, &LiquidFlow, &Transform3d)>();
    let mut flows: Vec<(Entity, Option<EntityId>, LiquidFlow, Vec3)> = query
        .iter(world)
        .map(|(e, id, flow, t)| (e, id.copied(), flow.clone(), t.translation))
        .collect();
    let mut old = world.query_filtered::<Entity, se_ecs::query::With<FlowField>>();
    let orphans: Vec<Entity> = old
        .iter(world)
        .filter(|e| world.get::<LiquidFlow>(*e).is_none())
        .collect();
    for entity in orphans {
        world.entity_mut(entity).remove::<FlowField>();
    }
    let solids: Vec<(Entity, &Solid)> = bodies
        .iter()
        .filter(|b| !b.fixed)
        .map(|b| (b.entity, &b.solid))
        .collect();
    let mut streams = Vec::with_capacity(flows.len());
    if flows.is_empty() {
        return streams;
    }
    flows.sort_by_key(|(e, id, ..)| (id.map_or(u64::MAX, |i| i.0), *e));

    let mut query = world.query::<(Entity, Option<&EntityId>, &LiquidSource, &Transform3d)>();
    let mut sources: Vec<_> = query
        .iter(world)
        .filter(|(_, _, s, _)| s.jet.is_none())
        .map(|(e, id, s, t)| (e, id.copied(), s.clone(), t.translation))
        .collect();
    let surging = surge(world, &mut sources, dt);
    sources.sort_by_key(|(e, id, ..)| (id.map_or(u64::MAX, |i| i.0), *e));
    let mut query = world.query::<(Entity, Option<&EntityId>, &LiquidGate, &Transform3d)>();
    let mut gates: Vec<_> = query
        .iter(world)
        .map(|(e, id, g, t)| (id.map_or(u64::MAX, |i| i.0), e, *g, *t))
        .collect();
    gates.sort_by_key(|(id, e, ..)| (*id, *e));
    let gates: Vec<_> = gates.into_iter().map(|(_, e, g, t)| (e, g, t)).collect();
    lift_plates(world, &gates);
    let mut skies = world.query::<(&Environment, Option<&LivingSky>, Option<&Climate>)>();
    let fresh = |flow: &LiquidFlow| matches!(flow.liquid.as_str(), "water" | "seawater");
    let falling: Vec<f64> = match skies.iter(world).next() {
        // Il pleut de l'eau : elle ne fait pas monter une lave ou une nappe de pétrole.
        Some((env, sky, climate)) => (flows.iter())
            .map(|(_, _, flow, at)| match fresh(flow) {
                true => from_the_sky(env, sky, climate, flow, *at),
                false => 0.0,
            })
            .collect(),
        None => vec![0.0; flows.len()],
    };

    // Ce que les pompes envoient ailleurs : cible, liquide, volume.
    let mut sent: Vec<(EntityId, String, f64)> = Vec::new();
    for ((entity, id, flow, center), falling) in flows.iter().zip(falling) {
        let fluid = match cache.fluid(&flow.liquid) {
            Ok(fluid) => fluid,
            Err(e) => {
                report.problems.push(e);
                continue;
            }
        };
        // Le champ sort du monde le temps du calcul : il est trop gros pour être copié.
        let mut field = match world.entity_mut(*entity).take::<FlowField>() {
            Some(mut field) if field.fits(flow, *center) => {
                field.examine(world, flow.erosion > 0.0);
                field
            }
            _ => match FlowField::new(flow, *center) {
                Ok(mut field) => {
                    field.examine(world, flow.erosion > 0.0);
                    field
                }
                Err(e) => {
                    let id = id.map_or_else(String::new, |i| format!(" {i}"));
                    report.problems.push(format!("étendue{id} : {e}"));
                    continue;
                }
            },
        };
        if field.revision.is_none() {
            // Sans sol connu, l'eau attend.
            world.entity_mut(*entity).insert(field);
            continue;
        }
        if !field.filled {
            field.pour_start(flow);
            if flow.river {
                field.pour_rivers(world.get_resource::<TerrainSolids>());
            }
        }
        field.set_gates(&gates);
        let sky = falling + f64::from(flow.rain);
        let fed = if flow.river {
            fed_by(&field, flow, &sources, sky)
        } else {
            Vec::new()
        };
        let (rush, times) = (surging.iter())
            .filter(|(at, ..)| field.view.cell_at(*at).is_some())
            .fold((0.0f32, 0.0f32), |m, (_, wear, times)| {
                (m.0.max(*wear), m.1.max(*times))
            });
        field.silt.wash = if flow.river { wash_load(times) } else { 0.0 };
        let resting = flow.river && field.is_resting(&fed);
        for (source, id, settings, at) in sources.iter().filter(|_| !resting) {
            run_source(
                &mut field,
                (*source, *id, settings, *at),
                &flow.liquid,
                dt,
                &mut sent,
            );
        }
        let flowing = Flowing {
            density: fluid.density as f32,
            viscosity: fluid.viscosity.value as f32,
            roughness: flow.roughness.max(0.0),
            yield_stress: if flow.yield_stress > 0.0 {
                flow.yield_stress
            } else {
                fluid.yield_stress as f32
            },
            gravity,
        };
        let mut entries = Vec::new();
        if let Some(wanted) =
            wake::survey(&field.view, &solids, &mut field.afloat, &mut entries, dt)
        {
            wake::displace(field.grid_mut(), &wanted);
        }
        if fluid.viscosity.value < SPLASHES {
            for entry in entries {
                splash(world, &mut field, (*entity, flow), &entry);
            }
        }
        // Un corps a pu réveiller une rivière figée.
        if field.flood_turn > 0 || (flow.river && rush > 0.0) {
            field.flood(world, (flow, flow.erosion.max(rush)), flowing, sky, dt);
        } else if !(resting && field.is_resting(&fed)) {
            field.step(flow, flowing, sky, dt);
            let steady = &mut field.steady;
            steady.young = steady.young.saturating_add(1);
            steady.settled |= !flow.river || rush > 0.0 || steady.young > YOUTH;
            let wear = flow.erosion.max(rush);
            if wear > 0.0 && steady.settled {
                erode::step(world, &mut field, (flow, wear), &flowing, (Task::All, dt));
            }
            let mut steady = std::mem::take(&mut field.steady);
            if flow.river && rush == 0.0 && steady.watch(field.grid(), || field.silt().afloat, &fed)
            {
                field.grid_mut().freeze();
            }
            field.steady = steady;
        }
        world.entity_mut(*entity).insert(field);
    }
    for (target, liquid, volume) in sent {
        deliver(world, target, &liquid, volume, report);
    }
    for (entity, id, flow, _) in flows {
        if let (Some(field), Ok(fluid)) =
            (world.get::<FlowField>(entity), cache.fluid(&flow.liquid))
            && field.revision.is_some()
        {
            let view = field.view.clone();
            streams.push(Stream {
                entity: Some(entity),
                id,
                fluid,
                water: Sheet::Grid(view),
            });
        }
    }
    streams
}

/// Lève la plaque visible et solide des vannes qui s'ouvrent.
fn lift_plates(world: &mut World, gates: &[(Entity, LiquidGate, Transform3d)]) {
    for (entity, gate, _) in gates {
        let wanted = plate_height(gate);
        for plate in plates_of(world, *entity) {
            let local = world.get::<Parent>(plate).and_then(|p| p.local);
            if let Some(LocalTransform::D3(mut local)) = local
                && (local.translation.y - wanted).abs() > 1e-4
                && let Some(mut parent) = world.get_mut::<Parent>(plate)
            {
                local.translation.y = wanted;
                parent.local = Some(LocalTransform::D3(local));
            }
        }
    }
}

fn run_source(
    field: &mut FlowField,
    (entity, _, source, at): Source<'_>,
    liquid: &str,
    dt: f32,
    sent: &mut Vec<(EntityId, String, f64)>,
) {
    if !source.open || source.rate == 0.0 || !source.rate.is_finite() {
        return;
    }
    if field.view.cell_at(at).is_none() {
        return;
    }
    let owed =
        field.owed.get(&entity).copied().unwrap_or(0.0) + f64::from(source.rate) * f64::from(dt);
    let moved = field.pour(at, source.radius, owed);
    // Une pompe à sec n'accumule pas de retard.
    let left = if source.rate < 0.0 && moved > 0.5 * owed {
        0.0
    } else {
        owed - moved
    };
    field.owed.insert(entity, left);
    if moved < 0.0
        && let Some(target) = source.into
    {
        sent.push((target, liquid.to_owned(), -moved));
    }
}

/// Livre ce qu'une pompe envoie : dans une cuve, ou au sol près d'une entité.
fn deliver(
    world: &mut World,
    target: EntityId,
    liquid: &str,
    volume: f64,
    report: &mut LiquidReport,
) {
    let Ok(entity) = entity_by_id(world, target) else {
        report.problems.push(format!(
            "la cible {target} d'une pompe est introuvable : le liquide est perdu"
        ));
        return;
    };
    if let Some(mut tank) = world.get_mut::<LiquidTank>(entity) {
        pour_into(&mut tank, liquid, volume);
        return;
    }
    let Some(at) = world.get::<Transform3d>(entity).map(|t| t.translation) else {
        return;
    };
    let mut fields = world.query::<(&LiquidFlow, &mut FlowField)>();
    let found = fields
        .iter_mut(world)
        .find(|(flow, field)| flow.liquid == liquid && field.view.cell_at(at).is_some());
    match found {
        Some((_, mut field)) => {
            field.pour(at, 0.5, volume);
        }
        None => report.problems.push(format!(
            "la cible {target} d'une pompe n'est ni une cuve ni dans une étendue du même liquide : le liquide est perdu"
        )),
    }
}
