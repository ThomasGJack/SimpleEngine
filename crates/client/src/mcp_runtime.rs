//! Serveur MCP branché sur le moteur du client : traite les appels entre deux images.

use std::path::PathBuf;

use se_assets::AssetServer;
use se_command::CommandHistory;
use se_core::Engine;
use se_mcp::{McpLog, McpRequest, McpServer, RunState, ToolContext, handle_request};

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
    /// Appels reçus pendant un chargement, traités quand la scène est prête.
    pub waiting: Vec<McpRequest>,
}

impl McpRuntime {
    /// Traite les appels en attente. Renvoie leur nombre.
    pub fn pump(&mut self, engine: &mut Engine) -> usize {
        let mut waiting = std::mem::take(&mut self.waiting);
        while let Ok(request) = self.server.requests.try_recv() {
            waiting.push(request);
        }
        self.handle(engine, waiting)
    }

    /// Pendant un écran de chargement : les outils `loading_*` répondent tout de suite, les autres
    /// attendent que la scène soit prête, comme le jeu. `all` : un échec est à l'écran, l'IA doit
    /// pouvoir le voir et le réparer.
    pub fn pump_loading(&mut self, engine: &mut Engine, all: bool) -> usize {
        if all {
            return self.pump(engine);
        }
        let mut now = Vec::new();
        while let Ok(request) = self.server.requests.try_recv() {
            if request.tool.starts_with("loading_") {
                now.push(request);
            } else {
                self.waiting.push(request);
            }
        }
        self.handle(engine, now)
    }

    fn handle(&mut self, engine: &mut Engine, requests: Vec<McpRequest>) -> usize {
        let handled = requests.len();
        for request in requests {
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
        }
        handled
    }
}
