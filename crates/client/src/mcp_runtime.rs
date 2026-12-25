//! Serveur MCP branché sur le moteur du client : traite les appels entre deux images.

use std::path::PathBuf;

use se_assets::AssetServer;
use se_command::CommandHistory;
use se_core::Engine;
use se_mcp::{McpLog, McpServer, RunState, ToolContext, handle_request};

use crate::capture::Capturer;

/// Tout ce que l'IA pilote : serveur, historique, lecture/pause, journal IA, captures.
pub struct McpRuntime {
    /// Serveur (HTTP ou stdio).
    pub server: McpServer,
    /// Historique undo/redo (partagé avec les raccourcis clavier).
    pub history: CommandHistory,
    /// Lecture / pause.
    pub run: RunState,
    /// Journal IA.
    pub log: McpLog,
    /// Captures d'écran (`None` : pas de rendu).
    pub capturer: Option<Capturer>,
    /// Dossier des assets.
    pub assets_root: PathBuf,
    /// Serveur de streaming d'assets (`--serve-assets`), utilisé par `push_assets`.
    pub asset_server: Option<AssetServer>,
}

impl McpRuntime {
    /// Traite les appels en attente. Renvoie leur nombre.
    pub fn pump(&mut self, engine: &mut Engine) -> usize {
        let mut handled = 0;
        while let Ok(request) = self.server.requests.try_recv() {
            let capturer = &mut self.capturer;
            let mut capture = |engine: &mut Engine, req: &se_mcp::ScreenshotRequest| match capturer
            {
                Some(c) => c.capture(engine, req),
                None => Err("capture indisponible : rendu désactivé".to_owned()),
            };
            if !engine.world.contains_resource::<se_fidelity::Desk>() {
                engine
                    .world
                    .insert_resource(crate::fidelity::desk(se_starter::engine_assets()));
            }
            let mut ctx = ToolContext {
                engine,
                history: &mut self.history,
                run: &mut self.run,
                log: &mut self.log,
                assets_root: &self.assets_root,
                screenshot: Some(&mut capture),
                asset_server: self.asset_server.as_ref(),
            };
            let line = format!("[mcp] {} → {}", request.client, request.tool);
            handle_request(&mut ctx, request);
            if let Some(entry) = self.log.entries().last() {
                match &entry.result {
                    Ok(s) => eprintln!("{line} : {s}"),
                    Err(e) => eprintln!("{line} : erreur : {e}"),
                }
            }
            handled += 1;
        }
        handled
    }
}
