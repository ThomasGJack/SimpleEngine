//! `se_senses` — phase 138 : ce que les PNJ voient, entendent et retiennent.
//!
//! - **Vue** ([`Sight`]) : portée, angle de vue et vrais obstacles. Trois rayons (pieds,
//!   milieu, tête) partent des yeux : un muret cache un personnage accroupi, pas un géant.
//!   Repérer quelqu'un prend du temps, moins s'il est proche et bien visible.
//! - **Ouïe** ([`Hearing`]) : niveaux en décibels. Un son perd 6 dB quand la distance double,
//!   perd encore à travers un mur, ou fait le tour par la porte. Pas des joueurs, sons joués
//!   par les scripts, sources [`se_audio::AudioEmitter`], tirs et chocs sont tous entendus.
//! - **Mémoire** ([`Perception`]) : dernière position connue, certitude qui baisse, lieux où
//!   chercher, puis abandon.
//! - **Regard** : la tête se tourne vers ce qui est vu ou entendu (`Senses.gaze`).
//!
//! L'état vit dans l'ECS et avance à pas fixe : déterministe, sauvegardé avec la scène, le même
//! sur un serveur sans carte son. Les arbres de comportement (`se_gameplay`), Instinct
//! (`se_brain`), les scripts (`senses.*`, `on_see`, `on_hear`…) et le MCP lisent tous le même
//! composant [`Perception`].

mod component;
mod gaze;
mod hearing;
mod noise;
mod sight;
mod system;

pub use component::{
    Hearing, Landmarks, MAX_PERCEPTS, Mood, NoiseMaker, PerceivedBy, Percept, Perception,
    SeeThrough, Senses, Sight, all_place_names, place_names,
};
pub use hearing::{Heard, MAX_AUDIBLE_RANGE, WALL_LOSS_DB, audible_range, hear, level_at};
pub use noise::STEP_DB;
pub use sight::{Look, look};
pub use system::{
    Body, SensesStats, install, register_senses_components, senses_step, senses_threshold,
};
