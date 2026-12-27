//! Bêtes (phase 199) : allures, appuis et vie du corps de tout animal à pattes, tirés de son
//! déplacement. Aucun clip : la pose vient des mesures de l'animal et des lois de [`gait`].

mod bones;
pub mod gait;
mod measure;
mod pose;
mod shape;
mod state;
mod system;

pub use bones::{BeastBones, BeastPart, LegBones};
pub use gait::Pace;
pub use measure::{BeastMeasure, measure};
pub use shape::{BEASTS, BeastShape, CUSTOM_BEAST};
pub use state::{BeastState, Doing, Shown};
pub use system::{BeastGait, Beasts, step_beasts};

#[cfg(test)]
mod tests;
