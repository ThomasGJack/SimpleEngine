//! Phase 217 : le jeu ouvert, monté pour le testeur ([`se_tester`]).
//!
//! Le testeur part du même moteur que l'éditeur ([`crate::state::game_engine`]), de la même
//! scène et des mêmes écrans qu'une partie lancée par « Jouer ». Il joue dans son propre fil et
//! dans ses propres moteurs : la scène ouverte n'est pas touchée, et ses parties enregistrées
//! vont dans un dossier jetable.

use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use client::capture::Capturer;
use client::{game_io, game_ui, race_view};
use se_command::{Command, CommandSource, EntityId, IdAllocator, entity_by_id};
use se_core::Engine;
use se_ecs::resource::Resource;
use se_ecs::world::World;
use se_mcp::{Permission, ToolContent, ToolDef, ToolHints};
use se_render::{ScreenshotRequest, TextureFilter};
use se_script_api::creator::PlayerData;
use se_tester::{
    Defect, Desk, Edit, HUMAN_NOTE, MAP_FILE, Options, Painter, Player, Report, State, Workshop,
    no_report,
};
use se_ui::{UiFlow, UiInput};
use serde_json::{Map, Value, json};

use crate::state::{
    EditorState, PlayMode, SavedEntity, Severity, game_engine, restore_entities, saved_entities,
};

/// Taille des images de preuve, et de l'écran des menus.
const SCREEN: (u32, u32) = (1280, 720);

/// Un dossier de parties enregistrées par moteur.
static SAVES: AtomicU64 = AtomicU64::new(0);

/// Dossier jetable des parties enregistrées pendant le test, effacé avec le moteur.
#[derive(Resource)]
struct Saves(PathBuf);

impl Drop for Saves {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// D'où viennent les objets du départ.
enum Start {
    /// Scène du disque.
    File,
    /// Scène ouverte dans l'éditeur : ses objets gardent leur numéro.
    Open(Vec<SavedEntity>, Option<IdAllocator>),
}

/// Le jeu à tester, figé au moment du clic.
pub struct GameWorkshop {
    assets: PathBuf,
    /// Contenu de la scène, avec les modifications pas encore enregistrées.
    scene: String,
    scene_path: Option<PathBuf>,
    start: Start,
}

impl Workshop for GameWorkshop {
    fn assets(&self) -> PathBuf {
        self.assets.clone()
    }

    fn scene(&self) -> String {
        shown_path(&self.assets, self.scene_path.as_deref())
    }

    fn engine(&self) -> Result<Engine, String> {
        let profiler = se_debug::ProfilerHandle::default();
        let (mut engine, _) =
            game_engine(&self.assets, &profiler, false).map_err(|e| format!("{e:#}"))?;
        match &self.start {
            Start::File => {
                se_core::load_scene_str(
                    &mut engine.world,
                    &engine.registry,
                    &self.scene,
                    &self.scene(),
                )
                .map_err(|e| e.to_string())?;
                se_command::assign_ids(&mut engine.world, &engine.registry);
            }
            Start::Open(entities, ids) => {
                let lost = restore_entities(&mut engine.world, &engine.registry, entities.clone());
                if let Some(first) = lost.first() {
                    return Err(first.clone());
                }
                if let Some(ids) = ids {
                    engine.world.insert_resource(*ids);
                }
            }
        }
        let dir = std::env::temp_dir().join(format!(
            "simpleengine-testeur-{}-{}",
            std::process::id(),
            SAVES.fetch_add(1, Ordering::Relaxed)
        ));
        engine.world.insert_resource(Saves(dir));
        let _ = game_io::prepare_without_devices(&mut engine.world, &self.assets);
        Ok(engine)
    }

    fn begin(&self, engine: &mut Engine) -> Result<(), String> {
        let world = &mut engine.world;
        if let Some(dir) = world.get_resource::<Saves>().map(|s| s.0.clone()) {
            // Chaque partie commence sans partie enregistrée, comme un nouveau joueur.
            let _ = std::fs::remove_dir_all(&dir);
            world
                .get_resource_or_insert_with(PlayerData::default)
                .set_dir(dir);
        }
        se_script_api::start_scenes(
            world,
            &engine.registry,
            &self.assets,
            self.scene_path.as_deref(),
            Some(self.scene.clone()),
        );
        world.remove_non_send::<UiFlow>();
        let _ = game_ui::load_flow(world, &self.assets, None);
        self.screens(engine);
        Ok(())
    }

    fn scenes(&self, world: &World) -> (u64, bool) {
        let turn = se_script_api::scene_turn(world);
        (turn.opened, turn.current == turn.first)
    }

    fn screens(&self, engine: &mut Engine) {
        let world = &mut engine.world;
        if world.get_non_send::<UiFlow>().is_none() {
            // Jeu de voiture : ses écrans arrivent avec la course.
            if se_race::systems::race_game(world).is_none() {
                return;
            }
            let (loaded, _) = game_ui::load_flow(world, &self.assets, None);
            if !loaded {
                return;
            }
        }
        se_script_api::ui::report_pending(world);
        let Some(mut flow) = world.remove_non_send::<UiFlow>() else {
            return;
        };
        let step = world
            .get_resource::<se_core::FixedStep>()
            .map_or(0.05, |s| s.0);
        flow.advance(step);
        let told = flow.waiting();
        let events = flow
            .frame(&UiInput::default(), game_ui::ui_size(SCREEN))
            .unwrap_or_default();
        world.insert_non_send(flow);
        game_ui::apply_bindings(world, &engine.registry);
        let _ = game_ui::on_events(world, &events);
        se_script_api::ui::report_events(world, events.get(told..).unwrap_or_default());
        let _ = race_view::after_ui(world, &events);
    }

    fn builtin(&self) -> fn(&str) -> bool {
        client::view3d::is_builtin_look
    }

    fn painter(&self) -> Option<Painter> {
        let mut capturer = Capturer::new(self.assets.clone(), TextureFilter::Nearest);
        Some(Box::new(move |engine| {
            capturer.capture(
                engine,
                &ScreenshotRequest {
                    width: SCREEN.0,
                    height: SCREEN.1,
                    center: None,
                    view_height: None,
                    eye: None,
                    look_at: None,
                },
            )
        }))
    }
}

/// Chemin de la scène montré à la personne.
fn shown_path(assets: &Path, scene: Option<&Path>) -> String {
    scene.map_or_else(
        || "(scène non enregistrée)".to_owned(),
        |p| {
            p.strip_prefix(assets)
                .unwrap_or(p)
                .to_string_lossy()
                .replace('\\', "/")
        },
    )
}

impl EditorState {
    /// Le testeur de ce projet, partagé par le panneau et les outils de l'IA.
    pub fn tester(&mut self) -> Desk {
        self.engine
            .world
            .get_resource_or_init::<TesterDesk>()
            .0
            .clone()
    }

    /// Le jeu tel qu'il est maintenant : la scène de départ du projet, avec les modifications en
    /// cours si c'est elle qui est ouverte ; sans projet, la scène ouverte.
    fn game_workshop(&mut self) -> Result<Arc<GameWorkshop>, String> {
        if self.mode() != PlayMode::Edit {
            self.stop();
        }
        let start = self
            .project
            .as_ref()
            .map(crate::project::OpenProject::start_scene)
            .filter(|p| p.is_file() && self.scene_path.as_ref() != Some(p));
        let assets = self.assets_root.clone();
        if let Some(path) = start {
            let scene = std::fs::read_to_string(&path)
                .map_err(|e| format!("scène « {} » illisible : {e}", path.display()))?;
            return Ok(Arc::new(GameWorkshop {
                assets,
                scene,
                scene_path: Some(path),
                start: Start::File,
            }));
        }
        let engine = &mut self.engine;
        se_command::assign_ids(&mut engine.world, &engine.registry);
        let scene = se_core::scene_to_string(&mut engine.world, &engine.registry)
            .map_err(|e| e.to_string())?;
        let ids = engine.world.get_resource::<IdAllocator>().copied();
        let (entities, lost) = saved_entities(&mut engine.world, &engine.registry);
        if let Some(first) = lost.first() {
            return Err(first.clone());
        }
        Ok(Arc::new(GameWorkshop {
            assets,
            scene,
            scene_path: self.scene_path.clone(),
            start: Start::Open(entities, ids),
        }))
    }

    /// « Tester mon jeu » : l'IA joue seule, en arrière-plan.
    ///
    /// # Errors
    /// Un test est déjà en cours, ou scène illisible.
    pub fn test_my_game(&mut self, options: Options) -> Result<(), String> {
        let workshop = self.game_workshop()?;
        let game = self
            .project
            .as_ref()
            .map_or_else(|| "Mon jeu".to_owned(), |p| p.settings.name.clone());
        self.tester().start(workshop, game, options)
    }

    /// Cet objet est toujours celui du rapport : les numéros changent d'une ouverture à l'autre
    /// quand des objets ont été supprimés.
    fn is_still(&mut self, id: EntityId, name: Option<&str>) -> bool {
        let world = &mut self.engine.world;
        entity_by_id(world, id).is_ok_and(|e| {
            name.is_none() || Some(se_tester::game::name_of(world, e).as_str()) == name
        })
    }

    fn tester_defect(&mut self, number: usize) -> Result<(Arc<Report>, Defect), String> {
        let assets = self.assets_root.clone();
        let report = self.tester().report(&assets).ok_or_else(no_report)?;
        let defect = report.defect(number).map_err(|e| e.to_string())?.clone();
        Ok((report, defect))
    }

    /// « Me montrer » : l'objet en cause est sélectionné et cadré. Rend ce qui est montré.
    ///
    /// # Errors
    /// Pas de rapport, ou numéro inconnu.
    pub fn show_defect(&mut self, number: usize) -> Result<String, String> {
        let (report, defect) = self.tester_defect(number)?;
        let here = shown_path(&self.assets_root, self.scene_path.as_deref());
        if here != report.scene {
            return Ok(format!(
                "Ce défaut est dans la scène « {} » : ouvrez-la pour voir l'objet. La partie et \
                 l'image restent dans le rapport.",
                report.scene
            ));
        }
        let object = defect
            .entity
            .map(EntityId)
            .filter(|id| self.is_still(*id, defect.entity_name.as_deref()));
        let Some(id) = object else {
            return Ok(defect.place.map_or_else(
                || "Aucun objet n'est en cause : voir l'image et la partie.".to_owned(),
                |[x, y, z]| {
                    format!("Aucun objet n'est en cause. Endroit : {x:.1}, {y:.1}, {z:.1}.")
                },
            ));
        };
        self.selected = Some(id);
        self.focus_request = Some(Some(id));
        Ok(format!(
            "Objet « {} » sélectionné et cadré.",
            defect.entity_name.as_deref().unwrap_or("sans nom")
        ))
    }

    /// « Corriger » : applique la correction proposée, en une seule étape annulable, puis la même
    /// partie est rejouée pour vérifier. Sans correction toute prête, rend la demande à donner à
    /// une IA.
    ///
    /// # Errors
    /// Numéro inconnu, autre scène ouverte, ou modification refusée (rien n'est changé).
    pub fn fix_defect(&mut self, number: usize) -> Result<String, String> {
        let (report, defect) = self.tester_defect(number)?;
        let Some(fix) = &defect.fix else {
            return Ok(format!(
                "Pas de correction toute prête. Demande à donner à votre IA :\n{}",
                defect.request
            ));
        };
        if self.mode() != PlayMode::Edit {
            self.stop();
        }
        let here = shown_path(&self.assets_root, self.scene_path.as_deref());
        let mut commands = Vec::new();
        let mut scene_changed = false;
        for edit in &fix.edits {
            commands.push(match edit {
                Edit::Component {
                    entity,
                    component,
                    value,
                } => {
                    if here != report.scene {
                        return Err(format!(
                            "la correction change la scène « {} » : ouvrez-la d'abord (scène \
                             ouverte : « {here} »)",
                            report.scene
                        ));
                    }
                    if defect.entity == Some(*entity)
                        && !self.is_still(EntityId(*entity), defect.entity_name.as_deref())
                    {
                        return Err(format!(
                            "l'objet {entity} n'est plus « {} » : le jeu a changé depuis le \
                             test, relancer tester_play",
                            defect.entity_name.as_deref().unwrap_or("?")
                        ));
                    }
                    scene_changed = true;
                    Command::SetComponent {
                        id: EntityId(*entity),
                        name: component.clone(),
                        value: value.clone(),
                    }
                }
                Edit::Text { file, from, to } => {
                    if !Path::new(file)
                        .components()
                        .all(|c| matches!(c, Component::Normal(_)))
                    {
                        return Err(format!("chemin « {file} » refusé : hors du projet"));
                    }
                    let path = self.assets_root.join(file);
                    let text = std::fs::read_to_string(&path)
                        .map_err(|e| format!("« {file} » illisible : {e}"))?;
                    if !text.contains(from.as_str()) {
                        return Err(format!(
                            "« {file} » ne contient plus « {from} » : le jeu a changé depuis le \
                             test, relancer tester_play"
                        ));
                    }
                    Command::WriteFile {
                        path: path.to_string_lossy().into_owned(),
                        contents: Some(text.replace(from.as_str(), to).into_bytes()),
                    }
                }
            });
        }
        self.history
            .execute(
                &mut self.engine.world,
                &self.engine.registry,
                CommandSource::Editor,
                Command::Batch {
                    label: fix.label.clone(),
                    commands,
                },
            )
            .map_err(|e| e.to_string())?;
        self.say(Severity::Info, format!("testeur : {}", fix.label));
        let assets = self.assets_root.clone();
        self.tester()
            .mark(&assets, number, State::Changed)
            .map_err(|e| e.to_string())?;
        let save = if scene_changed {
            " Pensez à enregistrer la scène."
        } else {
            ""
        };
        Ok(match self.check_defect(number) {
            Ok(()) => format!(
                "{} Ctrl+Z annule. La même partie est rejouée pour vérifier.{save}",
                fix.label
            ),
            Err(e) => format!(
                "{} Ctrl+Z annule. Pas encore vérifié : {e}.{save}",
                fix.label
            ),
        })
    }

    /// Rejoue la partie d'un défaut dans le jeu d'aujourd'hui, et note s'il est corrigé.
    ///
    /// # Errors
    /// Pas de rapport, numéro inconnu, ou test déjà en cours.
    pub fn check_defect(&mut self, number: usize) -> Result<(), String> {
        self.tester_defect(number)?;
        let workshop = self.game_workshop()?;
        self.tester().recheck(workshop, number)
    }
}

/// Le testeur, gardé avec le moteur de l'éditeur.
#[derive(Resource, Clone, Default)]
struct TesterDesk(Desk);

/// Durée d'un test demandé par une IA, en minutes.
const MINUTES: (f64, f64) = (0.1, 120.0);

fn object(properties: Value, required: &[&str]) -> Value {
    json!({ "type": "object", "properties": properties, "required": required })
}

fn numbered() -> Value {
    object(
        json!({ "defect": { "type": "integer", "minimum": 1 } }),
        &["defect"],
    )
}

/// Outils du testeur pour l'IA.
pub(crate) fn tool_defs() -> Vec<ToolDef> {
    vec![
        ToolDef {
            name: "tester_play",
            description: "« Joue à mon jeu et dis-moi ce qui ne va pas » : lance le testeur, qui joue seul au jeu ouvert avec les touches d'un joueur, sans image, plusieurs parties à la fois, et cherche plantages, trous dans le décor, pièges, objectifs impossibles, erreurs de script, ralentissements, sons et images absents, textes coupés, difficulté trop brutale. Rend la main tout de suite ; suivre avec tester_status, puis lire tester_report. Le jeu n'est jamais modifié ; le rapport précédent est remplacé. `minutes` : temps de recherche au plus (10 d'office ; il s'arrête avant s'il ne trouve plus rien). `players` : caractères (curious, rushed, clumsy, breaker, quest ; tous d'office). `games` : parties côte à côte.",
            schema: object(
                json!({
                    "minutes": { "type": "number", "minimum": MINUTES.0, "maximum": MINUTES.1 },
                    "players": {
                        "type": "array",
                        "items": { "type": "string", "enum": ["curious", "rushed", "clumsy", "breaker", "quest"] }
                    },
                    "games": { "type": "integer", "minimum": 1, "maximum": 32 }
                }),
                &[],
            ),
            permission: Permission::Run,
            hints: ToolHints::DESTROY,
        },
        ToolDef {
            name: "tester_status",
            description: "Où en est le testeur : étape, avancement, durée de jeu simulée, parties jouées, zones visitées, soupçons pas encore prouvés. Dit aussi si un rapport est prêt.",
            schema: object(json!({}), &[]),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "tester_stop",
            description: "Arrête la recherche du testeur : ce qu'il a déjà vu est vérifié, puis le rapport est écrit.",
            schema: object(json!({}), &[]),
            permission: Permission::Run,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "tester_report",
            description: "Dernier rapport du testeur : défauts du plus grave au plus léger (ce qui arrive, cause probable, objet, endroit, joueur, partie `.sesession` qui le prouve, correction proposée), chiffres de la recherche et image de la carte (zones visitées, morts, défauts). Le testeur ne juge pas si le jeu est amusant : le redire à la personne. Suite : tester_show, tester_fix.",
            schema: object(json!({}), &[]),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "tester_show",
            description: "Montre le défaut numéro `defect` à la personne : sélectionne et cadre l'objet en cause dans l'éditeur, et rend l'image prise au moment du défaut, les gestes qui y mènent et la demande de correction.",
            schema: numbered(),
            permission: Permission::Read,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "tester_fix",
            description: "Applique la correction toute prête du défaut numéro `defect` (annulable), puis rejoue la même partie pour vérifier : lire l'état avec tester_report. Seulement si la personne a accepté. Sans correction toute prête, rend la demande à traiter : corriger avec les autres outils, puis tester_check.",
            schema: numbered(),
            permission: Permission::Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "tester_check",
            description: "Après une correction, rejoue la partie du défaut numéro `defect` dans le jeu d'aujourd'hui et note s'il est corrigé ou toujours là (lire `state` dans tester_report). Rend la main tout de suite.",
            schema: numbered(),
            permission: Permission::Run,
            hints: ToolHints::CHANGE,
        },
    ]
}

/// Réglages demandés par une IA.
fn options(args: &Map<String, Value>) -> Result<Options, String> {
    let mut options = Options::default();
    if let Some(minutes) = args.get("minutes").and_then(Value::as_f64) {
        if !(MINUTES.0..=MINUTES.1).contains(&minutes) {
            return Err(format!(
                "« minutes » = {minutes} hors limites ({} à {})",
                MINUTES.0, MINUTES.1
            ));
        }
        options.budget = Duration::from_secs_f64(minutes * 60.0);
    }
    if let Some(games) = args.get("games").and_then(Value::as_u64) {
        options.games = usize::try_from(games).unwrap_or(usize::MAX);
    }
    for name in args
        .get("players")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let name = name.as_str().unwrap_or_default();
        options.players.push(Player::from_name(name).ok_or_else(|| {
            format!("joueur « {name} » inconnu ; joueurs : curious, rushed, clumsy, breaker, quest")
        })?);
    }
    Ok(options)
}

fn picture(folder: &Path, name: &str) -> Option<ToolContent> {
    std::fs::read(folder.join(name)).ok().map(ToolContent::Png)
}

impl EditorState {
    /// Traite un outil `tester_…`.
    pub(crate) fn tester_tool(
        &mut self,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Result<Vec<ToolContent>, String> {
        let text = |t: String| Ok(vec![ToolContent::Text(t)]);
        let assets = self.assets_root.clone();
        let folder = Report::folder(&assets);
        let number = || {
            args.get("defect")
                .and_then(Value::as_u64)
                .and_then(|n| usize::try_from(n).ok())
                .ok_or_else(|| "argument « defect » requis : numéro du défaut".to_owned())
        };
        match tool {
            "tester_play" => {
                let options = options(args)?;
                let minutes = options.budget.as_secs_f64() / 60.0;
                self.test_my_game(options)?;
                text(format!(
                    "le testeur joue ({minutes:.1} minutes au plus) : suivre avec tester_status, \
                     puis lire tester_report"
                ))
            }
            "tester_status" => {
                let progress = self.tester().progress(&assets);
                Ok(vec![ToolContent::Json(json!({
                    "running": progress.running.as_ref().map(|(status, _)| status),
                    "seconds": progress.running.as_ref().map(|(_, d)| d.as_secs()),
                    "report": progress.report.map(|r| r.headline()),
                    "error": progress.error,
                }))])
            }
            "tester_stop" => text(if self.tester().stop() {
                "recherche arrêtée : le rapport arrive après la vérification des défauts".to_owned()
            } else {
                "aucun test en cours".to_owned()
            }),
            "tester_report" => {
                let progress = self.tester().progress(&assets);
                let report = progress.report.ok_or_else(|| {
                    progress.error.unwrap_or_else(|| {
                        if progress.running.is_some() {
                            "le testeur joue encore : suivre avec tester_status".to_owned()
                        } else {
                            no_report()
                        }
                    })
                })?;
                let mut out = vec![
                    ToolContent::Text(report.text()),
                    ToolContent::Json(summary(&report, &folder)),
                ];
                out.extend(picture(&folder, MAP_FILE));
                Ok(out)
            }
            "tester_show" => {
                let number = number()?;
                let (_, defect) = self.tester_defect(number)?;
                let shown = self.show_defect(number)?;
                let mut out = vec![
                    ToolContent::Text(format!(
                        "{} : {}\n{shown}\n{}",
                        defect.title, defect.what, defect.request
                    )),
                    ToolContent::Json(json!({
                        "gestures": defect.gestures,
                        "session": folder.join(&defect.session).display().to_string(),
                    })),
                ];
                out.extend(defect.picture.and_then(|p| picture(&folder, &p)));
                Ok(out)
            }
            "tester_fix" => {
                let number = number()?;
                self.fix_defect(number).and_then(text)
            }
            "tester_check" => {
                let number = number()?;
                self.check_defect(number)?;
                text(format!(
                    "la partie du défaut {number} est rejouée : lire son état avec tester_report"
                ))
            }
            other => Err(format!("outil « {other} » inconnu du testeur")),
        }
    }
}

/// Le rapport pour une IA, sans les gestes (tester_show les donne) ni chaque zone (la carte).
fn summary(report: &Report, folder: &Path) -> Value {
    let defects: Vec<Value> = report
        .defects
        .iter()
        .map(|d| {
            json!({
                "defect": d.number,
                "kind": d.kind,
                "severity": d.severity,
                "what": d.what,
                "cause": d.cause,
                "place": d.place,
                "entity": d.entity,
                "entity_name": d.entity_name,
                "player": d.player.label(),
                "at_seconds": d.at,
                "session": folder.join(&d.session).display().to_string(),
                "replays_identically": d.replays,
                "fix": d.fix.as_ref().map(|f| &f.label),
                "state": d.state,
            })
        })
        .collect();
    json!({
        "game": report.game,
        "scene": report.scene,
        "defects": defects,
        "search_seconds": report.seconds,
        "played_seconds": report.played,
        "times_real_speed": report.speed().round(),
        "games": report.games,
        "side_by_side": report.side_by_side,
        "zones_visited": report.zones.len(),
        "deaths": report.deaths,
        "dropped_suspicions": report.dropped,
        "limits": report.limits,
        "note": HUMAN_NOTE,
    })
}
