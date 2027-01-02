//! État de l'éditeur, sans GPU ni fenêtre (testable) : moteur, historique, lecture,
//! sélection, console, serveur MCP.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use crate::outline::{Outline, Row};
use client::auto_tune::AutoTuner;
use client::capture::Capturer;
use client::view_quality::at_game_quality;
use se_command::{
    Command, CommandError, CommandHistory, CommandOutput, CommandSource, EntityId, HistoryStacks,
    assign_ids, entity_by_id, existing_ids,
};
use se_core::{Engine, SceneOrder};
use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_ecs::{ComponentRegistry, IdAllocator, SerializedComponents};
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

/// Relève les entités de la scène, avec un message par entité illisible.
pub(crate) fn saved_entities(
    world: &mut World,
    registry: &ComponentRegistry,
) -> (Vec<SavedEntity>, Vec<String>) {
    let mut entities = Vec::new();
    let mut lost = Vec::new();
    for id in existing_ids(world) {
        let Ok(entity) = entity_by_id(world, id) else {
            continue;
        };
        let order = world.get::<SceneOrder>(entity).map(|o| o.0);
        match registry.serialize_entity(world, entity) {
            Ok(components) => entities.push((id, order, components)),
            Err(e) => lost.push(format!("entité {id} : {e}")),
        }
    }
    (entities, lost)
}

/// Recrée des entités avec leur numéro, et rend un message par entité refusée.
pub(crate) fn restore_entities(
    world: &mut World,
    registry: &ComponentRegistry,
    entities: Vec<SavedEntity>,
) -> Vec<String> {
    // Parents d'abord : un enfant ne peut être recréé qu'après son parent.
    let entities = se_ecs::parents_first(entities, |(id, _, components)| {
        (Some(id.0), se_ecs::parent_id(components))
    });
    let mut errors = Vec::new();
    for (id, order, components) in entities {
        let create = |components| Command::CreateEntity {
            id: Some(id),
            components,
            scene_order: order,
        };
        let mut free = components.clone();
        if let Err(e) = create(components).apply(world, registry) {
            // Parent disparu : l'objet est gardé, sans son lien.
            let kept = free.remove(se_ecs::PARENT).is_some()
                && create(free).apply(world, registry).is_ok();
            errors.push(if kept {
                format!("entité {id} détachée : {e}")
            } else {
                format!("entité {id} non restaurée : {e}")
            });
        }
    }
    errors
}

/// Graine différente à chaque partie.
fn clock_seed() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(1, |d| u64::try_from(d.as_nanos()).unwrap_or(1))
}

/// Une entité de la scène : numéro, rang et composants.
pub(crate) type SavedEntity = (EntityId, Option<u64>, SerializedComponents);

/// Copie de la scène prise au lancement de la lecture, restaurée à l'arrêt.
#[derive(Debug)]
pub(crate) struct PlaySnapshot {
    pub(crate) entities: Vec<SavedEntity>,
    /// Horloge du jeu au lancement.
    tick: u64,
    /// Prochain numéro d'entité au lancement.
    ids: Option<IdAllocator>,
    /// La scène était enregistrée au lancement : Stop la remet dans cet état.
    was_saved: bool,
    /// Annulations possibles au lancement : celles de la partie n'ont plus de sens après Stop.
    pub(crate) history: HistoryStacks,
    /// Édition à plusieurs : la scène partagée, où les modifications des autres continuent
    /// d'arriver pendant la partie. Stop revient à elle.
    pub(crate) shared: Option<Box<World>>,
}

/// Changement de scène fait par une commande annulable (outils MCP `load_scene`,
/// `new_scene`) : annuler ou rétablir la commande change aussi le fichier ouvert.
#[derive(Debug, Clone)]
struct SceneJump {
    serial: u64,
    before: Option<PathBuf>,
    after: Option<PathBuf>,
    undone: bool,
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
    pub(crate) snapshot: Option<PlaySnapshot>,
    /// Ce qui est changé pendant que le jeu tourne.
    pub(crate) live: crate::live_edits::LiveEdits,
    /// Graine imposée aux tirages au hasard de chaque partie, pour qu'elles soient identiques
    /// (essais). `None` : une autre à chaque fois.
    pub play_seed: Option<u64>,
    /// Entité sélectionnée.
    pub selected: Option<EntityId>,
    /// Le reste d'une sélection multiple (voir [`EditorState::selection`]).
    pub(crate) others: crate::selection::Others,
    /// Aimantation des déplacements à la souris.
    pub snap: crate::placing::Snap,
    /// Formes des modèles posés (surfaces sous la souris).
    pub(crate) shapes: crate::placing::Shapes,
    /// Cadrage demandé par l'IA (`focus_view`) : `Some(None)` = toute la scène.
    pub focus_request: Option<Option<EntityId>>,
    /// Côté d'où regarder la scène 3D, demandé par l'IA (`focus_view`).
    pub side_request: Option<crate::orbit::Side>,
    /// « Ce que le moteur dessine » : tri d'une caméra montré dans la vue 3D.
    pub sort_view: Option<client::sort_view::SortView>,
    /// Console (moteur + scripts).
    pub console: VecDeque<ConsoleLine>,
    /// Messages écrits depuis l'ouverture (la console, elle, oublie les plus anciens).
    pub said: u64,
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
    /// À part en mémoire : une dizaine de Ko.
    capturer: Box<Capturer>,
    /// Calcul de la lumière du décor en cours.
    pub(crate) light_bake: Option<crate::panels::LightBakeJob>,
    /// Phase 175 : réglage automatique des graphismes.
    pub(crate) tuner: AutoTuner,
    /// Taille de l'image mesurée par le réglage automatique, si la demande n'en dit rien ;
    /// `None` : 1920 × 1080.
    pub tune_size: Option<(u32, u32)>,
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
    /// Phase 215 : amis invités par un code.
    pub invites: crate::invites::Invites,
    /// Phase 58 : session d'édition à plusieurs (voir [`crate::collab`]).
    pub collab: Option<se_collab::CollabSession>,
    /// Jeton de la session hébergée (à donner aux invités).
    pub collab_token: Option<String>,
    /// Phase 221 : lien avec le serveur d'équipe (voir [`crate::team`]).
    pub team: crate::team::TeamLink,
    /// État de l'historique au dernier enregistrement (ou à l'ouverture) de la scène :
    /// différent de [`CommandHistory::state`] = modifications non enregistrées.
    saved_state: u64,
    /// Liste des entités (Hiérarchie, palette, barre d'état).
    outline: Outline,
    /// Le panneau Objets a relu [`Self::outline`] à cette image.
    outline_read: bool,
    /// Révision écrite par la dernière sauvegarde automatique.
    autosaved_revision: u64,
    /// Heure de la dernière sauvegarde automatique (ou du dernier enregistrement).
    last_autosave: Instant,
    /// Intervalle de la sauvegarde automatique.
    pub autosave_interval: Duration,
    /// Sauvegarde automatique plus récente que la scène ouverte, proposée à la restauration.
    pub autosave_offer: Option<PathBuf>,
    scene_jumps: Vec<SceneJump>,
    /// Dernier déplacement du fichier de la scène ouverte.
    pub(crate) scene_trail: crate::folders::Trail,
    /// Projet ouvert (phase 108) ; `None` : aucun (écran d'accueil) ou simple dossier d'assets.
    pub project: Option<crate::project::OpenProject>,
    /// Augmente à chaque changement de projet : la fenêtre recrée alors son viewport.
    pub project_generation: u64,
    /// Liste des projets récents.
    pub recent_file: PathBuf,
    /// Qualité de l'image de l'éditeur ; `None` : pas encore lue dans les préférences.
    pub(crate) quality: Option<crate::quality::PreviewQuality>,
    /// Où le jeu se lance ; `None` : pas encore lu dans les préférences.
    pub(crate) play_place: Option<crate::play_place::PlayPlace>,
    /// Dossier proposé pour les nouveaux projets, les copies d'exemples et le tutoriel.
    pub projects_dir: PathBuf,
    /// Tutoriel interactif en cours (phase 109).
    pub tutorial: Option<crate::tutorial::Tutorial>,
    /// Parcours guidé en cours.
    pub guide: Option<crate::guides::paths::GuideRun>,
    /// Dossier de liaison des IA ([`se_mcp::link`]) : celui de `mcp.toml` par défaut, le
    /// dossier de données de l'utilisateur dans l'éditeur lancé.
    pub link_dir: PathBuf,
    /// Où chercher les logiciels d'IA. Vide par défaut, pour que ni les tests ni les parcours
    /// rejoués par une IA ne touchent leurs vrais réglages ; `main.rs` met l'ordinateur.
    pub machine: crate::guides::software::Machine,
    /// Captures d'écran (phase 220).
    pub shots: crate::shot::Shots,
    /// Rapports de plantage et statistiques (phase 226) ; `None` hors de la vraie fenêtre.
    pub reports: Option<Box<crate::reports::Reports>>,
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

/// Attente d'une réponse du serveur d'équipe par un appel interne.
const ONLINE_ANSWER: Duration = Duration::from_secs(15);

/// Intervalle par défaut de la sauvegarde automatique de la scène.
pub const AUTOSAVE_INTERVAL: Duration = Duration::from_secs(120);

/// Suffixe ajouté au nom de la scène pour sa sauvegarde automatique
/// (`ville.sescene` → `ville.sescene.autosave`, ignoré par le navigateur d'assets).
pub const AUTOSAVE_SUFFIX: &str = ".autosave";

/// Nom qui sert à la sauvegarde automatique d'une scène sans fichier : différent de
/// `sans_titre.sescene`, qui peut être une vraie scène du projet.
const UNTITLED_AUTOSAVE: &str = "nouvelle_scene";

const CONSOLE_LIMIT: usize = 2_000;

/// Moteur monté comme pour jouer, avec toutes ses briques, sans scène. `watch` : relit les scripts
/// modifiés. Rend aussi les avertissements à montrer.
///
/// L'éditeur et le testeur de jeux (phase 217) partent du même : un défaut trouvé par l'un se
/// voit dans l'autre.
///
/// # Errors
/// Moteur ou machine Luau impossible à créer.
pub(crate) fn game_engine(
    assets_root: &Path,
    profiler: &se_debug::ProfilerHandle,
    watch: bool,
) -> anyhow::Result<(Engine, Vec<String>)> {
    se_core::register_asset_root(assets_root);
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
    se_camera::install(&mut engine);
    // Ville habitée : l'éditeur ouvre et règle sa scène, le serveur la construit.
    engine
        .registry
        .register::<se_living_city::LivingCity>("LivingCity")?;
    // Phase 141 : objets à ramasser, armes et corps touchables.
    se_action::register_action_components(&mut engine.registry)?;
    se_mcp::install_populate(&mut engine)?;
    se_terrain::register_terrain_components(&mut engine.registry)?;
    // Phase 177 : connus avant l'hôte de scripts, pour `world.query("CreatureBody")`.
    se_creature::register_creature_components(&mut engine.registry)?;
    engine
        .world
        .insert_resource(se_pixel::AnimLibrary::new(assets_root));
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
    let mut warnings = Vec::new();
    if let Err(e) = se_script::install_matter(&mut engine.world, assets_root) {
        warnings.push(format!("matériaux du projet : {e}"));
    }
    if watch && let Err(e) = host.watch() {
        warnings.push(format!("rechargement à chaud indisponible : {e}"));
    }
    engine.world.insert_non_send(host);
    se_script::add_session_hooks(&mut engine.world);
    engine.add_fixed_systems(run_scripts);
    // Terrain solide (phase 114), avant la physique du même tick.
    se_terrain::install_terrain_solids(&mut engine, assets_root.to_path_buf())?;
    // Après les scripts, comme dans le client (phase 15).
    se_physics::add_physics_systems(&mut engine, se_physics::PhysicsConfig::default());
    se_liquid::install_liquids(&mut engine);
    se_grains::install_loose_ground(&mut engine);
    se_gas::install_gas(&mut engine);
    // Phase 179 : scènes des essais de référence.
    se_trials::install(&mut engine);
    se_wind::install_wind(&mut engine);
    se_space::install_space(&mut engine)?;
    se_heat::install_heat(&mut engine);
    se_electric::install_electricity(&mut engine);
    se_destruction::register_destruction_components(&mut engine.registry)?;
    // Phase 119 : la casse et les corps mous entourent le pas de physique.
    se_destruction::install_physics_with_destruction(
        &mut engine,
        se_physics::Physics3dConfig::default(),
    );
    // Phase 205 : cordes, câbles, chaînes et ponts suspendus, autour du même pas.
    se_rope::install_ropes(&mut engine);
    // Phase 206 : rouille, poussière, boue et rayures, d'après ce que les objets vivent.
    se_wear::install_wear(&mut engine);
    // Phase 177 : créatures qui marchent, pilotées pendant le pas de physique.
    se_creature::install_creatures(&mut engine, assets_root.to_path_buf())?;
    // Phase 209 : machines, avant les cordes et la physique qu'elles entraînent.
    se_machine::install_machines(&mut engine);
    client::machine_view::install(&mut engine);
    // Phase 201 : mains qui saisissent, juste avant le pas de physique.
    se_hands::install_hands(
        &mut engine,
        se_hands::BuiltinShapes(se_render::builtin_shape),
    )?;
    if let Some(mut detail) = engine.world.get_resource_mut::<se_detail::Detail>() {
        detail.set_target(1000.0 / 60.0);
    }
    // Phase 31 : animation avancée (graphes, IK, ragdoll, interactions).
    se_anim::install_anim(&mut engine, assets_root.to_path_buf(), true)?;
    engine
        .world
        .insert_resource(se_anim::GroundProvider(se_physics::ground_height_3d));
    // Phase 125 : déplacement porté par les clips arrêté par les murs, coups qui blessent.
    engine
        .world
        .insert_resource(se_anim::RootMotionRule(se_physics::stop_at_walls));
    se_combat::install_melee(&mut engine)?;
    se_script::share_registry(&mut engine.world, &engine.registry);
    Ok((engine, warnings))
}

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
        let mcp_config_path = mcp_config_path.into();
        // À côté de la configuration MCP : dans le dossier de la personne, jamais dans le projet.
        let team_file = mcp_config_path.with_file_name(crate::team::CONNECTION_FILE);
        let profiler = se_debug::ProfilerHandle::default();
        let (mut engine, warnings) = game_engine(&assets_root, &profiler, true)?;
        let mcp_config = McpConfig::load_or_create(&mcp_config_path)?;
        let link_dir = mcp_config_path
            .parent()
            .map_or_else(PathBuf::new, std::path::Path::to_path_buf);
        let game_io = client::game_io::GameIo::load(&mut engine.world, &assets_root);
        let tuner = AutoTuner::new(&mut engine.world, &assets_root);
        // Phase 192 : tableau de fidélité, avec les scènes et le rendu du moteur.
        engine
            .world
            .insert_resource(client::fidelity::desk(se_starter::engine_assets()));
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
            live: crate::live_edits::LiveEdits::default(),
            play_seed: None,
            selected: None,
            others: crate::selection::Others::default(),
            snap: crate::placing::Snap::default(),
            shapes: crate::placing::Shapes::default(),
            focus_request: None,
            side_request: None,
            sort_view: None,
            console: VecDeque::new(),
            said: 0,
            script_log_seq: 0,
            capturer: Box::new(Capturer::new(assets_root.clone(), TextureFilter::Nearest)),
            light_bake: None,
            tuner,
            tune_size: None,
            build_seen: 0,
            deploy_seen: 0,
            assets_root,
            scene_path: None,
            mcp_config,
            mcp_config_path,
            mcp: None,
            mcp_error: None,
            mcp_log: McpLog::default(),
            invites: crate::invites::Invites::default(),
            collab: None,
            collab_token: None,
            team: crate::team::TeamLink::new(team_file),
            saved_state: 0,
            outline: Outline::default(),
            outline_read: false,
            autosaved_revision: 0,
            last_autosave: Instant::now(),
            autosave_interval: AUTOSAVE_INTERVAL,
            autosave_offer: None,
            scene_jumps: Vec::new(),
            scene_trail: crate::folders::Trail::default(),
            project: None,
            project_generation: 0,
            recent_file: se_starter::RecentProjects::default_file(),
            quality: None,
            play_place: None,
            projects_dir: se_starter::default_projects_dir(),
            tutorial: None,
            guide: None,
            machine: crate::guides::software::Machine::sandbox(&link_dir.join("ordinateur")),
            link_dir,
            shots: crate::shot::Shots::default(),
            reports: None,
            local_match: None,
        };
        state.flush_game_messages();
        for warning in warnings {
            state.say(Severity::Warn, warning);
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
        self.said += 1;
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
                let text = e.to_string();
                // Glisser un objet réservé donnerait le même refus à chaque image.
                let again = matches!(e, CommandError::Refused(_))
                    && self.console.back().is_some_and(|l| l.text == text);
                if !again {
                    self.say(Severity::Error, text);
                }
                None
            }
        }
    }

    /// Relit le `.seproj` : annuler ou rétablir peut l'avoir changé sur le disque.
    pub(crate) fn reread_project(&mut self) {
        let Some(open) = &mut self.project else {
            return;
        };
        if let Ok(settings) = se_build::ProjectFile::load(&open.file) {
            open.settings = settings;
        }
    }

    /// Annule la dernière commande (de l'éditeur ou de l'IA).
    pub fn undo(&mut self) {
        let r = self.history.undo(
            &mut self.engine.world,
            &self.engine.registry,
            CommandSource::Editor,
        );
        self.follow_scene_jumps();
        self.follow_moved_scene();
        self.reread_project();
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
        self.follow_scene_jumps();
        self.follow_moved_scene();
        self.reread_project();
        if let Some(out) = self.report(r) {
            self.say(Severity::Info, format!("rétabli : {}", out.summary));
        }
    }

    /// Place de l'objet `id` dans la scène 3D.
    pub fn point_of(&mut self, id: EntityId) -> Option<glam::DVec3> {
        let entity = self.entity(id)?;
        let place = self.engine.world.get::<se_ecs::Transform3d>(entity)?;
        Some(place.position())
    }

    /// Entité ECS de `id`, si elle existe.
    #[must_use]
    pub fn entity(&mut self, id: EntityId) -> Option<Entity> {
        entity_by_id(&mut self.engine.world, id).ok()
    }

    /// Nom de l'entité `id`.
    pub fn name_of(&mut self, id: EntityId) -> Option<String> {
        let entity = self.entity(id)?;
        let name = self.engine.world.get::<se_ecs::Name>(entity)?;
        Some(name.0.clone())
    }

    /// Première entité (dans l'ordre des identifiants) qui porte ce nom.
    pub fn id_by_name(&mut self, name: &str) -> Option<EntityId> {
        let world = &mut self.engine.world;
        let mut query = world.query::<(&se_ecs::Name, &EntityId)>();
        query
            .iter(world)
            .filter(|(n, _)| n.0 == name)
            .map(|(_, id)| *id)
            .min()
    }

    /// Noms des entités, triés.
    pub fn entity_names(&mut self) -> Vec<String> {
        let world = &mut self.engine.world;
        let mut query = world.query_filtered::<&se_ecs::Name, se_ecs::query::With<EntityId>>();
        let mut names: Vec<String> = query.iter(world).map(|n| n.0.clone()).collect();
        names.sort();
        names
    }

    /// Nombre d'entités de la scène.
    pub fn entity_count(&mut self) -> usize {
        self.outline().rows().len()
    }

    /// Reprend les numéros de build et de déploiement déjà annoncés de `other`.
    pub(crate) fn keep_job_counters(&mut self, other: &Self) {
        self.build_seen = other.build_seen;
        self.deploy_seen = other.deploy_seen;
    }

    /// Crée un objet courant en `at` et le sélectionne (annulable).
    pub fn create_object(&mut self, kind: ObjectKind, at: glam::DVec3) {
        use serde_json::json;
        let round = |v: f64| (v * 100.0).round() / 100.0;
        let place = json!({ "translation": [round(at.x), round(at.y), round(at.z)] });
        let components = match kind {
            ObjectKind::Square => return self.create_entity("carré", [at.x as f32, at.y as f32]),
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
                "PointLight": self.new_bulb(json!({})),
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

    /// Ampoule neuve : de vrais lumens (une ampoule de salon) dans une scène à la vraie échelle,
    /// `classic` ailleurs.
    pub(crate) fn new_bulb(&self, classic: serde_json::Value) -> serde_json::Value {
        if se_ecs::real_light(&self.engine.world) {
            serde_json::json!({ "lumens": 800 })
        } else {
            classic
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

    /// Déplie les branches qui cachent `entity` dans la Hiérarchie.
    pub fn reveal(&mut self, entity: Option<Entity>) {
        if let Some(entity) = entity {
            self.outline.reveal(&self.engine.world, entity);
        }
    }

    /// Entités de la scène, en arbre, à jour.
    pub fn outline(&mut self) -> &mut Outline {
        self.outline.refresh(&mut self.engine.world);
        &mut self.outline
    }

    /// À appeler au début de chaque image : lit la liste des objets, sauf si le panneau Objets
    /// l'a déjà fait à l'image précédente.
    pub fn follow_outline(&mut self) {
        if !std::mem::take(&mut self.outline_read) {
            self.outline.refresh(&mut self.engine.world);
        }
    }

    /// Liste des objets à sa dernière lecture, vieille d'une image au plus. [`Self::outline`] reparcourt
    /// la scène à chaque appel : environ 2 ms pour 100 000 objets.
    #[must_use]
    pub fn known_outline(&self) -> &Outline {
        &self.outline
    }

    /// Lignes de la Hiérarchie dont le nom contient `filter` (toutes s'il est vide), parmi
    /// `range`. À appeler après [`Self::hierarchy_len`], qui relit la scène.
    pub fn hierarchy_rows(&mut self, filter: &str, range: std::ops::Range<usize>) -> Vec<Row> {
        let rows = self.outline.filtered(&self.engine.world, filter);
        rows.get(range.start.min(rows.len())..range.end.min(rows.len()))
            .unwrap_or_default()
            .to_vec()
    }

    /// Nombre de lignes de la Hiérarchie pour `filter`.
    pub fn hierarchy_len(&mut self, filter: &str) -> usize {
        self.outline_read = true;
        self.outline.refresh(&mut self.engine.world);
        self.outline.filtered(&self.engine.world, filter).len()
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
        self.live_leave();
        // La scène partagée reste aux autres : celle qui s'ouvre n'est qu'à cet éditeur.
        self.collab_leave();
        match self.engine.load_scene(path) {
            Ok(count) => {
                assign_ids(&mut self.engine.world, &self.engine.registry);
                self.forget_history();
                self.selected = None;
                self.scene_path = Some(path.to_path_buf());
                self.team.live.set_stale(false);
                self.mark_saved();
                self.autosave_offer = newer_autosave(path);
                self.used("scène ouverte");
                se_debug::crash::set_scene(Some(&path.display().to_string()));
                self.say(
                    Severity::Info,
                    format!(
                        "scène « {} » ouverte : {}",
                        path.display(),
                        se_command::count(count, "entité")
                    ),
                );
                let world = &mut self.engine.world;
                let mut cities = world.query::<&se_living_city::LivingCity>();
                if cities.iter(world).next().is_some() {
                    self.say(
                        Severity::Info,
                        "la ville de cette scène (composant LivingCity) se construit quand le serveur la lance : l'éditeur n'en montre que les réglages",
                    );
                }
            }
            Err(e) => self.say(Severity::Error, e.to_string()),
        }
    }

    /// Sauvegarde la scène ouverte. Une scène sans fichier prend le premier nom libre :
    /// `scenes/sans_titre.sescene`, puis `sans_titre_2.sescene`…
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
            .unwrap_or_else(|| free_untitled(&self.assets_root.join("scenes")));
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        match self.engine.save_scene(&path) {
            Ok(()) => {
                self.say(
                    Severity::Info,
                    format!("scène sauvegardée : {}", path.display()),
                );
                // Avant de changer de nom : la sauvegarde automatique porte encore l'ancien.
                self.clear_autosave();
                self.scene_path = Some(path);
                self.team.live.set_stale(false);
                self.mark_saved();
                self.live_ask_save();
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

    /// Nouvelle scène : copie de `scenes/empty.sescene` si elle existe, vide sinon, sans
    /// fichier associé.
    pub fn new_scene(&mut self) {
        self.stop();
        self.live_leave();
        // La scène partagée reste aux autres : celle qui s'ouvre n'est qu'à cet éditeur.
        self.collab_leave();
        let path = self.assets_root.join("scenes/empty.sescene");
        let loaded = if path.exists() {
            self.engine.load_scene(&path)
        } else {
            let empty = serde_json::json!({ "version": se_core::SCENE_VERSION, "entities": [] });
            se_core::load_scene_str(
                &mut self.engine.world,
                &self.engine.registry,
                &empty.to_string(),
                "scène vide",
            )
        };
        if let Err(e) = loaded {
            // La scène ouverte est restée en place, avec son fichier.
            self.say(Severity::Error, e.to_string());
            return;
        }
        assign_ids(&mut self.engine.world, &self.engine.registry);
        self.forget_history();
        self.selected = None;
        self.autosave_offer = None;
        self.scene_path = None;
        self.mark_saved();
        se_debug::crash::set_scene(None);
        self.used("nouvelle scène");
        self.say(Severity::Info, "nouvelle scène");
    }

    /// Démarrage de l'éditeur sans scène choisie : nouvelle scène, et proposition de
    /// reprendre la scène sans titre laissée par un plantage.
    pub fn start_untitled(&mut self) {
        self.new_scene();
        let path = self.autosave_path();
        self.autosave_offer = path.exists().then_some(path);
        self.announce_scenes();
    }

    /// Un dossier sans `.seproj` n'a pas de scène de départ : dire où sont les siennes, sinon
    /// la vue vide laisse croire que le jeu est perdu.
    fn announce_scenes(&mut self) {
        let scenes: Vec<String> = crate::panels::list_files(&self.assets_root)
            .iter()
            .filter(|p| p.extension().is_some_and(|e| e == "sescene"))
            .filter_map(|p| p.strip_prefix(&self.assets_root).ok())
            .map(|p| p.display().to_string())
            .collect();
        let what = match scenes.as_slice() {
            [] => return,
            [one] => format!("une scène : {one}"),
            [first, ..] => format!("{} scènes, dont {first}", scenes.len()),
        };
        self.say(
            Severity::Info,
            format!(
                "Ce dossier contient {what}. Double-clique dessus dans Fichiers pour l'ouvrir."
            ),
        );
    }

    /// Oublie les annulations et les changements de scène qui en dépendent.
    fn forget_history(&mut self) {
        self.history.clear();
        self.scene_jumps.clear();
    }

    /// La scène affichée n'est dans aucun fichier : elle reste « non enregistrée ».
    pub(crate) fn mark_unsaved(&mut self) {
        // Valeurs que la révision n'atteint jamais.
        self.saved_state = u64::MAX;
        self.autosaved_revision = u64::MAX;
    }

    /// La scène vient d'être remplacée par celle de l'hôte d'une session de collaboration :
    /// elle n'a plus de rapport avec le fichier ouvert, que Ctrl+S écraserait.
    pub(crate) fn detach_from_file(&mut self) {
        self.forget_history();
        self.selected = None;
        self.scene_path = None;
        self.autosave_offer = None;
        self.mark_unsaved();
    }

    /// Une commande annulable (outil MCP) a remplacé la scène par le contenu de `after`.
    pub(crate) fn scene_replaced(&mut self, after: Option<PathBuf>) {
        if let Some(serial) = self.history.last_serial() {
            self.scene_jumps.push(SceneJump {
                serial,
                before: self.scene_path.clone(),
                after: after.clone(),
                undone: false,
            });
        }
        self.selected = None;
        self.autosave_offer = after.as_deref().and_then(newer_autosave);
        self.scene_path = after;
        self.mark_saved();
    }

    /// Premier changement de scène par une commande depuis `serial`.
    pub(crate) fn first_scene_jump(&self, since: u64) -> Option<u64> {
        let jumps = self.scene_jumps.iter().filter(|j| !j.undone);
        jumps.map(|j| j.serial).filter(|s| *s >= since).min()
    }

    /// Après une annulation ou un rétablissement : le fichier ouvert suit la scène affichée.
    pub(crate) fn follow_scene_jumps(&mut self) {
        let mut path = None;
        for jump in &mut self.scene_jumps {
            let undone = self.history.is_undone(jump.serial);
            if undone != jump.undone {
                jump.undone = undone;
                path = Some(if undone {
                    jump.before.clone()
                } else {
                    jump.after.clone()
                });
            }
        }
        if let Some(path) = path {
            self.scene_path = path;
            self.autosave_offer = None;
        }
    }

    /// La scène ouverte vient d'être écrite dans `path` par un outil MCP. Une scène sans
    /// fichier prend ce nom ; un autre nom que celui de la scène ouverte est une copie.
    pub(crate) fn scene_saved_to(&mut self, path: PathBuf) {
        let same = |a: &Path, b: &Path| match (a.canonicalize(), b.canonicalize()) {
            (Ok(a), Ok(b)) => a == b,
            _ => a == b,
        };
        if self.scene_path.as_deref().is_none_or(|p| same(p, &path)) {
            self.clear_autosave();
            self.scene_path = Some(path);
            self.mark_saved();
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
        self.history.state() != self.saved_state
    }

    pub(crate) fn mark_saved(&mut self) {
        self.saved_state = self.history.state();
        self.autosaved_revision = self.history.revision();
        self.last_autosave = Instant::now();
        // Phase 222 : ce qui vient d'être enregistré part chez l'équipe sans attendre.
        self.team.files.soon();
    }

    /// La scène partagée et son fichier disent la même chose, sans que personne ait enregistré
    /// ici. Pendant une partie : ce sera vrai à l'arrêt.
    pub(crate) fn mark_file_current(&mut self) {
        match &mut self.snapshot {
            Some(snapshot) => snapshot.was_saved = true,
            None => {
                self.saved_state = self.history.state();
                self.autosaved_revision = self.history.revision();
            }
        }
    }

    /// Lit ou écrit la scène d'édition, même pendant une partie.
    pub(crate) fn with_shared_world<T>(
        &mut self,
        f: impl FnOnce(&mut World, &se_ecs::ComponentRegistry) -> T,
    ) -> T {
        let shared = self.snapshot.as_mut().and_then(|s| s.shared.as_deref_mut());
        f(
            shared.unwrap_or(&mut self.engine.world),
            &self.engine.registry,
        )
    }

    /// Scène d'un salon reçue du serveur d'équipe, à la place de celle d'ici.
    pub(crate) fn live_opened(&mut self, entities: usize) {
        self.forget_history();
        let world = &mut self.engine.world;
        self.selected = self.selected.filter(|id| entity_by_id(world, *id).is_ok());
        if self.team.live.all_saved() {
            self.mark_file_current();
        } else {
            self.changed_by_a_peer();
        }
        self.say(
            Severity::Info,
            format!(
                "scène partagée en direct avec l'équipe : {}",
                se_command::count(entities, "entité")
            ),
        );
    }

    /// Fichier de sauvegarde automatique de la scène ouverte (ou de la scène sans titre).
    #[must_use]
    pub fn autosave_path(&self) -> PathBuf {
        let scene = self
            .scene_path
            .clone()
            .unwrap_or_else(|| self.assets_root.join("scenes").join(UNTITLED_AUTOSAVE));
        autosave_path_of(&scene)
    }

    /// Sauvegarde automatique : toutes les [`Self::autosave_interval`], en mode édition,
    /// seulement s'il y a du nouveau. Écrit `<scène>.autosave` (jamais la scène elle-même).
    pub fn autosave_tick(&mut self) {
        if self.mode() != PlayMode::Edit
            || self.history.revision() == self.autosaved_revision
            || self.team.live.safe()
        {
            return;
        }
        if !self.has_unsaved_changes() {
            // Tout a été annulé : la sauvegarde automatique n'a plus rien à protéger.
            if self.autosave_offer.is_none() {
                self.clear_autosave();
            }
            self.autosaved_revision = self.history.revision();
            return;
        }
        if self.last_autosave.elapsed() < self.autosave_interval {
            return;
        }
        self.autosave_now();
    }

    /// Écrit la sauvegarde automatique tout de suite.
    pub fn autosave_now(&mut self) {
        self.last_autosave = Instant::now();
        let path = self.autosave_path();
        // Sauvegarde d'un plantage encore proposée : mise de côté, jamais écrasée.
        if self.autosave_offer.as_deref() == Some(path.as_path()) {
            let mut aside = path.clone().into_os_string();
            aside.push(".ancienne");
            let aside = PathBuf::from(aside);
            if let Err(e) = std::fs::rename(&path, &aside) {
                self.say(
                    Severity::Warn,
                    format!("sauvegarde automatique impossible : {e}"),
                );
                return;
            }
            self.autosave_offer = Some(aside);
        }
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
    ///
    /// # Errors
    /// Aucune sauvegarde proposée, scène partagée avec d'autres éditeurs, ou fichier illisible :
    /// la scène ouverte et le fichier restent.
    pub fn restore_autosave(&mut self) -> Result<(), String> {
        if self.collab.is_some() && self.autosave_offer.is_some() {
            // Les autres garderaient leur scène, sans savoir que celle-ci a changé.
            let text = "cette scène est partagée avec d'autres éditeurs : quitte la session \
                        (collab_leave) avant de restaurer la sauvegarde automatique, qui reste \
                        proposée";
            self.say(Severity::Warn, text);
            return Err(text.to_owned());
        }
        let Some(path) = self.autosave_offer.take() else {
            return Err("aucune sauvegarde automatique à restaurer".to_owned());
        };
        self.stop();
        match self.engine.load_scene(&path) {
            Ok(count) => {
                assign_ids(&mut self.engine.world, &self.engine.registry);
                self.forget_history();
                self.selected = None;
                self.mark_unsaved();
                self.say(
                    Severity::Info,
                    format!(
                        "sauvegarde automatique restaurée ({count} entités) : Ctrl+S pour la garder"
                    ),
                );
                Ok(())
            }
            Err(e) => {
                let mut text = format!(
                    "sauvegarde automatique illisible « {} » : {e}",
                    path.display()
                );
                // Hors du chemin de la prochaine sauvegarde automatique, qui l'écraserait.
                let mut aside = path.clone().into_os_string();
                aside.push(".abime");
                let aside = PathBuf::from(aside);
                if std::fs::rename(&path, &aside).is_ok() {
                    text = format!("{text} (fichier gardé : « {} »)", aside.display());
                }
                self.say(Severity::Error, text.clone());
                Err(text)
            }
        }
    }

    /// Supprime la sauvegarde automatique de la scène ouverte, et celle qui est proposée à la
    /// restauration (bouton « Ignorer et supprimer »).
    pub fn discard_autosave(&mut self) {
        if let Some(offer) = self.autosave_offer.take() {
            let _ = std::fs::remove_file(offer);
        }
        let _ = std::fs::remove_file(self.autosave_path());
    }

    /// Supprime la sauvegarde automatique devenue inutile (scène enregistrée, ou modifications
    /// abandonnées). Celle d'un plantage, encore proposée, est gardée : personne n'a répondu.
    pub fn clear_autosave(&mut self) {
        let path = self.autosave_path();
        if self.autosave_offer.as_deref() != Some(path.as_path()) {
            let _ = std::fs::remove_file(path);
        }
    }

    // ----- Lecture -----

    fn take_snapshot(&mut self) {
        assign_ids(&mut self.engine.world, &self.engine.registry);
        let world = &mut self.engine.world;
        if let Some(session) = &mut self.collab {
            // Les dernières modifications d'avant la partie partent chez les autres.
            session.after_local(world, &mut self.history);
            session.before_local(world);
        }
        let ids = world.get_resource::<IdAllocator>().copied();
        let (entities, lost) = saved_entities(world, &self.engine.registry);
        let shared = self.collab.is_some().then(|| {
            let mut shared = Box::new(World::new());
            restore_entities(&mut shared, &self.engine.registry, entities.clone());
            shared
        });
        for message in lost {
            self.say(
                Severity::Error,
                format!("{message} ; elle ne reviendra pas après « Arrêter »"),
            );
        }
        let was_saved = !self.has_unsaved_changes();
        self.snapshot = Some(PlaySnapshot {
            entities,
            tick: self.engine.tick_count(),
            ids,
            was_saved,
            history: self.history.stacks(),
            shared,
        });
    }

    /// Mémorise la scène (une seule fois par lecture) pour que Stop la restaure.
    pub(crate) fn remember_scene(&mut self) {
        if self.snapshot.is_none() {
            self.begin_live_edits();
            self.take_snapshot();
            let unsaved = (self.scene_path.is_none() || self.has_unsaved_changes())
                .then(|| se_core::scene_to_string(&mut self.engine.world, &self.engine.registry))
                .and_then(Result::ok);
            se_script_api::start_scenes(
                &mut self.engine.world,
                &self.engine.registry,
                &self.assets_root,
                self.scene_path.as_deref(),
                unsaved,
            );
            self.open_game_screens();
        }
    }

    /// Un autre éditeur a changé la scène : elle est à enregistrer, même après Stop.
    pub(crate) fn changed_by_a_peer(&mut self) {
        self.mark_unsaved();
        if let Some(snapshot) = &mut self.snapshot {
            snapshot.was_saved = false;
        }
    }

    /// Une scène est mémorisée : la lecture est lancée ou en pause.
    pub(crate) fn snapshot_taken(&self) -> bool {
        self.snapshot.is_some()
    }

    /// Lance (ou reprend) la simulation. Au premier lancement, la scène est mémorisée.
    pub fn play(&mut self) {
        self.used("partie lancée");
        self.remember_scene();
        se_mcp::prepare_saves(&mut self.engine.world, &self.assets_root);
        self.run.paused = false;
    }

    /// Met en pause.
    pub fn pause(&mut self) {
        self.run.paused = true;
    }

    /// Exécute `n` ticks (met en pause d'abord).
    pub fn step(&mut self, n: u64) {
        self.remember_scene();
        self.run.paused = true;
        let step = self
            .engine
            .world
            .get_resource::<se_core::FixedStep>()
            .map_or(0.05, |s| s.0);
        let elapsed = Duration::from_secs_f32(step * n as f32);
        self.game_io.before_ticks(&mut self.engine.world, elapsed);
        self.game_io.sample_look(&mut self.engine.world);
        self.engine.run_ticks(n);
        se_camera::live::settle(&mut self.engine.world);
        self.game_io.after_ticks(&mut self.engine.world);
        self.follow_live_edits();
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
        let changes = self.collect_changes();
        let Some(mut snapshot) = self.snapshot.take() else {
            return;
        };
        let world = &mut self.engine.world;
        if let Some(session) = &mut self.collab {
            session.after_play(world, &mut self.history);
        }
        let mut errors = Vec::new();
        if let Some(shared) = &mut snapshot.shared {
            (snapshot.entities, errors) = saved_entities(shared, &self.engine.registry);
        }
        se_core::SceneLoads::bump(world);
        for id in existing_ids(world) {
            if let Ok(e) = entity_by_id(world, id) {
                world.despawn(e);
            }
        }
        errors.extend(restore_entities(
            world,
            &self.engine.registry,
            snapshot.entities,
        ));
        // La partie suivante repart comme celle-ci : même heure, mêmes numéros d'entités.
        self.engine
            .rewind(snapshot.tick, self.play_seed.unwrap_or_else(clock_seed));
        let world = &mut self.engine.world;
        if let Some(session) = &mut self.collab {
            session.before_local(world);
        } else if let Some(ids) = snapshot.ids {
            world.insert_resource(ids);
        }
        self.history.restore_stacks(snapshot.history);
        if let Some(mut keys) = world.get_resource_mut::<se_core::PressedKeys>() {
            keys.0.clear();
        }
        world.insert_resource(se_core::MousePoint::default());
        se_script_api::stop_scenes(&mut self.engine.world);
        self.game_io.stop(&mut self.engine.world);
        for message in errors {
            self.say(Severity::Error, message);
        }
        self.close_game_screens();
        // Ce qui s'est passé pendant la partie est effacé : la scène redevient celle du
        // lancement, enregistrée ou non.
        if snapshot.was_saved {
            self.mark_saved();
        }
        self.end_live_edits(changes);
        self.say(Severity::Info, "simulation arrêtée, scène restaurée");
    }

    /// Avance le temps réel : ticks dus si la simulation tourne, appels MCP, logs.
    pub fn update(&mut self, elapsed: Duration) {
        // Collaboration : envoie les modifications locales de l'image précédente, applique
        // celles des autres, puis rouvre la plage d'IDs de cet éditeur (UI + MCP).
        // Un refus est déjà écrit dans la console.
        let _ = self.invites_frame();
        self.live_receive();
        self.collab_frame();
        self.live_send();
        let profiler = self.profiler.clone();
        {
            let _s = profiler.scope("mcp");
            self.pump_mcp();
        }
        let _s = profiler.scope("logique");
        self.tune_step();
        self.light_bake_step();
        if !self.run.paused && !self.tuner.running() {
            // Lancé par l'IA (outil `run`) : on mémorise aussi la scène.
            self.remember_scene();
            self.game_io.before_ticks(&mut self.engine.world, elapsed);
            self.game_io.sample_look(&mut self.engine.world);
            let time = se_access::game_time(&self.engine.world, elapsed);
            if self.engine.advance(time) > 0 {
                se_camera::live::settle(&mut self.engine.world);
            }
            self.game_io.after_ticks(&mut self.engine.world);
            self.follow_live_edits();
            let alpha = self.engine.alpha();
            (self.game_io).show_look(&mut self.engine.world, Duration::ZERO, alpha);
            self.game_screens();
        }
        // Quelle que soit la façon dont la pause a été demandée (bouton, raccourci, IA).
        self.game_io.set_paused(self.mode() == PlayMode::Paused);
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
        self.update_guide();
        self.follow_quality();
        self.collect_shots();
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

    /// Le réglage automatique des graphismes mesure la carte graphique.
    #[must_use]
    pub fn tuning(&self) -> bool {
        self.tuner.running()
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

    /// Enregistre la scène avant un export, qui lit les fichiers du projet : sans cela, le jeu
    /// exporté serait l'ancien. Une partie en cours est arrêtée d'abord. `false` si la scène
    /// n'a pas pu être enregistrée (la raison est dans les messages).
    pub fn save_before_export(&mut self) -> bool {
        if self.has_unsaved_changes() {
            self.stop();
            self.save_scene();
        }
        !self.has_unsaved_changes()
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
        match McpServer::start_http_linked(
            self.mcp_config.clone(),
            crate::mcp_tools::editor_tool_defs(),
            Some(self.link_dir.clone()),
        ) {
            Ok(server) => {
                if let Some(addr) = server.addr()
                    && let Err(e) = se_mcp::link::announce(&self.link_dir, addr.port())
                {
                    self.say(Severity::Warn, format!("branchement des IA : {e}"));
                }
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
            se_mcp::link::withdraw(&self.link_dir);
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
            self.used_tool(&request.tool);
            self.ask_tool(request);
        }
    }

    /// Mesure la lumière tout de suite (phase 186).
    ///
    /// # Errors
    /// Raison lisible : pas de surface visée, carte graphique sans ray tracing…
    pub fn measure_light(
        &mut self,
        request: se_ecs::LightProbeRequest,
    ) -> Result<se_ecs::LightReading, String> {
        const NAME: &str = "éditeur";
        let world = &mut self.engine.world;
        world
            .get_resource_or_insert_with(se_ecs::LightMeter::default)
            .ask(NAME, request)?;
        let capturer = &mut self.capturer;
        at_game_quality(&mut self.engine, |engine| capturer.measure_light(engine));
        self.engine
            .world
            .get_resource_mut::<se_ecs::LightMeter>()
            .and_then(|mut m| m.read.remove(NAME))
            .unwrap_or_else(|| Err("le luxmètre n'a rien répondu".to_owned()))
    }

    /// Fait avancer la demande de calcul de lumière posée dans le monde.
    pub(crate) fn capture_light(&mut self) {
        let capturer = &mut self.capturer;
        at_game_quality(&mut self.engine, |engine| capturer.bake_light(engine));
    }

    /// Exécute la demande d'une IA. La réponse peut arriver quelques images plus tard.
    pub fn ask_tool(&mut self, request: se_mcp::McpRequest) {
        if let Some(request) = self.handle_editor_tool(request) {
            self.dispatch_tool(request);
        }
    }

    /// Exécute un outil générique de `se_mcp`, puis fait suivre l'éditeur : fichier ouvert,
    /// scène enregistrée ou non.
    /// Phase 216 : écrit et pose l'objet tiré d'une photo dès qu'il est calculé.
    pub(crate) fn finish_photo_object(&mut self) {
        let mut ctx = ToolContext {
            engine: &mut self.engine,
            history: &mut self.history,
            run: &mut self.run,
            log: &mut self.mcp_log,
            assets_root: &self.assets_root,
            screenshot: None,
            asset_server: None,
        };
        // Un échec est gardé dans l'état du travail, que le panneau affiche.
        if let Ok(Some(id)) = se_mcp::finish_photo_object(&mut ctx, "editeur") {
            self.select([EntityId(id)]);
        }
    }

    pub(crate) fn dispatch_tool(&mut self, request: se_mcp::McpRequest) {
        let tool = request.tool.clone();
        let target = request
            .args
            .get("path")
            .and_then(serde_json::Value::as_str)
            .map(|rel| self.assets_root.join(rel));
        if matches!(tool.as_str(), "load_scene" | "new_scene") {
            // Tout remplacer d'un coup viderait la scène des autres.
            self.live_leave();
        }
        let last = self.history.last_serial();
        let saved = !self.has_unsaved_changes();
        let capturer = &mut self.capturer;
        let mut capture = |engine: &mut Engine, req: &ScreenshotRequest| {
            at_game_quality(engine, |engine| capturer.capture(engine, req))
        };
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
        self.follow_scene_jumps();
        // Une commande est passée : le chargement a réussi.
        let replaced = self.history.last_serial() != last;
        match tool.as_str() {
            "load_scene" if replaced => self.scene_replaced(target),
            "new_scene" if replaced => self.scene_replaced(None),
            "undo" | "redo" => {
                self.follow_moved_scene();
                self.reread_project();
            }
            "asset_move" | "asset_organize" if replaced => {
                self.follow_moved_scene();
                self.reread_project();
                if saved {
                    self.mark_saved();
                }
            }
            "save_scene" => {
                let saved = self
                    .mcp_log
                    .entries()
                    .next_back()
                    .is_some_and(|e| e.result.is_ok());
                if let Some(path) = target.filter(|_| saved) {
                    self.scene_saved_to(path);
                }
            }
            _ => {}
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
        let (request, mut reply) =
            se_mcp::McpRequest::new(se_command::CommandSource::EDITOR_CLIENT, tool, args);
        // Outils propres à l'éditeur (sélection, collaboration…) d'abord.
        let Some(request) = self.handle_editor_tool(request) else {
            let mut left = if crate::team::ONLINE_TOOLS.contains(&tool) {
                ONLINE_ANSWER
            } else {
                Duration::ZERO
            };
            const STEP: Duration = Duration::from_millis(5);
            loop {
                match reply.try_recv() {
                    Ok(answer) => return answer,
                    // Le serveur d'équipe répond depuis un autre fil.
                    Err(_) if !left.is_zero() && !reply.is_terminated() => {
                        std::thread::sleep(STEP);
                        left = left.saturating_sub(STEP);
                    }
                    Err(_) => return Err(format!("outil « {tool} » sans réponse")),
                }
            }
        };
        self.dispatch_tool(request);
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

/// Premier nom libre pour une scène sans titre : `sans_titre.sescene`, `sans_titre_2.sescene`…
fn free_untitled(dir: &Path) -> PathBuf {
    let first = dir.join("sans_titre.sescene");
    if !first.exists() {
        return first;
    }
    (2_u32..)
        .map(|n| dir.join(format!("sans_titre_{n}.sescene")))
        .find(|p| !p.exists())
        .unwrap_or(first)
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

    /// Crête du son entendu, une fois les fondus passés.
    fn heard(s: &mut EditorState) -> f32 {
        let audio = s.game_io.open_audio(&s.engine.world).unwrap();
        audio.render_silent(200);
        let mut peak = 0.0_f32;
        audio.render_offline(200, |block| {
            peak = block.iter().fold(peak, |p, x| p.max(x.abs()));
        });
        peak
    }

    /// Un son long lancé pendant l'essai se fige avec la pause et se tait avec « Arrêter ».
    #[test]
    fn sounds_end_with_the_game() {
        let (mut s, dir) = state();
        let audio = dir.join("assets/audio");
        std::fs::create_dir_all(&audio).unwrap();
        let long = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/audio/music_menu.ogg");
        std::fs::copy(long, audio.join("long.ogg")).unwrap();
        s.game_io
            .set_audio(se_audio::AudioEngine::new_silent().unwrap());
        s.play();
        s.engine
            .world
            .resource_mut::<se_script::ScriptAudio>()
            .push(se_script::AudioRequest::Play {
                bus: "effects".into(),
                path: "audio/long.ogg".into(),
            });
        let frame = Duration::from_millis(16);
        s.update(frame);
        assert!(heard(&mut s) > 0.001, "{:?}", s.console);
        s.pause();
        s.update(frame);
        assert!(heard(&mut s) < 1e-4, "figé pendant la pause");
        s.play();
        s.update(frame);
        assert!(heard(&mut s) > 0.001, "reprend après la pause");
        s.pause();
        s.update(frame);
        s.stop();
        s.update(frame);
        assert!(heard(&mut s) < 1e-4, "le son continue après l'arrêt");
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
        s.restore_autosave().unwrap();
        assert!(s.has_unsaved_changes());
        assert_eq!(existing_ids(&mut s.engine.world).len(), 2);

        // Ctrl+S garde la version restaurée et supprime la sauvegarde automatique.
        s.save_scene();
        assert!(!s.has_unsaved_changes());
        assert!(!auto.exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    fn names(s: &mut EditorState) -> Vec<String> {
        let mut query = s.engine.world.query::<&se_ecs::Name>();
        let mut names: Vec<String> = query
            .iter(&s.engine.world)
            .map(|n| n.0.to_string())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn untitled_scenes_never_overwrite_each_other() {
        let (mut s, dir) = state();
        s.create_entity("premier jeu", [0.0, 0.0]);
        s.save_scene();
        let first = s.scene_path.clone().unwrap();
        s.new_scene();
        assert!(names(&mut s).is_empty(), "une nouvelle scène est vide");
        assert!(s.scene_path.is_none() && !s.has_unsaved_changes());
        s.create_entity("second jeu", [0.0, 0.0]);
        s.save_scene();
        let second = s.scene_path.clone().unwrap();
        assert_ne!(first, second);
        assert!(
            std::fs::read_to_string(&first)
                .unwrap()
                .contains("premier jeu")
        );
        // Enregistrer de nouveau garde le même fichier.
        s.create_entity("suite", [0.0, 0.0]);
        s.save_scene();
        assert_eq!(s.scene_path.as_ref(), Some(&second));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn new_scene_copies_the_template_without_opening_it() {
        let (mut s, dir) = state();
        s.create_entity("sol du modèle", [0.0, 0.0]);
        s.save_scene();
        let scenes = dir.join("assets/scenes");
        let template = scenes.join("empty.sescene");
        std::fs::rename(scenes.join("sans_titre.sescene"), &template).unwrap();
        let before = std::fs::read_to_string(&template).unwrap();

        s.start_untitled();
        assert_eq!(names(&mut s), ["sol du modèle"]);
        s.create_entity("mon jeu", [0.0, 0.0]);
        s.save_scene();
        assert_eq!(std::fs::read_to_string(&template).unwrap(), before);
        assert_eq!(
            s.scene_path.as_deref(),
            Some(scenes.join("sans_titre.sescene").as_path())
        );

        // Modèle abîmé : la scène ouverte reste, avec son fichier.
        std::fs::write(&template, "{").unwrap();
        s.new_scene();
        assert_eq!(names(&mut s), ["mon jeu", "sol du modèle"]);
        assert!(s.scene_path.is_some());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn untitled_work_is_offered_again_after_a_crash() {
        let (mut s, dir) = state();
        s.start_untitled();
        assert!(s.autosave_offer.is_none());
        s.create_entity("jamais enregistré", [0.0, 0.0]);
        s.autosave_now();
        drop(s);

        let mut s = EditorState::new(dir.join("assets"), dir.join("mcp.toml")).unwrap();
        s.start_untitled();
        assert!(s.autosave_offer.is_some());
        // Travailler sans répondre n'écrase pas la sauvegarde proposée, enregistrer non plus.
        s.create_entity("autre travail", [0.0, 0.0]);
        s.autosave_now();
        s.save_scene();
        assert!(!s.autosave_path().exists());
        s.restore_autosave().unwrap();
        assert_eq!(names(&mut s), ["jamais enregistré"]);
        assert!(s.has_unsaved_changes());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_damaged_autosave_is_reported_and_kept() {
        let (mut s, dir) = state();
        s.create_entity("ouverte", [0.0, 0.0]);
        s.autosave_now();
        let auto = s.autosave_path();
        std::fs::write(&auto, "{ \"vers").unwrap();
        let restore =
            |s: &mut EditorState| s.editor_tool("restore_autosave", &serde_json::Map::new());
        let e = restore(&mut s).unwrap_err();
        assert!(e.contains("illisible") && e.contains(".abime"), "{e}");
        assert_eq!(names(&mut s), ["ouverte"]);
        // La sauvegarde suivante ne passe pas dessus.
        s.create_entity("suite", [0.0, 0.0]);
        s.autosave_now();
        let mut aside = auto.clone().into_os_string();
        aside.push(".abime");
        assert_eq!(std::fs::read_to_string(aside).unwrap(), "{ \"vers");
        drop(s);

        // Une IA restaure la sauvegarde du plantage, pas celle écrite depuis.
        let mut s = EditorState::new(dir.join("assets"), dir.join("mcp.toml")).unwrap();
        s.start_untitled();
        s.create_entity("depuis", [0.0, 0.0]);
        s.autosave_now();
        restore(&mut s).unwrap();
        assert_eq!(names(&mut s), ["ouverte", "suite"]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn stop_forgets_the_undo_steps_of_the_game() {
        let (mut s, dir) = state();
        s.create_entity("balle", [1.0, 2.0]);
        let id = s.selected.unwrap();
        s.play();
        s.execute(Command::SetComponent {
            id,
            name: "Transform".into(),
            value: serde_json::json!({"translation": [9, 9]}),
        });
        s.execute(Command::DeleteEntity { id });
        let script = dir.join("assets/scripts/pendant.luau");
        s.execute(Command::WriteFile {
            path: script.display().to_string(),
            contents: Some(b"-- rien".to_vec()),
        });
        s.stop();
        // Le script écrit pendant la partie existe encore : il reste annulable.
        assert_eq!(s.history.undo_len(), 2);
        s.undo();
        assert!(!script.exists());
        // Puis la création, faite avant la partie.
        s.undo();
        assert!(names(&mut s).is_empty());
        s.redo();
        let e = s.entity(id).unwrap();
        let t = s.engine.world.get::<se_ecs::Transform>(e).unwrap();
        assert_eq!(t.translation, glam::Vec2::new(1.0, 2.0));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn scene_loaded_by_mcp_becomes_the_open_file() {
        let (mut s, dir) = state();
        s.create_entity("village", [0.0, 0.0]);
        s.run_tool(
            "save_scene",
            serde_json::json!({ "path": "scenes/village.sescene" }),
        )
        .unwrap();
        let village = dir.join("assets/scenes/village.sescene");
        assert_eq!(s.scene_path.as_ref(), Some(&village));
        assert!(!s.has_unsaved_changes());

        s.new_scene();
        s.create_entity("donjon", [0.0, 0.0]);
        s.save_scene();
        let dungeon = s.scene_path.clone().unwrap();
        s.run_tool(
            "load_scene",
            serde_json::json!({ "path": "scenes/village.sescene" }),
        )
        .unwrap();
        assert_eq!(s.scene_path.as_ref(), Some(&village));
        assert!(!s.has_unsaved_changes());
        // Ctrl+S écrit dans le village, plus dans le donjon.
        s.create_entity("puits", [0.0, 0.0]);
        s.save_scene();
        let text = std::fs::read_to_string(&dungeon).unwrap();
        assert!(text.contains("donjon") && !text.contains("puits"));

        // Annuler le chargement revient aussi au fichier d'avant.
        s.undo();
        s.undo();
        assert_eq!(names(&mut s), ["donjon"]);
        assert_eq!(s.scene_path.as_ref(), Some(&dungeon));
        s.redo();
        assert_eq!(s.scene_path.as_ref(), Some(&village));

        // Une copie sous un autre nom ne change pas de fichier.
        s.run_tool(
            "save_scene",
            serde_json::json!({ "path": "scenes/copie.sescene" }),
        )
        .unwrap();
        assert_eq!(s.scene_path.as_ref(), Some(&village));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn mcp_scene_tools_while_playing() {
        let (mut s, dir) = state();
        s.create_entity("joueur", [0.0, 0.0]);
        s.save_scene();
        s.play();
        s.create_entity("ennemi apparu", [0.0, 0.0]);
        let err = s
            .run_tool(
                "save_scene",
                serde_json::json!({ "path": "scenes/sans_titre.sescene", "confirm": true }),
            )
            .unwrap_err();
        assert!(err.contains("stop"), "{err}");
        // Changer de scène arrête la partie : Stop ne ramène plus l'ancienne.
        s.run_tool("new_scene", serde_json::json!({ "confirm": true }))
            .unwrap();
        assert_eq!(s.mode(), PlayMode::Edit);
        s.stop();
        assert!(names(&mut s).is_empty());
        assert!(s.scene_path.is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn duplicate_shifts_3d_entities_too() {
        let (mut s, dir) = state();
        s.execute(Command::CreateEntity {
            id: None,
            components: [
                ("Name".to_owned(), serde_json::json!("caisse")),
                (
                    "Transform3d".to_owned(),
                    serde_json::json!({ "translation": [2.0, 0.0, 5.0] }),
                ),
            ]
            .into_iter()
            .collect(),
            scene_order: None,
        })
        .unwrap();
        s.selected = existing_ids(&mut s.engine.world).first().copied();
        s.duplicate_selected();
        let id = s.selected.unwrap();
        let e = s.entity(id).unwrap();
        let t = s.engine.world.get::<se_ecs::Transform3d>(e).unwrap();
        assert_eq!(t.translation, glam::Vec3::new(3.0, 0.0, 5.0));
        assert_eq!(names(&mut s), ["caisse", "caisse 2"]);
        s.selected = None;
        s.duplicate_selected();
        assert_eq!(s.console.back().unwrap().severity, Severity::Warn);
        let _ = std::fs::remove_dir_all(dir);
    }
}
