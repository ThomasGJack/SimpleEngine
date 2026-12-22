//! Composant `Cloth` : vêtement simulé (tissu NeDO ou solveur classique) sur un personnage.
//!
//! Purement visuel : seul le client simule (crate `se_cloth`), le serveur ne fait que porter
//! le réglage, jamais répliquer des sommets.

use bevy_ecs::component::Component;
use serde::{Deserialize, Serialize};

/// Solveurs acceptés par [`Cloth::solver`].
pub const CLOTH_SOLVERS: [&str; 3] = ["auto", "nedo", "classique"];

fn default_iterations() -> u32 {
    5
}
fn default_solver() -> String {
    "auto".to_owned()
}
fn default_density() -> f32 {
    0.2
}
fn default_stretch() -> f32 {
    10.0
}
fn default_bend() -> f32 {
    1e-3
}
fn default_pin_height() -> f32 {
    0.03
}
fn default_friction() -> f32 {
    0.05
}
fn yes() -> bool {
    true
}

/// Vêtement simulé (composant ECS « Cloth »).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cloth {
    /// Emplacement du vêtement simulé dans le `Character` (ex. « cape », « bas »).
    pub garment: String,
    /// Itérations du solveur par sous-pas (5 = budget iGPU, 20 = mouvements rapides).
    #[serde(default = "default_iterations")]
    pub iterations: u32,
    /// « auto » (NeDO si des poids sont présents), « nedo » ou « classique ».
    #[serde(default = "default_solver")]
    pub solver: String,
    /// Masse surfacique (kg/m²).
    #[serde(default = "default_density")]
    pub density: f32,
    /// Raideur d'étirement (N/m).
    #[serde(default = "default_stretch")]
    pub stretch: f32,
    /// Raideur de flexion.
    #[serde(default = "default_bend")]
    pub bend: f32,
    /// Hauteur (m) sous le point le plus haut du vêtement où les sommets restent attachés au
    /// squelette (épaules d'une cape, taille d'une jupe).
    #[serde(default = "default_pin_height")]
    pub pin_height: f32,
    /// Frottement de l'air le long de la pièce : 0,05 pour une étoffe, 0,4 pour des cheveux.
    #[serde(default = "default_friction")]
    pub friction: f32,
    /// `false` : vêtement simplement « skinné » (personnages lointains).
    #[serde(default = "yes")]
    pub enabled: bool,
}

impl Cloth {
    /// Réglage par défaut pour un emplacement.
    #[must_use]
    pub fn new(garment: &str) -> Self {
        Self {
            garment: garment.to_owned(),
            iterations: default_iterations(),
            solver: default_solver(),
            density: default_density(),
            stretch: default_stretch(),
            bend: default_bend(),
            pin_height: default_pin_height(),
            friction: default_friction(),
            enabled: true,
        }
    }

    /// Pièce souple du catalogue dans le vent. Solveur classique : les poids appris l'ont été
    /// sans air.
    #[must_use]
    pub fn soft(slot: &str, part: &crate::SoftPart) -> Self {
        Self {
            density: part.density,
            pin_height: part.pin_height,
            solver: "classique".to_owned(),
            stretch: part.stretch,
            friction: part.friction,
            iterations: 16,
            ..Self::new(slot)
        }
    }

    /// Vérifie les valeurs.
    ///
    /// # Errors
    /// Texte lisible : valeur hors bornes, solveur inconnu.
    pub fn validate(&self) -> Result<(), String> {
        if !CLOTH_SOLVERS.contains(&self.solver.as_str()) {
            return Err(format!(
                "solveur « {} » inconnu ; solveurs : {}",
                self.solver,
                CLOTH_SOLVERS.join(", ")
            ));
        }
        if !(1..=50).contains(&self.iterations) {
            return Err(format!("iterations = {} : entre 1 et 50", self.iterations));
        }
        for (name, v, lo, hi) in [
            ("density", self.density, 0.01, 5.0),
            ("stretch", self.stretch, 0.1, 1000.0),
            ("bend", self.bend, 0.0, 1.0),
            ("friction", self.friction, 0.0, 2.0),
            ("pin_height", self.pin_height, 0.0, 2.0),
        ] {
            if !(lo..=hi).contains(&v) {
                return Err(format!("{name} = {v} : entre {lo} et {hi}"));
            }
        }
        Ok(())
    }
}
