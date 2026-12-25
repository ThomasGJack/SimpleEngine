//! Sons du monde (phase 130) : chocs, frottements, pas et casses calculés d'après la matière, la
//! forme et la force du contact, sans fichier son ni script.

mod blast;
mod body;
mod check;
mod jet;
mod online;
mod plate;
mod play;
mod steps;
mod strike;
mod substance;
mod world;

pub use blast::{blast, blast_duration, blast_level};
#[cfg(test)]
pub(crate) use body::supported_plate_modes;
pub use body::{Form, Mode, Outline, SoundBody, Support};
pub use check::{DropCheck, Measure, Recognized, WorldSoundCheck, check_drop, check_world_sounds};
pub use jet::{hiss, jet_noise};
pub use online::{WORLD_SOUND_KIND, WorldSoundFeed, WorldSoundSender};
pub(crate) use play::ContactVoices;
pub(crate) use steps::heel_speed;
pub use steps::{Step, step};
pub use strike::{
    Partial, RATE, Rendered, RubKind, Scrape, Strike, Thud, contact_time, scrape, shatter, strike,
    strike_seen,
};
pub use substance::Substance;
pub use world::{
    BodySpec, Broken, Burst, ContactSound, Explosion, SoundParts, WorldRub, WorldSound,
    WorldSoundKind, WorldSounds, collect_world_sounds, hear_knock, install_world_sounds,
    sounding_body, sounding_part, step_on,
};
pub(crate) use world::{foot, library};

#[cfg(test)]
mod tests;
