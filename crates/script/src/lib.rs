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
mod budget;
mod bytecode;
mod completion;
mod component;
mod convert;
mod debug;
mod error;
mod extension;
mod fast;
mod flow;
mod game;
mod host;
mod log;
mod matter;
mod testing;
mod watch;

pub use budget::{
    DEFAULT_SCRIPT_BUDGET, DEFAULT_SCRIPTS_TICK_BUDGET, ScriptBudget, ScriptProfiler, ScriptReport,
    ScriptTiming,
};
pub use bytecode::{
    BYTECODE_EXTENSION, BytecodeCache, BytecodeKey, BytecodeStats, CompileOptions, LUAU_VERSION,
    OPTIMIZATION_LEVEL, bytecode_key,
};
pub use completion::{
    API_DOCS, ApiDoc, Completion, CompletionKind, GLOBAL_FUNCTIONS, KEYWORDS, complete,
    declared_names, modules,
};
pub use component::{Data, Script, register_script_component};
pub use convert::{json_to_lua, lua_to_json};
pub use debug::{DebugPause, StackFrame, breakable_lines};
pub use error::ScriptError;
pub use extension::{RESERVED_NAMESPACES, ScriptExtension, ScriptExtensions, ScriptFn};
pub use flow::{
    FLOW_EXTENSION, FLOW_VERSION, FlowAuthor, FlowStep, ScriptFlow, StepKind, auto_flow,
    flow_path_for,
};
pub use game::{
    AUDIO_BUSES, AUDIO_MIXES, AudioRequest, InputRequest, MAX_SCRIPT_PLAYERS, PlayerActions,
    RumbleRequest, ScriptActions, ScriptAudio, ScriptI18n,
};
pub use host::{
    DEFAULT_MEMORY_LIMIT, DEFAULT_TICK_BUDGET, EnvOverlay, LoadFilter, MEMORY_LIMIT_ENV,
    ScriptHost, add_session_hooks, memory_limit_from_env, run_scripts,
};
pub use log::{LogLevel, ScriptLog, ScriptLogs};
pub use matter::install_matter;
pub use testing::{
    SyntaxError, TEST_SUFFIX, TestCase, TestReport, check_source, list_test_files, run_tests,
};
