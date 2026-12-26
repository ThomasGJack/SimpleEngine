//! Vent (phase 158) : sources locales, tissus portés par le vent, décor qui l'arrête.
//!
//! Le vent général est dans [`crate::Environment`] ; le calcul est dans `se_wind`.

use crate::component::Component;
use serde::{Deserialize, Serialize};

/// Sorte de source locale.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindSourceKind {
    /// Ventilateur, soufflerie : jet rond dans la direction +Z de l'entité.
    #[default]
    Fan,
    /// Rotor d'hélicoptère ou de drone : souffle vers le bas, qui s'étale au sol.
    Rotor,
    /// Tornade : l'air tourne, est aspiré près du sol et monte au centre.
    Tornado,
}

impl WindSourceKind {
    /// Toutes les sortes.
    pub const ALL: [Self; 3] = [Self::Fan, Self::Rotor, Self::Tornado];

    /// Nom dans les fichiers et les outils.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Fan => "fan",
            Self::Rotor => "rotor",
            Self::Tornado => "tornado",
        }
    }

    /// Sorte nommée `name`.
    ///
    /// # Errors
    /// Nom inconnu : le message liste les noms possibles.
    pub fn parse(name: &str) -> Result<Self, String> {
        Self::ALL
            .into_iter()
            .find(|k| k.name() == name)
            .ok_or_else(|| {
                format!(
                    "source de vent « {name} » inconnue ; sources possibles : {}",
                    Self::ALL.map(Self::name).join(", ")
                )
            })
    }
}

/// Source de vent locale, à la position du `Transform3d` de l'entité.
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WindSource {
    /// Sorte.
    #[serde(default)]
    pub kind: WindSourceKind,
    /// Rayon (m) des pales, ou du mur de vent d'une tornade.
    #[serde(default = "WindSource::default_radius")]
    pub radius: f32,
    /// Vitesse de l'air (m/s) à la sortie des pales, ou vitesse maximale d'une tornade.
    #[serde(default = "WindSource::default_speed")]
    pub speed: f32,
    /// Hauteur (m) d'une tornade.
    #[serde(default = "WindSource::default_height")]
    pub height: f32,
    /// En marche.
    #[serde(default = "WindSource::default_on")]
    pub on: bool,
}

impl WindSource {
    fn default_radius() -> f32 {
        0.5
    }
    fn default_speed() -> f32 {
        8.0
    }
    fn default_height() -> f32 {
        300.0
    }
    fn default_on() -> bool {
        true
    }

    /// Source de cette sorte, à des valeurs courantes : ventilateur de 1 m de diamètre,
    /// hélicoptère léger, tornade modérée (EF1).
    #[must_use]
    pub fn new(kind: WindSourceKind) -> Self {
        let (radius, speed) = match kind {
            WindSourceKind::Fan => (Self::default_radius(), Self::default_speed()),
            WindSourceKind::Rotor => (5.0, 20.0),
            WindSourceKind::Tornado => (25.0, 45.0),
        };
        Self {
            kind,
            radius,
            speed,
            height: Self::default_height(),
            on: true,
        }
    }
}

impl Default for WindSource {
    fn default() -> Self {
        Self::new(WindSourceKind::Fan)
    }
}

/// Bords d'un [`WindCloth`] qui restent attachés.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClothPins {
    /// Un côté, le long du mât : drapeau.
    #[default]
    Side,
    /// Le haut : rideau, linge, bannière.
    Top,
    /// Les quatre coins : voile, bâche.
    Corners,
}

/// Tissu porté par le vent, simulé à l'écran : drapeau, rideau, voile. Le `Transform3d` place
/// le coin haut gauche ; le tissu s'étend vers +X (largeur) et vers le bas.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WindCloth {
    /// Largeur et hauteur (m).
    #[serde(default = "WindCloth::default_size")]
    pub size: [f32; 2],
    /// Ce qui est attaché.
    #[serde(default)]
    pub pins: ClothPins,
    /// Masse du tissu (kg/m²) : 0,12 nylon, 0,3 coton, 0,5 toile de voile.
    #[serde(default = "WindCloth::default_density")]
    pub density: f32,
    /// Couleur RGB (linéaire).
    #[serde(default = "WindCloth::default_color")]
    pub color: [f32; 3],
    /// Couleurs suivantes, en bandes verticales égales (aucune : tissu uni).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stripes: Vec<[f32; 3]>,
    /// Étoffe ([`crate::FABRICS`]) : raideurs, frottement de l'air, aspect. La masse reste
    /// `density`.
    #[serde(
        default = "WindCloth::default_fabric",
        skip_serializing_if = "WindCloth::is_default_fabric"
    )]
    pub fabric: String,
    /// Raideur à l'étirement, en part de celle de l'étoffe.
    #[serde(
        default = "crate::clothes::one",
        skip_serializing_if = "crate::clothes::is_one"
    )]
    pub stretch: f32,
    /// Raideur au pliage, en part de celle de l'étoffe.
    #[serde(
        default = "crate::clothes::one",
        skip_serializing_if = "crate::clothes::is_one"
    )]
    pub bend: f32,
}

impl WindCloth {
    /// Étoffe réglée, vérifiée.
    ///
    /// # Errors
    /// Étoffe inconnue ou réglage hors bornes, en clair.
    pub fn material(&self) -> Result<crate::Fabric, String> {
        let [w, h] = self.size;
        if ![w, h].iter().all(|s| (0.05..=100.0).contains(s)) {
            return Err(format!("« size » [{w}, {h}] : de 0,05 à 100 m"));
        }
        for (name, value, low, high) in [
            ("density", self.density, 0.01, 10.0),
            ("stretch", self.stretch, 0.05, 20.0),
            ("bend", self.bend, 0.0, 1000.0),
        ] {
            if !(low..=high).contains(&value) {
                return Err(format!("« {name} » {value} : de {low} à {high}"));
            }
        }
        let fabric = crate::Fabric::named(&self.fabric)?;
        Ok(fabric.tuned(Some(self.density), self.stretch, self.bend))
    }

    fn default_fabric() -> String {
        "polyester".to_owned()
    }
    fn is_default_fabric(fabric: &String) -> bool {
        fabric == "polyester"
    }
    fn default_size() -> [f32; 2] {
        [1.5, 1.0]
    }
    fn default_density() -> f32 {
        0.12
    }
    fn default_color() -> [f32; 3] {
        [0.7, 0.05, 0.05]
    }
}

impl Default for WindCloth {
    fn default() -> Self {
        Self {
            size: Self::default_size(),
            pins: ClothPins::Side,
            density: Self::default_density(),
            color: Self::default_color(),
            stripes: Vec::new(),
            fabric: Self::default_fabric(),
            stretch: 1.0,
            bend: 1.0,
        }
    }
}

/// Posé par le serveur sur le décor immobile : un client sait ainsi ce qui arrête le vent.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WindBlocker {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bare_component_is_ready_to_use() {
        let fan: WindSource = serde_json::from_str("{}").unwrap();
        assert_eq!(fan, WindSource::default());
        let flag: WindCloth = serde_json::from_str("{}").unwrap();
        assert_eq!(flag, WindCloth::default());
        assert!(
            WindSourceKind::parse("éolienne")
                .unwrap_err()
                .contains("tornado")
        );
    }
}
