//! Vaisseaux spatiaux (phase 170) : gravité de plusieurs astres, orbites et vol sans air.
//!
//! - [`kepler`] : une orbite avance par formule, sans dérive ;
//! - [`sky`] : les astres d'un système et leur attraction ;
//! - [`ship`] : étages, moteurs, rotation, air, échauffement et atterrissage.
//!
//! Distances en mètres et secondes, en 64 bits. Les axes ne tournent pas : Y vers le nord des
//! astres, l'est de X vers −Z.

pub mod kepler;
pub mod pilot;
pub mod ship;
pub mod sky;

pub use kepler::{G, Motion, Orbit, circular_speed, escape_speed, lambert, period, propagate};
pub use pilot::{Goal, Phase, Pilot, Target};
pub use ship::{
    Controls, Hold, Piloting, Reading, ShipPlan, ShipState, Stage, balance_temperature, entry_heat,
    on_pad, step,
};
pub use sky::{Air, Body, MAX_BODIES, Sky, earth, moon};
