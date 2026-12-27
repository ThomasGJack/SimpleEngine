//! Pose une forme devinée sur la vraie table : la feuille A4 a donné l'appareil en mètres, il reste
//! à trouver où est l'objet, sa taille et ses proportions pour que sa silhouette soit celle de la
//! photo.

use glam::{Affine3A, DVec2, Mat3, Vec3};
use rayon::prelude::*;

use crate::geom::{Camera, Surface};
use crate::skin::decimate::decimate;

/// Place essayée : position sur la table, cap, puis logarithmes de l'échelle, de l'allongement, de
/// l'élancement.
type Pose = [f64; 6];

/// Silhouette attendue, réduite.
struct Goal {
    camera: Camera,
    on: Vec<bool>,
}

impl Goal {
    fn new(camera: &Camera, mask: &[u8], side: f64) -> Self {
        let small = side / f64::from(camera.size[0].max(camera.size[1]));
        let size = camera
            .size
            .map(|v| ((f64::from(v) * small).round() as u32).max(16));
        let (w, h) = (camera.size[0] as usize, camera.size[1] as usize);
        let at = |v: usize, n: u32, full: usize| {
            (((v as f64 + 0.5) / f64::from(n) * full as f64) as usize).min(full - 1)
        };
        let on = (0..(size[0] * size[1]) as usize)
            .map(|i| {
                let (x, y) = (i % size[0] as usize, i / size[0] as usize);
                mask[at(y, size[1], h) * w + at(x, size[0], w)] > 127
            })
            .collect();
        Self {
            camera: Camera {
                focal: camera.focal * small,
                size,
                ..*camera
            },
            on,
        }
    }

    /// Silhouette de `s` déplacée par `m`.
    fn shadow(&self, s: &Surface, m: &Affine3A) -> Vec<bool> {
        let (w, h) = (self.camera.size[0] as usize, self.camera.size[1] as usize);
        let spots: Vec<Option<DVec2>> = s
            .points
            .iter()
            .map(|p| self.camera.project(m.transform_point3(*p).as_dvec3()))
            .collect();
        let mut full = vec![false; w * h];
        for f in &s.faces {
            let [Some(a), Some(b), Some(c)] = f.map(|i| spots[i as usize]) else {
                continue;
            };
            let (low, high) = (a.min(b).min(c), a.max(b).max(c));
            let turn = (b - a).perp_dot(c - a);
            // Vue par l'arrière, une face est cachée par une autre.
            if turn >= 0.0 {
                continue;
            }
            for y in (low.y - 0.5).ceil().max(0.0) as usize..h.min((high.y + 0.5).max(0.0) as usize)
            {
                for x in
                    (low.x - 0.5).ceil().max(0.0) as usize..w.min((high.x + 0.5).max(0.0) as usize)
                {
                    let q = DVec2::new(x as f64 + 0.5, y as f64 + 0.5);
                    if (b - a).perp_dot(q - a) <= 0.0
                        && (c - b).perp_dot(q - b) <= 0.0
                        && (a - c).perp_dot(q - c) <= 0.0
                    {
                        full[y * w + x] = true;
                    }
                }
            }
        }
        full
    }

    /// Intersection sur réunion de la silhouette de `s`, déplacée par `m`, et de la photo.
    fn like(&self, s: &Surface, m: &Affine3A) -> f64 {
        let full = self.shadow(s, m);
        let (mut both, mut any) = (0usize, 0usize);
        for (f, on) in full.iter().zip(&self.on) {
            both += usize::from(*f && *on);
            any += usize::from(*f || *on);
        }
        both as f64 / any.max(1) as f64
    }
}

/// Point de la table (`z = 0`) sous un pixel.
fn floor(c: &Camera, px: DVec2) -> Option<DVec2> {
    let (eye, d) = (c.center(), c.ray(px));
    (d.z < -1e-3).then(|| (eye - d * (eye.z / d.z)).truncate())
}

/// Où l'objet touche la table, à peu près : le bas de son détourage.
fn foot(c: &Camera, mask: &[u8]) -> Option<DVec2> {
    let w = c.size[0] as usize;
    let on = |i: &usize| mask[*i] > 127;
    let last = (0..mask.len()).rev().find(on)? / w;
    let first = (0..mask.len()).find(on)? / w;
    // Le bas du détourage est l'avant de l'objet : son milieu est un peu plus haut.
    let y = last as f64 - 0.25 * (last - first) as f64;
    let row = &mask[(y as usize) * w..(y as usize + 1) * w];
    let (a, b) = (
        row.iter().position(|m| *m > 127)?,
        row.iter().rposition(|m| *m > 127)?,
    );
    floor(c, DVec2::new((a + b) as f64 * 0.5, y))
}

/// Hauteur de l'appareil au-dessus de l'horizon de l'objet, en radians, et cap de l'appareil vu de
/// l'objet.
#[must_use]
pub fn sight(c: &Camera, mask: &[u8]) -> Option<(f64, f64)> {
    let f = foot(c, mask)?;
    let d = c.center() - f.extend(0.0);
    Some(((d.z / d.length()).asin(), d.y.atan2(d.x)))
}

/// Monte vers la meilleure note, pas de plus en plus petits.
fn climb(score: impl Fn(&Pose) -> f64, mut p: Pose, mut step: Pose, rounds: usize) -> (f64, Pose) {
    let mut best = score(&p);
    for _ in 0..rounds {
        for _ in 0..3 {
            let from = p;
            for i in 0..6 {
                for d in [step[i], -step[i]] {
                    let mut q = p;
                    q[i] += d;
                    let v = score(&q);
                    if v > best {
                        (p, best) = (q, v);
                    }
                }
            }
            // Le même pas d'ensemble, une fois de plus : les réglages sont liés entre eux.
            let q: Pose = std::array::from_fn(|i| 2.0 * p[i] - from[i]);
            let v = score(&q);
            if v > best {
                (p, best) = (q, v);
            }
        }
        step = step.map(|s| s * 0.65);
    }
    (best, p)
}

/// Forme à poser : ses côtés, et ce que coûte de s'éloigner de ses proportions.
struct Fit<'a> {
    camera: &'a Camera,
    mask: &'a [u8],
    light: Surface,
    base: Vec3,
    own: Mat3,
    course: f64,
    stiff: f64,
    turning: f64,
}

impl Fit<'_> {
    fn place(&self, p: &Pose) -> Affine3A {
        let [x, y, yaw, k, long, tall] = *p;
        let (k, long, tall) = (k.exp(), (0.5 * long).exp(), tall.exp());
        // Proportions changées le long de ses propres côtés : une boîte reste une boîte.
        let sides = Vec3::new((k * long) as f32, (k / long) as f32, (k * tall) as f32);
        Affine3A::from_mat3_translation(
            Mat3::from_rotation_z((self.course + yaw) as f32)
                * self.own
                * Mat3::from_diagonal(sides)
                * self.own.transpose(),
            Vec3::new(x as f32, y as f32, 0.0),
        ) * Affine3A::from_translation(-self.base)
    }

    /// Essaie des tailles et des proportions ; `yaws` : caps de départ. Rend la meilleure pose et
    /// la ressemblance des silhouettes.
    fn run(&self, reach: f64, yaws: &[f64]) -> Option<(Affine3A, f64)> {
        // Plusieurs proportions donnent presque la même silhouette : la plus proche de la forme
        // devinée l'emporte.
        let score = |g: &Goal, p: &Pose| {
            g.like(&self.light, &self.place(p))
                - self.stiff * (p[4] * p[4] + p[5] * p[5])
                - self.turning * p[2] * p[2]
        };
        let start = foot(self.camera, self.mask)?;
        let far = (self.camera.center() - start.extend(0.0)).length();
        let mut starts = Vec::new();
        for yaw in yaws {
            for size in [0.12, 0.2, 0.33, 0.55] {
                for long in [-0.5, 0.0, 0.5] {
                    for tall in [-0.5, 0.0, 0.5] {
                        let k = (size * far / reach).ln();
                        starts.push([start.x, start.y, *yaw, k, long, tall]);
                    }
                }
            }
        }
        let rough = Goal::new(self.camera, self.mask, 160.0);
        let step = [0.05 * far, 0.05 * far, 0.12, 0.2, 0.2, 0.2];
        let (_, p) = starts
            .par_iter()
            .map(|p| climb(|p| score(&rough, p), *p, step, 9))
            .max_by(|a, b| a.0.total_cmp(&b.0))?;
        let sharp = Goal::new(self.camera, self.mask, 400.0);
        let step = [0.01 * far, 0.01 * far, 0.03, 0.04, 0.04, 0.04];
        let (_, p) = climb(|p| score(&sharp, p), p, step, 7);
        let m = self.place(&p);
        Some((m, sharp.like(&self.light, &m)))
    }
}

/// Déplacement qui pose `s` (Z vers le haut, vue depuis le bout de son axe X) sur la table, et
/// ressemblance de sa silhouette à celle de la photo (0 à 1).
#[must_use]
pub fn seat(s: &Surface, camera: &Camera, mask: &[u8]) -> Option<(Affine3A, f64)> {
    let (_, course) = sight(camera, mask)?;
    let size = s.size()?;
    let (lo, hi) = s.bounds()?;
    let base = Vec3::new((lo.x + hi.x) * 0.5, (lo.y + hi.y) * 0.5, lo.z);
    let fit = Fit {
        camera,
        mask,
        light: decimate(s, 1500),
        base,
        own: Mat3::from_rotation_z(size.yaw as f32),
        course,
        stiff: 0.1,
        turning: 0.5,
    };
    fit.run(size.largest(), &[0.0])
}

/// Étire `s` pour que ses côtés soient ceux de la boîte `to` ([`crate_like`]).
#[must_use]
pub fn stretch(s: &Surface, camera: &Camera, mask: &[u8], to: &Affine3A) -> Option<Affine3A> {
    let (_, course) = sight(camera, mask)?;
    let own = s.size()?;
    let across = Affine3A::from_rotation_z(-own.yaw as f32);
    let flat = Surface {
        points: s
            .points
            .iter()
            .map(|p| across.transform_point3(*p))
            .collect(),
        faces: Vec::new(),
    };
    let (lo, hi) = flat.bounds()?;
    let base = Vec3::new((lo.x + hi.x) * 0.5, (lo.y + hi.y) * 0.5, lo.z);
    // Le quart de tour qui garde le mieux le cap de la forme devinée.
    let want = Mat3::from_rotation_z((course + own.yaw) as f32) * Vec3::X;
    let turn = (0..4)
        .map(|q| Mat3::from_rotation_z(q as f32 * std::f32::consts::FRAC_PI_2))
        .max_by(|a, b| {
            let near = |t: &Mat3| {
                to.transform_vector3(*t * Vec3::X)
                    .normalize_or_zero()
                    .dot(want)
            };
            near(a).total_cmp(&near(b))
        })?;
    let unit = Affine3A::from_scale((hi - lo).max(Vec3::splat(1e-6)).recip());
    Some(*to * Affine3A::from_mat3(turn) * unit * Affine3A::from_translation(-base) * across)
}

/// La boîte droite dont la silhouette ressemble le plus à celle de la photo : celle d'une boîte
/// donne à elle seule ses trois dimensions. Déplacement d'un cube d'un mètre, centré au sol, et
/// ressemblance.
#[must_use]
pub fn crate_like(camera: &Camera, mask: &[u8]) -> Option<(Affine3A, f64)> {
    Fit {
        camera,
        mask,
        light: cube(),
        base: Vec3::ZERO,
        own: Mat3::IDENTITY,
        course: 0.0,
        stiff: 0.0,
        turning: 0.0,
    }
    .run(1.0, &[0.0, 0.4, 0.8, 1.2])
}

/// Cube d'un mètre posé au sol, centré.
fn cube() -> Surface {
    let points = (0..8)
        .map(|i| {
            Vec3::new(
                (i & 1) as f32 - 0.5,
                (i >> 1 & 1) as f32 - 0.5,
                (i >> 2) as f32,
            )
        })
        .collect();
    let quads = [
        [0, 2, 3, 1],
        [4, 5, 7, 6],
        [0, 1, 5, 4],
        [2, 6, 7, 3],
        [0, 4, 6, 2],
        [1, 3, 7, 5],
    ];
    Surface {
        points,
        faces: quads
            .iter()
            .flat_map(|q| [[q[0], q[1], q[2]], [q[0], q[2], q[3]]])
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::DVec3;

    #[test]
    fn a_box_is_measured_on_one_photo() {
        let camera = Camera::look_at(
            DVec3::new(0.35, -0.5, 0.45),
            DVec3::new(0.0, 0.0, 0.05),
            960.0,
            [1200, 900],
        );
        let cube = cube();
        assert!((cube.volume() - 1.0).abs() < 1e-6);
        let real = Affine3A::from_mat3_translation(
            Mat3::from_rotation_z(0.3) * Mat3::from_diagonal(Vec3::new(0.18, 0.07, 0.12)),
            Vec3::new(0.02, -0.03, 0.0),
        );
        let blank = vec![0u8; 1200 * 900];
        let mut goal = Goal::new(&camera, &blank, 1200.0);
        goal.on = goal.shadow(&cube, &real);
        let mask: Vec<u8> = goal.on.iter().map(|v| u8::from(*v) * 255).collect();
        let (m, like) = crate_like(&camera, &mask).unwrap();
        let s = Surface {
            points: cube.points.iter().map(|p| m.transform_point3(*p)).collect(),
            faces: cube.faces.clone(),
        };
        let size = s.size().unwrap();
        assert!(like > 0.98, "{like}");
        for (a, b) in [(size.length, 0.18), (size.width, 0.07), (size.height, 0.12)] {
            assert!((a / b - 1.0).abs() < 0.03, "{size:?}");
        }
    }
}
