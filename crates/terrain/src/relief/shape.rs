//! Formes de sculpture volumique de Relief : champs de distance signée (négatif = roche,
//! positif = air) et opérations d'ajout ou de creusement, avec fondu doux.

use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};

use crate::TerrainError;

/// Forme d'une opération de sculpture. Les angles sont en degrés, autour de l'axe Y.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shape {
    /// Boule (rocher, cratère, poche de grotte).
    Sphere {
        /// Centre (m).
        center: [f32; 3],
        /// Rayon (m).
        radius: f32,
    },
    /// Segment épaissi : tunnel quand on creuse, pilier ou crête quand on ajoute.
    Capsule {
        /// Première extrémité (m).
        a: [f32; 3],
        /// Seconde extrémité (m).
        b: [f32; 3],
        /// Rayon (m).
        radius: f32,
    },
    /// Pavé tourné autour de Y : falaise verticale, surplomb, plateau, entaille.
    Box {
        /// Centre (m).
        center: [f32; 3],
        /// Demi-dimensions (m).
        half_size: [f32; 3],
        /// Rotation autour de Y (degrés).
        #[serde(default)]
        yaw_degrees: f32,
    },
    /// Arche de pierre : deux piliers et une voûte en demi-anneau. L'ouverture s'étend le
    /// long de l'axe X local (tourné de `yaw_degrees`), on la traverse le long de Z local.
    Arch {
        /// Milieu de l'ouverture, au niveau du sol (m).
        center: [f32; 3],
        /// Largeur intérieure de l'ouverture (m).
        span: f32,
        /// Hauteur libre sous la voûte (m).
        height: f32,
        /// Épaisseur de la pierre (m).
        thickness: f32,
        /// Profondeur de l'arche, dans le sens du passage (m).
        width: f32,
        /// Rotation autour de Y (degrés).
        #[serde(default)]
        yaw_degrees: f32,
    },
}

/// Ajouter de la roche ou en retirer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SculptMode {
    /// Ajoute de la matière (union).
    Add,
    /// Creuse (soustraction).
    Subtract,
}

/// Une opération de sculpture volumique, rejouée dans l'ordre sur le relief.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SculptOp {
    /// Ajout ou creusement.
    pub mode: SculptMode,
    /// Forme.
    pub shape: Shape,
    /// Largeur du fondu avec le relief existant (m, 0 = arête vive).
    #[serde(default)]
    pub smooth: f32,
}

/// Distance signée d'un pavé centré à l'origine.
fn box_sdf(q: Vec3, half: Vec3) -> f32 {
    let d = q.abs() - half;
    d.max(Vec3::ZERO).length() + d.max_element().min(0.0)
}

fn box2_sdf(q: Vec2, half: Vec2) -> f32 {
    let d = q.abs() - half;
    d.max(Vec2::ZERO).length() + d.max_element().min(0.0)
}

/// Point exprimé dans le repère local d'une forme tournée de `yaw` degrés autour de Y.
fn to_local(p: Vec3, center: Vec3, yaw_degrees: f32) -> Vec3 {
    let d = p - center;
    let yaw = yaw_degrees.to_radians();
    let (s, c) = (crate::exact::sin(yaw), crate::exact::cos(yaw));
    Vec3::new(c * d.x - s * d.z, d.y, s * d.x + c * d.z)
}

fn finite3(v: [f32; 3]) -> bool {
    v.iter().all(|c| c.is_finite())
}

impl Shape {
    /// Distance signée au point `p` (négative à l'intérieur).
    #[must_use]
    pub fn sdf(&self, p: Vec3) -> f32 {
        match self {
            Self::Sphere { center, radius } => (p - Vec3::from(*center)).length() - radius,
            Self::Capsule { a, b, radius } => {
                let (a, b) = (Vec3::from(*a), Vec3::from(*b));
                let ab = b - a;
                let t = ((p - a).dot(ab) / ab.length_squared().max(1e-6)).clamp(0.0, 1.0);
                (p - (a + ab * t)).length() - radius
            }
            Self::Box {
                center,
                half_size,
                yaw_degrees,
            } => box_sdf(
                to_local(p, Vec3::from(*center), *yaw_degrees),
                Vec3::from(*half_size),
            ),
            Self::Arch {
                center,
                span,
                height,
                thickness,
                width,
                yaw_degrees,
            } => {
                let q = to_local(p, Vec3::from(*center), *yaw_degrees);
                let inner = span * 0.5;
                let mid = inner + thickness * 0.5;
                // Centre de la voûte : sa face intérieure culmine à `height`.
                let cy = (height - inner).max(0.0);
                let ring = ((Vec2::new(q.x, q.y - cy).length() - mid).abs() - thickness * 0.5)
                    .max(cy - q.y);
                // Piliers, enfoncés sous le sol pour s'ancrer.
                let foot = -thickness.max(2.0);
                let pillar_half = Vec2::new(thickness * 0.5, (cy - foot) * 0.5);
                let pillar = box2_sdf(
                    Vec2::new(q.x.abs() - mid, q.y - (cy + foot) * 0.5),
                    pillar_half,
                );
                let d2 = ring.min(pillar);
                d2.max(q.z.abs() - width * 0.5)
            }
        }
    }

    /// Boîte englobante `(min, max)` (m).
    #[must_use]
    pub fn aabb(&self) -> (Vec3, Vec3) {
        match self {
            Self::Sphere { center, radius } => {
                let c = Vec3::from(*center);
                (c - Vec3::splat(*radius), c + Vec3::splat(*radius))
            }
            Self::Capsule { a, b, radius } => {
                let (a, b) = (Vec3::from(*a), Vec3::from(*b));
                (
                    a.min(b) - Vec3::splat(*radius),
                    a.max(b) + Vec3::splat(*radius),
                )
            }
            Self::Box {
                center,
                half_size,
                yaw_degrees,
            } => {
                let yaw = yaw_degrees.to_radians();
                let (s, c) = (crate::exact::sin(yaw), crate::exact::cos(yaw));
                let h = Vec3::from(*half_size);
                let ext = Vec3::new(
                    c.abs() * h.x + s.abs() * h.z,
                    h.y,
                    s.abs() * h.x + c.abs() * h.z,
                );
                let c = Vec3::from(*center);
                (c - ext, c + ext)
            }
            Self::Arch {
                center,
                span,
                height,
                thickness,
                width,
                ..
            } => {
                let r = span * 0.5 + thickness;
                let reach = r.max(width * 0.5);
                let c = Vec3::from(*center);
                (
                    Vec3::new(c.x - reach, c.y - thickness.max(2.0), c.z - reach),
                    Vec3::new(
                        c.x + reach,
                        c.y + height.max(span * 0.5) + thickness,
                        c.z + reach,
                    ),
                )
            }
        }
    }

    /// Vérifie les dimensions (finies, strictement positives).
    ///
    /// # Errors
    /// Message qui nomme le champ fautif.
    pub fn validate(&self) -> Result<(), TerrainError> {
        let bad = |what: &str| {
            Err(TerrainError::Invalid(format!(
                "forme de sculpture invalide : {what} (attendu : nombres finis, tailles > 0)"
            )))
        };
        match self {
            Self::Sphere { center, radius } => {
                if !finite3(*center) || !(radius.is_finite() && *radius > 0.0) {
                    return bad("sphere.center / sphere.radius");
                }
            }
            Self::Capsule { a, b, radius } => {
                if !finite3(*a) || !finite3(*b) || !(radius.is_finite() && *radius > 0.0) {
                    return bad("capsule.a / capsule.b / capsule.radius");
                }
            }
            Self::Box {
                center,
                half_size,
                yaw_degrees,
            } => {
                if !finite3(*center)
                    || !half_size.iter().all(|h| h.is_finite() && *h > 0.0)
                    || !yaw_degrees.is_finite()
                {
                    return bad("box.center / box.half_size / box.yaw_degrees");
                }
            }
            Self::Arch {
                center,
                span,
                height,
                thickness,
                width,
                yaw_degrees,
            } => {
                let ok = [*span, *height, *thickness, *width]
                    .iter()
                    .all(|v| v.is_finite() && *v > 0.0);
                if !finite3(*center) || !ok || !yaw_degrees.is_finite() {
                    return bad("arch.span / height / thickness / width");
                }
            }
        }
        Ok(())
    }
}

/// Minimum doux (fondu polynomial de largeur `k`).
#[must_use]
pub fn smooth_min(a: f32, b: f32, k: f32) -> f32 {
    if k <= 0.0 {
        return a.min(b);
    }
    let h = (k - (a - b).abs()).max(0.0) / k;
    a.min(b) - h * h * k * 0.25
}

impl SculptOp {
    /// Applique l'opération à la densité `d` du point `p`.
    #[must_use]
    pub fn apply(&self, d: f32, p: Vec3) -> f32 {
        let s = self.shape.sdf(p);
        match self.mode {
            SculptMode::Add => smooth_min(d, s, self.smooth),
            SculptMode::Subtract => -smooth_min(-d, s, self.smooth),
        }
    }

    /// Zone d'influence `(min, max)`, fondu compris (m).
    #[must_use]
    pub fn influence(&self) -> (Vec3, Vec3) {
        let (lo, hi) = self.shape.aabb();
        let m = Vec3::splat(self.smooth.max(0.0));
        (lo - m, hi + m)
    }

    /// Vérifie la forme et le fondu.
    ///
    /// # Errors
    /// Voir [`Shape::validate`].
    pub fn validate(&self) -> Result<(), TerrainError> {
        self.shape.validate()?;
        if !(self.smooth.is_finite() && self.smooth >= 0.0) {
            return Err(TerrainError::Invalid(format!(
                "fondu (smooth) invalide : {} (attendu : nombre fini ≥ 0)",
                self.smooth
            )));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arch_has_an_opening_and_a_vault() {
        let arch = Shape::Arch {
            center: [0.0, 0.0, 0.0],
            span: 10.0,
            height: 8.0,
            thickness: 3.0,
            width: 4.0,
            yaw_degrees: 0.0,
        };
        // Sous la voûte : de l'air.
        assert!(arch.sdf(Vec3::new(0.0, 4.0, 0.0)) > 0.0);
        // Dans la voûte au sommet : de la pierre.
        assert!(arch.sdf(Vec3::new(0.0, 9.5, 0.0)) < 0.0);
        // Dans un pilier, au ras du sol.
        assert!(arch.sdf(Vec3::new(6.5, 0.5, 0.0)) < 0.0);
        // Hors de la profondeur de l'arche.
        assert!(arch.sdf(Vec3::new(0.0, 9.5, 3.0)) > 0.0);
        let (lo, hi) = arch.aabb();
        assert!(lo.y < 0.0 && hi.y >= 11.0);
    }

    #[test]
    fn rotated_box_and_ops() {
        let b = Shape::Box {
            center: [0.0, 0.0, 0.0],
            half_size: [4.0, 1.0, 1.0],
            yaw_degrees: 90.0,
        };
        assert!(
            b.sdf(Vec3::new(0.0, 0.0, 3.5)) < 0.0,
            "tourné : long selon Z"
        );
        assert!(b.sdf(Vec3::new(3.5, 0.0, 0.0)) > 0.0);
        let dig = SculptOp {
            mode: SculptMode::Subtract,
            shape: Shape::Sphere {
                center: [0.0, 0.0, 0.0],
                radius: 2.0,
            },
            smooth: 0.0,
        };
        assert!(
            dig.apply(-5.0, Vec3::ZERO) > 0.0,
            "creusé : devient de l'air"
        );
        assert!(dig.validate().is_ok());
        let bad = SculptOp {
            smooth: -1.0,
            ..dig
        };
        assert!(bad.validate().is_err());
    }
}
