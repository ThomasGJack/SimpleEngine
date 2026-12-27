//! Peint la texture d'un modèle avec les photos, puis en retire la lumière de la pièce.

use glam::{DVec2, Vec2, Vec3};
use nalgebra::{SMatrix, SVector};
use rayon::prelude::*;

use crate::geom::{Bvh, Camera, Surface, depth_map};
use crate::shape::view::{View, sample};
use crate::{Picture, to_linear, to_srgb};

/// Texture carrée, couleurs linéaires.
#[derive(Debug, Clone)]
pub struct Paint {
    /// Côté, en texels.
    pub side: usize,
    /// Couleur de chaque texel.
    pub color: Vec<Vec3>,
    /// Part de confiance : 0 = inventé, 1 = bien vu.
    pub seen: Vec<f32>,
    /// Texel couvert par un triangle : triangle + 1, 0 sinon.
    pub face: Vec<u32>,
    /// Normale lissée de chaque texel couvert.
    pub normal: Vec<Vec3>,
    /// Position de chaque texel couvert.
    pub place: Vec<Vec3>,
}

/// Parcourt les texels dont le centre est dans le triangle, avec ses poids aux trois sommets.
pub(crate) fn raster(t: [Vec2; 3], side: usize, mut f: impl FnMut(usize, Vec3)) {
    let area = (t[1] - t[0]).perp_dot(t[2] - t[0]);
    if area.abs() < 1e-9 {
        return;
    }
    let lo = t[0].min(t[1]).min(t[2]).max(Vec2::ZERO);
    let hi = t[0].max(t[1]).max(t[2]).min(Vec2::splat(side as f32));
    for y in lo.y as usize..(hi.y.ceil() as usize).min(side) {
        for x in lo.x as usize..(hi.x.ceil() as usize).min(side) {
            let p = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
            let b = (p - t[0]).perp_dot(t[2] - t[0]) / area;
            let c = (t[1] - t[0]).perp_dot(p - t[0]) / area;
            let a = 1.0 - b - c;
            if a >= 0.0 && b >= 0.0 && c > 0.0 {
                f(y * side + x, Vec3::new(a, b, c));
            }
        }
    }
}

fn light(c: Vec3) -> f32 {
    c.dot(Vec3::new(0.2126, 0.7152, 0.0722))
}

impl Paint {
    /// Prépare une texture vide sur un modèle déplié.
    #[must_use]
    pub fn blank(s: &Surface, uv: &[[Vec2; 3]], side: usize) -> Self {
        let n = side * side;
        let mut out = Self {
            side,
            color: vec![Vec3::ZERO; n],
            seen: vec![0.0; n],
            face: vec![0; n],
            normal: vec![Vec3::ZERO; n],
            place: vec![Vec3::ZERO; n],
        };
        let normals = s.normals();
        for (f, t) in uv.iter().enumerate() {
            let p = s.corners(f);
            let m = s.faces[f].map(|i| normals[i as usize]);
            raster(t.map(|p| p * side as f32), side, |i, w| {
                out.face[i] = f as u32 + 1;
                out.place[i] = p[0] * w.x + p[1] * w.y + p[2] * w.z;
                out.normal[i] = (m[0] * w.x + m[1] * w.y + m[2] * w.z).normalize_or(m[0]);
            });
        }
        out
    }

    /// Projette les photos. `pictures` et `cameras` : photos d'origine ; `views` : les mêmes,
    /// redressées.
    pub fn project(&mut self, s: &Surface, photos: &[(&Picture, Camera, &View)]) {
        let bvh = Bvh::new(s);
        let maps: Vec<Vec<f32>> = photos
            .iter()
            .map(|(_, _, v)| depth_map(&bvh, &v.camera))
            .collect();
        let all: Vec<(Vec3, f32)> = (0..self.color.len())
            .into_par_iter()
            .with_min_len(256)
            .map(|i| {
                if self.face[i] == 0 {
                    return (Vec3::ZERO, 0.0);
                }
                let (p, n) = (self.place[i], self.normal[i]);
                let mut all: Vec<(f32, Vec3)> = Vec::with_capacity(photos.len());
                for ((picture, camera, v), map) in photos.iter().zip(&maps) {
                    let to = v.eye - p;
                    let cos = n.dot(to.normalize_or_zero());
                    if cos < 0.12 {
                        continue;
                    }
                    let Some((q, z)) = v.project(p) else { continue };
                    if !v.holds(q, 2.0) {
                        continue;
                    }
                    let k = q.y as usize * v.w + q.x as usize;
                    // Caché par une autre partie de l'objet, ou trop près du contour.
                    let front = [k, k - 1, k + 1, k - v.w, k + v.w]
                        .into_iter()
                        .map(|k| map[k])
                        .fold(f32::INFINITY, f32::min);
                    if z > front + 0.012 * z {
                        continue;
                    }
                    let edge = sample(&v.edge, v.w, v.h, q);
                    if edge.is_nan() || edge >= -0.8 {
                        continue;
                    }
                    let Some(px) = camera.project(p.as_dvec3()) else {
                        continue;
                    };
                    let c = picture.sample(px.x as f32, px.y as f32) / 255.0;
                    let c = Vec3::from_array(c.to_array().map(to_linear));
                    let near = (-edge / 4.0).min(1.0);
                    all.push((cos * cos * near / (z * z), c));
                }
                if all.is_empty() {
                    return (Vec3::ZERO, 0.0);
                }
                // Un reflet n'est vu que d'un côté : les couleurs loin de la médiane partent.
                all.sort_unstable_by(|a, b| light(a.1).total_cmp(&light(b.1)));
                let mid = light(all[(all.len() - 1) / 2].1);
                let keep = |c: Vec3| all.len() < 3 || (light(c) - mid).abs() < 0.25 * mid + 0.02;
                let (mut sum, mut w, mut top) = (Vec3::ZERO, 0f32, 0f32);
                for (k, c) in all.iter().filter(|a| keep(a.1)) {
                    // Les meilleures photos dominent : l'image reste nette.
                    let k3 = k * k * k;
                    sum += *c * k3;
                    w += k3;
                    top = top.max(*k);
                }
                (sum / w, (top * 4.0).min(1.0))
            })
            .collect();
        for (i, (c, s)) in all.into_iter().enumerate() {
            (self.color[i], self.seen[i]) = (c, s);
        }
    }

    /// Remplit les texels que personne n'a vus, et les bords, de proche en proche.
    pub fn fill(&mut self) {
        // Du plus grossier au plus fin (« push-pull »).
        let mut stack = vec![(
            self.side,
            self.color
                .iter()
                .zip(&self.seen)
                .map(|(c, s)| {
                    if *s > 0.0 {
                        c.extend(1.0)
                    } else {
                        glam::Vec4::ZERO
                    }
                })
                .collect::<Vec<_>>(),
        )];
        while stack[stack.len() - 1].0 > 1 {
            let (n, v) = &stack[stack.len() - 1];
            let m = n.div_ceil(2);
            let next = (0..m * m)
                .into_par_iter()
                .with_min_len(1024)
                .map(|i| {
                    let (x, y) = (i % m * 2, i / m * 2);
                    let mut s = glam::Vec4::ZERO;
                    for (a, b) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                        if x + a < *n && y + b < *n {
                            s += v[(y + b) * n + x + a];
                        }
                    }
                    if s.w > 0.0 { s / s.w } else { s }
                })
                .collect();
            stack.push((m, next));
        }
        while stack.len() > 1 {
            let Some((m, low)) = stack.pop() else { break };
            let k = stack.len() - 1;
            let n = stack[k].0;
            for (i, v) in stack[k].1.iter_mut().enumerate() {
                if v.w == 0.0 {
                    *v = low[i / n / 2 * m + i % n / 2];
                }
            }
        }
        for (c, v) in self.color.iter_mut().zip(&stack[0].1) {
            *c = v.truncate();
        }
    }

    /// Part de la surface que les photos montrent.
    #[must_use]
    pub fn share(&self) -> f64 {
        let all = self.face.iter().filter(|f| **f > 0).count().max(1);
        let seen = self
            .face
            .iter()
            .zip(&self.seen)
            .filter(|(f, s)| **f > 0 && **s > 0.05)
            .count();
        seen as f64 / all as f64
    }

    /// Retire la lumière de la pièce : éclairement lisse selon l'orientation (harmoniques
    /// sphériques d'ordre 2, R. Ramamoorthi 2001) et coins sombres, séparés des couleurs propres.
    /// `white` : couleur d'une feuille blanche posée à plat dans la même lumière.
    pub fn unlight(&mut self, s: &Surface, white: Option<Vec3>) {
        let step = (self.side * self.side / 60_000).max(1) | 1;
        let bvh = Bvh::new(s);
        let reach = s.bounds().map_or(1.0, |(a, b)| (b - a).length());
        let picks: Vec<usize> = (0..self.color.len())
            .step_by(step)
            .filter(|i| self.seen[*i] > 0.15 && light(self.color[*i]) > 0.002)
            .collect();
        if picks.len() < 200 {
            return;
        }
        let open: Vec<f32> = picks
            .par_iter()
            .map(|&i| openness(&bvh, self.place[i], self.normal[i], reach))
            .collect();
        let base: Vec<[f32; 9]> = picks.iter().map(|&i| harmonics(self.normal[i])).collect();
        let shine = |k: &[SVector<f32, 9>; 3], h: &[f32; 9]| {
            Vec3::from_array(std::array::from_fn(|c| {
                h.iter()
                    .zip(k[c].iter())
                    .map(|(a, b)| a * b)
                    .sum::<f32>()
                    .max(0.15)
            }))
        };
        let mean = picks.iter().map(|&i| light(self.color[i])).sum::<f32>() / picks.len() as f32;
        let mut k: [SVector<f32, 9>; 3] = std::array::from_fn(|_| {
            let mut v = SVector::<f32, 9>::zeros();
            v[0] = 1.0;
            v
        });
        for _ in 0..8 {
            // Couleurs propres du moment, groupées surtout par teinte.
            let own: Vec<Vec3> = picks
                .iter()
                .zip(&base)
                .zip(&open)
                .map(|((&i, h), o)| self.color[i] / (shine(&k, h) * *o))
                .collect();
            let key = |c: Vec3| {
                let l = (c.max(Vec3::splat(1e-4))).to_array().map(f32::ln);
                Vec3::new(l[0] - l[1], l[2] - l[1], 0.35 * l[1])
            };
            let keys: Vec<Vec3> = own.iter().map(|c| key(*c)).collect();
            let of = groups(&keys);
            let count = of.iter().max().map_or(1, |m| m + 1);
            let mut sum = vec![(Vec3::ZERO, 0f32); count];
            for (c, g) in own.iter().zip(&of) {
                sum[*g].0 += *c;
                sum[*g].1 += 1.0;
            }
            let paint: Vec<Vec3> = sum.iter().map(|s| s.0 / s.1.max(1.0)).collect();
            for (c, k) in k.iter_mut().enumerate() {
                let mut m = SMatrix::<f32, 9, 9>::zeros();
                let mut v = SVector::<f32, 9>::zeros();
                for (((&i, h), o), g) in picks.iter().zip(&base).zip(&open).zip(&of) {
                    let a = paint[*g][c].max(1e-4);
                    let want = self.color[i][c] / (a * o);
                    let have: f32 = h.iter().zip(k.iter()).map(|(a, b)| a * b).sum();
                    // Moins d'écoute pour ce qui ne ressemble pas : motif, reflet, ombre portée.
                    let w = 1.0 / (1.0 + ((want - have) / 0.25).powi(2));
                    let h = SVector::<f32, 9>::from(*h);
                    m += h * h.transpose() * w;
                    v += h * want * w;
                }
                let n = picks.len() as f32;
                // Rappel vers une lumière égale partout, faible au premier ordre.
                for j in 0..9 {
                    m[(j, j)] += n * if j == 0 {
                        1e-4
                    } else if j < 4 {
                        0.01
                    } else {
                        0.03
                    };
                }
                if let Some(x) = m.lu().solve(&v) {
                    *k = x;
                }
            }
        }
        // Une feuille blanche renvoie 82 % de la lumière : elle donne la couleur vraie.
        let scale = match white {
            Some(w) => {
                let up = shine(&k, &harmonics(Vec3::Z));
                up * Vec3::splat(0.82) / w.max(Vec3::splat(0.02))
            }
            None => {
                let after = picks
                    .iter()
                    .zip(&base)
                    .zip(&open)
                    .map(|((&i, h), o)| light(self.color[i] / (shine(&k, h) * *o)))
                    .sum::<f32>()
                    / picks.len() as f32;
                Vec3::splat(mean / after.max(1e-6))
            }
        };
        let (place, normal) = (&self.place, &self.normal);
        let face = &self.face;
        let side = self.side;
        // Coins sombres : calculés tous les quatre texels.
        let coarse: Vec<f32> = (0..side.div_ceil(4) * side.div_ceil(4))
            .into_par_iter()
            .map(|i| {
                let m = side.div_ceil(4);
                let (x, y) = ((i % m) * 4, i / m * 4);
                (0..16)
                    .map(|d| ((y + d / 4).min(side - 1)) * side + (x + d % 4).min(side - 1))
                    .find(|j| face[*j] > 0)
                    .map_or(1.0, |j| openness(&bvh, place[j], normal[j], reach))
            })
            .collect();
        self.color
            .par_iter_mut()
            .enumerate()
            .with_min_len(1024)
            .for_each(|(i, c)| {
                if face[i] > 0 {
                    let o = coarse[i / side / 4 * side.div_ceil(4) + i % side / 4];
                    let l = shine(&k, &harmonics(normal[i])) * o;
                    *c = (*c * scale / l).clamp(Vec3::ZERO, Vec3::splat(0.95));
                }
            });
    }

    /// Image sRGB.
    #[must_use]
    pub fn picture(&self) -> Picture {
        Picture {
            size: [self.side as u32; 2],
            data: self
                .color
                .iter()
                .flat_map(|c| {
                    c.to_array()
                        .map(|v| (to_srgb(v.clamp(0.0, 1.0)) * 255.0).round() as u8)
                })
                .collect(),
            focal: None,
        }
    }
}

fn harmonics(n: Vec3) -> [f32; 9] {
    let (x, y, z) = (n.x, n.y, n.z);
    [
        1.0,
        x,
        y,
        z,
        x * y,
        y * z,
        3.0 * z * z - 1.0,
        x * z,
        x * x - y * y,
    ]
}

/// Part du ciel de la pièce vue d'un point : 0,35 au fond d'un coin, 1 à découvert.
fn openness(bvh: &Bvh, p: Vec3, n: Vec3, reach: f32) -> f32 {
    const RAYS: usize = 24;
    let x = n.any_orthonormal_vector();
    let y = n.cross(x);
    let start = p + n * 0.004 * reach;
    let free = (0..RAYS)
        .filter(|i| {
            // Suite de Fibonacci, plus serrée vers la normale (cosinus).
            let u = (*i as f32 + 0.5) / RAYS as f32;
            let a = *i as f32 * 2.399_963;
            let r = u.sqrt();
            let d = x * (r * a.cos()) + y * (r * a.sin()) + n * (1.0 - u).sqrt();
            !bvh.blocked(start, d, 0.6 * reach) && !(d.z < 0.0 && start.z < -d.z * 0.15 * reach)
        })
        .count();
    0.35 + 0.65 * free as f32 / RAYS as f32
}

/// Huit groupes au plus (k-moyennes, départ aux points les plus éloignés).
fn groups(keys: &[Vec3]) -> Vec<usize> {
    let mut mid = vec![keys.iter().sum::<Vec3>() / keys.len() as f32];
    let near = |mid: &[Vec3], k: Vec3| {
        mid.iter()
            .enumerate()
            .map(|(i, m)| (i, m.distance_squared(k)))
            .fold((0, f32::MAX), |a, b| if b.1 < a.1 { b } else { a })
    };
    let mut of = vec![0; keys.len()];
    while mid.len() < 8 {
        // Centile 98 des distances : ni un point isolé, ni une nuance.
        let mut far: Vec<(f32, usize)> = keys
            .iter()
            .enumerate()
            .map(|(i, k)| (near(&mid, *k).1, i))
            .collect();
        let at = far.len() * 49 / 50;
        let (_, pick, _) = far.select_nth_unstable_by(at, |a, b| a.0.total_cmp(&b.0));
        if pick.0 < 0.15 * 0.15 {
            break;
        }
        mid.push(keys[pick.1]);
        for _ in 0..4 {
            let mut sum = vec![(Vec3::ZERO, 0f32); mid.len()];
            for (k, of) in keys.iter().zip(&mut of) {
                *of = near(&mid, *k).0;
                sum[*of].0 += *k;
                sum[*of].1 += 1.0;
            }
            for (m, s) in mid.iter_mut().zip(sum) {
                if s.1 > 0.0 {
                    *m = s.0 / s.1;
                }
            }
        }
    }
    of
}

/// Image sans éclairage d'un modèle texturé, vu par un appareil, et ses pixels couverts.
#[must_use]
pub fn show(
    s: &Surface,
    uv: &[[Vec2; 3]],
    paint: &Paint,
    camera: &Camera,
) -> (Vec<Vec3>, Vec<bool>) {
    let bvh = Bvh::new(s);
    let [w, h] = camera.size.map(|v| v as usize);
    (0..w * h)
        .into_par_iter()
        .with_min_len(256)
        .map(|i| {
            let d = camera
                .ray(DVec2::new((i % w) as f64 + 0.5, (i / w) as f64 + 0.5))
                .as_vec3();
            let Some(hit) = bvh.cast(camera.center().as_vec3(), d, f32::INFINITY) else {
                return (Vec3::ZERO, false);
            };
            let t = uv[hit.face as usize];
            let q = t[0] + (t[1] - t[0]) * hit.uv[0] + (t[2] - t[0]) * hit.uv[1];
            let q = (q * paint.side as f32 - 0.5).max(Vec2::ZERO);
            let (x, y) = (q.x as usize, q.y as usize);
            let at = |x: usize, y: usize| {
                paint.color[y.min(paint.side - 1) * paint.side + x.min(paint.side - 1)]
            };
            let f = q.fract();
            let top = at(x, y).lerp(at(x + 1, y), f.x);
            (
                top.lerp(at(x, y + 1).lerp(at(x + 1, y + 1), f.x), f.y),
                true,
            )
        })
        .unzip()
}

/// L'objet rendu sous l'angle d'une photo, face à elle.
#[derive(Debug, Clone)]
pub struct Beside {
    /// Écart moyen des couleurs là où les deux montrent l'objet (0 : pareil, 1 : noir et blanc).
    pub gap: f64,
    /// Part commune des deux silhouettes (1 : les mêmes).
    pub overlap: f64,
    /// La photo, où l'objet rendu remplace le vrai.
    pub picture: Picture,
}

/// Compare un modèle texturé à une photo (et son détourage) qui n'a pas servi à le faire. Le rendu
/// n'a pas d'éclairage : il est d'abord ramené à la lumière moyenne de la photo. `None` si l'objet
/// n'y est pas.
#[must_use]
pub fn beside(
    (s, uv, paint): (&Surface, &[[Vec2; 3]], &Paint),
    camera: &Camera,
    photo: &Picture,
    mask: &[u8],
) -> Option<Beside> {
    let (image, on) = show(s, uv, paint, camera);
    let seen: Vec<Vec3> = photo
        .data
        .as_chunks::<3>()
        .0
        .iter()
        .map(|p| Vec3::from_array(p.map(|v| to_linear(f32::from(v) / 255.0))))
        .collect();
    let both: Vec<usize> = (0..on.len()).filter(|&k| on[k] && mask[k] > 127).collect();
    let any = (0..on.len()).filter(|&k| on[k] || mask[k] > 127).count();
    if both.is_empty() {
        return None;
    }
    let sum = |of: &[Vec3]| both.iter().map(|&k| of[k]).sum::<Vec3>();
    let light = sum(&seen) / sum(&image).max(Vec3::splat(1e-6));
    let srgb = |c: Vec3| Vec3::from_array(c.to_array().map(|v| to_srgb(v.clamp(0.0, 1.0))));
    let gap = both
        .iter()
        .map(|&k| f64::from((srgb(image[k] * light) - srgb(seen[k])).abs().element_sum() / 3.0))
        .sum::<f64>()
        / both.len() as f64;
    let mut picture = photo.clone();
    for (k, d) in picture.data.as_chunks_mut::<3>().0.iter_mut().enumerate() {
        if on[k] {
            *d = srgb(image[k] * light).to_array().map(|v| (v * 255.0) as u8);
        }
    }
    Some(Beside {
        gap,
        overlap: both.len() as f64 / any as f64,
        picture,
    })
}
