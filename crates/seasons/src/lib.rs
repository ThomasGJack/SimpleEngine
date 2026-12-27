//! Saisons et cycle de vie (phase 162) : climat, sols, plantes, animaux, neige et glace.
//!
//! - [`climate`] : le temps de chaque jour, déduit du [`se_ecs::Climate`] et de la date ;
//! - [`species`] : ce qui distingue un chêne d'un champ de blé ;
//! - [`plants`] : un jour de la vie d'une zone de végétation ;
//! - [`place`] : la position de chaque plante, déduite de la graine ;
//! - [`view`] : l'état compact envoyé aux clients ;
//! - [`animals`] : troupeaux, naissances, migrations et morts ;
//! - [`water`] : neige au sol et glace des lacs ;
//! - [`wildfire`] : incendies, de la première herbe aux cimes ;
//! - [`system`] : tout faire avancer dans le monde, zone par zone.
//!
//! Tout avance par jours entiers et ne dépend que de la graine, de la date et de ce qui est
//! tombé sur la zone : une zone laissée seule, puis calculée d'un coup au retour d'un joueur,
//! finit exactement dans l'état où un calcul continu l'aurait menée.

pub mod animals;
pub mod breed;
pub mod climate;
pub mod flock;
pub mod place;
pub mod plants;
pub mod species;
pub mod system;
pub mod view;
pub mod water;
pub mod wildfire;

pub use animals::{ANIMALS, Animal, animal};
pub use climate::DayWeather;
pub use flock::{FLOCKS, Flock as FlockSim, FlockKind, FlockMeasure, flock_kind};
pub use plants::Ground;
pub use species::{Growth, SPECIES, Species, species};
pub use system::{SeasonStats, SeasonViewers, catch_up, seasons_system};

/// Hachage entier vers entier (`SplitMix64`).
#[must_use]
pub(crate) fn hash(seed: u64, a: u64, b: u64) -> u64 {
    let mut z = seed
        .wrapping_mul(0x9e37_79b9_7f4a_7c15)
        .wrapping_add(a.wrapping_mul(0xd6e8_feb8_6659_fd93))
        .wrapping_add(b.wrapping_mul(0xa076_1d64_78bd_642f))
        .wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// Nombre au hasard dans [0, 1[.
#[must_use]
pub(crate) fn unit(seed: u64, a: u64, b: u64) -> f32 {
    (hash(seed, a, b) >> 40) as f32 / (1u64 << 24) as f32
}

/// Tirage reproductible dans [0, 1[, pour ce qui se montre sans se calculer.
#[must_use]
pub fn roll(seed: u64, a: u64, b: u64) -> f32 {
    unit(seed, a, b)
}

/// Passage doux de 0 (en `a`) à 1 (en `b`).
#[must_use]
pub(crate) fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
