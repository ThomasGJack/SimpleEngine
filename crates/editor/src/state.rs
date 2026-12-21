//! État de l'éditeur, sans GPU ni fenêtre (testable) : moteur, historique, lecture,
//! sélection, console, serveur MCP.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::time::Duration;

use bevy_ecs::entity::Entity;
use client::capture::Capturer;
use se_command::{
    Command, CommandError, CommandHistory, CommandOutput, CommandSource, EntityId, assign_ids,
    entity_by_id, existing_ids,
};
use se_core::{Engine, SceneOrder};
use se_ecs::SerializedComponents;
use se_mcp::{
    McpConfig, McpLog, McpServer, RunState, ScreenshotRequest, ToolContext, handle_request,
};
use se_render::TextureFilter;
use se_script::{LogLevel, ScriptHost, register_script_component, run_scripts};

/// Gravité d'une ligne de console.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    /// Information.
    Info,
    /// Avertissement.
    Warn,
    /// Erreur.
    Error,
}

/// Ligne de la console.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConsoleLine {
    /// Gravité.
    pub severity: Severity,
    /// Texte.
    pub text: String,
}

/// Copie de la scène prise au lancement de la lecture, restaurée à l'arrêt.
#[derive(Debug, Clone)]
struct PlaySnapshot {
    entities: Vec<(EntityId, Option<u64>, SerializedComponents)>,
}

/// Mode d'exécution affiché dans la barre d'outils.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayMode {
    /// Édition : la simulation n'a pas été lancée.
    Edit,
    /// Simulation en cours.
    Playing,
    /// Simulation lancée puis mise en pause.
    Paused,
}

/// Tout l'état de l'éditeur.
pub struct EditorState {
    /// Moteur (monde, registre, ticks).
    pub engine: Engine,
    /// Historique partagé par l'éditeur et l'IA.
    pub history: CommandHistory,
    /// Lecture / pause (partagé avec les outils MCP `run`, `pause`, `step`).
    pub run: RunState,
    snapshot: Option<PlaySnapshot>,
    /// Entité sélectionnée.
    pub selected: Option<EntityId>,
    /// Cadrage demandé par l'IA (`focus_view`) : `Some(None)` = toute la scène.
    pub focus_request: Option<Option<EntityId>>,
    /// Console (moteur + scripts).
    pub console: VecDeque<ConsoleLine>,
    script_log_seq: u64,
    /// Dossier des assets du projet.
    pub assets_root: PathBuf,
    /// Scène ouverte.
    pub scene_path: Option<PathBuf>,
    /// Configuration MCP (Paramètres > IA).
    pub mcp_config: McpConfig,
    /// Fichier de la configuration MCP.
    pub mcp_config_path: PathBuf,
    /// Serveur MCP en marche.
    pub mcp: Option<McpServer>,
    /// Dernière erreur de démarrage du serveur MCP.
    pub mcp_error: Option<String>,
    /// Journal IA.
    pub mcp_log: McpLog,
    capturer: Capturer,
    /// Dernier build (bouton « Build » ou outil `build_game`) déjà annoncé dans la console.
    build_seen: u64,
    /// Dernier déploiement (bouton « Déployer » ou outil `deploy_server`) déjà annoncé.
    deploy_seen: u64,
    /// Actions (`input.toml`), audio et traductions des scripts (phase 7).
    pub game_io: client::game_io::GameIo,
    /// Profileur CPU/GPU (phase 63), aussi ressource du monde pour les outils MCP.
    pub profiler: se_debug::ProfilerHandle,
    /// Phase 58 : session d'édition à plusieurs (voir [`crate::collab`]).
    pub collab: Option<se_collab::CollabSession>,
    /// Jeton de la session hébergée (à donner aux invités).
    pub collab_token: Option<String>,
}

const CONSOLE_LIMIT: usize = 2_000;

impl EditorState {
    /// Éditeur pour le projet dont les assets sont dans `assets_root`. Les scripts sont
    /// cherchés dans `<assets_root>/scripts` (créé au besoin).
    ///
    /// # Errors
    /// Moteur ou machine Luau impossible à créer.
    pub fn new(
        assets_root: impl Into<PathBuf>,
        mcp_config_path: impl Into<PathBuf>,
    ) -> anyhow::Result<Self> {
        let assets_root = assets_root.into();
        let mut engine = Engine::new(se_core::DEFAULT_TICK_RATE)?;
        register_script_component(&mut engine.registry)?;
        se_physics::register_physics_components(&mut engine.registry)?;
        se_physics::register_physics3d_components(&mut engine.registry)?;
        se_anim::register_anim_components(&mut engine.registry)?;
        se_pixel::register_pixel_components(&mut engine.registry)?;
        se_audio::register_audio_components(&mut engine.registry)?;
        se_mcp::install_populate(&mut engine)?;
        se_terrain::register_terrain_components(&mut engine.registry)?;
        engine
            .world
            .insert_resource(se_pixel::AnimLibrary::new(assets_root.clone()));
        let profiler = se_debug::ProfilerHandle::default();
        engine.world.insert_resource(profiler.clone());
        engine.add_fixed_systems(se_pixel::animate_sprites);
        // Gameplay prêt à l'emploi (phases 48+) : définitions de <assets>/resources.
        let _ = se_gameplay::install(
            &mut engine,
            se_gameplay::GameplayConfig::new(assets_root.join("resources")),
        )?;
        let scripts = assets_root.join("scripts");
        std::fs::create_dir_all(&scripts)?;
        let mut host = ScriptHost::new(scripts, engine.registry.clone())?;
        let watch_error = host.watch().err();
        engine.world.insert_non_send(host);
        engine.add_fixed_systems(run_scripts);
        // Après les scripts, comme dans le client (phase 15).
        se_physics::add_physics_systems(&mut engine, se_physics::PhysicsConfig::default());
        se_physics::add_physics3d_systems(&mut engine, se_physics::Physics3dConfig::default());
        // Phase 31 : animation avancée (graphes, IK, ragdoll, interactions).
        se_anim::install_anim(&mut engine, assets_root.clone(), true)?;
        engine
            .world
            .insert_resource(se_anim::GroundProvider(se_physics::ground_height_3d));
        let mcp_config_path = mcp_config_path.into();
        let mcp_config = McpConfig::load_or_create(&mcp_config_path)?;
        let game_io = client::game_io::GameIo::load(&mut engine.world, &assets_root);
        // Phase 42 : les outils de l'éditeur sont visibles par `find_tools`.
        engine
            .world
            .insert_resource(se_mcp::AppTools(crate::mcp_tools::editor_tool_defs()));
        let mut state = Self {
            game_io,
            profiler,
            engine,
            history: CommandHistory::default(),
            run: RunState { paused: true },
            snapshot: None,
            selected: None,
            focus_request: None,
            console: VecDeque::new(),
            script_log_seq: 0,
            capturer: Capturer::new(assets_root.clone(), TextureFilter::Nearest),
            build_seen: 0,
            deploy_seen: 0,
            assets_root,
            scene_path: None,
            mcp_config,
            mcp_config_path,
            mcp: None,
            mcp_error: None,
            mcp_log: McpLog::default(),
            collab: None,
            collab_token: None,
        };
        state.flush_game_messages();
        if let Some(e) = watch_error {
            state.say(
                Severity::Warn,
                format!("rechargement à chaud indisponible : {e}"),
            );
        }
        Ok(state)
    }

    /// Ajoute une ligne à la console.
    pub fn say(&mut self, severity: Severity, text: impl Into<String>) {
        let text = text.into();
        // Les derniers messages accompagnent un éventuel rapport de crash.
        se_debug::crash::note(format!("{severity:?} : {text}"));
        if self.console.len() == CONSOLE_LIMIT {
            self.console.pop_front();
        }
        self.console.push_back(ConsoleLine { severity, text });
    }

    /// Mode actuel.
    #[must_use]
    pub fn mode(&self) -> PlayMode {
        match (self.snapshot.is_some(), self.run.paused) {
            (false, _) => PlayMode::Edit,
            (true, false) => PlayMode::Playing,
            (true, true) => PlayMode::Paused,
        }
    }

    // ----- Commandes -----

    /// Exécute une commande au nom de l'éditeur (annulable). Les erreurs vont en console.
    pub fn execute(&mut self, command: Command) -> Option<CommandOutput> {
        let result = self.history.execute(
            &mut self.engine.world,
            &self.engine.registry,
            CommandSource::Editor,
            command,
        );
        self.report(result)
    }

    fn report(&mut self, result: Result<CommandOutput, CommandError>) -> Option<CommandOutput> {
        match result {
            Ok(out) => Some(out),
            Err(e) => {
                self.say(Severity::Error, e.to_string());
                None
            }
        }
    }

    /// Annule la dernière commande (de l'éditeur ou de l'IA).
    pub fn undo(&mut self) {
        let r = self.history.undo(
            &mut self.engine.world,
            &self.engine.registry,
            CommandSource::Editor,
        );
        if let Some(out) = self.report(r) {
            self.say(Severity::Info, format!("annulé : {}", out.summary));
        }
    }

    /// Rétablit la dernière commande annulée.
    pub fn redo(&mut self) {
        let r = self.history.redo(
            &mut self.engine.world,
            &self.engine.registry,
            CommandSource::Editor,
        );
        if let Some(out) = self.report(r) {
            self.say(Severity::Info, format!("rétabli : {}", out.summary));
        }
    }

    /// Entité ECS de `id`, si elle existe.
    pub fn entity(&mut self, id: EntityId) -> Option<Entity> {
        entity_by_id(&mut self.engine.world, id).ok()
    }

    /// Crée une entité vide nommée, la sélectionne.
    pub fn create_entity(&mut self, name: &str, at: [f32; 2]) {
        let components = [
            ("Name".to_owned(), serde_json::json!(name)),
            (
                "Transform".to_owned(),
                serde_json::json!({ "translation": at }),
            ),
            (
                "Sprite".to_owned(),
                serde_json::json!({ "image": client::view::BUILTIN_WHITE }),
            ),
        ]
        .into_iter()
        .collect();
        if let Some(out) = self.execute(Command::CreateEntity {
            id: None,
            components,
            scene_order: None,
        }) {
            self.selected = out.entity;
        }
    }

    /// Duplique l'entité sélectionnée (décalée de 1 m à droite) et sélectionne la copie.
    pub fn duplicate_selected(&mut self) {
        let Some(id) = self.selected else {
            self.say(Severity::Warn, "Dupliquer : aucune entité sélectionnée");
            return;
        };
        let Some(entity) = self.entity(id) else {
            return;
        };
        let mut components = match self
            .engine
            .registry
            .serialize_entity(&self.engine.world, entity)
        {
            Ok(c) => c,
            Err(e) => {
                self.say(Severity::Error, format!("Dupliquer : {e}"));
                return;
            }
        };
        if let Some(serde_json::Value::String(name)) = components.get_mut("Name") {
            name.push_str(" (copie)");
        }
        if let Some(t) = components
            .get_mut("Transform")
            .and_then(|t| t.get_mut("translation"))
            .and_then(|t| t.get_mut(0))
            && let Some(x) = t.as_f64()
        {
            *t = serde_json::json!(x + 1.0);
        }
        if let Some(out) = self.execute(Command::CreateEntity {
            id: None,
            components,
            scene_order: None,
        }) {
            self.selected = out.entity;
        }
    }

    /// Supprime l'entité sélectionnée.
    pub fn delete_selected(&mut self) {
        if let Some(id) = self.selected.take() {
            self.execute(Command::DeleteEntity { id });
        }
    }

    // ----- Scènes -----

    /// Écrit la trace Chrome du profileur dans `<projet>/profiles/editeur.json` (annulable).
    pub fn export_profile(&mut self) {
        let trace = self.profiler.lock().chrome_trace();
        let root = self
            .assets_root
            .parent()
            .unwrap_or(Path::new("."))
            .to_path_buf();
        let path = root.join("profiles/editeur.json");
        let Ok(text) = serde_json::to_string(&trace) else {
            return;
        };
        if self
            .execute(Command::WriteFile {
                path: path.display().to_string(),
                contents: Some(text.into_bytes()),
            })
            .is_some()
        {
            self.say(
                Severity::Info,
                format!(
                    "trace du profileur écrite dans « {} » (ouvrir dans https://ui.perfetto.dev)",
                    path.display()
                ),
            );
        }
    }

    /// Ouvre une scène (remplace le monde, vide l'historique).
    pub fn open_scene(&mut self, path: &Path) {
        self.stop();
        match self.engine.load_scene(path) {
            Ok(count) => {
                assign_ids(&mut self.engine.world, &self.engine.registry);
                self.history.clear();
                self.selected = None;
                self.scene_path = Some(path.to_path_buf());
                se_debug::crash::set_scene(Some(&path.display().to_string()));
                self.say(
                    Severity::Info,
                    format!("scène « {} » ouverte : {count} entités", path.display()),
                );
            }
            Err(e) => self.say(Severity::Error, e.to_string()),
        }
    }

    /// Sauvegarde la scène ouverte (ou dans `scenes/sans_titre.sescene`).
    pub fn save_scene(&mut self) {
        if self.mode() != PlayMode::Edit {
            self.say(
                Severity::Warn,
                "arrêtez la simulation avant de sauvegarder (la scène serait enregistrée en cours de partie)",
            );
            return;
        }
        let path = self
            .scene_path
            .clone()
            .unwrap_or_else(|| self.assets_root.join("scenes/sans_titre.sescene"));
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        match self.engine.save_scene(&path) {
            Ok(()) => {
                self.say(
                    Severity::Info,
                    format!("scène sauvegardée : {}", path.display()),
                );
                self.scene_path = Some(path);
            }
            Err(e) => self.say(Severity::Error, e.to_string()),
        }
    }

    // ----- Lecture -----

    fn take_snapshot(&mut self) {
        assign_ids(&mut self.engine.world, &self.engine.registry);
        let world = &mut self.engine.world;
        let mut entities = Vec::new();
        for id in existing_ids(world) {
            let Ok(entity) = entity_by_id(world, id) else {
                continue;
            };
            let order = world.get::<SceneOrder>(entity).map(|o| o.0);
            if let Ok(components) = self.engine.registry.serialize_entity(world, entity) {
                entities.push((id, order, components));
            }
        }
        self.snapshot = Some(PlaySnapshot { entities });
    }

    /// Mémorise la scène (une seule fois par lecture) pour que Stop la restaure.
    pub(crate) fn remember_scene(&mut self) {
        if self.snapshot.is_none() {
            self.take_snapshot();
        }
    }

    /// Lance (ou reprend) la simulation. Au premier lancement, la scène est mémorisée.
    pub fn play(&mut self) {
        self.remember_scene();
        self.run.paused = false;
    }

    /// Met en pause.
    pub fn pause(&mut self) {
        self.run.paused = true;
    }

    /// Exécute `n` ticks (met en pause d'abord).
    pub fn step(&mut self, n: u64) {
        if self.snapshot.is_none() {
            self.take_snapshot();
        }
        self.run.paused = true;
        self.game_io.before_ticks(&mut self.engine.world);
        self.engine.run_ticks(n);
        self.game_io.after_ticks(&mut self.engine.world);
        self.flush_game_messages();
    }

    fn flush_game_messages(&mut self) {
        let messages: Vec<String> = std::mem::take(&mut self.game_io.messages);
        for m in messages {
            self.say(Severity::Info, m);
        }
    }

    /// Arrête la simulation et restaure la scène d'avant la lecture.
    pub fn stop(&mut self) {
        self.run.paused = true;
        let Some(snapshot) = self.snapshot.take() else {
            return;
        };
        let world = &mut self.engine.world;
        for id in existing_ids(world) {
            if let Ok(e) = entity_by_id(world, id) {
                world.despawn(e);
            }
        }
        for (id, order, components) in snapshot.entities {
            let _ = Command::CreateEntity {
                id: Some(id),
                components,
                scene_order: order,
            }
            .apply(world, &self.engine.registry);
        }
        if let Some(mut keys) = world.get_resource_mut::<se_core::PressedKeys>() {
            keys.0.clear();
        }
        self.game_io.stop(&mut self.engine.world);
        self.say(Severity::Info, "simulation arrêtée, scène restaurée");
    }

    /// Avance le temps réel : ticks dus si la simulation tourne, appels MCP, logs.
    pub fn update(&mut self, elapsed: Duration) {
        // Collaboration : envoie les modifications locales de l'image précédente, applique
        // celles des autres, puis rouvre la plage d'IDs de cet éditeur (UI + MCP).
        self.collab_frame();
        let profiler = self.profiler.clone();
        {
            let _s = profiler.scope("mcp");
            self.pump_mcp();
        }
        let _s = profiler.scope("logique");
        if !self.run.paused {
            if self.snapshot.is_none() {
                // Lancé par l'IA (outil `run`) : on mémorise aussi la scène.
                self.take_snapshot();
            }
            self.game_io.before_ticks(&mut self.engine.world);
            self.engine.advance(elapsed);
            self.game_io.after_ticks(&mut self.engine.world);
        }
        self.flush_game_messages();
        self.collect_script_logs();
        self.collect_build_result();
        self.collect_deploy_result();
    }

    /// Bouton « Déployer » (phase 40) : même chemin que l'outil MCP `deploy_server`.
    /// `target` : fichier `.sedeploy` du dossier projet (`None` = seul fichier, ou Docker
    /// local par défaut) ; `dry_run` : liste les commandes sans les lancer.
    pub fn deploy(&mut self, target: Option<&str>, dry_run: bool) {
        match se_mcp::start_deploy(&mut self.engine.world, &self.assets_root, target, dry_run) {
            Ok(summary) => self.say(Severity::Info, summary),
            Err(e) => self.say(Severity::Error, e),
        }
    }

    /// État du déploiement en cours ou du dernier (`None` si aucun).
    #[must_use]
    pub fn deploy_status(&self) -> Option<se_deploy::DeployStatus> {
        se_mcp::deploy_status(&self.engine.world)
            .filter(|s| s.phase != se_deploy::DeployPhase::Idle)
    }

    fn collect_deploy_result(&mut self) {
        if let Some(status) = se_mcp::deploy_status(&self.engine.world)
            && status.seq != 0
            && status.seq != self.deploy_seen
            && status.phase != se_deploy::DeployPhase::Running
        {
            self.deploy_seen = status.seq;
            let severity = if status.phase == se_deploy::DeployPhase::Failed {
                Severity::Error
            } else {
                Severity::Info
            };
            self.say(severity, status.summary());
        }
    }

    /// Bouton « Build » : build de distribution en arrière-plan (même chemin que l'outil MCP
    /// `build_game`) ; la fin est annoncée dans la console.
    pub fn build(&mut self) {
        match se_mcp::start_build(&mut self.engine.world, &self.assets_root, false) {
            Ok(summary) => self.say(Severity::Info, summary),
            Err(e) => self.say(Severity::Error, e),
        }
    }

    /// Bouton « Build web » (phase 38) : version navigateur dans `dist/web`.
    pub fn build_web(&mut self) {
        match se_mcp::start_web_build(&mut self.engine.world, &self.assets_root) {
            Ok(summary) => self.say(Severity::Info, summary),
            Err(e) => self.say(Severity::Error, e),
        }
    }

    /// `true` pendant un build.
    #[must_use]
    pub fn build_running(&self) -> bool {
        se_mcp::build_running(&self.engine.world)
    }

    fn collect_build_result(&mut self) {
        if let Some((seq, result)) = se_mcp::last_build(&self.engine.world)
            && seq != self.build_seen
        {
            self.build_seen = seq;
            match result {
                Ok(summary) => self.say(Severity::Info, summary),
                Err(e) => self.say(Severity::Error, format!("build échoué : {e}")),
            }
        }
    }

    fn collect_script_logs(&mut self) {
        let lines: Vec<(Severity, String)> = match self.engine.world.get_non_send::<ScriptHost>() {
            Some(host) => host
                .logs
                .since(self.script_log_seq)
                .map(|l| {
                    let sev = match l.level {
                        LogLevel::Info => Severity::Info,
                        LogLevel::Warn => Severity::Warn,
                        LogLevel::Error => Severity::Error,
                    };
                    self.script_log_seq = l.seq;
                    (sev, l.to_string())
                })
                .collect(),
            None => Vec::new(),
        };
        for (sev, text) in lines {
            self.say(sev, text);
        }
    }

    // ----- MCP -----

    /// Démarre le serveur MCP avec la configuration actuelle.
    pub fn start_mcp(&mut self) {
        self.stop_mcp();
        match McpServer::start_http_with_tools(
            self.mcp_config.clone(),
            crate::mcp_tools::editor_tool_defs(),
        ) {
            Ok(server) => {
                if let Some(url) = server.url() {
                    self.say(Severity::Info, format!("serveur MCP actif : {url}"));
                }
                self.mcp = Some(server);
                self.mcp_error = None;
            }
            Err(e) => {
                self.say(Severity::Error, format!("MCP : {e}"));
                self.mcp_error = Some(e);
            }
        }
    }

    /// Arrête le serveur MCP.
    pub fn stop_mcp(&mut self) {
        if let Some(mut server) = self.mcp.take() {
            server.stop();
            self.say(Severity::Info, "serveur MCP arrêté");
        }
    }

    /// Enregistre la configuration MCP (et redémarre le serveur s'il tournait).
    pub fn save_mcp_config(&mut self) {
        if let Err(e) = self.mcp_config.save(&self.mcp_config_path) {
            self.say(Severity::Error, e.to_string());
            return;
        }
        self.say(
            Severity::Info,
            format!(
                "configuration MCP enregistrée : {}",
                self.mcp_config_path.display()
            ),
        );
        if self.mcp.is_some() || self.mcp_config.enabled {
            if self.mcp_config.enabled {
                self.start_mcp();
            } else {
                self.stop_mcp();
            }
        }
    }

    /// URL du serveur MCP en marche.
    #[must_use]
    pub fn mcp_url(&self) -> Option<String> {
        self.mcp.as_ref().and_then(McpServer::url)
    }

    fn pump_mcp(&mut self) {
        let Some(server) = &self.mcp else { return };
        let requests: Vec<_> = server.requests.try_iter().collect();
        for request in requests {
            let Some(request) = self.handle_editor_tool(request) else {
                continue;
            };
            let capturer = &mut self.capturer;
            let mut capture =
                |engine: &mut Engine, req: &ScreenshotRequest| capturer.capture(engine, req);
            let mut ctx = ToolContext {
                engine: &mut self.engine,
                history: &mut self.history,
                run: &mut self.run,
                log: &mut self.mcp_log,
                assets_root: &self.assets_root,
                screenshot: Some(&mut capture),
                asset_server: None,
            };
            handle_request(&mut ctx, request);
        }
    }

    /// Exécute un outil MCP depuis l'éditeur lui-même (client « editeur ») : mêmes règles,
    /// même journal IA et même historique que pour une IA. Utilisé par les panneaux
    /// (cinématiques…) pour ne pas dupliquer la logique des outils.
    ///
    /// # Errors
    /// Message d'erreur de l'outil.
    pub fn run_tool(
        &mut self,
        tool: &str,
        args: serde_json::Value,
    ) -> Result<Vec<se_mcp::ToolContent>, String> {
        let (request, mut reply) = se_mcp::McpRequest::new("editeur", tool, args);
        // Outils propres à l'éditeur (sélection, collaboration…) d'abord.
        let Some(request) = self.handle_editor_tool(request) else {
            return reply
                .try_recv()
                .unwrap_or_else(|_| Err(format!("outil « {tool} » sans réponse")));
        };
        let capturer = &mut self.capturer;
        let mut capture =
            |engine: &mut Engine, req: &ScreenshotRequest| capturer.capture(engine, req);
        let mut ctx = ToolContext {
            engine: &mut self.engine,
            history: &mut self.history,
            run: &mut self.run,
            log: &mut self.mcp_log,
            assets_root: &self.assets_root,
            screenshot: Some(&mut capture),
            asset_server: None,
        };
        handle_request(&mut ctx, request);
        reply
            .try_recv()
            .unwrap_or_else(|_| Err(format!("outil « {tool} » sans réponse")))
    }

    /// Comme [`Self::run_tool`], sans entrée dans le journal IA : pour les lectures
    /// répétées d'un panneau (aperçu d'une cinématique pendant la lecture).
    ///
    /// # Errors
    /// Message d'erreur de l'outil.
    pub fn run_tool_quiet(
        &mut self,
        tool: &str,
        args: serde_json::Value,
    ) -> Result<Vec<se_mcp::ToolContent>, String> {
        let saved = std::mem::take(&mut self.mcp_log);
        let result = self.run_tool(tool, args);
        self.mcp_log = saved;
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> (EditorState, PathBuf) {
        // Un dossier par appel : les tests tournent en parallèle dans le même processus.
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("se_editor_state_{}_{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let s = EditorState::new(dir.join("assets"), dir.join("mcp.toml")).unwrap();
        (s, dir)
    }

    #[test]
    fn play_then_stop_restores_scene_and_ids() {
        let (mut s, dir) = state();
        s.create_entity("balle", [1.0, 2.0]);
        let id = s.selected.unwrap();
        s.play();
        assert_eq!(s.mode(), PlayMode::Playing);
        s.execute(Command::SetComponent {
            id,
            name: "Transform".into(),
            value: serde_json::json!({"translation": [9, 9]}),
        });
        s.create_entity("autre", [0.0, 0.0]);
        s.stop();
        assert_eq!(s.mode(), PlayMode::Edit);
        assert_eq!(existing_ids(&mut s.engine.world), vec![id]);
        let e = s.entity(id).unwrap();
        let t = s.engine.world.get::<se_ecs::Transform>(e).unwrap();
        assert_eq!(t.translation, glam::Vec2::new(1.0, 2.0));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn undo_redo_and_console() {
        let (mut s, dir) = state();
        s.create_entity("a", [0.0, 0.0]);
        s.undo();
        assert!(existing_ids(&mut s.engine.world).is_empty());
        s.redo();
        assert_eq!(existing_ids(&mut s.engine.world).len(), 1);
        s.undo();
        s.undo(); // rien à annuler → console
        assert_eq!(s.console.back().unwrap().severity, Severity::Error);
        let _ = std::fs::remove_dir_all(dir);
    }
}
