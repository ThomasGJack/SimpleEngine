//! Visage vivant (phase 200) : muscles ([`Muscle`]), émotions ([`Emotion`], [`Expression`]), regard
//! ([`GazeKeeper`]) et leur réunion à un instant donné ([`FacePose`]).

mod component;
mod emotion;
mod gaze;
mod mood;
mod muscles;
mod pose;

pub use component::{Expression, Feeling};
pub use emotion::{Emotion, Recipe, Step, read_emotions};
pub use gaze::{Activity, GazeKeeper, blink_at, count_blinks, saccade_time, share, wander};
pub use mood::{Tone, tone_of};
pub use muscles::{FACE_MORPHS, MUSCLES, Muscle};
pub use pose::{FAR_FACE, FaceAsk, FacePose, NEAR_FACE};


#[cfg(test)]
mod tests;
