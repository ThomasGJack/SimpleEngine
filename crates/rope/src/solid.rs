//! Solides que les cordes touchent, relevés dans le monde physique au début de chaque sous-pas.

use glam::{DQuat, DVec3};
use se_physics::rapier3d::prelude as rp;

/// Solide relevé.
#[derive(Clone)]
pub struct Solid {
    /// Nom stable du collider.
    pub key: u64,
    /// Entité propriétaire (`Entity::to_bits`).
    pub owner: u64,
    /// Forme.
    pub shape: rp::SharedShape,
    /// Pose au relevé.
    pub at: rp::Pose,
    /// Centre de rotation, vitesse (m/s) et rotation (rad/s), si rien d'autre ne le bouge.
    pub pivot: DVec3,
    /// Vitesse (m/s).
    pub velocity: DVec3,
    /// Rotation (rad/s).
    pub spin: DVec3,
    /// Corps de l'îlot qui le porte, et sa pose dans le repère de ce corps.
    pub body: Option<u32>,
    /// Pose dans le repère du corps qui le porte.
    pub local: (DVec3, DQuat),
    /// Frottement.
    pub friction: f64,
    /// Boîte englobante au relevé.
    pub low: DVec3,
    /// Coin opposé.
    pub high: DVec3,
}

/// Point de la surface le plus proche.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Near {
    /// Point de la surface.
    pub point: DVec3,
    /// Vers l'extérieur.
    pub normal: DVec3,
    /// Distance signée.
    pub distance: f64,
}

/// Vecteur de rapier.
#[must_use]
pub fn r(p: DVec3) -> rp::Vector {
    rp::Vector::new(p.x, p.y, p.z)
}

/// Vecteur du calcul.
#[must_use]
pub fn d(p: rp::Vector) -> DVec3 {
    DVec3::new(p.x, p.y, p.z)
}

/// Rotation du calcul.
#[must_use]
pub fn turn(q: rp::Rotation) -> DQuat {
    DQuat::from_xyzw(q.x, q.y, q.z, q.w)
}

/// Pose de rapier.
#[must_use]
pub fn pose(at: DVec3, q: DQuat) -> rp::Pose {
    rp::Pose::from_parts(r(at), rp::Rotation::from_xyzw(q.x, q.y, q.z, q.w))
}

impl Solid {
    /// Solide immobile, pour les essais.
    #[must_use]
    pub fn fixed(key: u64, shape: rp::SharedShape, at: DVec3, q: DQuat, friction: f64) -> Self {
        let at = pose(at, q);
        let bounds = shape.compute_aabb(&at);
        Self {
            key,
            owner: key,
            shape,
            at,
            pivot: DVec3::ZERO,
            velocity: DVec3::ZERO,
            spin: DVec3::ZERO,
            body: None,
            local: (DVec3::ZERO, DQuat::IDENTITY),
            friction,
            low: d(bounds.mins),
            high: d(bounds.maxs),
        }
    }

    /// Pose `after` secondes après le relevé.
    #[must_use]
    pub fn pose(&self, after: f64) -> rp::Pose {
        if self.velocity == DVec3::ZERO && self.spin == DVec3::ZERO {
            return self.at;
        }
        let turned = DQuat::from_scaled_axis(self.spin * after);
        let at =
            self.pivot + self.velocity * after + turned * (d(self.at.translation) - self.pivot);
        pose(at, turned * turn(self.at.rotation))
    }

    /// Pose quand son corps est en `at`, tourné de `q`.
    #[must_use]
    pub fn carried(&self, at: DVec3, q: DQuat) -> rp::Pose {
        pose(at + q * self.local.0, q * self.local.1)
    }

    /// Vitesse de sa matière au point `p` (m/s).
    #[must_use]
    pub fn velocity_at(&self, p: DVec3, after: f64) -> DVec3 {
        self.velocity + self.spin.cross(p - self.pivot - self.velocity * after)
    }

    /// Une sphère de rayon `reach` autour de `p` peut-elle le toucher ?
    #[must_use]
    pub fn within(&self, p: DVec3, reach: f64) -> bool {
        p.cmpge(self.low - reach).all() && p.cmple(self.high + reach).all()
    }

    /// Point de la surface le plus proche de `p`. `side` : côté connu, pour une paroi sans
    /// épaisseur (zéro : inconnu).
    #[must_use]
    pub fn nearest(&self, pose: &rp::Pose, p: DVec3, side: DVec3) -> Option<Near> {
        let found = self.shape.project_point(pose, r(p), false);
        let point = d(found.point);
        let away = p - point;
        let length = away.length();
        if length < 1e-9 {
            return None;
        }
        let mut inside = found.is_inside;
        if self.shape.as_heightfield().is_some() {
            // Un terrain n'a rien au-dessous de lui.
            inside = away.y < 0.0;
        } else if side != DVec3::ZERO
            && self
                .shape
                .as_trimesh()
                .is_some_and(|m| m.pseudo_normals().is_none())
        {
            inside = away.dot(side) < 0.0;
        }
        let sign = if inside { -1.0 } else { 1.0 };
        Some(Near {
            point,
            normal: away / length * sign,
            distance: length * sign,
        })
    }

    /// Endroit du trait de `a` à `b` le plus proche du solide : part du trait et surface. Pour une
    /// forme bombée, la distance n'a qu'un creux. Rien si tout le trait reste plus loin que `limit`.
    #[must_use]
    pub fn closest_on(
        &self,
        pose: &rp::Pose,
        (a, b): (DVec3, DVec3),
        limit: f64,
    ) -> Option<(f64, Near)> {
        let gap = |t: f64| {
            self.nearest(pose, a.lerp(b, t), DVec3::ZERO)
                .map_or(0.0, |n| n.distance)
        };
        // La distance ne varie jamais plus vite que la place sur le trait.
        if gap(0.5) - 0.5 * a.distance(b) > limit {
            return None;
        }
        // Premier tri à cinq endroits, puis section dorée autour du meilleur.
        const LOOKS: usize = 4;
        let mut best = (0, f64::MAX);
        for i in 0..=LOOKS {
            let g = gap(i as f64 / LOOKS as f64);
            if g < best.1 {
                best = (i, g);
            }
        }
        if best.1 - a.distance(b) / (2 * LOOKS) as f64 > limit {
            return None;
        }
        let at = |i: usize| i as f64 / LOOKS as f64;
        let (mut lo, mut hi) = (at(best.0.saturating_sub(1)), at((best.0 + 1).min(LOOKS)));
        const GOLD: f64 = 0.618_033_988_749_895;
        let (mut s, mut t) = (hi - GOLD * (hi - lo), lo + GOLD * (hi - lo));
        let (mut gs, mut gt) = (gap(s), gap(t));
        for _ in 0..14 {
            if gs < gt {
                (hi, t, gt) = (t, s, gs);
                s = hi - GOLD * (hi - lo);
                gs = gap(s);
            } else {
                (lo, s, gs) = (s, t, gt);
                t = lo + GOLD * (hi - lo);
                gt = gap(t);
            }
        }
        let t = 0.5 * (lo + hi);
        self.nearest(pose, a.lerp(b, t), DVec3::ZERO)
            .map(|n| (t, n))
    }

    /// Premier passage de `from` à `to` à travers la surface.
    #[must_use]
    pub fn crossing(&self, pose: &rp::Pose, from: DVec3, to: DVec3) -> Option<Near> {
        let ray = rp::Ray::new(r(from), r(to - from));
        let hit = self.shape.cast_ray_and_get_normal(pose, &ray, 1.0, false)?;
        let normal = d(hit.normal);
        (normal.dot(to - from) < 0.0).then(|| Near {
            point: from.lerp(to, hit.time_of_impact),
            normal,
            distance: 0.0,
        })
    }
}
