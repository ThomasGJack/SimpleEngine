//! Photo redressée (sans distorsion), à la résolution de travail, avec son détourage.

use glam::{DVec2, Mat3, Vec2, Vec3};
use rayon::prelude::*;

use crate::Picture;
use crate::geom::Camera;

/// Photo prête pour la mesure de la forme.
#[derive(Debug, Clone)]
pub struct View {
    /// Appareil sans distorsion.
    pub camera: Camera,
    /// Rotation monde → appareil.
    pub rot: Mat3,
    /// Translation monde → appareil.
    pub t: Vec3,
    /// Position de l'appareil.
    pub eye: Vec3,
    /// Focale.
    pub focal: f32,
    /// Centre de l'image.
    pub mid: Vec2,
    /// Largeur.
    pub w: usize,
    /// Hauteur.
    pub h: usize,
    /// Niveaux de gris, 0 à 1.
    pub gray: Vec<f32>,
    /// Présence de l'objet, 0 à 1.
    pub mask: Vec<f32>,
    /// Distance signée au contour, en pixels : négative dedans ; `NAN` : on ne sait pas.
    pub edge: Vec<f32>,
}

/// Distance de chaque pixel au plus proche pixel où `on` est vrai (P. Felzenszwalb et
/// D. Huttenlocher, 2012).
fn distance(on: &[bool], w: usize, h: usize) -> Vec<f32> {
    let far = ((w + h) * (w + h)) as f32;
    let mut d: Vec<f32> = on.iter().map(|v| if *v { 0.0 } else { far }).collect();
    let line = |f: &mut [f32]| {
        let n = f.len();
        let g = f.to_vec();
        let mut v = vec![0usize; n];
        let mut z = vec![0f32; n + 1];
        let mut k = 0;
        (z[0], z[1]) = (f32::NEG_INFINITY, f32::INFINITY);
        let cross = |q: usize, p: usize| {
            ((g[q] + (q * q) as f32) - (g[p] + (p * p) as f32)) / (2.0 * (q as f32 - p as f32))
        };
        for q in 1..n {
            let mut s = cross(q, v[k]);
            while k > 0 && s <= z[k] {
                k -= 1;
                s = cross(q, v[k]);
            }
            k += 1;
            v[k] = q;
            z[k] = s;
            z[k + 1] = f32::INFINITY;
        }
        k = 0;
        for (q, out) in f.iter_mut().enumerate() {
            while z[k + 1] < q as f32 {
                k += 1;
            }
            let t = q as f32 - v[k] as f32;
            *out = t * t + g[v[k]];
        }
    };
    d.chunks_exact_mut(w).for_each(line);
    let mut column = vec![0f32; h];
    for x in 0..w {
        for y in 0..h {
            column[y] = d[y * w + x];
        }
        line(&mut column);
        for y in 0..h {
            d[y * w + x] = column[y].sqrt();
        }
    }
    d
}

/// Lecture bilinéaire, centre du premier pixel en ½ ; hors de l'image, le bord.
#[must_use]
pub fn sample(data: &[f32], w: usize, h: usize, p: Vec2) -> f32 {
    let x = (p.x - 0.5).clamp(0.0, (w - 1) as f32);
    let y = (p.y - 0.5).clamp(0.0, (h - 1) as f32);
    let (x0, y0) = (x as usize, y as usize);
    let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
    let (tx, ty) = (x - x0 as f32, y - y0 as f32);
    let (a, b) = (data[y0 * w + x0], data[y0 * w + x1]);
    let (c, d) = (data[y1 * w + x0], data[y1 * w + x1]);
    let (top, low) = (a + (b - a) * tx, c + (d - c) * tx);
    top + (low - top) * ty
}

impl View {
    /// Redresse une photo à `scale` fois sa taille. `mask` : présence (0 à 255) à la taille de la
    /// photo.
    #[must_use]
    pub fn new(picture: &Picture, mask: &[u8], camera: &Camera, scale: f64) -> Self {
        let size = picture
            .size
            .map(|v| ((f64::from(v) * scale / 4.0).round() as u32).max(2) * 4);
        let flat = Camera {
            focal: camera.focal * scale,
            k: [0.0; 2],
            size,
            ..*camera
        };
        let [w, h] = size.map(|v| v as usize);
        let [pw, ph] = picture.size.map(|v| v as usize);
        let soft: Vec<f32> = mask.iter().map(|v| f32::from(*v) / 255.0).collect();
        let n = (1.0 / scale).ceil().clamp(1.0, 4.0) as usize;
        let both: Vec<(f32, f32)> = (0..w * h)
            .into_par_iter()
            .with_min_len(256)
            .map(|i| {
                let (mut g, mut m) = (0.0, 0.0);
                for k in 0..n * n {
                    let d = |v: usize| (v as f64 + 0.5) / n as f64;
                    let px = DVec2::new((i % w) as f64 + d(k % n), (i / w) as f64 + d(k / n));
                    let q = camera.distort(flat.undistort(px)).as_vec2();
                    g += picture.sample(q.x, q.y).dot(Vec3::new(0.299, 0.587, 0.114));
                    m += sample(&soft, pw, ph, q);
                }
                let k = 1.0 / (n * n) as f32;
                (g * k / 255.0, m * k)
            })
            .collect();
        let (gray, mask): (Vec<f32>, Vec<f32>) = both.into_iter().unzip();
        let edge = Self::contour(&mask, w, h);
        Self {
            camera: flat,
            rot: flat.rot.as_mat3(),
            t: flat.t.as_vec3(),
            eye: flat.center().as_vec3(),
            focal: flat.focal as f32,
            mid: flat.middle().as_vec2(),
            w,
            h,
            gray,
            mask,
            edge,
        }
    }

    /// La même, deux fois plus petite.
    #[must_use]
    pub fn half(&self) -> Self {
        let (w, h) = (self.w / 2, self.h / 2);
        let small = |v: &[f32]| -> Vec<f32> {
            (0..w * h)
                .map(|i| {
                    let j = i / w * 2 * self.w + i % w * 2;
                    (v[j] + v[j + 1] + v[j + self.w] + v[j + self.w + 1]) * 0.25
                })
                .collect()
        };
        let camera = Camera {
            focal: self.camera.focal * 0.5,
            size: [w as u32, h as u32],
            ..self.camera
        };
        Self {
            camera,
            focal: self.focal * 0.5,
            // Une colonne impaire perdue décale le centre d'un demi-pixel d'origine.
            mid: self.mid * 0.5,
            w,
            h,
            gray: small(&self.gray),
            mask: small(&self.mask),
            edge: small(&self.edge).into_iter().map(|e| e * 0.5).collect(),
            ..*self
        }
    }

    fn contour(mask: &[f32], w: usize, h: usize) -> Vec<f32> {
        let on: Vec<bool> = mask.iter().map(|m| *m >= 0.5).collect();
        let off: Vec<bool> = on.iter().map(|v| !v).collect();
        let (out, inn) = (distance(&on, w, h), distance(&off, w, h));
        (0..w * h)
            .map(|i| {
                // Près du contour, le détourage flou donne la place au dixième de pixel.
                let soft = (0.5 - mask[i]).clamp(-0.5, 0.5);
                if on[i] {
                    if inn[i] < 1.5 { soft } else { 0.5 - inn[i] }
                } else if out[i] < 1.5 {
                    soft
                } else {
                    out[i] - 0.5
                }
            })
            .collect()
    }

    /// Oublie le détourage des pixels où `hidden` est vrai (la feuille posée à côté).
    pub fn forget(&mut self, hidden: impl Fn(&Self, usize) -> bool + Sync) {
        let gone: Vec<bool> = (0..self.w * self.h)
            .into_par_iter()
            .map(|i| hidden(self, i))
            .collect();
        // La feuille n'est pas dans le détourage : tout ce qu'il montre là est l'objet.
        let all = gone.iter().filter(|g| **g).count();
        let kept = gone
            .iter()
            .zip(&self.mask)
            .filter(|(g, m)| **g && **m >= 0.5)
            .count();
        if kept * 5 < all * 3 {
            return;
        }
        for (i, gone) in gone.iter().enumerate() {
            if *gone && self.mask[i] >= 0.5 {
                self.edge[i] = f32::NAN;
            }
        }
    }

    /// Point du monde → pixel et profondeur.
    #[must_use]
    pub fn project(&self, p: Vec3) -> Option<(Vec2, f32)> {
        let v = self.rot * p + self.t;
        (v.z > 1e-6).then(|| (v.truncate() * (self.focal / v.z) + self.mid, v.z))
    }

    /// Direction d'un pixel dans le repère de l'appareil, `z = 1`.
    #[must_use]
    pub fn dir(&self, px: Vec2) -> Vec3 {
        ((px - self.mid) / self.focal).extend(1.0)
    }

    /// Pixel et profondeur → point du monde.
    #[must_use]
    pub fn lift(&self, px: Vec2, depth: f32) -> Vec3 {
        self.rot.transpose() * (self.dir(px) * depth - self.t)
    }

    /// Pixel dans l'image, à `edge` pixels du bord ?
    #[must_use]
    pub fn holds(&self, p: Vec2, edge: f32) -> bool {
        p.x >= edge && p.y >= edge && p.x <= self.w as f32 - edge && p.y <= self.h as f32 - edge
    }
}
