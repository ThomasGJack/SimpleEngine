//! Grille de hauteur d'eau : un sol, une épaisseur de liquide par case, une vitesse par arête.
//!
//! Les hauteurs sont des **entiers** (environ un micromètre) : ce qui sort d'une case entre dans
//! sa voisine au même nombre près, donc rien ne se perd, même après des heures.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::silt::MURK;

/// Cases par côté d'un carreau.
pub(super) const TILE: usize = 32;
pub(super) const CELLS: usize = TILE * TILE;
/// Unités de hauteur par mètre (2²⁰).
pub(super) const UNITS: f32 = 1_048_576.0;
/// Hauteur d'un mur infranchissable, en unités.
pub(super) const WALL: i32 = 1 << 30;
/// Épaisseur (256 m, en unités) au-delà de laquelle une case ne reçoit plus ni pluie ni source :
/// ses voisines peuvent encore s'y déverser sans déborder d'un entier.
const BRIM: i32 = WALL / 4;
/// Altitude maximale du sol par rapport à la base de la grille (m).
pub(super) const MAX_BED: f32 = 900.0;
/// Côté maximal d'une grille, en cases.
pub const MAX_SIDE: u32 = 2048;

/// Mètres → unités.
pub(super) fn units(meters: f32) -> i32 {
    (meters.clamp(-MAX_BED, MAX_BED) * UNITS) as i32
}

/// Unités → mètres.
pub(super) fn meters(units: i32) -> f32 {
    units as f32 / UNITS
}

/// Grandeur entière d'un carreau.
pub(super) type Ints = [i32; CELLS];

/// Arêtes d'un carreau : vers +X (`u`) et vers +Z (`v`) de chaque case.
#[derive(Debug, Clone)]
pub(super) struct Faces {
    /// Vitesse vers +X (m/s).
    pub u: [f32; CELLS],
    /// Vitesse vers +Z (m/s).
    pub v: [f32; CELLS],
    /// Hauteur qui passe vers +X pendant le pas, en unités, avant la limite du contenu.
    pub fx: Ints,
    /// Hauteur qui passe vers +Z.
    pub fz: Ints,
    /// Plus grande vitesse du carreau (m/s).
    pub speed: f32,
    /// Temps passé sous la vitesse d'arrêt (s).
    pub calm: f32,
}

impl Faces {
    pub fn still() -> Self {
        Self {
            u: [0.0; CELLS],
            v: [0.0; CELLS],
            fx: [0; CELLS],
            fz: [0; CELLS],
            speed: 0.0,
            calm: 0.0,
        }
    }

    /// Remet tout à zéro.
    pub fn clear(&mut self) {
        for of in [&mut self.u, &mut self.v] {
            of.fill(0.0);
        }
        for of in [&mut self.fx, &mut self.fz] {
            of.fill(0);
        }
        (self.speed, self.calm) = (0.0, 0.0);
    }

    /// Arrête tout. Ne coûte rien si le carreau l'est déjà.
    pub fn stop(&mut self) {
        if self.speed != 0.0 || self.calm != 0.0 {
            self.clear();
        }
    }
}

/// Obstacles posés sur les arêtes vers +X et +Z d'un carreau.
#[derive(Debug, Clone)]
pub(super) struct Walls {
    /// Hauteur à franchir : muret, vanne fermée.
    pub sill: [Ints; 2],
    /// Hauteur sous laquelle passer : bas d'une vanne levée.
    pub lid: [Ints; 2],
}

/// Bord de la grille.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Edge {
    /// Mur : rien ne sort.
    #[default]
    Wall,
    /// Le liquide s'en va.
    Open,
    /// Mer ou grand lac : le niveau (m, dans le monde) reste fixe, l'eau entre ou sort.
    Level(f32),
    /// Mer avec sa houle ; ce qui revient du rivage ressort sans être renvoyé.
    Swell(Swell),
}

/// Houle qui entre par un bord.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Swell {
    /// Niveau au repos (m).
    pub level: f32,
    /// Hauteur des plus grandes vagues (m).
    pub height: f32,
    /// Temps entre deux vagues (s).
    pub period: f32,
}

/// Part de chacun des deux trains d'une houle, et sa période rapportée à celle demandée. Leurs
/// battements font des séries : quelques grandes vagues, puis une accalmie.
const SWELL_TRAINS: [(f32, f32); 2] = [(0.7, 1.0), (0.3, 1.15)];

/// `sin(2π × turn)`, identique sur toutes les machines, à 0,1 % près.
fn wave(turn: f32) -> f32 {
    // Parabole, puis correction (Bhaskara).
    let t = turn - turn.floor();
    let (half, sign) = if t < 0.5 { (t, 1.0) } else { (t - 0.5, -1.0) };
    let p = 2.0 * half * (1.0 - 2.0 * half);
    sign * 4.0 * p / (1.25 - p)
}

/// Ce qui est entré et sorti depuis le début, en m³. `volume = start + entrées − sorties`.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Ledger {
    /// Versé : sources, pluie, seaux.
    pub added: f64,
    /// Retiré : pompes, évaporation.
    pub removed: f64,
    /// Sorti par les bords ouverts.
    pub left: f64,
    /// Échangé avec un bord à niveau fixe (positif : entré).
    pub exchanged: f64,
}

/// Comptes entiers, en unités de hauteur sur une case.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) struct Counts {
    pub added: i64,
    pub removed: i64,
    pub left: i64,
    pub exchanged: i64,
}

/// Façon dont le liquide coule.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Flowing {
    /// Densité (kg/m³).
    pub density: f32,
    /// Viscosité dynamique (Pa·s).
    pub viscosity: f32,
    /// Rugosité du sol, coefficient de Manning (s/m^⅓) : 0,015 béton, 0,03 terre, 0,05 herbe.
    pub roughness: f32,
    /// Contrainte sous laquelle rien ne coule (Pa) : 0 pour l'eau, des dizaines pour une boue.
    pub yield_stress: f32,
    /// Pesanteur (m/s²).
    pub gravity: f32,
}

impl Flowing {
    /// Eau à 20 °C sur un sol de terre.
    pub const WATER: Self = Self {
        density: 998.2,
        viscosity: 1.0016e-3,
        roughness: 0.03,
        yield_stress: 0.0,
        gravity: 9.81,
    };
}

/// Liquide qui coule sur un sol, calculé sur une grille.
#[derive(Debug, Clone)]
pub struct FlowGrid {
    /// Cases utiles (X, Z), bord exclu.
    size: [u32; 2],
    /// Côté d'une case (m).
    cell: f32,
    /// Carreaux (X, Z).
    pub(super) tiles: [usize; 2],
    /// Sol.
    pub(super) bed: Vec<Ints>,
    /// Murets et vannes, dans les seuls carreaux qui en ont.
    pub(super) walls: Vec<Option<Box<Walls>>>,
    /// Épaisseur de liquide.
    pub(super) depth: Vec<Ints>,
    pub(super) faces: Vec<Faces>,
    pub(super) next_depth: Vec<Ints>,
    pub(super) next_faces: Vec<Faces>,
    /// Carreaux où l'eau bouge.
    pub(super) hot: Vec<bool>,
    /// Carreaux à calculer : ceux qui bougent et leurs voisins.
    pub(super) awake: Vec<bool>,
    /// Côtés −X, +X, −Z, +Z.
    pub(super) edges: [Edge; 4],
    /// Où en est la houle de chaque bord : tours de ses deux trains.
    pub(super) swell: [[f32; 2]; 4],
    pub(super) counts: Counts,
    /// Place prise par les corps plongés, en unités de hauteur (voir `wake`).
    pub(super) taken: BTreeMap<(u32, u32), i32>,
    pub(super) substeps: u32,
    /// Durée du dernier pas (s).
    pub(super) last_dt: f32,
    /// Pesanteur du dernier pas (m/s²).
    pub(super) gravity: f32,
    /// Trouble de l'eau, par bloc de chaque carreau. Vide tant qu'aucun courant n'use le sol.
    pub(super) murk: Vec<[u8; MURK]>,
}

/// Case intérieure → carreau et case dans le carreau. Une rangée de cases de bord entoure tout.
fn locate(tiles: [usize; 2], x: usize, z: usize) -> (usize, usize) {
    (z / TILE * tiles[0] + x / TILE, z % TILE * TILE + x % TILE)
}

impl FlowGrid {
    /// Grille vide de `size` cases de `cell` mètres, sol plat à l'altitude 0, fermée par des murs.
    ///
    /// # Errors
    /// Taille nulle ou trop grande, case nulle.
    pub fn new(size: [u32; 2], cell: f32) -> Result<Self, String> {
        if size.iter().any(|s| *s == 0 || *s > MAX_SIDE) {
            return Err(format!(
                "grille de {} × {} cases refusée : de 1 à {MAX_SIDE} cases par côté",
                size[0], size[1]
            ));
        }
        if !(cell.is_finite() && (0.01..=100.0).contains(&cell)) {
            return Err(format!(
                "case de {cell} m refusée : de 0,01 à 100 m (2 m pour une ville, 0,1 m pour un ruisseau)"
            ));
        }
        let tiles = size.map(|s| (s as usize + 2).div_ceil(TILE));
        let count = tiles[0] * tiles[1];
        let mut grid = Self {
            size,
            cell,
            tiles,
            bed: vec![[WALL; CELLS]; count],
            walls: vec![None; count],
            depth: vec![[0; CELLS]; count],
            faces: vec![Faces::still(); count],
            next_depth: vec![[0; CELLS]; count],
            next_faces: vec![Faces::still(); count],
            hot: vec![false; count],
            awake: vec![false; count],
            edges: [Edge::Wall; 4],
            swell: [[0.0; 2]; 4],
            taken: BTreeMap::new(),
            counts: Counts::default(),
            substeps: 0,
            last_dt: 0.05,
            gravity: Flowing::WATER.gravity,
            murk: Vec::new(),
        };
        for z in 0..size[1] {
            for x in 0..size[0] {
                grid.set_bed(x, z, 0.0);
            }
        }
        Ok(grid)
    }

    /// Cases (X, Z).
    #[must_use]
    pub fn size(&self) -> [u32; 2] {
        self.size
    }

    /// Côté d'une case (m).
    #[must_use]
    pub fn cell(&self) -> f32 {
        self.cell
    }

    fn at(&self, x: u32, z: u32) -> Option<(usize, usize)> {
        (x < self.size[0] && z < self.size[1])
            .then(|| locate(self.tiles, x as usize + 1, z as usize + 1))
    }

    fn wake(&mut self, tile: usize) {
        self.hot[tile] = true;
    }

    /// Altitude du sol d'une case (m), par rapport à la base de la grille.
    pub fn set_bed(&mut self, x: u32, z: u32, height: f32) {
        if let Some((t, c)) = self.at(x, z) {
            let new = units(if height.is_finite() { height } else { 0.0 });
            if self.bed[t][c] != new {
                self.bed[t][c] = new;
                if x == 0 || z == 0 || x + 1 == self.size[0] || z + 1 == self.size[1] {
                    self.apply_edges();
                }
                self.wake(t);
            }
        }
    }

    /// Change le sol de plusieurs cases d'un coup.
    pub(super) fn set_beds(&mut self, cells: impl Iterator<Item = ((usize, usize), f32)>) {
        let mut any = false;
        for ((t, c), height) in cells {
            let new = units(height);
            if self.bed[t][c] != new {
                self.bed[t][c] = new;
                self.wake(t);
                any = true;
            }
        }
        if any && self.edges != [Edge::Wall; 4] {
            self.apply_edges();
        }
    }

    /// Case intérieure à la place `c` du carreau `t`.
    pub(super) fn cell_of(&self, t: usize, c: usize) -> Option<(u32, u32)> {
        let x = (t % self.tiles[0] * TILE + c % TILE).checked_sub(1)?;
        let z = (t / self.tiles[0] * TILE + c / TILE).checked_sub(1)?;
        let (x, z) = (x as u32, z as u32);
        (x < self.size[0] && z < self.size[1]).then_some((x, z))
    }

    /// Sol d'une case (m).
    #[must_use]
    pub fn bed(&self, x: u32, z: u32) -> f32 {
        self.at(x, z).map_or(0.0, |(t, c)| meters(self.bed[t][c]))
    }

    /// Obstacle entre la case et sa voisine vers +X (`axis` 0) ou +Z (`axis` 1). L'eau passe
    /// au-dessus de `sill` (sommet d'un muret) et sous `lid` (bas d'une vanne levée) ; `None` :
    /// rien de ce côté.
    pub fn set_wall(&mut self, x: u32, z: u32, axis: usize, sill: Option<f32>, lid: Option<f32>) {
        let Some((t, c)) = self.at(x, z) else { return };
        let axis = axis.min(1);
        let level = |h: Option<f32>, none: i32| match h {
            Some(h) if h.is_finite() => units(h),
            _ => none,
        };
        let new = (level(sill, -WALL), level(lid, WALL));
        if self.walls[t].is_none() && new == (-WALL, WALL) {
            return;
        }
        let walls = self.walls[t].get_or_insert_with(|| {
            Box::new(Walls {
                sill: [[-WALL; CELLS]; 2],
                lid: [[WALL; CELLS]; 2],
            })
        });
        if (walls.sill[axis][c], walls.lid[axis][c]) == new {
            return;
        }
        (walls.sill[axis][c], walls.lid[axis][c]) = new;
        self.wake(t);
        let (dx, dz) = if axis == 0 { (1, 0) } else { (0, 1) };
        if let Some((other, _)) = self.at(x + dx, z + dz) {
            self.wake(other);
        }
    }

    /// `true` si un muret ou une vanne fermée dépasse l'eau des deux côtés de l'arête.
    pub(super) fn is_walled(&self, x: u32, z: u32, axis: usize) -> bool {
        let Some((t, c)) = self.at(x, z) else {
            return false;
        };
        let Some(walls) = &self.walls[t] else {
            return false;
        };
        let (dx, dz) = if axis == 0 { (1, 0) } else { (0, 1) };
        let other = self
            .at(x + dx, z + dz)
            .map_or(0, |(t, c)| self.bed[t][c] + self.depth[t][c]);
        walls.sill[axis][c] > (self.bed[t][c] + self.depth[t][c]).max(other)
    }

    /// Endort toute l'eau sans oublier son courant : [`Self::thaw`] la relance où elle en était.
    pub(super) fn freeze(&mut self) {
        self.hot.fill(false);
        self.awake.fill(false);
        self.substeps = 0;
    }

    /// `true` si quelque chose a touché l'eau depuis [`Self::freeze`].
    pub(super) fn is_touched(&self) -> bool {
        self.hot.iter().any(|h| *h)
    }

    /// Relance toute l'eau qui coulait.
    pub(super) fn thaw(&mut self) {
        for (hot, faces) in self.hot.iter_mut().zip(&self.faces) {
            *hot |= faces.speed > 0.0;
        }
    }

    /// Cases dont l'épaisseur a changé de plus de `level` mètres depuis `before`, dans le carreau
    /// qui en compte le plus.
    pub(super) fn change(&self, before: &[Ints], level: f32) -> usize {
        let level = units(level);
        let moved = |(now, then): (&Ints, &Ints)| {
            (now.iter().zip(then))
                .filter(|(a, b)| (*a - *b).abs() > level)
                .count()
        };
        self.depth.iter().zip(before).map(moved).max().unwrap_or(0)
    }

    /// Trouble d'une case, de 0 à 255.
    #[must_use]
    pub fn murk(&self, x: u32, z: u32) -> u8 {
        self.at(x, z).map_or(0, |(t, c)| {
            let span = TILE / 4;
            let block = (c / TILE / span) * 4 + c % TILE / span;
            self.murk.get(t).map_or(0, |m| m[block])
        })
    }

    /// `true` si l'eau bouge dans ces cases (début et fin exclue, X puis Z).
    pub(super) fn is_moving(&self, x: std::ops::Range<u32>, z: std::ops::Range<u32>) -> bool {
        let tiles = |r: std::ops::Range<u32>, count: usize| {
            r.start as usize / TILE..((r.end as usize + 2).div_ceil(TILE)).min(count)
        };
        let (xs, zs) = (tiles(x, self.tiles[0]), tiles(z, self.tiles[1]));
        zs.into_iter()
            .any(|z| xs.clone().any(|x| self.hot[z * self.tiles[0] + x]))
    }

    /// Épaisseur de liquide sur une case (m).
    #[must_use]
    pub fn depth(&self, x: u32, z: u32) -> f32 {
        self.at(x, z).map_or(0.0, |(t, c)| meters(self.depth[t][c]))
    }

    /// Altitude de la surface (m) ; celle du sol si la case est sèche.
    #[must_use]
    pub fn surface(&self, x: u32, z: u32) -> f32 {
        self.at(x, z)
            .map_or(0.0, |(t, c)| meters(self.bed[t][c] + self.depth[t][c]))
    }

    /// Vitesse moyenne du liquide sur une case (m/s, X et Z).
    #[must_use]
    pub fn velocity(&self, x: u32, z: u32) -> [f32; 2] {
        let Some((t, c)) = self.at(x, z) else {
            return [0.0; 2];
        };
        if self.depth[t][c] == 0 {
            return [0.0; 2];
        }
        // La rangée de bord garantit une voisine avant la première case.
        let (left, lc) = locate(self.tiles, x as usize, z as usize + 1);
        let (up, uc) = locate(self.tiles, x as usize + 1, z as usize);
        [
            (self.faces[t].u[c] + self.faces[left].u[lc]) / 2.0,
            (self.faces[t].v[c] + self.faces[up].v[uc]) / 2.0,
        ]
    }

    /// Ajoute (ou retire, si négatif) `volume` m³ sur une case et renvoie ce qui l'a été : on ne
    /// retire jamais plus que ce qui s'y trouve.
    pub fn pour(&mut self, x: u32, z: u32, volume: f64) -> f64 {
        let area = f64::from(self.cell) * f64::from(self.cell);
        let wanted = volume / area * f64::from(UNITS);
        let room = self.at(x, z).map_or(0, |(t, c)| BRIM - self.depth[t][c]);
        let wanted = wanted.clamp(-f64::from(WALL), f64::from(room.max(0))) as i32;
        f64::from(self.pour_units(x, z, wanted)) / f64::from(UNITS) * area
    }

    /// Comme [`Self::pour`], en unités de hauteur.
    pub(super) fn pour_units(&mut self, x: u32, z: u32, wanted: i32) -> i32 {
        let Some((t, c)) = self.at(x, z) else {
            return 0;
        };
        let depth = self.depth[t][c];
        let room = WALL - self.bed[t][c].max(0) - depth;
        let given = wanted.clamp(-depth, room.max(0));
        if given != 0 {
            self.depth[t][c] += given;
            if given > 0 {
                self.counts.added += i64::from(given);
            } else {
                self.counts.removed -= i64::from(given);
            }
            self.wake(t);
        }
        given
    }

    /// Ajoute ou retire de la place prise par un corps ; renvoie ce qui l'a été.
    pub(super) fn shift(&mut self, x: u32, z: u32, wanted: i32) -> i32 {
        let counts = self.counts;
        let moved = self.pour_units(x, z, wanted);
        self.counts = counts;
        moved
    }

    /// Volume pris par les corps plongés (m³).
    #[must_use]
    pub fn displaced(&self) -> f64 {
        self.cubic(self.taken_units())
    }

    fn taken_units(&self) -> i64 {
        self.taken.values().map(|t| i64::from(*t)).sum()
    }

    /// Pluie (positif) ou absorption (négatif) sur toutes les cases, en unités de hauteur.
    pub(super) fn sprinkle(&mut self, amount: i32) {
        for z in 0..self.size[1] {
            for x in 0..self.size[0] {
                // Un toit plus haut que la grille n'en reçoit pas.
                if let Some((t, c)) = self.at(x, z)
                    && self.bed[t][c] < WALL
                {
                    let room = (BRIM - self.depth[t][c]).max(0);
                    self.pour_units(x, z, amount.min(room));
                }
            }
        }
    }

    /// Remplit jusqu'au niveau `level` (m) toutes les cases pour lesquelles `inside` est vrai.
    pub fn fill(&mut self, level: f32, inside: impl Fn(u32, u32) -> bool) {
        let level = units(level);
        for z in 0..self.size[1] {
            for x in 0..self.size[0] {
                if let Some((t, c)) = self.at(x, z)
                    && inside(x, z)
                {
                    let missing = level - self.bed[t][c] - self.depth[t][c];
                    if missing > 0 {
                        self.pour_units(x, z, missing);
                    }
                }
            }
        }
    }

    /// Bords de la grille : côtés −X, +X, −Z, +Z.
    pub fn set_edges(&mut self, edges: [Edge; 4]) {
        if self.edges != edges {
            self.settle_edges();
            self.edges = edges;
            self.apply_edges();
            self.hot.fill(true);
        }
    }

    /// Cases d'un côté du bord et leur voisine intérieure.
    pub(super) fn border(
        &self,
        side: usize,
    ) -> impl Iterator<Item = ((usize, usize), (usize, usize))> + use<> {
        let tiles = self.tiles;
        let (w, h) = (self.size[0] as usize, self.size[1] as usize);
        let count = if side < 2 { h } else { w };
        (1..=count).map(move |i| {
            let (out, inside) = match side {
                0 => ((0, i), (1, i)),
                1 => ((w + 1, i), (w, i)),
                2 => ((i, 0), (i, 1)),
                _ => ((i, h + 1), (i, h)),
            };
            (
                locate(tiles, out.0, out.1),
                locate(tiles, inside.0, inside.1),
            )
        })
    }

    fn apply_edges(&mut self) {
        for (side, edge) in self.edges.into_iter().enumerate() {
            for ((t, c), (it, ic)) in self.border(side) {
                let inner = self.bed[it][ic];
                let (bed, depth) = match edge {
                    Edge::Wall => (WALL, 0),
                    // Le sol continue de descendre : l'eau s'en va sans être retenue.
                    Edge::Open => (inner - units(self.cell * 0.01), 0),
                    Edge::Level(level) | Edge::Swell(Swell { level, .. }) => {
                        (inner, (units(level) - inner).max(0))
                    }
                };
                self.bed[t][c] = bed;
                self.depth[t][c] = depth;
            }
        }
    }

    /// Remet les cases du bord à leur valeur et compte ce qui est passé.
    pub(super) fn settle_edges(&mut self) {
        for (side, edge) in self.edges.into_iter().enumerate() {
            let level = match edge {
                Edge::Wall => continue,
                Edge::Open => None,
                Edge::Level(level) => Some(units(level)),
                Edge::Swell(_) => continue,
            };
            for ((t, c), _) in self.border(side) {
                let wanted = level.map_or(0, |l| (l - self.bed[t][c]).max(0));
                let gone = i64::from(self.depth[t][c] - wanted);
                if level.is_some() {
                    self.counts.exchanged -= gone;
                } else {
                    self.counts.left += gone;
                }
                self.depth[t][c] = wanted;
            }
        }
    }

    /// Fait avancer la houle de `dt` secondes, à la fin d'un pas.
    pub(super) fn roll(&mut self, dt: f32) {
        for (side, edge) in self.edges.into_iter().enumerate() {
            if let Edge::Swell(swell) = edge {
                for (turn, (_, longer)) in self.swell[side].iter_mut().zip(SWELL_TRAINS) {
                    *turn += dt / (swell.period.max(0.5) * longer);
                    *turn -= turn.floor();
                }
                self.settle_swell(side, swell);
            }
        }
    }

    /// Niveau du bord : la vague qui entre, plus celle qui ressort. Une onde qui s'en va porte
    /// autant de courant que de hauteur (`u = −η √(g/h)`) : la moitié de `η − u √(h/g)` est à elle.
    fn settle_swell(&mut self, side: usize, swell: Swell) {
        let turns = self.swell[side];
        let coming: f32 = (SWELL_TRAINS.iter().zip(turns))
            .map(|((share, _), turn)| 0.5 * swell.height * share * wave(turn))
            .sum();
        for ((t, c), (it, ic)) in self.border(side) {
            let bed = self.bed[t][c];
            let inner = self.depth[it][ic];
            let inward = match side {
                0 => self.faces[t].u[c],
                1 => -self.faces[it].u[ic],
                2 => self.faces[t].v[c],
                _ => -self.faces[it].v[ic],
            };
            let leaving = if inner > 0 {
                let rise = meters(self.bed[it][ic] + inner) - swell.level;
                0.5 * (rise - inward * (meters(inner) / self.gravity).sqrt())
            } else {
                0.0
            };
            let wanted = (units(swell.level + coming + leaving) - bed).max(0);
            // `next_depth` garde l'épaisseur d'avant le pas.
            self.counts.exchanged += i64::from(self.next_depth[t][c] - self.depth[t][c]);
            self.depth[t][c] = wanted;
            self.hot[t] = true;
        }
    }

    /// Volume contenu, en unités de hauteur sur une case, bord exclu.
    pub(super) fn total(&self) -> i64 {
        let all: i64 = self
            .depth
            .iter()
            .flat_map(|t| t.iter())
            .map(|d| i64::from(*d))
            .sum();
        let border: i64 = (0..4)
            .flat_map(|side| self.border(side))
            .map(|((t, c), _)| i64::from(self.depth[t][c]))
            .sum();
        all - border
    }

    fn cubic(&self, units: i64) -> f64 {
        units as f64 / f64::from(UNITS) * f64::from(self.cell) * f64::from(self.cell)
    }

    /// Volume de liquide (m³).
    #[must_use]
    pub fn volume(&self) -> f64 {
        self.cubic(self.total() - self.taken_units())
    }

    /// Entrées et sorties depuis le début.
    #[must_use]
    pub fn ledger(&self) -> Ledger {
        Ledger {
            added: self.cubic(self.counts.added),
            removed: self.cubic(self.counts.removed),
            left: self.cubic(self.counts.left),
            exchanged: self.cubic(self.counts.exchanged),
        }
    }

    /// Volume perdu ou créé par le calcul (m³) : zéro exactement.
    #[must_use]
    pub fn drift(&self) -> f64 {
        let c = self.counts;
        let water = self.total() - self.taken_units();
        self.cubic(water - (c.added - c.removed - c.left + c.exchanged))
    }

    /// Pas de calcul faits au dernier tick (0 : l'eau est immobile, rien n'a été calculé).
    #[must_use]
    pub fn substeps(&self) -> u32 {
        self.substeps
    }

    /// Part de la grille calculée au dernier tick, de 0 à 1.
    #[must_use]
    pub fn activity(&self) -> f32 {
        self.awake.iter().filter(|a| **a).count() as f32 / self.awake.len() as f32
    }

    /// Empreinte de l'état : la même sur deux machines qui ont fait le même calcul.
    #[must_use]
    pub fn fingerprint(&self) -> u64 {
        let mut hash = 0xcbf2_9ce4_8422_2325_u64;
        let mut eat = |v: u32| hash = (hash ^ u64::from(v)).wrapping_mul(0x0100_0000_01b3);
        for (depth, faces) in self.depth.iter().zip(&self.faces) {
            depth.iter().for_each(|d| eat(*d as u32));
            faces.u.iter().for_each(|s| eat(s.to_bits()));
            faces.v.iter().for_each(|s| eat(s.to_bits()));
        }
        hash
    }
}
