//! Erreurs de navigation, lisibles par une IA : ce qui manque et ce qui existe.

use thiserror::Error;

/// Erreur de `se_nav`.
#[derive(Debug, Error, Clone, PartialEq)]
pub enum NavError {
    /// Paramètre de construction invalide.
    #[error("configuration de navigation invalide : {0}")]
    InvalidConfig(String),
    /// Point hors de la zone couverte par le navmesh.
    #[error(
        "point ({x:.1}, {z:.1}) hors du navmesh ; zone couverte : x de {min_x:.1} à {max_x:.1}, z de {min_z:.1} à {max_z:.1}"
    )]
    OutOfBounds {
        /// X demandé.
        x: f32,
        /// Z demandé.
        z: f32,
        /// Bornes de la zone.
        min_x: f32,
        /// Bornes de la zone.
        min_z: f32,
        /// Bornes de la zone.
        max_x: f32,
        /// Bornes de la zone.
        max_z: f32,
    },
    /// Aucun sol marchable près du point.
    #[error(
        "aucune zone marchable à moins de {radius:.1} m de ({x:.1}, {z:.1}) (bâtiment, eau ou pente trop forte)"
    )]
    NotWalkable {
        /// X demandé.
        x: f32,
        /// Z demandé.
        z: f32,
        /// Rayon de recherche.
        radius: f32,
    },
    /// Départ et arrivée ne sont pas reliés.
    #[error(
        "aucun chemin entre ({from_x:.1}, {from_z:.1}) et ({to_x:.1}, {to_z:.1}) : zones non reliées ({explored} régions explorées)"
    )]
    NoPath {
        /// Départ.
        from_x: f32,
        /// Départ.
        from_z: f32,
        /// Arrivée.
        to_x: f32,
        /// Arrivée.
        to_z: f32,
        /// Régions visitées par A*.
        explored: usize,
    },
}
