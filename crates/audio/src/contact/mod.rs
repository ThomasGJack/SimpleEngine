//! Sons du monde (phase 130) : chocs, frottements, pas et casses calculés d'après la matière, la
//! forme et la force du contact, sans fichier son ni script.

mod blast;
mod body;
mod check;
mod jet;
mod online;
mod play;
mod strike;
mod substance;
mod world;

pub use blast::{blast, blast_duration, blast_level};
pub use body::{Form, Mode, Outline, SoundBody};
pub use check::{DropCheck, Measure, Recognized, WorldSoundCheck, check_drop, check_world_sounds};
pub use jet::{hiss, jet_noise};
pub use online::{WORLD_SOUND_KIND, WorldSoundFeed, WorldSoundSender};
pub(crate) use play::ContactVoices;
pub use strike::{
    Partial, RATE, Rendered, RubKind, Scrape, Strike, contact_time, scrape, shatter, strike,
};
pub use substance::Substance;
pub(crate) use world::library;
pub use world::{
    BodySpec, Broken, Burst, ContactSound, Explosion, SoundParts, WorldRub, WorldSound,
    WorldSoundKind, WorldSounds, collect_world_sounds, hear_knock, install_world_sounds,
    sounding_body, sounding_part, step_on,
};

#[cfg(test)]
mod tests;
