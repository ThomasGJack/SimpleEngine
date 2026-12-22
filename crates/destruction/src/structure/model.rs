//! Calcul d'un bâtiment : chaque cellule est un bloc rigide relié à ses voisines par la
//! raideur réelle de la matière qui les sépare (modèle corps rigides et ressorts de Kawai,
//! 1978). Une poutre découpée ainsi suit la théorie des poutres : les moments aux joints sont
//! exacts quand l'équilibre suffit à les donner.
//!
//! Une section qui plie (métal, béton armé, appui simplement posé) garde son moment et tourne
//! (rotule plastique, méthode sécante) ; une section fragile cède, et l'effort se reporte
//! sur le reste au calcul suivant.

use std::collections::HashMap;
use std::sync::Arc;

use glam::DVec3;

use super::law::{Capacity, Demand, Forces, Law, Mode, Section};
use super::matrix::{Block, Factor, Six, Stiffness, ZERO};
use super::shape::{Block3, Contact, Part, Plane, contact, plane_between};

/// Dépassement d'un appui perdu d'un coup : la structure part de l'ancien équilibre et va
/// presque aussi loin de l'autre côté du nouveau (2 sans amortissement ; ici 5 %, soit 0,85).
const OVERSHOOT: f64 = 0.85;
/// Une rotule s'ajuste jusqu'à ce que son moment soit juste à 1 % près.
const YIELD: f64 = 1.01;
/// Raideur gardée au moins par une rotule.
const SOFTEST: f64 = 1e-5;
/// Au-delà de tant de fois ce qu'il peut retenir, un élément posé bascule de son appui.
const TIPPED: f64 = 1.5;
/// Compression (N) sous laquelle un appui posé ne touche plus.
const LIFTED: f64 = 1.0;
/// Au-delà de ce déplacement (m), ce qui ne tient que par des rotules est tombé.
const FALLEN: f64 = 0.4;

/// Une cellule du bâtiment.
#[derive(Debug, Clone, PartialEq)]
pub struct Cell {
    /// Élément.
    pub part: usize,
    /// Rang dans l'élément.
    pub index: usize,
    /// Centre (monde).
    pub center: DVec3,
    /// Masse, charge répartie comprise (kg).
    pub mass: f64,
}

/// Joint entre deux cellules, ou entre une cellule et le décor.
#[derive(Debug, Clone, PartialEq)]
pub struct Link {
    /// Première cellule.
    pub a: usize,
    /// Seconde ; `None` : le décor fixe.
    pub b: Option<usize>,
    /// Centre du joint (monde).
    pub point: DVec3,
    /// Normale, puis axes de la section.
    pub frame: [DVec3; 3],
    /// Côtés de la section (m).
    pub size: [f64; 2],
    /// Raideurs : normale, deux cisaillements, torsion, deux flexions.
    stiffness: [f64; 6],
    caps: Vec<(Capacity, Arc<Law>)>,
    /// Dans un même élément.
    pub inner: bool,
    /// Appui posé qu'un souffle trop bref n'a pas le temps de faire glisser ni décoller.
    held: bool,
    /// Part de raideur gardée en flexion et en cisaillement (rotule, glissement).
    pub soft: [f64; 2],
    /// Les mêmes au dernier équilibre trouvé.
    kept: [f64; 2],
    /// Rotation et pli de l'équilibre en cours de recherche.
    trial: (f64, DVec3),
    /// Rotation plastique (rad).
    pub turn: f64,
    /// La même, en vecteur (monde) : de combien `b` a tourné par rapport à `a`.
    pub bend: DVec3,
    /// Rompu.
    pub broken: bool,
    /// Efforts au dernier calcul.
    pub forces: Forces,
    /// Taux d'emploi au dernier calcul.
    pub demand: Demand,
}

/// Résultat d'un pas de calcul.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// Tout tient.
    Stable,
    /// Des rotules s'ajustent encore : rappeler.
    Busy,
    /// Joints qui viennent de céder.
    Broke(Vec<(usize, Mode)>),
}

/// Bâtiment : ensemble d'éléments qui se touchent.
#[derive(Debug, Clone, Default)]
pub struct Building {
    /// Cellules.
    pub cells: Vec<Cell>,
    /// Joints.
    pub links: Vec<Link>,
    /// Première cellule de chaque élément.
    pub first: Vec<usize>,
    /// Déplacements au dernier calcul.
    pub moves: Vec<Six>,
    loads: Vec<Six>,
    factor: Option<Factor>,
    /// Efforts d'avant la dernière rupture.
    before: Option<Vec<Option<Forces>>>,
    settled: bool,
    softened: u32,
    /// Pendant un souffle : ce que l'inertie de chaque cellule oppose au mouvement (N/m), et
    /// d'où elle part.
    braced: Option<Vec<(f64, DVec3)>>,
}

fn series(a: f64, b: f64) -> f64 {
    let s = a + b;
    if s > 0.0 { 1.0 / s } else { 0.0 }
}

/// Raideurs d'un joint : deux moitiés de cellule en série.
fn stiffness(section: &[Section; 2], laws: [&Law; 2], length: [f64; 2], plate: bool) -> [f64; 6] {
    let half = |f: &dyn Fn(&Section, &Law) -> f64| {
        let c = |k: usize| length[k].max(0.01) / f(&section[k], laws[k]);
        series(c(0), c(1))
    };
    // Une dalle partage sa torsion entre ses deux directions.
    let twist = if plate { 0.5 } else { 1.0 };
    [
        half(&|s, l| l.young * s.area()),
        half(&|s, l| l.rigidity() * s.area() / 1.2),
        half(&|s, l| l.rigidity() * s.area() / 1.2),
        half(&|s, l| l.rigidity() * s.torsion() * twist),
        half(&|s, l| l.young * s.inertia().1),
        half(&|s, l| l.young * s.inertia().0),
    ]
}

/// Section offerte par `part` sur une surface de contact : la sienne si la surface couvre le
/// bout d'une barre creuse, le rectangle de contact sinon.
fn offered(part: &Part, plane: &Plane, c: &Contact) -> (Section, bool) {
    let axis = (0..3)
        .max_by(|i, j| {
            let f = |k: usize| part.block.turn.col(k).dot(plane.normal).abs();
            f(*i).total_cmp(&f(*j)).then(j.cmp(i))
        })
        .unwrap_or(0);
    let along = axis == part.long_axis();
    let mut section = Section::full(c.size[0], c.size[1]);
    let own = part.section(axis);
    if along && own.wall.is_some() && section.area() > 0.9 * own.u * own.v {
        section.wall = own.wall;
    }
    (section, along)
}

fn min_some(a: Option<f64>, b: Option<f64>) -> Option<f64> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

fn capacity(part: &Part, section: Section, along: bool, share: f64) -> Capacity {
    Capacity {
        section,
        strength: part.strength * share,
        rebar: part.rebar,
        joint: part.joint,
        resting: false,
        along_grain: along,
        length: 0.0,
    }
}

impl Building {
    /// Assemble les éléments `parts` posés sur les boîtes fixes `decor`. `ground` : `true` si
    /// le point donné, sous une cellule, repose sur un autre décor (terrain).
    #[must_use]
    pub fn new(parts: &[Part], decor: &[Block3], ground: &dyn Fn(DVec3) -> bool) -> Self {
        let mut out = Self::default();
        for (p, part) in parts.iter().enumerate() {
            out.first.push(out.cells.len());
            let n = part.cells();
            let mass = (part.mass() + part.load) / n as f64;
            for index in 0..n {
                out.cells.push(Cell {
                    part: p,
                    index,
                    center: part.cell(index).center,
                    mass: mass * part.share_of(index),
                });
            }
            out.inner_links(part, p);
        }
        for a in 0..parts.len() {
            for b in a + 1..parts.len() {
                out.join(parts, a, b);
            }
            out.support(&parts[a], a, decor, ground);
        }
        out.loads = vec![[0.0; 6]; out.cells.len()];
        out.moves = vec![[0.0; 6]; out.cells.len()];
        out
    }

    fn push(&mut self, mut link: Link) {
        // Une cellule presque vide ne tient plus rien.
        if link.caps.iter().all(|(c, _)| c.strength > 0.0) {
            link.broken = false;
            self.links.push(link);
        }
    }

    fn inner_links(&mut self, part: &Part, p: usize) {
        let grid = part.grid();
        let plate = grid.iter().filter(|n| **n > 1).count() > 1;
        for index in 0..part.cells() {
            for axis in 0..3 {
                let Some(next) = part.next(index, axis) else {
                    continue;
                };
                let (one, two) = (part.cell(index), part.cell(next));
                let section = part.section(axis);
                let share = standing(part.share_of(index)).min(standing(part.share_of(next)));
                let mut cap = capacity(part, section, axis == part.long_axis(), share);
                cap.length = 2.0 * part.block.half[axis];
                let half = one.half[axis];
                self.push(Link {
                    a: self.first[p] + index,
                    b: Some(self.first[p] + next),
                    point: (one.center + two.center) * 0.5,
                    frame: [
                        part.block.turn.col(axis),
                        part.block.turn.col((axis + 1) % 3),
                        part.block.turn.col((axis + 2) % 3),
                    ],
                    size: [section.u, section.v],
                    stiffness: stiffness(
                        &[section; 2],
                        [&part.law, &part.law],
                        [half, half],
                        plate,
                    ),
                    caps: vec![(cap, part.law.clone())],
                    inner: true,
                    held: false,
                    soft: [1.0; 2],
                    kept: [1.0; 2],
                    trial: (0.0, DVec3::ZERO),
                    turn: 0.0,
                    bend: DVec3::ZERO,
                    broken: false,
                    forces: Forces::default(),
                    demand: Demand::default(),
                });
            }
        }
    }

    fn join(&mut self, parts: &[Part], a: usize, b: usize) {
        let (pa, pb) = (&parts[a], &parts[b]);
        let Some(plane) = plane_between(&pa.block, &pb.block) else {
            return;
        };
        for i in 0..pa.cells() {
            let ca = pa.cell(i);
            for j in 0..pb.cells() {
                let cb = pb.cell(j);
                let Some(c) = contact(&ca, &cb, &plane) else {
                    continue;
                };
                // Un élément posé porte par-dessous : contre ses voisins de côté, il a du jeu.
                let resting = pa.resting || pb.resting;
                if resting && plane.normal.y.abs() < 0.5 {
                    continue;
                }
                let share = standing(pa.share_of(i)).min(standing(pb.share_of(j)));
                let (sa, along_a) = offered(pa, &plane, &c);
                let (sb, along_b) = offered(pb, &plane, &c);
                let mut caps = [
                    capacity(pa, sa, along_a, share),
                    capacity(pb, sb, along_b, share),
                ];
                let joint = min_some(pa.joint, pb.joint);
                for cap in &mut caps {
                    cap.rebar = pa.tie.min(pb.tie);
                    cap.joint = joint;
                    cap.resting = resting;
                }
                let depth = |c: &Block3| (plane.offset - c.center.dot(plane.normal)).abs();
                let [cap_a, cap_b] = caps;
                self.push(Link {
                    a: self.first[a] + i,
                    b: Some(self.first[b] + j),
                    point: c.center,
                    frame: [plane.normal, plane.axes[0], plane.axes[1]],
                    size: c.size,
                    stiffness: stiffness(
                        &[sa, sb],
                        [&pa.law, &pb.law],
                        [depth(&ca), depth(&cb)],
                        false,
                    ),
                    caps: vec![(cap_a, pa.law.clone()), (cap_b, pb.law.clone())],
                    inner: false,
                    held: false,
                    soft: [1.0; 2],
                    kept: [1.0; 2],
                    trial: (0.0, DVec3::ZERO),
                    turn: 0.0,
                    bend: DVec3::ZERO,
                    broken: false,
                    forces: Forces::default(),
                    demand: Demand::default(),
                });
            }
        }
    }

    fn support(&mut self, part: &Part, p: usize, decor: &[Block3], ground: &dyn Fn(DVec3) -> bool) {
        for index in 0..part.cells() {
            let cell = part.cell(index);
            let mut found = Vec::new();
            for block in decor {
                if let Some(plane) = plane_between(&part.block, block)
                    && let Some(c) = contact(&cell, block, &plane)
                {
                    found.push((plane, c));
                }
            }
            if found.is_empty() {
                // Face la plus basse de la cellule.
                let k = (0..3)
                    .max_by(|i, j| {
                        let f = |k: usize| cell.turn.col(k).y.abs();
                        f(*i).total_cmp(&f(*j)).then(j.cmp(i))
                    })
                    .unwrap_or(1);
                let down = cell.turn.col(k) * -cell.turn.col(k).y.signum();
                let foot = cell.center + down * cell.half[k];
                if ground(foot) {
                    let (u, v) = ((k + 1) % 3, (k + 2) % 3);
                    let plane = Plane {
                        normal: down,
                        axes: [cell.turn.col(u), cell.turn.col(v)],
                        offset: foot.dot(down),
                        depth: 0.0,
                    };
                    let c = Contact {
                        center: foot,
                        size: [2.0 * cell.half[u], 2.0 * cell.half[v]],
                    };
                    found.push((plane, c));
                }
            }
            for (plane, c) in found {
                let (section, along) = offered(part, &plane, &c);
                let mut cap = capacity(part, section, along, standing(part.share_of(index)));
                cap.resting = part.resting;
                let depth = (plane.offset - cell.center.dot(plane.normal)).abs();
                self.push(Link {
                    a: self.first[p] + index,
                    b: None,
                    point: c.center,
                    frame: [plane.normal, plane.axes[0], plane.axes[1]],
                    size: c.size,
                    stiffness: stiffness(
                        &[section; 2],
                        [&part.law, &part.law],
                        [depth, 0.01],
                        false,
                    ),
                    caps: vec![(cap, part.law.clone())],
                    inner: false,
                    held: false,
                    soft: [1.0; 2],
                    kept: [1.0; 2],
                    trial: (0.0, DVec3::ZERO),
                    turn: 0.0,
                    bend: DVec3::ZERO,
                    broken: false,
                    forces: Forces::default(),
                    demand: Demand::default(),
                });
            }
        }
    }

    /// Change les forces et moments appliqués au centre des cellules. Renvoie `true` si le
    /// bâtiment est à recalculer.
    pub fn set_loads(&mut self, loads: Vec<Six>) -> bool {
        let total: f64 = self.loads.iter().map(|l| l[1].abs()).sum();
        let gap: f64 = loads
            .iter()
            .zip(&self.loads)
            .map(|(a, b)| (0..6).map(|k| (a[k] - b[k]).abs()).sum::<f64>())
            .fold(0.0, f64::max);
        if self.settled && gap <= 1e-3 * total.max(1.0) {
            return false;
        }
        self.loads = loads;
        self.settled = false;
        true
    }

    /// Pendant un souffle, garde en place les appuis posés entre deux cellules que `still` dit
    /// immobiles. Sans souffle, `still` répond toujours `false`.
    pub fn hold(&mut self, still: &dyn Fn(usize) -> bool) {
        for l in &mut self.links {
            let held = l.resting() && still(l.a) && l.b.is_none_or(still);
            if held != l.held {
                l.held = held;
                self.settled = false;
            }
        }
    }

    /// Pendant un souffle, chaque cellule résiste aussi par son inertie : un poteau casse avant
    /// que la dalle qu'il porte ait bougé. `stiff` : raideur équivalente par cellule (N/m).
    /// `None` : le souffle est passé.
    pub fn brace(&mut self, stiff: Option<Vec<f64>>) {
        if stiff.is_some() == self.braced.is_some() {
            return;
        }
        let rest = |m: &Six| DVec3::new(m[0], m[1], m[2]);
        self.braced = stiff.map(|s| s.into_iter().zip(self.moves.iter().map(rest)).collect());
        self.factor = None;
        self.settled = false;
    }

    /// Effort (N) que se passent les appuis posés des cellules `own`.
    #[must_use]
    pub fn squeeze(&self, own: &std::ops::Range<usize>) -> f64 {
        let mine = |l: &&Link| own.contains(&l.a) || l.b.is_some_and(|b| own.contains(&b));
        let resting = self.links.iter().filter(|l| l.resting() && !l.broken);
        resting.filter(mine).map(|l| l.forces.axial.abs()).sum()
    }

    /// Rien n'a changé depuis le dernier calcul.
    #[must_use]
    pub fn settled(&self) -> bool {
        self.settled
    }

    /// Taille de la matrice factorisée, en blocs.
    #[must_use]
    pub fn blocks(&self) -> usize {
        self.factor.as_ref().map_or(0, Factor::blocks)
    }

    /// Cellules qui ne tiennent plus au sol.
    #[must_use]
    pub fn unsupported(&self) -> Vec<bool> {
        let mut near: Vec<Vec<usize>> = vec![Vec::new(); self.cells.len()];
        let mut loose = vec![true; self.cells.len()];
        let mut stack = Vec::new();
        for l in self.links.iter().filter(|l| !l.broken) {
            match l.b {
                Some(b) => {
                    near[l.a].push(b);
                    near[b].push(l.a);
                }
                None if loose[l.a] => {
                    loose[l.a] = false;
                    stack.push(l.a);
                }
                None => {}
            }
        }
        while let Some(i) = stack.pop() {
            for &j in &near[i] {
                if std::mem::take(&mut loose[j]) {
                    stack.push(j);
                }
            }
        }
        loose
    }

    fn assemble(&self, loose: &[bool]) -> Option<Factor> {
        let mut k = Stiffness::new(self.cells.len());
        for (i, _) in loose.iter().enumerate().filter(|(_, l)| **l) {
            // Une cellule en chute ne compte plus : elle ne bouge pas dans ce calcul.
            let mut one = ZERO;
            for (r, row) in one.iter_mut().enumerate() {
                row[r] = 1.0;
            }
            k.add(i, i, &one);
        }
        for (i, (stiff, _)) in self.braced.iter().flatten().enumerate() {
            let mut one = ZERO;
            for (r, row) in one.iter_mut().enumerate().take(3) {
                row[r] = *stiff;
            }
            k.add(i, i, &one);
        }
        // Deux cellules peuvent se toucher par plusieurs joints : `add` les cumule.
        for l in self.links.iter().filter(|l| !l.broken && !loose[l.a]) {
            let d = l.current();
            let ba = l.arms(self.cells[l.a].center);
            k.add(l.a, l.a, &gram(&ba, &d, &ba, 1.0));
            if let Some(b) = l.b {
                let bb = l.arms(self.cells[b].center);
                k.add(b, b, &gram(&bb, &d, &bb, 1.0));
                k.add(l.a, b, &gram(&ba, &d, &bb, -1.0));
            }
        }
        k.factor()
    }

    /// Un pas : résout l'équilibre, ajuste les rotules, puis cherche ce qui cède.
    pub fn step(&mut self) -> Outcome {
        if self.settled || self.cells.is_empty() {
            return Outcome::Stable;
        }
        let loose = self.unsupported();
        if self.factor.is_none() {
            self.factor = self.assemble(&loose);
        }
        let Some(factor) = &self.factor else {
            // Un appui réduit à rien : ce qui ne tient que par lui tombe.
            return self.weakest();
        };
        self.moves.clone_from(&self.loads);
        for (m, (stiff, rest)) in self.moves.iter_mut().zip(self.braced.iter().flatten()) {
            for k in 0..3 {
                m[k] += stiff * rest[k];
            }
        }
        for (m, l) in self.moves.iter_mut().zip(&loose) {
            if *l {
                *m = [0.0; 6];
            }
        }
        factor.solve(&mut self.moves);
        let mut softer = false;
        // Appuis posés qui basculent : tant qu'ils cherchent leur équilibre, l'effort des
        // autres n'est pas le vrai.
        let (mut tipped, mut lifted) = (Vec::new(), Vec::new());
        for i in 0..self.links.len() {
            if self.links[i].broken || loose[self.links[i].a] {
                continue;
            }
            let rel = self.relative(i);
            let l = &mut self.links[i];
            l.forces = l.forces_for(&rel);
            l.demand = l.demand_for(&l.forces);
            if l.held {
                continue;
            }
            if l.yields(&rel) {
                softer = true;
            }
            if l.resting() && l.forces.axial > -LIFTED {
                lifted.push((i, l.forces.axial));
            } else if l.resting() && l.soft[0] <= SOFTEST && l.demand.bending > TIPPED {
                tipped.push((i, l.demand.bending));
            }
        }
        if !lifted.is_empty() {
            // Un appui se décolle sans rien casser : le reste de la surface porte.
            let worst = lifted.iter().map(|t| t.1).fold(0.0, f64::max);
            for (i, _) in lifted.into_iter().filter(|t| t.1 >= 0.5 * worst) {
                self.links[i].broken = true;
                self.links[i].forces = Forces::default();
            }
            self.recall();
            return Outcome::Busy;
        }
        if !tipped.is_empty() {
            let worst = tipped.iter().map(|t| t.1).fold(0.0, f64::max);
            tipped.retain(|t| t.1 >= 0.3 * worst);
            self.recall();
            return self.break_links(tipped.into_iter().map(|t| (t.0, Mode::Bending)).collect());
        }
        if softer && self.softened < 60 {
            self.softened += 1;
            self.factor = None;
            return Outcome::Busy;
        }
        // Équilibre trouvé. Une rotule qui a trop tourné se déchire, la plus tendue d'abord :
        // les autres n'auront pas à la suivre.
        let used = |l: &Link| match l.limit() {
            Some(limit) if !l.broken && !loose[l.a] => l.trial.0 / limit.max(1e-9),
            _ => 0.0,
        };
        let worst = self.links.iter().map(used).fold(0.0, f64::max);
        if worst > 1.0 {
            let torn = self.links.iter().enumerate();
            let torn = torn.filter(|(_, l)| used(l) >= (0.5 * worst).max(1.0));
            let torn = torn.map(|(i, _)| (i, Mode::Bending)).collect();
            self.recall();
            return self.break_links(torn);
        }
        for l in &mut self.links {
            l.kept = l.soft;
            (l.turn, l.bend) = l.trial;
        }
        self.softened = 0;
        // Ruptures franches, avec l'élan de ce qui vient de perdre son appui.
        let before = self.before.take();
        let mut worst = 0.0_f64;
        let mut over = Vec::new();
        for (i, l) in self.links.iter_mut().enumerate() {
            // Un appui posé glisse, se décolle ou bascule : c'est jugé plus haut.
            if l.broken || loose[l.a] || l.resting() {
                continue;
            }
            if let Some(old) = before.as_ref().and_then(|b| b[i]) {
                l.demand = l.demand_for(&swing(&l.forces, &old));
            }
            let d = if l.hinged() {
                (l.demand.brittle, l.demand.mode)
            } else {
                (l.demand.worst(), l.demand.worst_mode())
            };
            if d.0 >= 1.0 {
                worst = worst.max(d.0);
                over.push((i, d));
            }
        }
        if !over.is_empty() {
            let broke = over
                .into_iter()
                .filter(|(_, (d, _))| *d >= 0.8 * worst)
                .map(|(i, (_, mode))| (i, mode))
                .collect();
            return self.break_links(broke);
        }
        // Un mécanisme : plus rien ne le retient que des rotules.
        let far = self
            .moves
            .iter()
            .map(|m| m[0] * m[0] + m[1] * m[1] + m[2] * m[2])
            .fold(0.0, f64::max);
        if far > FALLEN * FALLEN {
            return self.weakest();
        }
        self.settled = true;
        Outcome::Stable
    }

    /// Un appui vient de lâcher : les rotules formées en comptant sur lui n'ont pas eu lieu.
    fn recall(&mut self) {
        for l in &mut self.links {
            l.soft = l.kept;
            l.trial = (l.turn, l.bend);
        }
        self.softened = 0;
        self.factor = None;
    }

    fn break_links(&mut self, broke: Vec<(usize, Mode)>) -> Outcome {
        // Les efforts d'un souffle ne durent pas : rien n'oscille à partir d'eux.
        let calm = self.braced.is_none();
        self.before = calm.then(|| self.links.iter().map(|l| Some(l.forces)).collect());
        for (i, _) in &broke {
            self.links[*i].broken = true;
            self.links[*i].forces = Forces::default();
        }
        self.factor = None;
        self.settled = false;
        Outcome::Broke(broke)
    }

    /// Reprend l'état du même bâtiment avant qu'il change (élément perdu, ajouté ou abîmé) :
    /// rotules, ruptures, et efforts dont partira l'oscillation.
    pub fn inherit(&mut self, old: &Self) {
        let key = |l: &Link| {
            let p = (l.point * 100.0).round();
            (p.x as i64, p.y as i64, p.z as i64)
        };
        let known: HashMap<_, usize> = old
            .links
            .iter()
            .enumerate()
            .map(|(i, l)| (key(l), i))
            .collect();
        // L'élan part du dernier équilibre, pas de celui qu'une rupture vient de changer.
        let calm = |i: usize| match &old.before {
            Some(b) => b[i],
            None => old.settled.then_some(old.links[i].forces),
        };
        let mut before = self
            .before
            .take()
            .unwrap_or_else(|| vec![None; self.links.len()]);
        for (l, slot) in self.links.iter_mut().zip(&mut before) {
            let Some((i, o)) = known
                .get(&key(l))
                .map(|i| (*i, &old.links[*i]))
                .filter(|(_, o)| o.inner == l.inner)
            else {
                continue;
            };
            l.soft = o.kept;
            l.kept = o.kept;
            l.turn = o.turn;
            l.bend = o.bend;
            l.trial = (o.turn, o.bend);
            l.broken = o.broken;
            *slot = calm(i);
        }
        self.before = before.iter().any(Option::is_some).then_some(before);
    }

    /// Remet à neuf les joints des cellules `own` : l'élément vient d'être réparé.
    pub fn heal(&mut self, own: &std::ops::Range<usize>) {
        for l in &mut self.links {
            if own.contains(&l.a) || l.b.is_some_and(|b| own.contains(&b)) {
                l.soft = [1.0; 2];
                l.kept = l.soft;
                l.turn = 0.0;
                l.bend = DVec3::ZERO;
                l.trial = (0.0, DVec3::ZERO);
                l.broken = false;
            }
        }
        self.factor = None;
        self.settled = false;
    }

    /// Reprend une rotule ou une rupture enregistrée. `soft` : part de raideur gardée en
    /// flexion, 0 si le joint est rompu.
    pub fn mark(&mut self, at: DVec3, soft: f64, bend: DVec3) {
        let near = self
            .links
            .iter_mut()
            .map(|l| (l.point.distance_squared(at), l))
            .min_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((d, l)) = near
            && d < 0.02 * 0.02
        {
            l.broken = soft <= 0.0;
            l.soft[0] = soft.max(SOFTEST);
            l.kept = l.soft;
            l.turn = bend.length();
            l.bend = bend;
            l.trial = (l.turn, bend);
        }
        self.factor = None;
        self.settled = false;
    }

    /// Plie le joint `i` de `turn` (rad) de plus, sous un choc. `true` s'il se déchire.
    pub fn fold(&mut self, i: usize, turn: DVec3) -> bool {
        let l = &mut self.links[i];
        l.bend += turn;
        l.turn = l.bend.length();
        l.trial = (l.turn, l.bend);
        if l.limit().is_none_or(|most| l.turn > most) {
            let _ = self.break_links(vec![(i, Mode::Bending)]);
            return true;
        }
        false
    }

    /// Rompt le joint `i`.
    pub fn cut(&mut self, i: usize) {
        let _ = self.break_links(vec![(i, Mode::Shear)]);
    }

    /// Rompt la rotule qui a le plus tourné, faute d'équilibre possible.
    fn weakest(&mut self) -> Outcome {
        let found = self
            .links
            .iter()
            .enumerate()
            .filter(|(_, l)| !l.broken)
            .max_by(|(i, a), (j, b)| {
                a.turn
                    .total_cmp(&b.turn)
                    .then(b.soft[0].total_cmp(&a.soft[0]))
                    .then(j.cmp(i))
            })
            .map(|(i, _)| i);
        match found {
            Some(i) => self.break_links(vec![(i, Mode::Bending)]),
            None => {
                self.settled = true;
                Outcome::Stable
            }
        }
    }

    /// Déplacement relatif des deux bords du joint `i`, dans son repère.
    fn relative(&self, i: usize) -> Six {
        let l = &self.links[i];
        let side = |c: usize| {
            let arms = l.arms(self.cells[c].center);
            let u = &self.moves[c];
            let mut out = [0.0; 6];
            for (o, row) in out.iter_mut().zip(&arms) {
                *o = row.iter().zip(u).map(|(a, b)| a * b).sum();
            }
            out
        };
        let a = side(l.a);
        let b = l.b.map_or([0.0; 6], side);
        let mut out = [0.0; 6];
        for k in 0..6 {
            out[k] = b[k] - a[k];
        }
        out
    }

    /// Déplacement et rotation (vecteur) de la cellule `i` au dernier calcul.
    #[must_use]
    pub fn movement(&self, i: usize) -> (DVec3, DVec3) {
        let m = &self.moves[i];
        (DVec3::new(m[0], m[1], m[2]), DVec3::new(m[3], m[4], m[5]))
    }
}

/// Efforts au plus loin de l'oscillation qui mène de `old` à `new`.
fn swing(new: &Forces, old: &Forces) -> Forces {
    let go = |n: f64, o: f64| n + OVERSHOOT * (n - o);
    Forces {
        axial: go(new.axial, old.axial),
        shear: [
            go(new.shear[0], old.shear[0]),
            go(new.shear[1], old.shear[1]),
        ],
        twist: go(new.twist, old.twist),
        bending: [
            go(new.bending[0], old.bending[0]),
            go(new.bending[1], old.bending[1]),
        ],
    }
}

/// Résistance gardée par une cellule qui a perdu une part de sa matière.
fn standing(share: f64) -> f64 {
    if share < 0.35 { 0.0 } else { share }
}

/// `sign · Aᵀ · diag(d) · B`.
fn gram(a: &Block, d: &Six, b: &Block, sign: f64) -> Block {
    let mut out = ZERO;
    for (row, w) in (0..6).zip(d) {
        for (r, line) in out.iter_mut().enumerate() {
            let left = sign * a[row][r] * w;
            for (s, v) in line.iter_mut().enumerate() {
                *v += left * b[row][s];
            }
        }
    }
    out
}

impl Link {
    /// Déplacements du joint, dans son repère, pour un mouvement unité de la cellule centrée
    /// en `center`.
    fn arms(&self, center: DVec3) -> Block {
        let r = self.point - center;
        let mut out = ZERO;
        for (k, e) in self.frame.iter().enumerate() {
            let turn = r.cross(*e);
            out[k] = [e.x, e.y, e.z, turn.x, turn.y, turn.z];
            out[k + 3] = [0.0, 0.0, 0.0, e.x, e.y, e.z];
        }
        out
    }

    fn current(&self) -> Six {
        let mut k = self.stiffness;
        for i in [1, 2] {
            k[i] *= self.soft[1];
        }
        for i in [3, 4, 5] {
            k[i] *= self.soft[0];
        }
        k
    }

    fn forces_for(&self, rel: &Six) -> Forces {
        let k = self.current();
        Forces {
            axial: k[0] * rel[0],
            shear: [k[1] * rel[1], k[2] * rel[2]],
            twist: k[3] * rel[3],
            bending: [k[5] * rel[5], k[4] * rel[4]],
        }
    }

    fn demand_for(&self, f: &Forces) -> Demand {
        self.caps
            .iter()
            .map(|(c, law)| c.demand(law, f))
            .fold(Demand::default(), |a, b| {
                if b.worst() > a.worst() || a.worst() == 0.0 {
                    b
                } else {
                    a
                }
            })
    }

    /// Le joint plie ou bascule au lieu de casser net en flexion.
    #[must_use]
    pub fn hinged(&self) -> bool {
        self.limit().is_some()
    }

    pub(crate) fn limit(&self) -> Option<f64> {
        self.caps
            .iter()
            .map(|(c, law)| c.rotation(law))
            .try_fold(f64::INFINITY, |a, b| Some(a.min(b?)))
    }

    /// Simplement posé.
    #[must_use]
    pub fn resting(&self) -> bool {
        self.caps.iter().any(|(c, _)| c.resting)
    }

    /// Moment plastique le plus faible des deux côtés (N·m).
    #[must_use]
    pub fn plastic_moment(&self) -> f64 {
        self.caps
            .iter()
            .map(|(c, law)| c.plastic_moment(law))
            .fold(f64::MAX, f64::min)
    }

    /// Assouplit un joint qui porte plus que sa limite. `true` s'il faut refaire l'équilibre.
    fn yields(&mut self, rel: &Six) -> bool {
        let Some(limit) = self.limit() else {
            return false;
        };
        // Écrouissage d'un métal : il porte un peu plus à mesure qu'il plie.
        let gain = self
            .caps
            .iter()
            .filter_map(|(_, law)| law.ductile.map(|(top, _)| top / law.bending - 1.0))
            .fold(f64::INFINITY, f64::min);
        let gain = if gain.is_finite() && limit > 0.0 {
            1.0 + gain * (self.trial.0 / limit).min(1.0)
        } else {
            1.0
        };
        let mut out = false;
        let use_ = self.demand.bending / gain;
        if use_ > YIELD && self.soft[0] > SOFTEST {
            self.soft[0] = (self.soft[0] / use_).max(SOFTEST);
            out = true;
        }
        let left = 1.0 - self.soft[0];
        let bend = (rel[4] * rel[4] + rel[5] * rel[5]).sqrt() * left;
        self.trial = if bend > self.turn {
            let bent = self.frame[1] * rel[4] + self.frame[2] * rel[5];
            (bend, bent * left)
        } else {
            (self.turn, self.bend)
        };
        if self.resting()
            && self.demand.mode == Mode::Shear
            && self.demand.brittle > YIELD
            && self.forces.axial < 0.0
            && self.soft[1] > SOFTEST
        {
            // Il glisse sur son appui en gardant son frottement.
            self.soft[1] = (self.soft[1] / self.demand.brittle).max(SOFTEST);
            self.demand.brittle = 1.0 / YIELD;
            out = true;
        } else if self.resting() && self.demand.mode == Mode::Shear && self.forces.axial < 0.0 {
            self.demand.brittle = self.demand.brittle.min(1.0 / YIELD);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use glam::DMat3;
    use se_matter::Library;

    const G: f64 = 9.81;

    fn part(material: &str, center: [f64; 3], size: [f64; 3]) -> Part {
        Part {
            block: Block3 {
                center: center.into(),
                turn: DMat3::IDENTITY,
                half: DVec3::from(size) * 0.5,
            },
            law: Arc::new(Law::of(Library::builtin().unwrap(), material).unwrap()),
            shell: None,
            rebar: 0.0,
            tie: 0.0,
            joint: None,
            resting: false,
            strength: 1.0,
            load: 0.0,
            share: Vec::new(),
        }
    }

    fn floor() -> Block3 {
        Block3 {
            center: DVec3::new(0.0, -0.5, 0.0),
            turn: DMat3::IDENTITY,
            half: DVec3::new(100.0, 0.5, 100.0),
        }
    }

    fn weights(b: &Building) -> Vec<Six> {
        b.cells
            .iter()
            .map(|c| [0.0, -c.mass * G, 0.0, 0.0, 0.0, 0.0])
            .collect()
    }

    /// Calcule jusqu'au bout ; renvoie les ruptures.
    fn run(b: &mut Building) -> Vec<(usize, Mode)> {
        let mut all = Vec::new();
        for _ in 0..2000 {
            match b.step() {
                Outcome::Stable => return all,
                Outcome::Busy => {}
                Outcome::Broke(l) => all.extend(l),
            }
        }
        panic!("calcul sans fin");
    }

    /// Poutre de portée 5 m posée sur deux appuis, charge au milieu (N).
    fn simple_beam(material: &str, load: f64) -> (Building, Part) {
        let mut beam = part(material, [0.0, 1.1, 0.0], [5.0, 0.2, 0.2]);
        beam.resting = true;
        let post = |x: f64| part("steel", [x, 0.5, 0.0], [0.1, 1.0, 0.3]);
        let parts = [beam.clone(), post(-2.45), post(2.45)];
        let mut b = Building::new(&parts, &[floor()], &|_| false);
        let mut loads = weights(&b);
        // Partagée entre les deux cellules du milieu, au droit de leur joint.
        for i in 1..=2 {
            loads[i][1] -= load / 2.0;
            loads[i][5] += (0.0 - b.cells[i].center.x) * -load / 2.0;
        }
        b.set_loads(loads);
        (b, beam)
    }

    #[test]
    fn a_loaded_beam_breaks_at_the_load_of_the_formula() {
        for material in ["pine", "concrete", "glass"] {
            let (b, beam) = simple_beam(material, 0.0);
            assert_eq!(b.links.iter().filter(|l| l.inner && l.a < 4).count(), 3);
            // σ = (F·L/4 + q·L²/8) / W entre appuis distants de 4,9 m.
            let (w, l) = (0.2 * 0.2 * 0.2 / 6.0, 4.9);
            let q = beam.law.density * 0.04 * G;
            let limit = (beam.law.bending * w - q * l * l / 8.0) * 4.0 / l;
            let holds = |f: f64| run(&mut simple_beam(material, f).0).is_empty();
            let (mut lo, mut hi) = (0.0, 10.0 * limit);
            assert!(holds(lo), "{material}");
            for _ in 0..25 {
                let mid = 0.5 * (lo + hi);
                if holds(mid) { lo = mid } else { hi = mid }
            }
            println!("{material} : {lo:.0} N, formule {limit:.0} N");
            // Le poids propre charge aussi la poutre : on compare la charge totale au milieu.
            let own = q * l / 2.0;
            let gap = (lo + own) / (limit + own) - 1.0;
            assert!(gap.abs() < 0.1, "{material} : {lo} contre {limit}");
        }
    }

    #[test]
    fn a_cantilever_bends_like_the_formula() {
        // Console encastrée dans un mur : δ = P·L³/(3·E·I) + q·L⁴/(8·E·I).
        let beam = part("steel", [2.0, 5.0, 0.0], [4.0, 0.2, 0.1]);
        let wall = Block3 {
            center: DVec3::new(-0.5, 5.0, 0.0),
            turn: DMat3::IDENTITY,
            half: DVec3::new(0.5, 5.0, 5.0),
        };
        let mut b = Building::new(std::slice::from_ref(&beam), &[wall], &|_| false);
        let mut loads = weights(&b);
        let last = b.cells.len() - 1;
        loads[last][1] -= 1000.0;
        loads[last][5] += (4.0 - b.cells[last].center.x) * -1000.0;
        b.set_loads(loads);
        assert_eq!(run(&mut b), []);
        let i = 0.1 * 0.2_f64.powi(3) / 12.0;
        let ei = beam.law.young * i;
        let q = beam.law.density * 0.02 * G;
        let known = 1000.0 * 64.0 / (3.0 * ei) + q * 256.0 / (8.0 * ei);
        let (at, turn) = b.movement(last);
        let end = -(at.y + turn.z * (4.0 - b.cells[last].center.x));
        println!("flèche {end:.5} m, formule {known:.5}");
        // Écart en 1/n² : 6 % à quatre cellules.
        assert!((end / known - 1.0).abs() < 0.07, "{end} contre {known}");
        // Moment à l'encastrement.
        let foot = b.links.iter().find(|l| l.b.is_none()).unwrap();
        let m = foot.forces.bending[0]
            .abs()
            .max(foot.forces.bending[1].abs());
        assert!((m / (4000.0 + q * 8.0) - 1.0).abs() < 1e-6, "{m}");
    }

    #[test]
    fn steel_bends_before_it_tears() {
        let mut b = Building::new(
            &[part("steel", [0.0, 1.5, 0.0], [0.06, 3.0, 0.06])],
            &[floor()],
            &|_| false,
        );
        let plastic = 235e6 * 0.06_f64.powi(3) / 4.0;
        let push = |b: &mut Building, f: f64| {
            let mut loads = weights(b);
            let top = b.cells.len() - 1;
            loads[top][0] = f;
            loads[top][5] = -f * (3.0 - b.cells[top].center.y);
            b.set_loads(loads);
            run(b)
        };
        assert_eq!(push(&mut b, 0.9 * plastic / 3.0), []);
        assert!(b.links.iter().all(|l| l.turn == 0.0));
        assert_eq!(push(&mut b, 1.1 * plastic / 3.0), []);
        assert!(b.links.iter().any(|l| l.turn > 0.0 && l.turn < 0.44));
        assert!(!push(&mut b, 1.7 * plastic / 3.0).is_empty());
    }

    #[test]
    fn losing_a_post_moves_its_load_to_the_neighbours() {
        // Trois poteaux sous une poutre continue.
        let beam = part("steel", [0.0, 3.15, 0.0], [8.2, 0.3, 0.2]);
        let post = |x: f64| part("steel", [x, 1.5, 0.0], [0.2, 3.0, 0.2]);
        let mut three = Building::new(
            &[beam.clone(), post(-4.0), post(0.0), post(4.0)],
            &[floor()],
            &|_| false,
        );
        let loads = weights(&three);
        three.set_loads(loads);
        assert_eq!(run(&mut three), []);
        let foot = |b: &Building| -> Vec<f64> {
            b.links
                .iter()
                .filter(|l| l.b.is_none())
                .map(|l| -l.forces.axial)
                .collect()
        };
        let all = foot(&three);
        let total: f64 = three.cells.iter().map(|c| c.mass * G).sum();
        // Les normales vont vers le sol : la somme des réactions fait le poids.
        assert!(
            (all.iter().sum::<f64>() / total - 1.0).abs() < 1e-6,
            "{all:?}"
        );
        assert!(all[1] > 1.5 * all[0]);
        let mut two = Building::new(&[beam, post(-4.0), post(4.0)], &[floor()], &|_| false);
        let loads = weights(&two);
        two.set_loads(loads);
        run(&mut two);
        assert!(foot(&two)[0] > 1.3 * all[0]);
    }
}
