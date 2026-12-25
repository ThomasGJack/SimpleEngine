//! Écoulement autour du décor : abri, contournement, accélération entre les immeubles.
//!
//! Méthode des modèles de vent urbain à bilan de masse (Sasaki, 1970 ; Röckle, 1990) :
//!
//! 1. le décor est découpé en cases ; chaque face garde sa part ouverte (porte, fenêtre) ;
//! 2. on suit l'air dans le sens du vent : un obstacle l'arrête, puis la turbulence ramène peu
//!    à peu du vent dans son sillage ;
//! 3. on corrige le champ, le moins possible, pour que l'air ne disparaisse nulle part : il
//!    contourne les murs et accélère dans les passages étroits.
//!
//! Le résultat est proportionnel à la vitesse du vent : il ne se recalcule que si le décor ou
//! la direction change, dans un fil à part ou, sans fil disponible, morceau par morceau.

use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll, Waker};

use glam::{Vec2, Vec3};
use se_physics::convert::{from_v, single, v};
use se_physics::rapier3d::parry::query::Ray;
use se_physics::rapier3d::parry::shape::ShapeType;
use se_physics::rapier3d::prelude as rp;
use se_physics::{CollisionLayer, Scenery3d};

use crate::profile::{height_factor, mixing_length};

/// Pente (tangente) au-delà de laquelle l'air décolle derrière une crête (environ 17°).
const SEPARATION: f32 = 0.3;
/// Mélange du calcul des sorties : une façade ne freine l'air que tout près d'elle.
const EXIT_MIXING: f32 = 20.0;
/// La turbulence d'un sillage est plus forte que celle du vent libre.
const WAKE_MIXING: f32 = 2.0;
/// Passes de la correction de masse.
const SWEEPS: usize = 90;
/// Rayons lancés à travers une face, pour mesurer sa part ouverte.
const PROBES: [[f32; 2]; 4] = [[-0.25, -0.25], [0.25, -0.25], [-0.25, 0.25], [0.25, 0.25]];

/// Taille des cartes de vent.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FlowLimits {
    /// Nombre maximal de cases.
    pub cells: usize,
    /// Plus petite case horizontale (m) ; la hauteur d'une case en est la moitié.
    pub finest: f32,
    /// Étendue maximale (m), autour du centre du décor.
    pub extent: f32,
}

impl Default for FlowLimits {
    fn default() -> Self {
        Self {
            cells: 1_600_000,
            finest: 1.0,
            extent: 4000.0,
        }
    }
}

/// Cases visitées entre deux pauses d'un calcul étalé : quelques millisecondes.
const STRIDE: usize = 400_000;

/// Rythme d'un calcul long : il s'interrompt de lui-même, pour tenir dans les images d'un
/// navigateur qui n'a pas de fil à lui donner.
#[derive(Default)]
struct Pace {
    visited: usize,
}

impl Pace {
    /// Compte `cells` cases visitées et rend la main quand la part de l'image est épuisée.
    async fn spend(&mut self, cells: usize) {
        self.visited += cells;
        if self.visited < STRIDE {
            return;
        }
        self.visited = 0;
        let mut paused = false;
        std::future::poll_fn(|_| {
            if std::mem::replace(&mut paused, true) {
                Poll::Ready(())
            } else {
                Poll::Pending
            }
        })
        .await;
    }
}

/// Carte en cours de calcul, morceau par morceau.
pub(crate) type FlowTask = Pin<Box<dyn Future<Output = FlowMap> + Send + Sync>>;

/// Avance `task` jusqu'à sa prochaine pause ; la carte si elle est finie.
pub(crate) fn advance(task: &mut FlowTask) -> Option<FlowMap> {
    match task.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(map) => Some(map),
        Poll::Pending => None,
    }
}

/// Termine `task` d'une traite.
pub(crate) fn finish(task: FlowTask) -> FlowMap {
    at_once(task)
}

/// Mène un calcul étalé jusqu'au bout, sans tenir compte de ses pauses.
fn at_once<T>(task: impl Future<Output = T>) -> T {
    let mut task = std::pin::pin!(task);
    loop {
        if let Poll::Ready(done) = task.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
            return done;
        }
    }
}

/// Décor prêt pour un calcul : cases, faces ouvertes, hauteur du sol.
pub(crate) struct Grid {
    origin: Vec3,
    /// Taille d'une case : horizontale, verticale.
    step: [f32; 2],
    /// Cases en X, Y (hauteur), Z.
    n: [usize; 3],
    /// Rayons arrêtés à travers la face vers +X, +Y, +Z (un bit chacun).
    shut: [Vec<u8>; 3],
    /// Hauteur du sol au centre de chaque colonne.
    ground: Vec<f32>,
}

/// Tableaux d'une carte qui ne sert plus, repris par la suivante.
#[derive(Default)]
pub(crate) struct Spare {
    shut: [Vec<u8>; 3],
    air: Vec<[f32; 3]>,
}

/// Tableau de `count` marques nulles, dans la place de `old`.
fn cleared(mut old: Vec<u8>, count: usize) -> Vec<u8> {
    old.clear();
    old.reserve_exact(count);
    old.resize(count, 0);
    old
}

/// Champs de travail d'un calcul. Ils se suivent dans un seul bloc, nul au départ : assez gros,
/// le système le reprend en entier à la fin. Un serveur refait sa carte chaque fois que le vent
/// tourne ; des blocs à part morcelleraient sa mémoire, et celle qu'il occupe ne cesserait de
/// monter.
struct Fields<'a> {
    open: [&'a mut [f32]; 3],
    share: &'a mut [f32],
    /// Deux tableaux de travail du départ, puis les deux moitiés de la correction de masse.
    rest: &'a mut [f32],
}

impl<'a> Fields<'a> {
    fn size(grid: &Grid) -> usize {
        4 * grid.cells() + (2 * HALF_FIELDS * Board::new(grid).size()).max(2 * grid.cells())
    }

    fn split(block: &'a mut [f32], cells: usize) -> Self {
        let mut rest = block;
        let mut next = || {
            let (field, after) = std::mem::take(&mut rest).split_at_mut(cells);
            rest = after;
            field
        };
        Self {
            open: [next(), next(), next()],
            share: next(),
            rest,
        }
    }
}

/// Champs d'une moitié du damier : potentiel, divergence, poids et trois liens.
const HALF_FIELDS: usize = 6;

/// Rangement en damier : les cases noires d'un côté, les blanches de l'autre. Une case ne
/// touche que des cases de l'autre couleur, donc une moitié se corrige d'un bloc, dans
/// n'importe quel ordre et sur plusieurs fils, avec le même résultat.
#[derive(Clone, Copy)]
struct Board {
    n: [usize; 3],
    /// Cases d'une couleur dans une rangée le long de X.
    half: usize,
}

impl Board {
    fn new(grid: &Grid) -> Self {
        Self {
            n: grid.n,
            half: grid.n[0].div_ceil(2),
        }
    }

    /// Une case nulle de chaque côté : le bord ne demande aucun test.
    fn stride(self) -> usize {
        self.half + 2
    }

    fn size(self) -> usize {
        self.stride() * self.n[1] * self.n[2]
    }

    /// Couleur et place de la case `(i, k, j)`.
    fn place(self, [i, k, j]: [usize; 3]) -> (usize, usize) {
        let row = k * self.n[2] + j;
        ((i + k + j) % 2, row * self.stride() + 1 + i / 2)
    }
}

/// Une moitié du damier.
struct Half<'a> {
    potential: &'a mut [f32],
    divergence: &'a mut [f32],
    weight: &'a mut [f32],
    /// Liens vers la case suivante de chaque axe.
    links: [&'a mut [f32]; 3],
}

impl<'a> Half<'a> {
    fn split(rest: &'a mut [f32], board: Board) -> [Self; 2] {
        let mut fields = rest.chunks_exact_mut(board.size().max(1));
        let mut next = || fields.next().unwrap_or_default();
        std::array::from_fn(|_| Self {
            potential: next(),
            divergence: next(),
            weight: next(),
            links: [next(), next(), next()],
        })
    }
}

/// `len` nombres de `field` à partir de `start`.
fn part(field: &[f32], start: usize, len: usize) -> &[f32] {
    &field[start..][..len]
}

/// Une passe de correction sur une couleur, d'après l'autre.
struct Relax<'a> {
    board: Board,
    color: usize,
    relax: f32,
    divergence: &'a [f32],
    weight: &'a [f32],
    links: [&'a [f32]; 3],
    other: &'a [f32],
    other_links: [&'a [f32]; 3],
    /// Rangée nulle, pour les voisines hors du domaine.
    zero: &'a [f32],
}

impl Relax<'_> {
    /// Une tranche horizontale de cette couleur.
    fn slice(&self, k: usize, potential: &mut [f32]) {
        let (nz, ny) = (self.board.n[2], self.board.n[1]);
        for (j, line) in potential.chunks_exact_mut(self.board.stride()).enumerate() {
            let row = k * nz + j;
            let above = (k + 1 < ny).then(|| row + nz);
            let below = k.checked_sub(1).map(|_| row - nz);
            let next = (j + 1 < nz).then(|| row + 1);
            let last = j.checked_sub(1).map(|_| row - 1);
            self.line(
                row,
                (k + j + self.color) % 2,
                [above, below, next, last],
                line,
            );
        }
    }

    /// Une rangée d'une couleur. `first` : X de sa première case (0 ou 1). `near` : rangées
    /// au-dessus, au-dessous, suivante et précédente.
    fn line(&self, row: usize, first: usize, near: [Option<usize>; 4], line: &mut [f32]) {
        let (half, stride) = (self.board.half, self.board.stride());
        let start = row * stride + 1;
        // Même place dans une rangée de l'autre couleur, ou du vide.
        let zero = self.zero;
        let of = |row: Option<usize>, field| match row {
            Some(row) => part(field, row * stride + 1, half),
            None => part(zero, 0, half),
        };
        let [above, below, next, last] = near;
        let potential = &mut line[1..][..half];
        let divergence = part(self.divergence, start, half);
        let weight = part(self.weight, start, half);
        // Le long de X, les voisines sont à la même place et à côté, selon la couleur.
        let ahead = part(self.other, start + first, half);
        let ahead_link = part(self.links[0], start, half);
        let behind = part(self.other, start + first - 1, half);
        let behind_link = part(self.other_links[0], start + first - 1, half);
        let up = of(above, self.other);
        let up_link = part(self.links[1], start, half);
        let down = of(below, self.other);
        let down_link = of(below, self.other_links[1]);
        let after = of(next, self.other);
        let after_link = part(self.links[2], start, half);
        let before = of(last, self.other);
        let before_link = of(last, self.other_links[2]);
        for (m, value) in potential.iter_mut().enumerate() {
            let sum = -divergence[m]
                + ahead_link[m] * ahead[m]
                + behind_link[m] * behind[m]
                + up_link[m] * up[m]
                + down_link[m] * down[m]
                + after_link[m] * after[m]
                + before_link[m] * before[m];
            *value += self.relax * (sum * weight[m] - *value);
        }
    }
}

/// Vent autour du décor, pour un vent de 1 m/s à 10 m de hauteur.
pub struct FlowMap {
    grid: Grid,
    /// Vent au centre de chaque case.
    air: Vec<[f32; 3]>,
    /// Direction du vent du calcul (X, Z).
    pub(crate) heading: Vec2,
}

fn open_share(mask: u8) -> f32 {
    (4 - mask.count_ones()) as f32 / 4.0
}

/// Hauteur du sol quand rien ne demande de carte : la dalle la plus basse, sinon 0.
pub(crate) fn flat_ground(scenery: &[Scenery3d]) -> f32 {
    scenery
        .iter()
        .map(|s| (s.layer == CollisionLayer::Terrain, aabb(s)))
        .filter(|(terrain, b)| *terrain || is_flat(b))
        .map(|(_, b)| b.max.y)
        .min_by(f32::total_cmp)
        .unwrap_or(0.0)
}

struct Bounds {
    min: Vec3,
    max: Vec3,
}

fn aabb(s: &Scenery3d) -> Bounds {
    let b = s.shape.compute_aabb(&s.pose);
    Bounds {
        min: from_v(b.mins),
        max: from_v(b.maxs),
    }
}

/// Dalle assez large pour servir de sol.
fn is_flat(b: &Bounds) -> bool {
    let size = b.max - b.min;
    size.x.min(size.z) >= 8.0 && size.y * 5.0 <= size.x.min(size.z)
}

#[derive(Clone, Copy, PartialEq)]
enum Role {
    Terrain,
    Floor,
    Obstacle,
}

fn roles(scenery: &[Scenery3d], bounds: &[Bounds]) -> Vec<Role> {
    scenery
        .iter()
        .zip(bounds)
        .map(|(s, b)| {
            if s.layer == CollisionLayer::Terrain || s.shape.shape_type() == ShapeType::HeightField
            {
                return Role::Terrain;
            }
            // Une dalle est un sol si rien n'est dessous ; sinon c'est un toit ou un étage.
            let lowest = || {
                bounds.iter().all(|o| {
                    o.min.y >= b.min.y - 0.1
                        || o.max.x <= b.min.x
                        || o.min.x >= b.max.x
                        || o.max.z <= b.min.z
                        || o.min.z >= b.max.z
                })
            };
            if is_flat(b) && lowest() {
                Role::Floor
            } else {
                Role::Obstacle
            }
        })
        .collect()
}

/// Découpage choisi pour un décor, avant le remplissage des cases.
pub(crate) struct Layout {
    bounds: Vec<Bounds>,
    roles: Vec<Role>,
    origin: Vec3,
    step: [f32; 2],
    n: [usize; 3],
}

impl Layout {
    /// `None` s'il n'y a que du plat : le vent libre suffit.
    pub(crate) fn new(scenery: &[Scenery3d], limits: &FlowLimits) -> Option<Self> {
        let bounds: Vec<Bounds> = scenery.iter().map(aabb).collect();
        let roles = roles(scenery, &bounds);
        let mut min = Vec3::INFINITY;
        let mut max = Vec3::NEG_INFINITY;
        for (b, role) in bounds.iter().zip(&roles) {
            let relief = b.max.y - b.min.y > 1.0;
            if *role == Role::Obstacle || *role == Role::Terrain && relief {
                min = min.min(b.min);
                max = max.max(b.max);
            }
        }
        if !(min.is_finite() && max.is_finite()) {
            return None;
        }
        // De la place autour : le vent s'écarte avant l'obstacle et revient après.
        let height = (max.y - min.y).max(2.0);
        let margin = (3.0 * height).clamp(6.0, 80.0);
        let center = (min + max) / 2.0;
        let half = ((max - min) / 2.0 + margin).min(Vec3::splat(limits.extent / 2.0));
        let size = [
            2.0 * half.x,
            height + (0.8 * height).clamp(4.0, 60.0),
            2.0 * half.z,
        ];
        let mut h = limits.finest.max(0.1);
        let n = loop {
            let n = [
                (size[0] / h).ceil() as usize,
                (size[1] / (h / 2.0)).ceil() as usize,
                (size[2] / h).ceil() as usize,
            ];
            if n[0] * n[1] * n[2] <= limits.cells.max(64) {
                break n;
            }
            h *= 1.15;
        };
        Some(Self {
            bounds,
            roles,
            origin: Vec3::new(
                center.x - n[0] as f32 * h / 2.0,
                min.y,
                center.z - n[2] as f32 * h / 2.0,
            ),
            step: [h, h / 2.0],
            n,
        })
    }

    pub(crate) fn cells(&self) -> usize {
        self.n[0] * self.n[1] * self.n[2]
    }

    /// Calcul de l'écoulement d'un vent de direction `heading` (X, Z) sur un sol de rugosité
    /// `z0`. Long : à finir dans un fil à part, ou à avancer image par image. `wide` : sur tous
    /// les cœurs, quand le jeu attend la carte ; même résultat.
    pub(crate) fn solve(
        self,
        scenery: Arc<Vec<Scenery3d>>,
        heading: Vec2,
        z0: f32,
        spare: Spare,
        wide: bool,
    ) -> FlowTask {
        Box::pin(async move {
            let mut pace = Pace::default();
            let grid = self.fill(&scenery, spare.shut, &mut pace).await;
            FlowMap::solve(grid, heading, z0, spare.air, wide, &mut pace).await
        })
    }

    /// Remplit les cases.
    async fn fill(self, scenery: &[Scenery3d], shut: [Vec<u8>; 3], pace: &mut Pace) -> Grid {
        let count = self.cells();
        let mut grid = Grid {
            origin: self.origin,
            step: self.step,
            n: self.n,
            shut: shut.map(|old| cleared(old, count)),
            ground: vec![self.origin.y; self.n[0] * self.n[2]],
        };
        grid.lay_ground(scenery, &self.bounds, &self.roles);
        for ((s, b), role) in scenery.iter().zip(&self.bounds).zip(&self.roles) {
            if *role == Role::Obstacle {
                let sides: [usize; 3] =
                    std::array::from_fn(|a| grid.range(a, b.min[a], b.max[a], 1).len());
                // Jusqu'à douze rayons par case.
                pace.spend(12 * sides.iter().product::<usize>()).await;
                grid.block(s, b);
            }
        }
        grid
    }
}

impl Grid {
    pub(crate) fn cells(&self) -> usize {
        self.n[0] * self.n[1] * self.n[2]
    }

    fn index(&self, i: usize, k: usize, j: usize) -> usize {
        (k * self.n[2] + j) * self.n[0] + i
    }

    fn center(&self, i: usize, k: usize, j: usize) -> Vec3 {
        self.origin
            + Vec3::new(
                (i as f32 + 0.5) * self.step[0],
                (k as f32 + 0.5) * self.step[1],
                (j as f32 + 0.5) * self.step[0],
            )
    }

    /// Cases dont le centre est entre `from` et `to` sur un axe, élargies de `extra`.
    fn range(&self, axis: usize, from: f32, to: f32, extra: usize) -> std::ops::Range<usize> {
        let step = self.step[usize::from(axis == 1)];
        let at = |x: f32| ((x - self.origin[axis]) / step).floor();
        let first = (at(from) - extra as f32).max(0.0) as usize;
        let last = (at(to) + 1.0 + extra as f32).max(0.0) as usize;
        first.min(self.n[axis])..last.min(self.n[axis])
    }

    fn lay_ground(&mut self, scenery: &[Scenery3d], bounds: &[Bounds], roles: &[Role]) {
        let columns = self.n[0] * self.n[2];
        let mut floor = vec![f32::INFINITY; columns];
        let mut terrain = vec![f32::NEG_INFINITY; columns];
        for ((s, b), role) in scenery.iter().zip(bounds).zip(roles) {
            if *role == Role::Obstacle {
                continue;
            }
            let reach = b.max.y - b.min.y + 2.0;
            for j in self.range(2, b.min.z, b.max.z, 0) {
                for i in self.range(0, b.min.x, b.max.x, 0) {
                    let c = self.center(i, 0, j);
                    let ray = Ray::new(v(Vec3::new(c.x, b.max.y + 1.0, c.z)), v(Vec3::NEG_Y));
                    let Some(depth) = s.shape.cast_ray(&s.pose, &ray, reach.into(), false) else {
                        continue;
                    };
                    let y = b.max.y + 1.0 - single(depth);
                    let at = j * self.n[0] + i;
                    if *role == Role::Terrain {
                        terrain[at] = terrain[at].max(y);
                    } else {
                        floor[at] = floor[at].min(y);
                    }
                }
            }
        }
        for ((ground, floor), terrain) in self.ground.iter_mut().zip(floor).zip(terrain) {
            if terrain.is_finite() {
                *ground = terrain;
            } else if floor.is_finite() {
                *ground = floor;
            }
        }
    }

    /// Ferme les faces que traverse un obstacle.
    fn block(&mut self, s: &Scenery3d, b: &Bounds) {
        let offsets = |axis: usize, probe: [f32; 2]| {
            let [h, v] = self.step;
            match axis {
                0 => Vec3::new(0.0, probe[1] * v, probe[0] * h),
                1 => Vec3::new(probe[0] * h, 0.0, probe[1] * h),
                _ => Vec3::new(probe[0] * h, probe[1] * v, 0.0),
            }
        };
        let probes: [[Vec3; 4]; 3] =
            std::array::from_fn(|axis| PROBES.map(|probe| offsets(axis, probe)));
        for k in self.range(1, b.min.y, b.max.y, 1) {
            for j in self.range(2, b.min.z, b.max.z, 1) {
                for i in self.range(0, b.min.x, b.max.x, 1) {
                    let at = self.index(i, k, j);
                    let c = self.center(i, k, j);
                    for axis in 0..3 {
                        let step = self.step[usize::from(axis == 1)];
                        let mut dir = rp::Vector::new(0.0, 0.0, 0.0);
                        dir[axis] = 1.0;
                        for (bit, offset) in probes[axis].iter().enumerate() {
                            let mask = 1 << bit;
                            if self.shut[axis][at] & mask != 0 {
                                continue;
                            }
                            let p = c + *offset;
                            // Hors de la boîte englobante : rien à tester.
                            if (0..3).any(|a| {
                                p[a] > b.max[a]
                                    || p[a] + if a == axis { step } else { 0.0 } < b.min[a]
                            }) {
                                continue;
                            }
                            let ray = Ray::new(v(p), dir);
                            if s.shape.cast_ray(&s.pose, &ray, step.into(), true).is_some() {
                                self.shut[axis][at] |= mask;
                            }
                        }
                    }
                }
            }
        }
    }

    fn ground_at(&self, i: usize, j: usize) -> f32 {
        self.ground[j * self.n[0] + i]
    }

    /// Part ouverte de la face entre une case et la suivante sur un axe (0 sous le sol).
    /// `air` : tableau de travail.
    fn openings(&self, open: &mut [&mut [f32]; 3], air: &mut [f32]) {
        let [nx, ny, nz] = self.n;
        let strides = [1, nx * nz, nx];
        for k in 0..ny {
            for j in 0..nz {
                for i in 0..nx {
                    air[self.index(i, k, j)] =
                        f32::from(self.center(i, k, j).y > self.ground_at(i, j));
                }
            }
        }
        for k in 0..ny {
            for j in 0..nz {
                for i in 0..nx {
                    let at = self.index(i, k, j);
                    let position = [i, k, j];
                    for axis in 0..3 {
                        let last = position[axis] + 1 == self.n[axis];
                        if air[at] > 0.0 && (last || air[at + strides[axis]] > 0.0) {
                            open[axis][at] = open_share(self.shut[axis][at]);
                        }
                    }
                }
            }
        }
    }

    /// L'air passe-t-il en ligne droite de `a` à `b` ? Part ouverte de la face la plus fermée.
    pub(crate) fn clear_between(&self, a: Vec3, b: Vec3) -> f32 {
        let length = a.distance(b);
        let steps = ((length / (0.5 * self.step[1])).ceil() as usize).clamp(1, 256);
        let mut clear = 1.0f32;
        let mut last: Option<[usize; 3]> = None;
        for s in 0..=steps {
            let p = a.lerp(b, s as f32 / steps as f32);
            let cell = self.cell_of(p);
            if let (Some(from), Some(to)) = (last, cell) {
                for axis in 0..3 {
                    if from[axis] != to[axis] {
                        let mut face = from;
                        face[axis] = from[axis].min(to[axis]);
                        let at = self.index(face[0], face[1], face[2]);
                        clear = clear.min(open_share(self.shut[axis][at]));
                    }
                }
            }
            last = cell;
            if clear == 0.0 {
                break;
            }
        }
        clear
    }

    fn cell_of(&self, p: Vec3) -> Option<[usize; 3]> {
        let d = p - self.origin;
        let q = [d.x / self.step[0], d.y / self.step[1], d.z / self.step[0]];
        (0..3)
            .all(|a| q[a] >= 0.0 && q[a] < self.n[a] as f32)
            .then(|| q.map(|x| x as usize))
    }
}

/// Résout `below·x[n−1] + (1 + below + above)·x[n] + above·x[n+1] = r` (Thomas).
fn diffuse(line: &mut [f32], links: &[f32], end: Option<f32>, work: &mut Vec<[f32; 2]>) {
    // `links[n]` relie n et n+1 ; le dernier relie à `end`.
    work.clear();
    let mut before = 0.0;
    let count = line.len();
    for n in 0..count {
        let after = if n + 1 < count || end.is_some() {
            links[n]
        } else {
            0.0
        };
        let source = line[n]
            + if n + 1 == count {
                after * end.unwrap_or(0.0)
            } else {
                0.0
            };
        let [c, d] = work.last().copied().unwrap_or([0.0, 0.0]);
        let pivot = 1.0 + before + after - before * c;
        work.push([after / pivot, (source + before * d) / pivot]);
        before = after;
    }
    let mut next = 0.0;
    for n in (0..count).rev() {
        let [c, d] = work[n];
        next = d + if n + 1 < count { c * next } else { 0.0 };
        line[n] = next;
    }
}

impl FlowMap {
    async fn solve(
        grid: Grid,
        heading: Vec2,
        z0: f32,
        air: Vec<[f32; 3]>,
        wide: bool,
        pace: &mut Pace,
    ) -> Self {
        let heading = heading.normalize_or(Vec2::X);
        let mut block = vec![0.0f32; Fields::size(&grid)];
        let mut fields = Fields::split(&mut block, grid.cells());
        let (above, exits) = fields.rest.split_at_mut(grid.cells());
        let exits = &mut exits[..grid.cells()];
        grid.openings(&mut fields.open, above);
        let open = fields.open.each_ref().map(|field| &**field);
        // En remontant le vent : l'air n'entre pas dans une pièce d'où il ne peut pas sortir.
        let (down, up) = ((heading, z0, 1.0), (-heading, z0, EXIT_MIXING));
        if wide {
            se_core::par_join(
                || at_once(march(&grid, open, down, fields.share, &mut Pace::default())),
                || at_once(march(&grid, open, up, exits, &mut Pace::default())),
            );
        } else {
            march(&grid, open, down, fields.share, pace).await;
            march(&grid, open, up, exits, pace).await;
        }
        for (share, exit) in fields.share.iter_mut().zip(exits) {
            *share *= (*exit * 4.0).min(1.0);
        }
        let air = conserve_mass(&grid, fields, (heading, z0), air, wide, pace).await;
        Self { grid, air, heading }
    }

    /// Une carte qui ne sert plus laisse sa place à la prochaine.
    pub(crate) fn recycle(self) -> Spare {
        Spare {
            shut: self.grid.shut,
            air: self.air,
        }
    }

    /// Vent en `p` pour 1 m/s à 10 m, `None` hors de la carte. Se raccorde au vent libre au bord.
    pub(crate) fn at(&self, p: Vec3) -> Option<Vec3> {
        let g = &self.grid;
        let d = p - g.origin;
        let q = [d.x / g.step[0], d.y / g.step[1], d.z / g.step[0]];
        if (0..3).any(|a| q[a].is_nan() || q[a] < 0.0 || q[a] >= g.n[a] as f32) {
            return None;
        }
        let mut low = [0usize; 3];
        let mut t = [0.0f32; 3];
        for a in 0..3 {
            let x = (q[a] - 0.5).clamp(0.0, (g.n[a] - 1) as f32);
            low[a] = (x as usize).min(g.n[a].saturating_sub(2));
            t[a] = (x - low[a] as f32).min(1.0);
        }
        let stride = [1, g.n[0] * g.n[2], g.n[0]];
        let base = g.index(low[0], low[1], low[2]);
        let mut sum = Vec3::ZERO;
        for corner in 0..8usize {
            let mut at = base;
            let mut w = 1.0;
            for a in 0..3 {
                if corner >> a & 1 == 1 && g.n[a] > 1 {
                    at += stride[a];
                    w *= t[a];
                } else {
                    w *= 1.0 - t[a];
                }
            }
            sum += Vec3::from(self.air[at]) * w;
        }
        Some(sum)
    }

    /// Hauteur du sol sous `p`, `None` hors de la carte.
    pub(crate) fn ground(&self, p: Vec3) -> Option<f32> {
        let g = &self.grid;
        let i = (p.x - g.origin.x) / g.step[0];
        let j = (p.z - g.origin.z) / g.step[0];
        (i >= 0.0 && j >= 0.0 && i < g.n[0] as f32 && j < g.n[2] as f32)
            .then(|| g.ground_at(i as usize, j as usize))
    }

    /// Part d'un souffle qui passe de `a` à `b`.
    pub(crate) fn clear_between(&self, a: Vec3, b: Vec3) -> f32 {
        self.grid.clear_between(a, b)
    }

    /// Nombre de cases et taille d'une case (m).
    pub(crate) fn size(&self) -> (usize, f32) {
        (self.grid.cells(), self.grid.step[0])
    }
}

/// Remplit `share`, nul au départ : part du vent libre qui reste en chaque case (0 : arrêté,
/// 1 : intact), avant correction.
async fn march(
    grid: &Grid,
    open: [&[f32]; 3],
    (heading, z0, boost): (Vec2, f32, f32),
    share: &mut [f32],
    pace: &mut Pace,
) {
    let [nx, ny, nz] = grid.n;
    let [h, dy] = grid.step;
    let along_x = heading.x.abs() >= heading.y.abs();
    let (lead, cross) = if along_x {
        (heading.x, heading.y)
    } else {
        (heading.y, heading.x)
    };
    let (slices, width) = if along_x { (nx, nz) } else { (nz, nx) };
    let (lead_axis, cross_axis) = if along_x { (0, 2) } else { (2, 0) };
    let forward = lead > 0.0;
    // Décalage en travers d'une tranche à la suivante, et distance parcourue.
    let slant = cross / lead.abs();
    let travel = h * (1.0 + slant * slant).sqrt();
    let index = |s: usize, c: usize, k: usize| {
        if along_x {
            grid.index(s, k, c)
        } else {
            grid.index(c, k, s)
        }
    };
    let ground = |s: usize, c: usize| {
        if along_x {
            grid.ground_at(s, c)
        } else {
            grid.ground_at(c, s)
        }
    };
    let mut work = Vec::new();
    let mut line = Vec::new();
    let mut links = Vec::new();
    let mut wakes = vec![0.0f32; width];
    let mixing = |y: f32, wake: f32| {
        boost
            * if y < wake {
                WAKE_MIXING * mixing_length(wake, z0)
            } else {
                mixing_length(y, z0)
            }
    };
    for order in 0..slices {
        let s = if forward { order } else { slices - 1 - order };
        pace.spend(4 * width * ny).await;
        let before = (order > 0).then(|| if forward { s - 1 } else { s + 1 });
        for c in 0..width {
            let here = ground(s, c);
            // Case d'où vient l'air, entre deux colonnes.
            let neighbor = if slant > 0.0 {
                c.checked_sub(1)
            } else {
                (c + 1 < width).then_some(c + 1)
            };
            let w = slant.abs().min(1.0);
            for k in 0..ny {
                let y = grid.origin.y + (k as f32 + 0.5) * dy;
                if y <= here {
                    continue;
                }
                let at = index(s, c, k);
                let Some(prev) = before else {
                    share[at] = 1.0;
                    continue;
                };
                // L'air suit le sol, mais décolle derrière une pente trop raide.
                let from = |column: usize| -> f32 {
                    let shift = (ground(prev, column) - here).min(SEPARATION * travel) / dy;
                    let q = (k as f32 + shift).clamp(0.0, (ny - 1) as f32);
                    let low = (q as usize).min(ny - 1);
                    let high = (low + 1).min(ny - 1);
                    let t = q - low as f32;
                    let value = |k: usize| share[index(prev, column, k)];
                    value(low) * (1.0 - t) + value(high) * t
                };
                let edge = index(if forward { prev } else { s }, c, k);
                let straight = open[lead_axis][edge].max(underground(grid, prev, c, k, along_x));
                let mut r = (1.0 - w) * straight * from(c);
                if w > 0.0 {
                    r += w * match neighbor {
                        None => 1.0,
                        Some(side) => {
                            let low = c.min(side);
                            let lead_side = index(if forward { prev } else { s }, side, k);
                            // Deux chemins en équerre ; l'air prend le plus ouvert.
                            let first =
                                open[lead_axis][lead_side] * open[cross_axis][index(s, low, k)];
                            let second = open[cross_axis][index(prev, low, k)] * straight;
                            let free = underground(grid, prev, side, k, along_x);
                            first.max(second).max(free) * from(side)
                        }
                    };
                }
                share[at] = r;
            }
        }
        // Mélange vertical, puis en travers. Dans un sillage, les tourbillons ont sa taille.
        for c in 0..width {
            line.clear();
            links.clear();
            let here = ground(s, c);
            let top = (0..ny)
                .rev()
                .find(|k| {
                    let y = grid.origin.y + (*k as f32 + 0.5) * dy;
                    y > here && share[index(s, c, *k)] < 0.8
                })
                .map_or(0.0, |k| grid.origin.y + (k + 1) as f32 * dy - here);
            wakes[c] = top;
            for k in 0..ny {
                let at = index(s, c, k);
                let y = grid.origin.y + (k + 1) as f32 * dy - here;
                line.push(share[at]);
                links.push(open[1][at] * mixing(y.max(dy), top) * travel / (dy * dy));
            }
            diffuse(&mut line, &links, Some(1.0), &mut work);
            for (k, v) in line.iter().enumerate() {
                share[index(s, c, k)] = *v;
            }
        }
        for k in 0..ny {
            line.clear();
            links.clear();
            for (c, &wake) in wakes.iter().enumerate().take(width) {
                let at = index(s, c, k);
                let y = grid.origin.y + (k as f32 + 0.5) * dy - ground(s, c);
                line.push(share[at]);
                links.push(open[cross_axis][at] * mixing(y.max(dy), wake) * travel / (h * h));
            }
            diffuse(&mut line, &links, None, &mut work);
            for (c, v) in line.iter().enumerate() {
                share[index(s, c, k)] = *v;
            }
        }
    }
}

/// 1 si la case d'avant est sous le sol : l'air a suivi la pente, il n'a pas heurté un mur.
fn underground(grid: &Grid, slice: usize, column: usize, k: usize, along_x: bool) -> f32 {
    let (i, j) = if along_x {
        (slice, column)
    } else {
        (column, slice)
    };
    let y = grid.origin.y + (k as f32 + 0.5) * grid.step[1];
    if y <= grid.ground_at(i, j) { 1.0 } else { 0.0 }
}

/// Corrige le moins possible le champ de départ pour qu'il conserve l'air (projection).
async fn conserve_mass(
    grid: &Grid,
    fields: Fields<'_>,
    (heading, z0): (Vec2, f32),
    mut air: Vec<[f32; 3]>,
    wide: bool,
    pace: &mut Pace,
) -> Vec<[f32; 3]> {
    let [nx, ny, nz] = grid.n;
    let steps = [grid.step[0], grid.step[1], grid.step[0]];
    let strides = [1, nx * nz, nx];
    let cells = grid.cells();
    let Fields {
        open,
        share: speed,
        rest,
    } = fields;
    rest.fill(0.0);
    let board = Board::new(grid);
    let mut halves = Half::split(rest, board);
    for (at, speed) in speed.iter_mut().enumerate() {
        let (k, rest) = (at / strides[1], at % strides[1]);
        let y = grid.origin.y + (k as f32 + 0.5) * steps[1] - grid.ground[rest];
        *speed = if y > 0.0 {
            *speed * height_factor(y, z0)
        } else {
            0.0
        };
    }
    let position = |at: usize| {
        let rest = at % strides[1];
        [rest % nx, at / strides[1], rest / nx]
    };
    let toward = [heading.x, 0.0, heading.y];
    // Débit par face vers +axe ; `edge` : face d'entrée du domaine.
    let start = |axis: usize, at: usize, last: bool| {
        let v = if last {
            speed[at]
        } else {
            (speed[at] + speed[at + strides[axis]]) / 2.0
        };
        open[axis][at] * v * toward[axis]
    };
    // Coefficients vers +axe et, à l'entrée, vers le dehors.
    let link = |axis: usize, at: usize| open[axis][at] / (steps[axis] * steps[axis]);
    for (at, &here) in speed.iter().enumerate() {
        let p = position(at);
        let mut sum = 0.0;
        let mut total = 0.0;
        for axis in 0..3 {
            let last = p[axis] + 1 == grid.n[axis];
            sum += start(axis, at, last) / steps[axis];
            total += link(axis, at);
            if p[axis] > 0 {
                let back = at - strides[axis];
                sum -= start(axis, back, false) / steps[axis];
                total += link(axis, back);
            } else if axis != 1 && here > 0.0 {
                sum -= here * toward[axis] / steps[axis];
                total += 1.0 / (steps[axis] * steps[axis]);
            }
        }
        let (color, place) = board.place(p);
        let half = &mut halves[color];
        half.divergence[place] = sum;
        half.weight[place] = if total > 1e-9 { 1.0 / total } else { 0.0 };
        for (axis, links) in half.links.iter_mut().enumerate() {
            links[place] = link(axis, at);
        }
    }
    // Potentiel nul hors du domaine : l'air entre et sort librement.
    let omega = 2.0 / (1.0 + std::f32::consts::PI / nx.min(nz).clamp(8, 48) as f32);
    let zero = vec![0.0f32; board.half];
    // Assez de tranches pour occuper les fils, sans dépasser la part d'une image.
    let batch = (STRIDE / (strides[1] / 2).max(1)).clamp(1, ny);
    let slice = (board.stride() * nz).max(1);
    for sweep in 0..SWEEPS {
        // Sur-relaxation montée doucement (Tchebychev) : pas de dépassement au départ.
        let relax = 1.0 + (omega - 1.0) * ((sweep + 1) as f32 / 8.0).min(1.0);
        for color in 0..2usize {
            let [black, white] = &mut halves;
            let (mine, other) = if color == 0 {
                (black, white)
            } else {
                (white, black)
            };
            let pass = Relax {
                board,
                color,
                relax,
                divergence: mine.divergence,
                weight: mine.weight,
                links: mine.links.each_ref().map(|field| &**field),
                other: other.potential,
                other_links: other.links.each_ref().map(|field| &**field),
                zero: &zero,
            };
            for (rank, slices) in mine.potential.chunks_mut(slice * batch).enumerate() {
                let first = rank * batch;
                pace.spend(slices.len() / slice * strides[1] / 2).await;
                if wide {
                    let mut slices: Vec<&mut [f32]> = slices.chunks_mut(slice).collect();
                    se_core::par_for_each_mut(&mut slices, 1, |k, potential| {
                        pass.slice(first + k, potential);
                    });
                } else {
                    for (k, potential) in slices.chunks_mut(slice).enumerate() {
                        pass.slice(first + k, potential);
                    }
                }
            }
        }
    }
    let potential = |at: usize| {
        let (color, place) = board.place(position(at));
        halves[color].potential[place]
    };
    air.clear();
    air.reserve_exact(cells);
    air.extend((0..cells).map(|at| {
        let p = position(at);
        let (color, place) = board.place(p);
        if halves[color].weight[place] == 0.0 {
            return [0.0; 3];
        }
        std::array::from_fn(|axis| {
            let last = p[axis] + 1 == grid.n[axis];
            let next = if last {
                0.0
            } else {
                potential(at + strides[axis])
            };
            let ahead =
                start(axis, at, last) - open[axis][at] * (next - potential(at)) / steps[axis];
            let behind = if p[axis] > 0 {
                let back = at - strides[axis];
                start(axis, back, false)
                    - open[axis][back] * (potential(at) - potential(back)) / steps[axis]
            } else if axis != 1 {
                speed[at] * toward[axis] - potential(at) / steps[axis]
            } else {
                0.0
            };
            (ahead + behind) / 2.0
        })
    }));
    air
}

#[cfg(test)]
mod tests {
    use super::*;
    use se_ecs::entity::Entity;

    fn slab(center: [f32; 3], size: [f32; 3]) -> Scenery3d {
        Scenery3d {
            shape: {
                let [x, y, z] = size.map(|s| f64::from(s) / 2.0);
                rp::SharedShape::cuboid(x, y, z)
            },
            pose: se_physics::convert::pose_of(Vec3::from(center), glam::Quat::IDENTITY),
            layer: CollisionLayer::Object,
            entity: Entity::PLACEHOLDER,
        }
    }

    fn flow(scenery: &[Scenery3d], heading: Vec2) -> FlowMap {
        let layout = Layout::new(scenery, &FlowLimits::default()).unwrap();
        finish(layout.solve(
            Arc::new(scenery.to_vec()),
            heading,
            0.05,
            Spare::default(),
            true,
        ))
    }

    /// Sans fil disponible, la même carte arrive par petits morceaux.
    #[test]
    fn a_map_made_in_pieces_is_the_same() {
        let scenery = Arc::new(vec![floor(), slab([0.0, 10.0, 0.0], [20.0, 20.0, 20.0])]);
        let layout = || Layout::new(&scenery, &FlowLimits::default()).unwrap();
        let cells = layout().cells();
        let mut task = layout().solve(Arc::clone(&scenery), Vec2::X, 0.05, Spare::default(), false);
        let mut pieces = 1;
        let map = loop {
            if let Some(map) = advance(&mut task) {
                break map;
            }
            pieces += 1;
        };
        assert!(pieces > SWEEPS * cells / STRIDE, "{pieces} morceaux");
        assert_eq!(map.air, flow(&scenery, Vec2::X).air);
    }

    /// Vent qui tourne : une carte prend la place d'une ancienne sans rien en garder.
    #[test]
    fn a_map_made_in_the_place_of_another_is_the_same() {
        let scenery = Arc::new(vec![floor(), slab([0.0, 5.0, 0.0], [10.0, 10.0, 10.0])]);
        let mut spare = Spare::default();
        for turn in 0..4 {
            let heading = Vec2::from_angle(turn as f32);
            let layout = Layout::new(&scenery, &FlowLimits::default()).unwrap();
            let place = spare.air.as_ptr();
            let map =
                finish(layout.solve(Arc::clone(&scenery), heading, 0.05, spare, turn % 2 == 0));
            assert_eq!(map.air, flow(&scenery, heading).air, "direction {turn}");
            assert!(turn == 0 || map.air.as_ptr() == place, "place non reprise");
            spare = map.recycle();
        }
    }

    fn floor() -> Scenery3d {
        slab([0.0, -0.5, 0.0], [200.0, 1.0, 200.0])
    }

    /// Vent rapporté au vent libre à la même hauteur.
    fn share(map: &FlowMap, x: f32, y: f32, z: f32) -> f32 {
        map.at(Vec3::new(x, y, z)).unwrap().length() / height_factor(y, 0.05)
    }

    #[test]
    fn a_floor_alone_needs_no_map() {
        assert!(Layout::new(&[floor()], &FlowLimits::default()).is_none());
        assert_eq!(flat_ground(&[floor()]), 0.0);
    }

    #[test]
    fn a_wall_shelters_what_is_behind() {
        let wall = slab([0.0, 1.5, 0.0], [0.3, 3.0, 20.0]);
        for angle in [0.0f32, 20.0, -35.0] {
            let map = flow(
                &[floor(), wall.clone()],
                Vec2::from_angle(angle.to_radians()),
            );
            for x in [-6.0, -3.0, -1.0, 1.0, 2.0, 4.0, 7.0, 9.0] {
                println!(
                    "{angle}° x={x} : {:.2} (2 m au-dessus : {:.2})",
                    share(&map, x, 1.0, 0.0),
                    share(&map, x, 5.0, 0.0)
                );
            }
            assert!(share(&map, 2.0, 1.0, 0.0) < 0.5 && share(&map, 5.0, 1.0, 0.0) < 0.5);
            // Au-dessus du mur, l'air accélère.
            assert!(share(&map, 0.0, 4.5, 0.0) > 1.05);
        }
    }

    #[test]
    fn the_wind_speeds_up_between_two_buildings() {
        let a = slab([0.0, 10.0, -13.0], [20.0, 20.0, 20.0]);
        let b = slab([0.0, 10.0, 13.0], [20.0, 20.0, 20.0]);
        let map = flow(&[floor(), a, b], Vec2::X);
        for x in [-15.0, -9.0, 0.0, 9.0, 15.0, 25.0] {
            println!(
                "x={x} : {:.2} ; derrière {:.2}",
                share(&map, x, 2.0, 0.0),
                share(&map, x, 2.0, 13.0)
            );
        }
        assert!(share(&map, -5.0, 2.0, 0.0) > 1.15);
        assert!(share(&map, 15.0, 2.0, 13.0) < 0.4);
    }

    #[test]
    fn a_closed_room_is_calm_and_a_draught_needs_two_openings() {
        // Pièce de 8 × 3 × 8 m ; porte de 2 m côté vent, fenêtre en face.
        let room = |door: bool, window: bool| {
            let mut parts = vec![
                floor(),
                slab([0.0, 3.1, 0.0], [8.4, 0.2, 8.4]),
                slab([0.0, 1.5, 4.1], [8.4, 3.0, 0.2]),
                slab([0.0, 1.5, -4.1], [8.4, 3.0, 0.2]),
            ];
            for (x, opened) in [(-4.1, door), (4.1, window)] {
                if opened {
                    parts.push(slab([x, 1.5, 2.5], [0.2, 3.0, 3.0]));
                    parts.push(slab([x, 1.5, -2.5], [0.2, 3.0, 3.0]));
                } else {
                    parts.push(slab([x, 1.5, 0.0], [0.2, 3.0, 8.0]));
                }
            }
            flow(&parts, Vec2::X)
        };
        let closed = share(&room(false, false), 0.0, 1.2, 0.0);
        let one = share(&room(true, false), 0.0, 1.2, 0.0);
        let both = share(&room(true, true), 0.0, 1.2, 0.0);
        println!("fermée {closed:.3}, une ouverture {one:.3}, deux {both:.3}");
        assert!(closed < 1e-3 && both > 0.3 && one < 0.5 * both);
    }

    #[test]
    fn a_hill_shelters_its_lee_and_speeds_up_its_crest() {
        let n = 65;
        let size = 260.0;
        let height = |i: usize| {
            let x = (i as f32 / (n - 1) as f32 - 0.5) * size;
            30.0 * (-(x / 30.0).powi(2)).exp()
        };
        // Lignes en Z, colonnes en X.
        let grid = rp::Array2::from_fn(n, n, |_, c| height(c).into());
        let hill = Scenery3d {
            shape: rp::SharedShape::heightfield(grid, v(Vec3::new(size, 1.0, size))),
            layer: CollisionLayer::Terrain,
            ..slab([0.0; 3], [1.0; 3])
        };
        let map = flow(&[hill], Vec2::X);
        let near = |x: f32| {
            let p = Vec3::new(x, 0.0, 0.0);
            let y = map.ground(p).unwrap();
            map.at(Vec3::new(x, y + 5.0, 0.0)).unwrap().length() / height_factor(5.0, 0.05)
        };
        for x in [-90.0, -45.0, -20.0, 0.0, 20.0, 45.0, 90.0] {
            println!("colline x={x} : {:.2}", near(x));
        }
        assert!(near(0.0) > 1.15, "{}", near(0.0));
        assert!(near(35.0) < 0.7 * near(-35.0).max(0.7), "{}", near(35.0));
    }

    #[test]
    fn no_air_appears_or_vanishes() {
        let block = slab([0.0, 3.0, 0.0], [6.0, 6.0, 6.0]);
        let map = flow(&[floor(), block], Vec2::X);
        // Débit à travers deux plans, en amont et au droit du bloc.
        let through = |x: f32| -> f32 {
            let mut sum = 0.0;
            for y in 0..40 {
                for z in -48..48 {
                    let p = Vec3::new(x, 0.125 + y as f32 * 0.25, 0.25 + z as f32 * 0.5);
                    sum += map.at(p).map_or(0.0, |v| v.x);
                }
            }
            sum
        };
        let (before, across) = (through(-15.0), through(0.0));
        println!("{before} {across}");
        assert!(
            (across / before - 1.0).abs() < 0.12,
            "{before} puis {across}"
        );
    }
}
