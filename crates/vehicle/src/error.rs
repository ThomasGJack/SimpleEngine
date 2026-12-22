//! Erreurs lisibles par une IA : ce qui manque et ce qui existe.

use thiserror::Error;

/// Erreurs du crate véhicules.
#[derive(Debug, Error)]
pub enum VehicleError {
    /// Fichier `.sevehicle` illisible.
    #[error("type de véhicule « {path} » illisible : {reason}")]
    File {
        /// Chemin du fichier.
        path: String,
        /// Détail.
        reason: String,
    },
    /// Version de fichier non gérée.
    #[error(
        "type de véhicule « {path} » : version {found} non gérée (version attendue : {expected})"
    )]
    Version {
        /// Chemin du fichier.
        path: String,
        /// Version lue.
        found: u32,
        /// Version gérée.
        expected: u32,
    },
    /// Paramètre hors limites.
    #[error("paramètre « {name} » invalide : {value} (attendu : {expected})")]
    InvalidParam {
        /// Nom du paramètre (ex. `car.max_speed`).
        name: String,
        /// Valeur reçue.
        value: f32,
        /// Plage attendue.
        expected: String,
    },
    /// Description refusée.
    #[error("{0}")]
    Invalid(String),
    /// Entité introuvable.
    #[error("entité {id} introuvable ; véhicules existants : {existing}")]
    NotFound {
        /// ID demandé.
        id: u64,
        /// IDs des véhicules existants.
        existing: String,
    },
    /// L'entité n'est pas un véhicule.
    #[error(
        "l'entité {id} n'est pas un véhicule (pas de composant « Vehicle ») ; véhicules existants : {existing}"
    )]
    NotAVehicle {
        /// ID demandé.
        id: u64,
        /// IDs des véhicules existants.
        existing: String,
    },
    /// Toutes les places sont prises.
    #[error("le véhicule {id} est plein ({seats} places occupées)")]
    Full {
        /// Véhicule.
        id: u64,
        /// Nombre de places.
        seats: usize,
    },
    /// Place demandée invalide ou occupée.
    #[error("place {seat} du véhicule {id} indisponible : {reason} ; places libres : {free}")]
    Seat {
        /// Véhicule.
        id: u64,
        /// Place demandée.
        seat: usize,
        /// Raison.
        reason: String,
        /// Places libres.
        free: String,
    },
    /// Déjà assis ailleurs.
    #[error(
        "l'entité {id} est déjà dans le véhicule {vehicle} (place {seat}) ; la faire descendre d'abord (vehicle_exit)"
    )]
    AlreadySeated {
        /// Passager.
        id: u64,
        /// Véhicule occupé.
        vehicle: u64,
        /// Place.
        seat: usize,
    },
    /// Pas dans un véhicule.
    #[error("l'entité {id} n'est dans aucun véhicule")]
    NotSeated {
        /// Entité.
        id: u64,
    },
    /// Descente impossible en mouvement.
    #[error(
        "impossible de descendre du véhicule {id} : il roule à {speed:.1} m/s (il faut moins de {max:.1} m/s)"
    )]
    TooFast {
        /// Véhicule.
        id: u64,
        /// Vitesse actuelle.
        speed: f32,
        /// Vitesse maximale pour descendre.
        max: f32,
    },
}
