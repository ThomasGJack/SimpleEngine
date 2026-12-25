//! Étoffes réelles : masse, étirement et pliage mesurés, un nom suffit pour habiller.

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
}

impl Default for Fabric {
    fn default() -> Self {
        FABRICS[0].fabric
    }
}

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
}
