//! Pièces de machine (phase 209) : le modèle d'une pièce se déduit de ses mesures, dents comprises.
//!
//! Nom : `@machine/<vue>/<pièce en JSON>`. La vue dit quelle moitié dessiner : celle qui tourne ou
//! celle qui reste en place. Repère de la pièce : elle tourne autour de Z, ou coulisse le long de X.

use std::f32::consts::{PI, TAU};

use glam::{Vec2, Vec3};
use se_ecs::{PartKind, ToolKind};

use super::{MaterialData, MeshData, ModelData, Skeleton, Vertex3d};

/// Moitié d'une pièce.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PartView {
    /// Ce qui tourne ou coulisse.
    Moving,
    /// Ce qui ne bouge pas : carcasse, guides, étrier.
    Fixed,
    /// Porte-satellites d'un train planétaire.
    Carrier,
    /// Couronne d'un train planétaire.
    Ring,
    /// Pendule d'une horloge, qui se balance autour de Z.
    Pendulum,
    /// Outil mené par un coulisseau : une lame droite.
    Straight,
}

const VIEWS: [(PartView, &str); 6] = [
    (PartView::Moving, "mobile"),
    (PartView::Fixed, "fixe"),
    (PartView::Carrier, "porte"),
    (PartView::Ring, "couronne"),
    (PartView::Pendulum, "pendule"),
    (PartView::Straight, "droit"),
];

const PREFIX: &str = "@machine/";

/// Nom du modèle de `part`, à donner à la bibliothèque de modèles. `wood` : pièce en bois. Les
/// commandes (marche, gaz, charge…) n'y changent rien.
#[must_use]
pub fn machine_model(part: &PartKind, view: PartView, wood: bool) -> String {
    let mut part = part.clone();
    match &mut part {
        PartKind::Motor { on, .. } => *on = 1.0,
        PartKind::Engine { throttle, .. } => *throttle = 1.0,
        PartKind::Handle { force, turn, .. } => (*force, *turn) = (0.0, 1.0),
        PartKind::WaterWheel { flow, .. } => *flow = None,
        PartKind::Spring {
            torque,
            rate,
            turns,
        } => (*torque, *rate, *turns) = (0.0, 0.0, 0.0),
        PartKind::Slider { mass, .. } => *mass = 0.0,
        PartKind::Ratchet { lifted, .. } => *lifted = false,
        PartKind::Brake { torque, on, .. } => (*torque, *on) = (0.0, 0.0),
        PartKind::Drum {
            rope,
            lines,
            sheaves,
            sheave_loss,
            ..
        } => (*rope, *lines, *sheaves, *sheave_loss) = (None, 1, 0, 0.0),
        PartKind::Pump { max_bar, .. } => *max_bar = 0.0,
        PartKind::Valve { open, check } => (*open, *check) = (0.0, true),
        PartKind::Cylinder { leak, .. } => *leak = 0.0,
        PartKind::Tool {
            watts, rpm, load, ..
        } => (*watts, *rpm, *load) = (0.0, 0.0, 1.0),
        _ => {}
    }
    let view = (VIEWS.iter())
        .find(|(v, _)| *v == view)
        .map_or("mobile", |(_, name)| name);
    let stuff = if wood { "bois" } else { "metal" };
    let json = serde_json::to_string(&part).unwrap_or_default();
    format!("{PREFIX}{view}/{stuff}/{json}")
}

pub(super) fn machinery(name: &str) -> Option<ModelData> {
    let mut words = name.strip_prefix(PREFIX)?.splitn(3, '/');
    let view = words.next()?;
    let view = VIEWS.iter().find(|(_, n)| *n == view)?.0;
    let wood = words.next()? == "bois";
    let mut part: PartKind = serde_json::from_str(words.next()?).ok()?;
    countable(&mut part);
    let mut kit = Kit {
        parts: Vec::new(),
        body: if wood { Mat::Wood } else { Mat::Steel },
    };
    match view {
        PartView::Moving => moving(&mut kit, &part),
        PartView::Fixed => fixed(&mut kit, &part),
        PartView::Carrier | PartView::Ring => planetary(&mut kit, &part, view),
        PartView::Pendulum => pendulum(&mut kit, &part),
        PartView::Straight => blade(&mut kit, &part),
    }
    Some(kit.build(name))
}

/// Plus grand nombre de dents, de filets ou d'ailes dessiné : serrés à ce point, on ne les
/// distingue plus.
const MOST: u32 = 2_000;

/// Borne ce qui se dessine pièce par pièce, à taille égale. Un engrenage d'un milliard de dents
/// demandait 96 Go et fermait le programme.
fn countable(part: &mut PartKind) {
    let cap = |count: &mut u32, size: Option<&mut f32>| {
        if *count > MOST {
            if let Some(size) = size {
                *size *= *count as f32 / MOST as f32;
            }
            *count = MOST;
        }
    };
    match part {
        PartKind::Gear { teeth, module, .. } | PartKind::Rack { teeth, module } => {
            cap(teeth, Some(module));
        }
        PartKind::Sprocket { teeth, pitch } => cap(teeth, Some(pitch)),
        PartKind::Ratchet { teeth, .. } | PartKind::Escapement { teeth, .. } => cap(teeth, None),
        PartKind::Windmill { blades, .. } => cap(blades, None),
        PartKind::Worm { starts, .. } => cap(starts, None),
        PartKind::Planetary { sun, ring, .. } => {
            cap(sun, None);
            cap(ring, None);
        }
        PartKind::Drum { lines, sheaves, .. } => {
            cap(lines, None);
            cap(sheaves, None);
        }
        _ => {}
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mat {
    Steel,
    Bright,
    Iron,
    Wood,
    DarkWood,
    Brass,
    Blue,
    Red,
    Stone,
    Cloth,
    Rubber,
}

impl Mat {
    fn data(self) -> MaterialData {
        let (name, [r, g, b], metallic, roughness) = match self {
            Self::Steel => ("acier", [0.42, 0.43, 0.45], 1.0, 0.42),
            Self::Bright => ("acier poli", [0.62, 0.63, 0.65], 1.0, 0.2),
            Self::Iron => ("fonte", [0.05, 0.055, 0.06], 0.4, 0.6),
            Self::Wood => ("chêne", [0.36, 0.21, 0.1], 0.0, 0.8),
            Self::DarkWood => ("chêne mouillé", [0.17, 0.1, 0.05], 0.0, 0.7),
            Self::Brass => ("laiton", [0.78, 0.55, 0.22], 1.0, 0.3),
            Self::Blue => ("peinture bleue", [0.03, 0.13, 0.28], 0.0, 0.4),
            Self::Red => ("peinture rouge", [0.45, 0.04, 0.02], 0.0, 0.4),
            Self::Stone => ("meulière", [0.5, 0.45, 0.37], 0.0, 0.95),
            Self::Cloth => ("toile", [0.74, 0.68, 0.55], 0.0, 0.95),
            Self::Rubber => ("caoutchouc", [0.02, 0.02, 0.02], 0.0, 0.8),
        };
        MaterialData {
            name: name.to_owned(),
            base_color: [r, g, b, 1.0],
            metallic,
            roughness,
            ..MaterialData::default()
        }
    }
}

/// Une pièce en construction : un maillage par matière.
struct Kit {
    parts: Vec<(Mat, MeshData)>,
    body: Mat,
}

/// Un point sur un profil tient à l'arrondi si la pente tourne de moins que cela (cosinus).
const SMOOTH: f32 = 0.85;

impl Kit {
    fn mesh(&mut self, mat: Mat) -> &mut MeshData {
        let i = (self.parts.iter())
            .position(|(m, _)| *m == mat)
            .unwrap_or(self.parts.len());
        if i == self.parts.len() {
            self.parts.push((mat, MeshData::empty(&mat.data().name, i)));
        }
        &mut self.parts[i].1
    }

    fn build(self, name: &str) -> ModelData {
        let (materials, meshes) = self.parts.into_iter().map(|(m, d)| (m.data(), d)).unzip();
        ModelData {
            origin: name.to_owned(),
            meshes,
            materials,
            images: Vec::new(),
            skeleton: Skeleton::default(),
            notes: Vec::new(),
            lods: Vec::new(),
        }
    }

    /// Quatre coins et leurs normales ; les triangles se tournent seuls vers l'extérieur.
    fn quad(&mut self, mat: Mat, p: [Vec3; 4], n: [Vec3; 4]) {
        let mesh = self.mesh(mat);
        let start = mesh.vertices.len() as u32;
        for (p, n) in p.iter().zip(n) {
            // Une matière sans image : la coordonnée suit la plus grande des deux étendues.
            mesh.vertices.push(Vertex3d {
                position: p.to_array(),
                normal: n.normalize_or(Vec3::Z).to_array(),
                uv: [p.x + p.z, p.y + p.z],
            });
        }
        for [a, b, c] in [[0, 1, 2], [0, 2, 3]] {
            let face = (p[b] - p[a]).cross(p[c] - p[a]);
            if face.length_squared() < 1e-18 {
                continue;
            }
            let out = face.dot(n[a] + n[b] + n[c]) > 0.0;
            let [a, b, c] = [a, b, c].map(|i| start + i as u32);
            mesh.indices.extend(if out { [a, b, c] } else { [a, c, b] });
        }
    }

    /// Pièce plate : contour `outer`, percée de `inner` (même nombre de points), de `z0` à `z1`.
    /// `taper` : taille du contour en `z1`, en part de celle en `z0`.
    fn plate(&mut self, mat: Mat, [outer, inner]: [&[Vec2]; 2], [z0, z1]: [f32; 2], taper: f32) {
        let n = outer.len();
        let hole = |i: usize| inner.get(i).copied().unwrap_or(Vec2::ZERO);
        let at = |p: Vec2, z: f32, k: f32| (p * k).extend(z);
        for (z, k, way) in [(z0, 1.0, -Vec3::Z), (z1, taper, Vec3::Z)] {
            for i in 0..n {
                let j = (i + 1) % n;
                let p = [
                    at(outer[i], z, k),
                    at(outer[j], z, k),
                    at(hole(j), z, k),
                    at(hole(i), z, k),
                ];
                self.quad(mat, p, [way; 4]);
            }
        }
        for (line, out) in [(outer, 1.0), (inner, -1.0)] {
            let n = line.len();
            if n == 0 {
                continue;
            }
            // Sens du contour : direct.
            let face = |i: usize| {
                let d = line[(i + 1) % n] - line[i % n];
                Vec2::new(d.y, -d.x).normalize_or_zero() * out
            };
            for i in 0..n {
                let j = (i + 1) % n;
                let own = face(i);
                let soft = |other: Vec2| {
                    if own.dot(other) > SMOOTH {
                        (own + other).extend(0.0)
                    } else {
                        own.extend(0.0)
                    }
                };
                let (a, b) = (soft(face(i + n - 1)), soft(face(i + 1)));
                let p = [
                    at(line[i], z0, 1.0),
                    at(line[j], z0, 1.0),
                    at(line[j], z1, taper),
                    at(line[i], z1, taper),
                ];
                self.quad(mat, p, [a, b, b, a]);
            }
        }
    }

    fn disc(&mut self, mat: Mat, radius: f32, hole: f32, z: [f32; 2]) {
        let sides = around(radius);
        let outer = circle(radius, sides);
        let inner = if hole > 0.0 {
            circle(hole, sides)
        } else {
            Vec::new()
        };
        self.plate(mat, [&outer, &inner], z, 1.0);
    }

    /// Solide de révolution autour de Z : `profile` va de [rayon, z] en [rayon, z].
    fn lathe(&mut self, mat: Mat, profile: &[[f32; 2]]) {
        let most = profile.iter().fold(0.0_f32, |m, p| m.max(p[0]));
        let sides = around(most);
        for p in profile.windows(2) {
            let ([r0, z0], [r1, z1]) = (p[0], p[1]);
            let slope = Vec2::new(z1 - z0, r0 - r1);
            for i in 0..sides {
                let [a, b] = [i, i + 1].map(|i| Vec2::from_angle(i as f32 / sides as f32 * TAU));
                let normal = |d: Vec2| (d * slope.x).extend(slope.y);
                let p = [
                    (a * r0).extend(z0),
                    (b * r0).extend(z0),
                    (b * r1).extend(z1),
                    (a * r1).extend(z1),
                ];
                self.quad(mat, p, [normal(a), normal(b), normal(b), normal(a)]);
            }
        }
    }

    /// Cylindre plein le long de Z.
    fn rod(&mut self, mat: Mat, radius: f32, [z0, z1]: [f32; 2]) {
        let c = (0.12 * radius).min(0.2 * (z1 - z0));
        self.lathe(
            mat,
            &[
                [0.0, z0],
                [radius - c, z0],
                [radius, z0 + c],
                [radius, z1 - c],
                [radius - c, z1],
                [0.0, z1],
            ],
        );
    }

    /// Poutre de `a` à `b`, large de `size.x` dans le sens de `side` et épaisse de `size.y`.
    fn beam(&mut self, mat: Mat, a: Vec3, b: Vec3, side: Vec3, size: Vec2) {
        let along = (b - a).normalize_or(Vec3::X);
        let u = (side - along * side.dot(along)).normalize_or(along.any_orthonormal_vector());
        let v = along.cross(u);
        let (u, v) = (u * 0.5 * size.x, v * 0.5 * size.y);
        for (p, q, n) in [(u, v, u), (-u, v, -u), (v, u, v), (-v, u, -v)] {
            self.quad(mat, [a + p + q, a + p - q, b + p - q, b + p + q], [n; 4]);
        }
        for (end, n) in [(a, -along), (b, along)] {
            self.quad(
                mat,
                [end + u + v, end - u + v, end - u - v, end + u - v],
                [n; 4],
            );
        }
    }

    fn block(&mut self, mat: Mat, low: Vec3, high: Vec3) {
        let middle = 0.5 * (low + high);
        let size = high - low;
        self.beam(
            mat,
            middle.with_x(low.x),
            middle.with_x(high.x),
            Vec3::Y,
            Vec2::new(size.y, size.z),
        );
    }

    /// Cylindre de `a` à `b`.
    fn pipe(&mut self, mat: Mat, a: Vec3, b: Vec3, radius: f32) {
        let along = (b - a).normalize_or(Vec3::X);
        let u = along.any_orthonormal_vector();
        let v = along.cross(u);
        let sides = around(radius).min(32);
        for i in 0..sides {
            let [p, q] = [i, i + 1].map(|i| {
                let (s, c) = (i as f32 / sides as f32 * TAU).sin_cos();
                u * c + v * s
            });
            self.quad(
                mat,
                [
                    a + p * radius,
                    a + q * radius,
                    b + q * radius,
                    b + p * radius,
                ],
                [p, q, q, p],
            );
            for (end, n) in [(a, -along), (b, along)] {
                self.quad(mat, [end, end + p * radius, end + q * radius, end], [n; 4]);
            }
        }
    }
}

/// Côtés d'un rond de ce rayon : ses facettes ne se voient pas.
fn around(radius: f32) -> usize {
    ((radius * 40.0).sqrt() * 24.0).clamp(20.0, 96.0) as usize
}

fn circle(radius: f32, sides: usize) -> Vec<Vec2> {
    (0..sides)
        .map(|i| Vec2::from_angle(i as f32 / sides as f32 * TAU) * radius)
        .collect()
}

/// Points par dent.
const PER_TOOTH: usize = 12;

/// Contour d'une denture en développante de cercle (angle de pression 20°), une dent sur +X.
/// `feet` et `tips` : creux et saillie, en modules.
fn toothed(teeth: u32, module: f32, [feet, tips]: [f32; 2], turn: f32) -> Vec<Vec2> {
    let z = teeth.max(3) as f32;
    let pitch = 0.5 * z * module;
    let base = pitch * 20.0_f32.to_radians().cos();
    let inv = |r: f32| {
        let a = (base / r.max(base)).clamp(-1.0, 1.0).acos();
        a.tan() - a
    };
    let (low, high) = (
        (pitch - feet * module).max(0.2 * pitch),
        pitch + tips * module,
    );
    // Un rien de jeu entre les flancs.
    let half = |r: f32| (0.48 * PI / z + inv(pitch) - inv(r)).max(0.06 / z);
    let mut out = Vec::with_capacity(teeth as usize * PER_TOOTH);
    let flank = PER_TOOTH / 2 - 1;
    for i in 0..teeth.max(3) {
        let middle = i as f32 / z * TAU + turn;
        let mut put = |angle: f32, r: f32| out.push(Vec2::from_angle(middle + angle) * r);
        put(-0.5 * TAU / z, low);
        for k in 0..flank {
            let r = low + (high - low) * k as f32 / (flank - 1) as f32;
            put(-half(r), r);
        }
        put(0.0, high);
        for k in (0..flank).rev() {
            let r = low + (high - low) * k as f32 / (flank - 1) as f32;
            put(half(r), r);
        }
    }
    out
}

/// Trou de même nombre de points qu'un contour denté.
fn hole_like(outer: &[Vec2], radius: f32) -> Vec<Vec2> {
    outer
        .iter()
        .map(|p| p.normalize_or(Vec2::X) * radius)
        .collect()
}

/// Bras et moyeu d'une roue dont la jante commence à `rim`.
fn web(kit: &mut Kit, mat: Mat, rim: f32, axle: f32, width: f32) {
    let hub = (2.2 * axle).min(0.6 * rim);
    let w = 0.5 * width;
    kit.disc(mat, hub, 0.0, [-1.1 * w, 1.1 * w]);
    if rim < 3.0 * hub {
        kit.disc(mat, rim * 1.002, 0.0, [-0.45 * w, 0.45 * w]);
        return;
    }
    let count = if rim > 1.0 { 8 } else { 5 };
    for i in 0..count {
        let d = Vec2::from_angle(i as f32 / count as f32 * TAU).extend(0.0);
        let size = Vec2::new((0.16 * rim).min(1.6 * hub), 0.8 * w);
        kit.beam(mat, d * hub * 0.8, d * rim * 1.01, d.cross(Vec3::Z), size);
    }
}

fn spur(kit: &mut Kit, teeth: u32, module: f32, width: f32, bevel: f32) {
    let mat = kit.body;
    let pitch = 0.5 * teeth as f32 * module;
    let outer = toothed(teeth, module, [1.25, 1.0], 0.0);
    let w = 0.5 * width;
    let axle = (0.14 * pitch).min(0.08).max(0.7 * module);
    if bevel > 0.0 {
        // La pointe du cône est du côté +Z.
        let half = bevel.to_radians();
        let long = pitch / half.sin();
        let taper = (1.0 - width / long).max(0.3);
        let deep = width * half.cos();
        let z = [0.0, deep];
        let inner = hole_like(&outer, axle);
        kit.plate(mat, [&outer, &inner], z, taper);
        kit.disc(mat, 2.0 * axle, 0.0, [-0.6 * deep, 0.0]);
        return;
    }
    let rim = pitch - 1.25 * module - 1.8 * module;
    if rim > 3.5 * axle {
        kit.plate(mat, [&outer, &hole_like(&outer, rim)], [-w, w], 1.0);
        web(kit, mat, rim, axle, width);
    } else {
        kit.plate(mat, [&outer, &[]], [-w, w], 1.0);
        kit.disc(mat, 1.7 * axle, 0.0, [-1.15 * w, 1.15 * w]);
    }
}

fn ring_gear(kit: &mut Kit, teeth: u32, module: f32, width: f32) {
    let pitch = 0.5 * teeth as f32 * module;
    // Les creux d'une couronne ont la forme des dents d'une roue.
    let inner = toothed(teeth, module, [1.0, 1.25], PI / teeth.max(3) as f32);
    let outer = hole_like(&inner, pitch + 3.0 * module);
    let w = 0.5 * width;
    kit.plate(kit.body, [&outer, &inner], [-w, w], 1.0);
}

fn moving(kit: &mut Kit, part: &PartKind) {
    let body = kit.body;
    let reach = part.reach();
    match *part {
        PartKind::Motor { .. } | PartKind::Engine { .. } => {
            kit.rod(Mat::Bright, 0.2 * reach, [-1.35 * reach, 1.75 * reach]);
            if matches!(part, PartKind::Engine { .. }) {
                kit.disc(Mat::Iron, 0.85 * reach, 0.0, [1.25 * reach, 1.4 * reach]);
            }
        }
        PartKind::Handle { radius, .. } => {
            let thick = (0.09 * radius).max(0.012);
            kit.rod(Mat::Steel, 0.9 * thick, [-0.3 * radius, 0.3 * radius]);
            let z = 0.25 * radius;
            kit.beam(
                Mat::Steel,
                Vec3::new(-1.2 * thick, 0.0, z),
                Vec3::new(radius + thick, 0.0, z),
                Vec3::Y,
                Vec2::new(1.6 * thick, 0.8 * thick),
            );
            let at = Vec3::new(radius, 0.0, z);
            kit.pipe(Mat::Steel, at, at + Vec3::Z * 0.16, 0.35 * thick);
            kit.pipe(Mat::Wood, at + Vec3::Z * 0.03, at + Vec3::Z * 0.15, 0.017);
        }
        PartKind::WaterWheel { radius, width, .. } => water_wheel(kit, radius, width),
        PartKind::Windmill { radius, blades } => sails(kit, radius, blades),
        PartKind::Spring { .. } => {
            kit.rod(Mat::Bright, 0.008, [-0.04, 0.06]);
            let turns = 5.0;
            let at = |k: usize| {
                let t = k as f32 / 96.0;
                Vec2::from_angle(t * turns * TAU).extend(0.0) * (0.012 + 0.075 * t)
            };
            for k in 0..96 {
                let (a, b) = (at(k), at(k + 1));
                kit.beam(Mat::Bright, a, b, Vec3::Z, Vec2::new(0.03, 0.002));
            }
        }
        PartKind::Gear {
            teeth,
            module,
            width,
            bevel,
            ring,
        } => {
            if ring {
                ring_gear(kit, teeth, module, width);
            } else {
                spur(kit, teeth, module, width, bevel);
            }
        }
        PartKind::Worm {
            starts,
            module,
            radius,
        } => thread(
            kit,
            [radius - 1.2 * module, radius + module],
            PI * module * starts.max(1) as f32,
            starts.max(1),
            (12.0 * module).max(2.0 * radius),
        ),
        PartKind::Screw { pitch, radius } => {
            let deep = (0.3 * pitch).min(0.3 * radius);
            thread(kit, [radius - deep, radius + deep], pitch, 1, 24.0 * pitch);
        }
        PartKind::Planetary { .. } => planetary(kit, part, PartView::Moving),
        PartKind::Wheel { radius, width } => {
            let w = 0.5 * width;
            let thin = (0.05 * radius).max(0.004);
            let lip = 0.6 * thin;
            kit.lathe(
                body,
                &[
                    [radius - 2.0 * thin, -w - lip],
                    [radius + lip, -w - lip],
                    [radius + lip, -w],
                    [radius, -w],
                    [radius, w],
                    [radius + lip, w],
                    [radius + lip, w + lip],
                    [radius - 2.0 * thin, w + lip],
                    [radius - 2.0 * thin, -w - lip],
                ],
            );
            web(
                kit,
                body,
                radius - 2.0 * thin,
                (0.14 * radius).min(0.05),
                0.6 * width,
            );
        }
        PartKind::Sprocket { teeth, pitch } => {
            let r = part.pitch_radius();
            let outer = toothed(teeth, 2.0 * r / teeth.max(3) as f32, [0.95, 0.65], 0.0);
            let w = 0.22 * pitch;
            let axle = (0.18 * r).max(0.3 * pitch);
            kit.plate(body, [&outer, &hole_like(&outer, 0.72 * r)], [-w, w], 1.0);
            web(kit, body, 0.72 * r, axle, 2.0 * w);
        }
        PartKind::Rack { teeth, module } => {
            let step = PI * module;
            let half = 0.5 * step * teeth as f32;
            let w = 5.0 * module;
            kit.block(
                body,
                Vec3::new(-half, -4.0 * module, -w),
                Vec3::new(half, -1.25 * module, w),
            );
            let first = -(teeth as i32 / 2);
            for i in 0..teeth as i32 {
                let x = (first + i) as f32 * step;
                let (low, high) = (0.25 * step + 0.455 * module, 0.25 * step - 0.364 * module);
                let p = |sx: f32, y: f32, z: f32| Vec3::new(x + sx, y, z);
                let (a, b) = (-1.25 * module, module);
                for side in [-1.0, 1.0] {
                    kit.quad(
                        body,
                        [
                            p(side * low, a, -w),
                            p(side * low, a, w),
                            p(side * high, b, w),
                            p(side * high, b, -w),
                        ],
                        [Vec3::new(side, 0.36, 0.0); 4],
                    );
                    kit.quad(
                        body,
                        [
                            p(-low, a, side * w),
                            p(low, a, side * w),
                            p(high, b, side * w),
                            p(-high, b, side * w),
                        ],
                        [Vec3::Z * side; 4],
                    );
                }
                kit.quad(
                    body,
                    [
                        p(-high, b, -w),
                        p(high, b, -w),
                        p(high, b, w),
                        p(-high, b, w),
                    ],
                    [Vec3::Y; 4],
                );
            }
        }
        PartKind::Crank { radius, .. } => {
            let t = (0.14 * radius).max(0.01);
            kit.rod(Mat::Bright, 1.2 * t, [-3.0 * t, t]);
            kit.disc(Mat::Iron, radius + 2.2 * t, 0.0, [-0.8 * t, 0.8 * t]);
            let pin = Vec3::X * radius;
            kit.pipe(Mat::Bright, pin, pin + Vec3::Z * 3.2 * t, 0.7 * t);
        }
        PartKind::Cam { radius, lift } => {
            let outer: Vec<Vec2> = (0..72)
                .map(|i| {
                    let a = i as f32 / 72.0 * TAU;
                    Vec2::from_angle(a) * (radius + 0.5 * lift * (1.0 - a.cos()))
                })
                .collect();
            let w = (0.25 * radius).max(0.006);
            kit.plate(body, [&outer, &[]], [-w, w], 1.0);
            kit.disc(body, 0.45 * radius, 0.0, [-1.6 * w, 1.6 * w]);
        }
        PartKind::Slider { stroke, .. } => {
            let s = 0.22 * stroke;
            kit.block(
                Mat::Iron,
                Vec3::new(-s, -0.5 * s, -0.5 * s),
                Vec3::new(s, 0.5 * s, 0.5 * s),
            );
            kit.pipe(
                Mat::Bright,
                Vec3::Z * -0.75 * s,
                Vec3::Z * 0.75 * s,
                0.2 * s,
            );
        }
        PartKind::Ratchet { teeth, radius, .. } => {
            let z = teeth.max(3) as f32;
            let deep = 1.6 * radius / z;
            let outer: Vec<Vec2> = (0..teeth.max(3))
                .flat_map(|i| {
                    let a = i as f32 / z * TAU;
                    // Le sens positif présente la pente au cliquet.
                    [
                        Vec2::from_angle(a) * radius,
                        Vec2::from_angle(a + 0.04 * TAU / z) * (radius - deep),
                        Vec2::from_angle(a + 0.5 * TAU / z) * (radius - 0.5 * deep),
                    ]
                })
                .collect();
            let w = 0.12 * radius;
            kit.plate(body, [&outer, &[]], [-w, w], 1.0);
            kit.disc(body, 0.3 * radius, 0.0, [-1.6 * w, 1.6 * w]);
        }
        PartKind::Brake { radius, .. } => {
            let w = 0.05 * radius;
            kit.disc(Mat::Steel, radius, 0.55 * radius, [-w, w]);
            kit.disc(Mat::Iron, 0.56 * radius, 0.0, [-0.6 * w, 2.0 * w]);
            for i in 0..5 {
                let at = Vec2::from_angle(i as f32 / 5.0 * TAU).extend(0.0) * 0.35 * radius;
                kit.pipe(Mat::Bright, at, at + Vec3::Z * 3.4 * w, 0.05 * radius);
            }
        }
        PartKind::Flywheel { radius, width } => {
            let w = 0.5 * width;
            kit.disc(Mat::Iron, radius, 0.8 * radius, [-w, w]);
            web(
                kit,
                Mat::Iron,
                0.8 * radius,
                (0.09 * radius).min(0.08),
                width,
            );
        }
        PartKind::Shaft { radius, length } => {
            kit.rod(body, radius, [-0.5 * length, 0.5 * length]);
        }
        PartKind::Escapement { teeth, .. } => {
            let z = teeth.max(3) as f32;
            let outer: Vec<Vec2> = (0..teeth.max(3))
                .flat_map(|i| {
                    let a = |t: f32| Vec2::from_angle((i as f32 + t) / z * TAU);
                    [a(0.0) * reach, a(0.14) * reach * 0.8, a(0.6) * reach * 0.76]
                })
                .collect();
            let w = 0.02 * reach;
            let inner = hole_like(&outer, 0.66 * reach);
            kit.plate(Mat::Brass, [&outer, &inner], [-w, w], 1.0);
            web(kit, Mat::Brass, 0.66 * reach, 0.05 * reach, 2.0 * w);
        }
        PartKind::Drum { radius, width, .. } => {
            let w = 0.5 * width;
            let flange = 0.03 * width;
            for side in [-1.0, 1.0] {
                let (a, b) = (side * w, side * (w + flange));
                kit.disc(body, 1.45 * radius, 0.0, [a.min(b), a.max(b)]);
            }
            // Le câble enroulé affleure au rayon utile.
            let turns = (width / (0.12 * radius)).round().clamp(6.0, 60.0);
            let step = width / turns;
            let coil: Vec<[f32; 2]> = (0..=turns as usize * 4)
                .map(|k| {
                    let t = k as f32 / 4.0;
                    let up = (t.fract() * PI).sin();
                    [radius - 0.5 * step * (1.0 - up), -w + t * step]
                })
                .collect();
            kit.lathe(Mat::Steel, &coil);
            kit.rod(
                Mat::Bright,
                0.22 * radius,
                [-w - 0.5 * radius, w + 0.5 * radius],
            );
        }
        PartKind::Cylinder {
            bore, rod, stroke, ..
        } => {
            let closed = 1.3 * stroke;
            kit.pipe(
                Mat::Bright,
                Vec3::X * 0.12 * stroke,
                Vec3::X * (closed - bore * 0.5),
                0.5 * rod,
            );
            let eye = Vec3::X * closed;
            kit.pipe(
                Mat::Iron,
                eye - Vec3::Z * 0.4 * bore,
                eye + Vec3::Z * 0.4 * bore,
                0.6 * bore,
            );
        }
        PartKind::Pump { .. } => kit.rod(Mat::Bright, 0.016, [-0.16, 0.06]),
        PartKind::Valve { .. } => {}
        PartKind::Tool { kind, radius, .. } => tool(kit, kind, radius),
    }
}

fn tool(kit: &mut Kit, kind: ToolKind, radius: f32) {
    match kind {
        ToolKind::Saw => {
            let teeth = (radius * 90.0).clamp(18.0, 60.0) as u32;
            let z = teeth as f32;
            let outer: Vec<Vec2> = (0..teeth)
                .flat_map(|i| {
                    let a = |t: f32| Vec2::from_angle((i as f32 + t) / z * TAU);
                    [
                        a(0.0) * radius,
                        a(0.08) * radius * 0.94,
                        a(0.4) * radius * 0.93,
                        a(0.7) * radius * 0.96,
                    ]
                })
                .collect();
            let w = 0.004_f32.max(0.006 * radius);
            kit.plate(Mat::Bright, [&outer, &[]], [-w, w], 1.0);
            kit.disc(Mat::Iron, 0.22 * radius, 0.0, [-5.0 * w, 5.0 * w]);
        }
        ToolKind::Millstone => {
            let w = 0.18 * radius;
            kit.disc(Mat::Stone, radius, 0.16 * radius, [0.02 * radius, 2.0 * w]);
            kit.disc(Mat::Iron, 0.17 * radius, 0.0, [0.0, 2.1 * w]);
            for i in 0..12 {
                let d = Vec2::from_angle(i as f32 / 12.0 * TAU).extend(0.0);
                let up = Vec3::Z * 2.0 * w;
                kit.beam(
                    Mat::Iron,
                    d * 0.2 * radius + up,
                    d * 0.98 * radius + up,
                    d.cross(Vec3::Z),
                    Vec2::new(0.02 * radius, 0.006 * radius),
                );
            }
        }
        ToolKind::Fan => {
            kit.rod(Mat::Iron, 0.18 * radius, [-0.12 * radius, 0.14 * radius]);
            for i in 0..6 {
                let d = Vec2::from_angle(i as f32 / 6.0 * TAU);
                let (d, side) = (d.extend(0.0), d.perp().extend(0.0));
                let pitch = (side + Vec3::Z * 0.55).normalize();
                kit.beam(
                    Mat::Blue,
                    d * 0.15 * radius,
                    d * 0.92 * radius,
                    pitch,
                    Vec2::new(0.42 * radius, 0.015 * radius),
                );
            }
        }
        ToolKind::Generator => {
            kit.rod(Mat::Bright, 0.18 * radius, [-1.7 * radius, 1.35 * radius]);
        }
    }
}

/// Vis : un noyau et son filet à droite, crête à l'angle zéro en `z` = 0.
fn thread(kit: &mut Kit, [low, high]: [f32; 2], lead: f32, starts: u32, length: f32) {
    let low = low.max(0.3 * high);
    let half = 0.5 * length;
    kit.rod(Mat::Bright, low, [-half - low, half + low]);
    let each = lead / starts as f32;
    let (foot, tip) = (0.34 * each, 0.16 * each);
    let steps = 28.0;
    let count = (length / lead * steps).min(20_000.0) as i32;
    for s in 0..starts {
        let shift = s as f32 / starts as f32 * TAU;
        let ring = |k: i32| {
            let a = k as f32 / steps * TAU;
            let z = a / TAU * lead;
            let d = Vec2::from_angle(a + shift).extend(0.0);
            // Le filet meurt aux deux bouts.
            let fade = (((half - z.abs()) / each).clamp(0.0, 1.0)).max(0.02);
            let top = low + (high - low) * fade;
            let at = |r: f32, dz: f32| d * r + Vec3::Z * (z + dz);
            (
                d,
                [
                    at(low * 0.98, -foot),
                    at(top, -tip),
                    at(top, tip),
                    at(low * 0.98, foot),
                ],
            )
        };
        for k in -count / 2..count / 2 {
            let ((d0, a), (d1, b)) = (ring(k), ring(k + 1));
            for i in 0..3 {
                let lean = [-1.2, 0.0, 1.2][i];
                let n = [d0 + Vec3::Z * lean, d1 + Vec3::Z * lean];
                kit.quad(
                    Mat::Bright,
                    [a[i], a[i + 1], b[i + 1], b[i]],
                    [n[0], n[0], n[1], n[1]],
                );
            }
        }
    }
}

fn water_wheel(kit: &mut Kit, radius: f32, width: f32) {
    let w = 0.5 * width;
    let deep = (0.18 * radius).min(0.45);
    let board = (0.02 * radius).clamp(0.015, 0.05);
    for side in [-1.0, 1.0] {
        let (a, b) = (side * w, side * (w - board));
        kit.disc(Mat::Wood, radius, radius - deep, [a.min(b), a.max(b)]);
        for i in 0..8 {
            let d = Vec2::from_angle(i as f32 / 8.0 * TAU).extend(0.0);
            let z = Vec3::Z * side * (w - 0.5 * board);
            kit.beam(
                Mat::Wood,
                z,
                z + d * (radius - 0.5 * deep),
                d.cross(Vec3::Z),
                Vec2::new(0.07 * radius, 1.6 * board),
            );
        }
    }
    // Fond des augets, puis leurs planches coudées, qui tiennent l'eau du côté qui descend.
    kit.disc(
        Mat::DarkWood,
        radius - deep + board,
        radius - deep,
        [-w + board, w - board],
    );
    let count = (radius * 14.0).clamp(12.0, 48.0) as usize;
    for i in 0..count {
        let a = i as f32 / count as f32 * TAU;
        let at = |t: f32, r: f32| Vec2::from_angle(a + t * TAU / count as f32).extend(0.0) * r;
        let elbow = at(0.05, radius - 0.45 * deep);
        for (p, q) in [
            (at(0.0, radius - deep), elbow),
            (elbow, at(-0.6, radius - 0.01)),
        ] {
            kit.beam(
                Mat::DarkWood,
                p,
                q,
                Vec3::Z,
                Vec2::new(width - 2.0 * board, 0.7 * board),
            );
        }
    }
    kit.rod(
        Mat::Wood,
        0.07 * radius,
        [-w - 0.1 * radius, w + 0.1 * radius],
    );
    for side in [-1.0, 1.0] {
        let z = side * (w + 0.02 * radius);
        kit.disc(Mat::Iron, 0.076 * radius, 0.0, [z - 0.01, z + 0.01]);
    }
}

fn sails(kit: &mut Kit, radius: f32, blades: u32) {
    let axle = (0.035 * radius).max(0.02);
    kit.rod(Mat::Wood, 1.6 * axle, [-4.0 * axle, 3.0 * axle]);
    let count = blades.clamp(2, 24);
    let wide = (1.6 * radius / count as f32).min(0.24 * radius);
    for i in 0..count {
        let d = Vec2::from_angle(i as f32 / count as f32 * TAU);
        let (d, side) = (d.extend(0.0), d.perp().extend(0.0));
        let z = Vec3::Z * axle;
        // Le vent arrive par +Z et pousse la toile dans le sens direct.
        let lean = |t: f32| (side - Vec3::Z * (0.45 - 0.3 * t)).normalize();
        kit.beam(
            Mat::Wood,
            z,
            z + d * radius,
            side,
            Vec2::new(axle, 0.8 * axle),
        );
        let bars = 12;
        for k in 0..=bars {
            let t = k as f32 / bars as f32;
            let at = z + d * radius * (0.2 + 0.8 * t);
            let across = lean(t);
            kit.beam(
                Mat::Wood,
                at - across * 0.15 * wide,
                at + across * wide,
                d,
                Vec2::splat(0.22 * axle),
            );
            if k < bars {
                let next = z + d * radius * (0.2 + 0.8 * (k + 1) as f32 / bars as f32);
                let other = lean((k + 1) as f32 / bars as f32);
                let p = [
                    at + across * 0.05 * wide,
                    at + across * wide,
                    next + other * wide,
                    next + other * 0.05 * wide,
                ];
                let n = d.cross(across);
                for way in [1.0, -1.0] {
                    kit.quad(Mat::Cloth, p.map(|p| p + n * way * 0.004), [n * way; 4]);
                }
            }
        }
        for t in [0.5, 1.0] {
            kit.beam(
                Mat::Wood,
                z + d * 0.2 * radius + lean(0.0) * wide * t,
                z + d * radius + lean(1.0) * wide * t,
                side,
                Vec2::splat(0.2 * axle),
            );
        }
    }
}

fn planetary(kit: &mut Kit, part: &PartKind, view: PartView) {
    let PartKind::Planetary {
        sun, ring, module, ..
    } = *part
    else {
        return;
    };
    let width = 6.0 * module;
    match view {
        PartView::Ring => ring_gear(kit, ring, module, width),
        PartView::Carrier => {
            // Trois bras derrière les satellites, que le client pose lui-même.
            let far = 0.25 * (sun + ring) as f32 * module;
            let thin = 1.2 * module;
            let z = [-0.5 * width - 1.4 * thin, -0.5 * width - 0.4 * thin];
            kit.disc(Mat::Iron, (0.25 * far).max(3.0 * module), 0.0, z);
            for i in 0..3 {
                let d = Vec2::from_angle(i as f32 / 3.0 * TAU).extend(0.0);
                let back = Vec3::Z * 0.5 * (z[0] + z[1]);
                kit.beam(
                    Mat::Iron,
                    back,
                    back + d * (far + 1.5 * module),
                    d.cross(Vec3::Z),
                    Vec2::new(4.0 * module, thin),
                );
                kit.pipe(
                    Mat::Bright,
                    back + d * far,
                    d * far + Vec3::Z * 0.55 * width,
                    1.2 * module,
                );
            }
        }
        _ => spur(kit, sun, module, width, 0.0),
    }
}

fn pendulum(kit: &mut Kit, part: &PartKind) {
    let PartKind::Escapement { pendulum, .. } = *part else {
        return;
    };
    let r = part.reach();
    let long = pendulum.max(0.02);
    // L'ancre, puis la tige et sa lentille, vers le bas.
    for side in [-1.0, 1.0] {
        let (a, b) = (
            Vec3::Y * 0.05 * r,
            Vec3::new(side * 0.75 * r, -0.45 * r, 0.0),
        );
        kit.beam(Mat::Bright, a, b, Vec3::Z, Vec2::new(0.06 * r, 0.12 * r));
        kit.beam(
            Mat::Bright,
            b,
            b - Vec3::new(side * 0.12 * r, 0.22 * r, 0.0),
            Vec3::Z,
            Vec2::new(0.06 * r, 0.08 * r),
        );
    }
    let back = Vec3::Z * -0.12 * r;
    kit.pipe(Mat::Bright, back, back - Vec3::Y * long, 0.02 * r);
    let bob = back - Vec3::Y * long;
    kit.pipe(
        Mat::Brass,
        bob - Vec3::Z * 0.1 * r,
        bob + Vec3::Z * 0.1 * r,
        (0.07 * long).min(0.6 * r),
    );
}

/// Lame droite d'une scie à cadre : dents vers +Y, le long de X.
fn blade(kit: &mut Kit, part: &PartKind) {
    let PartKind::Tool { kind, radius, .. } = *part else {
        return moving(kit, part);
    };
    if kind != ToolKind::Saw {
        return tool(kit, kind, radius);
    }
    let (long, tall) = (1.6 * radius, 0.16 * radius);
    let teeth = 40;
    let step = 2.0 * long / teeth as f32;
    let w = 0.004;
    kit.block(
        Mat::Bright,
        Vec3::new(-long, -tall, -w),
        Vec3::new(long, 0.0, w),
    );
    for i in 0..teeth {
        let x = -long + (i as f32 + 0.5) * step;
        let (a, b) = (Vec3::X * x, Vec3::new(x + 0.3 * step, 0.7 * step, 0.0));
        kit.beam(Mat::Bright, a, b, Vec3::X, Vec2::new(0.5 * step, 2.0 * w));
    }
    let frame = Vec2::splat(0.12 * radius);
    let (low, high) = (-tall - 0.5 * radius, tall + 0.5 * radius);
    for side in [-1.0, 1.0] {
        let x = side * (long + 0.05 * radius);
        kit.beam(
            Mat::Wood,
            Vec3::new(x, low, 0.0),
            Vec3::new(x, high, 0.0),
            Vec3::X,
            frame,
        );
        let y = if side > 0.0 { low } else { high };
        kit.beam(
            Mat::Wood,
            Vec3::new(-long, y, 0.0),
            Vec3::new(long, y, 0.0),
            Vec3::Y,
            frame,
        );
    }
}

/// Carcasse cylindrique à ailettes, avec ses flasques et ses pieds.
fn casing(kit: &mut Kit, mat: Mat, r: f32) {
    let outer: Vec<Vec2> = (0..32)
        .flat_map(|i| {
            let a = |t: f32| Vec2::from_angle((i as f32 + t) / 32.0 * TAU);
            [
                a(0.0) * r,
                a(0.3) * r,
                a(0.34) * r * 0.88,
                a(0.96) * r * 0.88,
            ]
        })
        .collect();
    kit.plate(mat, [&outer, &[]], [-0.95 * r, 0.95 * r], 1.0);
    for side in [-1.0, 1.0] {
        let bell = [
            [0.98 * r, side * 0.95 * r],
            [0.98 * r, side * 1.1 * r],
            [0.55 * r, side * 1.28 * r],
            [0.22 * r, side * 1.3 * r],
        ];
        let mut bell = bell.to_vec();
        if side < 0.0 {
            bell.reverse();
        }
        kit.lathe(Mat::Iron, &bell);
        kit.block(
            Mat::Iron,
            Vec3::new((side * 0.95 * r).min(side * 0.55 * r), -1.15 * r, -0.8 * r),
            Vec3::new((side * 0.95 * r).max(side * 0.55 * r), -0.6 * r, 0.8 * r),
        );
    }
}

fn fixed(kit: &mut Kit, part: &PartKind) {
    let r = part.reach();
    match *part {
        PartKind::Motor { .. } => {
            casing(kit, Mat::Blue, r);
            // Boîte à bornes.
            kit.block(
                Mat::Iron,
                Vec3::new(-0.4 * r, 0.85 * r, -0.4 * r),
                Vec3::new(0.4 * r, 1.25 * r, 0.4 * r),
            );
        }
        PartKind::Tool {
            kind: ToolKind::Generator,
            radius,
            ..
        } => casing(kit, Mat::Red, radius),
        PartKind::Engine { .. } => {
            kit.block(
                Mat::Iron,
                Vec3::new(-0.75 * r, -0.9 * r, -1.1 * r),
                Vec3::new(0.75 * r, 0.7 * r, 1.1 * r),
            );
            kit.block(
                Mat::Red,
                Vec3::new(-0.5 * r, 0.7 * r, -1.05 * r),
                Vec3::new(0.5 * r, 1.45 * r, 1.05 * r),
            );
            for k in 0..3 {
                let z = (k as f32 - 1.0) * 0.65 * r;
                let from = Vec3::new(0.5 * r, 1.1 * r, z);
                kit.pipe(Mat::Steel, from, from + Vec3::X * 0.45 * r, 0.12 * r);
            }
            let out = Vec3::new(0.95 * r, 1.1 * r, -0.75 * r);
            kit.pipe(Mat::Steel, out, out + Vec3::Z * 2.2 * r, 0.16 * r);
        }
        PartKind::Spring { .. } => {
            kit.disc(Mat::Brass, 0.1, 0.094, [-0.025, 0.025]);
            kit.disc(Mat::Brass, 0.1, 0.0, [-0.029, -0.025]);
        }
        PartKind::Slider { stroke, .. } => {
            let s = 0.22 * stroke;
            let far = 0.5 * stroke + 1.3 * s;
            for side in [-1.0, 1.0] {
                let y = side * 0.68 * s;
                kit.beam(
                    Mat::Steel,
                    Vec3::new(-far, y, 0.0),
                    Vec3::new(far, y, 0.0),
                    Vec3::Y,
                    Vec2::new(0.3 * s, 1.1 * s),
                );
            }
        }
        PartKind::Ratchet { radius, .. } => {
            let (a, b) = (
                Vec3::new(0.95 * radius, 0.75 * radius, 0.0),
                Vec3::new(0.99 * radius, 0.02 * radius, 0.0),
            );
            kit.beam(Mat::Red, a, b, Vec3::Z, Vec2::splat(0.12 * radius));
            kit.pipe(
                Mat::Iron,
                a - Vec3::Z * 0.2 * radius,
                a + Vec3::Z * 0.2 * radius,
                0.09 * radius,
            );
        }
        PartKind::Brake { radius, .. } => {
            let w = 0.05 * radius;
            for side in [-1.0, 1.0] {
                let (a, b) = (side * 1.3 * w, side * 4.0 * w);
                kit.block(
                    Mat::Red,
                    Vec3::new(-0.3 * radius, 0.62 * radius, a.min(b)),
                    Vec3::new(0.3 * radius, 1.12 * radius, a.max(b)),
                );
            }
            kit.block(
                Mat::Red,
                Vec3::new(-0.3 * radius, 1.02 * radius, -1.3 * w),
                Vec3::new(0.3 * radius, 1.12 * radius, 1.3 * w),
            );
        }
        PartKind::Pump { .. } => {
            kit.block(
                Mat::Iron,
                Vec3::new(-0.08, -0.08, -0.06),
                Vec3::new(0.08, 0.08, 0.06),
            );
            kit.disc(Mat::Steel, 0.05, 0.0, [-0.085, -0.06]);
            kit.pipe(Mat::Brass, Vec3::Y * 0.08, Vec3::Y * 0.11, 0.02);
        }
        PartKind::Valve { .. } => {
            kit.block(
                Mat::Iron,
                Vec3::new(-0.1, -0.05, -0.04),
                Vec3::new(0.1, 0.05, 0.04),
            );
            for x in [-0.05, 0.05] {
                let at = Vec3::new(x, -0.05, 0.0);
                kit.pipe(Mat::Brass, at, at - Vec3::Y * 0.03, 0.016);
            }
            let foot = Vec3::new(0.0, 0.05, 0.0);
            let head = foot + Vec3::new(0.03, 0.14, 0.0);
            kit.pipe(Mat::Bright, foot, head, 0.007);
            kit.pipe(
                Mat::Rubber,
                head,
                head + Vec3::new(0.007, 0.035, 0.0),
                0.016,
            );
        }
        PartKind::Cylinder { bore, stroke, .. } => {
            let (a, b) = (Vec3::X * 0.1 * stroke, Vec3::X * 1.2 * stroke);
            kit.pipe(Mat::Red, a, b, 0.62 * bore);
            for end in [a, b - Vec3::X * 0.5 * bore] {
                kit.pipe(Mat::Iron, end, end + Vec3::X * 0.5 * bore, 0.72 * bore);
            }
            kit.pipe(Mat::Iron, Vec3::ZERO, a, 0.3 * bore);
            kit.pipe(
                Mat::Iron,
                Vec3::Z * -0.4 * bore,
                Vec3::Z * 0.4 * bore,
                0.6 * bore,
            );
        }
        PartKind::Tool {
            kind: ToolKind::Millstone,
            radius,
            ..
        } => kit.disc(
            Mat::Stone,
            1.04 * radius,
            0.1 * radius,
            [-0.36 * radius, -0.01 * radius],
        ),
        PartKind::Tool {
            kind: ToolKind::Fan,
            radius,
            ..
        } => {
            for z in [-0.16, 0.0, 0.16] {
                let z = z * radius;
                let t = 0.012 * radius;
                kit.disc(Mat::Steel, 1.02 * radius, 0.99 * radius, [z - t, z + t]);
            }
            for i in 0..6 {
                let d = Vec2::from_angle((i as f32 + 0.5) / 6.0 * TAU).extend(0.0);
                let z = Vec3::Z * -0.16 * radius;
                kit.pipe(Mat::Steel, z, z + d * radius, 0.01 * radius);
                let out = d * 1.005 * radius;
                kit.pipe(Mat::Steel, out + z, out - z, 0.01 * radius);
            }
        }
        _ => {}
    }
}

/// `true` : cette pièce a une moitié qui ne bouge pas.
#[must_use]
pub fn has_fixed_side(part: &PartKind) -> bool {
    matches!(
        part,
        PartKind::Motor { .. }
            | PartKind::Engine { .. }
            | PartKind::Spring { .. }
            | PartKind::Slider { .. }
            | PartKind::Ratchet { .. }
            | PartKind::Brake { .. }
            | PartKind::Pump { .. }
            | PartKind::Valve { .. }
            | PartKind::Cylinder { .. }
            | PartKind::Tool {
                kind: ToolKind::Millstone | ToolKind::Fan | ToolKind::Generator,
                ..
            }
    )
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn a_billion_teeth_stay_drawable() {
        for part in [
            r#"{"gear":{"teeth":1000000000,"module":0.02,"width":0.1}}"#,
            r#"{"gear":{"teeth":12,"module":0.3,"width":0.5}}"#,
            r#"{"gear":{"teeth":4000000000,"module":0.02,"width":0.1,"ring":true}}"#,
            r#"{"rack":{"teeth":1000000000,"module":0.01}}"#,
            r#"{"sprocket":{"teeth":1000000000,"pitch":0.0127}}"#,
            r#"{"ratchet":{"teeth":1000000000,"radius":0.2}}"#,
            r#"{"escapement":{"teeth":1000000000,"pendulum":0.994}}"#,
        ] {
            let model = machinery(&format!("{PREFIX}mobile/acier/{part}")).expect(part);
            assert!(!model.meshes.is_empty(), "{part}");
        }
    }

    #[test]
    fn a_gear_has_its_teeth_where_the_calculation_puts_them() {
        let part = PartKind::Gear {
            teeth: 24,
            module: 0.01,
            width: 0.04,
            bevel: 0.0,
            ring: false,
        };
        let name = machine_model(&part, PartView::Moving, false);
        let model = ModelData::builtin(&name).unwrap();
        let (low, high) = model.bounds().unwrap();
        assert!((high.x - 0.13).abs() < 1e-4, "{high}");
        assert!((high.z - low.z - 0.046).abs() < 0.01, "{low} {high}");
        // Sur le cercle primitif, une dent occupe presque la moitié du pas.
        let outline = toothed(24, 0.01, [1.25, 1.0], 0.0);
        assert!(outline.iter().all(|p| p.length() > 0.107));
        assert!((outline[6].length() - 0.13).abs() < 1e-5 && outline[6].y.abs() < 1e-5);
    }

    #[test]
    fn every_part_has_a_closed_face_outward_model() {
        let parts = r#"[
            {"motor":{"watts":1000,"rpm":1500}}, {"engine":{"watts":5000,"rpm":3000}},
            {"handle":{"radius":0.3,"force":100}}, {"water_wheel":{"radius":2,"width":1}},
            {"windmill":{"radius":5,"blades":4}}, {"spring":{"torque":1,"rate":1,"turns":8}},
            {"gear":{"teeth":60,"module":0.02,"width":0.1}},
            {"gear":{"teeth":20,"module":0.02,"width":0.1,"bevel":45}},
            {"gear":{"teeth":60,"module":0.02,"width":0.1,"ring":true}},
            {"worm":{"starts":1,"module":0.01,"radius":0.05}},
            {"planetary":{"sun":18,"ring":54,"module":0.01}},
            {"wheel":{"radius":0.3,"width":0.1}}, {"sprocket":{"teeth":20,"pitch":0.0127}},
            {"rack":{"teeth":20,"module":0.01}}, {"screw":{"pitch":0.01,"radius":0.02}},
            {"crank":{"radius":0.2,"rod":0.8}}, {"cam":{"radius":0.1,"lift":0.05}},
            {"slider":{"stroke":0.4,"mass":5}}, {"ratchet":{"teeth":20,"radius":0.2}},
            {"brake":{"radius":0.2,"torque":100,"on":0}},
            {"flywheel":{"radius":0.5,"width":0.1}}, {"shaft":{"radius":0.05,"length":1}},
            {"escapement":{"teeth":30,"pendulum":0.994}}, {"drum":{"radius":0.2,"width":0.5}},
            {"pump":{"displacement":8,"max_bar":100}}, {"valve":{}},
            {"cylinder":{"bore":0.05,"rod":0.03,"stroke":0.5}},
            {"tool":{"kind":"saw","radius":0.4,"watts":1,"rpm":1}},
            {"tool":{"kind":"millstone","radius":0.6,"watts":1,"rpm":1}},
            {"tool":{"kind":"fan","radius":0.5,"watts":1,"rpm":1}},
            {"tool":{"kind":"generator","radius":0.2,"watts":1,"rpm":1}}
        ]"#;
        let parts: Vec<PartKind> = serde_json::from_str(parts).unwrap();
        for part in parts {
            let views = VIEWS.iter().filter(|(v, _)| match v {
                PartView::Moving => !matches!(part, PartKind::Valve { .. }),
                PartView::Fixed => has_fixed_side(&part),
                PartView::Carrier | PartView::Ring => matches!(part, PartKind::Planetary { .. }),
                PartView::Pendulum => matches!(part, PartKind::Escapement { .. }),
                PartView::Straight => matches!(part, PartKind::Tool { .. }),
            });
            for (view, _) in views {
                let name = machine_model(&part, *view, false);
                let model = ModelData::builtin(&name).unwrap_or_else(|| panic!("{name}"));
                assert!(!model.meshes.is_empty(), "{name}");
                for mesh in &model.meshes {
                    assert!(!mesh.indices.is_empty(), "{name}");
                    assert!(
                        mesh.indices.len() < 200_000,
                        "{name} {}",
                        mesh.indices.len()
                    );
                    for v in &mesh.vertices {
                        let n = Vec3::from(v.normal).length();
                        assert!(Vec3::from(v.position).is_finite() && (n - 1.0).abs() < 1e-3);
                    }
                }
            }
        }
    }
}
