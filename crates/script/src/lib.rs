//! `se_script` — scripts Luau de SimpleEngine.
//!
//! Phase 4 : [`ScriptHost`] charge des scripts `.luau` (via `mlua`, sandbox Luau activée),
//! les recharge à chaud quand le fichier change (`notify`) et appelle chaque tick la
//! fonction `on_tick(self, dt)` des entités qui portent un composant [`Script`].
//!
//! Règle d'or : l'état vit dans l'ECS. Les scripts lisent et écrivent les composants par
//! l'API (`entity.get`, `entity.set`, `world.query`, `input.pressed`, `audio.play`, `i18n.t`…) et rangent leur
//! état de jeu dans le composant [`Data`] ; leurs variables globales sont
//! gelées après le chargement, si bien qu'un rechargement ne perd jamais rien.
//!
//! ```lua
//! --!strict
//! local SPEED: number = 2 -- mètres par seconde
//!
//! function on_tick(self: number, dt: number)
//!     local t = entity.get(self, "Transform")
//!     t.translation[1] += SPEED * dt
//!     entity.set(self, "Transform", t)
//! end
//! ```

mod anim_api;
mod api;
mod component;
mod convert;
mod error;
mod extension;
mod flow;
mod game;
mod host;
mod log;
mod watch;

pub use component::{Data, Script, register_script_component};
pub use error::ScriptError;
pub use extension::{RESERVED_NAMESPACES, ScriptExtension, ScriptExtensions, ScriptFn};
pub use flow::{
    FLOW_EXTENSION, FLOW_VERSION, FlowAuthor, FlowStep, ScriptFlow, StepKind, auto_flow,
    flow_path_for,
};
pub use game::{AUDIO_BUSES, AudioRequest, ScriptActions, ScriptAudio, ScriptI18n};
pub use host::{DEFAULT_TICK_BUDGET, LoadFilter, ScriptHost, run_scripts};
pub use log::{LogLevel, ScriptLog, ScriptLogs};
