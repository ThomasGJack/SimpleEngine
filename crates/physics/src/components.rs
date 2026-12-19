//! Composants physiques sérialisables : `RigidBody` et `Collider`.
//!
//! L'état (position, vitesses) vit dans l'ECS : le monde `rapier2d` n'est qu'un cache
//! reconstruit à partir de ces composants (voir [`crate::Physics`]).

use bevy_ecs::component::Component;
use glam::Vec2;
use serde::{Deserialize, Serialize};

use crate::PhysicsError;

/// Comportement d'un corps rigide.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BodyKind {
    /// Soumis à la gravité, aux forces et aux collisions.
    #[default]
    Dynamic,
    /// Immobile (murs, sol). Ne bouge que si son `Transform` est modifié à la main.
    Fixed,
    /// Déplacé par la logique (scripts, IA) via son `Transform` ; pousse les corps dynamiques.
    Kinematic,
}

/// Corps rigide simulé par `rapier2d`, côté serveur.
///
/// Position et rotation sont celles du `Transform` de l'entité. `velocity` et
/// `angular_velocity` sont mis à jour à chaque tick ; les modifier (script, MCP)
/// change la vitesse du corps.
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RigidBody {
    /// Type de corps : `dynamic` (défaut), `fixed` ou `kinematic`.
    #[serde(default)]
    pub kind: BodyKind,
    /// Vitesse linéaire en m/s.
    #[serde(default)]
    pub velocity: Vec2,
    /// Vitesse angulaire en rad/s (sens anti-horaire).
    #[serde(default)]
    pub angular_velocity: f32,
    /// Multiplicateur de la gravité (0 = flotte).
    #[serde(default = "RigidBody::default_gravity_scale")]
    pub gravity_scale: f32,
    /// Amortissement de la vitesse linéaire (0 = aucun).
    #[serde(default)]
    pub linear_damping: f32,
    /// Amortissement de la vitesse angulaire (0 = aucun).
    #[serde(default)]
    pub angular_damping: f32,
    /// Empêche toute rotation (personnages).
    #[serde(default)]
    pub lock_rotation: bool,
    /// Détection continue des collisions (objets rapides).
    #[serde(default)]
    pub ccd: bool,
}

impl Default for RigidBody {
    fn default() -> Self {
        Self::dynamic()
    }
}

impl RigidBody {
    fn default_gravity_scale() -> f32 {
        1.0
    }

    /// Corps de type `kind`, immobile, sans amortissement.
    #[must_use]
    pub fn new(kind: BodyKind) -> Self {
        Self {
            kind,
            velocity: Vec2::ZERO,
            angular_velocity: 0.0,
            gravity_scale: 1.0,
            linear_damping: 0.0,
            angular_damping: 0.0,
            lock_rotation: false,
            ccd: false,
        }
    }

    /// Corps dynamique.
    #[must_use]
    pub fn dynamic() -> Self {
        Self::new(BodyKind::Dynamic)
    }

    /// Corps immobile.
    #[must_use]
    pub fn fixed() -> Self {
        Self::new(BodyKind::Fixed)
    }

    /// Corps cinématique.
    #[must_use]
    pub fn kinematic() -> Self {
        Self::new(BodyKind::Kinematic)
    }

    /// Mêmes réglages (hors vitesses, qui évoluent à chaque tick).
    pub(crate) fn same_settings(&self, other: &Self) -> bool {
        self.kind == other.kind
            && self.gravity_scale == other.gravity_scale
            && self.linear_damping == other.linear_damping
            && self.angular_damping == other.angular_damping
            && self.lock_rotation == other.lock_rotation
            && self.ccd == other.ccd
    }
}

/// Forme d'un collider, en mètres, avant l'échelle du `Transform`.
///
/// JSON : `{"box": {"half_extents": [0.5, 0.5]}}` ou `{"circle": {"radius": 0.5}}`.
/// (Enum « externe » : la représentation `"type"` interne est incompatible avec les
/// nombres exacts de `serde_json` utilisés par les scènes.)
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase", deny_unknown_fields)]
pub enum ColliderShape {
    /// Rectangle centré, de demi-taille `half_extents`.
    Box {
        /// Demi-largeur et demi-hauteur.
        half_extents: Vec2,
    },
    /// Disque centré.
    Circle {
        /// Rayon.
        radius: f32,
    },
}

/// Forme de collision d'une entité.
///
/// Avec un [`RigidBody`] : collider attaché au corps. Sans : obstacle immobile
/// placé au `Transform` de l'entité.
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Collider {
    /// Forme (`{"box": {"half_extents": [0.5, 0.5]}}` ou `{"circle": {"radius": 0.5}}`).
    pub shape: ColliderShape,
    /// Frottement (0 = glace).
    #[serde(default = "Collider::default_friction")]
    pub friction: f32,
    /// Rebond (0 = aucun, 1 = parfait).
    #[serde(default)]
    pub restitution: f32,
    /// Densité en kg/m² (donne la masse).
    #[serde(default = "Collider::default_density")]
    pub density: f32,
    /// Capteur : détecte les chevauchements sans bloquer.
    #[serde(default)]
    pub sensor: bool,
}

impl Collider {
    fn default_friction() -> f32 {
        0.5
    }

    fn default_density() -> f32 {
        1.0
    }

    fn with_shape(shape: ColliderShape) -> Self {
        Self {
            shape,
            friction: Self::default_friction(),
            restitution: 0.0,
            density: Self::default_density(),
            sensor: false,
        }
    }

    /// Rectangle de demi-taille `(hx, hy)` mètres.
    #[must_use]
    pub fn cuboid(hx: f32, hy: f32) -> Self {
        Self::with_shape(ColliderShape::Box {
            half_extents: Vec2::new(hx, hy),
        })
    }

    /// Disque de rayon `radius` mètres.
    #[must_use]
    pub fn circle(radius: f32) -> Self {
        Self::with_shape(ColliderShape::Circle { radius })
    }

    /// Vérifie que les dimensions sont finies et positives.
    ///
    /// # Errors
    /// [`PhysicsError::InvalidCollider`] avec la valeur fautive.
    pub fn validate(&self) -> Result<(), PhysicsError> {
        let bad = |what: &str, value: String| {
            Err(PhysicsError::InvalidCollider {
                detail: format!("{what} = {value}"),
            })
        };
        match self.shape {
            ColliderShape::Box { half_extents } => {
                if !(half_extents.is_finite() && half_extents.x > 0.0 && half_extents.y > 0.0) {
                    return bad(
                        "half_extents",
                        format!("[{}, {}] (attendu : > 0)", half_extents.x, half_extents.y),
                    );
                }
            }
            ColliderShape::Circle { radius } => {
                if !(radius.is_finite() && radius > 0.0) {
                    return bad("radius", format!("{radius} (attendu : > 0)"));
                }
            }
        }
        for (name, value) in [
            ("friction", self.friction),
            ("restitution", self.restitution),
            ("density", self.density),
        ] {
            if !(value.is_finite() && value >= 0.0) {
                return bad(name, format!("{value} (attendu : >= 0)"));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_minimal_uses_defaults() {
        let body: RigidBody = serde_json::from_str("{}").unwrap();
        assert_eq!(body, RigidBody::dynamic());
        let collider: Collider =
            serde_json::from_str(r#"{"shape": {"circle": {"radius": 0.5}}}"#).unwrap();
        assert_eq!(collider, Collider::circle(0.5));
    }

    #[test]
    fn json_round_trip() {
        let mut body = RigidBody::kinematic();
        body.velocity = Vec2::new(1.0, -2.0);
        let text = serde_json::to_string(&body).unwrap();
        assert!(text.contains("\"kinematic\""), "{text}");
        assert_eq!(serde_json::from_str::<RigidBody>(&text).unwrap(), body);
        let collider = Collider::cuboid(0.5, 1.0);
        let text = serde_json::to_string(&collider).unwrap();
        assert!(text.contains("\"box\""), "{text}");
        assert_eq!(serde_json::from_str::<Collider>(&text).unwrap(), collider);
    }

    #[test]
    fn validate_rejects_bad_sizes() {
        assert!(Collider::cuboid(0.5, 0.5).validate().is_ok());
        let err = Collider::circle(-1.0).validate().unwrap_err().to_string();
        assert!(err.contains("radius = -1"), "{err}");
        let err = Collider::cuboid(0.0, 1.0)
            .validate()
            .unwrap_err()
            .to_string();
        assert!(err.contains("half_extents"), "{err}");
    }
}
