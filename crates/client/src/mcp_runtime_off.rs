//! Build de distribution, compilé sans la feature `mcp` (phase 103) : `se_mcp` n'est pas
//! compilé. Ce module garde l'interface de `mcp_runtime` pour que `main.rs` reste le même,
//! mais `McpRuntime` ne peut pas être construit (champ `Infallible`) : tout le code qui s'en
//! sert est mort et retiré par le compilateur.

use std::convert::Infallible;
use std::path::PathBuf;

use se_command::CommandHistory;
use se_core::Engine;

use crate::capture::Capturer;

/// Lecture / pause (miroir de `se_mcp::RunState`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RunState {
    /// `true` : la logique ne tourne pas.
    pub paused: bool,
}

/// Jamais construit sans la feature `mcp`.
pub struct McpRuntime {
    /// Historique undo/redo.
    pub history: CommandHistory,
    /// Lecture / pause.
    pub run: RunState,
    /// Captures d'écran.
    pub capturer: Option<Capturer>,
    /// Dossier des assets.
    pub assets_root: PathBuf,
    never: Infallible,
}

impl McpRuntime {
    /// Sans MCP, aucun appel à traiter (le type n'existe jamais).
    pub fn pump(&mut self, _engine: &mut Engine) -> usize {
        match self.never {}
    }

    /// Voir [`Self::pump`].
    pub fn pump_loading(&mut self, _engine: &mut Engine, _all: bool) -> usize {
        match self.never {}
    }
}
