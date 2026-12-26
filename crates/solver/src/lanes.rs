//! Quatre nombres à la fois : un appui par voie.
//!
//! Aucune opération fondue (`mul_add`) : son résultat dépendrait du processeur.

use glam::Vec3;
pub(crate) use wide::f32x4 as Lane;

/// Un vecteur par voie.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Lane3 {
    pub x: Lane,
    pub y: Lane,
    pub z: Lane,
}

impl Lane3 {
    #[inline(always)]
    pub fn gather(mut value: impl FnMut(usize) -> Vec3) -> Self {
        let [a, b, c, d] = [value(0), value(1), value(2), value(3)];
        Self {
            x: Lane::from_array([a.x, b.x, c.x, d.x]),
            y: Lane::from_array([a.y, b.y, c.y, d.y]),
            z: Lane::from_array([a.z, b.z, c.z, d.z]),
        }
    }

    #[inline(always)]
    pub fn dot(self, o: Self) -> Lane {
        self.x * o.x + self.y * o.y + self.z * o.z
    }

    #[inline(always)]
    pub fn cross(self, o: Self) -> Self {
        Self {
            x: self.y * o.z - self.z * o.y,
            y: self.z * o.x - self.x * o.z,
            z: self.x * o.y - self.y * o.x,
        }
    }

    #[inline(always)]
    pub fn mul(self, o: Self) -> Self {
        Self {
            x: self.x * o.x,
            y: self.y * o.y,
            z: self.z * o.z,
        }
    }

    #[inline(always)]
    pub fn scale(self, s: Lane) -> Self {
        Self {
            x: self.x * s,
            y: self.y * s,
            z: self.z * s,
        }
    }

    #[inline(always)]
    pub fn add(self, o: Self) -> Self {
        Self {
            x: self.x + o.x,
            y: self.y + o.y,
            z: self.z + o.z,
        }
    }

    #[inline(always)]
    pub fn sub(self, o: Self) -> Self {
        Self {
            x: self.x - o.x,
            y: self.y - o.y,
            z: self.z - o.z,
        }
    }

    /// `self + d * s`.
    #[inline(always)]
    pub fn push(self, d: Self, s: Lane) -> Self {
        self.add(d.scale(s))
    }

    #[inline(always)]

    pub fn lane(self, i: usize) -> Vec3 {
        Vec3::new(
            self.x.to_array()[i],
            self.y.to_array()[i],
            self.z.to_array()[i],
        )
    }
}

/// Matrice symétrique par voie : xx, xy, xz, yy, yz, zz.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Sym3(pub [Lane; 6]);

impl Sym3 {
    #[inline(always)]
    pub fn mul(&self, v: Lane3) -> Lane3 {
        let [xx, xy, xz, yy, yz, zz] = self.0;
        Lane3 {
            x: xx * v.x + xy * v.y + xz * v.z,
            y: xy * v.x + yy * v.y + yz * v.z,
            z: xz * v.x + yz * v.y + zz * v.z,
        }
    }
}

/// Inverse, ou zéro pour une grandeur nulle (voie inactive, corps immobile).
#[inline(always)]
pub(crate) fn inverse(v: Lane) -> Lane {
    v.simd_gt(Lane::splat(1e-20))
        .select(Lane::ONE / v, Lane::ZERO)
}
