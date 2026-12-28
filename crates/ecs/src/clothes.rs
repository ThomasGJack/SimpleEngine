//! Vêtements portés (phase 189) : étoffes réelles, vêtements du catalogue et composant
//! [`Clothes`]. Un nom suffit pour habiller ; tout se règle ensuite.

use crate::component::Component;
use serde::{Deserialize, Serialize};

/// Grandeurs physiques d'une étoffe (unités SI). La chaîne suit la hauteur du vêtement ou la
/// longueur du drapeau, la trame fait le tour.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Fabric {
    /// Masse surfacique (kg/m²).
    pub density: f32,
    /// Raideur en traction : chaîne, trame (N/m).
    pub stretch: [f32; 2],
    /// Couplage chaîne et trame (N/m) : un tissu tiré se resserre de l'autre côté.
    pub coupling: f32,
    /// Raideur en cisaillement (N/m) : très faible sur un tissu, qui tombe en biais.
    pub shear: f32,
    /// Raideur en flexion (N·m).
    pub bend: f32,
    /// Distance gardée avec le corps et les autres couches (m).
    pub thickness: f32,
    /// Frottement sur la peau et sur les autres tissus (Coulomb).
    pub grip: f32,
    /// Frottement de l'air le long du tissu, ses deux faces comprises.
    pub drag: f32,
}

/// Étoffe du catalogue.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FabricInfo {
    /// Nom dans les fichiers et les outils.
    pub name: &'static str,
    /// Nom affiché.
    pub label: &'static str,
    /// À quoi elle sert.
    pub usage: &'static str,
    /// Grandeurs.
    pub fabric: Fabric,
}

const fn info(
    name: &'static str,
    label: &'static str,
    usage: &'static str,
    (density, warp, weft, coupling, shear): (f32, f32, f32, f32, f32),
    (bend, thickness, grip): (f32, f32, f32),
) -> FabricInfo {
    FabricInfo {
        name,
        label,
        usage,
        fabric: Fabric {
            density,
            stretch: [warp, weft],
            coupling,
            shear,
            bend,
            thickness,
            grip,
            drag: 0.05,
        },
    }
}

/// Étoffes connues. Jersey et polyester : fiche `docs/references-calculees/docs/14_tissu.md`.
/// Les autres : milieu des plages publiées pour ces familles (essais Kawabata), à 30 % près.
pub const FABRICS: [FabricInfo; 6] = [
    info(
        "jersey",
        "Jersey",
        "t-shirt, sous-vêtement, robe souple",
        (0.17, 250.0, 125.0, 60.0, 39.0),
        (3.5e-6, 0.003, 0.4),
    ),
    info(
        "toile",
        "Toile de coton",
        "chemise, pantalon, veste légère, bâche",
        (0.24, 6000.0, 4000.0, 600.0, 120.0),
        (2.0e-5, 0.003, 0.4),
    ),
    info(
        "polyester",
        "Polyester",
        "drapeau, short de sport, coupe-vent",
        (0.12, 15000.0, 15000.0, 1500.0, 56.0),
        (7.0e-6, 0.003, 0.3),
    ),
    info(
        "laine",
        "Laine",
        "pull, manteau, cape",
        (0.32, 1500.0, 900.0, 200.0, 60.0),
        (2.5e-5, 0.004, 0.45),
    ),
    info(
        "cuir",
        "Cuir",
        "blouson, ceinture",
        (0.75, 20000.0, 16000.0, 5000.0, 3000.0),
        (6.0e-4, 0.004, 0.5),
    ),
    info(
        "soie",
        "Soie",
        "foulard, robe, voile légère",
        (0.06, 6000.0, 4000.0, 400.0, 25.0),
        (3.0e-6, 0.003, 0.25),
    ),
];

impl Fabric {
    /// Étoffe nommée `name`.
    ///
    /// # Errors
    /// Nom inconnu : le message liste les étoffes.
    pub fn named(name: &str) -> Result<Self, String> {
        FABRICS
            .iter()
            .find(|f| f.name == name)
            .map(|f| f.fabric)
            .ok_or_else(|| {
                format!(
                    "étoffe « {name} » inconnue ; étoffes : {}",
                    FABRICS.map(|f| f.name).join(", ")
                )
            })
    }

    /// La même avec une autre masse (kg/m²) et des raideurs multipliées.
    #[must_use]
    pub fn tuned(mut self, density: Option<f32>, stretch: f32, bend: f32) -> Self {
        self.density = density.unwrap_or(self.density);
        self.stretch = self.stretch.map(|s| s * stretch);
        self.coupling *= stretch;
        self.shear *= stretch;
        self.bend *= bend;
        self
    }
}

impl Default for Fabric {
    fn default() -> Self {
        FABRICS[0].fabric
    }
}

/// Endroit du corps que couvre un vêtement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Covers {
    /// Torse, avec ou sans manches.
    Top,
    /// Taille et jambes.
    Bottom,
    /// Torse et jambes.
    Whole,
    /// Dos, par-dessus le reste.
    Back,
}

/// Vêtement du catalogue, taillé sur le corps qui le porte.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GarmentInfo {
    /// Nom dans les fichiers et les outils.
    pub name: &'static str,
    /// Nom affiché.
    pub label: &'static str,
    /// Ce qu'il couvre.
    pub covers: Covers,
    /// Rang en partant de la peau : 0 dessous, 4 dessus.
    pub layer: u8,
    /// Étoffe habituelle.
    pub fabric: &'static str,
    /// Couleur habituelle (RGB linéaire).
    pub color: [f32; 3],
}

const fn garment(
    name: &'static str,
    label: &'static str,
    (covers, layer): (Covers, u8),
    fabric: &'static str,
    color: [f32; 3],
) -> GarmentInfo {
    GarmentInfo {
        name,
        label,
        covers,
        layer,
        fabric,
        color,
    }
}

/// Vêtements que l'on sait tailler.
pub const GARMENTS: [GarmentInfo; 10] = [
    garment(
        "short",
        "Short",
        (Covers::Bottom, 0),
        "polyester",
        [0.03, 0.04, 0.07],
    ),
    garment(
        "pantalon",
        "Pantalon",
        (Covers::Bottom, 0),
        "toile",
        [0.05, 0.09, 0.2],
    ),
    garment(
        "jupe",
        "Jupe",
        (Covers::Bottom, 0),
        "toile",
        [0.3, 0.05, 0.08],
    ),
    garment(
        "tshirt",
        "T-shirt",
        (Covers::Top, 1),
        "jersey",
        [0.6, 0.6, 0.58],
    ),
    garment(
        "chemise",
        "Chemise",
        (Covers::Top, 1),
        "toile",
        [0.35, 0.5, 0.7],
    ),
    garment(
        "robe",
        "Robe",
        (Covers::Whole, 1),
        "soie",
        [0.45, 0.06, 0.1],
    ),
    garment(
        "pull",
        "Pull",
        (Covers::Top, 2),
        "laine",
        [0.35, 0.22, 0.08],
    ),
    garment(
        "veste",
        "Veste",
        (Covers::Top, 3),
        "toile",
        [0.07, 0.1, 0.06],
    ),
    garment(
        "blouson",
        "Blouson",
        (Covers::Top, 3),
        "cuir",
        [0.05, 0.025, 0.015],
    ),
    garment(
        "cape",
        "Cape",
        (Covers::Back, 4),
        "laine",
        [0.25, 0.02, 0.02],
    ),
];

/// Pièces qu'un personnage peut porter à la fois.
pub const MOST_GARMENTS: usize = 6;

/// Vêtement du catalogue nommé `name`.
///
/// # Errors
/// Nom inconnu : le message liste les vêtements.
pub fn garment_named(name: &str) -> Result<&'static GarmentInfo, String> {
    GARMENTS.iter().find(|g| g.name == name).ok_or_else(|| {
        format!(
            "vêtement « {name} » inconnu ; vêtements : {}",
            GARMENTS.map(|g| g.name).join(", ")
        )
    })
}

pub(crate) fn one() -> f32 {
    1.0
}

pub(crate) fn is_one(x: &f32) -> bool {
    (*x - 1.0).abs() < f32::EPSILON
}

/// Une pièce de la tenue. Seul `garment` est obligatoire.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Garment {
    /// Vêtement ([`GARMENTS`]).
    pub garment: String,
    /// Étoffe ([`FABRICS`]) ; absente : celle du vêtement.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fabric: Option<String>,
    /// Couleur RGB (linéaire) ; absente : celle du vêtement.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<[f32; 3]>,
    /// Ampleur : 0 près du corps, 1 normale, 2 très ample.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub ease: f32,
    /// Longueur, en part de l'habituelle.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub length: f32,
    /// Masse (kg/m²) ; absente : celle de l'étoffe.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub density: Option<f32>,
    /// Raideur à l'étirement, en part de celle de l'étoffe.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub stretch: f32,
    /// Raideur au pliage, en part de celle de l'étoffe.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub bend: f32,
}

impl Garment {
    /// Pièce `name` avec son étoffe et sa couleur habituelles.
    #[must_use]
    pub fn new(name: &str) -> Self {
        Self {
            garment: name.to_owned(),
            fabric: None,
            color: None,
            ease: 1.0,
            length: 1.0,
            density: None,
            stretch: 1.0,
            bend: 1.0,
        }
    }

    /// Fiche du catalogue.
    ///
    /// # Errors
    /// Vêtement inconnu.
    pub fn info(&self) -> Result<&'static GarmentInfo, String> {
        garment_named(&self.garment)
    }

    /// Étoffe avec ses réglages.
    ///
    /// # Errors
    /// Vêtement ou étoffe inconnus.
    pub fn cloth(&self) -> Result<Fabric, String> {
        let name = match &self.fabric {
            Some(name) => name,
            None => self.info()?.fabric,
        };
        Ok(Fabric::named(name)?.tuned(self.density, self.stretch, self.bend))
    }

    /// Vérifie les noms et les bornes.
    ///
    /// # Errors
    /// Texte lisible : ce qui ne va pas et ce qui est accepté.
    pub fn validate(&self) -> Result<(), String> {
        self.cloth()?;
        self.info()?;
        for (name, v, low, high) in [
            ("ease", self.ease, 0.0, 2.0),
            ("length", self.length, 0.3, 1.5),
            ("density", self.density.unwrap_or(0.2), 0.02, 3.0),
            ("stretch", self.stretch, 0.1, 10.0),
            ("bend", self.bend, 0.0, 100.0),
        ] {
            if !(low..=high).contains(&v) {
                return Err(format!(
                    "« {name} » = {v} pour « {} » : entre {low} et {high}",
                    self.garment
                ));
            }
        }
        Ok(())
    }
}

/// Tenue simulée d'un personnage : un `Character` ou un `Model3d` avec un squelette humain. Les
/// pièces sont taillées sur son corps et suivent ses mouvements, l'air et la gravité.
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Clothes {
    /// Pièces, dans n'importe quel ordre : chaque vêtement connaît sa couche.
    #[serde(default)]
    pub pieces: Vec<Garment>,
}

impl Clothes {
    /// Tenue des vêtements `names`.
    #[must_use]
    pub fn of(names: &[&str]) -> Self {
        Self {
            pieces: names.iter().map(|n| Garment::new(n)).collect(),
        }
    }

    /// Pièces de la peau vers l'extérieur.
    #[must_use]
    pub fn layered(&self) -> Vec<&Garment> {
        let mut out: Vec<&Garment> = self.pieces.iter().filter(|g| g.info().is_ok()).collect();
        out.sort_by_key(|g| g.info().map_or(0, |i| i.layer));
        out
    }

    /// Vérifie toute la tenue.
    ///
    /// # Errors
    /// Pièce refusée, vêtement en double, trop de pièces.
    pub fn validate(&self) -> Result<(), String> {
        if self.pieces.len() > MOST_GARMENTS {
            return Err(format!(
                "{} pièces : {MOST_GARMENTS} au plus par personnage",
                self.pieces.len()
            ));
        }
        for (k, piece) in self.pieces.iter().enumerate() {
            piece.validate()?;
            if self.pieces[..k].iter().any(|p| p.garment == piece.garment) {
                return Err(format!("« {} » est porté deux fois", piece.garment));
            }
        }
        Ok(())
    }
}

/// Ce que montre l'écran d'une tenue (outils, panneaux). Rien n'en dépend dans le jeu.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ClothesSeen {
    /// `taille`, `habille`, `simule`, `dort`, `colle` (au loin, menée par les os) ou `refuse`.
    pub state: &'static str,
    /// Taille moyenne des triangles calculés (cm) ; absente quand rien n'est calculé.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cell_cm: Option<f32>,
    /// Point le plus rapide de chaque pièce par rapport au corps (m/s).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub speeds: Vec<f32>,
    /// Vent que sent le corps (m/s), sa propre vitesse comprise.
    pub air: f32,
    /// Pourquoi la tenue est refusée.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Tenues à l'écran, par personnage.
#[derive(crate::resource::Resource, Debug, Clone, Default)]
pub struct ClothesReport(pub std::collections::HashMap<crate::entity::Entity, ClothesSeen>);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unknown_fabric_lists_the_known_ones() {
        assert!(Fabric::named("velours").unwrap_err().contains("soie"));
        for f in FABRICS {
            assert_eq!(Fabric::named(f.name), Ok(f.fabric));
        }
    }

    #[test]
    fn a_name_is_enough_to_dress() {
        let clothes: Clothes =
            serde_json::from_str(r#"{"pieces": [{"garment": "veste"}, {"garment": "tshirt"}]}"#)
                .unwrap();
        assert_eq!(clothes, Clothes::of(&["veste", "tshirt"]));
        clothes.validate().unwrap();
        assert_eq!(clothes.layered()[0].garment, "tshirt");
        for g in GARMENTS {
            Garment::new(g.name).validate().unwrap();
        }
        let error = Clothes::of(&["toge"]).validate().unwrap_err();
        assert!(error.contains("robe"), "{error}");
        assert!(
            Clothes::of(&["cape", "cape"])
                .validate()
                .unwrap_err()
                .contains("deux fois")
        );
    }
}
