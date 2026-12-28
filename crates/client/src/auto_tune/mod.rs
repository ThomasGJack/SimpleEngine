//! Phase 175 : réglage automatique par la mesure. Chaque réglage du rendu est essayé sur les
//! scènes du jeu et la machine présente ; l'image la plus proche de l'ultra qui tient la cadence
//! demandée est gardée pour cette machine.
//!
//! - [`knobs`] : ce qui peut changer, et ses niveaux ;
//! - [`search`] : la recherche, qui ne connaît que des mesures ;
//! - [`bench`] : les mesures, sur la carte graphique ;
//! - [`store`] : le fichier lisible gardé dans le dossier du joueur ;
//! - [`words`] : les explications.
//!
//! [`AutoTuner`] répond aux demandes d'[`AutoTune`], une petite mesure à la fois : l'interface du
//! programme qui l'héberge continue de répondre. [`Tuned`] garde ce qui a été trouvé ; le rendu
//! l'applique à chaque image, derrière les choix du joueur.

pub mod bench;
pub mod knobs;
pub mod search;
pub mod store;
pub mod words;

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use se_core::Engine;
use se_ecs::prelude::Resource;
use se_ecs::world::World;
use se_ecs::{
    AutoTune, LabelAnchor, RenderInfo, RenderSettings, TuneProgress, TuneRequest, UiLabel, Upscaler,
};
use se_render::{GpuContext, OffscreenRenderer};
use serde_json::{Value, json};

use crate::player_options::PlayerOptions;
use crate::view3d::{SceneModels, has_3d};
use bench::{Bench, Shot, Stage, Times};
use knobs::{Choice, PRESETS, Space};
use search::{Found, Meter, Point, Stopped};
use store::{Entry, Preset, Store};

/// Taille mesurée quand rien n'est à l'écran.
const USUAL_SIZE: (u32, u32) = (1920, 1080);
/// Durée d'une mise à jour après un changement du jeu ou du pilote (s) : elle repart des réglages
/// déjà trouvés.
const REFRESH_SECONDS: f32 = 30.0;
/// Temps pendant lequel le résultat reste affiché.
const NOTE: Duration = Duration::from_secs(12);
/// Scènes réglées quand la demande part d'un menu.
const FROM_MENU: usize = 3;
/// Comparaisons d'images en cours au plus.
const COMPARING: usize = 3;
/// Durée que la préparation des shaders ne fait pas dépasser à une recherche (s) : avec la
/// vérification, elle finit en moins de deux minutes. Une recherche courte double au plus.
const LATEST: f32 = 105.0;

/// Réglages trouvés sur cette machine, relus au lancement.
#[derive(Resource, Debug, Default)]
pub struct Tuned {
    file: Option<PathBuf>,
    store: Store,
    /// Le rendu les applique (l'éditeur ne le fait que pendant un essai).
    pub active: bool,
    /// Empreinte du jeu, calculée une fois par lancement.
    game: Option<String>,
    /// Scènes ouvertes quand la fraîcheur a été vérifiée.
    checked: Option<(u64, String)>,
}

/// Relit les réglages gardés dans `dir` et y gardera les suivants. Renvoie une ligne pour la
/// console si le fichier est illisible.
pub fn set_dir(world: &mut World, dir: &Path, active: bool) -> Option<String> {
    let file = dir.join(store::TUNED_FILE);
    let (store, error) = match Store::load(&file) {
        Ok(store) => (store, None),
        Err(e) => (Store::default(), Some(e)),
    };
    let kept = kept(&store);
    world.insert_resource(Tuned {
        file: Some(file),
        store,
        active,
        ..Tuned::default()
    });
    (world.get_resource_or_insert_with(AutoTune::default)).kept = kept;
    error
}

/// Dernier résultat, à montrer un moment.
#[derive(Resource, Debug)]
struct Note(String, Instant);

/// Ligne à montrer par-dessus le jeu : avancement, puis résultat.
#[must_use]
pub(crate) fn label(world: &World) -> Option<UiLabel> {
    let progress = (world.get_resource::<AutoTune>()?.running.as_ref())
        .map(|p| format!("{} (Échap : arrêter)", p.line()));
    let text = match (progress, world.get_resource::<Note>()) {
        (Some(line), _) => line,
        (None, Some(Note(line, at))) if at.elapsed() < NOTE => line.clone(),
        _ => return None,
    };
    Some(UiLabel {
        text,
        position: [0.0, -300.0],
        size: 22.0,
        role: "réglage".to_owned(),
        anchor: LabelAnchor::Center,
        color: [1.0; 4],
        visible: true,
        player: 0,
        background: true,
        rich: false,
    })
}

/// Scène en cours, telle que le fichier la nomme.
fn scene_name(world: &World) -> String {
    (se_script_api::scene_turn(world).current)
        .or_else(|| world.get_resource::<AutoTune>()?.scene.clone())
        .unwrap_or_else(|| "(scène non enregistrée)".to_owned())
}

/// Réglages trouvés pour la scène en cours, à poser sous ceux du créateur.
pub(crate) fn settings(world: &World) -> Option<&RenderSettings> {
    let tuned = world.get_resource::<Tuned>().filter(|t| t.active)?;
    if tuned.store.scenes.is_empty() {
        return None;
    }
    let entry = tuned.store.entry(&scene_name(world))?;
    Some(&entry.settings)
}

/// Exécute `run` sans les réglages trouvés : l'image du jeu tel qu'il est publié.
pub(crate) fn without<T>(world_of: &mut Engine, run: impl FnOnce(&mut Engine) -> T) -> T {
    let was = (world_of.world.get_resource_mut::<Tuned>())
        .is_some_and(|mut t| std::mem::replace(&mut t.active, false));
    let out = run(world_of);
    if was && let Some(mut tuned) = world_of.world.get_resource_mut::<Tuned>() {
        tuned.active = true;
    }
    out
}

/// Ce que l'outil MCP montre du fichier.
fn kept(store: &Store) -> Option<Value> {
    let scenes: Vec<Value> = (store.scenes.iter()).map(|(n, e)| report(n, e)).collect();
    (!scenes.is_empty()).then(|| json!(scenes))
}

/// Résultat d'une scène.
fn report(scene: &str, e: &Entry) -> Value {
    json!({
        "scene": scene,
        "holds": e.holds,
        "asked_fps": e.fps,
        "fps": (1000.0 / e.ms.max(0.001)).round(),
        "frame_ms": e.ms,
        "gap_to_ultra": e.gap,
        "size": e.size,
        "seconds": e.seconds,
        "tried": e.tried,
        "gpu": e.gpu,
        "why": e.why,
        "presets": e.presets,
        "settings": e.settings,
    })
}

/// Demande de la recherche au rendu.
enum Ask {
    Measure(Vec<Choice>),
    Verify(Choice),
}

type Answer = Result<Vec<Point>, String>;

/// Côté recherche : pose une question, attend la réponse.
struct Remote {
    asks: Sender<Ask>,
    answers: Receiver<Answer>,
    ultra: Point,
    end: Instant,
    /// Voir [`Bench::preparing`] : ce temps ne compte pas, jusqu'à `latest`.
    preparing: Arc<AtomicU64>,
    latest: Instant,
    /// Temps passé et choix mesurés.
    spent: (Duration, usize),
}

impl Remote {
    fn prepared(&self) -> Duration {
        Duration::from_millis(self.preparing.load(Ordering::Relaxed))
    }

    fn ask(&mut self, ask: Ask) -> Result<Vec<Point>, Stopped> {
        let stopped = || Stopped("recherche arrêtée".to_owned());
        self.asks.send(ask).map_err(|_| stopped())?;
        (self.answers.recv().map_err(|_| stopped())?).map_err(Stopped)
    }
}

impl Meter for Remote {
    fn ultra(&self) -> Point {
        self.ultra
    }

    fn measure(&mut self, choices: &[Choice]) -> Result<Vec<Point>, Stopped> {
        let (started, before) = (Instant::now(), self.prepared());
        let points = self.ask(Ask::Measure(choices.to_vec()))?;
        self.spent.0 += (started.elapsed()).saturating_sub(self.prepared() - before);
        self.spent.1 += choices.len();
        Ok(points)
    }

    fn verify(&mut self, choice: &Choice) -> Result<f32, Stopped> {
        let points = self.ask(Ask::Verify(choice.clone()))?;
        (points.first().map(|p| p.ms)).ok_or_else(|| Stopped("vérification vide".to_owned()))
    }

    fn time_for(&self, count: usize) -> bool {
        let each = self.spent.0 / self.spent.1.max(1) as u32;
        let end = (self.end + self.prepared()).min(self.latest);
        Instant::now() + each * count as u32 <= end
    }
}

/// Mesures demandées, vue par vue.
struct Work {
    choices: Vec<Choice>,
    verify: bool,
    /// Prochaine mesure : choix, vue.
    next: (usize, usize),
    shots: Vec<Vec<Shot>>,
    long: Vec<Times>,
}

/// Une scène en cours de réglage.
struct SceneRun {
    name: String,
    /// Monde de la scène, si ce n'est pas celle du programme.
    world: Option<Box<Engine>>,
    space: Arc<Space>,
    bench: Bench,
    asks: Receiver<Ask>,
    answers: Sender<Answer>,
    search: JoinHandle<Result<Found, Stopped>>,
    work: Option<Work>,
    started: Instant,
    tried: usize,
    /// Temps du processeur à la dernière vérification (ms).
    cpu: f32,
}

/// Une demande en cours.
struct Run {
    request: TuneRequest,
    size: (u32, u32),
    /// Scènes restantes ; `None` : celle du programme.
    left: VecDeque<Option<String>>,
    count: usize,
    scene: Option<Box<SceneRun>>,
    done: Vec<Value>,
    /// Lancée toute seule après un changement du jeu ou du pilote.
    refresh: bool,
}

/// Répond aux demandes d'[`AutoTune`] avec son propre moteur de rendu, fermé dès la fin.
pub struct AutoTuner {
    assets: PathBuf,
    drawing: Option<Box<(OffscreenRenderer, SceneModels)>>,
    run: Option<Run>,
    refresh: bool,
}

impl AutoTuner {
    /// Annonce dans `world` que ce programme sait régler, pour les images du dossier `assets`.
    #[must_use]
    pub fn new(world: &mut World, assets: &Path) -> Self {
        (world.get_resource_or_insert_with(AutoTune::default)).hosted = true;
        Self {
            assets: assets.to_path_buf(),
            drawing: None,
            run: None,
            refresh: false,
        }
    }

    /// Y a-t-il quelque chose à faire dans ce monde ?
    #[must_use]
    pub fn called(&self, world: &World) -> bool {
        (world.get_resource::<AutoTune>()).is_some_and(|t| t.stop || t.forget || t.busy())
    }

    /// Une recherche tourne : le jeu attend.
    #[must_use]
    pub fn running(&self) -> bool {
        self.run.is_some()
    }

    /// Relance une courte recherche si le jeu, le pilote ou la taille de l'image ont changé depuis
    /// les réglages gardés pour la scène qui vient de s'ouvrir.
    pub fn refresh_if_old(&mut self, world: &mut World, gpu: &GpuContext, size: (u32, u32)) {
        let turn = se_script_api::scene_turn(world);
        let Some(scene) = turn.current else {
            return;
        };
        let Some(mut tuned) = world.get_resource_mut::<Tuned>() else {
            return;
        };
        let now = (turn.opened, scene.clone());
        if !tuned.active || tuned.checked.as_ref() == Some(&now) {
            return;
        }
        tuned.checked = Some(now);
        let Some(entry) = tuned.store.scenes.get(&scene).cloned() else {
            return;
        };
        let game = tuned
            .game
            .get_or_insert_with(|| store::game_id(&self.assets))
            .clone();
        let gpu = store::gpu_id(gpu);
        if entry.is_current(&gpu, &game, size) || entry.skipped == state_id(&gpu, &game) {
            return;
        }
        let request = TuneRequest {
            fps: entry.fps,
            size: Some(size),
            seconds: REFRESH_SECONDS,
            ..TuneRequest::default()
        };
        let mut tune = world.get_resource_or_insert_with(AutoTune::default);
        self.refresh = tune.ask(request).is_ok();
    }

    /// Avance d'une petite mesure. `size` : taille de l'image du programme. Sans demande, ne coûte
    /// rien.
    pub fn step(&mut self, engine: &mut Engine, size: Option<(u32, u32)>) {
        if !self.called(&engine.world) {
            return;
        }
        let mut tune = (engine.world.get_resource::<AutoTune>())
            .cloned()
            .unwrap_or_default();
        if std::mem::take(&mut tune.forget) {
            tune.kept = None;
            if let Some(mut tuned) = engine.world.get_resource_mut::<Tuned>() {
                tuned.store = Store::default();
                if let Some(file) = &tuned.file
                    && let Err(e) = std::fs::remove_file(file)
                    && e.kind() != std::io::ErrorKind::NotFound
                {
                    tune.report = Some(Err(format!("« {} » : {e}", file.display())));
                }
            }
        }
        if std::mem::take(&mut tune.stop) && tune.busy() {
            tune.wanted = None;
            let skipped = self.refresh || self.run.as_ref().is_some_and(|r| r.refresh);
            if skipped {
                self.note_skipped(&mut engine.world);
            }
            self.finish(&mut tune, Some("réglage arrêté".to_owned()));
        }
        if let Some(request) = tune.wanted.take() {
            let left = match self.scenes(&request.scenes, has_3d(&mut engine.world)) {
                Ok(left) => left,
                Err(e) => {
                    tune.report = Some(Err(e));
                    engine.world.insert_resource(tune);
                    return;
                }
            };
            self.run = Some(Run {
                size: request.size.or(size).unwrap_or(USUAL_SIZE),
                count: left.len(),
                left,
                request,
                scene: None,
                done: Vec::new(),
                refresh: std::mem::take(&mut self.refresh),
            });
            tune.running = Some(TuneProgress::default());
        } else if self.run.is_some() {
            match self.advance(engine) {
                Ok(true) => tune.running = self.progress(),
                Ok(false) => {
                    let line = (self.run.as_ref())
                        .and_then(|r| r.done.last())
                        .map(summary)
                        .unwrap_or_default();
                    engine.world.insert_resource(Note(line, Instant::now()));
                    self.finish(&mut tune, None);
                }
                Err(e) => {
                    let line = format!("Réglage impossible : {e}");
                    engine.world.insert_resource(Note(line, Instant::now()));
                    self.finish(&mut tune, Some(e));
                }
            }
            if let Some(tuned) = engine.world.get_resource::<Tuned>() {
                tune.kept = kept(&tuned.store);
            }
        }
        engine.world.insert_resource(tune);
    }

    /// Scènes à régler ; `here` : celle du programme a des objets 3D.
    fn scenes(&self, asked: &[String], here: bool) -> Result<VecDeque<Option<String>>, String> {
        if asked.is_empty() && here {
            return Ok(VecDeque::from([None]));
        }
        let known = store::scenes_3d(&self.assets);
        if known.is_empty() {
            return Err("aucune scène 3D dans ce jeu : rien à régler".to_owned());
        }
        if asked.is_empty() {
            return Ok(known.into_iter().take(FROM_MENU).map(Some).collect());
        }
        if asked.iter().any(|s| s == "all") {
            return Ok(known.into_iter().map(Some).collect());
        }
        (asked.iter())
            .map(|scene| {
                let short = format!("scenes/{scene}.sescene");
                (known.iter().find(|k| *k == scene || **k == short))
                    .map(|k| Some(k.clone()))
                    .ok_or_else(|| {
                        format!(
                            "scène 3D « {scene} » introuvable ; il y a : {}",
                            known.join(", ")
                        )
                    })
            })
            .collect()
    }

    fn note_skipped(&self, world: &mut World) {
        let scene = scene_name(world);
        let Some(gpu) = (self.drawing.as_ref()).map(|d| store::gpu_id(d.0.gpu())) else {
            return;
        };
        if let Some(mut tuned) = world.get_resource_mut::<Tuned>() {
            let state = state_id(&gpu, tuned.game.as_deref().unwrap_or_default());
            if let Some(entry) = tuned.store.scenes.get_mut(&scene) {
                entry.skipped = state;
            }
            if let Some(file) = &tuned.file
                && let Err(e) = tuned.store.save(file)
            {
                eprintln!("[réglages] {e}");
            }
        }
    }

    /// Ferme le rendu et publie ce qui a été trouvé.
    fn finish(&mut self, tune: &mut AutoTune, stopped: Option<String>) {
        self.drawing = None;
        tune.running = None;
        let done = self.run.take().map(|r| r.done).unwrap_or_default();
        tune.report = Some(match stopped {
            Some(why) if done.is_empty() => Err(why),
            why => Ok(json!({ "scenes": done, "stopped": why })),
        });
    }

    fn progress(&self) -> Option<TuneProgress> {
        let run = self.run.as_ref()?;
        let before = run.count - run.left.len() - usize::from(run.scene.is_some());
        let (part, scene, tried) = run.scene.as_ref().map_or((0.0, "", 0), |s| {
            let part = s.started.elapsed().as_secs_f32() / run.request.seconds;
            (part.min(0.99), s.name.as_str(), s.tried)
        });
        Some(TuneProgress {
            scene: scene.to_owned(),
            done: ((before as f32 + part) / run.count.max(1) as f32).clamp(0.0, 0.99),
            tried,
        })
    }

    /// Fait un pas ; `false` quand toutes les scènes sont faites.
    fn advance(&mut self, engine: &mut Engine) -> Result<bool, String> {
        let Some(run) = self.run.as_mut() else {
            return Ok(false);
        };
        if let Some(scene) = run.scene.as_mut() {
            let Some((renderer, models)) = self.drawing.as_deref_mut() else {
                return Err("rendu fermé pendant la mesure".to_owned());
            };
            if let Some(why) = renderer.gpu().health.lost() {
                return Err(format!("carte graphique perdue pendant la mesure : {why}"));
            }
            if scene.advance(renderer, models, engine)? {
                return Ok(true);
            }
            let Some(scene) = run.scene.take() else {
                return Ok(true);
            };
            let gpu = store::gpu_id(renderer.gpu());
            let (name, entry) = scene.close(run, gpu)?;
            run.done.push(report(&name, &entry));
            keep(&mut engine.world, &self.assets, name, entry);
            return Ok(!run.left.is_empty());
        }
        let Some(next) = run.left.pop_front() else {
            return Ok(false);
        };
        let on_phone = (engine.world.get_resource::<se_platform::Platform>())
            .is_some_and(|p| p.device().mobile);
        if on_phone {
            return Err(
                "sur un téléphone, la qualité s'adapte déjà toute seule pendant la partie".into(),
            );
        }
        // Un rendu neuf par scène : rien de la précédente ne reste en mémoire.
        self.drawing = None;
        let renderer = OffscreenRenderer::new(run.size.0, run.size.1)
            .map_err(|e| format!("mesure impossible : {e}"))?;
        self.drawing = Some(Box::new((renderer, SceneModels::new(self.assets.clone()))));
        if let Some((renderer, models)) = self.drawing.as_deref_mut() {
            let scene = SceneRun::open((renderer, models), engine, &self.assets, run, next)?;
            run.scene = Some(Box::new(scene));
        }
        Ok(true)
    }
}

/// Résultat complet, en clair, une phrase par ligne.
#[must_use]
pub fn lines(report: &Value) -> Vec<String> {
    let mut out = Vec::new();
    for scene in report["scenes"].as_array().into_iter().flatten() {
        let name = scene["scene"].as_str().unwrap_or_default();
        out.push(format!("{} ({name})", summary(scene)));
        let why = scene["why"].as_array().into_iter().flatten();
        out.extend(why.filter_map(Value::as_str).map(|l| format!("- {l}")));
    }
    out
}

/// Résultat d'une scène, en une ligne pour le joueur.
fn summary(report: &Value) -> String {
    let number = |key: &str| report[key].as_f64().unwrap_or(0.0);
    if report["holds"] == json!(true) {
        format!(
            "Graphismes réglés : {:.0} images par seconde tenues",
            number("asked_fps")
        )
    } else {
        format!(
            "Graphismes au plus léger : {:.0} images par seconde sur {:.0} demandées",
            number("fps"),
            number("asked_fps")
        )
    }
}

/// Garde les réglages d'une scène, et les applique.
fn keep(world: &mut World, assets: &Path, name: String, mut entry: Entry) {
    let mut tuned = world.get_resource_or_insert_with(Tuned::default);
    entry.game = (tuned.game)
        .get_or_insert_with(|| store::game_id(assets))
        .clone();
    tuned.store.last = Some(name.clone());
    tuned.store.scenes.insert(name, entry);
    if let Some(file) = &tuned.file
        && let Err(e) = tuned.store.save(file)
    {
        eprintln!("[réglages] {e}");
    }
    // Le réglage demandé remplace ce que le joueur avait choisi à la main.
    if let Some(mut options) = world.get_resource_mut::<PlayerOptions>()
        && let Some(e) = options.leave_graphics_to_tuning()
    {
        eprintln!("[réglages] {e}");
    }
}

/// Carte, pilote, jeu et moteur en un seul texte.
fn state_id(gpu: &str, game: &str) -> String {
    format!("{gpu} / {game} / {}", se_core::ENGINE_VERSION)
}

impl SceneRun {
    fn open(
        (renderer, models): (&mut OffscreenRenderer, &mut SceneModels),
        engine: &mut Engine,
        assets: &Path,
        run: &Run,
        scene: Option<String>,
    ) -> Result<Self, String> {
        let started = Instant::now();
        let current = scene_name(&engine.world);
        let mut world = None;
        let name = scene.unwrap_or_else(|| current.clone());
        let views = if name == current {
            run.request.views.as_slice()
        } else {
            let mut other = Engine::new(20.0).map_err(|e| e.to_string())?;
            other.registry = engine.registry.clone();
            (other.load_scene(assets.join(&name)))
                .map_err(|e| format!("scène « {name} » : {e}"))?;
            world = Some(Box::new(other));
            &[]
        };
        let fitted = (engine.world.get_resource::<RenderInfo>())
            .and_then(|i| i.ray_tracing.get("path_fitted"))
            == Some(&Value::Bool(true));
        let known = (engine.world.get_resource::<Tuned>())
            .and_then(|t| t.store.scenes.get(&name))
            .map(|e| e.settings.clone());
        let mut stage = Stage {
            renderer,
            engine: world.as_deref_mut().unwrap_or(engine),
            models,
        };
        if !has_3d(&mut stage.engine.world) {
            return Err(format!("« {name} » n'a pas d'objet 3D : rien à régler"));
        }
        let (creator, advanced) = stage.creator();
        let scaled = advanced.is_some_and(|a| a.upscaler != Upscaler::Off);
        let space = Arc::new(Space::new(&creator, scaled)?.with_advanced(advanced));
        let mut bench = Bench::new(&mut stage, &space, run.size, views, fitted, false)?;
        let (asks, asked) = channel();
        let (answers, answered) = channel();
        let limit = 1000.0 / run.request.fps;
        bench.hopeless = limit * 2.0;
        let known = known.and_then(|s| space.find(&s));
        let mut remote = Remote {
            asks,
            answers: answered,
            ultra: Point {
                ms: bench.ultra.frame(),
                gap: 0.0,
            },
            end: started + Duration::from_secs_f32(run.request.seconds),
            preparing: bench.preparing.clone(),
            latest: started
                + Duration::from_secs_f32(
                    (run.request.seconds * 2.0)
                        .min(LATEST)
                        .max(run.request.seconds),
                ),
            spent: (Duration::ZERO, 0),
        };
        let own = space.clone();
        let search = std::thread::Builder::new()
            .name("réglage".to_owned())
            .spawn(move || search::search(&own, &mut remote, limit, known))
            .map_err(|e| format!("recherche impossible : {e}"))?;
        Ok(Self {
            name,
            world,
            space,
            bench,
            asks: asked,
            answers,
            search,
            work: None,
            started,
            tried: 0,
            cpu: 0.0,
        })
    }

    /// Fait une mesure ; `false` quand la recherche a fini.
    fn advance(
        &mut self,
        renderer: &mut OffscreenRenderer,
        models: &mut SceneModels,
        engine: &mut Engine,
    ) -> Result<bool, String> {
        let Some(work) = self.work.as_mut() else {
            return Ok(match self.asks.recv_timeout(Duration::from_millis(20)) {
                Ok(ask) => {
                    let (choices, verify) = match ask {
                        Ask::Measure(choices) => (choices, false),
                        Ask::Verify(choice) => (vec![choice], true),
                    };
                    self.work = Some(Work {
                        choices,
                        verify,
                        next: (0, 0),
                        shots: Vec::new(),
                        long: Vec::new(),
                    });
                    true
                }
                Err(RecvTimeoutError::Timeout) => true,
                Err(RecvTimeoutError::Disconnected) => false,
            });
        };
        let mut stage = Stage {
            renderer,
            engine: self.world.as_deref_mut().unwrap_or(engine),
            models,
        };
        let (n, view) = work.next;
        let views = self.bench.views.len();
        if let Some(choice) = work.choices.get(n) {
            if work.verify {
                let times = self.bench.verify(&mut stage, &self.space, choice, view)?;
                work.long.push(times);
            } else {
                // Les comparaisons suivent les mesures sans s'entasser.
                let mut busy: Vec<_> = (work.shots.iter_mut().flatten())
                    .filter(|s| !s.ready())
                    .collect();
                if busy.len() >= COMPARING
                    && let Some(oldest) = busy.first_mut()
                {
                    oldest.wait();
                }
                let shot = self.bench.shoot(&mut stage, &self.space, choice, view)?;
                if view == 0 {
                    work.shots.push(Vec::new());
                    self.tried += 1;
                }
                if let Some(shots) = work.shots.last_mut() {
                    shots.push(shot);
                }
            }
            work.next = if view + 1 < views {
                (n, view + 1)
            } else {
                (n + 1, 0)
            };
            return Ok(true);
        }
        let points = if work.verify {
            self.cpu = work.long.iter().map(|t| t.cpu).fold(0.0, f32::max);
            let ms = work.long.iter().map(|t| t.frame()).fold(0.0, f32::max);
            Ok(vec![Point { ms, gap: 0.0 }])
        } else {
            (work.shots.iter_mut())
                .map(|shots| {
                    let ms = shots.iter().map(|s| s.times.frame()).fold(0.0, f32::max);
                    let gaps: Result<Vec<f32>, String> = shots.iter_mut().map(Shot::gap).collect();
                    let gaps = gaps?;
                    let gap = gaps.iter().sum::<f32>() / gaps.len().max(1) as f32;
                    Ok(Point { ms, gap })
                })
                .collect()
        };
        self.work = None;
        // Une recherche qui a fini n'attend plus rien.
        let _ = self.answers.send(points);
        Ok(true)
    }

    fn close(self, run: &Run, gpu: String) -> Result<(String, Entry), String> {
        let found = (self.search.join())
            .map_err(|_| "la recherche s'est arrêtée sur une erreur interne".to_owned())?
            .map_err(|e| e.0)?;
        let limit = 1000.0 / run.request.fps;
        let presets = PRESETS.iter().zip(&found.presets);
        let entry = Entry {
            fps: run.request.fps,
            size: run.size,
            holds: found.holds,
            ms: found.point.ms,
            gap: found.point.gap,
            seconds: self.started.elapsed().as_secs_f32(),
            tried: found.tried,
            skipped: String::new(),
            gpu,
            engine: se_core::ENGINE_VERSION.to_owned(),
            game: String::new(),
            why: words::explain(&self.space, &found, limit, self.cpu),
            presets: presets
                .map(|((q, _), p)| {
                    (
                        q.name().to_owned(),
                        Preset {
                            ms: p.ms,
                            gap: p.gap,
                        },
                    )
                })
                .collect(),
            settings: self.space.settings(&found.choice),
        };
        Ok((self.name, entry))
    }
}
