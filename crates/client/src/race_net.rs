//! Jeu de voiture en ligne (phase 171), côté joueur : la route et le décor sont calculés ici
//! d'après les réglages du serveur, puis l'écran, la caméra et les moteurs suivent la partie.
//! Le serveur décide de tout : départ, tours, places, résultats.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;

use anyhow::{Context, Result};
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use glam::{DVec3, Vec2};
use se_camera::{CameraOptions, CameraPose, CameraRig, Look, Subject};
use se_core::Engine;
use se_ecs::{Model3d, PlayerCamera, SerializedComponents, Transform3d};
use se_net::{MoveInput, NetClient, Player};
use se_race::camera::{camera_settings, drive_pose};
use se_race::driver::{Driver, drive, lane};
use se_race::garage::{CAR_KEY, COLOR_KEY, CarChoice, STATUS_KEY, write_car};
use se_race::net::{
    CHOICE_KIND, COURSE_KIND, Course, PAINTED_KIND, RESPAWN_KIND, STATE_KIND, StateMessage,
    course_entity,
};
use se_race::settings::CarSpec;
use se_race::state::{Phase, RaceState};
use se_race::systems::{RaceWorld, adopt_world, grid_throttle, prepared_world, race_world};
use se_script::{AudioRequest, ScriptAudio};
use se_ui::{FlowEvent, UiFlow, UiValue};
use se_vehicle::{EngineHint, Vehicle, VehicleClient, controls};

/// Course en cours de construction sur un autre fil : l'image du joueur ne s'arrête pas.
struct Preparing {
    course: Course,
    done: Receiver<Result<Ready>>,
}

/// Course construite : il ne reste qu'à la poser dans le monde.
struct Ready {
    entities: Vec<SerializedComponents>,
    ground: RaceWorld,
}

/// Construit la course et écrit les fichiers qui manquent ; rend ce qu'il faut poser.
fn prepare(course: &Course, assets: &Path) -> Result<Ready> {
    let (entities, mut files) = course.build()?;
    files.extend(se_race::project::common_files(&course.game));
    for (path, bytes) in files {
        // Les noms suivent le contenu ; un fichier retouché par le créateur est gardé.
        let full = assets.join(&path);
        if full.is_file() {
            continue;
        }
        if let Some(dir) = full.parent() {
            std::fs::create_dir_all(dir)
                .with_context(|| format!("dossier « {} »", dir.display()))?;
        }
        // Entier ou absent : une course remplacée pendant l'écriture ne laisse rien d'abîmé.
        se_core::write_atomic(&full, bytes)
            .with_context(|| format!("écriture de « {} »", full.display()))?;
    }
    let ground = prepared_world(&entities).context("tracé reçu impossible à construire")?;
    Ok(Ready { entities, ground })
}

/// Ce que demande un écran de la partie en ligne.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Leave {
    /// Fermer le jeu (`quit`).
    Quit,
    /// Revenir au menu du jeu (`race.menu` ou `menu`).
    Menu,
}

/// Partie de course vue par un joueur en ligne. Inactive sur les autres serveurs.
pub struct RaceView {
    assets: PathBuf,
    quality: Option<se_ecs::RenderQuality>,
    course: Option<Course>,
    preparing: Option<Preparing>,
    /// Entités construites ici : jeu, points, route, décor.
    local: Vec<Entity>,
    state: Option<StateMessage>,
    camera: PlayerCamera,
    rig: CameraRig,
    settled: bool,
    /// Accélérateur du joueur (0 à 1) et temps passé dans le compte à rebours, pour les moteurs.
    pedal: f32,
    waiting: f32,
    /// Mémoire du pilote automatique et temps depuis sa dernière décision.
    debt: f32,
    waited: f32,
    decided: MoveInput,
    /// Voiture et couleur que veut ce joueur (`--car`, `--color`, ses choix gardés, un écran).
    pub choice: CarChoice,
    /// Pourquoi le serveur a refusé le dernier choix ; vide : accepté.
    pub refusal: String,
    /// Dernier choix envoyé au serveur.
    asked: CarChoice,
}

impl RaceView {
    /// Vue inactive ; `assets` reçoit les fichiers de la course qui y manquent.
    #[must_use]
    pub fn new(assets: PathBuf, quality: Option<se_ecs::RenderQuality>) -> Self {
        Self {
            assets,
            quality,
            course: None,
            preparing: None,
            local: Vec::new(),
            state: None,
            camera: PlayerCamera::default(),
            rig: CameraRig::default(),
            settled: false,
            pedal: 0.0,
            waiting: 0.0,
            debt: 0.0,
            waited: 0.0,
            decided: MoveInput::default(),
            choice: CarChoice::default(),
            refusal: String::new(),
            asked: CarChoice::default(),
        }
    }

    /// Choix fait dans un écran, demandé au serveur à la prochaine image.
    fn choose(&mut self, key: &str, value: &str) {
        match key {
            CAR_KEY => value.clone_into(&mut self.choice.car),
            COLOR_KEY => value.clone_into(&mut self.choice.color),
            _ => {}
        }
    }

    /// Demande au serveur la voiture choisie, à l'arrivée puis à chaque changement ; écrit sa
    /// réponse dans l'écran et fabrique les modèles peints par les autres joueurs.
    fn garage(&mut self, net: &mut NetClient, world: &mut World) {
        // Dès l'arrivée, sans attendre la route : le départ est proche.
        if self.course.is_none() && self.preparing.is_none() {
            return;
        }
        if self.choice != self.asked
            && let Ok(value) = serde_json::to_value(&self.choice)
            && net.send_extension(CHOICE_KIND, value)
        {
            self.asked.clone_from(&self.choice);
        }
        for answer in net.drain_extensions_of(CHOICE_KIND) {
            let refusal = answer.as_str().unwrap_or_default();
            se_race::ui::remember(world, STATUS_KEY, refusal);
            if !refusal.is_empty() {
                println!("voiture : {refusal}");
            }
            refusal.clone_into(&mut self.refusal);
        }
        if let Some(list) = net.drain_extensions_of(PAINTED_KIND).pop() {
            let Ok(cars) = serde_json::from_value::<Vec<CarSpec>>(list) else {
                eprintln!("jeu de voiture : voitures peintes illisibles ; client à jour ?");
                return;
            };
            let assets = self.assets.clone();
            let work = move || {
                for car in cars.iter().take(se_race::settings::MAX_CARS) {
                    if let Err(e) = write_car(&assets, car) {
                        eprintln!("jeu de voiture : {e}");
                    }
                }
            };
            if let Err(e) = std::thread::Builder::new()
                .name("peinture".into())
                .spawn(work)
            {
                eprintln!("jeu de voiture : fil de peinture impossible : {e}");
            }
        }
    }

    /// Le serveur tient un jeu de voiture.
    #[must_use]
    pub fn active(&self) -> bool {
        self.course.is_some()
    }

    /// La route est encore en construction : le sol d'ici n'est pas celui du serveur.
    #[must_use]
    pub fn building(&self) -> bool {
        self.preparing.is_some()
    }

    /// Dernier état de la partie reçu du serveur.
    #[must_use]
    pub fn state(&self) -> Option<&StateMessage> {
        self.state.as_ref()
    }

    /// Les voitures roulent (ni menu, ni compte à rebours).
    fn moving(&self) -> bool {
        self.state
            .as_ref()
            .is_some_and(|s| matches!(s.phase, Phase::Racing | Phase::Finished))
    }

    /// Entrées à envoyer : rien avant le départ, et on ne descend pas de voiture.
    #[must_use]
    pub fn input(&mut self, input: MoveInput) -> MoveInput {
        self.pedal = f32::from(input.y.max(0));
        if !self.active() && self.preparing.is_none() {
            return input;
        }
        if !self.moving() {
            return MoveInput::default();
        }
        MoveInput {
            buttons: input.buttons & !controls::BUTTON_USE,
            ..input
        }
    }

    /// Lit la course et l'état envoyés par le serveur ; construit la route à son arrivée, sur
    /// un autre fil. La route précédente, s'il y en a une, reste jusqu'à ce que la nouvelle soit
    /// prête.
    ///
    /// # Errors
    /// Course illisible, fichiers impossibles à écrire.
    pub fn receive(&mut self, net: &mut NetClient, engine: &mut Engine) -> Result<()> {
        if let Some(payload) = net.drain_extensions_of(COURSE_KIND).pop() {
            let course: Course =
                serde_json::from_value(payload).context("course illisible : client à jour ?")?;
            // Arrivée ou reconnexion : le serveur ne connaît pas encore la voiture voulue.
            self.asked = CarChoice::default();
            // Une reconnexion à la même course garde la route.
            let known = match &self.preparing {
                Some(p) => Some(&p.course),
                None => self.course.as_ref(),
            };
            if known != Some(&course) {
                self.start(course)?;
            }
        }
        self.finish(engine)?;
        self.garage(net, &mut engine.world);
        // Sans route, ni compteur ni sons : l'état suivant arrive aussitôt après elle.
        if let Some(payload) = net.drain_extensions_of(STATE_KIND).pop()
            && self.course.is_some()
        {
            let mut state: StateMessage =
                serde_json::from_value(payload).context("état de la course illisible")?;
            if state.phase == Phase::Finished {
                state.hud.result_detail = format!(
                    "{}  ·  Prochaine course dans {} s",
                    state.hud.result_detail,
                    (se_race::net::RESULTS - state.clock).max(0.0).ceil()
                );
            }
            if let Some(entity) = course_entity(&mut engine.world) {
                engine.world.entity_mut(entity).insert((
                    state.hud.clone(),
                    RaceState {
                        phase: state.phase,
                        clock: state.clock,
                        ..RaceState::default()
                    },
                ));
            }
            if state.phase == Phase::Countdown {
                self.settled = false;
            }
            self.sounds(&mut engine.world, &state);
            self.state = Some(state);
        }
        Ok(())
    }

    /// Lance la construction de `course` ; une construction en cours est abandonnée.
    fn start(&mut self, course: Course) -> Result<()> {
        let (send, done) = channel();
        let (job, assets) = (course.clone(), self.assets.clone());
        std::thread::Builder::new()
            .name("course".into())
            .spawn(move || drop(send.send(prepare(&job, &assets))))
            .context("fil de construction de la course")?;
        self.preparing = Some(Preparing { course, done });
        Ok(())
    }

    /// Pose la course construite, si elle est prête.
    fn finish(&mut self, engine: &mut Engine) -> Result<()> {
        let Some(preparing) = &self.preparing else {
            return Ok(());
        };
        let result = match preparing.done.try_recv() {
            Err(TryRecvError::Empty) => return Ok(()),
            Err(TryRecvError::Disconnected) => Err(anyhow::anyhow!(
                "la construction de la course s'est arrêtée"
            )),
            Ok(result) => result,
        };
        match self.preparing.take() {
            Some(Preparing { course, .. }) => self.place(engine, course, result?),
            None => Ok(()),
        }
    }

    fn place(&mut self, engine: &mut Engine, course: Course, ready: Ready) -> Result<()> {
        let world = &mut engine.world;
        for old in self.local.drain(..) {
            world.despawn(old);
        }
        for components in ready.entities {
            let mut entity = world.spawn_empty();
            for (name, value) in components {
                engine.registry.insert(&mut entity, &name, value)?;
            }
            self.local.push(entity.id());
        }
        // Les écrans suivent la voiture de la première place : ici, celle du joueur.
        if let Some((entity, game)) = se_race::systems::race_game(world)
            && let Some(first) = game.cars.first()
            && let Ok(car) = game.choose(first, &self.choice)
            && let Some(mut game) = world.get_mut::<se_race::RaceGame>(entity)
            && let Some(first) = game.cars.first_mut()
        {
            *first = car;
        }
        adopt_world(world, ready.ground);
        race_world(world).context("tracé reçu impossible à construire")?;
        if let Some(quality) = self.quality {
            let settings = se_ecs::RenderSettings {
                quality: Some(quality),
                ..se_ecs::RenderSettings::default()
            };
            self.local.push(world.spawn(settings).id());
        }
        self.camera = camera_settings(&course.camera, course.player_camera.as_ref());
        self.rig = CameraRig::default();
        self.rig
            .set_drive_view(&self.camera, course.camera.view.into());
        println!(
            "course reçue : « {} », {} voitures",
            course.game.title,
            course.game.cars.len()
        );
        self.course = Some(course);
        Ok(())
    }

    /// Bips du départ, arrivée et musique, d'après le nouvel état.
    fn sounds(&self, world: &mut World, new: &StateMessage) {
        let Some(mut queue) = world.get_resource_mut::<ScriptAudio>() else {
            return;
        };
        let mut play = |sound: &str| {
            queue.push(AudioRequest::Play {
                bus: "effects".to_owned(),
                path: format!("audio/race/{sound}.wav"),
            });
        };
        let old = self.state.as_ref();
        let entered = old.is_none_or(|o| o.phase != new.phase);
        match new.phase {
            Phase::Countdown if old.is_none_or(|o| o.hud.message != new.hud.message) => {
                play("bip");
            }
            Phase::Racing if entered && old.is_some() => play("depart"),
            Phase::Finished if entered && old.is_some() => play("arrivee"),
            _ => {}
        }
        let music = self.course.as_ref().map_or("", |c| c.game.music.as_str());
        if entered && new.phase == Phase::Countdown && !music.is_empty() {
            queue.push(AudioRequest::Music {
                path: music.to_owned(),
            });
        }
    }

    /// Événements des écrans. Rend ce que le joueur demande s'il quitte la partie.
    pub fn on_ui(&mut self, world: &mut World, events: &[FlowEvent]) -> Option<Leave> {
        for event in events {
            if let FlowEvent::Changed {
                key,
                value: UiValue::Text(value),
            } = event
            {
                self.choose(key, value);
            }
            if let FlowEvent::Action { action, .. } = event {
                match action.as_str() {
                    "race.menu" | "menu" => return Some(Leave::Menu),
                    "quit" => return Some(Leave::Quit),
                    // Le serveur relance les courses : le bouton ne fait que fermer l'écran.
                    "race.start" => {
                        if let Some(mut flow) = world.get_non_send_mut::<UiFlow>()
                            && let Err(e) = flow.reset("course_hud")
                        {
                            eprintln!("jeu de voiture : {e}");
                        }
                    }
                    // Pastille d'un écran : demandée au serveur à la prochaine image.
                    action => {
                        if let Some((key, value)) = se_race::ui::choice_action(action) {
                            se_race::ui::remember(world, key, value);
                            self.choose(key, value);
                        }
                    }
                }
            }
        }
        if let Err(e) = se_race::ui::follow_phase(world) {
            eprintln!("jeu de voiture : {e}");
        }
        None
    }

    /// Vue suivante : derrière, capot, de haut.
    pub fn next_camera(&mut self) {
        self.rig.next_view();
    }

    /// Demande au serveur de replacer la voiture sur la route.
    pub fn respawn(&mut self, net: &mut NetClient) {
        if self.active() {
            self.rig.expect_respawn();
            net.send_extension(RESPAWN_KIND, serde_json::Value::Null);
        }
    }

    /// L'IA conduit la voiture de ce joueur (`--bot pilote`) : mêmes entrées qu'un clavier.
    pub fn autopilot(
        &mut self,
        net: &NetClient,
        vehicles: &VehicleClient,
        world: &mut World,
        dt: Duration,
    ) -> MoveInput {
        let step = net.step_seconds();
        self.waited += dt.as_secs_f32();
        if self.waited < step {
            return self.decided;
        }
        self.waited = (self.waited - step).min(step);
        self.decided = MoveInput::default();
        if !self.moving() {
            return self.decided;
        }
        let params = vehicles
            .vehicle()
            .and_then(|id| net.mirror_entity(id))
            .and_then(|e| world.get::<Vehicle>(e))
            .map(|v| v.params.clone());
        if let (Some(state), Some(params), Some(ground)) =
            (vehicles.predicted_state(), params, race_world(world))
            && let Some(car) = se_race::sim::craft_on_road(&params, &state)
        {
            let at = ground
                .track
                .project(Vec2::new(state.position.x, state.position.z));
            let slot = self.state.as_ref().map_or(0, |s| s.slot);
            let driver = Driver {
                offset: lane(params.kind(), slot, at.sample.half),
                ..Driver::new(0.95)
            };
            self.decided = drive(
                &ground.track,
                &at,
                &car,
                &state,
                &driver,
                &[],
                &mut self.debt,
                step,
            );
        }
        self.decided
    }

    /// Caméra et moteurs, après la mise à jour du monde affiché. `car` : la voiture conduite,
    /// telle qu'affichée, et son entité ; `look` : regard demandé depuis l'image précédente.
    pub fn update(
        &mut self,
        world: &mut World,
        dt: Duration,
        car: Option<(Option<Entity>, Subject)>,
        look: Look,
    ) -> Option<CameraPose> {
        self.course.as_ref()?;
        let dt = dt.as_secs_f32().max(1e-3);
        // Les pilotes sont dans leur voiture : rien à montrer.
        let avatars: Vec<Entity> = world
            .query_filtered::<Entity, (
                bevy_ecs::query::With<Model3d>,
                bevy_ecs::query::With<Player>,
            )>()
            .iter(world)
            .collect();
        for avatar in avatars {
            world.entity_mut(avatar).remove::<Model3d>();
        }
        self.engines(world, dt, car.map(|(_, s)| s.position));
        let ground = race_world(world)?;
        let (own, subject) = car?;
        if !self.settled {
            // Sur la grille, le serveur place encore les voitures.
            self.rig.settle();
            self.settled = self.moving();
        }
        let options = CameraOptions::read(world);
        let rig = &mut self.rig;
        let pose = drive_pose(
            world,
            rig,
            &self.camera,
            &options,
            (own, &subject),
            look,
            dt,
            &ground,
        );
        se_camera::solo::apply_blur(world, &self.camera, &options);
        Some(pose)
    }

    /// Réglages de la caméra de cette course.
    #[must_use]
    pub fn camera(&self) -> &PlayerCamera {
        &self.camera
    }

    /// Moteurs au ralenti dans le menu et coups d'accélérateur sur la grille ; en course, le
    /// bruit suit la voiture. `player` : pose de la voiture conduite.
    fn engines(&mut self, world: &mut World, dt: f32, player: Option<DVec3>) {
        let held = !self.moving();
        let countdown = self
            .state
            .as_ref()
            .is_some_and(|s| s.phase == Phase::Countdown);
        self.waiting = if countdown { self.waiting + dt } else { 0.0 };
        let cars: Vec<(Entity, DVec3)> = world
            .query_filtered::<(Entity, &Transform3d), bevy_ecs::query::With<Vehicle>>()
            .iter(world)
            .map(|(e, t)| (e, t.position()))
            .collect();
        for (entity, position) in cars {
            let own = player.is_some_and(|p| p.distance(position) < 1.5);
            let throttle = match (countdown, own) {
                (true, true) => Some(self.pedal),
                (true, false) => Some(grid_throttle(entity.index_u32(), self.waiting)),
                _ => held.then_some(0.0),
            };
            let hint = EngineHint {
                running: Some(true),
                throttle,
                held,
            };
            if world.get::<EngineHint>(entity) != Some(&hint) {
                world.entity_mut(entity).insert(hint);
            }
        }
    }
}
