//! État de l'éditeur, sans GPU ni fenêtre (testable) : moteur, historique, lecture,
//! sélection, console, serveur MCP.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use bevy_ecs::entity::Entity;
use client::capture::Capturer;
use se_command::{
    Command, CommandError, CommandHistory, CommandOutput, CommandSource, EntityId, IdAllocator,
    assign_ids, entity_by_id, existing_ids,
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
    /// La scène était enregistrée au lancement : Stop la remet dans cet état.
    was_saved: bool,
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
    /// Écrans du jeu pendant la lecture (phase 171 : jeux de voiture).
    pub game: crate::game_view::GameView,
    /// Profileur CPU/GPU (phase 63), aussi ressource du monde pour les outils MCP.
    pub profiler: se_debug::ProfilerHandle,
    /// Phase 58 : session d'édition à plusieurs (voir [`crate::collab`]).
    pub collab: Option<se_collab::CollabSession>,
    /// Jeton de la session hébergée (à donner aux invités).
    pub collab_token: Option<String>,
    /// Révision de l'historique au dernier enregistrement (ou à l'ouverture) de la scène :
    /// différente de [`CommandHistory::revision`] = modifications non enregistrées.
    saved_revision: u64,
    /// Révision écrite par la dernière sauvegarde automatique.
    autosaved_revision: u64,
    /// Heure de la dernière sauvegarde automatique (ou du dernier enregistrement).
    last_autosave: Instant,
    /// Intervalle de la sauvegarde automatique.
    pub autosave_interval: Duration,
    /// Sauvegarde automatique plus récente que la scène ouverte, proposée à la restauration.
    pub autosave_offer: Option<PathBuf>,
    /// Projet ouvert (phase 108) ; `None` : aucun (écran d'accueil) ou simple dossier d'assets.
    pub project: Option<crate::project::OpenProject>,
    /// Augmente à chaque changement de projet : la fenêtre recrée alors son viewport.
    pub project_generation: u64,
    /// Liste des projets récents.
    pub recent_file: PathBuf,
    /// Tutoriel interactif en cours (phase 109).
    pub tutorial: Option<crate::tutorial::Tutorial>,
    /// Partie à plusieurs lancée par l'éditeur (phase 108).
    pub(crate) local_match: Option<crate::multiplayer::LocalMatch>,
}

/// Objet courant créé par la hiérarchie.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObjectKind {
    /// Carré blanc 2D.
    Square,
    /// Cube 3D.
    Cube,
    /// Texte affiché à l'écran.
    Text,
    /// Lumière ponctuelle 3D.
    Light,
}

/// Intervalle par défaut de la sauvegarde automatique de la scène.
pub const AUTOSAVE_INTERVAL: Duration = Duration::from_secs(120);

/// Suffixe ajouté au nom de la scène pour sa sauvegarde automatique
/// (`ville.sescene` → `ville.sescene.autosave`, ignoré par le navigateur d'assets).
pub const AUTOSAVE_SUFFIX: &str = ".autosave";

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
        se_core::register_asset_root(&assets_root);
        let mut engine = Engine::new(se_core::DEFAULT_TICK_RATE)?;
        register_script_component(&mut engine.registry)?;
        se_physics::register_physics_components(&mut engine.registry)?;
        se_physics::register_physics3d_components(&mut engine.registry)?;
        se_anim::register_anim_components(&mut engine.registry)?;
        se_pixel::register_pixel_components(&mut engine.registry)?;
        se_audio::register_audio_components(&mut engine.registry)?;
        // Phase 84 : objets à prendre à la main en VR.
        se_xr::register_xr_components(&mut engine.registry)?;
        // Jeux de voiture (phase 171) : véhicules, règles de course, compteur.
        se_race::install(&mut engine)?;
        // Phase 141 : objets à ramasser, armes et corps touchables.
        se_action::register_action_components(&mut engine.registry)?;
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
        // Phase 136 : physique, caméra, interface, navigation et réseau dans les scripts.
        se_script_api::install(&mut engine)?;
        let scripts = assets_root.join("scripts");
        std::fs::create_dir_all(&scripts)?;
        let mut host = ScriptHost::new(scripts, engine.registry.clone())?;
        let watch_error = host.watch().err();
        let matter_error = se_script::install_matter(&mut engine.world, &assets_root).err();
        engine.world.insert_non_send(host);
        se_script::add_session_hooks(&mut engine.world);
        engine.add_fixed_systems(run_scripts);
        // Terrain solide (phase 114), avant la physique du même tick.
        se_terrain::install_terrain_solids(&mut engine, assets_root.clone())?;
        // Après les scripts, comme dans le client (phase 15).
        se_physics::add_physics_systems(&mut engine, se_physics::PhysicsConfig::default());
        se_liquid::install_liquids(&mut engine);
        se_physics::add_physics3d_systems(&mut engine, se_physics::Physics3dConfig::default());
        // Phase 31 : animation avancée (graphes, IK, ragdoll, interactions).
        se_anim::install_anim(&mut engine, assets_root.clone(), true)?;
        engine
            .world
            .insert_resource(se_anim::GroundProvider(se_physics::ground_height_3d));
        // Phase 125 : déplacement porté par les clips arrêté par les murs, coups qui blessent.
        engine
            .world
            .insert_resource(se_anim::RootMotionRule(se_physics::stop_at_walls));
        se_combat::install_melee(&mut engine)?;
        let mcp_config_path = mcp_config_path.into();
        let mcp_config = McpConfig::load_or_create(&mcp_config_path)?;
        let game_io = client::game_io::GameIo::load(&mut engine.world, &assets_root);
        // Phase 42 : les outils de l'éditeur sont visibles par `find_tools`.
        engine
            .world
            .insert_resource(se_mcp::AppTools(crate::mcp_tools::editor_tool_defs()));
        let mut state = Self {
            game_io,
            game: crate::game_view::GameView::default(),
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
            saved_revision: 0,
            autosaved_revision: 0,
            last_autosave: Instant::now(),
            autosave_interval: AUTOSAVE_INTERVAL,
            autosave_offer: None,
            project: None,
            project_generation: 0,
            recent_file: se_starter::RecentProjects::default_file(),
            tutorial: None,
            local_match: None,
        };
        state.flush_game_messages();
        if let Some(e) = matter_error {
            state.say(Severity::Warn, format!("matériaux du projet : {e}"));
        }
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

    /// Reprend les numéros de build et de déploiement déjà annoncés de `other`.
    pub(crate) fn keep_job_counters(&mut self, other: &Self) {
        self.build_seen = other.build_seen;
        self.deploy_seen = other.deploy_seen;
    }

    /// Crée un objet courant en `at` et le sélectionne (annulable).
    pub fn create_object(&mut self, kind: ObjectKind, at: glam::Vec3) {
        use serde_json::json;
        let round = |v: f32| (f64::from(v) * 100.0).round() / 100.0;
        let place = json!({ "translation": [round(at.x), round(at.y), round(at.z)] });
        let components = match kind {
            ObjectKind::Square => return self.create_entity("carré", [at.x, at.y]),
            ObjectKind::Cube => json!({
                "Name": "cube",
                "Transform3d": place,
                "Model3d": { "model": "@cube" },
            }),
            ObjectKind::Text => json!({
                "Name": "texte",
                "UiLabel": { "text": "Bonjour", "position": [40, 40], "size": 32 },
            }),
            ObjectKind::Light => json!({
                "Name": "lumière",
                "Transform3d": place,
                "PointLight": {},
            }),
        };
        let serde_json::Value::Object(map) = components else {
            return;
        };
        if let Some(out) = self.execute(Command::CreateEntity {
            id: None,
            components: map.into_iter().collect(),
            scene_order: None,
        }) {
            self.selected = out.entity;
        }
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
        // Phase 110 : l'entité et tout ce qui y est attaché, parents d'abord.
        let mut family = vec![entity];
        family.extend(se_ecs::descendants_of(&self.engine.world, entity));
        assign_ids(&mut self.engine.world, &self.engine.registry);
        let mut alloc = self
            .engine
            .world
            .get_resource::<IdAllocator>()
            .copied()
            .unwrap_or_default();
        let mut copies = std::collections::BTreeMap::new();
        let mut commands = Vec::with_capacity(family.len());
        for (i, source) in family.into_iter().enumerate() {
            let mut components = match self
                .engine
                .registry
                .serialize_entity(&self.engine.world, source)
            {
                Ok(c) => c,
                Err(e) => {
                    self.say(Severity::Error, format!("Dupliquer : {e}"));
                    return;
                }
            };
            let copy = alloc.allocate();
            if let Some(source) = self.engine.world.get::<EntityId>(source) {
                copies.insert(source.0, copy);
            }
            if i == 0 {
                if let Some(serde_json::Value::String(name)) = components.get_mut("Name") {
                    name.push_str(" (copie)");
                }
                // Décalée d'un mètre : la position monde, ou locale si elle est attachée.
                let translation = if components.contains_key(se_ecs::PARENT) {
                    components
                        .get_mut(se_ecs::PARENT)
                        .and_then(|p| p.get_mut("local"))
                } else if components.contains_key("Transform3d") {
                    components.get_mut("Transform3d")
                } else {
                    components.get_mut("Transform")
                };
                if let Some(t) = translation
                    .and_then(|t| t.get_mut("translation"))
                    .and_then(|t| t.get_mut(0))
                    && let Some(x) = t.as_f64()
                {
                    *t = serde_json::json!(x + 1.0);
                }
            } else if let Some(parent) = se_ecs::parent_id(&components) {
                se_ecs::set_parent_id(&mut components, copies.get(&parent).map(|id| id.0));
            }
            commands.push(Command::CreateEntity {
                id: Some(copy),
                components,
                scene_order: None,
            });
        }
        let copy = copies.get(&id.0).copied();
        if self
            .execute(Command::Batch {
                label: "dupliquer".to_owned(),
                commands,
            })
            .is_some()
        {
            self.selected = copy;
        }
    }

    /// Attache `child` à `parent` sans la déplacer, ou la détache (`None`). Annulable.
    pub fn attach_entity(&mut self, child: EntityId, parent: Option<EntityId>) {
        let attached = self
            .entity(child)
            .is_some_and(|e| self.engine.world.get::<se_ecs::Parent>(e).is_some());
        let name = se_ecs::PARENT.to_owned();
        match parent {
            Some(parent) => {
                self.execute(Command::SetComponent {
                    id: child,
                    name,
                    value: serde_json::json!({ "id": parent.0 }),
                });
            }
            None if attached => {
                self.execute(Command::RemoveComponent { id: child, name });
            }
            None => {}
        }
    }

    /// Lignes de l'arbre de la hiérarchie : `(entité, profondeur)`, chaque enfant sous son
    /// parent, le reste dans l'ordre des identifiants.
    pub fn hierarchy_rows(&mut self) -> Vec<(EntityId, usize)> {
        let ids = existing_ids(&mut self.engine.world);
        let world = &mut self.engine.world;
        let mut rows = Vec::with_capacity(ids.len());
        let mut stack = Vec::new();
        for id in ids {
            let Ok(entity) = entity_by_id(world, id) else {
                continue;
            };
            if se_ecs::parent_of(world, entity).is_some() {
                continue;
            }
            stack.push((entity, 0));
            while let Some((entity, depth)) = stack.pop() {
                if let Some(id) = world.get::<EntityId>(entity) {
                    rows.push((*id, depth));
                }
                let children = se_ecs::children_of(world, entity);
                stack.extend(children.into_iter().rev().map(|c| (c, depth + 1)));
            }
        }
        rows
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
                self.mark_saved();
                self.autosave_offer = newer_autosave(path);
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
                self.mark_saved();
                self.discard_autosave();
                // Phase 157 : le projet porte la version du moteur qui l'a enregistré.
                if let Ok(file) = self.project_file()
                    && let Err(e) = se_build::upgrade::stamp(&file)
                {
                    self.say(Severity::Warn, e.to_string());
                }
            }
            Err(e) => self.say(Severity::Error, e.to_string()),
        }
    }

    /// Fichier `.seproj` du projet ouvert (phase 157).
    ///
    /// # Errors
    /// Aucun projet, ou plusieurs dans le même dossier.
    pub fn project_file(&self) -> Result<PathBuf, String> {
        if let Some(project) = &self.project {
            return Ok(project.file.clone());
        }
        let dir = self
            .assets_root
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        se_build::upgrade::find_project(dir, None).map_err(|e| e.to_string())
    }

    /// Mise à jour proposée pour le projet ouvert (phase 157), sans rien écrire.
    ///
    /// # Errors
    /// Projet absent ou illisible.
    pub fn upgrade_plan(&self) -> Result<se_build::upgrade::UpgradePlan, String> {
        let file = self.project_file()?;
        se_build::upgrade::plan(&file).map_err(|e| e.to_string())
    }

    /// À l'ouverture : prévient si le projet vient d'une autre version du moteur (phase 157).
    pub fn announce_compat(&mut self) {
        if self.project_file().is_err() {
            return;
        }
        match self.upgrade_plan() {
            Ok(plan) if plan.newer => self.say(Severity::Error, plan.summary()),
            Ok(plan) if !plan.is_empty() || !plan.manual.is_empty() => {
                let text = format!("{} — Fichier > Mettre à jour le projet…", plan.summary());
                self.say(Severity::Info, text);
            }
            Ok(_) => {}
            Err(e) => self.say(Severity::Warn, e),
        }
    }

    /// `true` si la scène a été modifiée depuis son ouverture ou son dernier enregistrement.
    #[must_use]
    pub fn has_unsaved_changes(&self) -> bool {
        self.history.revision() != self.saved_revision
    }

    fn mark_saved(&mut self) {
        self.saved_revision = self.history.revision();
        self.autosaved_revision = self.saved_revision;
        self.last_autosave = Instant::now();
    }

    /// Fichier de sauvegarde automatique de la scène ouverte (ou de la scène sans titre).
    #[must_use]
    pub fn autosave_path(&self) -> PathBuf {
        let scene = self
            .scene_path
            .clone()
            .unwrap_or_else(|| self.assets_root.join("scenes/sans_titre.sescene"));
        autosave_path_of(&scene)
    }

    /// Sauvegarde automatique : toutes les [`Self::autosave_interval`], en mode édition,
    /// seulement s'il y a du nouveau. Écrit `<scène>.autosave` (jamais la scène elle-même).
    pub fn autosave_tick(&mut self) {
        if self.mode() != PlayMode::Edit
            || self.history.revision() == self.autosaved_revision
            || !self.has_unsaved_changes()
            || self.last_autosave.elapsed() < self.autosave_interval
        {
            return;
        }
        self.autosave_now();
    }

    /// Écrit la sauvegarde automatique tout de suite.
    pub fn autosave_now(&mut self) {
        self.last_autosave = Instant::now();
        let path = self.autosave_path();
        let text = match se_core::scene_to_string(&mut self.engine.world, &self.engine.registry) {
            Ok(text) => text,
            Err(e) => {
                self.say(
                    Severity::Warn,
                    format!("sauvegarde automatique impossible : {e}"),
                );
                return;
            }
        };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        match se_core::write_atomic(&path, text) {
            Ok(()) => self.autosaved_revision = self.history.revision(),
            Err(e) => self.say(
                Severity::Warn,
                format!(
                    "sauvegarde automatique impossible dans « {} » : {e}",
                    path.display()
                ),
            ),
        }
    }

    /// Recharge la sauvegarde automatique proposée ([`Self::autosave_offer`]) à la place de
    /// la scène ouverte. La scène reste « non enregistrée » jusqu'au prochain Ctrl+S.
    pub fn restore_autosave(&mut self) {
        let Some(path) = self.autosave_offer.take() else {
            return;
        };
        self.stop();
        match self.engine.load_scene(&path) {
            Ok(count) => {
                assign_ids(&mut self.engine.world, &self.engine.registry);
                self.history.clear();
                self.selected = None;
                // Valeur impossible : la scène restaurée doit être enregistrée.
                self.saved_revision = u64::MAX;
                self.say(
                    Severity::Info,
                    format!(
                        "sauvegarde automatique restaurée ({count} entités) : Ctrl+S pour la garder"
                    ),
                );
            }
            Err(e) => self.say(
                Severity::Error,
                format!(
                    "sauvegarde automatique illisible « {} » : {e}",
                    path.display()
                ),
            ),
        }
    }

    /// Supprime la sauvegarde automatique de la scène ouverte (après un enregistrement ou
    /// quand l'utilisateur choisit de ne pas garder ses modifications).
    pub fn discard_autosave(&mut self) {
        self.autosave_offer = None;
        let _ = std::fs::remove_file(self.autosave_path());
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
        let was_saved = !self.has_unsaved_changes();
        self.snapshot = Some(PlaySnapshot {
            entities,
            was_saved,
        });
    }

    /// Mémorise la scène (une seule fois par lecture) pour que Stop la restaure.
    pub(crate) fn remember_scene(&mut self) {
        if self.snapshot.is_none() {
            self.take_snapshot();
        }
    }

    /// Une scène est mémorisée : la lecture est lancée ou en pause.
    pub(crate) fn snapshot_taken(&self) -> bool {
        self.snapshot.is_some()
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
        let step = self
            .engine
            .world
            .get_resource::<se_core::FixedStep>()
            .map_or(0.05, |s| s.0);
        let elapsed = Duration::from_secs_f32(step * n as f32);
        self.game_io.before_ticks(&mut self.engine.world, elapsed);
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
        // Parents d'abord : un enfant ne peut être recréé qu'après son parent.
        let entities = se_ecs::parents_first(snapshot.entities, |(id, _, components)| {
            (Some(id.0), se_ecs::parent_id(components))
        });
        for (id, order, components) in entities {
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
        self.close_game_screens();
        // Ce qui s'est passé pendant la partie est effacé : la scène redevient celle du
        // lancement, enregistrée ou non.
        if snapshot.was_saved {
            self.mark_saved();
        }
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
            self.game_io.before_ticks(&mut self.engine.world, elapsed);
            self.engine.advance(elapsed);
            self.game_io.after_ticks(&mut self.engine.world);
            self.game_screens();
        }
        self.refresh_road();
        self.flush_game_messages();
        for fault in self.engine.take_new_faults() {
            self.say(Severity::Error, fault.to_string());
        }
        self.collect_script_logs();
        self.collect_build_result();
        self.collect_deploy_result();
        self.multiplayer_frame();
        self.autosave_tick();
        self.update_tutorial();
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

    /// Bouton « Build Android » (phase 147) : `<Jeu>.apk` signé dans `dist/android`.
    pub fn build_android(&mut self) {
        match se_mcp::start_android_build(&mut self.engine.world, &self.assets_root) {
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

/// `ville.sescene` → `ville.sescene.autosave`.
#[must_use]
pub fn autosave_path_of(scene: &Path) -> PathBuf {
    let mut name = scene
        .file_name()
        .map_or_else(Default::default, |n| n.to_os_string());
    name.push(AUTOSAVE_SUFFIX);
    scene.with_file_name(name)
}

/// Sauvegarde automatique de `scene` plus récente que la scène elle-même (laissée par un
/// plantage ou une fermeture brutale), s'il y en a une.
#[must_use]
pub fn newer_autosave(scene: &Path) -> Option<PathBuf> {
    let modified = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    let auto = autosave_path_of(scene);
    let auto_time = modified(&auto)?;
    let scene_time = modified(scene).unwrap_or(SystemTime::UNIX_EPOCH);
    (auto_time > scene_time).then_some(auto)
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

    #[test]
    fn unsaved_changes_autosave_and_restore() {
        let (mut s, dir) = state();
        assert!(!s.has_unsaved_changes());
        s.create_entity("balle", [1.0, 2.0]);
        assert!(s.has_unsaved_changes());
        s.save_scene();
        assert!(!s.has_unsaved_changes());
        let scene = s.scene_path.clone().unwrap();

        // Lire puis arrêter ne laisse pas la scène « modifiée ».
        s.play();
        s.create_entity("pendant la partie", [0.0, 0.0]);
        s.stop();
        assert!(!s.has_unsaved_changes());

        // Modification non enregistrée : la sauvegarde automatique l'écrit à côté.
        s.create_entity("autre", [3.0, 3.0]);
        s.autosave_interval = Duration::ZERO;
        s.autosave_tick();
        let auto = autosave_path_of(&scene);
        assert!(auto.exists());
        assert!(std::fs::read_to_string(&auto).unwrap().contains("autre"));
        assert!(!std::fs::read_to_string(&scene).unwrap().contains("autre"));

        // « Plantage » : on rouvre la scène, la sauvegarde automatique est proposée.
        std::thread::sleep(Duration::from_millis(20));
        let newer = std::fs::read_to_string(&auto).unwrap();
        se_core::write_atomic(&auto, newer).unwrap();
        s.open_scene(&scene);
        assert_eq!(s.autosave_offer.as_deref(), Some(auto.as_path()));
        s.restore_autosave();
        assert!(s.has_unsaved_changes());
        assert_eq!(existing_ids(&mut s.engine.world).len(), 2);

        // Ctrl+S garde la version restaurée et supprime la sauvegarde automatique.
        s.save_scene();
        assert!(!s.has_unsaved_changes());
        assert!(!auto.exists());
        let _ = std::fs::remove_dir_all(dir);
    }
}
