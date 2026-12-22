//! Sons du monde (phase 130) : chocs, frottements et pas calculés d'après la matière, la
//! forme et la force du contact, sans fichier son ni script.

mod body;
mod check;
mod online;
mod play;
mod strike;
mod substance;
mod world;

pub use body::{Form, Mode, Outline, SoundBody};
pub use check::{DropCheck, Measure, Recognized, WorldSoundCheck, check_drop, check_world_sounds};
pub use online::{WORLD_SOUND_KIND, WorldSoundFeed, WorldSoundSender};
pub(crate) use play::ContactVoices;
pub use strike::{Partial, RATE, Rendered, RubKind, Scrape, Strike, contact_time, scrape, strike};
pub use substance::Substance;
pub(crate) use world::library;
pub use world::{
    BodySpec, ContactSound, WorldRub, WorldSound, WorldSoundKind, WorldSounds,
    collect_world_sounds, hear_knock, install_world_sounds, sounding_body, step_on,
};

#[cfg(test)]
mod tests;
