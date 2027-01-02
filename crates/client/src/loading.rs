//! Écran de chargement du jeu (phase 180) : au lancement, au changement de scène, à l'entrée
//! sur un serveur et sur demande d'un script.
//!
//! Le travail est fait par d'autres fils ([`Warmup`], [`Preload`], téléchargement) ; ici, on le
//! compte dans [`Loading`], on montre l'écran et on répond au joueur. La fenêtre reste vivante :
//! rien n'est attendu.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use glam::Vec2;
use se_access::{ReaderAction, ReaderActions};
use se_assets::{AssetEvent, AssetStreamer, DownloadProgress, SyncReport};
use se_audio::{AudioEngine, DecodedSound};
use se_core::Engine;
use se_ecs::world::World;
use se_i18n::{Translator, engine_translator};
use se_input::{Gamepads, InputState};
use se_loading::{
    Answer, CONFIG_FILE, Failure, FailureKind, Loading, LoadingConfig, LoadingLook, LoadingOrder,
    LoadingOrders, LoadingView, OnMissing, StepState, TIMINGS_FILE, Timings, Unit, steps,
};
use se_render::{Camera2d, Sprite, WindowRenderer};
use se_script::{ScriptHost, ScriptI18n};
use se_ui::UiInput;
use winit::event::{ElementState, MouseButton, TouchPhase, WindowEvent};
use winit::window::Window;

use crate::preload::{Decoded, Kind, Preload};
use crate::view::{SceneTextures, load_image};
use crate::view2d::Scene2d;
use crate::view3d::{self, SceneModels};
use crate::warmup::Warmup;

/// Un changement de scène plus court ne montre pas d'écran : il ne ferait que clignoter.
const NOT_WORTH: f64 = 0.25;
/// Au-delà de cette durée la dernière fois, l'écran s'ouvre tout de suite.
const SURELY_LONG: f64 = 0.6;
/// Temps donné à l'envoi des images au GPU entre deux images de l'écran.
const SLICE: Duration = Duration::from_millis(6);
/// Temps entre deux images de l'écran.
const FRAME: Duration = Duration::from_millis(15);
/// Une étape du jeu qui ne bouge plus depuis ce temps est dite bloquée (s).
const STUCK_AFTER: f64 = 60.0;
/// Un téléchargement muet depuis ce temps est dit coupé.
const SILENCE: Duration = Duration::from_secs(10);

/// Ce que l'écran prépare, et où il se dessine.
pub(crate) struct Stage<'a> {
    pub engine: &'a mut Engine,
    pub renderer: &'a mut WindowRenderer,
    pub models: &'a mut SceneModels,
    pub textures: &'a mut SceneTextures,
    pub lit2d: &'a mut Option<(se_render2d::Renderer2d, Scene2d)>,
    pub streamer: Option<&'a AssetStreamer>,
    pub reader: Option<(&'a mut crate::reader::ScreenReader, &'a Window)>,
    /// Le jeu est en pause : il ne tourne pas derrière l'écran.
    pub paused: bool,
}

/// Ce que le jeu fait après une image de l'écran.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Turn {
    /// L'écran cache le jeu.
    Wait,
    /// Le jeu se montre (l'écran peut encore disparaître par-dessus).
    Play,
    /// Le joueur a choisi « Réessayer » pour la connexion au serveur.
    Reconnect,
    /// Il revient au menu.
    Menu,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Idle,
    /// Des étapes restent.
    Loading,
    /// Tout est prêt : durée minimale, ou appui attendu.
    Ready,
}

/// Téléchargement initial des assets.
struct Download {
    address: String,
    /// Des octets sont arrivés : une erreur est une coupure, pas un serveur absent.
    started: bool,
    last_news: Instant,
}

/// Écran de chargement d'une fenêtre.
pub(crate) struct LoadingScreen {
    config: LoadingConfig,
    /// Dates de `loading.toml` et de l'écran du projet, à leur dernière lecture.
    written: Option<[Option<std::time::SystemTime>; 2]>,
    /// Nom du jeu.
    name: String,
    view: Option<LoadingView>,
    assets: PathBuf,
    tr: Translator,
    /// Langue du joueur déjà donnée à `tr`.
    language: Option<u64>,
    input: InputState,
    gamepads: Gamepads,
    pointer: Option<Vec2>,
    pointer_moved: bool,
    click: bool,
    timings: Timings,
    /// Ce programme-ci, à cette version : la carte graphique garde ses shaders d'une fois à l'autre.
    stamp: String,
    file: Option<PathBuf>,
    /// Essai borné (`--seconds`, `--ticks`) : personne ne répondra à l'écran.
    automatic: bool,
    state: State,
    /// Dernier passage, et dernière image dessinée.
    last: Instant,
    drawn: Option<Instant>,
    /// Dernière image réellement montrée, et plus long temps entre deux.
    painted: Option<Instant>,
    longest: Longest,
    /// `SE_LOADING_HIDDEN=1` : même travail sans l'écran, pour mesurer ce qu'il coûte.
    hidden: bool,
    /// Secondes réelles depuis le début de ce chargement.
    since_begin: f64,
    download: Option<Download>,
    preload: Option<Preload>,
    preloaded: bool,
    warmup: Warmup,
    /// Le joueur joue sans les fichiers absents.
    accepted: bool,
    /// Un script a demandé l'écran.
    held: bool,
    /// Dernière demande d'un script, ou dernière étape du moteur encore en cours (s de ce
    /// chargement).
    heard: f64,
    /// Le jeu tourne derrière l'écran jusqu'à ce tick, pour que les scripts annoncent leurs
    /// étapes.
    ticks_until: u64,
    /// En pause avant ce tick : les scripts ne diront rien, l'écran n'attend que ses étapes.
    frozen: bool,
    /// L'étape de connexion est comptée par la partie en ligne.
    online: bool,
    /// Des mods du serveur se téléchargent avant de s'y connecter.
    mods: bool,
    /// Scènes ouvertes au dernier passage.
    opened: u64,
    music: Option<Option<PathBuf>>,
    /// Sons décodés, à donner au moteur audio.
    pub sounds: Vec<DecodedSound>,
    /// Assets reçus, à donner aux captures de l'IA.
    pub synced: Vec<SyncReport>,
    pub messages: Vec<String>,
}

impl LoadingScreen {
    /// Écran du jeu `name`. `user_dir` : dossier du joueur, où les durées sont gardées.
    ///
    /// # Errors
    /// Textes du moteur illisibles.
    pub fn new(world: &World, assets: &Path, name: &str, user_dir: Option<&Path>) -> Result<Self> {
        let mut messages = Vec::new();
        let file = user_dir.map(|d| d.join(TIMINGS_FILE));
        let now = Instant::now();
        let mut out = Self {
            name: name.to_owned(),
            view: None,
            assets: assets.to_path_buf(),
            tr: engine_translator("fr")?,
            language: None,
            input: crate::game_ui::menu_input(&mut messages),
            gamepads: Gamepads::new(),
            pointer: None,
            pointer_moved: false,
            click: false,
            timings: file.as_deref().map(Timings::load).unwrap_or_default(),
            stamp: program_stamp(),
            file,
            automatic: false,
            state: State::Idle,
            last: now,
            drawn: None,
            painted: None,
            longest: Default::default(),
            hidden: std::env::var_os("SE_LOADING_HIDDEN").is_some(),
            since_begin: 0.0,
            download: None,
            preload: None,
            preloaded: true,
            warmup: Warmup::default(),
            accepted: false,
            held: false,
            heard: 0.0,
            ticks_until: 0,
            frozen: false,
            online: false,
            mods: false,
            opened: se_script_api::scene_turn(world).opened,
            music: None,
            sounds: Vec::new(),
            synced: Vec::new(),
            config: LoadingConfig::default(),
            written: None,
            messages,
        };
        out.speak(world);
        out.read_config();
        Ok(out)
    }

    /// Relit les réglages s'ils ont changé (éditeur, IA) et refait l'écran.
    fn read_config(&mut self) {
        let written = [
            self.assets.join(CONFIG_FILE),
            self.assets.join("ui/loading.seui"),
        ]
        .map(|path| crate::view::modified_time(&path));
        if self.written == Some(written) {
            return;
        }
        self.written = Some(written);
        self.config = LoadingConfig::load(&self.assets).unwrap_or_else(|e| {
            self.messages
                .push(format!("{e} ; réglages du moteur utilisés"));
            LoadingConfig::default()
        });
        self.build_view();
    }

    fn build_view(&mut self) {
        let view = crate::hud::project_font(&self.assets).and_then(|font| {
            Ok(LoadingView::new(
                &self.assets,
                font,
                &self.config,
                &self.name,
                &self.tr,
            )?)
        });
        self.view = match view {
            Ok((view, messages)) => {
                self.messages.extend(messages);
                Some(view)
            }
            Err(e) => {
                self.messages.push(format!("écran de chargement : {e:#}"));
                None
            }
        };
    }

    /// Personne n'est devant l'écran : ne rien demander.
    pub fn automatic(mut self, yes: bool) -> Self {
        self.automatic = yes;
        self
    }

    /// Langue du joueur : traductions du projet, complétées par celles du moteur.
    fn speak(&mut self, world: &World) {
        let project = world.get_resource::<ScriptI18n>().map(|t| &t.0);
        let revision = project.map(Translator::revision);
        if self.language.is_some() && revision == self.language {
            return;
        }
        self.language = Some(revision.unwrap_or_default());
        match translator(world) {
            Ok(tr) => {
                self.tr = tr;
                if self.view.is_some() {
                    self.build_view();
                }
            }
            Err(e) => self.messages.push(format!("écran de chargement : {e:#}")),
        }
    }

    /// L'écran cache le jeu : la partie attend.
    pub fn covering(&self) -> bool {
        self.state != State::Idle
    }

    /// Une musique doit être jouée, ou rendue au jeu.
    pub fn needs_audio(&self) -> bool {
        (self.covering() && self.config.music.is_some() && self.music.is_none())
            || (!self.covering() && self.music.is_some())
    }

    /// Le lancement commence. `download` : adresse du serveur d'assets à attendre.
    pub fn launch(&mut self, engine: &mut Engine, scene: &str, download: Option<String>) {
        self.download = download.map(|address| Download {
            address,
            started: false,
            last_news: Instant::now(),
        });
        self.begin(engine, &format!("launch:{scene}"), steps::SCENE);
        self.show_now(&mut engine.world);
    }

    /// Entrée sur le serveur `address` ; `mods` : ses mods sont à télécharger d'abord.
    pub fn join(&mut self, engine: &mut Engine, address: &str, mods: bool) {
        self.online = true;
        self.mods = mods;
        let key = format!("online:{address}");
        self.begin(engine, &key, "");
        self.show_now(&mut engine.world);
        if let Some(mut loading) = engine.world.get_resource_mut::<Loading>() {
            loading.start(if mods {
                steps::DOWNLOAD
            } else {
                steps::CONNECT
            });
        }
    }

    /// Le monde du serveur est encore attendu.
    pub fn is_joining(&self) -> bool {
        self.online
    }

    /// Avancement de la connexion ; `None` quand le monde du serveur est là.
    pub fn online(&mut self, world: &mut World, state: Online) {
        let Some(mut loading) = world.get_resource_mut::<Loading>() else {
            return;
        };
        match state {
            Online::Downloading(bytes) => {
                loading.start(steps::DOWNLOAD);
                if let Some((done, total)) = bytes {
                    // Le téléchargement coupé a repris seul.
                    loading.resume();
                    let total = Some(total as f64);
                    loading.count(steps::DOWNLOAD, Unit::Bytes, done as f64, total);
                }
            }
            Online::Connecting => {
                if self.mods {
                    loading.finish(steps::DOWNLOAD);
                }
                loading.start(steps::CONNECT);
            }
            Online::Receiving => {
                // La réponse est arrivée après le message « serveur injoignable ».
                loading.resume();
                loading.finish(steps::CONNECT);
                loading.start(steps::SCENE);
            }
            Online::Here => {
                loading.finish(steps::CONNECT);
                loading.finish(steps::SCENE);
                self.online = false;
            }
            Online::Failed(failure) => loading.fail(failure),
        }
    }

    /// Commence un chargement ; `ready` : étape déjà faite.
    fn begin(&mut self, engine: &mut Engine, key: &str, ready: &str) {
        let world = &mut engine.world;
        self.speak(world);
        self.read_config();
        let guide = self.timings.guide(key, &self.stamp);
        let mut planned: Vec<&str> = Vec::new();
        if self.online {
            planned.extend(self.mods.then_some(steps::DOWNLOAD));
            planned.extend([steps::CONNECT, steps::SCENE]);
        }
        if self.download.is_some() {
            planned.push(steps::DOWNLOAD);
        }
        if ready == steps::SCENE {
            planned.push(steps::SCENE);
        }
        let mut loading = Loading::begin(key, guide, &planned);
        if !ready.is_empty() {
            loading.finish(ready);
        }
        // Étapes que les scripts ont annoncées la dernière fois : la barre les attend déjà.
        for step in &self.config.steps {
            let known = self.timings.last(key);
            if known.is_some_and(|t| t.steps.contains_key(&step.id)) {
                loading.custom(&step.id, Some(&step.text));
            }
        }
        world.insert_resource(loading);
        world.insert_resource(LoadingLook {
            config: self.config.clone(),
            name: self.name.clone(),
        });
        self.state = State::Loading;
        self.last = Instant::now();
        self.drawn = None;
        (self.painted, self.longest) = Default::default();
        self.since_begin = 0.0;
        self.heard = 0.0;
        self.accepted = false;
        self.preload = None;
        self.preloaded = false;
        // Un tick derrière l'écran : les scripts de la scène annoncent leurs étapes.
        self.ticks_until = if world.get_non_send::<ScriptHost>().is_some() {
            engine.tick_count() + 1
        } else {
            0
        };
    }

    /// Les étapes de la scène de `world` : ce qu'elle montre et joue.
    fn prepare_scene(&mut self, stage: &mut Stage<'_>, loading: &mut Loading) {
        self.preloaded = true;
        stage.models.recount();
        self.warmup.next_scene();
        let world = &mut stage.engine.world;
        let is_3d = view3d::has_3d(world);
        if is_3d {
            for step in [steps::ENGINE, steps::MODELS, steps::SHADERS, steps::PREPARE] {
                loading.redo(step);
            }
        }
        let textures = &*stage.textures;
        let preload = Preload::begin(world, &self.assets, |n| textures.path_of(n), !is_3d);
        self.follow_preload(preload, loading);
        if !is_3d && stage.lit2d.is_none() && crate::view2d::has_advanced_2d(world) {
            let filter = stage.renderer.sprites().default_filter();
            let mut r2d =
                se_render2d::Renderer2d::new(stage.renderer.gpu(), stage.renderer.format());
            r2d.set_default_filter(filter);
            *stage.lit2d = Some((r2d, Scene2d::new(self.assets.clone())));
        }
    }

    fn follow_preload(&mut self, preload: Preload, loading: &mut Loading) {
        for step in [steps::TEXTURES, steps::SOUNDS] {
            if preload.count(step).1 > 0 {
                loading.redo(step);
                loading.start(step);
            }
        }
        self.preload = Some(preload);
    }

    /// Entre deux images du jeu : la scène a changé, ou un script demande l'écran.
    pub fn watch(&mut self, engine: &mut Engine) {
        let turn = se_script_api::scene_turn(&engine.world);
        if turn.opened != self.opened {
            self.opened = turn.opened;
            if self.config.on_scene_change {
                let scene = turn.current.unwrap_or_default();
                self.begin(engine, &format!("scene:{scene}"), steps::SCENE);
                let expected = engine
                    .world
                    .get_resource::<Loading>()
                    .filter(|l| self.timings.last(l.key()).is_some())
                    .map_or(0.0, Loading::expected);
                if expected >= SURELY_LONG || self.stays() {
                    self.show_now(&mut engine.world);
                }
                return;
            }
        }
        let asked = engine
            .world
            .get_resource::<LoadingOrders>()
            .is_some_and(|o| {
                o.0.iter()
                    .any(|o| matches!(o, LoadingOrder::Show | LoadingOrder::Step { .. }))
            });
        if asked && !self.covering() {
            let scene = turn.current.unwrap_or_default();
            self.begin(engine, &format!("script:{scene}"), "");
            // Rien d'autre à préparer que ce que le script annonce.
            self.preloaded = true;
            self.show_now(&mut engine.world);
        }
    }

    /// L'écran a une durée ou un bouton : il se montre même si tout est prêt.
    fn stays(&self) -> bool {
        self.config.min_seconds > 0.0 || (self.config.press_to_play && !self.automatic)
    }

    fn show_now(&mut self, world: &mut World) {
        if self.hidden {
            return;
        }
        let fade = self.drawn.is_some();
        let Some(view) = &mut self.view else {
            return;
        };
        let done = view
            .set_accessibility(&crate::accessibility::current(world))
            .and_then(|()| view.open(fade));
        if let Err(e) = done {
            self.messages.push(format!("écran de chargement : {e}"));
            self.view = None;
        }
    }

    /// Temps à donner au jeu derrière l'écran ; `None` : il attend.
    pub fn time_behind(&self, engine: &Engine, elapsed: Duration) -> Option<Duration> {
        if self.state != State::Loading || self.download.is_some() || self.online {
            return None;
        }
        if engine.tick_count() < self.ticks_until {
            return Some(engine.step());
        }
        let loading = engine.world.get_resource::<Loading>()?;
        (loading.failure().is_none() && (self.held || waits_for_game(loading))).then_some(elapsed)
    }

    /// Un échec est à l'écran.
    pub fn failed(world: &World) -> bool {
        world
            .get_resource::<Loading>()
            .is_some_and(|l| l.active() && l.failure().is_some())
    }

    /// Une image de l'écran.
    ///
    /// # Errors
    /// GPU ou moteur 3D inutilisable.
    pub fn frame(&mut self, mut stage: Stage<'_>) -> Result<Turn> {
        let now = Instant::now();
        let seconds = now.duration_since(self.last).as_secs_f64();
        self.last = now;
        self.since_begin += seconds;
        let mut loading = stage
            .engine
            .world
            .remove_resource::<Loading>()
            .unwrap_or_default();
        let turn = self.turn(&mut stage, &mut loading, seconds);
        stage.engine.world.insert_resource(loading);
        turn
    }

    fn turn(&mut self, stage: &mut Stage<'_>, loading: &mut Loading, seconds: f64) -> Result<Turn> {
        self.freeze(stage.engine, stage.paused);
        let mut answer = self.obey_scripts(&mut stage.engine.world, loading);
        self.receive_download(stage, loading);
        if self.state == State::Loading && loading.failure().is_none() {
            self.work(stage, loading)?;
        }
        loading.tick(seconds);
        if self.state == State::Loading && loading.failure().is_none() {
            self.check_end(stage, loading);
        }
        if self.view.as_ref().is_some_and(|v| !v.is_open())
            && self.state == State::Loading
            && self.since_begin >= NOT_WORTH
        {
            self.show_now(&mut stage.engine.world);
        }
        if self.is_over() {
            self.finish(stage, loading)?;
            return Ok(Turn::Play);
        }
        answer = answer.or(self.draw(stage, loading)?);
        match answer {
            Some(answer) => Ok(self.answer(answer, stage, loading)),
            None => Ok(Turn::Wait),
        }
    }

    /// En pause, le jeu ne fera pas le tick où ses scripts annoncent leurs étapes.
    fn freeze(&mut self, engine: &Engine, paused: bool) {
        self.frozen = paused && engine.tick_count() < self.ticks_until;
    }

    /// Le jeu doit encore tourner derrière l'écran.
    fn waits_for_ticks(&self, engine: &Engine, loading: &Loading) -> bool {
        !self.frozen && (engine.tick_count() < self.ticks_until || waits_for_game(loading))
    }

    /// Plus rien à attendre, pas même le joueur.
    fn is_over(&self) -> bool {
        let shown = self.view.as_ref().is_some_and(LoadingView::is_open);
        self.state == State::Ready
            && (!shown
                || (self.since_begin >= f64::from(self.config.min_seconds)
                    && (!self.config.press_to_play || self.automatic)))
    }

    /// Le jeu se montre : garde les durées, l'écran disparaît par-dessus.
    fn finish(&mut self, stage: &mut Stage<'_>, loading: &mut Loading) -> Result<()> {
        let size = stage.renderer.size();
        if let Some(view) = self.view.as_mut().filter(|v| v.is_open()) {
            // La barre pleine se voit pendant que l'écran s'efface.
            let ui = crate::game_ui::ui_size(size);
            view.frame(loading, &self.tr, &UiInput::default(), (ui, 0.0), false)?;
            view.close();
        }
        self.state = State::Idle;
        self.held = false;
        self.preload = None;
        loading.close();
        // En pause, les étapes des scripts manquent : ce chargement ne dit rien du suivant.
        if !self.frozen {
            self.timings
                .record(loading.key(), &self.stamp, loading.timeline());
        }
        if let Some(file) = &self.file
            && let Err(e) = self.timings.save(file)
        {
            self.messages.push(format!(
                "durées de chargement non gardées dans « {} » : {e}",
                file.display()
            ));
        }
        self.messages.push(report(loading, self.longest));
        Ok(())
    }

    fn obey_scripts(&mut self, world: &mut World, loading: &mut Loading) -> Option<Answer> {
        let orders = std::mem::take(&mut world.get_resource_mut::<LoadingOrders>()?.0);
        let mut answer = None;
        if !orders.is_empty() {
            self.heard = loading.elapsed();
        }
        for order in orders {
            match order {
                LoadingOrder::Show => self.held = true,
                LoadingOrder::Hide => self.held = false,
                LoadingOrder::Step {
                    id,
                    label,
                    done,
                    total,
                } => {
                    let known = self.config.steps.iter().find(|s| s.id == id);
                    let label = label.or_else(|| known.map(|s| s.text.clone()));
                    loading.custom(&id, label.as_deref());
                    loading.count(&id, Unit::Items, done, total);
                }
                LoadingOrder::Finish(id) => loading.finish(&id),
                LoadingOrder::Answer(given) => answer = Some(given),
            }
        }
        answer
    }

    /// Nouvelles du téléchargement initial.
    fn receive_download(&mut self, stage: &mut Stage<'_>, loading: &mut Loading) {
        let (Some(download), Some(streamer)) = (&mut self.download, stage.streamer) else {
            return;
        };
        loading.start(steps::DOWNLOAD);
        let mut finished = false;
        while let Some(event) = streamer.try_next() {
            download.last_news = Instant::now();
            if !matches!(event, AssetEvent::Error(_)) {
                loading.resume();
            }
            match event {
                AssetEvent::Progress(DownloadProgress { done, total }) => {
                    download.started = true;
                    let total = Some(total as f64);
                    loading.count(steps::DOWNLOAD, Unit::Bytes, done as f64, total);
                }
                AssetEvent::Synced(report) => {
                    // Aucune texture chargée : seule la résolution vers le cache change.
                    let mut none = |_, _: &Path| Ok::<(), std::io::Error>(());
                    if let Err(e) = stage.textures.apply_sync(&report, &mut none) {
                        self.messages.push(format!("assets : {e:#}"));
                    }
                    self.synced.push(report);
                    finished = true;
                    break;
                }
                AssetEvent::Error(detail) => {
                    self.messages.push(format!("assets : {detail}"));
                    loading.fail(download_failure(download, detail));
                }
            }
        }
        if finished {
            loading.finish(steps::DOWNLOAD);
            self.download = None;
        } else if download.last_news.elapsed() >= SILENCE && loading.failure().is_none() {
            download.last_news = Instant::now();
            loading.fail(download_failure(download, "plus de nouvelles".to_owned()));
        }
    }

    /// Fait avancer le travail, sans attendre.
    fn work(&mut self, stage: &mut Stage<'_>, loading: &mut Loading) -> Result<()> {
        if self.download.is_some() || self.online {
            return Ok(());
        }
        if !self.preloaded {
            self.prepare_scene(stage, loading);
        }
        let hold = self.waits_for_ticks(stage.engine, loading);
        if let Some(preload) = &mut self.preload {
            let sounds = &mut self.sounds;
            preload.receive(SLICE, |kind, name, decoded| match decoded {
                Decoded::Sound(sound) => {
                    sounds.extend(sound.map(|s| *s));
                    Ok(())
                }
                Decoded::Image(image) => keep_image(stage, kind, name, image),
            })?;
            for step in [steps::TEXTURES, steps::SOUNDS] {
                let (done, all) = preload.count(step);
                if all > 0 {
                    let total = Some(f64::from(all));
                    loading.count(step, Unit::Items, f64::from(done), total);
                    if done >= all {
                        loading.finish(step);
                    }
                }
            }
        }
        // Un script qui montre l'écran sans changer de scène n'a pas de scène à préparer.
        if loading.step(steps::ENGINE).is_some() {
            let scene = (&mut stage.engine.world, &stage.engine.registry);
            let how = (self.config.wait, hold);
            self.warmup
                .advance(stage.renderer, scene, stage.models, loading, how)?;
        }
        Ok(())
    }

    /// Un script a demandé l'écran et ne le retire plus : sans issue, le joueur resterait devant.
    fn forgotten(&mut self, loading: &Loading) -> bool {
        let busy = self.download.is_some()
            || self.online
            || !self.preloaded
            || loading.steps().iter().any(|s| s.state != StepState::Done);
        if busy || self.frozen {
            self.heard = loading.elapsed();
        }
        self.held && loading.elapsed() - self.heard >= STUCK_AFTER
    }

    /// Le joueur commence sans attendre les scripts.
    fn stop_waiting(&mut self, loading: &mut Loading) {
        self.accepted = true;
        self.held = false;
        let left: Vec<String> = loading
            .steps()
            .iter()
            .filter(|s| s.custom && s.state != StepState::Done)
            .map(|s| s.id.clone())
            .collect();
        for id in left {
            loading.finish(&id);
        }
    }

    /// Tout est là, ou il manque quelque chose.
    fn check_end(&mut self, stage: &mut Stage<'_>, loading: &mut Loading) {
        if let Some(step) = loading.stuck(STUCK_AFTER)
            && !self.frozen
        {
            let failure = Failure {
                step: step.id.clone(),
                kind: FailureKind::Stuck,
                detail: format!(
                    "l'étape « {} » n'a pas avancé depuis {STUCK_AFTER:.0} s : le script doit appeler loading.step ou loading.finish",
                    step.id
                ),
                can_continue: true,
                can_menu: can_menu(&stage.engine.world),
            };
            self.messages.push(failure.detail.clone());
            loading.fail(failure);
            return;
        }
        if self.forgotten(loading) {
            let failure = Failure {
                step: steps::PREPARE.to_owned(),
                kind: FailureKind::Stuck,
                detail: format!(
                    "l'écran demandé par loading.show() attend depuis {STUCK_AFTER:.0} s : le script doit appeler loading.hide()"
                ),
                can_continue: true,
                can_menu: can_menu(&stage.engine.world),
            };
            self.messages.push(failure.detail.clone());
            loading.fail(failure);
            return;
        }
        let waiting = self.download.is_some()
            || self.online
            || (self.held && !self.frozen)
            || self.waits_for_ticks(stage.engine, loading);
        let done = |s: &se_loading::Step| s.custom || s.state == StepState::Done;
        if waiting || !self.preloaded || !loading.steps().iter().all(done) {
            return;
        }
        let mut files = stage.models.failed_models(&mut stage.engine.world);
        let mut step = steps::MODELS;
        if let Some(preload) = &self.preload {
            for (kind, name) in &preload.failed {
                step = if files.is_empty() { kind.step() } else { step };
                files.push(name.clone());
            }
        }
        if !files.is_empty()
            && !self.accepted
            && !self.automatic
            && self.view.is_some()
            && self.config.missing == OnMissing::Ask
        {
            loading.fail(Failure {
                step: step.to_owned(),
                detail: format!("fichiers absents ou abîmés : {}", files.join(", ")),
                kind: FailureKind::Missing { files },
                can_continue: true,
                can_menu: can_menu(&stage.engine.world),
            });
            return;
        }
        loading.complete();
        self.state = State::Ready;
    }

    fn answer(&mut self, answer: Answer, stage: &mut Stage<'_>, loading: &mut Loading) -> Turn {
        let failure = loading.failure().cloned();
        match (answer, failure) {
            (Answer::Play, None) if self.state == State::Ready => {
                // L'image suivante est celle du jeu.
                self.config_answered(stage, loading)
            }
            (Answer::Retry, Some(failure)) => {
                loading.resume();
                self.heard = loading.elapsed();
                match failure.kind {
                    FailureKind::Missing { .. } => {
                        if loading.step(steps::ENGINE).is_some() {
                            stage.models.recount();
                            stage.models.retry_failed();
                            self.warmup.next_scene();
                            for step in [steps::MODELS, steps::SHADERS, steps::PREPARE] {
                                loading.redo(step);
                            }
                        }
                        if let Some(old) = self.preload.take()
                            && !old.failed.is_empty()
                        {
                            let textures = &*stage.textures;
                            let again = Preload::again(&old, &self.assets, |n| textures.path_of(n));
                            self.follow_preload(again, loading);
                        }
                    }
                    FailureKind::Cut | FailureKind::Unreachable { .. } | FailureKind::Other => {
                        if let Some(download) = &mut self.download {
                            download.last_news = Instant::now();
                            if let Some(streamer) = stage.streamer {
                                streamer.sync_now();
                            }
                        } else if self.online {
                            loading.redo(&failure.step);
                            loading.start(&failure.step);
                            return Turn::Reconnect;
                        }
                    }
                    FailureKind::Stuck => {}
                }
                Turn::Wait
            }
            (Answer::Continue, Some(failure)) if failure.can_continue => {
                loading.resume();
                self.stop_waiting(loading);
                Turn::Wait
            }
            (Answer::Menu, Some(failure)) if failure.can_menu => {
                self.state = State::Idle;
                self.held = false;
                self.preload = None;
                self.download = None;
                loading.resume();
                loading.close();
                Turn::Menu
            }
            _ => Turn::Wait,
        }
    }

    fn config_answered(&mut self, stage: &mut Stage<'_>, loading: &mut Loading) -> Turn {
        match self.finish(stage, loading) {
            Ok(()) => Turn::Play,
            Err(e) => {
                self.messages.push(format!("écran de chargement : {e:#}"));
                self.state = State::Idle;
                loading.close();
                Turn::Play
            }
        }
    }

    /// Dessine l'écran et rend la réponse du joueur.
    fn draw(&mut self, stage: &mut Stage<'_>, loading: &Loading) -> Result<Option<Answer>> {
        let wait = self.drawn.map(|at| FRAME.saturating_sub(at.elapsed()));
        if let Some(left) = wait.filter(|left| !left.is_zero()) {
            // Le travail avance plus souvent que l'écran ; pas la peine de tourner à vide.
            std::thread::sleep(left.min(Duration::from_millis(2)));
            return Ok(None);
        }
        let Some(view) = self.view.as_mut().filter(|v| v.is_open()) else {
            std::thread::sleep(Duration::from_millis(1));
            return Ok(None);
        };
        let size = stage.renderer.size();
        if size.0 == 0 || size.1 == 0 {
            std::thread::sleep(FRAME);
            return Ok(None);
        }
        let ui = crate::game_ui::ui_size(size);
        if let Some((reader, window)) = &mut stage.reader {
            reader.frame_over(
                &mut stage.engine.world,
                Some(view.flow_mut()),
                &[],
                None,
                window,
            );
        }
        self.gamepads.poll(&mut self.input);
        self.input.update();
        let pressed = |action: &str| self.input.just_pressed(action);
        let mut input = UiInput {
            up: pressed("ui_up"),
            down: pressed("ui_down"),
            left: pressed("ui_left"),
            right: pressed("ui_right"),
            accept: pressed("ui_accept"),
            // Échap n'a rien à fermer ici.
            back: false,
            pointer: self
                .pointer
                .filter(|_| self.pointer_moved || self.click)
                .map(|p| p * ui / Vec2::new(size.0 as f32, size.1 as f32)),
            click: self.click,
        };
        (self.pointer_moved, self.click) = (false, false);
        if let Some(mut asked) = stage.engine.world.get_resource_mut::<ReaderActions>()
            && !asked.0.is_empty()
        {
            let action = asked.0.remove(0);
            let flow = view.flow_mut();
            let found = flow
                .current()
                .zip(flow.top())
                .and_then(|(name, ui)| se_access::screen_reader::target(name, ui, &action));
            if let Some((widget, _)) = found
                && let Some(ui) = flow.top_mut()
            {
                ui.set_focus(Some(widget));
                input.accept |= matches!(action, ReaderAction::Press(_));
                input.pointer = None;
            }
        }
        let since = self.drawn.map_or(0.0, |at| at.elapsed().as_secs_f32());
        let press = self.state == State::Ready && self.config.press_to_play && !self.automatic;
        let answer = view.frame(loading, &self.tr, &input, (ui, since), press)?;
        let camera = Camera2d::new(Vec2::ZERO, se_ui::DEFAULT_VIRTUAL_HEIGHT);
        let renderer = &mut *stage.renderer;
        renderer.sprites_mut().color_matrix =
            crate::accessibility::color_matrix(&stage.engine.world);
        self.warmup.draw_between(|| {
            let start = Instant::now();
            let sprites = view.sprites(renderer, &camera, size)?;
            renderer
                .render(&camera, &sprites)
                .context("écran de chargement")?;
            let now = Instant::now();
            if let Some(before) = self.painted.replace(now)
                && now - before > self.longest.whole
            {
                self.longest = Longest {
                    whole: now - before,
                    drawing: now - start,
                    at: self.since_begin,
                };
            }
            Ok(())
        })?;
        self.drawn = Some(Instant::now());
        Ok(answer)
    }

    /// L'écran qui s'efface par-dessus le jeu.
    ///
    /// # Errors
    /// Texture ou texte impossible à envoyer au GPU.
    pub fn sprites(
        &mut self,
        world: &World,
        renderer: &mut WindowRenderer,
        camera: &Camera2d,
        size: (u32, u32),
    ) -> Result<Vec<Sprite>> {
        let Some(view) = self
            .view
            .as_mut()
            .filter(|v| self.state == State::Idle && v.visible())
        else {
            return Ok(Vec::new());
        };
        let Some(loading) = world.get_resource::<Loading>() else {
            return Ok(Vec::new());
        };
        let since = self.drawn.map_or(0.0, |at| at.elapsed().as_secs_f32());
        self.drawn = Some(Instant::now());
        let ui = crate::game_ui::ui_size(size);
        view.frame(loading, &self.tr, &UiInput::default(), (ui, since), false)?;
        Ok(view.sprites(renderer, camera, size)?)
    }

    /// Musique d'attente : lancée avec l'écran, puis celle du jeu reprend.
    pub fn play_music(&mut self, audio: &mut AudioEngine) {
        for sound in self.sounds.drain(..) {
            audio.keep(sound);
        }
        if self.covering() {
            if let Some(music) = self.config.music.as_ref().filter(|_| self.music.is_none()) {
                let path = se_core::asset_path(&self.assets, music);
                self.music = Some(audio.current_music().map(Path::to_path_buf));
                if let Err(e) = audio.play_music(&path) {
                    self.messages.push(format!("écran de chargement : {e}"));
                }
            }
        } else if let Some(before) = self.music.take() {
            let own = self.config.music.as_ref();
            let own = own.map(|m| se_core::asset_path(&self.assets, m));
            // Le jeu a peut-être déjà lancé la sienne.
            if audio.current_music() == own.as_deref() {
                let back = match before {
                    Some(path) => audio.play_music(path),
                    None => {
                        audio.stop_music();
                        Ok(())
                    }
                };
                if let Err(e) = back {
                    self.messages.push(format!("musique du jeu : {e}"));
                }
            }
        }
    }

    /// Événement de la fenêtre pendant que l'écran cache le jeu. `true` : gardé pour lui.
    pub fn window_event(&mut self, event: &WindowEvent) -> bool {
        match event {
            WindowEvent::KeyboardInput { event, .. } => {
                self.input.handle_key_event(event);
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.pointer = Some(Vec2::new(position.x as f32, position.y as f32));
                self.pointer_moved = true;
            }
            WindowEvent::MouseInput { state, button, .. } => {
                self.click |= *state == ElementState::Pressed && *button == MouseButton::Left;
            }
            WindowEvent::Touch(touch) => {
                self.pointer = Some(Vec2::new(touch.location.x as f32, touch.location.y as f32));
                self.pointer_moved = true;
                self.click |= touch.phase == TouchPhase::Ended;
            }
            WindowEvent::MouseWheel { .. } | WindowEvent::Ime(_) => {}
            _ => return false,
        }
        true
    }

    /// Le GPU a été perdu : tout est à refaire.
    pub fn gpu_lost(&mut self) {
        self.warmup.gpu_lost();
        self.preloaded &= self.state != State::Loading;
        if let Some(view) = &mut self.view {
            view.gpu_lost();
        }
    }

    /// Le temps passé dans une autre application ne compte pas.
    pub fn come_back(&mut self) {
        self.last = Instant::now();
        self.drawn = None;
    }
}

/// Textes de l'écran dans la langue du joueur : ceux du projet, complétés par ceux du moteur.
///
/// # Errors
/// Textes du moteur illisibles.
pub(crate) fn translator(world: &World) -> Result<Translator> {
    if let Some(ScriptI18n(project)) = world.get_resource::<ScriptI18n>() {
        let mut tr = project.clone();
        tr.merge_missing(&engine_translator(project.language())?);
        return Ok(tr);
    }
    let codes: Vec<String> = se_i18n::SUPPORTED_LANGUAGES
        .iter()
        .map(|l| l.code.to_owned())
        .collect();
    Ok(engine_translator(&se_i18n::detect_language(&codes, "fr"))?)
}

/// Où en est la partie en ligne.
pub(crate) enum Online {
    /// Mods du serveur : (octets reçus, à recevoir), `None` tant que la liste n'est pas là.
    Downloading(Option<(u64, u64)>),
    Connecting,
    /// Le serveur a répondu, son monde arrive.
    Receiving,
    /// Le monde est là.
    Here,
    Failed(Failure),
}

fn download_failure(download: &Download, detail: String) -> Failure {
    Failure {
        step: steps::DOWNLOAD.to_owned(),
        kind: if download.started {
            FailureKind::Cut
        } else {
            FailureKind::Unreachable {
                address: download.address.clone(),
            }
        },
        detail,
        can_continue: false,
        can_menu: false,
    }
}

/// Une étape des scripts n'est pas finie : le jeu doit tourner pour qu'elle avance.
fn waits_for_game(loading: &Loading) -> bool {
    loading
        .steps()
        .iter()
        .any(|s| s.custom && s.state != StepState::Done)
}

/// Le jeu a une scène de départ où revenir, et ce n'est pas celle qui se charge.
fn can_menu(world: &World) -> bool {
    let turn = se_script_api::scene_turn(world);
    turn.first.is_some() && turn.first != turn.current
}

/// Envoie au GPU une image déjà décodée.
fn keep_image(
    stage: &mut Stage<'_>,
    kind: Kind,
    name: &str,
    image: Result<se_render::ImageData, se_render::RenderError>,
) -> Result<()> {
    let mut image = Some(image);
    // Absente, l'image de remplacement est demandée ensuite.
    let mut read = |path: &Path| image.take().unwrap_or_else(|| load_image(path));
    if let Some((r2d, scene)) = stage.lit2d {
        let gpu = stage.renderer.gpu();
        if kind == Kind::Normal {
            scene.normal_from(r2d, gpu, name, &mut read)?;
        } else {
            scene.color_from(r2d, gpu, name, &mut read)?;
        }
    } else {
        let renderer = &mut *stage.renderer;
        stage.textures.get_or_load(name, &mut |path: &Path| {
            let img = read(path)?;
            let size = (img.width(), img.height());
            renderer.load_texture(&img).map(|id| (id, size))
        })?;
    }
    Ok(())
}

/// Ligne de la console : durée totale et de chaque étape.
/// Emplacement, taille et date du programme : les pilotes rangent leurs shaders par programme.
fn program_stamp() -> String {
    let Ok(path) = std::env::current_exe() else {
        return String::new();
    };
    let meta = std::fs::metadata(&path).ok();
    let date = meta.as_ref().and_then(|m| m.modified().ok());
    let date = date.and_then(|d| d.duration_since(std::time::UNIX_EPOCH).ok());
    format!(
        "{} {} {}",
        path.display(),
        meta.map_or(0, |m| m.len()),
        date.map_or(0, |d| d.as_secs())
    )
}

/// Plus long temps entre deux images de l'écran.
#[derive(Debug, Clone, Copy, Default)]
struct Longest {
    whole: Duration,
    /// Dont le dessin de l'écran : le reste est du travail du jeu sur le fil de la fenêtre.
    drawing: Duration,
    /// Secondes depuis le début du chargement.
    at: f64,
}

fn report(loading: &Loading, longest: Longest) -> String {
    let steps: Vec<String> = loading
        .steps()
        .iter()
        .filter_map(|s| Some((s, s.seconds()?)))
        .filter(|(_, seconds)| *seconds >= 0.005)
        .map(|(s, seconds)| format!("{} {seconds:.2} s", s.id))
        .collect();
    let steps = if steps.is_empty() {
        String::new()
    } else {
        format!(" ({})", steps.join(", "))
    };
    format!(
        "chargement « {} » : {:.2} s{steps}{}",
        loading.key(),
        loading.elapsed(),
        if longest.whole.is_zero() {
            String::new()
        } else {
            format!(
                ", image la plus longue {} ms (dessin {} ms), à {:.1} s",
                longest.whole.as_millis(),
                longest.drawing.as_millis(),
                longest.at
            )
        }
    )
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_paused_game_does_not_wait_for_its_scripts() {
        let mut engine = Engine::new(20.0).unwrap();
        let assets = std::env::temp_dir();
        let mut screen = LoadingScreen::new(&engine.world, &assets, "essai", None).unwrap();
        screen.launch(&mut engine, "essai.sescene", None);
        screen.ticks_until = engine.tick_count() + 1;
        let mut loading = engine.world.remove_resource::<Loading>().unwrap();
        loading.custom("monde", None);

        screen.freeze(&engine, false);
        assert!(screen.waits_for_ticks(&engine, &loading));
        screen.freeze(&engine, true);
        assert!(!screen.waits_for_ticks(&engine, &loading));

        // Les scripts ont parlé : une pause ne fait pas oublier leurs étapes.
        engine.tick();
        screen.freeze(&engine, true);
        assert!(screen.waits_for_ticks(&engine, &loading));
        loading.finish("monde");
        assert!(!screen.waits_for_ticks(&engine, &loading));
    }

    /// Un script qui montre l'écran puis s'arrête sur une erreur ne bloque pas le joueur.
    #[test]
    fn a_forgotten_screen_lets_the_player_in() {
        let mut engine = Engine::new(20.0).unwrap();
        let assets = std::env::temp_dir();
        let mut screen = LoadingScreen::new(&engine.world, &assets, "essai", None).unwrap();
        screen.launch(&mut engine, "essai.sescene", None);
        screen.preloaded = true;
        let mut loading = engine.world.remove_resource::<Loading>().unwrap();
        let order = |engine: &mut Engine, order: LoadingOrder| {
            let mut orders = engine.world.get_resource_or_init::<LoadingOrders>();
            orders.0.push(order);
        };
        order(&mut engine, LoadingOrder::Show);
        screen.obey_scripts(&mut engine.world, &mut loading);
        loading.tick(STUCK_AFTER - 1.0);
        assert!(!screen.forgotten(&loading));
        // Le script donne encore des nouvelles : il travaille.
        order(&mut engine, LoadingOrder::Show);
        screen.obey_scripts(&mut engine.world, &mut loading);
        loading.tick(STUCK_AFTER - 1.0);
        assert!(!screen.forgotten(&loading));
        loading.tick(2.0);
        assert!(screen.forgotten(&loading));

        loading.custom("monde", None);
        screen.stop_waiting(&mut loading);
        assert!(!screen.held && loading.all_done());
    }
}
