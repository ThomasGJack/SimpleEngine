//! Grille décalée : la vitesse est sur les faces, la pression au centre des cellules.
//!
//! Seuls existent les blocs de 4×4×4 cellules proches du liquide : un filet au-dessus d'une flaque
//! ne coûte pas l'air qui l'entoure, et un bloc tient dans le cache d'un cœur.

use std::collections::HashMap;

use glam::{IVec3, Vec3, Vec4};

use super::{HEAVY, Liquid, Nozzle, PER_CELL, Parcel, ROOM, Walls};

/// Cellules par côté d'un bloc, et par bloc.
const SIDE: i32 = 4;
pub(super) const BLOCK: usize = 64;
/// Côté de ce que les particules d'un bloc touchent : une cellule avant lui, deux après.
const WIDE: usize = 7;
/// Le bloc est présent à moins de tant de cellules d'une particule.
const MARGIN: i32 = 2;
/// Blocs entre deux coins du liquide, au plus : au-delà, des gouttes se sont perdues.
const MOST: i64 = 4_000_000;
/// Blocs, puis cellules, par lot de calcul : réveiller un autre cœur coûte une dizaine de
/// microsecondes, un lot plus court se finit plus vite sur place.
const BLOCKS: usize = 256;
pub(super) const CELLS: usize = 16_384;
/// Particules par lot quand elles sont seulement lues ou copiées.
const BUNCH: usize = 4096;
/// Une particule reste à cette distance d'une paroi, en cellules.
const SKIN: f32 = 0.1;
/// Part de noyau hors des parois sous laquelle une cellule est dans la paroi.
const LEAST_ROOM: f32 = 0.12;
/// Écart de remplissage accepté pour réunir des particules ; au double, elles se séparent.
const EVEN: f32 = 0.05;
/// Poids à partir duquel une particule se dépose sur toute sa largeur.
const BROAD: f32 = 4.0;
/// Bloc absent.
const VOID: u32 = 0;

pub(super) const AXES: [usize; 3] = [0, 1, 2];

/// Ce que les particules d'un bloc déposent autour d'elles : vitesse pondérée et poids sur chaque
/// axe, part de liquide et chaleur.
type Deposit = [[f32; 8]; WIDE * WIDE * WIDE];

/// Parois relevées dans un bloc, pour chaque cellule : distance à son premier coin, au centre de
/// ses trois premières faces, puis au sien.
#[derive(Debug, Clone)]
struct WallBlock {
    far: Box<[[f32; 5]; BLOCK]>,
    /// Vitesse de la paroi, si elle bouge.
    velocity: Option<Box<[Vec3; BLOCK]>>,
}

/// Cellules d'un bloc où changer la taille des particules, un bit par cellule.
#[derive(Debug, Clone, Copy, Default)]
struct Ease {
    /// Au cœur, l'air et les parois à plus de deux cellules : une grosse particule remplace les huit
    /// d'une cellule.
    fuse: u64,
    /// Au bord : une grosse en refait des petites.
    split: u64,
}

/// Les cellules de `own` dont les deux voisines sur l'axe `axis` sont aussi remplies.
fn kept(own: u64, under: u64, over: u64, axis: usize) -> u64 {
    const FIRST: [u64; 3] = [0x1111_1111_1111_1111, 0x000F_000F_000F_000F, 0xFFFF];
    let step = 1 << (2 * axis);
    let far = 3 * step;
    let last = FIRST[axis] << far;
    let down = (own << step) & !FIRST[axis] | (under >> far) & FIRST[axis];
    let up = (own >> step) & !last | (over << far) & last;
    own & down & up
}

#[derive(Debug, Clone)]
pub(super) struct Grid {
    pub cell: f32,
    /// Coin de chaque bloc, en cellules du monde. Le premier bloc est vide : il remplace les absents.
    corners: Vec<IVec3>,
    /// Particules de chaque bloc.
    ranges: Vec<(u32, u32)>,
    /// Blocs voisins, 27 par bloc, x le plus rapide.
    near: Vec<[u32; 27]>,
    /// Boîte des blocs, et numéro de chacun.
    low: IVec3,
    size: IVec3,
    table: Vec<u32>,
    known_walls: HashMap<IVec3, WallBlock>,
    /// Becs ouverts quand les parois ont été relevées.
    nozzles: Vec<Nozzle>,
    pub wall: Vec<[f32; 5]>,
    pub wall_velocity: Vec<Vec3>,
    pub velocity: [Vec<f32>; 3],
    /// Poids de chaque face ; négatif : prise dans une paroi.
    pub weight: [Vec<f32>; 3],
    /// Part de liquide au centre de chaque cellule.
    pub full: Vec<f32>,
    pub kelvin: Vec<f32>,
    /// Distance signée à la surface.
    pub depth: Vec<f32>,
    pub pressure: Vec<f32>,
    /// Pression trouvée avant la viscosité, gardée pour le pas suivant.
    pub balance: Vec<f32>,
    /// Pression trouvée après la viscosité, gardée elle aussi.
    pub second: Vec<f32>,
    /// Vitesse que la viscosité a ajoutée à chaque face au dernier pas, par seconde : un liquide
    /// épais coule presque pareil d'un pas à l'autre, le calcul repart donc tout près du but.
    pub drag: [Vec<f32>; 3],
    /// Viscosité de chaque cellule (Pa.s).
    pub thick: Vec<f32>,
    /// Faces où la viscosité vient d'être appliquée, par axe ; vide sans viscosité.
    pub held: [Vec<bool>; 3],
    /// Saut de pression à la surface (Pa).
    pub jump: Vec<f32>,
    pub liquid: Vec<u32>,
    /// Où changer la taille des particules, bloc par bloc.
    ease: Vec<Ease>,
    /// `false` : tout au plus fin, pour comparer.
    pub eases: bool,
    deposits: Vec<Deposit>,
    sums: Vec<[[f32; 8]; BLOCK]>,
    sorted: Vec<Parcel>,
}

fn middle(near: usize) -> IVec3 {
    IVec3::new(near as i32 % 3, near as i32 / 3 % 3, near as i32 / 9) - 1
}

fn place_in(c: IVec3) -> usize {
    (c.x + SIDE * (c.y + SIDE * c.z)) as usize
}

fn cell_of(l: usize) -> IVec3 {
    let l = l as i32;
    IVec3::new(l % SIDE, l / SIDE % SIDE, l / (SIDE * SIDE))
}

impl Grid {
    pub fn new(cell: f32) -> Self {
        Self {
            cell,
            corners: Vec::new(),
            ranges: Vec::new(),
            near: Vec::new(),
            low: IVec3::ZERO,
            size: IVec3::ZERO,
            table: Vec::new(),
            known_walls: HashMap::new(),
            nozzles: Vec::new(),
            wall: Vec::new(),
            wall_velocity: Vec::new(),
            velocity: Default::default(),
            weight: Default::default(),
            full: Vec::new(),
            kelvin: Vec::new(),
            depth: Vec::new(),
            pressure: Vec::new(),
            balance: Vec::new(),
            second: Vec::new(),
            drag: Default::default(),
            thick: Vec::new(),
            held: Default::default(),
            jump: Vec::new(),
            liquid: Vec::new(),
            ease: Vec::new(),
            eases: true,
            deposits: Vec::new(),
            sums: Vec::new(),
            sorted: Vec::new(),
        }
    }

    pub fn liquid_cells(&self) -> usize {
        self.liquid.len()
    }

    /// Oublie les parois relevées : le décor a changé.
    pub fn forget_walls(&mut self) {
        self.known_walls.clear();
    }

    /// Cellule suivante sur l'axe `a`.
    pub fn up(&self, a: usize, i: usize) -> usize {
        let step = 1 << (2 * a);
        if (i >> (2 * a)) & 3 < 3 {
            i + step
        } else {
            let there = self.near[i / BLOCK][13 + [1, 3, 9][a]] as usize;
            there * BLOCK + i % BLOCK - 3 * step
        }
    }

    /// Cellule précédente sur l'axe `a`.
    pub fn down(&self, a: usize, i: usize) -> usize {
        let step = 1 << (2 * a);
        if (i >> (2 * a)) & 3 > 0 {
            i - step
        } else {
            let there = self.near[i / BLOCK][13 - [1, 3, 9][a]] as usize;
            there * BLOCK + i % BLOCK + 3 * step
        }
    }

    /// Valeurs de `field` dans le bloc `n`, décalées d'une cellule vers le bas puis vers le haut de
    /// l'axe `a`.
    fn beside(&self, field: &[f32], n: usize, a: usize) -> [[f32; BLOCK]; 2] {
        let blocks = field.as_chunks::<BLOCK>().0;
        let step = [1, 3, 9][a];
        let near = &self.near[n];
        let (own, under, over) = (
            &blocks[n],
            &blocks[near[13 - step] as usize],
            &blocks[near[13 + step] as usize],
        );
        // Le long de l'axe, le bloc est fait de tranches de `s` cellules qui se suivent.
        let s = 1 << (2 * a);
        let mut out = [[0.0; BLOCK]; 2];
        for from in (0..BLOCK).step_by(4 * s) {
            out[0][from + s..from + 4 * s].copy_from_slice(&own[from..from + 3 * s]);
            out[0][from..from + s].copy_from_slice(&under[from + 3 * s..from + 4 * s]);
            out[1][from..from + 3 * s].copy_from_slice(&own[from + s..from + 4 * s]);
            out[1][from + 3 * s..from + 4 * s].copy_from_slice(&over[from..from + s]);
        }
        out
    }

    /// Lisse un champ sur les cellules voisines, axe après axe. Une cellule que `solid` marque
    /// d'un 1 ne compte pas : celle d'à côté garde sa valeur.
    pub fn blur(&self, field: &mut Vec<f32>, spare: &mut Vec<f32>, solid: Option<&[f32]>) {
        spare.resize(field.len(), 0.0);
        for a in AXES {
            let from = &*field;
            let blocks = spare.as_chunks_mut::<BLOCK>().0;
            se_core::par_for_each_mut(blocks, BLOCKS, |n, out| {
                let own = &from.as_chunks::<BLOCK>().0[n];
                let [mut under, mut over] = self.beside(from, n, a);
                if let Some(solid) = solid {
                    let hard = self.beside(solid, n, a);
                    for l in 0..BLOCK {
                        under[l] += (own[l] - under[l]) * hard[0][l];
                        over[l] += (own[l] - over[l]) * hard[1][l];
                    }
                }
                for l in 0..BLOCK {
                    out[l] = 0.5 * own[l] + 0.25 * (under[l] + over[l]);
                }
            });
            std::mem::swap(field, spare);
        }
    }

    /// 1 pour une cellule dont le centre est dans une paroi, 0 pour les autres.
    pub fn solid(&self) -> Vec<f32> {
        (self.wall.iter())
            .map(|w| if w[4] <= 0.0 { 1.0 } else { 0.0 })
            .collect()
    }

    /// Cellule du monde de la cellule `i`.
    pub fn cell_at(&self, i: usize) -> IVec3 {
        self.corners[i / BLOCK] + cell_of(i % BLOCK)
    }

    /// Coin du bloc `n`, en cellules du monde.
    pub fn corner(&self, n: usize) -> IVec3 {
        self.corners[n]
    }

    /// Particules du bloc `n`, à la suite dans la liste rangée.
    pub fn parcels_of(&self, n: usize) -> (usize, usize) {
        self.ranges
            .get(n)
            .map_or((0, 0), |(from, to)| (*from as usize, *to as usize))
    }

    /// Voisins du bloc `n`, lui compris, x le plus rapide.
    pub fn around(&self, n: usize) -> &[u32; 27] {
        &self.near[n]
    }

    /// Normale de la paroi où une goutte est posée, zéro en l'air.
    pub fn rests(&self, at: Vec3) -> Vec3 {
        let q = at / self.cell;
        match self.block_at(q.floor().as_ivec3()) {
            VOID => Vec3::ZERO,
            home => {
                let (far, normal) = self.patch(home as usize).wall_near(q);
                if far < 0.8 * self.cell {
                    normal
                } else {
                    Vec3::ZERO
                }
            }
        }
    }

    /// Distance à la paroi au centre de la cellule `i`.
    pub fn wall_at_center(&self, i: usize) -> f32 {
        self.wall[i][4]
    }

    /// Distance à la paroi au centre de la face `i` de l'axe `axis`.
    pub fn wall_at_face(&self, axis: usize, i: usize) -> f32 {
        self.wall[i][1 + axis]
    }

    /// Bloc de la cellule `c` du monde, ou le bloc vide.
    fn block_at(&self, c: IVec3) -> u32 {
        let b = c.div_euclid(IVec3::splat(SIDE)) - self.low;
        if b.cmplt(IVec3::ZERO).any() || b.cmpge(self.size).any() {
            return VOID;
        }
        self.table[(b.x + self.size.x * (b.y + self.size.y * b.z)) as usize]
    }

    /// Numéro de la cellule `c` du monde ; dans le bloc vide si elle n'existe pas.
    pub fn index_of(&self, c: IVec3) -> usize {
        self.block_at(c) as usize * BLOCK + place_in(c.rem_euclid(IVec3::splat(SIDE)))
    }

    /// Place les blocs autour du liquide, range les particules par bloc et relève les parois.
    pub fn fit(&mut self, parcels: &mut Vec<Parcel>, nozzles: &[Nozzle], walls: &Walls) {
        let cell = self.cell;
        let sound = |p: &Parcel| p.at.is_finite() && p.velocity.is_finite();
        let bunches: Vec<&[Parcel]> = parcels.chunks(BUNCH).collect();
        let lost = se_core::par_map(&bunches, 2, |_, bunch| !bunch.iter().all(sound));
        if lost.contains(&true) {
            parcels.retain(sound);
        }
        if parcels.is_empty() {
            return;
        }
        let bounds = |parcels: &[Parcel]| {
            let bunches: Vec<&[Parcel]> = parcels.chunks(BUNCH).collect();
            let boxes = se_core::par_map(&bunches, 2, |_, bunch| {
                let start = (Vec3::MAX, Vec3::MIN);
                (bunch.iter()).fold(start, |(low, high), p| (low.min(p.at), high.max(p.at)))
            });
            let (low, high) = (boxes.into_iter())
                .fold((Vec3::MAX, Vec3::MIN), |a, b| (a.0.min(b.0), a.1.max(b.1)));
            let side = IVec3::splat(SIDE);
            let low = ((low / cell).floor().as_ivec3() - MARGIN).div_euclid(side);
            let high = ((high / cell).floor().as_ivec3() + MARGIN + 1).div_euclid(side) + 1;
            (low, high - low)
        };
        let (mut low, mut size) = bounds(parcels);
        while size.as_i64vec3().element_product() > MOST {
            // Des éclaboussures parties très loin : le liquide est là où est son milieu.
            let mean = parcels.iter().map(|p| p.at).sum::<Vec3>() / parcels.len() as f32;
            let far = size.max_element() as f32 * SIDE as f32 * cell * 0.4;
            parcels.retain(|p| p.at.distance(mean) < far);
            (low, size) = bounds(parcels);
        }
        // Blocs touchés.
        let (old_low, old_size, old_table) = (self.low, self.size, std::mem::take(&mut self.table));
        (self.low, self.size) = (low, size);
        let name = |b: IVec3| (b.x + size.x * (b.y + size.y * b.z)) as usize;
        let mut wanted = vec![VOID; size.element_product() as usize];
        // Bloc de chaque particule, et ceux de ses 27 voisins dont elle est à deux cellules.
        let mut found: Vec<(u32, u32)> = vec![(0, 0); parcels.len()];
        se_core::par_fill(parcels, &mut found, 8192, |_, p| {
            let c = (p.at / cell).floor().as_ivec3();
            let b: IVec3 = c.div_euclid(IVec3::splat(SIDE));
            let l = c - b * SIDE;
            // Un bit par voisin touché, sur chaque axe.
            let touched =
                |l: i32| 2 | u32::from(l < MARGIN) | u32::from(l + MARGIN + 1 >= SIDE) << 2;
            let (x, y, z) = (touched(l.x), touched(l.y), touched(l.z));
            let mut bits = 0;
            for k in 0..9 {
                if y >> (k % 3) & 1 == 1 && z >> (k / 3) & 1 == 1 {
                    bits |= x << (3 * k);
                }
            }
            (name(b - low) as u32, bits)
        });
        for (home, bits) in &found {
            wanted[*home as usize] |= bits;
        }
        let mut touched = Vec::new();
        for (n, bits) in wanted.iter().enumerate() {
            if *bits != 0 {
                let n = n as i32;
                let b = IVec3::new(n % size.x, n / size.x % size.y, n / (size.x * size.y));
                touched.extend(
                    (0..27)
                        .filter(|k| bits >> k & 1 == 1)
                        .map(|k| name(b + middle(k))),
                );
            }
        }
        for n in touched {
            wanted[n] = 1;
        }
        self.corners.clear();
        self.corners.push(IVec3::ZERO);
        for (n, want) in wanted.iter_mut().enumerate() {
            if *want != VOID {
                *want = self.corners.len() as u32;
                let n = n as i32;
                let b = IVec3::new(n % size.x, n / size.x % size.y, n / (size.x * size.y));
                self.corners.push((b + low) * SIDE);
            }
        }
        self.table = wanted;
        let blocks = self.corners.len();
        let mut near = std::mem::take(&mut self.near);
        near.resize(blocks, [VOID; 27]);
        near[0] = [VOID; 27];
        let grid = &*self;
        se_core::par_for_each_mut(&mut near, 512, |n, near| {
            if n > 0 {
                *near = std::array::from_fn(|k| grid.block_at(grid.corners[n] + middle(k) * SIDE));
            }
        });
        self.near = near;
        // Particules rangées par bloc.
        let mut starts = vec![0_u32; blocks + 1];
        for (home, _) in &mut found {
            *home = self.table[*home as usize];
            starts[*home as usize + 1] += 1;
        }
        for i in 1..starts.len() {
            starts[i] += starts[i - 1];
        }
        self.ranges.clear();
        self.ranges.extend(starts.windows(2).map(|w| (w[0], w[1])));
        // Leur ordre d'abord, puis leur copie, bien plus lourde.
        let mut order = vec![0_u32; parcels.len()];
        for (n, (home, _)) in (0_u32..).zip(&found) {
            let slot = &mut starts[*home as usize];
            order[*slot as usize] = n;
            *slot += 1;
        }
        self.sorted.resize(parcels.len(), Parcel::default());
        let loose = &*parcels;
        se_core::par_fill(&order, &mut self.sorted, BUNCH, |_, n| loose[*n as usize]);
        std::mem::swap(parcels, &mut self.sorted);
        // Ce qui sert de départ au pas suivant suit les blocs.
        let count = blocks * BLOCK;
        let from: Vec<u32> = (0..blocks)
            .map(|n| {
                let b = self.corners[n].div_euclid(IVec3::splat(SIDE)) - old_low;
                if n == 0 || b.cmplt(IVec3::ZERO).any() || b.cmpge(old_size).any() {
                    return VOID;
                }
                old_table[(b.x + old_size.x * (b.y + old_size.y * b.z)) as usize]
            })
            .collect();
        let [x, y, z] = &mut self.drag;
        for kept in [&mut self.pressure, &mut self.second, x, y, z] {
            if kept.is_empty() {
                continue;
            }
            let mut moved = vec![0.0; count];
            let old = kept.as_chunks::<BLOCK>().0;
            se_core::par_for_each_mut(moved.as_chunks_mut::<BLOCK>().0, BLOCKS, |n, to| {
                if from[n] != VOID
                    && let Some(old) = old.get(from[n] as usize)
                {
                    *to = *old;
                }
            });
            *kept = moved;
        }
        self.pressure.resize(count, 0.0);
        for a in AXES {
            self.velocity[a].resize(count, 0.0);
            self.weight[a].resize(count, 0.0);
        }
        self.full.resize(count, 0.0);
        self.kelvin.resize(count, 0.0);
        self.depth.resize(count, 0.0);
        self.jump.resize(count, 0.0);
        self.look(nozzles, walls);
    }

    /// Relève les parois des blocs jamais vus.
    fn look(&mut self, nozzles: &[Nozzle], walls: &Walls) {
        // Le débit ne change pas la forme d'un bec.
        let shapes = nozzles.iter().map(|n| Nozzle { rate: None, ..*n });
        let shapes: Vec<Nozzle> = shapes.collect();
        // Le bord d'une chute change à chaque tick : seuls les blocs qu'il touche sont relevés.
        let (old, cell) = (std::mem::replace(&mut self.nozzles, shapes), self.cell);
        let changed: Vec<&Nozzle> = (old.iter().filter(|n| !self.nozzles.contains(n)))
            .chain(self.nozzles.iter().filter(|n| !old.contains(n)))
            .collect();
        if !changed.is_empty() {
            self.known_walls.retain(|corner, _| {
                let middle = (corner.as_vec3() + SIDE as f32 / 2.0) * cell;
                changed.iter().all(|n| !n.reaches(middle, cell))
            });
        }
        let blocks = self.corners.len();
        if self.known_walls.len() > 4 * blocks + 4096 {
            self.known_walls.clear();
        }
        let new: Vec<IVec3> = self.corners[1..]
            .iter()
            .filter(|c| !self.known_walls.contains_key(c))
            .copied()
            .collect();
        let cell = self.cell;
        let found = se_core::par_map(&new, 1, |_, corner| {
            let mut far = Box::new([[0.0; 5]; BLOCK]);
            let mut speeds = Box::new([Vec3::ZERO; BLOCK]);
            for (l, out) in far.iter_mut().enumerate() {
                let c = (*corner + cell_of(l)).as_vec3();
                let at = |x: f32, y: f32, z: f32| walls((c + Vec3::new(x, y, z)) * cell);
                let center = at(0.5, 0.5, 0.5);
                *out = [
                    at(0.0, 0.0, 0.0).0,
                    at(0.0, 0.5, 0.5).0,
                    at(0.5, 0.0, 0.5).0,
                    at(0.5, 0.5, 0.0).0,
                    center.0,
                ];
                speeds[l] = center.1;
            }
            let moves = speeds.iter().any(|v| *v != Vec3::ZERO);
            WallBlock {
                far,
                velocity: moves.then_some(speeds),
            }
        });
        self.known_walls.extend(new.into_iter().zip(found));
        self.wall.resize(blocks * BLOCK, [1.0; 5]);
        let (corners, known) = (&self.corners, &self.known_walls);
        let known = |n: usize| (n > 0).then(|| known.get(&corners[n])).flatten();
        let walls = self.wall.as_chunks_mut::<BLOCK>().0;
        se_core::par_for_each_mut(walls, BLOCKS, |n, out| {
            *out = known(n).map_or([[1.0; 5]; BLOCK], |w| *w.far);
        });
        self.wall_velocity.resize(blocks * BLOCK, Vec3::ZERO);
        let speeds = self.wall_velocity.as_chunks_mut::<BLOCK>().0;
        se_core::par_for_each_mut(speeds, BLOCKS, |n, out| {
            let moves = known(n).and_then(|w| w.velocity.as_deref());
            *out = moves.map_or([Vec3::ZERO; BLOCK], |v| *v);
        });
    }

    /// Dépose le mouvement des particules sur les faces.
    pub fn gather(&mut self, parcels: &[Parcel], liquid: &Liquid) {
        let cell = self.cell;
        let blocks = self.corners.len();
        self.deposits.resize(blocks, [[0.0; 8]; WIDE * WIDE * WIDE]);
        let (ranges, corners) = (&self.ranges, &self.corners);
        se_core::par_for_each_mut(&mut self.deposits, 8, |n, out| {
            let (from, to) = ranges[n];
            if from < to {
                deposit(&parcels[from as usize..to as usize], corners[n], cell, out);
            }
        });
        self.sums.resize(blocks, [[0.0; 8]; BLOCK]);
        let (deposits, near) = (&self.deposits, &self.near);
        se_core::par_for_each_mut(&mut self.sums, 32, |n, out| {
            *out = [[0.0; 8]; BLOCK];
            if n == 0 {
                return;
            }
            for (k, other) in near[n].iter().enumerate() {
                let (from, to) = ranges[*other as usize];
                if from == to {
                    continue;
                }
                let d = middle(k);
                // Cellules communes : tout le bloc, ou la couche qui touche le voisin.
                let span = |d: i32| match d {
                    -1 => 0..2,
                    0 => 0..SIDE,
                    _ => SIDE - 1..SIDE,
                };
                let given = &deposits[*other as usize];
                for z in span(d.z) {
                    for y in span(d.y) {
                        for x in span(d.x) {
                            let there = IVec3::new(x, y, z) - d * SIDE + 1;
                            let w = WIDE as i32;
                            let add = &given[(there.x + w * (there.y + w * there.z)) as usize];
                            let out = &mut out[place_in(IVec3::new(x, y, z))];
                            for (o, a) in out.iter_mut().zip(add) {
                                *o += a;
                            }
                        }
                    }
                }
            }
        });
        let sums = self.sums.as_flattened();
        let walls = (&self.wall, &self.wall_velocity);
        for a in AXES {
            se_core::par_fill(sums, &mut self.weight[a], CELLS, |i, s| {
                if walls.0[i][1 + a] <= 0.0 {
                    -1.0
                } else {
                    s[3 + a]
                }
            });
            se_core::par_fill(sums, &mut self.velocity[a], CELLS, |i, s| {
                if walls.0[i][1 + a] <= 0.0 {
                    walls.1[i][a]
                } else if s[3 + a] > 1e-6 {
                    s[a] / s[3 + a]
                } else {
                    0.0
                }
            });
        }
        let kelvin = liquid.kelvin;
        se_core::par_fill(sums, &mut self.kelvin, CELLS, |_, s| {
            if s[6] > 1e-6 { s[7] / s[6] } else { kelvin }
        });
        se_core::par_fill(sums, &mut self.full, CELLS, |i, s| {
            if s[6] <= 0.0 {
                return 0.0;
            }
            // Contre une paroi, une partie du noyau n'a pas de place pour des particules.
            let room = share(walls.0[i][4] / cell);
            if room < LEAST_ROOM {
                0.0
            } else {
                s[6] / PER_CELL / room
            }
        });
        self.measure();
    }

    /// Distance à la surface, paroi comprise.
    fn measure(&mut self) {
        let mut depth = std::mem::take(&mut self.depth);
        let grid = &*self;
        let own = |i: usize| far_from_share(grid.full[i]) * grid.cell;
        // Dans la paroi, la surface continue tout droit.
        let behind = |i: usize| {
            let (mut sum, mut heat, mut count) = (0.0, 0.0, 0.0);
            for a in AXES {
                for j in [grid.down(a, i), grid.up(a, i)] {
                    if grid.full[j] > 0.0 {
                        sum += own(j);
                        heat += grid.kelvin[j];
                        count += 1.0;
                    }
                }
            }
            (count > 0.0).then(|| (sum / count, heat / count))
        };
        let hidden = |i: usize| share(grid.wall[i][4] / grid.cell) < LEAST_ROOM;
        se_core::par_for_each_mut(&mut depth, CELLS, |i, out| {
            *out = if i >= BLOCK && hidden(i) {
                behind(i).map_or(grid.cell, |b| b.0)
            } else {
                own(i)
            };
        });
        let warm: Vec<(usize, f32)> = if grid.varied_heat() {
            (BLOCK..depth.len())
                .filter(|i| hidden(*i))
                .filter_map(|i| Some((i, behind(i)?.1)))
                .collect()
        } else {
            Vec::new()
        };
        self.depth = depth;
        for (i, kelvin) in warm {
            self.kelvin[i] = kelvin;
        }
        self.liquid.clear();
        let (full, depth) = (&self.full, &self.depth);
        self.liquid.extend(
            (0_u32..)
                .zip(full.iter().zip(depth))
                .filter(|(_, (c, d))| **c > 0.0 && **d < 0.0)
                .map(|(i, _)| i),
        );
    }

    /// Repère le cœur du liquide et ses bords.
    fn sound(&mut self) {
        let full: Vec<u64> = (self.depth.as_chunks::<BLOCK>().0.iter())
            .zip(self.wall.as_chunks::<BLOCK>().0)
            .map(|(depth, wall)| {
                let cells = depth.iter().zip(wall).enumerate();
                cells.fold(0, |bits, (l, (d, far))| {
                    bits | u64::from(*d < 0.0 && far[4] >= 0.5 * self.cell) << l
                })
            })
            .collect();
        let shrink = |mut from: Vec<u64>| {
            for a in AXES {
                let next = (from.iter().zip(&self.near))
                    .map(|(own, near)| {
                        let step = 3_usize.pow(a as u32);
                        let beside = |k: usize| from[near[k] as usize];
                        kept(*own, beside(13 - step), beside(13 + step), a)
                    })
                    .collect();
                from = next;
            }
            from
        };
        let inner = shrink(full);
        let core = shrink(inner.clone());
        // Étirées par le mouvement, de grosses particules laisseraient des vides entre elles : là où le
        // liquide n'est plus régulier, il redevient fin.
        let even = |far: f32| {
            self.full.as_chunks::<BLOCK>().0.iter().map(move |full| {
                (full.iter().enumerate()).fold(0, |bits, (l, c)| {
                    bits | u64::from((c - 1.0).abs() < far) << l
                })
            })
        };
        self.ease.clear();
        self.ease.extend(
            (core.iter().zip(&inner))
                .zip(even(EVEN).zip(even(2.0 * EVEN)))
                .map(|((core, inner), (even, fair)): (_, (u64, u64))| Ease {
                    fuse: core & even,
                    split: !(inner & fair),
                }),
        );
    }

    /// Change la taille des particules selon leur profondeur : au cœur, huit d'une même cellule n'en
    /// font qu'une ; près du bord, une grosse en refait des petites. Les particules sont encore
    /// rangées par bloc. Volume, élan, chaleur et centre ne changent pas.
    pub fn ease(&mut self, parcels: &mut Vec<Parcel>) {
        if !self.eases {
            return;
        }
        self.sound();
        let blocks: Vec<usize> = (1..self.corners.len()).collect();
        let grid = &*self;
        let parts: Vec<Option<Vec<Parcel>>> = se_core::par_map(&blocks, 64, |_, n| {
            let (from, to) = grid.parcels_of(*n);
            grid.eased(&parcels[from..to], grid.corners[*n], grid.ease[*n])
        });
        if parts.iter().all(Option::is_none) {
            return;
        }
        let before = std::mem::replace(parcels, Vec::with_capacity(parcels.len()));
        for (part, range) in parts.iter().zip(&mut self.ranges[1..]) {
            let from = parcels.len() as u32;
            match part {
                Some(part) => parcels.extend(part),
                None => parcels.extend(&before[range.0 as usize..range.1 as usize]),
            }
            *range = (from, parcels.len() as u32);
        }
    }

    /// Les particules du bloc de coin `corner` à leur nouvelle taille, ou rien si aucune ne change.
    fn eased(&self, own: &[Parcel], corner: IVec3, ease: Ease) -> Option<Vec<Parcel>> {
        let home = |p: &Parcel| {
            let c = (p.at / self.cell).floor().as_ivec3() - corner;
            place_in(c.clamp(IVec3::ZERO, IVec3::splat(SIDE - 1)))
        };
        let mut small = [0_u8; BLOCK];
        let (mut fuses, mut splits) = (false, false);
        for p in own {
            let l = home(p);
            if p.weight > 1.0 {
                splits |= ease.split >> l & 1 == 1;
            } else if ease.fuse >> l & 1 == 1 {
                small[l] += 1;
                fuses |= f32::from(small[l]) >= HEAVY;
            }
        }
        if !fuses && !splits {
            return None;
        }
        // Un multiple de huit dans chaque cellule : les autres restent petites.
        let mut left = small.map(|n| n / HEAVY as u8 * HEAVY as u8);
        let mut waiting = [None::<Parcel>; BLOCK];
        let mut out = Vec::with_capacity(own.len() + 64);
        for (k, p) in (0_u32..).zip(own) {
            let l = home(p);
            if p.weight > 1.0 && ease.split >> l & 1 == 1 {
                p.split(self.cell, k, &mut out);
            } else if p.weight == 1.0 && left[l] > 0 {
                left[l] -= 1;
                let sum = waiting[l].map_or(*p, |sum| sum.joined(p));
                waiting[l] = if sum.weight >= HEAVY {
                    out.push(sum);
                    None
                } else {
                    Some(sum)
                };
            } else {
                out.push(*p);
            }
        }
        Some(out)
    }

    /// `true` si la température n'est pas partout la même.
    fn varied_heat(&self) -> bool {
        let first = self.kelvin[0];
        self.kelvin.iter().any(|k| (k - first).abs() > 0.01)
    }

    /// Ajoute `change` à la vitesse de toutes les faces libres.
    pub fn push(&mut self, change: Vec3) {
        for a in AXES {
            if change[a] != 0.0 {
                let weight = &self.weight[a];
                se_core::par_for_each_mut(&mut self.velocity[a], CELLS, |i, v| {
                    if weight[i] > 0.0 {
                        *v += change[a];
                    }
                });
            }
        }
    }

    /// Tension de surface : la courbure donne le saut de pression à la surface.
    pub fn pull_surface(&mut self, liquid: &Liquid) {
        if liquid.tension <= 0.0 {
            self.jump.fill(0.0);
            return;
        }
        let mut jump = std::mem::take(&mut self.jump);
        let grid = &*self;
        let contact = liquid.contact.cos();
        // Lissage : le bruit des particules ne compte pas comme une ride.
        let mut soft = vec![0.0; grid.full.len()];
        se_core::par_fill(&grid.full, &mut soft, CELLS, |i, c| {
            if i >= BLOCK && grid.wall[i][4] <= 0.0 {
                // Une paroi mouillée attire le liquide, une autre le repousse.
                0.5 + 0.5 * contact
            } else {
                c.min(1.0)
            }
        });
        let mut next = vec![0.0; soft.len()];
        for _ in 0..2 {
            grid.blur(&mut soft, &mut next, None);
        }
        let reach = 0.999 * grid.cell;
        se_core::par_for_each_mut(&mut jump, CELLS, |i, out| {
            *out = 0.0;
            if i < BLOCK || grid.depth[i].abs() > reach || soft[i] < 1e-4 {
                return;
            }
            let c = soft[i];
            let ups = AXES.map(|a| grid.up(a, i));
            let downs = AXES.map(|a| grid.down(a, i));
            let g = Vec3::from_array(AXES.map(|a| (soft[ups[a]] - soft[downs[a]]) / 2.0));
            let size = g.length();
            if size < 0.02 {
                return;
            }
            let second = AXES.map(|a| soft[ups[a]] - 2.0 * c + soft[downs[a]]);
            let mut along = 0.0;
            for a in AXES {
                let b = (a + 1) % 3;
                let cross = (soft[grid.up(b, ups[a])]
                    - soft[grid.down(b, ups[a])]
                    - soft[grid.up(b, downs[a])]
                    + soft[grid.down(b, downs[a])])
                    / 4.0;
                along += g[a] * g[a] * second[a] + 2.0 * g[a] * g[b] * cross;
            }
            let sum: f32 = second.iter().sum();
            let bend = -(sum * size * size - along) / size.powi(3) / grid.cell;
            // La grille ne voit pas de courbure plus serrée qu'elle.
            *out = liquid.tension * bend.clamp(-1.0 / grid.cell, 1.0 / grid.cell);
        });
        self.jump = jump;
    }

    /// Rend leur mouvement aux particules et les fait avancer.
    pub fn carry(&self, parcels: &mut [Parcel], liquid: &Liquid, (gravity, dt): (Vec3, f32)) {
        let mut groups: Vec<(usize, &mut [Parcel])> = Vec::with_capacity(self.corners.len());
        let mut left = parcels;
        for (n, (from, to)) in self.ranges.iter().enumerate() {
            let (own, rest) = left.split_at_mut((to - from) as usize);
            left = rest;
            if !own.is_empty() {
                groups.push((n, own));
            }
        }
        se_core::par_for_each_mut(&mut groups, 6, |_, (n, own)| {
            let patch = self.patch(*n);
            // Les particules d'un bloc arrivent à peu près au même endroit.
            let mut ahead = (VOID, Patch::blank());
            for p in own.iter_mut() {
                self.move_one(&patch, &mut ahead, p, liquid, (gravity, dt));
            }
        });
    }

    /// Copie du bloc qui contient `q` (en cellules), gardée pour la particule suivante.
    fn there<'a>(&self, q: Vec3, kept: &'a mut (u32, Patch)) -> Option<&'a Patch> {
        let home = self.block_at(q.floor().as_ivec3());
        if home == VOID {
            return None;
        }
        if kept.0 != home {
            self.fill_patch(home as usize, &mut kept.1);
            kept.0 = home;
        }
        Some(&kept.1)
    }

    fn move_one(
        &self,
        patch: &Patch,
        ahead: &mut (u32, Patch),
        p: &mut Parcel,
        liquid: &Liquid,
        (gravity, dt): (Vec3, f32),
    ) {
        let cell = self.cell;
        let fall = p.velocity + gravity * dt;
        let (velocity, spin) = patch.sample(p.at / cell, fall);
        // Point milieu : par la pente s'il est tout près, sinon relu sur la grille.
        let half = velocity * dt * 0.5;
        let mut pace = velocity + Vec3::from_array(spin.map(|s| s.dot(half)));
        if half.abs().max_element() > 0.5 * cell {
            let q = (p.at + half) / cell;
            pace = if patch.holds(q) {
                patch.sample(q, pace).0
            } else {
                self.there(q, ahead)
                    .map_or(pace, |far| far.sample(q, pace).0)
            };
        }
        p.velocity = velocity;
        p.spin = spin;
        let wet = |q: Vec3| self.depth[self.index_of(q.floor().as_ivec3())] < 0.0;
        if pace.distance_squared(velocity) > 0.25 * velocity.length_squared() && !wet(p.at / cell) {
            // Une goutte qui tombe sur le liquide avance pas à pas jusqu'à lui, dont elle prend la
            // vitesse, ou jusqu'à la paroi. Au point milieu, elle lirait celle du liquide au
            // repos : elle resterait posée dessus en accélérant à chaque pas, sans jamais bouger.
            let count = (velocity.length() * dt / (0.5 * cell)).ceil().max(1.0);
            for _ in 0..count as u32 {
                p.at += velocity * (dt / count);
                let q = p.at / cell;
                let (met, near) = if patch.holds(q) {
                    (patch.sample(q, fall).0, patch.wall_near(q).0)
                } else if let Some(far) = self.there(q, ahead) {
                    (far.sample(q, fall).0, far.wall_near(q).0)
                } else {
                    continue;
                };
                if near < SKIN * cell || wet(q) {
                    p.velocity = met;
                    break;
                }
            }
        } else {
            p.at += pace * dt;
        }
        let q = p.at / cell;
        let wall = if patch.holds(q) {
            (!patch.clear).then(|| patch.wall_near(q))
        } else {
            self.there(q, ahead).map(|far| far.wall_near(q))
        };
        if let Some((far, normal)) = wall
            && far < SKIN * cell
        {
            p.at += normal * (SKIN * cell - far);
            let into = p.velocity.dot(normal);
            if into < 0.0 {
                p.velocity -= normal * into;
            }
        }
        if let Some(cooling) = liquid.cooling
            && self.depth[self.index_of((p.at / cell).floor().as_ivec3())] > -0.75 * cell
        {
            p.bared += dt;
            let loss = cooling.flux(p.kelvin, ROOM) / (liquid.density * cooling.heat * cell);
            p.kelvin = (p.kelvin - loss * dt).max(ROOM);
        }
    }

    /// Copie d'un bloc et de ses bords : tout ce qu'une particule du bloc lit autour d'elle.
    fn patch(&self, n: usize) -> Patch {
        let mut out = Patch::blank();
        self.fill_patch(n, &mut out);
        out
    }

    fn fill_patch(&self, n: usize, out: &mut Patch) {
        out.per_cell = self.cell.recip();
        out.start = (self.corners[n] - 1).as_vec3();
        let near = &self.near[n];
        // De −1 à 5 : une cellule avant le bloc, deux après.
        let split = |x: usize| match x {
            0 => (0, 3),
            1..=4 => (1, x - 1),
            _ => (2, x - 5),
        };
        for z in 0..PATCH {
            let (bz, lz) = split(z);
            for y in 0..PATCH {
                let (by, ly) = split(y);
                let to = PATCH * (y + PATCH * z);
                // Les trois morceaux d'une rangée, d'un coup chacun.
                for (bx, lx, at, count) in [(0, 3, 0, 1), (1, 0, 1, 4), (2, 0, 5, 2)] {
                    let from =
                        near[bx + 3 * (by + 3 * bz)] as usize * BLOCK + lx + 4 * (ly + 4 * lz);
                    let to = to + at;
                    for a in AXES {
                        let velocity = &self.velocity[a][from..][..count];
                        let weight = &self.weight[a][from..][..count];
                        let speed = &mut out.speed[a][to..][..count];
                        let used = &mut out.used[a][to..][..count];
                        for k in 0..count {
                            used[k] = if weight[k] == 0.0 { 0.0 } else { 1.0 };
                            speed[k] = velocity[k] * used[k];
                        }
                    }
                    let walls = &self.wall[from..][..count];
                    for (wall, w) in out.wall[to..][..count].iter_mut().zip(walls) {
                        *wall = w[0];
                    }
                }
            }
        }
        out.clear = out.wall.iter().all(|far| *far > self.cell);
    }
}

/// Côté d'un bloc avec ses bords.
const PATCH: usize = 7;

struct Patch {
    /// Cellules par mètre.
    per_cell: f32,
    /// Premier coin, en cellules du monde.
    start: Vec3,
    /// Vitesse de chaque face, par axe, et 1 si elle est connue.
    speed: [[f32; PATCH * PATCH * PATCH]; 3],
    used: [[f32; PATCH * PATCH * PATCH]; 3],
    wall: [f32; PATCH * PATCH * PATCH],
    /// Aucune paroi à moins d'une cellule.
    clear: bool,
}

impl Patch {
    fn blank() -> Self {
        Self {
            per_cell: 1.0,
            start: Vec3::ZERO,
            speed: [[0.0; PATCH * PATCH * PATCH]; 3],
            used: [[0.0; PATCH * PATCH * PATCH]; 3],
            wall: [1.0; PATCH * PATCH * PATCH],
            clear: false,
        }
    }

    /// `true` si tout ce qui entoure `q` (en cellules) est dans la copie.
    fn holds(&self, q: Vec3) -> bool {
        let q = q - self.start;
        q.cmpge(Vec3::splat(0.5)).all() && q.cmplt(Vec3::splat(PATCH as f32 - 1.0)).all()
    }

    /// Vitesse en `q`, et sa variation autour (1/s) ; `free` là où la grille n'a rien.
    fn sample(&self, q: Vec3, free: Vec3) -> (Vec3, [Vec3; 3]) {
        let q = q - self.start;
        let mut out = (free, [Vec3::ZERO; 3]);
        for a in AXES {
            let mut r = q - 0.5;
            r[a] += 0.5;
            let (base, first) = corner_of::<PATCH>(r);
            let t = r - base;
            // Les quatre arêtes le long de x : poids, et pentes en y et z.
            let low = 1.0 - t;
            let weight = Vec4::new(low.y * low.z, t.y * low.z, low.y * t.z, t.y * t.z);
            let tilt_y = Vec4::new(-low.z, low.z, -t.z, t.z);
            let tilt_z = Vec4::new(-low.y, -t.y, low.y, t.y);
            let edges = |field: &[f32; PATCH * PATCH * PATCH]| {
                let rows = &field[first..first + PATCH * (PATCH + 1) + 2];
                let next = PATCH * PATCH;
                (
                    Vec4::new(rows[0], rows[PATCH], rows[next], rows[next + PATCH]),
                    Vec4::new(
                        rows[1],
                        rows[PATCH + 1],
                        rows[next + 1],
                        rows[next + PATCH + 1],
                    ),
                )
            };
            let read = |field| {
                let (from, to) = edges(field);
                let gap = to - from;
                let middle = from + gap * t.x;
                let slope = Vec3::new(weight.dot(gap), tilt_y.dot(middle), tilt_z.dot(middle));
                (weight.dot(middle), slope)
            };
            let (sum, slope) = read(&self.speed[a]);
            let (total, bias) = read(&self.used[a]);
            if total >= 0.05 {
                let v = sum / total;
                out.0[a] = v;
                out.1[a] = (slope - bias * v) / total * self.per_cell;
            }
        }
        out
    }

    /// Distance à la paroi en `q` (en cellules), et direction pour s'en éloigner.
    fn wall_near(&self, q: Vec3) -> (f32, Vec3) {
        let q = q - self.start;
        let (base, first) = corner_of::<PATCH>(q);
        let t = q - base;
        let (mut far, mut slope) = (0.0, Vec3::ZERO);
        for z in 0..2 {
            let (wz, sz) = if z == 1 {
                (t.z, 1.0)
            } else {
                (1.0 - t.z, -1.0)
            };
            for y in 0..2 {
                let (wy, sy) = if y == 1 {
                    (t.y, 1.0)
                } else {
                    (1.0 - t.y, -1.0)
                };
                let row = first + PATCH * (y + PATCH * z);
                let (v0, v1) = (self.wall[row], self.wall[row + 1]);
                let v = v0 * (1.0 - t.x) + v1 * t.x;
                far += wy * wz * v;
                slope += Vec3::new(wy * wz * (v1 - v0), sy * wz * v, wy * sz * v);
            }
        }
        (far, slope.normalize_or(Vec3::Y))
    }
}

/// Premier coin de la case de `r` dans un bloc de `N` cellules de côté, et son rang. Un arrondi peut
/// faire sortir une particule de son bloc d'un rien.
fn corner_of<const N: usize>(r: Vec3) -> (Vec3, usize) {
    // Tronquer suffit : tout est positif, et `floor` serait un appel de fonction par nombre.
    let most = N as i32 - 2;
    let whole = |x: f32| (x as i32).clamp(0, most);
    let (x, y, z) = (whole(r.x), whole(r.y), whole(r.z));
    let first = x as usize + N * (y as usize + N * z as usize);
    (Vec3::new(x as f32, y as f32, z as f32), first)
}

/// Dépose le mouvement des particules d'un bloc autour d'elles.
fn deposit(parcels: &[Parcel], corner: IVec3, cell: f32, sums: &mut Deposit) {
    *sums = [[0.0; 8]; WIDE * WIDE * WIDE];
    let start = (corner - 1).as_vec3();
    for p in parcels {
        let q = p.at / cell - start;
        if p.weight >= BROAD {
            deposit_wide(p, q, cell, sums);
            continue;
        }
        // Trois grilles de faces, puis celle des centres.
        for a in 0..4 {
            let mut r = q - 0.5;
            if a < 3 {
                r[a] += 0.5;
            }
            let (base, first) = corner_of::<WIDE>(r);
            let t = r - base;
            // Vitesse au premier coin, puis ce qu'ajoute chaque pas.
            let (value, slope) = if a < 3 {
                let spin = p.spin[a] * cell;
                (p.velocity[a] - spin.dot(t), spin)
            } else {
                (p.kelvin, Vec3::ZERO)
            };
            let (own, count) = if a < 3 { (a, 3 + a) } else { (7, 6) };
            for z in 0..2 {
                let wz = p.weight * if z == 1 { t.z } else { 1.0 - t.z };
                for y in 0..2 {
                    let wy = wz * if y == 1 { t.y } else { 1.0 - t.y };
                    let v = value + slope.y * y as f32 + slope.z * z as f32;
                    let row = first + WIDE * (y + WIDE * z);
                    let (w0, w1) = (wy * (1.0 - t.x), wy * t.x);
                    sums[row][own] += w0 * v;
                    sums[row][count] += w0;
                    sums[row + 1][own] += w1 * (v + slope.x);
                    sums[row + 1][count] += w1;
                }
            }
        }
    }
}

/// Une grosse particule occupe une cellule entière : elle dépose autour d'elle ce que déposeraient les
/// petites qu'elle remplace, réparties dans ce cube.
fn deposit_wide(p: &Parcel, q: Vec3, cell: f32, sums: &mut Deposit) {
    for a in 0..4 {
        let mut r = q - 0.5;
        if a < 3 {
            r[a] += 0.5;
        }
        let most = WIDE as i32 - 2;
        let middle = [r.x, r.y, r.z].map(|x| ((x + 0.5) as i32).clamp(1, most));
        let d = r - Vec3::from_array(middle.map(|m| m as f32));
        let share = |d: f32| {
            [
                0.5 * (0.5 - d) * (0.5 - d),
                0.75 - d * d,
                0.5 * (0.5 + d) * (0.5 + d),
            ]
        };
        let (wx, wy, wz) = (share(d.x), share(d.y), share(d.z));
        let (value, slope) = if a < 3 {
            (p.velocity[a], p.spin[a] * cell)
        } else {
            (p.kelvin, Vec3::ZERO)
        };
        let (own, count) = if a < 3 { (a, 3 + a) } else { (7, 6) };
        let first = middle.map(|m| m as usize - 1);
        for (z, wz) in wz.iter().enumerate() {
            for (y, wy) in wy.iter().enumerate() {
                let row = first[0] + WIDE * (first[1] + y + WIDE * (first[2] + z));
                let v = value + slope.y * (y as f32 - 1.0 - d.y) + slope.z * (z as f32 - 1.0 - d.z);
                for (x, wx) in wx.iter().enumerate() {
                    let w = p.weight * wx * wy * wz;
                    let node = &mut sums[row + x];
                    node[own] += w * (v + slope.x * (x as f32 - 1.0 - d.x));
                    node[count] += w;
                }
            }
        }
    }
}

/// Part d'un noyau linéaire du bon côté d'un plan situé à `d` cellules.
fn share(d: f32) -> f32 {
    let d = d.clamp(-1.0, 1.0);
    if d < 0.0 {
        (1.0 + d) * (1.0 + d) / 2.0
    } else {
        1.0 - (1.0 - d) * (1.0 - d) / 2.0
    }
}

/// Distance à la surface, en cellules, qui donne cette part de liquide.
fn far_from_share(c: f32) -> f32 {
    if c < 0.5 {
        1.0 - (2.0 * c.max(0.0)).sqrt()
    } else {
        (2.0 * (1.0 - c).max(0.0)).sqrt() - 1.0
    }
}
