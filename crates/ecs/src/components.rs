//! Composants de base : position, sprite, nom.
//!
//! Repère : Y vers le haut, 1 unité = 1 mètre (voir `CLAUDE.md`).

use crate::component::Component;
use glam::Vec2;
use serde::{Deserialize, Serialize};

/// Position, rotation et échelle d'une entité dans le monde 2D.
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[component(summary_tick)]
#[serde(deny_unknown_fields)]
pub struct Transform {
    /// Position en mètres (Y vers le haut).
    #[serde(default)]
    pub translation: Vec2,
    /// Rotation en radians, sens trigonométrique (anti-horaire).
    #[serde(default)]
    pub rotation: f32,
    /// Échelle (multiplie la taille du sprite).
    #[serde(default = "Transform::default_scale")]
    pub scale: Vec2,
}

impl Default for Transform {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Transform {
    /// Origine, sans rotation, échelle 1.
    pub const IDENTITY: Self = Self {
        translation: Vec2::ZERO,
        rotation: 0.0,
        scale: Vec2::ONE,
    };

    fn default_scale() -> Vec2 {
        Vec2::ONE
    }

    /// Transform placé en `(x, y)` mètres.
    #[must_use]
    pub fn from_xy(x: f32, y: f32) -> Self {
        Self {
            translation: Vec2::new(x, y),
            ..Self::IDENTITY
        }
    }

    /// Interpolation entre `self` (état précédent) et `next` (état courant).
    ///
    /// `alpha` = 0 donne `self`, 1 donne `next`. La rotation suit le plus court chemin.
    #[must_use]
    pub fn lerp(&self, next: &Self, alpha: f32) -> Self {
        if self == next {
            return *next;
        }
        let mut delta = (next.rotation - self.rotation) % std::f32::consts::TAU;
        if delta > std::f32::consts::PI {
            delta -= std::f32::consts::TAU;
        } else if delta < -std::f32::consts::PI {
            delta += std::f32::consts::TAU;
        }
        Self {
            translation: self.translation.lerp(next.translation, alpha),
            rotation: self.rotation + delta * alpha,
            scale: self.scale.lerp(next.scale, alpha),
        }
    }
}

/// Filtrage d'un sprite, s'il diffère de celui du projet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SpriteFilter {
    /// Pixels nets (pixel art).
    Nearest,
    /// Pixels lissés (images HD).
    Linear,
}

/// Image affichée à la position du [`Transform`] de l'entité (pivot au centre).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sprite {
    /// Chemin de l'image PNG, relatif au dossier d'assets (séparateur `/`) ; absent = rectangle
    /// de la couleur `color`.
    #[serde(default = "Sprite::default_image")]
    pub image: String,
    /// Taille affichée en mètres, avant l'échelle du [`Transform`].
    #[serde(default = "Sprite::default_size")]
    pub size: Vec2,
    /// Teinte RGBA multipliée à l'image (1.0 = inchangé).
    #[serde(default = "Sprite::default_color")]
    pub color: [f32; 4],
    /// Filtrage propre à ce sprite ; absent = filtrage du projet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filter: Option<SpriteFilter>,
    /// Partie de l'image affichée, en pixels `[x, y, largeur, hauteur]` depuis le coin haut
    /// gauche (frame d'une spritesheet) ; absent = toute l'image.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region: Option<[u32; 4]>,
    /// Plan d'affichage : le plus grand passe devant (0 par défaut, négatif = derrière). À
    /// égalité, l'ordre de la scène décide.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub layer: i32,
}

fn is_zero(n: &i32) -> bool {
    *n == 0
}

impl Sprite {
    fn default_image() -> String {
        "@white".to_owned()
    }

    fn default_size() -> Vec2 {
        Vec2::ONE
    }

    fn default_color() -> [f32; 4] {
        [1.0; 4]
    }

    /// Sprite de 1 m × 1 m sans teinte.
    #[must_use]
    pub fn new(image: impl Into<String>) -> Self {
        Self {
            image: image.into(),
            size: Self::default_size(),
            color: Self::default_color(),
            filter: None,
            region: None,
            layer: 0,
        }
    }
}

/// Lien d'un objet posé vers son modèle `.seprefab`.
///
/// Toutes les parties de l'objet portent ce composant : `part` dit laquelle. Seule la racine
/// porte aussi `path`. L'objet posé est complet sans son modèle ; le lien sert à le mettre à
/// jour quand le modèle change. Le retirer détache l'objet du modèle.
///
/// ```json
/// "PrefabLink": { "path": "prefabs/porte.seprefab", "part": "corps" }
/// ```
#[derive(Component, Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PrefabLink {
    /// Modèle, relatif au dossier des assets ; vide sur les parties attachées.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub path: String,
    /// Nom de cette partie dans le modèle (`corps`, `porte/poignee`).
    pub part: String,
}

/// Nom de [`PrefabLink`] dans les scènes et les outils.
pub const PREFAB_LINK: &str = "PrefabLink";

/// Nom lisible d'une entité (hiérarchie de l'éditeur, outils MCP, logs).
#[derive(Component, Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Name(pub String);

impl Name {
    /// Crée un nom.
    #[must_use]
    pub fn new(name: impl Into<String>) -> Self {
        Self(name.into())
    }
}

impl std::fmt::Display for Name {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transform_defaults_when_fields_missing() {
        let t: Transform = serde_json::from_str(r#"{"translation":[1.0,2.0]}"#).unwrap();
        assert_eq!(t, Transform::from_xy(1.0, 2.0));
    }

    #[test]
    fn unknown_field_is_rejected_with_expected_names() {
        let err = serde_json::from_str::<Transform>(r#"{"translation":[0,0],"pos":1}"#)
            .unwrap_err()
            .to_string();
        assert!(err.contains("pos") && err.contains("translation"), "{err}");
    }

    #[test]
    fn lerp_takes_shortest_rotation() {
        let a = Transform {
            rotation: 3.0,
            ..Transform::IDENTITY
        };
        let b = Transform {
            rotation: -3.0,
            ..Transform::IDENTITY
        };
        let mid = a.lerp(&b, 0.5);
        // Le plus court chemin passe par π, pas par 0.
        assert!(
            (mid.rotation.abs() - std::f32::consts::PI).abs() < 1e-3,
            "{mid:?}"
        );
        let half = Transform::from_xy(0.0, 0.0).lerp(&Transform::from_xy(2.0, 4.0), 0.5);
        assert_eq!(half.translation, Vec2::new(1.0, 2.0));
    }

    #[test]
    fn sprite_filter_is_lowercase_and_optional() {
        let s = Sprite {
            filter: Some(SpriteFilter::Linear),
            ..Sprite::new("a.png")
        };
        let json = serde_json::to_string(&s).unwrap();
        assert!(json.contains(r#""filter":"linear""#), "{json}");
        let plain = serde_json::to_string(&Sprite::new("a.png")).unwrap();
        assert!(!plain.contains("filter"), "{plain}");
    }
}
