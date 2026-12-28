//! Studio simulé : photographie un objet dont on connaît la vraie forme, pour mesurer nos
//! erreurs. Table en bois, feuille A4 posée à côté, pièce meublée, lampe étendue, bruit de
//! capteur et défaut d'objectif : rien de cela n'est dit à la chaîne qui mesure.

use glam::{DVec2, DVec3, Vec2, Vec3};
use rayon::prelude::*;

use crate::Picture;
use crate::geom::{Bvh, Camera, Surface};

/// Objet à photographier : surface, coordonnées de texture par coin, image.
#[derive(Debug, Clone)]
pub struct Model {
    /// Forme, posée sur `z = 0`.
    pub surface: Surface,
    /// Coordonnées de texture des trois coins de chaque triangle.
    pub uvs: Vec<[Vec2; 3]>,
    /// Couleur (sRGB).
    pub texture: Picture,
}

/// Bruit de valeur, entre 0 et 1.
fn noise(p: Vec2, seed: u32) -> f32 {
    let cell = |x: i32, y: i32| {
        let mut h = (x as u32)
            .wrapping_mul(0x9E37_79B1)
            .wrapping_add((y as u32).wrapping_mul(0x85EB_CA77))
            .wrapping_add(seed.wrapping_mul(0xC2B2_AE3D));
        h ^= h >> 15;
        h = h.wrapping_mul(0x2C1B_3C6D);
        h ^= h >> 12;
        h = h.wrapping_mul(0x297A_2D39);
        (h ^ (h >> 15)) as f32 / u32::MAX as f32
    };
    let b = p.floor();
    let t = p - b;
    let t = t * t * (Vec2::splat(3.0) - 2.0 * t);
    let (x, y) = (b.x as i32, b.y as i32);
    let low = cell(x, y) * (1.0 - t.x) + cell(x + 1, y) * t.x;
    let high = cell(x, y + 1) * (1.0 - t.x) + cell(x + 1, y + 1) * t.x;
    low * (1.0 - t.y) + high * t.y
}

fn layers(p: Vec2, seed: u32) -> f32 {
    (0..4)
        .map(|i| noise(p * (1 << i) as f32, seed + i) * 0.5f32.powi(i as i32 + 1))
        .sum()
}

/// Décor d'une séance : graine, taille caractéristique (m), place de la feuille A4.
#[derive(Debug, Clone, Copy)]
pub struct Set {
    /// Graine du décor.
    pub seed: u32,
    /// Plus grande dimension de l'objet.
    pub scale: f32,
    /// Centre de la feuille et son angle ; `None` : pas de feuille.
    pub sheet: Option<(Vec2, f32)>,
}

impl Set {
    fn table(&self, p: Vec2) -> Vec3 {
        if let Some((center, yaw)) = self.sheet {
            let q = Vec2::from_angle(-yaw).rotate(p - center);
            if q.x.abs() < 0.1485 && q.y.abs() < 0.105 {
                return Vec3::splat(0.82 + 0.01 * noise(p * 400.0, 9));
            }
        }
        let p = p + Vec2::splat(3.0);
        let plank = (p.y / 0.12).floor();
        let grain = layers(Vec2::new(p.x * 6.0 + plank * 7.3, p.y * 160.0), self.seed);
        let knots = layers(p * 45.0, self.seed + 31);
        let joint = if (p.y / 0.12).fract() < 0.015 {
            0.35
        } else {
            1.0
        };
        let base =
            Vec3::new(0.36, 0.20, 0.10) * (0.75 + 0.5 * noise(Vec2::new(plank, 0.5), self.seed));
        base * (0.45 + 0.9 * grain) * (0.8 + 0.4 * knots) * joint
    }

    fn room(&self, dir: Vec3) -> Vec3 {
        let a = Vec2::new(dir.y.atan2(dir.x) * 2.0 + 9.0, dir.z * 4.0 + 9.0);
        let cell = (a * 1.3).floor();
        let tint = |k: u32| noise(cell + Vec2::splat(0.5), self.seed + 50 + k);
        let wall = Vec3::new(0.45, 0.43, 0.40) * (0.7 + 0.5 * layers(a * 3.0, self.seed + 70));
        let f = (a * 1.3).fract();
        if noise(cell, self.seed + 80) > 0.55 && f.min_element() > 0.15 && f.max_element() < 0.85 {
            Vec3::new(tint(1), tint(2), tint(3)) * 0.6
        } else {
            wall
        }
    }
}

/// Une séance : l'objet, son décor, ses lampes.
#[derive(Debug)]
pub struct Shoot<'a> {
    model: &'a Model,
    set: Set,
    bvh: Bvh,
    normals: Vec<Vec3>,
}

impl<'a> Shoot<'a> {
    /// Prépare la séance.
    #[must_use]
    pub fn new(model: &'a Model, set: Set) -> Self {
        Self {
            bvh: Bvh::new(&model.surface),
            normals: model.surface.normals(),
            model,
            set,
        }
    }

    /// Prend une photo. `grain` : bruit du capteur (écart type, sur 255).
    #[must_use]
    pub fn snap(&self, camera: &Camera, grain: f32) -> Picture {
        let [w, h] = camera.size.map(|v| v as usize);
        let eye = camera.center().as_vec3();
        let s = self.set.scale.max(0.05);
        // Une grande fenêtre et une lampe plus petite, de deux côtés.
        let lamps = [
            (
                Vec3::new(3.0, -2.0, 4.0) * s,
                1.6 * s,
                Vec3::new(1.0, 0.96, 0.9) * 0.75,
            ),
            (
                Vec3::new(-3.5, 2.5, 3.0) * s,
                1.0 * s,
                Vec3::new(0.85, 0.92, 1.0) * 0.35,
            ),
        ];
        let data = (0..w * h)
            .into_par_iter()
            .with_min_len(64)
            .flat_map_iter(|i| {
                let mut sum = Vec3::ZERO;
                for k in 0..4usize {
                    let jitter = |n: u32| noise(Vec2::new(i as f32 + 0.5, k as f32 * 7.0 + 0.5), n);
                    let px = DVec2::new(
                        (i % w) as f64 + 0.25 + 0.5 * (k % 2) as f64,
                        (i / w) as f64 + 0.25 + 0.5 * (k / 2) as f64,
                    );
                    let dir = camera.ray(px).as_vec3();
                    let hit = self.bvh.cast(eye, dir, f32::INFINITY);
                    let floor = if dir.z < -1e-4 {
                        -eye.z / dir.z
                    } else {
                        f32::INFINITY
                    };
                    let (t, albedo, normal) = match hit {
                        Some(hit) if hit.t < floor => {
                            let f = hit.face as usize;
                            let [a, b, c] = self.model.uvs[f];
                            let uv = a + (b - a) * hit.uv[0] + (c - a) * hit.uv[1];
                            let n = self.model.surface.faces[f].map(|i| self.normals[i as usize]);
                            let n = n[0] * (1.0 - hit.uv[0] - hit.uv[1])
                                + n[1] * hit.uv[0]
                                + n[2] * hit.uv[1];
                            let [a, b, c] = self.model.surface.faces[f]
                                .map(|i| self.model.surface.points[i as usize]);
                            let flat = (b - a).cross(c - a).normalize_or(Vec3::Z);
                            // Arête vive : la face garde sa propre normale.
                            let n = n
                                .try_normalize()
                                .filter(|n| n.dot(flat) > 0.85)
                                .unwrap_or(flat);
                            let n = if n.dot(dir) > 0.0 { -n } else { n };
                            (hit.t, self.model.texture.wrap(uv), n)
                        }
                        _ if floor < 8.0 * s + 1.0 => {
                            let p = eye + dir * floor;
                            (floor, self.set.table(p.truncate()), Vec3::Z)
                        }
                        _ => {
                            sum += self.set.room(dir);
                            continue;
                        }
                    };
                    let p = eye + dir * t + normal * 2e-4 * s;
                    // Ciel de la pièce, assombri près du contact par un rayon au hasard.
                    let around = Vec3::new(jitter(1) - 0.5, jitter(2) - 0.5, jitter(3) - 0.5) * 1.8;
                    let around = (normal + around).normalize_or(normal);
                    let open = if self.bvh.blocked(p, around, 0.6 * s) {
                        0.35
                    } else {
                        1.0
                    };
                    // La table cache le bas de la pièce aux faces proches d'elle, sans grain.
                    let low = (1.0 - p.z / (0.3 * s)).clamp(0.0, 1.0);
                    let open = open * (1.0 - 0.65 * low * 0.5 * (1.0 - normal.z));
                    let mut light = Vec3::splat(0.32 + 0.12 * normal.z) * open;
                    for (at, size, power) in lamps {
                        let at = at
                            + Vec3::new(jitter(4) - 0.5, jitter(5) - 0.5, jitter(6) - 0.5) * size;
                        let to = at - p;
                        let far = to.length();
                        let cos = normal.dot(to / far);
                        if cos > 0.0 && !self.bvh.blocked(p, to / far, far) {
                            light += power * cos;
                        }
                    }
                    sum += albedo * light;
                }
                let c = sum * 0.25;
                let q = Vec2::new((i % w) as f32 + 0.5, (i / w) as f32 + 0.5);
                [c.x, c.y, c.z].into_iter().enumerate().map(move |(ch, v)| {
                    let u = |n: u32| noise(q, 1000 + ch as u32 * 8 + n);
                    let bell = (u(0) + u(1) + u(2) + u(3) - 2.0) * 1.73;
                    (crate::picture::to_srgb(v.clamp(0.0, 1.0)) * 255.0 + bell * grain)
                        .round()
                        .clamp(0.0, 255.0) as u8
                })
            })
            .collect();
        Picture {
            size: camera.size,
            data,
            focal: None,
        }
    }

    /// Vrai détourage de l'objet : 255 dedans.
    #[must_use]
    pub fn silhouette(&self, camera: &Camera) -> Vec<bool> {
        crate::geom::depth_map(&self.bvh, camera)
            .iter()
            .map(|d| d.is_finite())
            .collect()
    }
}

/// `n` appareils tenus à la main autour d'un objet : deux tours, et une photo sur cinq prise de
/// haut, comme le conseille le guide.
#[must_use]
pub fn orbit(surface: &Surface, n: usize, size: [u32; 2], focal: f64, seed: u32) -> Vec<Camera> {
    let Some((lo, hi)) = surface.bounds() else {
        return Vec::new();
    };
    let target = ((lo + hi) * 0.5).as_dvec3();
    let reach = f64::from((hi - lo).length());
    // L'objet remplit environ 60 % de la hauteur de l'image.
    let far = reach * focal / (0.62 * f64::from(size[1]));
    (0..n)
        .map(|i| {
            let j = |k: u32| f64::from(noise(Vec2::new(i as f32 + 0.5, 0.5), seed * 16 + k)) - 0.5;
            let turn = (i as f64 + 0.5 * j(0)) / n as f64 * std::f64::consts::TAU;
            let up = [0.38, 0.85, 0.38, 0.85, 1.25][i % 5] + 0.12 * j(1);
            let far = far * (1.0 + 0.12 * j(2));
            let eye =
                target + DVec3::new(turn.cos() * up.cos(), turn.sin() * up.cos(), up.sin()) * far;
            let aim = target + DVec3::new(j(3), j(4), j(5)) * 0.08 * reach;
            let mut c = Camera::look_at(eye, aim, focal, size);
            // Appareil un peu penché, et léger défaut d'objectif.
            let roll = glam::DMat3::from_rotation_z(0.08 * j(6));
            c.rot = roll * c.rot;
            c.t = roll * c.t;
            c.k = [0.03, -0.02];
            c
        })
        .collect()
}

/// Couleurs d'un objet d'essai : taches de plusieurs tailles, comme un carton imprimé.
fn print(seed: u32) -> Picture {
    let side = 1024u32;
    let data = (0..side * side)
        .flat_map(|i| {
            let p = Vec2::new((i % side) as f32, (i / side) as f32) / side as f32;
            let cell = (p * 40.0).floor() + Vec2::splat(0.5);
            [0u32, 1, 2].map(|k| {
                let flat = noise(cell, seed + k);
                let fine = layers(p * 90.0, seed + 10 + k);
                ((0.18 + 0.38 * flat + 0.36 * fine) * 255.0) as u8
            })
        })
        .collect();
    Picture {
        size: [side; 2],
        data,
        focal: None,
    }
}

/// Boîte imprimée de `size` mètres (longueur, largeur, hauteur), posée sur la table.
#[must_use]
pub fn parcel(size: Vec3) -> Model {
    let half = size * 0.5;
    let points = (0..8)
        .map(|i| {
            let s = |b: u32| if i >> b & 1 == 1 { 1.0 } else { -1.0 };
            Vec3::new(s(0), s(1), s(2) + 1.0) * half
        })
        .collect();
    let sides = [
        [0, 2, 3, 1],
        [4, 5, 7, 6],
        [0, 1, 5, 4],
        [2, 6, 7, 3],
        [0, 4, 6, 2],
        [1, 3, 7, 5],
    ];
    let (mut faces, mut uvs) = (Vec::new(), Vec::new());
    for (i, q) in sides.iter().enumerate() {
        let base = Vec2::new((i % 3) as f32, (i / 3) as f32);
        let c = [Vec2::ZERO, Vec2::X, Vec2::ONE, Vec2::Y].map(|d| (base + d) / Vec2::new(3.0, 2.0));
        faces.extend([[q[0], q[1], q[2]], [q[0], q[2], q[3]]]);
        uvs.extend([[c[0], c[1], c[2]], [c[0], c[2], c[3]]]);
    }
    Model {
        surface: Surface { points, faces },
        uvs,
        texture: print(3),
    }
}

/// Quille imprimée de `height` mètres : une forme ronde, avec un creux et une tête.
#[must_use]
pub fn skittle(height: f32) -> Model {
    // Rayon à chaque hauteur, en part de la hauteur.
    let shape = [
        (0.0, 0.13),
        (0.1, 0.17),
        (0.25, 0.19),
        (0.4, 0.17),
        (0.55, 0.11),
        (0.68, 0.075),
        (0.78, 0.09),
        (0.88, 0.105),
        (0.96, 0.075),
        (1.0, 0.0),
    ];
    let turns = 72u32;
    let rings: Vec<(f32, f32)> = std::iter::once((0.0, 0.0)).chain(shape).collect();
    let mut points = Vec::new();
    for (z, r) in &rings {
        for t in 0..turns {
            let a = t as f32 / turns as f32 * std::f32::consts::TAU;
            points.push(Vec3::new(a.cos() * r, a.sin() * r, *z) * height);
        }
    }
    let (mut faces, mut uvs) = (Vec::new(), Vec::new());
    let tall = rings.len() as u32 - 1;
    for k in 0..tall {
        for t in 0..turns {
            let at = |k: u32, t: u32| k * turns + t % turns;
            let uv = |k: u32, t: u32| Vec2::new(t as f32 / turns as f32, k as f32 / tall as f32);
            let (a, b, c, d) = (at(k, t), at(k, t + 1), at(k + 1, t + 1), at(k + 1, t));
            let (ua, ub, uc, ud) = (uv(k, t), uv(k, t + 1), uv(k + 1, t + 1), uv(k + 1, t));
            if k > 0 {
                faces.push([a, b, c]);
                uvs.push([ua, ub, uc]);
            }
            if k == 0 || k + 1 < tall {
                faces.push([a, c, d]);
                uvs.push([ua, uc, ud]);
            }
        }
    }
    Model {
        surface: Surface { points, faces },
        uvs,
        texture: print(8),
    }
}
