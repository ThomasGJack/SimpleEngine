//! `se_wear` — rouille, poussière, boue, peinture qui lâche et rayures (phase 206).
//!
//! - [`laws`] : corrosion, dépôts, dureté, chaque loi avec sa source ;
//! - [`state`] : ce qu'on voit et ce que vaut une case, déduits de [`se_ecs::Wear`] ;
//! - [`age`] : le temps qui passe, d'un coup ou jour après jour, avec le même résultat ;
//! - [`scratch`] : rayures et frottements ;
//! - [`clean`] : pluie, jet, chiffon, ponçage, peinture, et salir ;
//! - [`phrase`] : « abandonnée depuis vingt ans au bord de la mer » ;
//! - [`object`] : matière, boîte et abri d'un objet du monde ;
//! - [`authoring`] : les mêmes gestes en commandes annulables, pour le MCP et Luau ;
//! - [`request`] : ces gestes demandés en JSON ;
//! - [`system`] : ce que les objets vivent pendant le jeu.
#![forbid(unsafe_code)]

pub mod age;
pub mod authoring;
pub mod clean;
pub mod laws;
pub mod object;
pub mod phrase;
pub mod request;
pub mod scratch;
pub mod state;
pub mod system;

pub use age::{Days, Site};
pub use state::{CellLook, look};
pub use system::{WearReport, install_wear, register_wear_components};
