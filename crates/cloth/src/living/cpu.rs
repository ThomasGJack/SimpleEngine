//! Calcul du tissu sur processeur : la référence, que `loom.wgsl` suit étape par étape.

use std::sync::Arc;

use glam::{Mat3, Vec3};

use super::body::{Body, nearest};
use super::shape::{BUCKLED, Mesh, Shape};

/// Pas de temps (s).
pub const STEP: f32 = 1.0 / 900.0;
/// Rien n'est suivi.
pub(super) const NONE: u32 = u32::MAX;
/// Côté des cases où se cherchent les voisins (m).
pub(super) const CELL: f32 = 0.05;
/// Masse volumique de l'air à 20 °C (kg/m³), divisée par deux.
pub(super) const HALF_AIR: f32 = 0.602;
/// Longueur (en part du repos) sous laquelle un triangle écrasé est traité comme s'il l'avait.
pub(super) const SHORTEST: f32 = 0.3;
/// Coefficient d'une plaque de face.
pub(super) const PLATE: f32 = 1.2;
/// Part du vent qui reste juste derrière un corps.
pub(super) const WAKE: f32 = 0.3;
/// Distance au corps (m) où le vent est revenu.
pub(super) const WAKE_REACH: f32 = 0.5;

/// Air autour d'un tissu.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Breeze {
    /// Coins opposés de la boîte où le vent est donné.
    pub corners: [Vec3; 2],
    /// Vent (m/s) aux huit coins : x varie le plus vite, puis y, puis z.
    pub wind: [Vec3; 8],
    /// Vitesse d'ensemble du porteur (m/s).
    pub carried: Vec3,
    /// Longueur d'onde du battement (m) ; 0 : aucun.
    pub flutter: f32,
    /// Avance du battement (rad).
    pub phase: f32,
    /// Vitesse de travers du battement, en part du vent.
    pub sway: f32,
}

impl Breeze {
    /// Même vent partout.
    #[must_use]
    pub fn even(wind: Vec3) -> Self {
        Self {
            corners: [Vec3::ZERO, Vec3::ONE],
            wind: [wind; 8],
            carried: Vec3::ZERO,
            flutter: 0.0,
            phase: 0.0,
            sway: 0.08,
        }
    }

    /// Vent au point `p`.
    #[must_use]
    pub fn at(&self, p: Vec3) -> Vec3 {
        let [lo, hi] = self.corners;
        let t = ((p - lo) / (hi - lo).max(Vec3::splat(1e-3))).clamp(Vec3::ZERO, Vec3::ONE);
        let w = &self.wind;
        let near = w[0].lerp(w[1], t.x).lerp(w[2].lerp(w[3], t.x), t.y);
        let far = w[4].lerp(w[5], t.x).lerp(w[6].lerp(w[7], t.x), t.y);
        near.lerp(far, t.z)
    }

    /// Vent moyen, vu par le porteur.
    #[must_use]
    pub fn relative(&self) -> Vec3 {
        self.wind.iter().sum::<Vec3>() / 8.0 - self.carried
    }

    /// Fait avancer le battement de `dt` secondes : les tourbillons descendent le vent à 0,6 fois
    /// sa vitesse, et leur porteur les emmène.
    pub fn advance(&mut self, dt: f32) {
        self.phase = (self.phase + self.turning() * dt).rem_euclid(std::f32::consts::TAU);
    }

    /// Avance du battement (rad/s).
    #[must_use]
    pub fn turning(&self) -> f32 {
        if self.flutter <= 0.0 {
            return 0.0;
        }
        let flow = self.relative();
        let speed = 0.6 * flow.length() + self.carried.dot(flow.normalize_or_zero());
        std::f32::consts::TAU / self.flutter * speed
    }
}

/// Pose à un instant : peau, normales, attaches.
#[derive(Debug, Clone, Copy, Default)]
pub struct Pose<'a> {
    /// Sommets de la peau.
    pub skin: &'a [Vec3],
    /// Normales de la peau.
    pub normals: &'a [Vec3],
}

/// Un tissu et son état.
#[derive(Debug, Clone)]
pub struct Piece {
    /// Coupe.
    pub shape: Arc<Shape>,
    /// Finesse simulée.
    pub level: usize,
    /// Positions.
    pub x: Vec<Vec3>,
    /// Vitesses.
    pub v: Vec<Vec3>,
    /// Air autour ; `None` : le vide.
    pub air: Option<Breeze>,
    /// Pièce portée juste dessous, dans [`Loom::pieces`].
    pub under: Option<usize>,
    before: Vec<Vec3>,
    next: Vec<Vec3>,
    weight: Vec<f32>,
    /// Triangles suivis : peau, autre membre, couche voisine, soi-même (signe dans le bit fort).
    skin: Vec<u32>,
    limb: Vec<u32>,
    layer: Vec<[u32; 4]>,
    own: Vec<u32>,
    /// Normale de la peau la plus proche, et distance.
    facing: Vec<(Vec3, f32)>,
    /// Part du dernier déplacement qui n'a fait que sortir de la peau : pas de la vitesse.
    lifts: Vec<Vec3>,
    /// Attaches au début et à la fin de l'image.
    homes: [Vec<Vec3>; 2],
    bend_limit: f32,
}

/// Bit du côté où se trouve le tissu suivi.
const BEHIND: u32 = 1 << 31;

impl Piece {
    /// Tissu posé en `x` (tous les sommets fins), sans vitesse.
    #[must_use]
    pub fn new(shape: Arc<Shape>, level: usize, mut x: Vec<Vec3>) -> Self {
        let mesh = &shape.levels[level];
        x.truncate(mesh.count);
        let n = mesh.count;
        let weight: Vec<f32> = mesh
            .area
            .iter()
            .zip(&shape.held)
            .map(|(a, held)| {
                if *held >= 1.0 {
                    0.0
                } else {
                    1.0 / (a * shape.fabric.density)
                }
            })
            .collect();
        let bend_limit = bend_limit(&shape, mesh);
        Self {
            level,
            v: vec![Vec3::ZERO; n],
            before: x.clone(),
            next: x.clone(),
            homes: [x.clone(), x.clone()],
            x,
            air: None,
            under: None,
            weight,
            skin: vec![NONE; n],
            limb: vec![NONE; n],
            layer: vec![[NONE; 4]; n],
            own: vec![NONE; n],
            facing: vec![(Vec3::Y, f32::MAX); n],
            lifts: vec![Vec3::ZERO; n],
            bend_limit,
            shape,
        }
    }

    /// Pièce portée `wear`, posée par les os.
    #[must_use]
    pub fn worn(wear: &super::Wear, level: usize, bones: &[glam::Mat4]) -> Self {
        let mut piece = Self::new(Arc::clone(&wear.shape), level, wear.posed(bones));
        piece.under = wear.under;
        for (at, face) in piece.skin.iter_mut().zip(wear.starts.iter()) {
            *at = *face;
        }
        piece
    }

    /// Où le squelette (ou le mât) veut chaque sommet, à la fin de la prochaine image.
    pub fn set_homes(&mut self, homes: &[Vec3]) {
        let [from, to] = &mut self.homes;
        std::mem::swap(from, to);
        to.clear();
        to.extend_from_slice(&homes[..self.x.len()]);
    }

    /// Maillage simulé.
    #[must_use]
    pub fn mesh(&self) -> &Mesh {
        &self.shape.levels[self.level]
    }

    /// Positions de tous les sommets fins.
    #[must_use]
    pub fn shown(&self) -> Vec<Vec3> {
        let mut x = self.x.clone();
        self.shape.refine(&mut x, self.level);
        x
    }

    /// Allongement de chaque triangle : le plus grand des deux sens (1 : au repos).
    #[must_use]
    pub fn stretch(&self) -> Vec<f32> {
        self.mesh()
            .panels
            .iter()
            .map(|p| {
                let [a, b, c] = p.corners.map(|i| self.x[i as usize]);
                let [m00, m10, m01, m11] = p.inverse;
                let (u, v) = ((b - a) * m00 + (c - a) * m10, (b - a) * m01 + (c - a) * m11);
                u.length().max(v.length())
            })
            .collect()
    }

    /// Distance du sommet `i` à la peau `skin` de `body`, négative dedans. Là où deux parties du
    /// corps se serrent, la peau cède de chaque côté.
    #[must_use]
    pub fn gap(&self, body: &Body, skin: &[Vec3], i: usize) -> f32 {
        let corners = |f: u32| body.faces[f as usize].map(|c| skin[c as usize]);
        let p = self.x[i];
        let feel = |start: u32| {
            let mut face = start;
            let mut close = Vec3::ZERO;
            let mut edge = false;
            for _ in 0..8 {
                let (next, at, bary) = walk(p, face, &body.rings, corners);
                close = at;
                edge = body.at_rim(next, bary);
                if next == face {
                    break;
                }
                face = next;
            }
            let [a, b, c] = corners(face);
            let normal = (b - a).cross(c - a).normalize_or_zero();
            let away = close.distance(p);
            // Au-delà du bord d'un trou, il n'y a pas de peau.
            if edge {
                return (away, normal);
            }
            (away.copysign((p - close).dot(normal)), normal)
        };
        let (near, normal) = feel(self.skin[i]);
        if self.limb[i] == NONE {
            return near;
        }
        let (far, facing) = feel(self.limb[i]);
        let closest = if far.abs() < near.abs() { far } else { near };
        let short = self.shape.fabric.thickness - 0.5 * (near + far);
        if normal.dot(facing) < FACING && short > 0.0 {
            near.min(far) + short
        } else {
            closest
        }
    }

    /// Le sommet `i` passe entre deux membres ou au creux d'un pli de la peau (aisselle,
    /// entrejambe).
    #[must_use]
    pub fn between(&self, body: &Body, skin: &[Vec3], i: usize) -> bool {
        let corners = |f: u32| body.faces[f as usize].map(|c| skin[c as usize]);
        let p = self.x[i];
        let mut face = self.skin[i];
        let mut folded = false;
        for _ in 0..8 {
            face = walk(p, face, &body.rings, corners).0;
            folded |= body.rings.of(face as usize).iter().any(|f| {
                let [a, b, c] = corners(*f);
                (b - a)
                    .cross(c - a)
                    .normalize_or_zero()
                    .dot(self.facing[i].0)
                    < 0.5
            });
        }
        self.limb[i] != NONE || folded
    }

    fn predict(&mut self, s: f32) {
        let shape = Arc::clone(&self.shape);
        let mesh = &shape.levels[self.level];
        let ease = |held: f32| 1.0 - (1.0 - held).powf(60.0 * STEP);
        for i in 0..mesh.count {
            let x = self.x[i];
            self.before[i] = x;
            let home = self.homes[0][i].lerp(self.homes[1][i], s);
            if self.weight[i] == 0.0 {
                self.next[i] = home;
                continue;
            }
            let mut v = self.v[i] + Vec3::NEG_Y * (9.81 * STEP);
            v += self.bent(mesh, i) * (self.weight[i] * STEP);
            if let Some(air) = &self.air {
                v += self.blown(mesh, air, i);
            }
            let mut to = x + v * STEP;
            let held = shape.held[i];
            if held > 0.0 {
                to += (home - to) * ease(held);
            }
            self.next[i] = to;
        }
        std::mem::swap(&mut self.x, &mut self.next);
    }

    /// Force de pliage.
    fn bent(&self, mesh: &Mesh, i: usize) -> Vec3 {
        let bend = self.shape.fabric.bend.min(self.bend_limit);
        let mut force = Vec3::ZERO;
        let first = mesh.bends.start[i] as usize;
        for (j, k) in mesh.bends.of(i).iter().zip(&mesh.stiffness[first..]) {
            force -= (self.x[*j as usize] - self.x[i]) * (k * bend);
        }
        force
    }

    /// Vitesse donnée par l'air pendant un pas ; jamais plus que celle de l'air.
    fn blown(&self, mesh: &Mesh, air: &Breeze, i: usize) -> Vec3 {
        let mut sum = Vec3::ZERO;
        for &f in mesh.around.of(i) {
            let [a, b, c] = mesh.panels[f as usize].corners.map(|k| self.x[k as usize]);
            sum += (b - a).cross(c - a);
        }
        let size = sum.length();
        if size < 1e-12 {
            return Vec3::ZERO;
        }
        let n = sum / size;
        let x = self.x[i];
        // Écoulement vu par le porteur : l'air qu'il traîne derrière lui avance avec lui.
        let mut flow = air.at(x) - air.carried;
        let speed = flow.length();
        if speed > 1e-4 && air.flutter > 0.0 {
            let along = flow / speed;
            let k = std::f32::consts::TAU / air.flutter;
            let wave = (k * along.dot(x) - air.phase).sin();
            flow += along.cross(Vec3::Y).normalize_or_zero() * (air.sway * speed * wave);
        }
        let (facing, away) = self.facing[i];
        if away < WAKE_REACH && speed > 1e-4 {
            let front = -flow.dot(facing) / flow.length().max(1e-4);
            let t = ((front + 0.5) / 0.5).clamp(0.0, 1.0);
            let open = WAKE + (1.0 - WAKE) * t * t * (3.0 - 2.0 * t);
            flow *= open + (1.0 - open) * (away.max(0.0) / WAKE_REACH);
        }
        let rel = flow + air.carried - self.v[i];
        let across = n * rel.dot(n);
        let load = HALF_AIR * size / 6.0 * self.weight[i] * rel.length() * STEP;
        let (q, r) = (PLATE * load, self.shape.fabric.drag * load);
        across * (q / (1.0 + q)) + (rel - across) * (r / (1.0 + r))
    }

    /// Rend au tissu sa longueur, du plus grossier au plus fin. Les maillages grossiers ne font
    /// que retenir ce qui est trop tendu : un pli raccourcit sans effort la corde qui l'enjambe.
    fn tighten(&mut self) {
        let shape = Arc::clone(&self.shape);
        for level in 0..self.level {
            let mesh = &shape.levels[level];
            self.next[..mesh.count].copy_from_slice(&self.x[..mesh.count]);
            let weight: Vec<f32> = (0..mesh.count)
                .map(|i| {
                    if self.weight[i] == 0.0 {
                        0.0
                    } else {
                        1.0 / (mesh.area[i] * shape.fabric.density)
                    }
                })
                .collect();
            sweep(&mut self.x, &weight, mesh, &shape.fabric, true);
            // Les sommets ajoutés suivent leurs deux voisins.
            for i in 0..mesh.count {
                self.next[i] = self.x[i] - self.next[i];
            }
            let mut i = mesh.count;
            for added in &shape.middles[level..self.level] {
                for [a, b] in added {
                    self.next[i] = (self.next[*a as usize] + self.next[*b as usize]) * 0.5;
                    if self.weight[i] > 0.0 {
                        self.x[i] += self.next[i];
                    }
                    i += 1;
                }
            }
        }
        let mesh = &shape.levels[self.level];
        let weight = std::mem::take(&mut self.weight);
        sweep(&mut self.x, &weight, mesh, &shape.fabric, false);
        self.weight = weight;
    }

    /// Retient chaque sommet à la longueur de tissu qui le sépare de ses attaches.
    fn leash(&mut self) {
        for i in 0..self.x.len() {
            if self.weight[i] == 0.0 {
                continue;
            }
            for (source, length) in self.shape.leashes[i] {
                if length > 0.0 {
                    let anchor = self.x[source as usize];
                    let d = self.x[i] - anchor;
                    let away = d.length();
                    if away > length * SLACK {
                        self.x[i] = anchor + d * (length * SLACK / away);
                    }
                }
            }
        }
    }
}

fn sweep(x: &mut [Vec3], weight: &[f32], mesh: &Mesh, fabric: &super::Fabric, taut: bool) {
    // Toujours dans le même ordre : en changer d'un pas à l'autre ferait vibrer le tissu tendu.
    for batch in mesh.batches.windows(2) {
        for panel in &mesh.panels[batch[0] as usize..batch[1] as usize] {
            let ids = panel.corners.map(|i| i as usize);
            let moved = settle(
                ids.map(|i| x[i]),
                ids.map(|i| weight[i]),
                panel.inverse,
                panel.area,
                fabric,
                taut,
            );
            for (i, d) in ids.into_iter().zip(moved) {
                x[i] += d;
            }
        }
    }
}

/// Longueur que gagne une laisse avant de retenir : l'étoffe a déjà tiré.
pub(super) const SLACK: f32 = 1.005;

/// Plus grande raideur en flexion que le pas de temps supporte.
pub(super) fn bend_limit(shape: &Shape, mesh: &Mesh) -> f32 {
    let mut load = vec![0.0f32; mesh.count];
    for fold in &mesh.folds {
        let all: f32 = fold.weights.iter().map(|w| w.abs()).sum();
        for k in 0..4 {
            load[fold.corners[k] as usize] += fold.scale * fold.weights[k].abs() * all;
        }
    }
    load.iter()
        .zip(&mesh.area)
        .map(|(k, a)| a * shape.fabric.density / (k.max(1e-12) * STEP * STEP))
        .fold(f32::MAX, f32::min)
}

/// Déformations d'un triangle et leurs dérivées par rapport à ses coins `b` et `c` ; `a` fait
/// l'opposé des deux. Un triangle écrasé ne donne pas de déplacement démesuré, ce que ferait la
/// déformation de Green.
fn strains([a, b, c]: [Vec3; 3], [m00, m10, m01, m11]: [f32; 4]) -> (Vec3, [Vec3; 3], [Vec3; 3]) {
    let (d1, d2) = (b - a, c - a);
    let (u, v) = (d1 * m00 + d2 * m10, d1 * m01 + d2 * m11);
    // Allongement de chaque sens et cosinus de leur angle.
    let (lu, lv) = (u.length().max(SHORTEST), v.length().max(SHORTEST));
    let (u, v) = (u / lu, v / lv);
    let slant = u.dot(v);
    let (su, sv) = ((v - u * slant) / lu, (u - v * slant) / lv);
    (
        Vec3::new(lu - 1.0, lv - 1.0, slant),
        [u * m00, v * m01, su * m00 + sv * m01],
        [u * m10, v * m11, su * m10 + sv * m11],
    )
}

/// Déplacements des coins d'un triangle qui rendent à l'étoffe sa longueur (XPBD, Macklin et al.,
/// 2016), les trois déformations résolues ensemble. `taut` : seulement ce qui est trop tendu.
#[must_use]
pub(crate) fn settle(
    corners: [Vec3; 3],
    [wa, wb, wc]: [f32; 3],
    inverse: [f32; 4],
    area: f32,
    fabric: &super::Fabric,
    taut: bool,
) -> [Vec3; 3] {
    let (mut strain, mut gb, mut gc) = strains(corners, inverse);
    if taut {
        for (k, slack) in [(0, strain.x <= 0.0), (1, strain.y <= 0.0), (2, true)] {
            if slack {
                strain[k] = 0.0;
                (gb[k], gc[k]) = (Vec3::ZERO, Vec3::ZERO);
            }
        }
        if strain == Vec3::ZERO {
            return [Vec3::ZERO; 3];
        }
    }
    let ga = [-(gb[0] + gc[0]), -(gb[1] + gc[1]), -(gb[2] + gc[2])];
    let entry =
        |i: usize, j: usize| wa * ga[i].dot(ga[j]) + wb * gb[i].dot(gb[j]) + wc * gc[i].dot(gc[j]);
    // Souplesse : inverse des raideurs, dix fois plus grande en compression.
    let soft = |e: f32| if e < 0.0 { BUCKLED.sqrt() } else { 1.0 };
    let (su, sv) = (soft(strain.x), soft(strain.y));
    let [warp, weft] = fabric.stretch;
    let (k11, k22, k12) = (warp * su * su, weft * sv * sv, fabric.coupling * su * sv);
    let det = k11 * k22 - k12 * k12;
    let scale = 1.0 / (area * STEP * STEP);
    let (s00, s01, s11, s22) = (
        scale * k22 / det,
        -scale * k12 / det,
        scale * k11 / det,
        scale / fabric.shear,
    );
    // Un seul passage par pas laisse une étoffe chargée trop souple d'une part de `a` : la moitié
    // est rendue ici, comparée au calcul à pas trois fois plus fin.
    let both = |a: f32, s: f32| a + s - 0.5 * a.min(s);
    let m = Mat3::from_cols(
        Vec3::new(both(entry(0, 0), s00), entry(0, 1) + s01, entry(0, 2)),
        Vec3::new(entry(0, 1) + s01, both(entry(1, 1), s11), entry(1, 2)),
        Vec3::new(entry(0, 2), entry(1, 2), both(entry(2, 2), s22)),
    );
    // Inverse d'une matrice symétrique par ses cofacteurs, ramenée à l'unité pour garder la
    // précision en simple.
    let unit = m.x_axis.x.max(m.y_axis.y).max(m.z_axis.z);
    if unit <= 0.0 {
        return [Vec3::ZERO; 3];
    }
    let m = m * (1.0 / unit);
    let (r0, r1, r2) = (m.x_axis, m.y_axis, m.z_axis);
    let (c0, c1, c2) = (r1.cross(r2), r2.cross(r0), r0.cross(r1));
    let det = r0.dot(c0);
    if det < 1e-9 {
        return [Vec3::ZERO; 3];
    }
    let l = Vec3::new(c0.dot(strain), c1.dot(strain), c2.dot(strain)) * (-1.0 / (det * unit));
    let step = |w: f32, g: [Vec3; 3]| (g[0] * l.x + g[1] * l.y + g[2] * l.z) * w;
    [step(wa, ga), step(wb, gb), step(wc, gc)]
}

/// Deux peaux se font face quand le produit de leurs normales passe sous cette valeur.
pub(super) const FACING: f32 = -0.3;

/// Deux points de la peau à plus de cette distance au repos (m) sont de deux membres différents.
pub(super) const APART: f32 = 0.1;
/// Une autre peau doit être plus proche d'autant (m) pour remplacer celle que suit un sommet.
pub(super) const SLID: f32 = 0.03;
/// Même chose là où deux morceaux se recouvrent : assez pour ne pas passer de l'un à l'autre à
/// chaque image.
pub(super) const OVER: f32 = 0.002;

/// Contact avec un triangle : place où aller et ce qu'il faut savoir de la peau.
struct Touch {
    /// Correction le long de la normale (0 : pas de contact).
    push: f32,
    normal: Vec3,
    /// Distance, négative dedans.
    away: f32,
}

fn touch(p: Vec3, close: Vec3, normal: Vec3, thickness: f32) -> Touch {
    let d = p - close;
    let height = d.dot(normal);
    let length = d.length();
    // Au-dessus d'une arête, la vraie direction est celle du point le plus proche.
    let (away, normal) = if height > 0.0 && length > 1e-5 {
        (length, d / length)
    } else {
        (height, normal)
    };
    Touch {
        push: (thickness - away).max(0.0),
        normal,
        away,
    }
}

/// Glissement freiné : Coulomb, borné par l'appui.
fn rub(slide: Vec3, normal: Vec3, push: f32, grip: f32) -> Vec3 {
    let along = slide - normal * slide.dot(normal);
    let length = along.length();
    if length < 1e-9 {
        return Vec3::ZERO;
    }
    along * -(grip * push / length).min(1.0)
}

/// Avance d'un cran vers le triangle le plus proche de `p`, parmi les voisins de `face`.
fn walk(
    p: Vec3,
    face: u32,
    rings: &super::Links,
    corners: impl Fn(u32) -> [Vec3; 3],
) -> (u32, Vec3, Vec3) {
    let mut best = (f32::MAX, face, Vec3::ZERO, Vec3::ZERO);
    for &f in rings.of(face as usize) {
        let (close, bary) = nearest(p, corners(f));
        let away = close.distance_squared(p);
        if away < best.0 {
            best = (away, f, close, bary);
        }
    }
    (best.1, best.2, best.3)
}

/// Triangle le plus proche de `p` pendant un pas. Tous les voisins sont parcourus un pas sur
/// [`SEARCH`] ; entre deux, `p` ne passe que par l'arête dont il est le plus près.
fn follow(
    p: Vec3,
    face: u32,
    step: u32,
    (rings, across): (&super::Links, &[[u32; 3]]),
    corners: impl Fn(u32) -> [Vec3; 3],
) -> (u32, Vec3, Vec3) {
    if step.is_multiple_of(SEARCH) {
        return walk(p, face, rings, corners);
    }
    let (close, bary) = nearest(p, corners(face));
    // Sur un coin, deux arêtes se valent : l'une aux pas pairs, l'autre aux pas impairs.
    let edge = if step.is_multiple_of(2) {
        (0..3).find(|k| bary[*k] <= EDGE)
    } else {
        (0..3).rfind(|k| bary[*k] <= EDGE)
    };
    if let Some(k) = edge {
        let next = across[face as usize][k];
        let (there, weights) = nearest(p, corners(next));
        if there.distance_squared(p) < close.distance_squared(p) {
            return (next, there, weights);
        }
    }
    (face, close, bary)
}

/// Points rangés par cases.
struct Grid {
    head: Vec<u32>,
    next: Vec<u32>,
}

fn cell_of(p: Vec3) -> [i32; 3] {
    (p / CELL).floor().as_ivec3().to_array()
}

fn bucket([x, y, z]: [i32; 3], size: usize) -> usize {
    let h = (x as u32).wrapping_mul(73_856_093)
        ^ (y as u32).wrapping_mul(19_349_663)
        ^ (z as u32).wrapping_mul(83_492_791);
    h as usize & (size - 1)
}

impl Grid {
    fn new(points: impl ExactSizeIterator<Item = Vec3>) -> Self {
        let size = (points.len() * 2).next_power_of_two().max(64);
        let mut head = vec![NONE; size];
        let mut next = vec![NONE; points.len()];
        for (i, p) in points.enumerate() {
            let b = bucket(cell_of(p), size);
            next[i] = head[b];
            head[b] = i as u32;
        }
        Self { head, next }
    }

    /// Point le plus proche de `p` à moins de `reach` (≤ [`CELL`]) parmi ceux que garde `keep`.
    fn nearest(&self, p: Vec3, reach: f32, distance: impl Fn(u32) -> Option<f32>) -> u32 {
        let [x, y, z] = cell_of(p);
        let mut best = (reach, NONE);
        for dz in -1..=1 {
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let mut i = self.head[bucket([x + dx, y + dy, z + dz], self.head.len())];
                    while i != NONE {
                        if let Some(d) = distance(i)
                            && (d < best.0 || (d <= best.0 && i < best.1))
                        {
                            best = (d, i);
                        }
                        i = self.next[i as usize];
                    }
                }
            }
        }
        best.1
    }
}

/// Tissus d'un même porteur, avancés ensemble.
#[derive(Debug, Clone, Default)]
pub struct Loom {
    /// Pièces, de la plus proche du corps à la plus loin.
    pub pieces: Vec<Piece>,
    /// Corps habillé.
    pub body: Option<Arc<Body>>,
    poses: [Vec<Vec3>; 4],
}

impl Loom {
    /// Tissus autour d'un corps, dans sa pose de départ.
    #[must_use]
    pub fn new(body: Option<(Arc<Body>, Pose)>) -> Self {
        let (body, poses) = match body {
            Some((body, pose)) => {
                let (skin, normals) = (pose.skin.to_vec(), pose.normals.to_vec());
                (Some(body), [skin.clone(), normals.clone(), skin, normals])
            }
            None => (None, Default::default()),
        };
        Self {
            pieces: Vec::new(),
            body,
            poses,
        }
    }

    /// Corps vêtu de `wears`, posé par les os.
    #[must_use]
    pub fn dressed(
        body: &Arc<Body>,
        wears: &[super::Wear],
        level: usize,
        bones: &[glam::Mat4],
    ) -> Self {
        let (skin, normals) = body.posed(bones);
        let pose = Pose {
            skin: &skin,
            normals: &normals,
        };
        let mut loom = Self::new(Some((Arc::clone(body), pose)));
        for wear in wears {
            loom.add(Piece::worn(wear, level, bones));
        }
        loom
    }

    /// Avance d'une image de `steps` pas en suivant les os.
    pub fn follow(&mut self, wears: &[super::Wear], steps: u32, bones: &[glam::Mat4]) {
        for (piece, wear) in self.pieces.iter_mut().zip(wears) {
            piece.set_homes(&wear.posed(bones));
        }
        let (skin, normals) = match &self.body {
            Some(body) => body.posed(bones),
            None => Default::default(),
        };
        let pose = Pose {
            skin: &skin,
            normals: &normals,
        };
        self.frame(steps, pose);
    }

    /// Ajoute une pièce et cherche ce qu'elle touche. Renvoie sa place.
    pub fn add(&mut self, mut piece: Piece) -> usize {
        if let Some(body) = &self.body {
            for (at, x) in piece.skin.iter_mut().zip(&piece.x) {
                if *at == NONE {
                    *at = body.closest(&self.poses[2], *x);
                }
            }
        }
        self.pieces.push(piece);
        self.pieces.len() - 1
    }

    /// Remplace l'état de la pièce `k` par celui d'un autre calcul : positions, vitesses,
    /// triangles de peau suivis (peau, autre membre).
    pub fn copy_state(&mut self, k: usize, x: &[Vec3], v: &[Vec3], [skin, limb]: [&[u32]; 2]) {
        let Some(piece) = self.pieces.get_mut(k) else {
            return;
        };
        let n = piece.x.len();
        piece.x.copy_from_slice(&x[..n]);
        piece.v.copy_from_slice(&v[..n]);
        piece.skin.copy_from_slice(&skin[..n]);
        piece.limb.copy_from_slice(&limb[..n]);
    }

    /// Avance d'une image de `steps` pas, pendant laquelle le corps va de sa pose précédente à
    /// `pose`.
    pub fn frame(&mut self, steps: u32, pose: Pose) {
        if self.body.is_some() {
            self.poses.rotate_left(2);
            self.poses[2].clear();
            self.poses[2].extend_from_slice(pose.skin);
            self.poses[3].clear();
            self.poses[3].extend_from_slice(pose.normals);
        }
        self.look_around();
        for n in 0..steps {
            let (from, to) = (n as f32 / steps as f32, (n + 1) as f32 / steps as f32);
            for piece in &mut self.pieces {
                piece.predict(to);
                piece.tighten();
                piece.leash();
                if let Some(air) = &mut piece.air {
                    air.advance(STEP);
                }
            }
            for k in 0..self.pieces.len() {
                let next = self.hold_apart(k, (from, to), n);
                self.pieces[k].next = next;
            }
            for piece in &mut self.pieces {
                let reach = piece.mesh().edge / STEP;
                for i in 0..piece.x.len() {
                    piece.v[i] = ((piece.next[i] - piece.before[i] - piece.lifts[i]) / STEP)
                        .clamp_length_max(reach);
                }
                std::mem::swap(&mut piece.x, &mut piece.next);
            }
        }
    }

    /// Une fois par image : autre membre et repli du tissu les plus proches.
    fn look_around(&mut self) {
        if let Some(body) = &self.body {
            let skin = &self.poses[0];
            let seeds = Grid::new(body.seeds.iter().map(|s| skin[s[0] as usize]));
            let corners = |f: u32| body.faces[f as usize].map(|i| skin[i as usize]);
            for piece in &mut self.pieces {
                for i in 0..piece.x.len() {
                    let p = piece.x[i];
                    let seek = |wanted: &dyn Fn(usize) -> bool| {
                        let found = seeds.nearest(p, CELL, |s| {
                            let v = body.seeds[s as usize][0] as usize;
                            wanted(v).then(|| skin[v].distance(p))
                        });
                        (found != NONE).then(|| {
                            let mut face = body.seeds[found as usize][1];
                            for _ in 0..3 {
                                face = walk(p, face, &body.rings, corners).0;
                            }
                            (face, nearest(p, corners(face)).0.distance(p))
                        })
                    };
                    let known = nearest(p, corners(piece.skin[i])).0.distance(p);
                    // Là où un morceau du modèle passe sur un autre, le plus proche compte.
                    let margin = if body.joined(piece.skin[i]) {
                        OVER
                    } else {
                        SLID
                    };
                    if let Some((face, away)) = seek(&|_| true)
                        && away + margin < known
                    {
                        // Le tissu a glissé loin de ce qu'il suivait.
                        piece.skin[i] = face;
                    }
                    let here = body.rest[body.faces[piece.skin[i] as usize][0] as usize];
                    let face = seek(&|v| body.rest[v].distance(here) > APART).map_or(NONE, |f| f.0);
                    piece.limb[i] = face;
                }
            }
        }
        // Couche voisine la plus proche.
        for k in 0..self.pieces.len() {
            let all = neighbours(k, |i| self.pieces.get(i).map(|p| p.under));
            for (slot, other) in all.into_iter().enumerate() {
                let Some(other) = other else { continue };
                let mut layer = std::mem::take(&mut self.pieces[k].layer);
                let (piece, other) = (&self.pieces[k], &self.pieces[other]);
                let mesh = other.mesh();
                let grid = Grid::new(other.x.iter().copied());
                let corners = |f: u32| mesh.panels[f as usize].corners.map(|c| other.x[c as usize]);
                for (p, layer) in piece.x.iter().zip(&mut layer) {
                    let found = grid.nearest(*p, CELL, |j| Some(other.x[j as usize].distance(*p)));
                    if found == NONE {
                        continue;
                    }
                    let (face, close, _) =
                        walk(*p, mesh.around.of(found as usize)[0], &mesh.rings, corners);
                    let known = layer[slot];
                    if known == NONE
                        || close.distance(*p) < nearest(*p, corners(known)).0.distance(*p)
                    {
                        layer[slot] = face;
                    }
                }
                self.pieces[k].layer = layer;
            }
        }
        for piece in &mut self.pieces {
            let shape = Arc::clone(&piece.shape);
            let mesh = &shape.levels[piece.level];
            let grid = Grid::new(piece.x.iter().copied());
            let reach = (mesh.edge + shape.fabric.thickness).min(CELL);
            for i in 0..mesh.count {
                let p = piece.x[i];
                let found = grid.nearest(p, reach, |j| {
                    let apart = shape.rest[i].distance(shape.rest[j as usize]);
                    (apart > 2.5 * mesh.edge).then(|| piece.x[j as usize].distance(p))
                });
                if found == NONE {
                    piece.own[i] = NONE;
                    continue;
                }
                let known = piece.own[i];
                if known != NONE {
                    let near = mesh.panels[(known & !BEHIND) as usize].corners;
                    if near.iter().any(|c| {
                        shape.rest[*c as usize].distance(shape.rest[found as usize])
                            < 2.0 * mesh.edge
                    }) {
                        continue;
                    }
                }
                let start = mesh.around.of(found as usize)[0];
                let corners = |f: u32| mesh.panels[f as usize].corners.map(|k| piece.x[k as usize]);
                let (face, close, _) = walk(p, start, &mesh.rings, corners);
                let [a, b, c] = corners(face);
                let behind = (p - close).dot((b - a).cross(c - a)) < 0.0;
                piece.own[i] = face | if behind { BEHIND } else { 0 };
            }
        }
    }

    /// Positions de la pièce `k` hors du corps, des couches voisines et d'elle-même.
    fn hold_apart(&mut self, k: usize, (from, to): (f32, f32), step: u32) -> Vec<Vec3> {
        let mut next = std::mem::take(&mut self.pieces[k].next);
        let mut skin = std::mem::take(&mut self.pieces[k].skin);
        let mut layer = std::mem::take(&mut self.pieces[k].layer);
        let mut own = std::mem::take(&mut self.pieces[k].own);
        let mut limb = std::mem::take(&mut self.pieces[k].limb);
        let mut facing = std::mem::take(&mut self.pieces[k].facing);
        let mut lifts = std::mem::take(&mut self.pieces[k].lifts);
        let piece = &self.pieces[k];
        let shape = &*piece.shape;
        let mesh = piece.mesh();
        let fabric = &shape.fabric;
        let near = neighbours(k, |i| self.pieces.get(i).map(|p| p.under))
            .map(|other| other.map(|i| &self.pieces[i]));
        for i in 0..mesh.count {
            let mut p = piece.x[i];
            if piece.weight[i] == 0.0 {
                next[i] = p;
                continue;
            }
            let start = piece.before[i];
            lifts[i] = Vec3::ZERO;
            if own[i] != NONE {
                let side = if own[i] & BEHIND == 0 { 1.0 } else { -1.0 };
                let (face, d) = against(p, (own[i] & !BEHIND, step), piece, |c| {
                    shape.rest[c as usize].distance(shape.rest[i]) < 1.5 * mesh.edge
                });
                own[i] = face | (own[i] & BEHIND);
                match d {
                    // Trop enfoncé : le tissu était déjà emmêlé, le séparer de force l'agiterait.
                    Some(near) if near.height * side < -fabric.thickness => own[i] = NONE,
                    Some(near) => {
                        let (go, lift) = near.part(p - start, side, fabric);
                        p += go;
                        lifts[i] += lift;
                    }
                    None => {}
                }
            }
            for (slot, other) in near.into_iter().enumerate() {
                let Some(other) = other else { continue };
                let side = if slot % 2 == 0 { 1.0 } else { -1.0 };
                if layer[i][slot] == NONE {
                    continue;
                }
                let (face, d) = against(p, (layer[i][slot], step), other, |_| false);
                layer[i][slot] = face;
                // Plus loin dessous, les deux couches ne se touchent pas : c'est un autre pli. Un pli
                // retourné, dont le dessus regarde la peau, pousserait du mauvais côté.
                if let Some(near) = d
                    && near.height * side > -DEEPEST
                    && near.normal.dot(facing[i].0) >= 0.0
                {
                    let (go, lift) = near.part(p - start, side, fabric);
                    p += go;
                    lifts[i] += lift;
                }
            }
            if let Some(body) = &self.body {
                let [skin0, normals0, skin1, normals1] = &self.poses;
                let at = |f: u32, t: f32| {
                    body.faces[f as usize].map(|c| skin0[c as usize].lerp(skin1[c as usize], t))
                };
                let feel = |p: Vec3, face: &mut u32, step: u32| {
                    let (f, close, bary) =
                        follow(p, *face, step, (&body.rings, &body.across), |f| at(f, to));
                    *face = f;
                    let normal: Vec3 = (0..3)
                        .map(|c| {
                            let v = body.faces[f as usize][c] as usize;
                            normals0[v].lerp(normals1[v], to) * bary[c]
                        })
                        .sum::<Vec3>()
                        .normalize_or(Vec3::Y);
                    let [a, b, c] = at(f, from);
                    let carried = close - (a * bary.x + b * bary.y + c * bary.z);
                    let mut t = touch(p, close, normal, fabric.thickness);
                    // Au-delà du bord d'un trou, il n'y a pas de peau.
                    if body.at_rim(f, bary) {
                        t.push = 0.0;
                    }
                    (t, carried)
                };
                let (mut near, carried) = feel(p, &mut skin[i], step);
                let mut other = (limb[i] != NONE).then(|| feel(p, &mut limb[i], step));
                facing[i] = (near.normal, near.away);
                if let Some((far, _)) = &mut other {
                    // Bras contre le flanc, cuisse contre cuisse : la chair cède autant des deux
                    // côtés et le tissu reste au milieu.
                    let room = near.away + far.away;
                    if near.normal.dot(far.normal) < FACING && room < 2.0 * fabric.thickness {
                        let short = fabric.thickness - 0.5 * room;
                        near.push = (near.push - short).max(0.0);
                        far.push = (far.push - short).max(0.0);
                    } else if far.away < -0.03 {
                        far.push = 0.0;
                    }
                }
                let pushed = near.push;
                for (t, carried) in other.into_iter().chain([(near, carried)]) {
                    if t.push > 0.0 {
                        // Le contact arrête le tissu ; le sortir de la peau ne le lance pas.
                        let leaving = (p - start - carried).dot(t.normal);
                        let kept = leaving.max(PART * STEP);
                        lifts[i] += t.normal * (leaving + t.push - kept).max(0.0);
                        p += t.normal * t.push;
                        p += rub(p - start - carried, t.normal, t.push, fabric.grip);
                    }
                }
                // Sorti d'un creux (entrejambe, aine), le tissu fait face à un autre triangle, où il
                // peut être encore dedans : tous les voisins sont parcourus.
                if pushed > CREASE {
                    let (t, _) = feel(p, &mut skin[i], 0);
                    let push = t.push.min(pushed);
                    lifts[i] += t.normal * push;
                    p += t.normal * push;
                }
            }
            next[i] = p;
        }
        let piece = &mut self.pieces[k];
        piece.skin = skin;
        piece.layer = layer;
        piece.own = own;
        piece.limb = limb;
        piece.facing = facing;
        piece.lifts = lifts;
        next
    }
}

/// Pas entre deux recherches complètes du triangle le plus proche.
pub(super) const SEARCH: u32 = 5;

/// Part d'un coin sous laquelle un point est sur l'arête d'en face, malgré l'arrondi.
pub(super) const EDGE: f32 = 1e-5;

/// Correction (m) au-delà de laquelle un sommet a pu changer de triangle de peau.
pub(super) const CREASE: f32 = 0.001;

/// Vitesse (m/s) à laquelle un tissu trop près de la peau s'en écarte, au plus.
pub(super) const PART: f32 = 0.3;

/// Même chose pour deux couches. Bien plus vif : trop lentes à se séparer, elles se traversent, et
/// le short passe par-dessus le bas du t-shirt.
pub(super) const SPREAD: f32 = 1.0;

/// Autre tissu tout près.
struct Neighbour {
    normal: Vec3,
    /// Hauteur au-dessus de son triangle.
    height: f32,
    /// Chemin qu'il a fait pendant ce pas.
    carried: Vec3,
}

impl Neighbour {
    /// Moitié de la correction, l'autre couche fait l'autre, et ce qui, dans ce déplacement,
    /// n'est pas de la vitesse : le contact arrête le rapprochement et freine le glissement, il
    /// ne lance pas les couches l'une loin de l'autre.
    fn part(&self, moved: Vec3, side: f32, fabric: &super::Fabric) -> (Vec3, Vec3) {
        let push = fabric.thickness - self.height * side;
        let slide = moved - self.carried;
        // Chacune ne reprend que la moitié du rapprochement : à deux, elles l'arrêtent. Plus, et
        // elles échangeraient leurs vitesses sans fin.
        let leaving = slide.dot(self.normal) * side;
        let stop = if leaving < 0.0 {
            -0.5 * leaving
        } else {
            -leaving
        };
        let push = (0.5 * push).min(SPREAD * STEP + stop);
        if push <= 0.0 {
            return (Vec3::ZERO, Vec3::ZERO);
        }
        let out = self.normal * side;
        (
            out * push + rub(slide, self.normal, push, fabric.grip) * 0.5,
            out * (push - stop.max(0.0)).max(0.0),
        )
    }
}

/// Profondeur (m) au-delà de laquelle deux couches emmêlées ne sont plus séparées.
pub(super) const DEEPEST: f32 = 0.015;

/// Couches voisines de la pièce `k` : dessous, dessus, puis un rang plus loin. Une veste plus
/// longue que son t-shirt touche le pantalon. `under` rend la pièce portée sous une autre.
pub(super) fn neighbours(
    k: usize,
    under: impl Fn(usize) -> Option<Option<usize>>,
) -> [Option<usize>; 4] {
    let below = |k: usize| {
        under(k)
            .flatten()
            .filter(|u| *u != k && under(*u).is_some())
    };
    let above = |k: usize| {
        (0..)
            .map_while(|i| under(i).map(|u| (i, u)))
            .find(|(i, u)| *i != k && *u == Some(k))
            .map(|(i, _)| i)
    };
    let (down, up) = (below(k), above(k));
    [down, up, down.and_then(below), up.and_then(above)]
}

/// Triangle de `other` le plus proche en partant de `face`, et ce qu'il y a là. Rien au-delà du
/// bord du tissu, ni sur un triangle que `skip` écarte.
fn against(
    p: Vec3,
    (face, step): (u32, u32),
    other: &Piece,
    skip: impl Fn(u32) -> bool,
) -> (u32, Option<Neighbour>) {
    let mesh = other.mesh();
    let corners = |f: u32| mesh.panels[f as usize].corners.map(|c| other.x[c as usize]);
    let (face, close, bary) = follow(p, face, step, (&mesh.rings, &mesh.across), corners);
    let [a, b, c] = corners(face);
    let normal = (b - a).cross(c - a).normalize_or_zero();
    let outside = mesh.border[face as usize] && bary.min_element() <= 0.0;
    let ids = mesh.panels[face as usize].corners;
    if outside || normal == Vec3::ZERO || ids.iter().any(|c| skip(*c)) {
        return (face, None);
    }
    let was: Vec3 = (0..3)
        .map(|k| other.before[ids[k] as usize] * bary[k])
        .sum();
    let height = (p - close).dot(normal);
    let aside = (p - close - normal * height).length();
    if aside > other.shape.fabric.thickness {
        // À côté d'un pli, pas en face.
        return (face, None);
    }
    let near = Neighbour {
        normal,
        height,
        carried: close - was,
    };
    (face, Some(near))
}
