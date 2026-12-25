//! Phase 211 : le vrai ciel d'un lieu, d'une date et d'une heure.
//!
//! [`Ephemeris`] place le soleil, la lune et les cinq planètes visibles à l'œil nu ; [`Seen`] dit
//! où un astre se voit depuis un [`Place`]. S'y ajoutent les levers et couchers
//! ([`rise_and_set`]), les étoiles ([`stars`]), les essaims d'étoiles filantes ([`showers`]) et
//! des villes toutes prêtes ([`cities`]).
//!
//! Tout est calculé, sans fichier d'éphéméride : les séries de `tables.rs` sont ajustées sur
//! DE423 (JPL) par `tools/ciel/ephemerides.py`. Elles valent de 1950 à 2100.
//!
//! Repère du moteur : X à l'est, Y vers le haut, Z au sud.

mod bodies;
mod calendar;
pub mod cities;
mod events;
mod light;
pub mod showers;
pub mod stars;
mod tables;
mod view;

pub use bodies::{Ephemeris, PLANETS, Planet};
pub use calendar::{Date, EPOCH, delta_t, sidereal_angle};
pub use events::{Crossing, RiseSet, rise_and_set};
pub use light::{MAG_ZERO_LUX, lux_of_magnitude, moonlight, planet_magnitude};
pub use view::{
    Place, Seen, SkyView, airless_from_apparent, moon_phase_name, refraction, sky_turn, sun_seen,
};
