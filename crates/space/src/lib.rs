//! Vaisseaux spatiaux (phase 170) : gravité de plusieurs astres, orbites et vol sans air.
//!
//! - [`kepler`] : une orbite avance par formule, sans dérive ;
//! - [`sky`] : les astres d'un système et leur attraction ;
//! - [`ship`] : étages, moteurs, rotation, air, échauffement et atterrissage ;
//! - [`pilot`] : ordinateur de bord (orbite, amarrage, retour) ;
//! - [`components`] / [`system`] : le tout dans une scène, un pas par tick ;
//! - [`cabin`] : marcher à bord ; [`view`] : ce que voit la caméra ;
//! - [`helm`] : un joueur aux commandes, ses touches et la suite s'il part ;
//! - [`authoring`] : les mêmes demandes pour le MCP, Luau et l'éditeur.
//!
//! Distances en mètres et secondes, en 64 bits. Les axes ne tournent pas : Y vers le nord des
//! astres, l'est de X vers −Z.

pub mod authoring;
pub mod cabin;
pub mod components;
pub mod frame;
pub mod helm;
pub mod homing;
pub mod kepler;
pub mod pilot;
pub mod ship;
pub mod sky;
pub mod system;
pub mod view;

pub use cabin::{board, leave, ship_of};
pub use components::{
    Cabin, Docked, REPLICATED, SpaceClock, SpaceFlight, SpacePart, SpaceSystem, SpaceTrack,
    Spaceship, register_space_components,
};
pub use frame::Frame;
pub use helm::{Helm, HelmKeys};
pub use kepler::{G, Motion, Orbit, circular_speed, escape_speed, lambert, period, propagate};
pub use pilot::{Goal, Phase, Pilot, Target};
pub use ship::{
    Controls, Hold, Piloting, Reading, ShipPlan, ShipState, Stage, balance_temperature, entry_heat,
    on_pad, step,
};
pub use sky::{Air, Body, MAX_BODIES, Sky, earth, moon};
pub use system::{SpaceRules, install_space, space_step};
