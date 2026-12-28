//! Calcul en volume : méthode des points matériels.
//!
//! Chaque grain porte sa masse, sa vitesse et sa contrainte. À chaque pas, les grains posent leur
//! élan sur une grille, les efforts et le décor y sont résolus, et les grains reprennent leur
//! vitesse (MLS-MPM, Hu et al., 2018 ; reprise de vitesse AFLIP, Fei et al., 2021). La grille n'existe que
//! là où il y a de la matière, par carreaux de 4 × 4 × 4 nœuds.

use std::collections::HashMap;

use glam::{IVec3, Vec3, Vec4, Vec4Swizzles};

use crate::matter::{Matter, Nature, Strain, shear_rate};
use crate::solid::{Ground, Push, Solid};

/// Grains par cellule au repos.
pub const PER_CELL: f32 = 8.0;
/// Nœuds par côté d'un carreau.
const TILE: i32 = 4;
/// Nœuds par côté de la fenêtre d'un carreau : ses grains y écrivent, même après s'être déplacés
/// d'une cellule.
const SPAN: i32 = 8;
const NODES: usize = (TILE * TILE * TILE) as usize;
const WINDOW: usize = (SPAN * SPAN * SPAN) as usize;
/// Part de la durée limite prise pour un pas.
const COURANT: f32 = 0.4;

/// Dilatation au-delà de laquelle un grain est à part : ses voisins ne la partagent pas. Une pâte
/// la supporte plus grande : voir [`Matter::parting`].
const LOOSE: f32 = 0.002;

/// Réglages du calcul, sans effet sur la matière elle-même.
#[derive(Debug, Clone, Copy)]
struct Tuning {
    /// Temps au bout duquel la vitesse propre d'un grain se fond dans celle de ses voisins (s).
    blend: f32,
    /// Temps au bout duquel la dilatation d'un grain rejoint celle de ses voisins (s) : sans cela,
    /// les uns portent tout et les autres rien.
    evening: f32,
    /// Écart entre la densité mesurée sur la grille et celle que le grain croit avoir (en
    /// logarithme) au-delà duquel la mesure l'emporte.
    crowd: f32,
    /// Temps au bout duquel elle l'emporte (s).
    join: f32,
    /// Matière qui ne change pas de volume : sa densité mesurée la corrige dans les deux sens, et sa
    /// grille se déplace.
    steady: bool,
}

impl Tuning {
    fn of(nature: &Nature) -> Self {
        match nature {
            Nature::Paste { .. } => Self {
                blend: 0.1,
                evening: 0.001,
                crowd: 0.0,
                join: 0.01,
                steady: true,
            },
            Nature::Dry { .. } | Nature::Snow { .. } => Self {
                blend: 0.02,
                evening: 0.001,
                crowd: 0.08,
                join: 0.01,
                steady: false,
            },
        }
    }
}

/// Temps au bout duquel la durée d'un pas est revue (s).
const REVIEW: f32 = 0.02;
/// Déformation moyenne au bout de laquelle la grille d'une pâte change de place.
const TURN: f32 = 0.3;
/// Déformation au bout de laquelle la densité mesurée d'une pâte l'emporte. Son volume ne dérive
/// qu'en coulant : corrigée à l'arrêt, elle serait secouée à chaque déplacement de la grille, et
/// s'étalerait sans fin.
const SETTLE: f32 = 0.1;
/// Densité sous laquelle un grain écarté des autres est en vol.
const FLYING: f32 = 0.5;
/// Plus grande dilatation d'un grain de pâte, dans les deux sens (logarithme).
const APART: f32 = 1.0;
/// Part des ondes de pression amortie : les grains se choquent sans rebondir.
const DAMPING: f32 = 0.2;

/// Un grain : un petit volume de matière.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Grain {
    /// Place (m).
    pub at: Vec3,
    /// Vitesse (m/s).
    pub velocity: Vec3,
    /// Gradient de vitesse autour de lui, une ligne par composante (1/s).
    pub spin: [Vec3; 3],
    /// Contrainte et histoire.
    pub strain: Strain,
    /// Variation de la dilatation autour de lui, par cellule.
    pub lean: Vec3,
}

/// Élan et masse, puis impulsion, posés sur un nœud.
#[derive(Clone, Copy, Default)]
struct Load {
    /// xyz : élan ; w : masse.
    push: Vec4,
    kick: Vec4,
}

/// Vitesses d'un nœud, avant et après les efforts.
#[derive(Clone, Copy, Default)]
struct Flow {
    old: Vec4,
    new: Vec4,
}

/// Grains d'un carreau, et ce qu'ils posent autour.
struct Batch {
    key: IVec3,
    from: usize,
    to: usize,
    /// Carreaux de nœuds voisins, de −1 à 1 par axe.
    around: [u32; 27],
    window: Box<[Load; WINDOW]>,
    echoes: Echoes,
}

/// Images, de l'autre côté d'un décor qui colle, des nœuds proches de lui, et ce que les grains du
/// paquet y poseraient. Lire le reflet entre les nœuds se tromperait de 4 % sur la densité au bord
/// quand le décor passe entre deux nœuds : une pâte arrêtée serait poussée sans fin.
#[derive(Default)]
struct Echoes {
    /// Place, en cellules depuis le coin de la fenêtre.
    at: Vec<Vec3>,
    /// Image suivante dans la même cellule.
    next: Vec<u16>,
    /// Première image de chaque cellule de la fenêtre. Vide : aucune image.
    first: Vec<u16>,
    loads: Vec<Load>,
    /// Boîte qui contient les images.
    low: Vec3,
    high: Vec3,
}

/// Fin de liste.
const NONE: u16 = u16::MAX;

impl Echoes {
    fn clear(&mut self) {
        self.at.clear();
        self.next.clear();
        self.first.clear();
        self.loads.clear();
        self.low = Vec3::INFINITY;
        self.high = Vec3::NEG_INFINITY;
    }

    /// Ajoute l'image placée en `at`, dans la fenêtre, et renvoie son numéro.
    fn add(&mut self, at: Vec3) -> u32 {
        if self.first.is_empty() {
            self.first.resize(WINDOW, NONE);
        }
        let own = self.at.len() as u16;
        let head = &mut self.first[slot(at.as_ivec3())];
        self.next.push(*head);
        *head = own;
        self.at.push(at);
        self.loads.push(Load::default());
        self.low = self.low.min(at);
        self.high = self.high.max(at);
        u32::from(own)
    }

    /// Un grain en `x` pose sur les images proches `push` et `kick`, qui changent de `pushes` et
    /// `kicks` par cellule.
    #[inline]
    fn receive(&mut self, x: Vec3, [push, kick]: [Vec4; 2], pushes: &[Vec4; 3], kicks: &[Vec4; 3]) {
        let (low, high) = (x - 1.5, x + 1.5);
        if low.cmpge(self.high).any() || high.cmple(self.low).any() {
            return;
        }
        let from = low.max(self.low).as_ivec3();
        let to = high.min(self.high).as_ivec3();
        for z in from.z..=to.z {
            for y in from.y..=to.y {
                for x_cell in from.x..=to.x {
                    let mut i = self.first[slot(IVec3::new(x_cell, y, z))];
                    while i != NONE {
                        let d = self.at[i as usize] - x;
                        let share = bell(d.x) * bell(d.y) * bell(d.z);
                        let load = &mut self.loads[i as usize];
                        load.push +=
                            (push + pushes[0] * d.x + pushes[1] * d.y + pushes[2] * d.z) * share;
                        load.kick +=
                            (kick + kicks[0] * d.x + kicks[1] * d.y + kicks[2] * d.z) * share;
                        i = self.next[i as usize];
                    }
                }
            }
        }
    }
}

/// Carreau de nœuds.
struct Tile {
    key: IVec3,
    /// Paquets de grains voisins ; `u32::MAX` : aucun.
    around: [u32; 27],
    loads: Box<[Load; NODES]>,
    flows: Box<[Flow; NODES]>,
    /// Nœuds près d'un décor qui colle.
    edges: Vec<Edge>,
    /// Ce que le reflet y pose.
    ghosts: Vec<Load>,
    /// Décor : normale et distance de chaque nœud, relevées une fois. `None` : loin du décor.
    ground: Option<Box<[Vec4; NODES]>>,
    /// Vrai si le décor est près.
    walled: bool,
    /// Effort rendu à chaque solide touché pendant l'avance (impulsion, moment).
    felt: Vec<(usize, Vec3, Vec3)>,
}

/// Nœud près d'un décor qui colle, et les nœuds autour de son image de l'autre côté. La matière y
/// est prolongée par son reflet, qui va en sens inverse : la vitesse est nulle sur la paroi, et le
/// bord ne pèse pas trop (14 % de plus sur une cellule et demie, sans cela).
struct Edge {
    slot: u32,
    /// Paquets dont les grains touchent son image, et numéro de l'image dans chacun.
    image: Vec<(u32, u32)>,
}

/// Matière calculée en volume.
pub struct Heap {
    matter: Matter,
    cell: f32,
    /// Grains. Leur ordre change d'une avance à l'autre.
    pub grains: Vec<Grain>,
    /// Pesanteur (m/s²).
    pub gravity: Vec3,
    /// Frottement contre le décor ; `None` : la matière y colle, comme toute pâte au départ. Une
    /// pâte qui glisse perd du volume contre les parois : sa grille se déplace.
    pub ground_friction: Option<f32>,
    /// Plans de reflet, en bas et en haut de X puis de Z (m) : la matière ne les traverse pas, n'y
    /// frotte pas et ne s'en décolle pas, comme si son reflet la touchait. Un pied ou un tas
    /// symétrique se calcule ainsi à moitié ; l'effort rendu est celui de la partie calculée.
    pub mirror: [[f32; 2]; 2],
    tuning: Tuning,
    /// Carreaux au bout desquels la matière se retrouve elle-même le long de X (0 : jamais).
    period: i32,
    batches: Vec<Batch>,
    tiles: Vec<Tile>,
    /// Décalage de la grille (m). Celle d'une pâte change souvent de place : ses grains se
    /// rangeraient sinon en couches calées sur elle.
    shift: Vec3,
    /// Déformation moyenne depuis le dernier décalage, là où la pâte coule.
    sheared: f32,
    /// Chemin qu'un grain a pu faire depuis le dernier rangement (m).
    strayed: f32,
    fastest: f32,
    count: usize,
    steps: u64,
    moves: u32,
}

fn around(i: usize) -> IVec3 {
    let i = i as i32;
    IVec3::new(i % 3, i / 3 % 3, i / 9) - 1
}

/// Poids d'un grain sur trois nœuds, à `f` cellule du premier.
#[inline]
fn weights(f: Vec3) -> [Vec3; 3] {
    [
        0.5 * (1.5 - f) * (1.5 - f),
        0.75 - (f - 1.0) * (f - 1.0),
        0.5 * (f - 0.5) * (f - 0.5),
    ]
}

/// Poids d'un grain à `d` cellules de lui, le long d'un axe.
#[inline]
fn bell(d: f32) -> f32 {
    let d = d.abs();
    if d < 0.5 {
        0.75 - d * d
    } else {
        let left = (1.5 - d).max(0.0);
        0.5 * left * left
    }
}

impl Heap {
    /// Aucun grain, sur des cellules de `cell` mètres.
    #[must_use]
    pub fn new(matter: Matter, cell: f32) -> Self {
        Self {
            matter,
            cell,
            grains: Vec::new(),
            gravity: Vec3::new(0.0, -9.81, 0.0),
            ground_friction: match matter.nature {
                Nature::Paste { .. } => None,
                Nature::Dry { .. } | Nature::Snow { .. } => Some(0.6),
            },
            mirror: [[f32::NEG_INFINITY, f32::INFINITY]; 2],
            tuning: Tuning::of(&matter.nature),
            period: 0,
            batches: Vec::new(),
            tiles: Vec::new(),
            shift: Vec3::ZERO,
            sheared: 0.0,
            strayed: f32::INFINITY,
            fastest: 0.0,
            count: 0,
            steps: 0,
            moves: 0,
        }
    }

    /// Matière.
    #[must_use]
    pub fn matter(&self) -> &Matter {
        &self.matter
    }

    /// Côté d'une cellule (m).
    #[must_use]
    pub fn cell(&self) -> f32 {
        self.cell
    }

    /// Volume d'un grain au départ (m³).
    #[must_use]
    pub fn grain_volume(&self) -> f32 {
        self.cell.powi(3) / PER_CELL
    }

    /// Masse totale (kg).
    #[must_use]
    pub fn mass(&self) -> f64 {
        self.grains.len() as f64 * f64::from(self.grain_volume() * self.matter.density)
    }

    /// Pas calculés depuis le début.
    #[must_use]
    pub fn steps(&self) -> u64 {
        self.steps
    }

    /// Referme la matière sur elle-même le long de X, tous les `tiles` × 4 cellules (3 au moins) :
    /// une couche sans fin, pour les essais. Ses grains doivent être entre 0 et cette longueur.
    pub fn repeat(&mut self, tiles: u32) {
        self.period = tiles.max(3) as i32;
        self.ground_changed();
    }

    /// Le décor a changé : il sera relevé de nouveau.
    pub fn ground_changed(&mut self) {
        self.tiles.clear();
        self.strayed = f32::INFINITY;
    }

    /// Remplit de matière au repos les points de la boîte `low`..`high` que `inside` accepte.
    pub fn fill(&mut self, low: Vec3, high: Vec3, inside: impl Fn(Vec3) -> bool) {
        let step = self.cell / PER_CELL.cbrt();
        let count = ((high - low) / step).round().as_ivec3().max(IVec3::ZERO);
        for z in 0..count.z {
            for y in 0..count.y {
                for x in 0..count.x {
                    let n = self.grains.len() as u32;
                    // Une grille parfaite s'effondrerait couche par couche.
                    let stray = Vec3::new(
                        spread(n, 0.754_877_666),
                        spread(n, 0.569_840_29),
                        spread(n, 0.438_579_02),
                    ) - 0.5;
                    let at = low + (IVec3::new(x, y, z).as_vec3() + 0.5 + stray * 0.4) * step;
                    if inside(at) {
                        self.grains.push(Grain {
                            at,
                            ..Grain::default()
                        });
                    }
                }
            }
        }
    }

    /// Durée d'un pas (s) si rien ne va plus vite que `speed` m/s.
    #[must_use]
    pub fn longest(&self, speed: f32) -> f32 {
        COURANT * self.cell / (self.matter.sound() + speed)
    }

    /// Avance de `dt` secondes. `solids` avance avec la matière ; l'effort qu'elle leur a rendu,
    /// en moyenne, est renvoyé dans le même ordre.
    pub fn advance(&mut self, dt: f32, ground: &Ground<'_>, solids: &mut [Solid]) -> Vec<Push> {
        let mut felt = vec![Push::default(); solids.len()];
        if self.grains.is_empty() || dt <= 0.0 {
            solids.iter_mut().for_each(|s| s.advance(dt));
            return felt;
        }
        // La vitesse change en route : la durée d'un pas est revue souvent.
        let parts = (dt / REVIEW).ceil().max(1.0);
        let part = dt / parts;
        for _ in 0..parts as u32 {
            let pace = solids
                .iter()
                .map(|s| s.velocity.length() + s.spin.length() * s.shape.reach())
                .fold(self.fastest, f32::max);
            let steps = (part / self.longest(pace + self.gravity.length() * part)).ceil();
            let step = part / steps;
            for _ in 0..steps as u32 {
                self.step(step, ground, solids, &mut felt);
                solids.iter_mut().for_each(|s| s.advance(step));
            }
        }
        for push in &mut felt {
            push.force /= dt;
            push.torque /= dt;
        }
        felt
    }

    fn step(&mut self, dt: f32, ground: &Ground<'_>, solids: &[Solid], felt: &mut [Push]) {
        self.steps += 1;
        if self.strayed + self.fastest * 1.5 * dt > 0.8 * self.cell
            || self.count != self.grains.len()
        {
            self.arrange(ground);
        }
        self.gather(dt);
        self.resolve(dt, solids, felt);
        self.fastest = self.scatter(dt);
        self.strayed += self.fastest * dt;
    }

    /// Range les grains par carreau et trouve les carreaux de nœuds dont ils ont besoin.
    fn arrange(&mut self, ground: &Ground<'_>) {
        let scale = 1.0 / self.cell;
        if self.tuning.steady && self.sheared > TURN {
            self.sheared = 0.0;
            self.wander();
        }
        let shift = self.shift;
        if self.period > 0 {
            let long = (self.period * TILE) as f32 * self.cell;
            for g in &mut self.grains {
                // Une demi-cellule d'avance : les carreaux commencent là.
                let from = 0.5 * self.cell - shift.x;
                g.at.x = (g.at.x - from).rem_euclid(long) + from;
            }
        }
        let key = |g: &Grain| {
            ((g.at + shift) * scale - 0.5)
                .floor()
                .as_ivec3()
                .div_euclid(IVec3::splat(TILE))
        };
        let mut slots: HashMap<IVec3, u32> = HashMap::with_capacity(self.batches.len() * 2);
        let mut sizes: Vec<(IVec3, usize)> = Vec::new();
        let homes: Vec<u32> = self
            .grains
            .iter()
            .map(|g| {
                let k = key(g);
                let slot = *slots.entry(k).or_insert_with(|| {
                    sizes.push((k, 0));
                    sizes.len() as u32 - 1
                });
                sizes[slot as usize].1 += 1;
                slot
            })
            .collect();
        // Ordre fixe : le résultat ne dépend que des grains.
        let mut order: Vec<u32> = (0..sizes.len() as u32).collect();
        order.sort_by_key(|s| sizes[*s as usize].0.to_array());
        let mut starts = vec![0; sizes.len()];
        let mut spare = std::mem::take(&mut self.batches);
        let mut from = 0;
        for slot in &order {
            let (key, count) = sizes[*slot as usize];
            starts[*slot as usize] = from;
            let (window, echoes) = spare.pop().map_or_else(
                || (Box::new([Load::default(); WINDOW]), Echoes::default()),
                |b| (b.window, b.echoes),
            );
            self.batches.push(Batch {
                key,
                from,
                to: from + count,
                around: [u32::MAX; 27],
                window,
                echoes,
            });
            from += count;
        }
        let mut sorted = vec![Grain::default(); self.grains.len()];
        for (grain, home) in self.grains.iter().zip(&homes) {
            let start = &mut starts[*home as usize];
            sorted[*start] = *grain;
            *start += 1;
        }
        self.grains = sorted;
        self.link(ground);
        self.strayed = 0.0;
        self.count = self.grains.len();
    }

    /// Déplace la grille, sauf en travers d'un plan de reflet : il doit rester sur des nœuds.
    fn wander(&mut self) {
        self.moves += 1;
        let free = |axis: usize| self.mirror[axis].iter().all(|p| p.is_infinite());
        let draw = |ratio: f64| spread(self.moves, ratio) * self.cell;
        self.shift = Vec3::new(
            if free(0) { draw(0.754_877_666) } else { 0.0 },
            draw(0.569_840_29),
            if free(1) { draw(0.438_579_02) } else { 0.0 },
        );
        for tile in &mut self.tiles {
            tile.ground = None;
        }
    }

    /// Relie paquets et carreaux voisins.
    fn link(&mut self, ground: &Ground<'_>) {
        let mut known: HashMap<IVec3, Tile> = self.tiles.drain(..).map(|t| (t.key, t)).collect();
        // Place de chaque carreau dans `tiles`.
        let mut places: HashMap<IVec3, u32> = HashMap::with_capacity(known.len());
        for (i, batch) in self.batches.iter_mut().enumerate() {
            for n in 0..27 {
                let mut key = batch.key + around(n);
                if self.period > 0 {
                    key.x = key.x.rem_euclid(self.period);
                }
                let at = *places.entry(key).or_insert_with(|| {
                    let mut tile = known.remove(&key).unwrap_or_else(|| Tile {
                        key,
                        around: [u32::MAX; 27],
                        loads: Box::new([Load::default(); NODES]),
                        flows: Box::new([Flow::default(); NODES]),
                        edges: Vec::new(),
                        ghosts: Vec::new(),
                        ground: None,
                        walled: false,
                        felt: Vec::new(),
                    });
                    tile.around = [u32::MAX; 27];
                    self.tiles.push(tile);
                    self.tiles.len() as u32 - 1
                });
                batch.around[n] = at;
                // Vu du carreau, le paquet est de l'autre côté.
                self.tiles[at as usize].around[26 - n] = i as u32;
            }
        }
        // Décor : relevé une fois par carreau.
        let (cell, shift) = (self.cell, self.shift);
        se_core::par_for_each_mut(&mut self.tiles, 8, |_, tile| {
            if tile.ground.is_some() {
                return;
            }
            let mut near = false;
            let mut found = Box::new([Vec4::ZERO; NODES]);
            for (i, slot) in found.iter_mut().enumerate() {
                let p = node(tile.key, i).as_vec3() * cell - shift;
                let gap = ground(p);
                *slot = Vec4::W * gap;
                near |= gap < 1.5 * cell;
                if gap <= 1.5 * cell {
                    let e = 0.25 * cell;
                    let slope = |step: Vec3| ground(p + step) - ground(p - step);
                    let normal =
                        Vec3::new(slope(Vec3::X * e), slope(Vec3::Y * e), slope(Vec3::Z * e));
                    *slot = normal.normalize_or(Vec3::Y).extend(gap);
                }
            }
            if !near {
                found.fill(Vec4::W * (2.0 * cell));
            }
            tile.walled = near;
            tile.ground = Some(found);
        });
        if self.ground_friction.is_none() {
            self.reflect();
        }
    }

    /// Trouve l'image de chaque nœud proche de la paroi, et les paquets qui la touchent.
    fn reflect(&mut self) {
        for batch in &mut self.batches {
            batch.echoes.clear();
        }
        let homes: HashMap<IVec3, u32> = self
            .batches
            .iter()
            .enumerate()
            .map(|(i, b)| (b.key, i as u32))
            .collect();
        for tile in &mut self.tiles {
            tile.edges.clear();
            let Some(ground) = tile.ground.as_ref().filter(|_| tile.walled) else {
                continue;
            };
            for (i, wall) in ground.iter().enumerate() {
                let gap = wall.w / self.cell;
                if gap.abs() >= 1.5 {
                    continue;
                }
                let across = node(tile.key, i).as_vec3() - wall.xyz() * (2.0 * gap);
                let home = across.floor().as_ivec3().div_euclid(IVec3::splat(TILE));
                let mut image = Vec::new();
                for n in 0..27 {
                    let key = home + around(n);
                    let at = across - (key * TILE - 1).as_vec3();
                    if at.min_element() < 0.0 || at.max_element() >= SPAN as f32 {
                        continue;
                    }
                    let mut key = key;
                    if self.period > 0 {
                        key.x = key.x.rem_euclid(self.period);
                    }
                    if let Some(own) = homes.get(&key)
                        && let Some(batch) = self.batches.get_mut(*own as usize)
                    {
                        image.push((*own, batch.echoes.add(at)));
                    }
                }
                tile.edges.push(Edge {
                    slot: i as u32,
                    image,
                });
            }
        }
    }

    /// Ce que le reflet de la matière pose près des parois qui collent.
    fn mirror_edges(&mut self) {
        let batches = &self.batches;
        se_core::par_for_each_mut(&mut self.tiles, 8, |_, tile| {
            tile.ghosts.clear();
            tile.ghosts.extend(tile.edges.iter().map(|edge| {
                let mut sum = Load::default();
                for &(home, own) in &edge.image {
                    if let Some(load) = batches
                        .get(home as usize)
                        .and_then(|b| b.echoes.loads.get(own as usize))
                    {
                        sum.push += load.push;
                        sum.kick += load.kick;
                    }
                }
                sum
            }));
        });
    }

    /// Les grains posent leur élan et leurs efforts.
    fn gather(&mut self, dt: f32) {
        let (grains, matter, cell) = (&self.grains, &self.matter, self.cell);
        let shift = self.shift;
        let scale = 1.0 / cell;
        let volume = self.grain_volume();
        let mass = volume * matter.density;
        let loose = matter.parting().max(LOOSE);
        let calm = DAMPING * matter.density * matter.sound() * cell;
        se_core::par_for_each_mut(&mut self.batches, 4, |_, batch| {
            batch.window.fill(Load::default());
            batch.echoes.loads.fill(Load::default());
            let echoed = !batch.echoes.at.is_empty();
            let corner = batch.key * TILE - 1;
            for g in &grains[batch.from..batch.to] {
                let (first, f, w) = seat((g.at + shift) * scale, corner);
                // Contrainte → impulsion : −dt · volume · 4/dx² · σ.
                let k =
                    -dt * volume * (g.strain.swell - g.strain.packed).exp() * 4.0 * scale * scale;
                let [xx, yy, zz, xy, yz, zx] = g.strain.shear.map(|s| s * k);
                let mut p = matter.pressure(&g.strain);
                if p > 0.0 {
                    p -= calm * (g.spin[0].x + g.spin[1].y + g.spin[2].z);
                }
                let p = p * k;
                // Une colonne par direction : ce que change un pas d'une cellule.
                let lean = g.lean * scale * mass;
                let kick = [
                    Vec4::new(xx - p, xy, zx, lean.x) * cell,
                    Vec4::new(xy, yy - p, yz, lean.y) * cell,
                    Vec4::new(zx, yz, zz - p, lean.z) * cell,
                ];
                let [r0, r1, r2] = g.spin;
                let far = mass * cell;
                let push = [
                    Vec4::new(r0.x, r1.x, r2.x, 0.0) * far,
                    Vec4::new(r0.y, r1.y, r2.y, 0.0) * far,
                    Vec4::new(r0.z, r1.z, r2.z, 0.0) * far,
                ];
                if echoed {
                    let x = (g.at + shift) * scale - corner.as_vec3();
                    let whole = [
                        g.velocity.extend(1.0) * mass,
                        Vec4::W * (g.strain.swell.min(loose) * mass),
                    ];
                    batch.echoes.receive(x, whole, &push, &kick);
                }
                let push0 =
                    g.velocity.extend(1.0) * mass - push[0] * f.x - push[1] * f.y - push[2] * f.z;
                let kick0 = Vec4::W * (g.strain.swell.min(loose) * mass)
                    - kick[0] * f.x
                    - kick[1] * f.y
                    - kick[2] * f.z;
                for (c, wz) in w.iter().enumerate() {
                    let (pz, kz) = (push0 + push[2] * c as f32, kick0 + kick[2] * c as f32);
                    for (b, wy) in w.iter().enumerate() {
                        let share = wz.z * wy.y;
                        let mut py = pz + push[1] * b as f32;
                        let mut ky = kz + kick[1] * b as f32;
                        let from = first + b * SPAN as usize + c * (SPAN * SPAN) as usize;
                        let Some(row) = batch.window.get_mut(from..from + 3) else {
                            continue;
                        };
                        for (load, wx) in row.iter_mut().zip(&w) {
                            let weight = share * wx.x;
                            load.push += py * weight;
                            load.kick += ky * weight;
                            py += push[0];
                            ky += kick[0];
                        }
                    }
                }
            }
        });
    }

    /// Réunit ce que les paquets ont posé sur chaque carreau de nœuds.
    fn collect(&mut self) {
        let batches = &self.batches;
        se_core::par_for_each_mut(&mut self.tiles, 8, |_, tile| {
            let loads = &mut tile.loads;
            loads.fill(Load::default());
            for (n, neighbor) in tile.around.iter().enumerate() {
                let Some(batch) = batches.get(*neighbor as usize) else {
                    continue;
                };
                // Place de ce carreau dans la fenêtre du paquet voisin.
                let shift = around(26 - n) * TILE + 1;
                let low = (-shift).max(IVec3::ZERO);
                let high = (SPAN - shift).min(IVec3::splat(TILE));
                for z in low.z..high.z {
                    for y in low.y..high.y {
                        for x in low.x..high.x {
                            let l = IVec3::new(x, y, z);
                            let from = &batch.window[slot(l + shift)];
                            let to = &mut loads[place(l)];
                            to.push += from.push;
                            to.kick += from.kick;
                        }
                    }
                }
            }
        });
    }

    /// Efforts, pesanteur, décor et solides, nœud par nœud.
    fn resolve(&mut self, dt: f32, solids: &[Solid], felt: &mut [Push]) {
        self.collect();
        if self.ground_friction.is_none() {
            self.mirror_edges();
        }
        let (cell, gravity, shift) = (self.cell, self.gravity, self.shift);
        let ground_friction = self.ground_friction;
        let mirror = self.mirror;
        let full = cell.powi(3) * self.matter.density;
        se_core::par_for_each_mut(&mut self.tiles, 8, |_, tile| {
            tile.felt.clear();
            let origin = tile.key.as_vec3() * (TILE as f32 * cell) - shift;
            let middle = origin + 1.5 * cell;
            let close: Vec<usize> = (0..solids.len())
                .filter(|i| {
                    let s = &solids[*i];
                    s.at.distance(middle) < s.shape.reach() + 3.0 * cell
                })
                .collect();
            let mut edges = tile.edges.iter().zip(&tile.ghosts).peekable();
            for (i, load) in tile.loads.iter().enumerate() {
                let real = load.push.w;
                let mut load = *load;
                let mut pull = gravity * dt * real;
                let edge = edges.next_if(|(edge, _)| edge.slot == i as u32);
                if let Some((_, ghost)) = edge {
                    let back = Vec4::new(-1.0, -1.0, -1.0, 1.0);
                    load.push += ghost.push * back;
                    load.kick += ghost.kick * back;
                    pull -= gravity * dt * ghost.push.w;
                }
                let mass = load.push.w;
                if mass <= 0.0 {
                    tile.flows[i] = Flow::default();
                    continue;
                }
                let old = load.push.xyz() / mass;
                let mut v = old + (load.kick.xyz() + pull) / mass;
                let p = node(tile.key, i).as_vec3() * cell - shift;
                for s in &close {
                    let solid = &solids[*s];
                    let (gap, normal) = solid.meet(p);
                    if gap > 0.0 {
                        continue;
                    }
                    let own = solid.velocity_at(p);
                    let after = own + slide(v - own, normal, solid.friction);
                    let given = (v - after) * real;
                    v = after;
                    tile.felt.push((*s, given, (p - solid.at).cross(given)));
                }
                let mut room = 1.0;
                if let Some(ground) = &tile.ground {
                    let g = ground[i];
                    if edge.is_none() {
                        room = open(g.w / cell);
                    }
                    if let Some(friction) = ground_friction
                        && g.w <= 0.0
                    {
                        v = slide(v, g.xyz(), friction);
                    }
                }
                let [x, z] = mirror;
                for (v, p, [low, high]) in [(&mut v.x, p.x, x), (&mut v.z, p.z, z)] {
                    let far = (p - low).min(high - p) / cell;
                    if far < 1.5 {
                        room *= open(far);
                    }
                    if far < 0.01 {
                        *v = 0.0;
                    }
                }
                tile.flows[i] = Flow {
                    old: old.extend(if room < 0.3 {
                        1.0
                    } else {
                        mass / (full * room)
                    }),
                    new: v.extend(load.kick.w / mass),
                };
            }
        });
        for (solid, force, torque) in self.tiles.iter().flat_map(|t| &t.felt) {
            felt[*solid].force += *force;
            felt[*solid].torque += *torque;
        }
    }

    /// Les grains reprennent leur vitesse et avancent. Renvoie la plus grande vitesse.
    fn scatter(&mut self, dt: f32) -> f32 {
        let (tiles, matter, cell) = (&self.tiles, &self.matter, self.cell);
        let shift = self.shift;
        let scale = 1.0 / cell;
        let Tuning {
            blend,
            evening,
            crowd,
            join,
            steady,
        } = self.tuning;
        let loose = matter.parting().max(LOOSE);
        let toward = |time: f32| 1.0 - (-dt / time).exp();
        let (keep, level, join) = (1.0 - toward(blend), toward(evening), toward(join));
        let fall = (2.0 * self.gravity.length() * cell).sqrt();
        let glued = self.ground_friction.is_none();
        let mut work: Vec<(&Batch, &mut [Grain], [f32; 2])> =
            Vec::with_capacity(self.batches.len());
        let mut rest = &mut self.grains[..];
        for batch in &self.batches {
            let (mine, others) = rest.split_at_mut(batch.to - batch.from);
            rest = others;
            work.push((batch, mine, [0.0; 2]));
        }
        se_core::par_for_each_mut(&mut work, 4, |_, (batch, grains, seen)| {
            let mut window = [Flow::default(); WINDOW];
            for z in 0..SPAN {
                for y in 0..SPAN {
                    for x in 0..SPAN {
                        let l = IVec3::new(x, y, z) - 1;
                        let t = l.div_euclid(IVec3::splat(TILE));
                        let n = (t.x + 1) + (t.y + 1) * 3 + (t.z + 1) * 9;
                        let tile = &tiles[batch.around[n as usize] as usize];
                        window[slot(l + 1)] = tile.flows[place(l - t * TILE)];
                    }
                }
            }
            // Distance au décor de chaque nœud, quand il est près et qu'il colle.
            let near = |t: &u32| tiles[*t as usize].walled;
            let walls = (glued && batch.around.iter().any(near)).then(|| {
                let mut walls = [0.0; WINDOW];
                for (i, gap) in walls.iter_mut().enumerate() {
                    let i = i as i32;
                    let l = IVec3::new(i % SPAN, i / SPAN % SPAN, i / (SPAN * SPAN)) - 1;
                    let t = l.div_euclid(IVec3::splat(TILE));
                    let n = (t.x + 1) + (t.y + 1) * 3 + (t.z + 1) * 9;
                    let ground = &tiles[batch.around[n as usize] as usize].ground;
                    *gap = ground
                        .as_ref()
                        .map_or(2.0 * cell, |g| g[place(l - t * TILE)].w);
                }
                walls
            });
            let corner = batch.key * TILE - 1;
            let (mut top, mut turned) = (0.0f32, 0.0);
            for g in grains.iter_mut() {
                let (first, f, w) = seat((g.at + shift) * scale, corner);
                let (mut old, mut new) = (Vec4::ZERO, Vec4::ZERO);
                let mut turn = [Vec4::ZERO; 3];
                let (mut thick, mut counted) = (0.0, 0.0);
                for (c, wz) in w.iter().enumerate() {
                    let mut plane = Vec4::ZERO;
                    for (b, wy) in w.iter().enumerate() {
                        let from = first + b * SPAN as usize + c * (SPAN * SPAN) as usize;
                        let Some([n0, n1, n2]) = window.get(from..from + 3) else {
                            continue;
                        };
                        let share = wz.z * wy.y;
                        let (v0, v1, v2) = (n0.new * w[0].x, n1.new * w[1].x, n2.new * w[2].x);
                        let line = (v0 + v1 + v2) * share;
                        for (n, w) in [(n0, &w[0]), (n1, &w[1]), (n2, &w[2])] {
                            let counts = (n.old.w * 2.5 - 1.0).clamp(0.0, 1.0) * w.x * share;
                            counted += counts;
                            thick += counts * n.old.w;
                        }
                        let (o0, o1, o2) = (n0.old * w[0].x, n1.old * w[1].x, n2.old * w[2].x);
                        let here = (o0 + o1 + o2) * share;
                        old += here;
                        turn[0] += (v1 + v2 * 2.0) * share;
                        turn[1] += line * b as f32;
                        plane += line;
                    }
                    turn[2] += plane * c as f32;
                    new += plane;
                }
                turn[0] -= new * f.x;
                turn[1] -= new * f.y;
                turn[2] -= new * f.z;
                let [cx, cy, cz] = turn.map(|t| t * (4.0 * scale));
                g.spin = [
                    Vec3::new(cx.x, cy.x, cz.x),
                    Vec3::new(cx.y, cy.y, cz.y),
                    Vec3::new(cx.z, cy.z, cz.z),
                ];
                let before = g.at;
                let own = (g.velocity - old.xyz()) * keep;
                g.velocity = new.xyz() + own;
                g.at += new.xyz() * dt;
                if let Some(walls) = &walls {
                    let (gap, normal) = apart(walls, first, f, &w);
                    // La grille ne tombe pas juste sur la paroi : le grain y rebondit.
                    let gap = gap + (g.at - before).dot(normal);
                    if gap < 0.0 {
                        g.at -= normal * (2.0 * gap);
                    }
                    if gap < cell {
                        // Pincé contre la paroi, un grain gagnerait sans fin de la vitesse propre :
                        // pas plus que celle de la matière autour et d'une chute d'une cellule.
                        let most = new.xyz().length() + fall;
                        g.velocity = new.xyz() + own.clamp_length_max(most);
                    }
                }
                // Densité vue là où est la matière : un bord n'y paraît pas creux.
                let dense = if counted > 1e-3 {
                    thick / counted
                } else {
                    old.w.max(1e-3)
                };
                let join = if steady {
                    join.min(1.0 - (-dt * shear_rate(&g.spin) / SETTLE).exp())
                } else {
                    join
                };
                let volume = g.strain.swell - g.strain.packed;
                let known = dense.ln() + volume;
                if known > crowd {
                    // Trop de matière au même endroit : les grains se repoussent.
                    g.strain.swell -= (known - crowd) * join;
                } else if steady {
                    g.strain.swell -= known * join * counted * counted;
                }
                let shared = g.strain.swell.min(loose);
                g.strain.swell += (new.w - shared) * level;
                if g.strain.swell > 0.0 && dense < FLYING {
                    // En vol, trop loin des autres pour que la grille voie qu'il s'en écarte.
                    g.strain.swell = g.strain.swell.max(-dense.ln());
                }
                // Jamais plus que la dilatation elle-même : un bord ne s'emballe pas.
                let most = Vec3::splat(LOOSE + shared.abs());
                g.lean = (Vec3::new(turn[0].w, turn[1].w, turn[2].w) * 4.0).clamp(-most, most);
                turned += matter.follow(&mut g.strain, &g.spin, dt) * dt;
                if steady {
                    // Coincé entre un pied et le fond, il ne se comprime pas sans fin ; projeté, sa
                    // place, donc ses efforts, ne grandissent pas sans fin.
                    g.strain.swell = g.strain.swell.clamp(-APART, APART);
                }
                top = top
                    .max(new.length_squared())
                    .max(g.velocity.length_squared());
            }
            *seen = [top, turned];
        });
        let turned = work.iter().map(|w| w.2[1]).sum::<f32>();
        let top = work.iter().map(|w| w.2[0]).fold(0.0, f32::max).sqrt();
        self.sheared += turned / self.grains.len() as f32;
        top
    }
}

/// Premier nœud touché par un grain en `x` cellules, dans une fenêtre qui commence à `corner` ; son
/// écart à ce nœud, et les poids.
#[inline]
fn seat(x: Vec3, corner: IVec3) -> (usize, Vec3, [Vec3; 3]) {
    // Décalé pour rester positif : tronquer est bien plus rapide qu'arrondir vers le bas.
    let from = x - corner.as_vec3();
    let base = (from - 0.5).as_ivec3();
    let f = from - base.as_vec3();
    (slot(base), f, weights(f))
}

/// Distance au décor d'un grain et normale, tirées de celles des nœuds autour.
fn apart(walls: &[f32; WINDOW], first: usize, f: Vec3, w: &[Vec3; 3]) -> (f32, Vec3) {
    let slopes = [f - 1.5, 2.0 - 2.0 * f, f - 0.5];
    let (mut gap, mut normal) = (0.0, Vec3::ZERO);
    for c in 0..3 {
        for b in 0..3 {
            for a in 0..3 {
                let at = first + a + b * SPAN as usize + c * (SPAN * SPAN) as usize;
                let far = walls.get(at).copied().unwrap_or(0.0);
                let (x, y, z) = (w[a].x, w[b].y, w[c].z);
                gap += far * x * y * z;
                normal += far
                    * Vec3::new(
                        slopes[a].x * y * z,
                        x * slopes[b].y * z,
                        x * y * slopes[c].z,
                    );
            }
        }
    }
    (gap, normal.normalize_or(Vec3::Y))
}

/// Vitesse le long d'une paroi : rien n'y entre, et le frottement freine.
#[inline]
fn slide(v: Vec3, normal: Vec3, friction: f32) -> Vec3 {
    let into = v.dot(normal);
    if into >= 0.0 {
        return v;
    }
    let along = v - normal * into;
    let speed = along.length();
    if speed <= -friction * into {
        return Vec3::ZERO;
    }
    along * (1.0 + friction * into / speed)
}

/// Part de l'étendue d'un nœud qui est hors du décor, à `gap` cellules de sa surface.
#[inline]
fn open(gap: f32) -> f32 {
    let from = (1.5 - gap.abs()).max(0.0);
    let less = if gap.abs() < 0.5 {
        0.5 - gap.abs() * (0.75 - gap * gap / 3.0)
    } else {
        from * from * from / 6.0
    };
    if gap >= 0.0 { 1.0 - less } else { less }.max(0.02)
}

/// Nœud `i` du carreau `key`.
fn node(key: IVec3, i: usize) -> IVec3 {
    let i = i as i32;
    key * TILE + IVec3::new(i % TILE, i / TILE % TILE, i / (TILE * TILE))
}

/// Place d'un nœud dans son carreau.
#[inline]
fn place(l: IVec3) -> usize {
    (l.x + (l.y + l.z * TILE) * TILE) as usize
}

/// Place d'un nœud dans une fenêtre.
#[inline]
fn slot(l: IVec3) -> usize {
    (l.x + (l.y + l.z * SPAN) * SPAN) as usize
}

/// Suite bien répartie entre 0 et 1.
fn spread(n: u32, ratio: f64) -> f32 {
    (f64::from(n) * ratio).fract() as f32
}
