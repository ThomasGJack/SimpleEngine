//! Sol meuble : sable, neige ou boue où tout laisse sa trace (phase 176).

use glam::Vec2;
use serde::{Deserialize, Serialize};

use crate::component::Component;

/// Matière d'un sol meuble.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SoilKind {
    /// Sable sec.
    #[default]
    Sand,
    /// Neige posée depuis peu.
    Snow,
    /// Boue.
    Mud,
}

impl SoilKind {
    /// Toutes les matières.
    pub const ALL: [Self; 3] = [Self::Sand, Self::Snow, Self::Mud];

    /// Nom dans les fichiers et les outils.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Sand => "sand",
            Self::Snow => "snow",
            Self::Mud => "mud",
        }
    }

    /// Matière d'après son nom.
    ///
    /// # Errors
    /// Message qui liste les matières connues.
    pub fn parse(name: &str) -> Result<Self, String> {
        Self::ALL
            .into_iter()
            .find(|k| k.name() == name)
            .ok_or_else(|| {
                format!(
                    "matière « {name} » inconnue ; matières : {}",
                    Self::ALL.map(Self::name).join(", ")
                )
            })
    }
}

/// Bosse ou creux posé sur un sol meuble.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mound {
    /// Centre (X, Z), depuis le centre du sol (m).
    pub at: [f32; 2],
    /// Demi-longueurs avant rotation (m) : égales, un tas rond ; l'une plus grande, une crête.
    pub radius: [f32; 2],
    /// Hauteur (m) ; négative : un creux.
    pub height: f32,
    /// Rotation autour de la verticale (degrés).
    #[serde(default)]
    pub yaw: f32,
}

impl Mound {
    /// Hauteur ajoutée à `d` mètres du centre : ronde au sommet, douce au pied.
    #[must_use]
    pub fn rise(&self, d: Vec2) -> f32 {
        let (sin, cos) = self.yaw.to_radians().sin_cos();
        let d = Vec2::new(d.x * cos - d.y * sin, d.x * sin + d.y * cos);
        let far = (d / Vec2::from(self.radius).max(Vec2::splat(0.01))).length();
        if far >= 1.0 {
            return 0.0;
        }
        self.height * 0.5 * (1.0 + (far * std::f32::consts::PI).cos())
    }
}

/// Étendue de sable, de neige ou de boue, centrée sur le `Transform3d` de l'entité et posée sur
/// ce qu'il y a dessous : terrain, dalle, ou plan à la hauteur de l'entité. Les roues, les pieds
/// et les objets s'y enfoncent ; elle s'éboule et se creuse sans rien perdre.
///
/// ```json
/// "LooseGround": { "soil": "sand", "size": [30, 30], "mounds": [ { "at": [0, 0], "radius": [6, 6], "height": 2 } ] }
/// ```
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LooseGround {
    /// Matière.
    #[serde(default)]
    pub soil: SoilKind,
    /// Taille (X, Z) en mètres.
    pub size: [f32; 2],
    /// Épaisseur de matière (m).
    #[serde(default = "LooseGround::default_depth")]
    pub depth: f32,
    /// Finesse du relief (m) : 0,1 montre une roue et un pied.
    #[serde(default = "LooseGround::default_cell")]
    pub cell: f32,
    /// Dunes, tas et creux du départ.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mounds: Vec<Mound>,
}

impl LooseGround {
    fn default_depth() -> f32 {
        0.3
    }
    fn default_cell() -> f32 {
        0.1
    }

    /// Étendue plate de `size` mètres.
    #[must_use]
    pub fn new(soil: SoilKind, size: [f32; 2]) -> Self {
        Self {
            soil,
            size,
            depth: Self::default_depth(),
            cell: Self::default_cell(),
            mounds: Vec::new(),
        }
    }
}
