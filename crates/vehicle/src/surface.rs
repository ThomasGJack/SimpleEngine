//! Revêtement sous une roue : adhérence, glissement, résistance au roulement.
//!
//! Les adhérences sont des rapports à l'asphalte sec (1,0), pris au milieu des plages
//! habituelles des mesures de freinage : asphalte mouillé ≈ 0,7, terre ≈ 0,6, neige tassée
//! ≈ 0,25, glace ≈ 0,1.

use serde::{Deserialize, Serialize};

/// Revêtement du sol.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Surface {
    /// Asphalte.
    #[default]
    Asphalt,
    /// Béton, pavés, brique.
    Concrete,
    /// Roche.
    Rock,
    /// Gravier.
    Gravel,
    /// Terre.
    Dirt,
    /// Herbe.
    Grass,
    /// Sable.
    Sand,
    /// Neige tassée.
    Snow,
    /// Glace.
    Ice,
    /// Bois (ponts, planchers).
    Wood,
    /// Métal.
    Metal,
}

/// Ce que le pneu trouve sous lui.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SurfaceGrip {
    /// Adhérence, relative à l'asphalte sec.
    pub grip: f32,
    /// Adhérence restante roue bloquée ou en plein patinage, relative à [`Self::grip`].
    pub slide: f32,
    /// Résistance au roulement, relative à l'asphalte.
    pub rolling: f32,
    /// Glissement au maximum d'adhérence, relatif à l'asphalte (sol meuble : plus grand).
    pub softness: f32,
}

impl Surface {
    /// Tous les revêtements, dans l'ordre.
    pub const ALL: [Self; 11] = [
        Self::Asphalt,
        Self::Concrete,
        Self::Rock,
        Self::Gravel,
        Self::Dirt,
        Self::Grass,
        Self::Sand,
        Self::Snow,
        Self::Ice,
        Self::Wood,
        Self::Metal,
    ];

    /// Nom dans les fichiers et les outils (« asphalt », « snow »…).
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Asphalt => "asphalt",
            Self::Concrete => "concrete",
            Self::Rock => "rock",
            Self::Gravel => "gravel",
            Self::Dirt => "dirt",
            Self::Grass => "grass",
            Self::Sand => "sand",
            Self::Snow => "snow",
            Self::Ice => "ice",
            Self::Wood => "wood",
            Self::Metal => "metal",
        }
    }

    /// Revêtement d'après son nom.
    ///
    /// # Errors
    /// Message qui liste les revêtements connus.
    pub fn parse(name: &str) -> Result<Self, String> {
        Self::ALL
            .into_iter()
            .find(|s| s.name() == name)
            .ok_or_else(|| {
                format!(
                    "revêtement « {name} » inconnu ; revêtements : {}",
                    Self::ALL.map(Self::name).join(", ")
                )
            })
    }

    /// Revêtement d'une couche de terrain ou d'un matériau réel, d'après son identifiant
    /// (`grass`, `road`, `wood_oak`, `steel`…). `None` s'il n'évoque aucun revêtement.
    #[must_use]
    pub fn of_material(id: &str) -> Option<Self> {
        const WORDS: [(&str, Surface); 32] = [
            ("asphalt", Surface::Asphalt),
            ("road", Surface::Asphalt),
            ("route", Surface::Asphalt),
            ("concrete", Surface::Concrete),
            ("brick", Surface::Concrete),
            ("cobble", Surface::Concrete),
            ("gravel", Surface::Gravel),
            ("grass", Surface::Grass),
            ("herbe", Surface::Grass),
            ("lawn", Surface::Grass),
            ("turf", Surface::Grass),
            ("gazon", Surface::Grass),
            ("sand", Surface::Sand),
            ("sable", Surface::Sand),
            ("snow", Surface::Snow),
            ("neige", Surface::Snow),
            ("ice", Surface::Ice),
            ("glace", Surface::Ice),
            ("dirt", Surface::Dirt),
            ("soil", Surface::Dirt),
            ("clay", Surface::Dirt),
            ("mud", Surface::Dirt),
            ("earth", Surface::Dirt),
            ("silt", Surface::Dirt),
            ("terre", Surface::Dirt),
            ("rock", Surface::Rock),
            ("roche", Surface::Rock),
            ("granite", Surface::Rock),
            ("wood", Surface::Wood),
            ("steel", Surface::Metal),
            ("iron", Surface::Metal),
            ("alumin", Surface::Metal),
        ];
        id.split(['_', '-', ' ', '.']).find_map(|word| {
            WORDS
                .iter()
                .find(|(w, _)| word.starts_with(w))
                .map(|(_, s)| *s)
        })
    }

    /// Adhérence sur ce revêtement. `wet` : eau (0 sec, 1 flaques), `snow` : neige tombée
    /// (0 à 1), `winter` : part de gomme hiver du pneu (0 à 1).
    #[must_use]
    pub fn grip(self, wet: f32, snow: f32, winter: f32) -> SurfaceGrip {
        let (grip, in_water, slide, rolling, softness) = match self {
            Self::Asphalt => (1.0, 0.70, 0.78, 1.0, 1.0),
            Self::Concrete => (0.95, 0.65, 0.78, 1.0, 1.0),
            Self::Rock => (0.80, 0.55, 0.80, 2.0, 1.2),
            Self::Gravel => (0.55, 0.50, 0.95, 3.0, 2.0),
            Self::Dirt => (0.62, 0.40, 0.90, 3.0, 1.8),
            Self::Grass => (0.45, 0.28, 0.85, 5.0, 1.8),
            Self::Sand => (0.40, 0.45, 1.00, 14.0, 2.5),
            Self::Snow => (0.25, 0.20, 0.95, 3.0, 2.0),
            Self::Ice => (0.10, 0.06, 0.80, 1.0, 0.8),
            Self::Wood => (0.70, 0.40, 0.80, 1.2, 1.0),
            Self::Metal => (0.50, 0.25, 0.80, 1.0, 0.9),
        };
        let wet = wet.clamp(0.0, 1.0);
        let snow = snow.clamp(0.0, 1.0);
        let winter = winter.clamp(0.0, 1.0);
        let cold = |s: Self| matches!(s, Self::Snow | Self::Ice);
        // Une gomme hiver mord la neige et la glace, et cède un peu sur sol dur.
        let rubber = |s: Self, g: f32| match s {
            Self::Snow => g + 0.13 * winter,
            Self::Ice => g + 0.06 * winter,
            _ => g * (1.0 - 0.08 * winter),
        };
        let bare = SurfaceGrip {
            grip: rubber(self, grip + (in_water - grip) * wet),
            slide,
            rolling,
            softness,
        };
        if snow <= 0.0 || cold(self) {
            return bare;
        }
        let white = Self::Snow.grip(0.0, 0.0, winter);
        let mix = |a: f32, b: f32| a + (b - a) * snow;
        SurfaceGrip {
            grip: mix(bare.grip, white.grip.min(bare.grip)),
            slide: mix(bare.slide, white.slide),
            rolling: mix(bare.rolling, white.rolling.max(bare.rolling)),
            softness: mix(bare.softness, white.softness),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn surfaces_have_names_and_an_order_of_grip() {
        for s in Surface::ALL {
            assert_eq!(Surface::parse(s.name()), Ok(s));
        }
        assert!(Surface::parse("lave").unwrap_err().contains("asphalt"));
        let g = |s: Surface| s.grip(0.0, 0.0, 0.0).grip;
        assert!(g(Surface::Asphalt) > g(Surface::Dirt));
        assert!(g(Surface::Dirt) > g(Surface::Snow));
        assert!(g(Surface::Snow) > g(Surface::Ice));
        let snowy = Surface::Asphalt.grip(0.0, 1.0, 0.0);
        assert_eq!(snowy.grip, g(Surface::Snow));
        assert!(Surface::Snow.grip(0.0, 0.0, 1.0).grip > g(Surface::Snow) + 0.1);
        assert!((Surface::Asphalt.grip(1.0, 0.0, 0.0).grip - 0.7).abs() < 1e-6);
    }

    #[test]
    fn terrain_layers_and_materials_are_recognised() {
        assert_eq!(Surface::of_material("road"), Some(Surface::Asphalt));
        assert_eq!(Surface::of_material("wood_oak_white"), Some(Surface::Wood));
        assert_eq!(
            Surface::of_material("concrete_smooth"),
            Some(Surface::Concrete)
        );
        assert_eq!(Surface::of_material("glass"), None);
    }
}
