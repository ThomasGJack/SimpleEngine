//! Hasard et trigonométrie qui donnent les mêmes bits sur toutes les machines.
//!
//! Les fonctions `sin`, `exp`… de la bibliothèque standard dépendent du système ; celles de
//! `libm` sont écrites en Rust et ne changent pas.

use glam::{Vec2, Vec3};

pub(crate) const TAU: f32 = std::f32::consts::TAU;
pub(crate) const PI: f32 = std::f32::consts::PI;

pub(crate) fn sin(x: f32) -> f32 {
    libm::sinf(x)
}

pub(crate) fn cos(x: f32) -> f32 {
    libm::cosf(x)
}

pub(crate) fn atan2(y: f32, x: f32) -> f32 {
    libm::atan2f(y, x)
}

pub(crate) fn exp(x: f32) -> f32 {
    libm::expf(x)
}

pub(crate) fn pow(x: f32, y: f32) -> f32 {
    libm::powf(x.max(0.0), y)
}

pub(crate) fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

pub(crate) fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Direction unitaire, ou `other` si le vecteur est nul.
pub(crate) fn unit(v: Vec3, other: Vec3) -> Vec3 {
    let l = v.length_squared();
    if l > 1e-12 {
        v * (1.0 / l.sqrt())
    } else {
        other
    }
}

/// `v` tourné de `angle` autour de l'axe unitaire `axis` (Rodrigues).
pub(crate) fn turn(v: Vec3, axis: Vec3, angle: f32) -> Vec3 {
    let (s, c) = (sin(angle), cos(angle));
    v * c + axis.cross(v) * s + axis * (axis.dot(v) * (1.0 - c))
}

/// Un vecteur unitaire perpendiculaire à `d`.
pub(crate) fn across(d: Vec3) -> Vec3 {
    let other = if d.y.abs() < 0.95 { Vec3::Y } else { Vec3::X };
    unit(d.cross(other), Vec3::X)
}

pub(crate) fn scramble(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// Rang tiré parmi `count` pour le `n`-ième objet d'une liste, le même sur toutes les machines.
#[must_use]
pub fn pick(n: u64, count: usize) -> usize {
    (scramble(n) % count.max(1) as u64) as usize
}

/// Suite de nombres au hasard (SplitMix64).
#[derive(Debug, Clone)]
pub(crate) struct Dice(u64);

impl Dice {
    /// Suite propre à `label` : en tirer un nombre de plus ne décale pas les autres.
    pub(crate) fn new(seed: u64, label: u64) -> Self {
        Self(scramble(seed ^ scramble(label)))
    }

    pub(crate) fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        (scramble(self.0) >> 40) as f32 / (1u64 << 24) as f32
    }

    pub(crate) fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.next()
    }

    /// Autour de 0, entre -1 et 1, plus souvent près de 0.
    pub(crate) fn around(&mut self) -> f32 {
        self.next() + self.next() - 1.0
    }

    pub(crate) fn direction(&mut self) -> Vec3 {
        let y = self.range(-1.0, 1.0);
        let a = self.next() * TAU;
        let r = (1.0 - y * y).max(0.0).sqrt();
        Vec3::new(r * cos(a), y, r * sin(a))
    }
}

fn corner(x: i32, y: i32, seed: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x9e37_79b1)
        ^ (y as u32).wrapping_mul(0x85eb_ca77)
        ^ seed.wrapping_mul(0xc2b2_ae3d);
    h = (h ^ (h >> 15)).wrapping_mul(0x2c1b_3c6d);
    h = (h ^ (h >> 12)).wrapping_mul(0x297a_2d39);
    h ^= h >> 15;
    (h >> 8) as f32 / (1u32 << 24) as f32
}

/// Bruit lisse entre 0 et 1, qui se répète tous les `period` pas.
pub(crate) fn noise(p: Vec2, period: [i32; 2], seed: u32) -> f32 {
    let (fx, fy) = (p.x.floor(), p.y.floor());
    let (x, y) = (fx as i32, fy as i32);
    let ease = |t: f32| t * t * (3.0 - 2.0 * t);
    let (u, v) = (ease(p.x - fx), ease(p.y - fy));
    let at = |dx: i32, dy: i32| {
        corner(
            (x + dx).rem_euclid(period[0]),
            (y + dy).rem_euclid(period[1]),
            seed,
        )
    };
    mix(mix(at(0, 0), at(1, 0), u), mix(at(0, 1), at(1, 1), u), v)
}

/// Bruit à plusieurs échelles, entre 0 et 1.
pub(crate) fn fractal(p: Vec2, period: [i32; 2], octaves: u32, seed: u32) -> f32 {
    let (mut sum, mut weight, mut total) = (0.0, 0.5, 0.0);
    let (mut p, mut period) = (p, period);
    for i in 0..octaves {
        sum += weight * noise(p, period, seed.wrapping_add(i * 71));
        total += weight;
        weight *= 0.5;
        p *= 2.0;
        period = [period[0] * 2, period[1] * 2];
    }
    sum / total
}

/// Cellules : distance au point le plus proche, écart avec le deuxième, et numéro au hasard.
pub(crate) fn cells(p: Vec2, period: [i32; 2], seed: u32) -> (f32, f32, f32) {
    let (x, y) = (p.x.floor() as i32, p.y.floor() as i32);
    let (mut first, mut second, mut id) = (9.0f32, 9.0f32, 0.0);
    for dy in -1..=1 {
        for dx in -1..=1 {
            let (cx, cy) = (x + dx, y + dy);
            let (wx, wy) = (cx.rem_euclid(period[0]), cy.rem_euclid(period[1]));
            let at = Vec2::new(
                cx as f32 + 0.15 + 0.7 * corner(wx, wy, seed),
                cy as f32 + 0.15 + 0.7 * corner(wx, wy, seed ^ 0x55),
            );
            let d = (at - p).length();
            if d < first {
                second = first;
                first = d;
                id = corner(wx, wy, seed ^ 0xaa);
            } else if d < second {
                second = d;
            }
        }
    }
    (first, second - first, id)
}
