//! `se_living_city` — ville vivante en multijoueur (phase 65, démo publique).
//!
//! Une scène de serveur qui contient un composant [`LivingCity`] (graine, taille, nombre de
//! piétons, de voitures…) devient une ville habitée où les joueurs se promènent ensemble :
//!
//! - **Plan partagé** : [`LivingPlan`] est une fonction pure de [`LivingCity`]. Le serveur et
//!   chaque client calculent le même plan ; les dizaines de milliers de pièces du décor ne
//!   passent donc jamais par le réseau.
//! - **Serveur** ([`server`]) : navmesh, piétons, circulation, voitures à conduire, commerces.
//!   Seules les entités mobiles sont répliquées, par la zone d'intérêt habituelle.
//! - **Client** ([`decor`]) : bâtiments, enseignes, forêt et avions, créés dans le monde
//!   miroir quand le message [`CITY_MESSAGE_KIND`] arrive.
//! - **Murs** : [`CityGround`] donne la hauteur du sol et les murs au serveur comme à la
//!   prédiction du client ([`CityGround::walk_rule`], `se_vehicle::Ground`).

pub mod decor;
mod ground;
mod plan;
pub mod server;

pub use decor::Decor;
pub use ground::CityGround;
pub use plan::{LivingCity, LivingPlan, ParkedSpot, ShopSpot, spawn_forest};
pub use server::{CityServer, install_server, populate_from_scene};

/// Message serveur → client : les réglages [`LivingCity`] de la ville, à l'arrivée du joueur.
pub const CITY_MESSAGE_KIND: &str = "living_city";
/// Message client → serveur : acheter le premier article du commerce le plus proche.
pub const BUY_MESSAGE_KIND: &str = "city_buy";
/// Message du serveur : voitures garées et vides, `[x, z, avant x, avant z]` chacune. Les
/// valeurs sont exactes, contrairement aux instantanés : la prédiction du joueur qui bute
/// contre une voiture donne le même résultat que le serveur.
pub const PARKED_MESSAGE_KIND: &str = "city_parked";

/// Erreurs de la ville vivante.
#[derive(Debug, thiserror::Error)]
pub enum LivingCityError {
    /// Réglage hors limites.
    #[error("LivingCity : {0}")]
    Invalid(String),
    /// Génération de la ville impossible.
    #[error("LivingCity : {0}")]
    Populate(#[from] se_populate::PopulateError),
    /// Navmesh impossible.
    #[error("LivingCity : navmesh impossible : {0}")]
    Nav(#[from] se_nav::NavError),
    /// Composant refusé par le registre.
    #[error("LivingCity : {0}")]
    Ecs(#[from] se_ecs::EcsError),
    /// Fichier de modèle impossible à écrire.
    #[error("LivingCity : écriture de « {path} » impossible : {reason}")]
    Io {
        /// Chemin.
        path: String,
        /// Raison.
        reason: String,
    },
}
