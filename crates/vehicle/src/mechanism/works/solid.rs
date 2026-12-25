//! Formes de la mécanique calculée : pièces tournées, dentures, tubes, carters coupés en deux.
//!
//! Tout se dessine dans un repère où l'axe de la pièce est X. Les faces sont dans le sens
//! trigonométrique vues de dehors.

use std::f32::consts::{PI, TAU};

use glam::{Quat, Vec2, Vec3};

use crate::models::Mesh;

/// Matière d'une surface, telle que l'image la montre.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Finish {
    /// Acier usiné.
    Steel,
    /// Acier sombre, forgé.
    Forged,
    /// Fonte ou aluminium brut.
    Cast,
    /// Couvre-culasse peint.
    Red,
    /// Volant moteur, poulies, supports.
    Black,
    /// Courroie.
    Rubber,
    /// Bronze : crabots, satellites, cages de roulement.
    Gold,
    /// Peinture bleue : filtre à huile, arbre gauche, bague extérieure.
    Blue,
    /// Peinture rouge vif : fourchettes, arbre droit.
    Scarlet,
    /// Face coupée d'un carter.
    Cut,
    /// Tube d'échappement, un peu transparent pour laisser voir les gaz.
    Pipe,
    /// Cuivre : bobinages.
    Copper,
}

impl Finish {
    /// Couleur linéaire, part de métal, rugosité.
    #[must_use]
    pub fn look(self) -> ([f32; 4], f32, f32) {
        match self {
            Self::Steel => ([0.4, 0.405, 0.415, 1.0], 1.0, 0.3),
            Self::Forged => ([0.1, 0.103, 0.11, 1.0], 0.8, 0.42),
            Self::Cast => ([0.165, 0.17, 0.18, 1.0], 0.35, 0.5),
            Self::Red => ([0.45, 0.012, 0.012, 1.0], 0.1, 0.32),
            Self::Black => ([0.018, 0.018, 0.02, 1.0], 0.4, 0.4),
            Self::Rubber => ([0.012, 0.012, 0.013, 1.0], 0.0, 0.8),
            Self::Gold => ([0.52, 0.29, 0.05, 1.0], 1.0, 0.35),
            Self::Blue => ([0.02, 0.09, 0.42, 1.0], 0.3, 0.35),
            Self::Scarlet => ([0.55, 0.02, 0.015, 1.0], 0.2, 0.35),
            Self::Cut => ([0.5, 0.06, 0.03, 1.0], 0.0, 0.7),
            Self::Pipe => ([0.2, 0.175, 0.155, 0.55], 0.7, 0.3),
            Self::Copper => ([0.7, 0.26, 0.1, 1.0], 1.0, 0.35),
        }
    }
}

/// Direction du plan (Y, Z) à `angle` (rad) de Y, dans le sens de rotation du vilebrequin.
#[must_use]
pub fn around(angle: f32) -> Vec3 {
    let (s, c) = angle.sin_cos();
    Vec3::new(0.0, c, s)
}

/// Pièce en cours de dessin : maillages par matière.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Solid {
    /// Maillages, un par matière.
    pub groups: Vec<(Mesh, Finish)>,
}

impl Solid {
    /// Ce que laisse voir la pièce quand elle tourne vite autour de X : un volume de révolution,
    /// sans dent ni rayon qui puisse sembler tourner à l'envers.
    #[must_use]
    pub fn swept(&self) -> Self {
        const SLICES: usize = 72;
        const TURNS: usize = 48;
        let mut span: Option<(f32, f32)> = None;
        for (mesh, _) in &self.groups {
            for p in &mesh.positions {
                let (a, b) = span.unwrap_or((p[0], p[0]));
                span = Some((a.min(p[0]), b.max(p[0])));
            }
        }
        let Some((low, high)) = span.filter(|(a, b)| b - a > 1e-5) else {
            return self.clone();
        };
        // Rayon atteint par tranche et par angle, puis matière la plus en vue de la tranche.
        let mut reach = vec![[0.0_f32; TURNS]; SLICES];
        let mut paint = vec![(Finish::Steel, 0.0_f32); SLICES];
        for (mesh, finish) in &self.groups {
            for t in mesh.indices.as_chunks::<3>().0 {
                let [a, b, c] = t.map(|i| Vec3::from(mesh.positions[i as usize]));
                let long = (b - a).length().max((c - a).length()).max((c - b).length());
                let fine = (high - low) / SLICES as f32;
                let n = ((long / fine.min(0.004)).ceil() as usize).clamp(1, 24);
                for i in 0..=n {
                    for j in 0..=n - i {
                        let (u, v) = (i as f32 / n as f32, j as f32 / n as f32);
                        let p = a + (b - a) * u + (c - a) * v;
                        let r = p.y.hypot(p.z);
                        let slice = ((p.x - low) / (high - low) * SLICES as f32) as usize;
                        let turn = (p.z.atan2(p.y) / TAU + 0.5) * TURNS as f32;
                        let slice = slice.min(SLICES - 1);
                        let cell = &mut reach[slice][(turn as usize).min(TURNS - 1)];
                        *cell = cell.max(r);
                        if r > paint[slice].1 {
                            paint[slice] = (*finish, r);
                        }
                    }
                }
            }
        }
        let radius: Vec<f32> = reach
            .iter()
            .map(|r| {
                // Entre le pied et la tête des dents ; un maneton excentré compte presque entier.
                let mut r = *r;
                r.sort_by(f32::total_cmp);
                r[TURNS * 3 / 5]
            })
            .collect();
        let x = |i: usize| low + (high - low) * i as f32 / SLICES as f32;
        let mut out = Self::default();
        let mut i = 0;
        while i < SLICES {
            let mut j = i + 1;
            while j < SLICES && (radius[j] - radius[i]).abs() < 5e-4 && paint[j].0 == paint[i].0 {
                j += 1;
            }
            if radius[i] > 1e-4 {
                let r = radius[i];
                let line = [(x(i), 0.0), (x(i), r), (x(j), r), (x(j), 0.0)];
                out.turned(paint[i].0, &line, 36, None);
            }
            i = j;
        }
        out
    }

    fn mesh(&mut self, finish: Finish) -> &mut Mesh {
        let i = self
            .groups
            .iter()
            .position(|(_, f)| *f == finish)
            .unwrap_or_else(|| {
                self.groups.push((Mesh::default(), finish));
                self.groups.len() - 1
            });
        &mut self.groups[i].0
    }

    /// Triangles dessinés.
    #[must_use]
    pub fn triangles(&self) -> usize {
        self.groups.iter().map(|g| g.0.indices.len() / 3).sum()
    }

    /// Déplace et tourne tout ce qui est déjà dessiné.
    pub fn place(&mut self, turn: Quat, at: Vec3) {
        for (mesh, _) in &mut self.groups {
            for p in &mut mesh.positions {
                *p = (turn * Vec3::from(*p) + at).into();
            }
            for n in &mut mesh.normals {
                *n = (turn * Vec3::from(*n)).into();
            }
        }
    }

    /// Ajoute `other`.
    pub fn join(&mut self, other: Self) {
        for (mesh, finish) in other.groups {
            let own = self.mesh(finish);
            let base = own.positions.len() as u32;
            own.positions.extend(mesh.positions);
            own.normals.extend(mesh.normals);
            own.indices.extend(mesh.indices.iter().map(|i| i + base));
        }
    }

    /// Triangle, avec la normale de chaque coin.
    fn corner(&mut self, finish: Finish, p: [Vec3; 3], n: [Vec3; 3]) {
        if (p[1] - p[0]).cross(p[2] - p[0]).length_squared() < 1e-16 {
            return;
        }
        let mesh = self.mesh(finish);
        for (p, n) in p.into_iter().zip(n) {
            mesh.indices.push(mesh.positions.len() as u32);
            mesh.positions.push(p.into());
            mesh.normals.push(n.into());
        }
    }

    /// Quadrilatère plat.
    pub fn quad(&mut self, finish: Finish, c: [Vec3; 4]) {
        let flat = (c[2] - c[0]).cross(c[3] - c[1]).normalize_or_zero();
        self.smooth(finish, c, [flat; 4]);
    }

    /// Quadrilatère plat, tourné vers `toward`.
    pub fn face(&mut self, finish: Finish, c: [Vec3; 4], toward: Vec3) {
        let flat = (c[2] - c[0]).cross(c[3] - c[1]);
        let c = if flat.dot(toward) < 0.0 {
            [c[3], c[2], c[1], c[0]]
        } else {
            c
        };
        self.quad(finish, c);
    }

    /// Bande fermée le long de `path` (y, z), large de `x0` à `x1`, épaisse de `thick`.
    pub fn band(&mut self, finish: Finish, path: &[Vec2], thick: f32, (x0, x1): (f32, f32)) {
        let n = path.len();
        let middle = path.iter().sum::<Vec2>() / n.max(1) as f32;
        let at = |p: Vec2, x: f32| Vec3::new(x, p.x, p.y);
        for i in 0..n {
            let (a, b) = (path[i], path[(i + 1) % n]);
            let grow = |p: Vec2| p + (p - middle).normalize_or_zero() * thick;
            let (c, d) = (grow(a), grow(b));
            let out = at((a + b) * 0.5 - middle, 0.0);
            self.face(finish, [at(c, x0), at(d, x0), at(d, x1), at(c, x1)], out);
            self.face(finish, [at(a, x0), at(b, x0), at(b, x1), at(a, x1)], -out);
            for (x, way) in [(x0, Vec3::NEG_X), (x1, Vec3::X)] {
                self.face(finish, [at(a, x), at(b, x), at(d, x), at(c, x)], way);
            }
        }
    }

    fn smooth(&mut self, finish: Finish, c: [Vec3; 4], n: [Vec3; 4]) {
        self.corner(finish, [c[0], c[1], c[2]], [n[0], n[1], n[2]]);
        self.corner(finish, [c[0], c[2], c[3]], [n[0], n[2], n[3]]);
    }

    /// Pièce tournée autour de X : `profile` va de l'arrière vers l'avant de la forme
    /// (x, rayon), dehors à gauche du trajet quand x croît. `part` : portion du tour (début, fin,
    /// rad) ; coupée, ses deux tranches sont fermées en [`Finish::Cut`].
    pub fn turned(
        &mut self,
        finish: Finish,
        profile: &[(f32, f32)],
        sides: usize,
        part: Option<(f32, f32)>,
    ) {
        let (from, to) = part.unwrap_or((0.0, TAU));
        let sides = sides.max(3);
        for pair in profile.windows(2) {
            let ((x0, r0), (x1, r1)) = (pair[0], pair[1]);
            let slope = Vec2::new(r0 - r1, x1 - x0).normalize_or_zero();
            for i in 0..sides {
                let [a, b] = [i, i + 1].map(|k| from + (to - from) * k as f32 / sides as f32);
                let at = |x: f32, r: f32, t: f32| around(t) * r + Vec3::X * x;
                let out = |t: f32| around(t) * slope.y + Vec3::X * slope.x;
                self.smooth(
                    finish,
                    [at(x0, r0, a), at(x0, r0, b), at(x1, r1, b), at(x1, r1, a)],
                    [out(a), out(b), out(b), out(a)],
                );
            }
        }
        if part.is_none() || profile.len() < 3 {
            return;
        }
        let middle = profile.iter().fold(Vec2::ZERO, |s, p| s + Vec2::from(*p));
        let middle = middle / profile.len() as f32;
        for (t, start) in [(from, true), (to, false)] {
            let at = |p: Vec2| around(t) * p.y + Vec3::X * p.x;
            for pair in profile.windows(2) {
                let [a, b] = [pair[0], pair[1]].map(Vec2::from);
                let c = if !start {
                    [at(middle), at(b), at(a)]
                } else {
                    [at(middle), at(a), at(b)]
                };
                let n = around(t + if start { -PI / 2.0 } else { PI / 2.0 });
                self.corner(Finish::Cut, c, [n; 3]);
            }
        }
    }

    /// Cylindre plein autour de X, de `x0` à `x1`.
    pub fn drum(&mut self, finish: Finish, (x0, x1): (f32, f32), radius: f32, sides: usize) {
        let edge = (radius * 0.12).min((x1 - x0) * 0.2).min(0.004);
        self.turned(
            finish,
            &[
                (x0, 0.0),
                (x0, radius - edge),
                (x0 + edge, radius),
                (x1 - edge, radius),
                (x1, radius - edge),
                (x1, 0.0),
            ],
            sides,
            None,
        );
    }

    /// Bague autour de X.
    pub fn ring(
        &mut self,
        finish: Finish,
        (x0, x1): (f32, f32),
        (inner, outer): (f32, f32),
        sides: usize,
        part: Option<(f32, f32)>,
    ) {
        self.turned(
            finish,
            &[
                (x0, inner),
                (x0, outer),
                (x1, outer),
                (x1, inner),
                (x0, inner),
            ],
            sides,
            part,
        );
    }

    /// Roue dentée autour de X. Le milieu d'une dent est à l'angle `phase`.
    pub fn gear(&mut self, finish: Finish, g: &Cog) {
        const SLICES: usize = 3;
        let (r, m) = (g.radius(), g.module);
        let (root, tip) = (r - 1.2 * m, r + 0.95 * m);
        let pitch = TAU / g.teeth as f32;
        // Flancs : large au pied, étroit en tête.
        let shape = [
            (-0.34, root),
            (-0.235, r),
            (-0.11, tip),
            (0.11, tip),
            (0.235, r),
            (0.34, root),
        ];
        let missing = |k: u32| g.broken.is_some_and(|(at, n)| k.wrapping_sub(at) < n);
        let mut outline: Vec<(f32, f32)> = Vec::with_capacity(g.teeth as usize * 6);
        for k in 0..g.teeth {
            for (a, r) in shape {
                let r = if missing(k) { root } else { r };
                outline.push((g.phase + (k as f32 + a) * pitch, r));
            }
        }
        let n = outline.len();
        let at = |slice: usize, i: usize| {
            let t = slice as f32 / SLICES as f32;
            let (a, r) = outline[i % n];
            let small = 1.0 - g.taper * t;
            around(a + g.twist * (t - 0.5)) * (r * small) + Vec3::X * (g.from + (g.to - g.from) * t)
        };
        for s in 0..SLICES {
            for i in 0..n {
                self.quad(
                    finish,
                    [at(s, i), at(s, i + 1), at(s + 1, i + 1), at(s + 1, i)],
                );
            }
        }
        for (s, x, out) in [(0, g.from, false), (SLICES, g.to, true)] {
            let bore = g.bore.max(0.0) * if out { 1.0 - g.taper } else { 1.0 };
            for i in 0..n {
                let inner = |i: usize| {
                    let p = at(s, i) - Vec3::X * x;
                    p.normalize_or_zero() * bore + Vec3::X * x
                };
                let c = [inner(i), at(s, i), at(s, i + 1), inner(i + 1)];
                let c = if out { c } else { [c[3], c[2], c[1], c[0]] };
                self.quad(finish, c);
            }
        }
        if g.bore > 0.0 {
            let end = g.bore * (1.0 - g.taper);
            self.turned(finish, &[(g.to, end), (g.from, g.bore)], 24, None);
        }
    }

    /// Boule.
    pub fn ball(&mut self, finish: Finish, at: Vec3, radius: f32, sides: usize) {
        let rows = sides / 2;
        let dir = |i: usize, k: usize| {
            let (up, turn) = (PI * i as f32 / rows as f32, TAU * k as f32 / sides as f32);
            around(turn) * up.sin() - Vec3::X * up.cos()
        };
        for i in 0..rows {
            for k in 0..sides {
                let n = [dir(i, k), dir(i, k + 1), dir(i + 1, k + 1), dir(i + 1, k)];
                self.smooth(finish, n.map(|n| at + n * radius), n);
            }
        }
    }

    /// Tube le long de `path`, ouvert aux bouts.
    pub fn tube(&mut self, finish: Finish, path: &[Vec3], radius: f32, sides: usize) {
        let radii = vec![radius; path.len()];
        self.hose(finish, path, &radii, sides);
    }

    /// Tube dont le rayon change le long de `path`.
    pub fn hose(&mut self, finish: Finish, path: &[Vec3], radii: &[f32], sides: usize) {
        if path.len() < 2 || radii.len() < path.len() {
            return;
        }
        let along = |i: usize| {
            let (a, b) = (i.saturating_sub(1), (i + 1).min(path.len() - 1));
            (path[b] - path[a]).normalize_or(Vec3::X)
        };
        // Repère transporté sans torsion.
        let mut side = along(0).any_orthonormal_vector();
        let mut rings: Vec<Vec<(Vec3, Vec3)>> = Vec::with_capacity(path.len());
        for (i, at) in path.iter().enumerate() {
            let t = along(i);
            side = (side - t * side.dot(t)).normalize_or(t.any_orthonormal_vector());
            let up = t.cross(side);
            rings.push(
                (0..=sides)
                    .map(|k| {
                        let (s, c) = (TAU * k as f32 / sides as f32).sin_cos();
                        let n = side * c + up * s;
                        (*at + n * radii[i], n)
                    })
                    .collect(),
            );
        }
        for pair in rings.windows(2) {
            for k in 0..sides {
                let q = [pair[0][k], pair[0][k + 1], pair[1][k + 1], pair[1][k]];
                self.smooth(finish, q.map(|v| v.0), q.map(|v| v.1));
            }
        }
    }

    /// Prisme le long de X : `outline` (y, z), convexe, dans le sens de rotation du vilebrequin.
    pub fn prism(&mut self, finish: Finish, outline: &[Vec2], (x0, x1): (f32, f32)) {
        let n = outline.len();
        let at = |i: usize, x: f32| Vec3::new(x, outline[i % n].x, outline[i % n].y);
        for i in 0..n {
            self.quad(finish, [at(i, x0), at(i + 1, x0), at(i + 1, x1), at(i, x1)]);
        }
        for i in 1..n.saturating_sub(1) {
            self.corner(finish, [at(0, x1), at(i, x1), at(i + 1, x1)], [Vec3::X; 3]);
            self.corner(
                finish,
                [at(0, x0), at(i + 1, x0), at(i, x0)],
                [Vec3::NEG_X; 3],
            );
        }
    }

    /// Pavé aux arêtes cassées.
    pub fn slab(&mut self, finish: Finish, low: Vec3, high: Vec3) {
        let e = ((high - low).min_element() * 0.18).min(0.006);
        let (y0, y1, z0, z1) = (low.y, high.y, low.z, high.z);
        let outline = [
            (y1, z0 + e),
            (y1, z1 - e),
            (y1 - e, z1),
            (y0 + e, z1),
            (y0, z1 - e),
            (y0, z0 + e),
            (y0 + e, z0),
            (y1 - e, z0),
        ]
        .map(Vec2::from);
        self.prism(finish, &outline, (low.x, high.x));
    }

    /// Coque le long de X, ouverte : `line` (y, z) parcourue de sorte que dehors soit à gauche,
    /// épaisse de `thick`, fermée à ses deux bouts par un voile. Les tranches sont en
    /// [`Finish::Cut`].
    pub fn shell(&mut self, finish: Finish, line: &[Vec2], thick: f32, (x0, x1): (f32, f32)) {
        let n = line.len();
        if n < 2 {
            return;
        }
        let normal = |i: usize| {
            let (a, b) = (line[i.saturating_sub(1)], line[(i + 1).min(n - 1)]);
            let t = (b - a).normalize_or_zero();
            // Dans le plan (Y, Z), le sens de rotation va de Y vers Z.
            Vec2::new(t.y, -t.x)
        };
        let inner: Vec<Vec2> = (0..n).map(|i| line[i] - normal(i) * thick).collect();
        let at = |p: Vec2, x: f32| Vec3::new(x, p.x, p.y);
        for i in 0..n - 1 {
            let (a, b, c, d) = (line[i], line[i + 1], inner[i + 1], inner[i]);
            self.quad(finish, [at(a, x0), at(b, x0), at(b, x1), at(a, x1)]);
            self.quad(finish, [at(c, x0), at(d, x0), at(d, x1), at(c, x1)]);
            for (x, out) in [(x0, false), (x1, true)] {
                let q = [at(a, x), at(b, x), at(c, x), at(d, x)];
                let q = if out { q } else { [q[3], q[2], q[1], q[0]] };
                self.quad(finish, q);
            }
        }
        for (i, first) in [(0, true), (n - 1, false)] {
            let q = [
                at(line[i], x0),
                at(line[i], x1),
                at(inner[i], x1),
                at(inner[i], x0),
            ];
            let q = if first { q } else { [q[3], q[2], q[1], q[0]] };
            // Dans le plan de coupe seulement : un bord posé sur une autre coque n'est pas scié.
            let sawn = line[i].y.abs() < thick;
            self.quad(if sawn { Finish::Cut } else { finish }, q);
        }
    }
}

/// Roue dentée à dessiner.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cog {
    /// Nombre de dents.
    pub teeth: u32,
    /// Module (m) : diamètre primitif divisé par le nombre de dents.
    pub module: f32,
    /// Début et fin le long de X (m).
    pub from: f32,
    /// Fin.
    pub to: f32,
    /// Alésage (m).
    pub bore: f32,
    /// Angle du milieu d'une dent (rad).
    pub phase: f32,
    /// Vrille de la denture d'une face à l'autre (rad).
    pub twist: f32,
    /// Part de rayon perdue d'une face à l'autre : pignon conique.
    pub taper: f32,
    /// Dents cassées : première, nombre.
    pub broken: Option<(u32, u32)>,
}

impl Cog {
    /// Roue droite de `teeth` dents.
    #[must_use]
    pub fn new(teeth: u32, module: f32, (from, to): (f32, f32)) -> Self {
        Self {
            teeth,
            module,
            from,
            to,
            bore: 0.0,
            phase: 0.0,
            twist: 0.0,
            taper: 0.0,
            broken: None,
        }
    }

    /// Rayon primitif (m).
    #[must_use]
    pub fn radius(&self) -> f32 {
        self.teeth as f32 * self.module * 0.5
    }
}

/// Trajet fermé d'une chaîne ou d'une courroie autour de poulies (centre dans le plan (Y, Z),
/// rayon) : enveloppe convexe, parcourue dans le sens de rotation du vilebrequin.
#[must_use]
pub fn wrap(pulleys: &[(Vec2, f32)]) -> Vec<Vec2> {
    const ROUND: usize = 72;
    let mut points: Vec<Vec2> = pulleys
        .iter()
        .flat_map(|(c, r)| {
            (0..ROUND).map(move |k| {
                let a = around(TAU * k as f32 / ROUND as f32);
                *c + Vec2::new(a.y, a.z) * *r
            })
        })
        .collect();
    points.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    points.dedup_by(|a, b| a.distance_squared(*b) < 1e-12);
    let turn = |o: Vec2, a: Vec2, b: Vec2| (a - o).perp_dot(b - o);
    let half = |points: &mut dyn Iterator<Item = Vec2>| {
        let mut hull: Vec<Vec2> = Vec::new();
        for p in points {
            while hull.len() > 1 && turn(hull[hull.len() - 2], hull[hull.len() - 1], p) <= 0.0 {
                hull.pop();
            }
            hull.push(p);
        }
        hull.pop();
        hull
    };
    let mut hull = half(&mut points.iter().copied());
    hull.extend(half(&mut points.iter().rev().copied()));
    hull
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Volume signé : positif si toutes les faces regardent dehors.
    fn volume(s: &Solid) -> f32 {
        let mut v = 0.0;
        for (mesh, _) in &s.groups {
            for t in mesh.indices.as_chunks::<3>().0 {
                let [a, b, c] = t.map(|i| Vec3::from(mesh.positions[i as usize]));
                v += a.cross(b).dot(c) / 6.0;
                let flat = (b - a).cross(c - a);
                for i in t {
                    let n = Vec3::from(mesh.normals[*i as usize]);
                    let way = n.dot(flat.normalize());
                    assert!(way > 0.0, "normale à l'envers : {way} en {a}, {b}, {c}");
                }
            }
        }
        v
    }

    #[test]
    fn every_shape_is_closed_and_faces_outward() {
        let near = |s: &Solid, wanted: f32, what: &str| {
            let v = volume(s);
            assert!(
                (v / wanted - 1.0).abs() < 0.12,
                "{what} : {v} pour {wanted}"
            );
        };
        let mut s = Solid::default();
        s.drum(Finish::Steel, (0.1, 0.3), 0.05, 48);
        near(&s, PI * 0.0025 * 0.2, "cylindre");
        let mut s = Solid::default();
        s.ring(Finish::Steel, (0.0, 0.1), (0.03, 0.05), 48, None);
        near(&s, PI * 0.0016 * 0.1, "bague");
        let mut s = Solid::default();
        let open = Some((0.0, TAU * 0.75));
        s.ring(Finish::Steel, (0.0, 0.1), (0.03, 0.05), 48, open);
        near(&s, PI * 0.0016 * 0.1 * 0.75, "bague ouverte");
        let mut s = Solid::default();
        let cog = Cog {
            bore: 0.01,
            ..Cog::new(32, 0.0025, (0.0, 0.02))
        };
        s.gear(Finish::Steel, &cog);
        near(
            &s,
            PI * (0.04f32.powi(2) - 0.01f32.powi(2)) * 0.02,
            "pignon",
        );
        let mut s = Solid::default();
        s.ball(Finish::Steel, Vec3::splat(0.2), 0.1, 24);
        near(&s, 4.0 / 3.0 * PI * 0.001, "bille");
        let mut s = Solid::default();
        s.slab(Finish::Steel, Vec3::ZERO, Vec3::new(0.3, 0.2, 0.1));
        near(&s, 0.006, "pavé");
        let mut s = Solid::default();
        let bow: Vec<Vec2> = (0..=16)
            .map(|k| around(PI * k as f32 / 16.0))
            .map(|a| Vec2::new(a.y, a.z) * 0.1)
            .collect();
        s.shell(Finish::Cast, &bow, 0.01, (0.0, 0.2));
        near(&s, PI * 0.5 * (0.01 - 0.0081) * 0.2, "coque");
    }

    #[test]
    fn a_belt_wraps_its_pulleys() {
        let path = wrap(&[(Vec2::ZERO, 0.05), (Vec2::new(0.4, 0.0), 0.05)]);
        let long: f32 = (0..path.len())
            .map(|i| path[i].distance(path[(i + 1) % path.len()]))
            .sum();
        assert!((long - (0.8 + TAU * 0.05)).abs() < 2e-3, "{long}");
        let area: f32 = (0..path.len())
            .map(|i| path[i].perp_dot(path[(i + 1) % path.len()]) * 0.5)
            .sum();
        assert!(area > 0.0, "parcourue dans le sens du moteur");
    }
}
