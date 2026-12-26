//! Phase 217 : le jeu ouvert, monté pour le testeur ([`se_tester`]).
//!
//! Le testeur part du même moteur que l'éditeur ([`crate::state::game_engine`]), de la même
//! scène et des mêmes écrans qu'une partie lancée par « Jouer ». Il joue dans son propre fil et
//! dans ses propres moteurs : la scène ouverte n'est pas touchée, et ses parties enregistrées
//! vont dans un dossier jetable.

use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use client::capture::Capturer;
use client::{game_io, game_ui, race_view};
use se_command::{Command, CommandSource, EntityId, IdAllocator, entity_by_id};
use se_core::Engine;
use se_ecs::resource::Resource;
use se_render::{ScreenshotRequest, TextureFilter};
use se_script_api::creator::PlayerData;
use se_tester::{Defect, Desk, Edit, Options, Painter, Report, State, Workshop, no_report};
use se_ui::{UiFlow, UiInput};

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
                let lost =
                    restore_entities(&mut engine.world, &engine.registry, entities.clone());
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
        entity_by_id(world, id)
            .is_ok_and(|e| name.is_none() || Some(se_tester::game::name_of(world, e).as_str()) == name)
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
                |[x, y, z]| format!("Aucun objet n'est en cause. Endroit : {x:.1}, {y:.1}, {z:.1}."),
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
            Err(e) => format!("{} Ctrl+Z annule. Pas encore vérifié : {e}.{save}", fix.label),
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
