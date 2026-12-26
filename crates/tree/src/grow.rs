//! Croissance : du sol à la dernière brindille.
//!
//! Feuillus : colonisation de l'espace (Runions, Lane et Prusinkiewicz, 2007). La couronne est
//! remplie de points libres ; chaque bourgeon pousse vers ceux qu'il est le plus près d'atteindre,
//! et ne pousse pas s'il est à l'ombre (carte d'ombre de Palubicki et coauteurs, 2009).
//! Conifères : une couronne de branches par année, qui s'arrêtent quand la place est prise.
//!
//! L'épaisseur suit ce qui est porté (modèle des tubes de Shinozaki, 1964) : la section d'une
//! branche est la somme de celles qu'elle nourrit, à la puissance près qui redonne le diamètre
//! publié du tronc.

use std::collections::HashMap;

use glam::{Quat, Vec3};

use crate::cut::Cut;
use crate::math::{Dice, PI, TAU, across, cos, exp, mix, pow, sin, smooth, unit};
use crate::recipe::{Recipe, Season, TreeError};
use crate::species::{Habit, Leaf, TreeKind};

/// Pas de parent.
pub(crate) const ROOT: u32 = u32::MAX;
/// Hauteur où se mesure un tronc (m).
const BREAST: f32 = 1.3;
/// Neige fraîche tassée sur les branches (kg/m³).
const SNOW_DENSITY: f32 = 150.0;
const GRAVITY: f32 = 9.81;

/// Un point du squelette de l'arbre.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Node {
    /// Place (m), pied de l'arbre à l'origine.
    pub at: Vec3,
    /// Nœud d'où il pousse ; `u32::MAX` pour le pied.
    pub parent: u32,
    /// Rayon du bois (m).
    pub radius: f32,
    /// Fait partie du tronc.
    pub trunk: bool,
    /// Bois mort, sans feuilles.
    pub dead: bool,
    /// Rameaux feuillus qu'il porte.
    pub sprigs: u8,
    /// Bouts de branches nourris par ce nœud.
    pub tips: u32,
}

/// Un arbre qui a fini de pousser.
#[derive(Debug, Clone, PartialEq)]
pub struct Growth {
    /// Recette suivie.
    pub recipe: Recipe,
    /// Espèce.
    pub kind: &'static TreeKind,
    /// Squelette, parents avant enfants.
    pub nodes: Vec<Node>,
    /// Hauteur (m).
    pub height: f32,
    /// Diamètre du tronc à 1,30 m (m).
    pub trunk: f32,
    /// Bas et rayon de la couronne (m).
    pub crown: [f32; 2],
    /// Direction où va le vent dominant.
    pub(crate) downwind: Vec3,
    /// Morceau gardé.
    pub(crate) cut: Cut,
}

/// Contour de la couronne.
struct Envelope {
    base: f32,
    top: f32,
    radius: f32,
    widest: f32,
    cone: bool,
    old: f32,
    wind: f32,
    downwind: Vec3,
    lobes: [f32; 21],
}

impl Envelope {
    fn new(recipe: &Recipe, kind: &TreeKind, height: f32) -> Self {
        let old = kind.maturity(recipe.age);
        let mut dice = Dice::new(recipe.seed, 2);
        let between = |v: [f32; 2]| mix(v[0], v[1], old);
        let from = recipe.wind_from.to_radians();
        let small = smooth(0.0, 4.0, height);
        Self {
            base: height * between(kind.crown_base) * dice.range(0.85, 1.2) * small,
            top: height,
            radius: height * between(kind.crown_radius) * dice.range(0.9, 1.1),
            widest: between(kind.widest),
            cone: kind.habit == Habit::Whorled || (kind.leaf == Leaf::Tuft && old < 0.4),
            old,
            wind: recipe.wind,
            downwind: Vec3::new(-sin(from), 0.0, cos(from)),
            lobes: std::array::from_fn(|_| dice.range(0.52, 1.18)),
        }
    }

    /// Rayon à la hauteur `y`, dans la direction `angle`.
    fn at(&self, y: f32, angle: f32) -> f32 {
        let t = (y - self.base) / (self.top - self.base).max(0.01);
        if !(0.0..=1.0).contains(&t) {
            return 0.0;
        }
        let shape = if self.cone {
            let rise = ((t - self.widest) / (1.0 - self.widest)).clamp(0.0, 1.0);
            // Un vieux conifère ne monte plus : sa cime s'arrondit.
            let round = mix(0.92, 0.66, self.old);
            pow(1.0 - rise, round) * smooth(-0.6, 1.0, t / self.widest.max(0.01))
        } else if t < self.widest {
            mix(0.62, 1.0, sin(t / self.widest * PI * 0.5))
        } else {
            let x = (t - self.widest) / (1.0 - self.widest);
            pow(1.0 - x * x, 0.62)
        };
        let lobe = if self.cone {
            1.0
        } else {
            // Une couronne est faite de grosses masses, pas d'une boule : sept par étage.
            let a = (angle / TAU).rem_euclid(1.0) * 7.0;
            let floor = (t * 3.0 - 0.5).clamp(0.0, 1.999);
            let (i, j) = (a as usize % 7, floor as usize);
            let (k, up) = (a - a.floor(), smooth(0.0, 1.0, floor - floor.floor()));
            let k = smooth(0.0, 1.0, k);
            let ring = |j: usize| mix(self.lobes[j * 7 + i], self.lobes[j * 7 + (i + 1) % 7], k);
            let lobe = mix(ring(j), ring(j + 1), up);
            mix(lobe, 1.0, smooth(0.75, 1.0, t))
        };
        let out = Vec3::new(cos(angle), 0.0, sin(angle));
        let lee = out.dot(self.downwind);
        let swept = 1.0 + self.wind * (0.35 * lee - 0.30);
        self.radius * shape * lobe * swept.max(0.25)
    }
}

type Cell = (i32, i32, i32);

fn cell(p: Vec3, size: f32) -> Cell {
    (
        (p.x / size).floor() as i32,
        (p.y / size).floor() as i32,
        (p.z / size).floor() as i32,
    )
}

/// Ombre jetée par les feuilles, par cases.
struct Shade {
    size: f32,
    cells: HashMap<Cell, f32>,
}

impl Shade {
    /// Une pousse assombrit les cases sous elle, de moins en moins et de plus en plus large.
    fn add(&mut self, p: Vec3) {
        let (x, y, z) = cell(p, self.size);
        for depth in 1..=4i32 {
            let dark = 0.16 / (depth * depth) as f32;
            let spread = depth / 2;
            for dx in -spread..=spread {
                for dz in -spread..=spread {
                    *self.cells.entry((x + dx, y - depth, z + dz)).or_default() += dark;
                }
            }
        }
    }

    fn light(&self, p: Vec3) -> f32 {
        exp(-self
            .cells
            .get(&cell(p, self.size))
            .copied()
            .unwrap_or_default())
    }
}

struct Builder<'a> {
    recipe: &'a Recipe,
    kind: &'static TreeKind,
    height: f32,
    envelope: Envelope,
    nodes: Vec<Node>,
    /// Longueur d'une pousse (m).
    step: f32,
}

impl Builder<'_> {
    fn add(&mut self, at: Vec3, parent: u32, trunk: bool) -> u32 {
        self.nodes.push(Node {
            at,
            parent,
            radius: 0.0,
            trunk,
            dead: false,
            sprigs: 0,
            tips: 0,
        });
        self.nodes.len() as u32 - 1
    }

    /// Le tronc, du pied à `top`. Renvoie ses nœuds.
    fn trunk(&mut self, top: f32, wobble: f32) -> Vec<u32> {
        let mut dice = Dice::new(self.recipe.seed, 3);
        let steps = ((top / self.step).ceil() as usize).max(3);
        let rise = top / steps as f32;
        let mut nodes = vec![self.add(Vec3::ZERO, ROOT, true)];
        let (mut drift, mut at) = (Vec3::ZERO, Vec3::ZERO);
        for _ in 0..steps {
            let push = Vec3::new(dice.around(), 0.0, dice.around());
            // Le tronc cherche toujours à revenir au-dessus de son pied.
            let home = Vec3::new(-at.x, 0.0, -at.z) * (0.12 / self.height.max(1.0));
            drift = (drift * 0.82 + push * wobble + home).clamp_length_max(0.35);
            at += Vec3::new(drift.x * rise, rise, drift.z * rise);
            let parent = nodes[nodes.len() - 1];
            nodes.push(self.add(at, parent, true));
        }
        nodes
    }

    fn broad(&mut self) {
        let kind = self.kind;
        let old = self.envelope.old;
        let leader = mix(kind.leader.max(0.7), kind.leader, old);
        let top = (self.height * leader).max(self.envelope.base + self.step);
        let trunk = self.trunk(top, 0.05 + 0.07 * old);
        let mut dice = Dice::new(self.recipe.seed, 4);
        let step = self.step;
        // Place libre : des points répartis dans la couronne, plus serrés vers le dehors.
        let (base, high) = (self.envelope.base, self.envelope.top);
        let wide = self.envelope.radius * 1.2 * (1.0 + 0.35 * self.recipe.wind);
        let volume = 4.0 * wide * wide * (high - base);
        let spacing = step * 1.55;
        let tries = (volume / (spacing * spacing * spacing) * 1.25).clamp(600.0, 60_000.0) as usize;
        let mut free: Vec<Vec3> = Vec::with_capacity(tries / 2);
        for _ in 0..tries {
            let (x, z) = (dice.range(-wide, wide), dice.range(-wide, wide));
            let y = dice.range(base, high);
            let keep = dice.next();
            let out = (x * x + z * z).sqrt();
            let reach = self.envelope.at(y, libm::atan2f(z, x));
            if out < reach && keep < mix(0.35, 1.0, smooth(0.2, 0.8, out / reach)) {
                free.push(Vec3::new(x, y, z));
            }
        }
        let (reach, kill) = (step * 8.0, step * 1.6);
        let mut grid: HashMap<Cell, Vec<u32>> = HashMap::new();
        for (i, p) in free.iter().enumerate() {
            grid.entry(cell(*p, reach)).or_default().push(i as u32);
        }
        // Bourgeon le plus proche de chaque point, et sa distance au carré.
        let mut nearest: Vec<(u32, f32)> = vec![(ROOT, reach * reach); free.len()];
        let mut taken = vec![false; free.len()];
        let mut shade = Shade {
            size: step * 2.5,
            cells: HashMap::new(),
        };
        let mut closed = vec![false; self.nodes.len()];
        for &n in &trunk {
            // Toutes les pousses du tronc ne donnent pas une grosse branche.
            let above = self.nodes[n as usize].at.y >= base;
            closed[n as usize] = !above || dice.next() > 0.34;
        }
        if let Some(last) = trunk.last() {
            closed[*last as usize] = false;
        }
        let mut kids = vec![0u8; self.nodes.len()];
        let mut fresh: Vec<u32> = trunk;
        for _ in 0..220 {
            for &n in &fresh {
                let at = self.nodes[n as usize].at;
                let open = !closed[n as usize];
                let (cx, cy, cz) = cell(at, reach);
                for dx in -1..=1 {
                    for dy in -1..=1 {
                        for dz in -1..=1 {
                            let Some(points) = grid.get_mut(&(cx + dx, cy + dy, cz + dz)) else {
                                continue;
                            };
                            points.retain(|&i| {
                                let i = i as usize;
                                let d = free[i].distance_squared(at);
                                if d < kill * kill {
                                    taken[i] = true;
                                } else if open && d < nearest[i].1 {
                                    nearest[i] = (n, d);
                                }
                                !taken[i]
                            });
                        }
                    }
                }
            }
            let mut pull = vec![(Vec3::ZERO, 0u32); self.nodes.len()];
            for (i, &(n, _)) in nearest.iter().enumerate() {
                if taken[i] || n == ROOT || closed[n as usize] {
                    continue;
                }
                let at = self.nodes[n as usize].at;
                let p = &mut pull[n as usize];
                p.0 += unit(free[i] - at, Vec3::Y);
                p.1 += 1;
            }
            fresh = Vec::new();
            for n in 0..pull.len() {
                let (sum, count) = pull[n];
                if count == 0 {
                    continue;
                }
                let node = self.nodes[n];
                if shade.light(node.at) < 0.30 || kids[n] >= 3 {
                    closed[n] = true;
                    // Ses points iront à un autre bourgeon.
                    continue;
                }
                let before = match node.parent {
                    ROOT => Vec3::Y,
                    p => unit(node.at - self.nodes[p as usize].at, Vec3::Y),
                };
                let mut way = unit(sum, Vec3::Y);
                if node.trunk && (n + 1 < self.nodes.len() && self.nodes[n + 1].trunk) {
                    let flat = unit(Vec3::new(way.x, 0.0, way.z), Vec3::X);
                    let angle = kind.branch_angle.to_radians() * mix(1.1, 0.75, node.at.y / high);
                    way = unit(way * 0.4 + flat * sin(angle) + Vec3::Y * cos(angle), way);
                } else {
                    way = unit(way + before * 0.55, way);
                }
                let far = Vec3::new(node.at.x, 0.0, node.at.z).length() / self.envelope.radius;
                let bend = kind.tip * smooth(0.35, 1.0, far);
                let sweep = self.envelope.downwind * (0.45 * self.recipe.wind);
                let shake = dice.direction() * 0.16;
                way = unit(way + Vec3::Y * bend + sweep + shake, way);
                let at = node.at + way * step;
                // Deux points opposés tireraient le bourgeon sur place, encore et encore.
                let stuck =
                    self.nodes[n + 1..].iter().rev().take(400).any(|k| {
                        k.parent == n as u32 && k.at.distance_squared(at) < step * step * 0.2
                    });
                if stuck || at.y < 0.4 * step {
                    closed[n] = true;
                    continue;
                }
                let new = self.add(at, n as u32, false);
                kids[n] += 1;
                kids.push(0);
                closed.push(false);
                shade.add(at);
                fresh.push(new);
            }
            if fresh.is_empty() {
                // Un point gardé par un bourgeon à l'ombre reste vide.
                let mut moved = false;
                for (i, near) in nearest.iter_mut().enumerate() {
                    if !taken[i] && near.0 != ROOT && closed[near.0 as usize] {
                        *near = (ROOT, 0.0);
                        moved = true;
                    }
                }
                if !moved {
                    break;
                }
            }
            if self.nodes.len() > 24_000 {
                break;
            }
        }
        if kind.tip < -0.3 {
            self.hang(&mut dice);
        }
        self.settle();
        self.weigh();
        let few = 6;
        // Les pousses d'un petit arbre sont plus courtes que ses rameaux : une sur quelques-unes
        // en porte un.
        let share = pow(step / kind.sprig * 1.9, 1.4).clamp(0.12, 1.0);
        for node in &mut self.nodes {
            if !node.trunk && node.tips <= few && dice.next() < share {
                node.sprigs = 1 + u8::from(node.tips <= 2);
            }
        }
    }

    /// Adoucit les zigzags et amène la cime à la hauteur voulue.
    fn settle(&mut self) {
        for _ in 0..2 {
            let mut kids = vec![(Vec3::ZERO, 0.0f32); self.nodes.len()];
            for node in &self.nodes {
                if node.parent != ROOT {
                    let k = &mut kids[node.parent as usize];
                    k.0 += node.at;
                    k.1 += 1.0;
                }
            }
            let before: Vec<Vec3> = self.nodes.iter().map(|n| n.at).collect();
            for (n, node) in self.nodes.iter_mut().enumerate().skip(1) {
                if kids[n].1 > 0.0 {
                    let middle = (before[node.parent as usize] + kids[n].0 / kids[n].1) * 0.5;
                    node.at = node.at.lerp(middle, 0.45);
                }
            }
        }
        // Le dernier rameau dépasse un peu le dernier nœud.
        let top = self.nodes.iter().map(|n| n.at.y).fold(0.1, f32::max);
        let wanted = (self.height - self.kind.sprig * 0.6).max(self.height * 0.8);
        for node in &mut self.nodes {
            node.at.y *= wanted / top;
        }
    }

    /// Longs rameaux souples qui pendent au bout des branches (bouleau).
    fn hang(&mut self, dice: &mut Dice) {
        self.weigh();
        let tips: Vec<u32> = (0..self.nodes.len() as u32)
            .filter(|&n| !self.nodes[n as usize].trunk && self.nodes[n as usize].tips <= 2)
            .collect();
        for n in tips {
            if dice.next() > 0.45 {
                continue;
            }
            let start = self.nodes[n as usize];
            let mut way = dice.direction();
            way.y = way.y.abs() * 0.2;
            let length = dice.range(0.4, 1.7) * smooth(3.0, 14.0, self.height);
            let steps = (length / self.step).ceil() as usize;
            let (mut at, mut parent) = (start.at, n);
            for _ in 0..steps {
                way = unit(
                    way * 0.55 + Vec3::NEG_Y * 0.6 + dice.direction() * 0.08,
                    way,
                );
                at += way * (length / steps as f32);
                if at.y < 1.2 {
                    break;
                }
                parent = self.add(at, parent, false);
            }
        }
    }

    fn whorled(&mut self) {
        let kind = self.kind;
        let old = self.envelope.old;
        let trunk = self.trunk(self.height, 0.012);
        let mut dice = Dice::new(self.recipe.seed, 5);
        let years = self.recipe.age.clamp(7.0, 62.0);
        let gap = (self.height / years).max(0.22);
        let mut room: HashMap<Cell, u8> = HashMap::new();
        let size = self.step * 0.75;
        let mut y = self.envelope.base.max(self.height * 0.02) + gap * dice.next();
        let mut round = 0.0;
        while y < self.height - gap * 0.35 {
            let count = 4 + (dice.next() * 2.6) as usize;
            // Entre deux couronnes de l'année poussent des branches plus courtes.
            for (part, lift, share) in [(0, 0.0, 1.0), (1, 0.45, 0.62)] {
                round += 2.4 + dice.next();
                for k in 0..count {
                    let height = y + gap * (lift + 0.25 * dice.next());
                    if height >= self.height - 0.05 {
                        continue;
                    }
                    let angle = round + (k as f32 + 0.35 * dice.around()) * TAU / count as f32;
                    let reach = self.envelope.at(height, angle);
                    let length = reach * share * dice.range(0.80, 1.12);
                    if length < 0.12 || (part == 1 && dice.next() < 0.25) {
                        continue;
                    }
                    self.bough(&trunk, height, angle, length, &mut dice, (&mut room, size));
                }
            }
            // Les couronnes se serrent quand l'arbre vieillit et pousse moins vite.
            y += gap * dice.range(0.85, 1.15) * mix(1.0, 0.75, old * y / self.height);
        }
        self.weigh();
        for node in &mut self.nodes {
            node.sprigs = u8::from(!node.trunk && node.sprigs > 0);
        }
        // La flèche.
        if let Some(last) = trunk.last() {
            self.nodes[*last as usize].sprigs = 1;
            if kind.leaf != Leaf::Frond {
                self.nodes[trunk[trunk.len() - 2] as usize].sprigs = 1;
            }
        }
    }

    /// Une branche de conifère et ses rameaux de côté.
    fn bough(
        &mut self,
        trunk: &[u32],
        height: f32,
        angle: f32,
        length: f32,
        dice: &mut Dice,
        (room, size): (&mut HashMap<Cell, u8>, f32),
    ) {
        let kind = self.kind;
        let up = (height / self.height).clamp(0.0, 1.0);
        let slot = ((up * (trunk.len() - 1) as f32) as usize).min(trunk.len() - 1);
        let root = trunk[slot];
        let out = Vec3::new(cos(angle), 0.0, sin(angle));
        // Dressées près de la flèche, elles s'abaissent sous leur poids en vieillissant.
        let lean = mix(kind.branch_angle + 6.0, 38.0, smooth(0.55, 1.0, up)).to_radians();
        let mut way = out * sin(lean) + Vec3::Y * cos(lean);
        let step = self.step * 0.8;
        let steps = ((length / step).round() as usize).max(1);
        let rise = length / steps as f32;
        let mut at = self.nodes[root as usize].at;
        at.y = height;
        let mut parent = root;
        for i in 0..steps {
            let t = (i + 1) as f32 / steps as f32;
            let sag = if kind.tip > 0.1 {
                -0.16 * (1.0 - t)
            } else {
                -0.03
            };
            let sweep = self.envelope.downwind * (0.12 * self.recipe.wind);
            way = unit(
                way + Vec3::Y * (sag * (1.0 - up) + kind.tip * t * 0.55)
                    + sweep
                    + dice.direction() * 0.05,
                way,
            );
            at += way * rise;
            let busy = room.entry(cell(at, size)).or_default();
            // La place est prise par les branches du dessus ou d'à côté.
            if *busy >= 5 {
                break;
            }
            *busy += 1;
            parent = self.add(at, parent, false);
            let inner = t * length;
            let leafy = inner > length * mix(0.12, 0.30, 1.0 - up);
            self.nodes[parent as usize].sprigs = u8::from(leafy);
            if !leafy || length < 0.5 {
                continue;
            }
            let side = unit(way.cross(Vec3::Y), across(way));
            for hand in [-1.0, 1.0] {
                let long =
                    ((length - inner) * 0.52 + 0.22).min(length * 0.42) * dice.range(0.75, 1.1);
                let mut branch = unit(
                    way * 0.62 + side * (hand * 0.8) + Vec3::Y * dice.range(-0.12, 0.05),
                    side,
                );
                let pieces = ((long / step).round() as usize).max(1);
                let mut from = parent;
                let mut p = at;
                for _ in 0..pieces {
                    branch = unit(branch + way * 0.10 - Vec3::Y * 0.05, branch);
                    p += branch * (long / pieces as f32);
                    let busy = room.entry(cell(p, size)).or_default();
                    if *busy >= 5 {
                        break;
                    }
                    *busy += 1;
                    from = self.add(p, from, false);
                    self.nodes[from as usize].sprigs = 1;
                }
            }
        }
    }

    fn palm(&mut self) {
        // Le stipe s'arrête où sortent les palmes ; elles font le reste de la hauteur.
        let top = (self.height - 1.6).max(self.height * 0.5);
        let mut dice = Dice::new(self.recipe.seed, 6);
        let trunk = self.trunk(top, 0.02);
        let lean = dice.range(0.02, 0.11);
        let angle = dice.next() * TAU;
        for &n in &trunk {
            let node = &mut self.nodes[n as usize];
            let t = node.at.y / top;
            // Il part penché puis se redresse vers la lumière.
            let away = lean * top * sin(t * PI * 0.5);
            node.at.x += cos(angle) * away;
            node.at.z += sin(angle) * away;
        }
        self.weigh();
        if let Some(last) = trunk.last() {
            self.nodes[*last as usize].sprigs = 1;
        }
    }

    /// Compte les bouts de branches portés par chaque nœud.
    fn weigh(&mut self) {
        let mut tips = vec![0u32; self.nodes.len()];
        for n in (0..self.nodes.len()).rev() {
            tips[n] = tips[n].max(1);
            self.nodes[n].tips = tips[n];
            let parent = self.nodes[n].parent;
            if parent != ROOT {
                tips[parent as usize] += tips[n];
            }
        }
    }

    /// Épaisseurs : `r ∝ bouts^(1/n)`, avec l'exposant qui redonne le tronc publié.
    fn thicken(&mut self, trunk: f32) {
        let foot = self
            .nodes
            .iter()
            .filter(|n| n.trunk && n.at.y <= BREAST.min(self.height * 0.3))
            .map(|n| n.tips)
            .min()
            .unwrap_or(1)
            .max(2) as f32;
        let thick = trunk * 0.5;
        if self.kind.habit == Habit::Palm {
            for node in &mut self.nodes {
                // Un palmier ne grossit pas avec l'âge : renflé au pied, puis presque droit.
                let t = node.at.y / self.height;
                node.radius = thick * (0.92 + 0.55 * exp(-t * self.height * 1.1) - 0.18 * t);
            }
            return;
        }
        let tip = (thick * 0.16).min(0.0035);
        let power = (libm::logf(thick / tip) / libm::logf(foot)).clamp(0.30, 0.62);
        let tip = thick / pow(foot, power);
        let whorled = self.kind.habit == Habit::Whorled;
        let breast = BREAST.min(self.height * 0.3);
        let flare = |y: f32| 1.0 + 0.55 * exp(-y / (thick * 2.2 + 0.05));
        for n in 0..self.nodes.len() {
            let node = self.nodes[n];
            let mut radius = tip * pow(node.tips as f32, power);
            if node.trunk && whorled {
                // Tronc d'un conifère : un cône presque droit au-dessus de l'empattement.
                let t = ((node.at.y - BREAST) / (self.height - BREAST).max(0.1)).clamp(0.0, 1.0);
                radius = (thick * pow(1.0 - t, 0.82)).max(thick.min(0.006));
            }
            if node.trunk {
                // Empattement des racines ; à 1,30 m, le tronc a le diamètre publié.
                radius *= flare(node.at.y) / flare(breast);
            }
            if node.parent != ROOT {
                radius = radius.min(self.nodes[node.parent as usize].radius);
            }
            self.nodes[n].radius = radius;
        }
        // Les conifères ont de fines branches sur un gros tronc.
        if whorled {
            for node in &mut self.nodes {
                if !node.trunk {
                    node.radius = (0.0032 * pow(node.tips as f32, 0.52)).min(thick * 0.35);
                }
            }
        }
    }

    /// Bois mort d'un arbre malade ou vieux, et feuilles perdues.
    fn ail(&mut self) {
        let mut dice = Dice::new(self.recipe.seed, 7);
        let ill = 1.0 - self.recipe.health;
        let lost = ill + 0.05 * self.envelope.old;
        for n in 0..self.nodes.len() {
            let node = self.nodes[n];
            let roll = dice.next();
            if node.trunk {
                self.nodes[n].dead = ill > 0.97;
                continue;
            }
            let parent = self.nodes[node.parent as usize];
            // Un arbre dépérit par la cime et par bouts entiers.
            let high = 0.5 + node.at.y / self.height;
            let starts = parent.trunk || parent.tips > node.tips * 2;
            let dies = ill > 0.97 || (starts && roll < lost * lost * high * 0.9);
            self.nodes[n].dead = (parent.dead && !parent.trunk) || dies;
            if self.nodes[n].dead || dice.next() < ill * 0.6 {
                self.nodes[n].sprigs = 0;
            }
        }
    }

    /// Penche l'arbre sous le vent dominant, puis plie les branches sous le poids de la neige.
    fn bend(&mut self) {
        let count = self.nodes.len();
        let snowy = self.recipe.snow / 100.0;
        // Neige portée par chaque nœud (kg), et son moment par rapport à l'origine.
        let mut load = vec![(0.0f32, Vec3::ZERO); count];
        if snowy > 0.0 {
            for n in 0..count {
                let node = self.nodes[n];
                if node.trunk && self.kind.habit != Habit::Palm {
                    continue;
                }
                let leaves = f32::from(node.sprigs) * self.kind.sprig * self.kind.sprig;
                let holds = if self.kind.evergreen || self.recipe.season == Season::Summer {
                    0.34
                } else {
                    0.03
                };
                let wood = 2.0 * node.radius * self.step;
                let kept = snowy.min(0.35);
                let mass = (leaves * holds + wood) * kept * SNOW_DENSITY;
                load[n] = (mass, node.at * mass);
            }
            for n in (1..count).rev() {
                let (mass, moment) = load[n];
                let parent = &mut load[self.nodes[n].parent as usize];
                parent.0 += mass;
                parent.1 += moment;
            }
        }
        let lean = 0.52 * self.recipe.wind;
        if snowy <= 0.0 && lean <= 0.0 {
            return;
        }
        let tilt = across_of(self.envelope.downwind);
        let mut turns = vec![Quat::IDENTITY; count];
        let mut drop = vec![0.0f32; count];
        let before: Vec<Vec3> = self.nodes.iter().map(|n| n.at).collect();
        for n in 1..count {
            let node = self.nodes[n];
            let parent = node.parent as usize;
            let mut rotation = turns[parent];
            let along = before[n] - before[parent];
            let length = along.length();
            if node.trunk {
                // Courbé dès le jeune âge, il se redresse vers la cime.
                let t = before[n].y / self.height;
                let share = length / self.height * 2.4 * (1.0 - 1.15 * t);
                rotation = quat(tilt, lean * share) * rotation;
            } else if load[n].0 > 0.0 {
                let (mass, moment) = load[n];
                let arm = moment / mass - before[n];
                let flat = Vec3::new(arm.x, 0.0, arm.z);
                let r = node.radius.max(0.0015);
                let inertia = PI * r * r * r * r / 4.0;
                let torque = mass * GRAVITY * flat.length();
                let curve = torque / (self.kind.stiffness * 1e9 * inertia) * length;
                // Une branche chargée finit par pendre, elle ne s'enroule pas.
                let angle = (curve * 0.5).min(0.12).min((0.42 - drop[parent]).max(0.0));
                drop[n] = drop[parent] + angle;
                let axis = unit(flat.cross(Vec3::NEG_Y), Vec3::ZERO);
                rotation = quat(axis, angle) * rotation;
            } else {
                drop[n] = drop[parent];
            }
            turns[n] = rotation;
            self.nodes[n].at = self.nodes[parent].at + rotation * along;
        }
    }
}

fn quat(axis: Vec3, angle: f32) -> Quat {
    let v = axis * sin(angle * 0.5);
    Quat::from_xyzw(v.x, v.y, v.z, cos(angle * 0.5))
}

/// Axe horizontal autour duquel un arbre poussé vers `way` se penche.
fn across_of(way: Vec3) -> Vec3 {
    unit(Vec3::Y.cross(way), Vec3::X)
}

impl Recipe {
    /// Fait pousser l'arbre.
    ///
    /// # Errors
    /// Espèce inconnue ou valeur hors limites.
    pub fn grow(&self) -> Result<Growth, TreeError> {
        self.validate()?;
        let kind = self.kind()?;
        let (height, trunk) = self.stature()?;
        let envelope = Envelope::new(self, kind, height);
        let crown = [envelope.base, envelope.radius];
        let downwind = envelope.downwind;
        let mut builder = Builder {
            recipe: self,
            kind,
            height,
            envelope,
            nodes: Vec::new(),
            step: (height / 68.0).clamp(0.07, 0.40),
        };
        match kind.habit {
            Habit::Broad => builder.broad(),
            Habit::Whorled => builder.whorled(),
            Habit::Palm => builder.palm(),
        }
        builder.thicken(trunk);
        builder.ail();
        builder.bend();
        Ok(Growth {
            recipe: self.clone(),
            kind,
            nodes: builder.nodes,
            height,
            trunk,
            crown,
            downwind,
            cut: Cut::default(),
        })
    }
}
