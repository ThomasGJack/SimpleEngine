//! `se_debug` — outils de debug et de performance (phase 63).
//!
//! - [`profiler`] : profileur CPU par portées, anneau des dernières images, export
//!   Chrome trace (Perfetto, `chrome://tracing`), temps GPU, et Tracy avec la feature `tracy` ;
//! - [`crash`] : gestionnaire de panique qui écrit un rapport `.secrash` lisible ;
//! - [`golden`] : comparaison d'images avec une référence (tests de rendu), image de diff ;
//! - [`blackbox`] : boîte noire, ce que le moteur et la machine ont fait seconde par seconde,
//!   en fichiers `.seblackbox`, avec un diagnostic ;
//! - [`machine`] : matériel, processeur, mémoire et carte graphique, lus par un fil à part ;
//! - [`perf`] : références de performance `.seperf` et détection des régressions.
//!
//! Tout est pilotable par l'IA via les outils MCP de `se_mcp` (`profile_start`,
//! `golden_check`, `perf_check`…).

pub mod blackbox;
pub mod crash;
pub mod dialog;
mod error;
pub mod golden;
pub mod machine;
pub mod perf;
pub mod profiler;
#[cfg(feature = "tracy")]
pub mod tracy;

pub use blackbox::{BLACKBOX_EXTENSION, BLACKBOX_VERSION, BlackBox};
pub use crash::{CRASH_EXTENSION, CRASH_VERSION, CrashReport, CrashSummary};
pub use error::DebugError;
pub use golden::{GoldenResult, GoldenTolerance, compare_images, compare_png};
pub use perf::{
    PERF_EXTENSION, PERF_VERSION, PerfBaseline, PerfComparison, PerfMetric, PerfReport,
};
pub use profiler::{
    DEFAULT_FRAME_CAPACITY, FrameProfile, Profiler, ProfilerHandle, Scope, ScopeSample, ScopeStats,
};
