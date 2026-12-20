//! Exécution des outils demandés par un agent : sur un moteur local (mêmes outils et même
//! journal que le serveur MCP) ou sur toute autre cible implémentant [`ToolExecutor`].

use std::path::PathBuf;

use se_command::CommandHistory;
use se_core::{Engine, SceneFile, world_to_scene};
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request, tool_defs};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::ToolSpec;

/// Résultat d'un appel d'outil, gardé dans la session (rejouable, comparable).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolOutcome {
    /// `false` si l'outil a renvoyé une erreur.
    pub ok: bool,
    /// Texte de la réponse (ou message d'erreur).
    pub text: String,
    /// Nombre d'images PNG renvoyées (captures, aperçus).
    #[serde(default)]
    pub images: usize,
}

impl ToolOutcome {
    /// Échec avec `message`.
    #[must_use]
    pub fn error(message: impl Into<String>) -> Self {
        Self {
            ok: false,
            text: message.into(),
            images: 0,
        }
    }
}

/// Cible des appels d'outils d'un agent.
pub trait ToolExecutor {
    /// Outils disponibles.
    fn tools(&self) -> Vec<ToolSpec>;
    /// Exécute `tool` au nom de `client`.
    fn call(&mut self, client: &str, tool: &str, args: &Value) -> ToolOutcome;
}

/// Exécuteur sur un moteur local, sans réseau : les outils sont ceux de `se_mcp`, chaque
/// appel passe par `Command` (annulable) et par le journal IA.
pub struct EngineExecutor {
    /// Moteur.
    pub engine: Engine,
    /// Historique (undo/redo).
    pub history: CommandHistory,
    /// Lecture / pause.
    pub run: RunState,
    /// Journal IA.
    pub log: McpLog,
    /// Dossier des assets.
    pub assets_root: PathBuf,
}

impl EngineExecutor {
    /// Moteur vide à 20 Hz.
    ///
    /// # Errors
    /// Texte lisible si le moteur ne démarre pas.
    pub fn new(assets_root: impl Into<PathBuf>) -> Result<Self, String> {
        Ok(Self {
            engine: Engine::new(20.0).map_err(|e| e.to_string())?,
            history: CommandHistory::default(),
            run: RunState::default(),
            log: McpLog::default(),
            assets_root: assets_root.into(),
        })
    }

    /// Moteur dont le monde contient `scene`.
    ///
    /// # Errors
    /// Texte lisible si la scène ne se charge pas.
    pub fn with_scene(assets_root: impl Into<PathBuf>, scene: &SceneFile) -> Result<Self, String> {
        let mut exec = Self::new(assets_root)?;
        let text = serde_json::to_string(scene).map_err(|e| e.to_string())?;
        se_core::load_scene_str(
            &mut exec.engine.world,
            &exec.engine.registry,
            &text,
            "branche",
        )
        .map_err(|e| e.to_string())?;
        se_command::assign_ids(&mut exec.engine.world, &exec.engine.registry);
        Ok(exec)
    }

    /// Scène actuelle du monde.
    ///
    /// # Errors
    /// Texte lisible si un composant ne se sérialise pas.
    pub fn scene(&mut self) -> Result<SceneFile, String> {
        world_to_scene(&mut self.engine.world, &self.engine.registry).map_err(|e| e.to_string())
    }
}

/// Outils du serveur MCP du moteur, au format proposé aux modèles.
#[must_use]
pub fn engine_tool_specs() -> Vec<ToolSpec> {
    tool_defs()
        .into_iter()
        .map(|d| ToolSpec {
            name: d.name.to_owned(),
            description: d.description.to_owned(),
            schema: d.schema,
        })
        .collect()
}

/// Convertit une réponse d'outil MCP en [`ToolOutcome`].
#[must_use]
pub fn outcome_from_reply(reply: Result<Vec<ToolContent>, String>) -> ToolOutcome {
    match reply {
        Ok(content) => {
            let mut text = Vec::new();
            let mut images = 0;
            for c in content {
                match c {
                    ToolContent::Text(t) => text.push(t),
                    ToolContent::Json(v) => text.push(v.to_string()),
                    ToolContent::Png(_) => images += 1,
                }
            }
            ToolOutcome {
                ok: true,
                text: text.join("\n"),
                images,
            }
        }
        Err(message) => ToolOutcome::error(message),
    }
}

impl ToolExecutor for EngineExecutor {
    fn tools(&self) -> Vec<ToolSpec> {
        engine_tool_specs()
    }

    fn call(&mut self, client: &str, tool: &str, args: &Value) -> ToolOutcome {
        let (request, mut rx) = McpRequest::new(client, tool, args.clone());
        let mut ctx = ToolContext {
            engine: &mut self.engine,
            history: &mut self.history,
            run: &mut self.run,
            log: &mut self.log,
            assets_root: &self.assets_root,
            screenshot: None,
            asset_server: None,
        };
        handle_request(&mut ctx, request);
        match rx.try_recv() {
            Ok(reply) => outcome_from_reply(reply),
            Err(_) => ToolOutcome::error(format!("l'outil « {tool} » n'a pas répondu")),
        }
    }
}
