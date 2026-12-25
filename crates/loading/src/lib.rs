//! Phase 180 : écrans de chargement qui suivent le travail réel.
//!
//! - [`Loading`] : étapes comptées (« 34 shaders sur 52 »), avancement qui ne recule jamais,
//!   échecs. Ressource du monde, remplie par le client, les scripts et l'éditeur ;
//! - [`Timings`] : durée de chaque étape aux chargements précédents sur cette machine, qui donne
//!   la part de chacune dans la barre ;
//! - [`LoadingConfig`] : réglages du créateur (`loading.toml`) ;
//! - [`screen`] : écran `.seui` fait de ces réglages, et valeurs qu'il montre ;
//! - `LoadingView` (feature `render`) : l'écran, prêt à dessiner.

mod config;
mod progress;
pub mod screen;
mod timings;
#[cfg(feature = "render")]
mod view;

pub use config::{
    CONFIG_FILE, CONFIG_VERSION, CustomStep, LoadingConfig, LoadingError, OnMissing, Style, Wait,
};
pub use progress::{
    Answer, Failure, FailureKind, Loading, LoadingLook, LoadingOrder, LoadingOrders,
    LoadingPreview, Step, StepState, Unit, steps,
};
pub use timings::{Guide, Moment, StepTiming, TIMINGS_FILE, Timeline, Timings};
#[cfg(feature = "render")]
pub use view::LoadingView;
