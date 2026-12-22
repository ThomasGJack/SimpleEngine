//! Règles à pas fixe : départ, pilotes, tours, classement, arrivée, replacement, caméra, sons.
//!
//! Tout l'état est dans l'ECS ; seul le sol (calculé d'après la scène) est gardé à côté, avec
//! l'empreinte des réglages dont il vient.

use std::sync::Arc;

use bevy_ecs::entity::Entity;
use bevy_ecs::query::With;
use bevy_ecs::resource::Resource;
use bevy_ecs::schedule::IntoScheduleConfigs;
use bevy_ecs::world::World;
use glam::{DVec3, Quat, Vec2, Vec3};
use se_audio::AudioEmitter;
use se_command::EntityId;
use se_core::{Engine, FixedStep, SessionHooks, SimLod};
use se_ecs::{Camera3d, EcsError, Model3d, SerializedComponents, Transform3d};
use se_net::{Bot, Player};
use se_script::{AudioRequest, ScriptActions, ScriptAudio};
use se_vehicle::{
    EngineHint, Ground, GroundResource, Placed, Seats, Surface, Vehicle, VehicleControls,
    VehicleHits, VehicleHush, VehicleKind, VehicleParams, VehicleState, Wall,
};

use crate::driver::{Driver, Traffic, drive, lane};
use crate::ground::RaceGround;
use crate::hud::{clock_text, update_hud};
use crate::scene::{SceneTrack, ground_on, read_track};
use crate::settings::{RaceGame, RaceMode, TrackPoint};
use crate::sim::{craft_on_road, grid_place, lap_length, start_line, state_at};
use crate::solid::SolidProp;
use crate::state::{
    CameraView, Phase, RaceCamera, RaceCar, RacePiece, RaceProgress, RaceState,
    register_race_components,
};

/// Actions d'`input.toml` lues par les jeux de voiture.
pub const ACTIONS: [&str; 10] = [
    "race_left",
    "race_right",
    "race_throttle",
    "race_brake",
    "race_handbrake",
    "race_respawn",
    "race_camera",
    "race_lights",
    "race_indicator_left",
    "race_indicator_right",
];

/// Boutons de conduite tenus, d'après les actions `held` du joueur.
#[must_use]
pub fn buttons(held: impl Fn(&str) -> bool) -> u8 {
    use se_vehicle::controls as c;
    [
        ("race_handbrake", c::BUTTON_HANDBRAKE),
        // Hors course aussi, la touche tenue remet la voiture sur ses roues.
        ("race_respawn", c::BUTTON_RIGHTING),
        ("race_lights", c::BUTTON_LIGHTS),
        ("race_indicator_left", c::BUTTON_INDICATOR_LEFT),
        ("race_indicator_right", c::BUTTON_INDICATOR_RIGHT),
    ]
    .into_iter()
    .filter(|(name, _)| held(name))
    .fold(0, |all, (_, bit)| all | bit)
}

/// Un joueur en réseau demande à être replacé.
#[derive(bevy_ecs::component::Component, Debug, Clone, Copy)]
struct AskRespawn;

/// Élan d'une voiture au moment de la pause, rendu à la reprise.
#[derive(bevy_ecs::component::Component, Debug, Clone)]
struct PausedMotion(VehicleState);

/// Le joueur `avatar` demande à être replacé sur la route au prochain tick.
pub(crate) fn ask_respawn(world: &mut World, avatar: Entity) {
    let Some(seated) = world.get::<se_vehicle::Seated>(avatar).copied() else {
        return;
    };
    if let Some(car) = se_vehicle::seats::entity_of(world, seated.vehicle) {
        world.entity_mut(car).insert(AskRespawn);
    }
}

/// Partie et compteur vus par la voiture de la place `slot`.
pub(crate) fn hud_of(world: &mut World, slot: u32) -> Option<(RaceState, crate::RaceHud)> {
    let (entity, game) = race_game(world)?;
    let ground = race_world(world)?;
    let state = world.get::<RaceState>(entity)?.clone();
    let list = cars(world);
    let hud = crate::hud::hud_for(&game, &state, &ground.track, &rows(&list), slot, GO);
    Some((state, hud))
}

/// Durée du « Partez ! » (s).
const GO: f32 = 1.2;
/// Attente des derniers une fois le joueur arrivé, ou du joueur une fois tous arrivés (s).
const LAST_CALL: f32 = 45.0;
/// Vitesse d'une voiture de la circulation (m/s).
const TRAFFIC_SPEED: f32 = 15.0;
/// Blocage près d'un poursuivant qui perd la poursuite (s).
const CAUGHT_AFTER: f32 = 3.0;

/// Sol de la course en cours et empreinte de la scène dont il vient.
#[derive(Resource, Clone)]
pub struct RaceWorld {
    /// Route et sol.
    pub ground: Arc<RaceGround>,
    digest: u64,
}

/// Présent sur un serveur : pas de caméra locale, les parties s'enchaînent toutes seules.
#[derive(Resource, Debug, Clone, Copy, Default)]
pub struct RaceServer;

/// Enveloppe partagée du sol pour la physique.
struct Shared(Arc<RaceGround>);

impl Ground for Shared {
    fn origin(&self) -> DVec3 {
        self.0.origin()
    }
    fn height(&self, x: f32, z: f32) -> f32 {
        self.0.height(x, z)
    }
    fn water_level(&self, x: f32, z: f32) -> Option<f32> {
        self.0.water_level(x, z)
    }
    fn push_out(&self, center: Vec2, radius: f32) -> Vec2 {
        self.0.push_out(center, radius)
    }
    fn surface(&self, x: f32, z: f32) -> Surface {
        self.0.surface(x, z)
    }
    fn touch(&self, body: &Placed<'_>) -> Option<Wall> {
        self.0.touch(body)
    }
    fn sweep_body(&self, body: &Placed<'_>, delta: Vec3) -> Option<(f32, Wall)> {
        self.0.sweep_body(body, delta)
    }
}

/// Installe les jeux de voiture dans un moteur : composants, véhicules, règles. Sans
/// [`RaceGame`] dans le monde, tout reste inactif. Sans effet si déjà fait.
///
/// # Errors
/// Nom de composant déjà pris.
pub fn install(engine: &mut Engine) -> Result<(), EcsError> {
    if engine.registry.contains("RaceGame") {
        return Ok(());
    }
    register_race_components(&mut engine.registry)?;
    se_audio::register_audio_components(&mut engine.registry)?;
    se_vehicle::install(engine)?;
    engine.add_fixed_systems(race_before.before(se_vehicle::vehicle_step_system));
    engine.add_fixed_systems(race_after.after(se_vehicle::vehicle_step_system));
    let mut hooks = engine
        .world
        .get_resource_or_insert_with(SessionHooks::default);
    hooks.reset("race", |world, _| {
        world.remove_resource::<RaceWorld>();
    });
    Ok(())
}

/// Entité du jeu et ses réglages.
#[must_use]
pub fn race_game(world: &mut World) -> Option<(Entity, RaceGame)> {
    let mut q = world.query::<(Entity, &RaceGame)>();
    q.iter(world).next().map(|(e, g)| (e, g.clone()))
}

/// Sol de la course de la scène, calculé au besoin ; aussi posé comme sol des véhicules.
/// `None` sans jeu de voiture ou avec un tracé impossible.
pub fn race_world(world: &mut World) -> Option<Arc<RaceGround>> {
    let SceneTrack {
        game,
        nodes,
        solids,
        digest,
    } = read_track(world)?;
    if let Some(old) = world.get_resource::<RaceWorld>()
        && old.digest == digest
    {
        let ground = old.ground.clone();
        // La même course, revenue par une annulation ou reçue du serveur : son sol est à elle.
        let owner = race_game(world).map(|(e, _)| e);
        if let Some(mut base) = world.get_resource_mut::<GroundResource>()
            && base.owner != owner
        {
            base.owner = owner;
        }
        return Some(ground);
    }
    let track =
        crate::Track::build_unchecked(&nodes, game.closed, game.banking.to_radians()).ok()?;
    let ground = Arc::new(
        ground_on(track, &game).with_obstacles(solids.iter().flat_map(SolidProp::obstacles)),
    );
    world.insert_resource(RaceWorld {
        ground: ground.clone(),
        digest,
    });
    let owner = race_game(world).map(|(e, _)| e);
    world.insert_resource(GroundResource {
        owner,
        ..GroundResource::new(Shared(ground.clone()))
    });
    Some(ground)
}

/// Sol d'une course décrite par ses composants, calculé d'avance et sans monde : un autre fil
/// peut le faire. `None` si un composant est illisible ou le tracé impossible.
#[must_use]
pub fn prepared_world(entities: &[SerializedComponents]) -> Option<RaceWorld> {
    fn read<T: serde::de::DeserializeOwned>(c: &SerializedComponents, name: &str) -> Option<T> {
        serde_json::from_value(c.get(name)?.clone()).ok()
    }
    let mut world = World::new();
    for c in entities {
        let place = || read::<Transform3d>(c, "Transform3d");
        if let Some(game) = read::<RaceGame>(c, "RaceGame") {
            world.spawn(game);
        } else if let Some(point) = read::<TrackPoint>(c, "TrackPoint") {
            world.spawn((point, place()?));
        } else if let Some(piece) = read::<RacePiece>(c, "RacePiece") {
            let mut entity = world.spawn((piece, place()?));
            if let Some(model) = read::<Model3d>(c, "Model3d") {
                entity.insert(model);
            }
        }
    }
    race_world(&mut world)?;
    world.remove_resource::<RaceWorld>()
}

/// Pose un sol calculé d'avance. [`race_world`] le reprend tel quel si la scène est la même, et
/// le recalcule sinon.
pub fn adopt_world(world: &mut World, prepared: RaceWorld) {
    world.insert_resource(GroundResource::new(Shared(prepared.ground.clone())));
    world.insert_resource(prepared);
}

/// Voiture de la course, lue une fois par tick.
#[derive(Debug, Clone)]
struct CarView {
    entity: Entity,
    car: RaceCar,
    params: VehicleParams,
    state: VehicleState,
    progress: RaceProgress,
    /// Conducteur réseau : ses entrées arrivent par le réseau.
    remote: bool,
}

/// Voitures dans l'ordre de la grille.
fn cars(world: &mut World) -> Vec<CarView> {
    let players: std::collections::HashSet<EntityId> = world
        .query_filtered::<(&EntityId, Option<&Bot>), With<Player>>()
        .iter(world)
        .filter(|(_, bot)| bot.is_none())
        .map(|(id, _)| *id)
        .collect();
    let mut q = world.query::<(
        Entity,
        &RaceCar,
        &Vehicle,
        Option<&VehicleState>,
        Option<&RaceProgress>,
        Option<&Seats>,
    )>();
    let mut out: Vec<CarView> = q
        .iter(world)
        .map(|(entity, car, vehicle, state, progress, seats)| CarView {
            entity,
            car: car.clone(),
            params: vehicle.params.clone(),
            state: state.copied().unwrap_or_default(),
            progress: progress.cloned().unwrap_or_default(),
            remote: seats
                .and_then(Seats::driver)
                .is_some_and(|d| players.contains(&d)),
        })
        .collect();
    out.sort_by(|a, b| {
        (a.car.traffic, a.car.slot, a.entity).cmp(&(b.car.traffic, b.car.slot, b.entity))
    });
    out
}

/// Pose une voiture à `s`, à l'arrêt.
fn put(world: &mut World, ground: &RaceGround, view: &CarView, s: f32, lateral: f32) {
    let state = state_at(ground, &view.params, s, lateral);
    let mut e = world.entity_mut(view.entity);
    let base = e.get::<Transform3d>().copied().unwrap_or_default();
    e.insert((state, state.transform(&base)));
}

/// Repose sur la route une voiture qui vient de changer de dimensions ; `at` : sa place (sinon
/// celle de la grille).
pub(crate) fn settle(world: &mut World, entity: Entity, at: Option<(f32, f32)>) {
    let Some(ground) = race_world(world) else {
        return;
    };
    if let Some(view) = cars(world).iter().find(|v| v.entity == entity) {
        let (s, lateral) = at.unwrap_or_else(|| grid_place(&ground.track, view.car.slot as usize));
        put(world, &ground, view, s, lateral);
    }
}

/// Tour de la voiture présentée au menu (degrés par seconde).
const SHOWROOM_TURN: f32 = 16.0;

/// Au menu, la voiture du joueur tourne sur elle-même devant une caméra fixe : on la voit de
/// tous les côtés sans que la caméra passe dans le décor ou dans les autres voitures. Rend le
/// cap de la grille (degrés), d'où regarde la caméra.
fn showroom(world: &mut World, ground: &RaceGround, player: &CarView, clock: f32) -> f32 {
    let (s, lateral) = grid_place(&ground.track, player.car.slot as usize);
    let mut state = state_at(ground, &player.params, s, lateral);
    let grid = state.yaw.to_degrees();
    state.yaw += (clock * SHOWROOM_TURN).to_radians() % std::f32::consts::TAU;
    let mut e = world.entity_mut(player.entity);
    let base = e.get::<Transform3d>().copied().unwrap_or_default();
    e.insert((state, state.transform(&base)));
    grid
}

/// Remet toutes les voitures sur la grille, compteurs à zéro.
fn line_up(world: &mut World, ground: &RaceGround, game: &RaceGame) {
    let track = &ground.track;
    let list = cars(world);
    let racers = list.iter().filter(|v| !v.car.traffic).count();
    for (i, view) in list.iter().enumerate() {
        let (s, lateral) = if view.car.traffic {
            // La circulation est répartie sur la route, loin de la grille.
            let share = (i - racers) as f32 + 1.0;
            let total = (list.len() - racers) as f32 + 1.0;
            let s = start_line(track) + lap_length(track) * share / total;
            (track.wrap(s), traffic_lane(track.sample(s).half))
        } else if game.mode == RaceMode::Pursuit && view.car.slot > 0 {
            // Les poursuivants partent plus loin derrière.
            let (s, lateral) = grid_place(track, view.car.slot as usize);
            (track.wrap(s - 25.0), lateral)
        } else {
            grid_place(track, view.car.slot as usize)
        };
        put(world, ground, view, s, lateral);
        let travelled = track.advance(start_line(track), s);
        world.entity_mut(view.entity).insert(RaceProgress {
            s,
            lateral,
            travelled,
            rank: view.car.slot + 1,
            ..RaceProgress::default()
        });
    }
}

fn traffic_lane(half: f32) -> f32 {
    half * 0.5
}

/// Lance une partie : voitures sur la grille, compte à rebours.
///
/// # Errors
/// Pas de jeu de voiture dans la scène, ou tracé impossible.
pub fn start_race(world: &mut World) -> Result<(), String> {
    let (entity, game) = race_game(world).ok_or(NO_GAME)?;
    let ground = race_world(world).ok_or(NO_TRACK)?;
    line_up(world, &ground, &game);
    let autopilot = world.get::<RaceState>(entity).is_some_and(|s| s.autopilot);
    world.entity_mut(entity).insert(RaceState {
        phase: Phase::Countdown,
        autopilot,
        ..RaceState::default()
    });
    if !game.music.is_empty() {
        audio(world, AudioRequest::Music { path: game.music });
    }
    Ok(())
}

/// Revient au menu, voitures sur la grille.
///
/// # Errors
/// Voir [`start_race`].
pub fn return_to_menu(world: &mut World) -> Result<(), String> {
    let (entity, game) = race_game(world).ok_or(NO_GAME)?;
    let ground = race_world(world).ok_or(NO_TRACK)?;
    line_up(world, &ground, &game);
    world.entity_mut(entity).insert(RaceState::default());
    Ok(())
}

const NO_GAME: &str = "pas de jeu de voiture dans la scène : en créer un avec race_create";
const NO_TRACK: &str = "tracé impossible : vérifier les points avec race_status";

fn audio(world: &mut World, request: AudioRequest) {
    if let Some(mut queue) = world.get_resource_mut::<ScriptAudio>() {
        queue.push(request);
    }
}

fn play(world: &mut World, sound: &str) {
    audio(
        world,
        AudioRequest::Play {
            bus: "effects".to_owned(),
            path: format!("audio/race/{sound}.wav"),
        },
    );
}

/// Entrées du joueur local, d'après ses actions.
fn player_controls(world: &World) -> Option<VehicleControls> {
    let actions = world.get_resource::<ScriptActions>()?;
    if !actions.contains("race_throttle") {
        return None;
    }
    let held = |name: &str| i8::from(actions.pressed(name));
    Some(VehicleControls {
        steer: held("race_right") - held("race_left"),
        throttle: held("race_throttle") - held("race_brake"),
        buttons: buttons(|name| actions.pressed(name)),
    })
}

/// Avant la physique : étapes de la partie, entrées du joueur et des pilotes.
fn race_before(world: &mut World) {
    let Some((entity, game)) = race_game(world) else {
        return;
    };
    let Some(ground) = race_world(world) else {
        return;
    };
    let dt = world.get_resource::<FixedStep>().map_or(0.05, |s| s.0);
    let mut state = match world.get::<RaceState>(entity) {
        Some(s) => s.clone(),
        None => {
            line_up(world, &ground, &game);
            RaceState {
                // Rien à préparer en conduite libre.
                phase: if game.mode == RaceMode::FreeRoam {
                    Phase::Racing
                } else {
                    Phase::Menu
                },
                ..RaceState::default()
            }
        }
    };
    let list = cars(world);
    if list
        .iter()
        .any(|v| world.get::<RaceProgress>(v.entity).is_none())
    {
        line_up(world, &ground, &game);
    }
    let before = state.clock;
    if !state.paused {
        state.clock += dt;
    }
    if state.phase == Phase::Countdown {
        // Un bip par seconde restante, un plus aigu au départ.
        let left = |clock: f32| (game.countdown - clock).ceil();
        if state.clock >= game.countdown {
            state.phase = Phase::Racing;
            state.clock = 0.0;
            play(world, "depart");
        } else if before == 0.0 || left(before) != left(state.clock) {
            play(world, "bip");
        }
    }
    let phase = state.phase;
    let paused = state.paused;
    let autopilot = state.autopilot;
    world.entity_mut(entity).insert(state);
    let moving = !paused && matches!(phase, Phase::Racing | Phase::Finished);

    let track = &ground.track;
    let player = list.iter().find(|v| !v.car.traffic && v.car.slot == 0);
    let target = player.map(|p| (p.progress.s, p.progress.lateral, p.state.speed));
    let others: Vec<(Entity, f32, f32, f32)> = list
        .iter()
        .map(|v| (v.entity, v.progress.s, v.progress.lateral, v.state.speed))
        .collect();
    let local = player_controls(world);
    // Sur un serveur, une place sans joueur est tenue par l'IA, la première comprise.
    let server = world.contains_resource::<RaceServer>();
    for view in &list {
        let mut e = world.entity_mut(view.entity);
        e.remove::<SimLod>();
        if moving && let Some(PausedMotion(state)) = e.take::<PausedMotion>() {
            e.insert(state);
        }
        if !moving {
            // Freinée sur la grille ou en pause : elle ne bouge pas du tout.
            if !paused {
                e.remove::<PausedMotion>();
            } else if !e.contains::<PausedMotion>()
                && let Some(state) = e.get::<VehicleState>().cloned()
            {
                e.insert(PausedMotion(state));
            }
            hold(&mut e);
            continue;
        }
        if view.remote {
            continue;
        }
        let mut progress = view.progress.clone();
        let human = !server
            && view.car.slot == 0
            && !view.car.traffic
            && !autopilot
            && progress.finish == 0.0;
        progress.human = human && local.is_some();
        let controls = if human {
            local.unwrap_or_default()
        } else if let Some(car) = craft_on_road(&view.params, &view.state) {
            let at = track.locate(view.state.exact());
            let traffic: Vec<Traffic> = others
                .iter()
                .filter(|o| o.0 != view.entity)
                .map(|(_, s, lateral, speed)| Traffic {
                    ahead: track.advance(at.s, *s),
                    lateral: *lateral,
                    speed: *speed,
                })
                .filter(|t| t.ahead.abs() < 90.0)
                .collect();
            let driver = pilot(
                &game,
                view,
                target.map(|t| (track.advance(at.s, t.0), t.1, t.2)),
                autopilot,
                at.sample.half,
            );
            let chasing = game.mode == RaceMode::Pursuit && view.car.slot > 0;
            let input = drive(
                track,
                &at,
                &car,
                &view.state,
                &driver,
                // Un poursuivant vise le joueur au lieu de l'éviter.
                if chasing { &[] } else { &traffic },
                &mut progress.debt,
                dt,
            );
            VehicleControls {
                steer: input.x,
                throttle: input.y,
                buttons: input.buttons,
            }
        } else {
            VehicleControls::default()
        };
        world.entity_mut(view.entity).insert((controls, progress));
    }
}

/// Immobilise une voiture à sa place.
fn hold(e: &mut bevy_ecs::world::EntityWorldMut<'_>) {
    e.insert(VehicleControls::default());
    if let Some(mut s) = e.get_mut::<VehicleState>()
        && (s.velocity != Vec3::ZERO || s.speed != 0.0)
    {
        s.velocity = Vec3::ZERO;
        s.speed = 0.0;
        s.yaw_rate = 0.0;
    }
}

/// Caractère du pilote d'une voiture : adversaire, circulation, poursuivant ou IA d'essai.
fn pilot(
    game: &RaceGame,
    view: &CarView,
    target: Option<(f32, f32, f32)>,
    autopilot: bool,
    half: f32,
) -> Driver {
    if view.car.traffic {
        return Driver {
            skill: 0.6,
            offset: traffic_lane(half),
            limit: TRAFFIC_SPEED,
        };
    }
    if view.car.slot == 0 && autopilot {
        return Driver::new(1.0);
    }
    let skill = game.opponent_skill();
    // Chacun son niveau et sa trajectoire, à peine différents : le peloton s'étire.
    let nth = view.car.slot as f32;
    let spread = 0.05 * ((nth * 0.618).fract() - 0.5);
    if game.mode == RaceMode::Pursuit
        && let Some((ahead, lateral, speed)) = target
    {
        let close = ahead.abs() < 45.0;
        return Driver {
            skill: (skill + spread + 0.05).clamp(0.4, 1.0),
            offset: if close {
                lateral
            } else {
                ((nth * 0.382).fract() - 0.5) * 3.0
            },
            // Rattrape, puis reste au contact au lieu de doubler.
            limit: if ahead < 1.0 {
                (speed - 2.0).max(0.0)
            } else {
                f32::INFINITY
            },
        };
    }
    Driver {
        skill: (skill + spread).clamp(0.4, 1.0),
        offset: lane(view.params.kind(), view.car.slot, half),
        limit: f32::INFINITY,
    }
}

/// Compteur et caméra à jour sans faire avancer la partie : pour montrer un jeu en pause, ou
/// qui vient d'être créé ou retouché.
pub fn refresh_view(world: &mut World) {
    let Some((entity, game)) = race_game(world) else {
        return;
    };
    let Some(ground) = race_world(world) else {
        return;
    };
    let state = world.get::<RaceState>(entity).cloned().unwrap_or_default();
    let list = cars(world);
    // En ligne, les pilotes sont sur le serveur, qui envoie le compteur : ne pas l'effacer.
    if list.is_empty() {
        return;
    }
    let rows = rows(&list);
    update_hud(world, entity, &game, &state, &ground.track, &rows, GO);
    follow(world, &list, &ground, &state, false, 0.0);
}

/// Après la physique : chocs, progression, arrivée, replacement, affichage, caméra.
fn race_after(world: &mut World) {
    let Some((entity, game)) = race_game(world) else {
        return;
    };
    let Some(ground) = world.get_resource::<RaceWorld>().map(|w| w.ground.clone()) else {
        return;
    };
    let Some(mut state) = world.get::<RaceState>(entity).cloned() else {
        return;
    };
    let dt = world.get_resource::<FixedStep>().map_or(0.05, |s| s.0);
    // Fronts des touches « replacer » et « caméra ».
    let held = world.get_resource::<ScriptActions>().map_or(0, |a| {
        u8::from(a.pressed("race_respawn")) | u8::from(a.pressed("race_camera")) << 1
    });
    let edges = held & !state.held;
    if held != state.held {
        state.held = held;
        world.entity_mut(entity).insert(state.clone());
    }
    let running = !state.paused && matches!(state.phase, Phase::Racing | Phase::Finished);
    if running {
        bump(world);
        let list = progress(world, &ground, &game, &state, edges & 1 != 0, dt);
        if state.phase == Phase::Racing && finished(&game, &mut state, &list, dt) {
            state.phase = Phase::Finished;
            state.clock = 0.0;
            play(world, "arrivee");
        }
        world.entity_mut(entity).insert(state.clone());
    }
    let list = cars(world);
    update_hud(
        world,
        entity,
        &game,
        &state,
        &ground.track,
        &rows(&list),
        GO,
    );
    if !world.contains_resource::<RaceServer>() {
        follow(world, &list, &ground, &state, edges & 2 != 0, dt);
        engines(world, &list, &state);
    }
}

/// Ligne de classement d'une voiture.
#[derive(Debug, Clone)]
pub(crate) struct Row {
    pub name: String,
    pub slot: u32,
    pub progress: RaceProgress,
    pub speed: f32,
    pub top_speed: f32,
    /// Consigne d'un véhicule à terre ou retourné.
    pub down: &'static str,
}

fn rows(list: &[CarView]) -> Vec<Row> {
    let mut rows: Vec<Row> = list
        .iter()
        .filter(|v| !v.car.traffic)
        .map(|v| Row {
            name: v.car.name.clone(),
            slot: v.car.slot,
            progress: v.progress.clone(),
            speed: v.state.speed,
            top_speed: v.params.top_speed(),
            down: down(v),
        })
        .collect();
    rows.sort_by_key(|r| r.progress.rank);
    rows
}

/// Coque en l'air ou bateau couché sur le flanc : il ne se redresse pas tout seul.
fn overturned(view: &CarView) -> bool {
    view.params.kind() == VehicleKind::Boat && view.state.roll.cos() * view.state.pitch.cos() < 0.2
}

/// Consigne affichée à qui est tombé.
fn down(view: &CarView) -> &'static str {
    if view.state.land.fallen {
        "Accélérez pour vous relever"
    } else if overturned(view) {
        "Retourné : remise à flot…"
    } else {
        ""
    }
}

/// Son d'un choc qui touche la voiture du joueur.
fn bump(world: &mut World) {
    let loud = world
        .get_resource::<VehicleHits>()
        .into_iter()
        .flat_map(|hits| &hits.0)
        .filter(|hit| hit.speed > 2.5)
        .flat_map(|hit| [hit.a, hit.b])
        .any(|e| {
            world
                .get::<RaceCar>(e)
                .is_some_and(|c| c.slot == 0 && !c.traffic)
        });
    if loud {
        play(world, "choc");
    }
}

/// Avance, tours, places, replacement. Rend les voitures à jour.
fn progress(
    world: &mut World,
    ground: &RaceGround,
    game: &RaceGame,
    state: &RaceState,
    respawn: bool,
    dt: f32,
) -> Vec<CarView> {
    let track = &ground.track;
    let lap = lap_length(track);
    let laps = game.lap_count();
    let mut list = cars(world);
    let mut sounds = Vec::new();
    for view in &mut list {
        let over = overturned(view);
        let p = &mut view.progress;
        let s = &view.state;
        let at = track.locate(s.exact());
        let step = track.advance(p.s, at.s);
        // Un raccourci d'une branche à l'autre de la route ne fait pas avancer.
        let honest = step.abs() < 12.0;
        if honest {
            p.travelled += step;
            p.s = at.s;
        }
        p.lateral = at.lateral;
        let forward = Vec2::new(s.velocity.x, s.velocity.z).dot(at.sample.dir);
        p.wrong = if forward < -3.0 && honest {
            p.wrong + dt
        } else {
            0.0
        };
        let far = !honest || at.distance > at.sample.half + 30.0;
        // Un bateau est chez lui dans l'eau.
        let wet = !ground.water && s.has(se_vehicle::FLAG_IN_WATER);
        let stuck = s.ground_speed() < 1.0 && !view.remote && !p.human;
        // Moto relevée à contresens, ou voiture qui pousse un mur : elle bouge sans avancer.
        let astray = forward < 1.0 && !view.remote && !p.human;
        p.lost = if far || wet || stuck || over || astray {
            p.lost + dt
        } else {
            0.0
        };

        let racing = state.phase == Phase::Racing && !view.car.traffic;
        let counted = !matches!(game.mode, RaceMode::FreeRoam | RaceMode::Pursuit);
        if racing && counted && p.finish == 0.0 && p.travelled >= lap * (p.laps + 1) as f32 {
            p.laps += 1;
            p.last_lap = state.clock - p.lap_start;
            p.lap_start = state.clock;
            if p.best_lap == 0.0 || p.last_lap < p.best_lap {
                p.best_lap = p.last_lap;
            }
            if view.car.slot == 0 {
                sounds.push("tour");
            }
            if p.laps >= laps {
                p.finish = state.clock.max(dt);
            }
        }
        if racing && game.mode == RaceMode::Drift && p.finish == 0.0 {
            p.score += drift_points(s, at.distance <= at.sample.half + 1.0, dt);
        }
        let asked = respawn && view.car.slot == 0 && !view.car.traffic && !view.remote
            || world.entity_mut(view.entity).take::<AskRespawn>().is_some();
        let limit = if wet {
            1.0
        } else if over {
            2.0
        } else {
            3.0
        };
        let free = matches!(game.mode, RaceMode::FreeRoam) && !wet && !stuck && !over && !astray;
        if asked || (p.lost > limit && !free) {
            p.lost = 0.0;
            p.respawns += 1;
            p.debt = 0.0;
            let (s, lateral) = (p.s, p.lateral.clamp(-3.0, 3.0));
            put(world, ground, view, s, lateral);
        }
    }
    // Classement : arrivés d'abord, puis par distance (ou points).
    let mut order: Vec<usize> = (0..list.len()).filter(|i| !list[*i].car.traffic).collect();
    let drift = game.mode == RaceMode::Drift;
    order.sort_by(|a, b| {
        let (a, b) = (&list[*a], &list[*b]);
        let (pa, pb) = (&a.progress, &b.progress);
        if drift {
            return pb
                .score
                .total_cmp(&pa.score)
                .then(a.car.slot.cmp(&b.car.slot));
        }
        let done = |p: &RaceProgress| if p.finish > 0.0 { p.finish } else { f32::MAX };
        done(pa)
            .total_cmp(&done(pb))
            .then(pb.travelled.total_cmp(&pa.travelled))
            .then(a.car.slot.cmp(&b.car.slot))
    });
    // Une fois tout le monde fixé, les places d'arrivée ne bougent plus : `finish` les tient.
    for (rank, i) in order.into_iter().enumerate() {
        list[i].progress.rank = rank as u32 + 1;
    }
    for view in &list {
        world.entity_mut(view.entity).insert(view.progress.clone());
    }
    for sound in sounds {
        play(world, sound);
    }
    list
}

/// Points de dérapage d'un tick : angle de glisse × vitesse, sur la route.
fn drift_points(s: &VehicleState, on_road: bool, dt: f32) -> f32 {
    let speed = s.ground_speed();
    if !on_road || speed < 7.0 {
        return 0.0;
    }
    let right = Vec3::new(s.yaw.cos(), 0.0, -s.yaw.sin());
    let slip = (s.velocity.dot(right).abs() / speed).asin();
    if slip < 0.12 {
        0.0
    } else {
        slip.min(1.0) * speed * 12.0 * dt
    }
}

/// La partie est-elle finie ? Met à jour l'état d'une poursuite.
fn finished(game: &RaceGame, state: &mut RaceState, list: &[CarView], dt: f32) -> bool {
    let racers: Vec<&CarView> = list.iter().filter(|v| !v.car.traffic).collect();
    let Some(player) = racers.first() else {
        return false;
    };
    match game.mode {
        RaceMode::FreeRoam => false,
        RaceMode::Pursuit => {
            let near = racers
                .iter()
                .skip(1)
                .any(|v| v.state.exact().distance(player.state.exact()) < 7.0);
            state.caught = if near && player.state.ground_speed() < 4.0 {
                state.caught + dt
            } else {
                (state.caught - dt * 0.5).max(0.0)
            };
            state.escaped = state.clock >= game.duration;
            state.escaped || state.caught > CAUGHT_AFTER
        }
        RaceMode::Race | RaceMode::TimeTrial | RaceMode::Drift => {
            // En réseau, on attend tous les joueurs ; en solo, l'arrivée du joueur suffit.
            let humans: Vec<&&CarView> = racers.iter().filter(|v| v.remote).collect();
            let done = |v: &CarView| v.progress.finish > 0.0;
            let first = racers
                .iter()
                .filter(|v| done(v))
                .map(|v| v.progress.finish)
                .fold(f32::MAX, f32::min);
            if humans.is_empty() {
                done(player)
                    || racers.iter().skip(1).all(|v| done(v))
                        && racers.len() > 1
                        && state.clock > first + LAST_CALL
            } else {
                humans.iter().all(|v| done(v)) || state.clock > first + LAST_CALL
            }
        }
    }
}

/// Caméra : suit la voiture du joueur, tourne autour de la grille au menu.
fn follow(
    world: &mut World,
    list: &[CarView],
    ground: &RaceGround,
    state: &RaceState,
    switch: bool,
    dt: f32,
) {
    let Some(player) = list.iter().find(|v| !v.car.traffic && v.car.slot == 0) else {
        return;
    };
    let menu = state.phase == Phase::Menu;
    let grid = if menu {
        showroom(world, ground, player, state.clock)
    } else {
        0.0
    };
    let mut q = world.query::<(&mut RaceCamera, &mut Camera3d, &mut Transform3d)>();
    let Some((mut rig, mut camera, mut transform)) = q.iter_mut(world).next() else {
        return;
    };
    if switch {
        rig.view = rig.view.next();
    }
    let car = &player.state;
    // La caméra regarde un peu là où va la voiture, pas seulement là où pointe son nez.
    let wanted = car.yaw.to_degrees();
    let turn = |from: f32, to: f32| (to - from + 180.0).rem_euclid(360.0) - 180.0;
    let settle = state.phase == Phase::Countdown && state.clock < dt * 1.5;
    rig.yaw = if menu {
        grid
    } else if settle {
        wanted
    } else {
        rig.yaw + turn(rig.yaw, wanted) * (1.0 - (-dt * 5.0).exp())
    };
    let (eye, rotation) = camera_pose(&rig, car.exact(), car.rotation(), menu, ground);
    camera.target = None;
    transform.set_position(eye);
    transform.rotation = rotation;
}

/// Pose de la caméra `rig` (œil et angles en degrés) pour une voiture en `position`.
#[must_use]
pub fn camera_pose(
    rig: &RaceCamera,
    place: DVec3,
    rotation: Quat,
    menu: bool,
    ground: &RaceGround,
) -> (DVec3, Vec3) {
    // Mesurée depuis la voiture : exacte même loin du centre du monde.
    let position = Vec3::ZERO;
    let yaw = rig.yaw.to_radians();
    let forward = Vec3::new(-yaw.sin(), 0.0, -yaw.cos());
    let (eye, look) = match (rig.view, menu) {
        // Devant la grille ; la voiture est à droite de l'image, le menu à gauche.
        (_, true) => {
            let side = forward.cross(Vec3::Y);
            (
                position + forward * 6.4 + side * 1.2 + Vec3::Y * 1.3,
                position + side * 1.5 + Vec3::Y * 0.1,
            )
        }
        (CameraView::Poursuite, _) => (
            position - forward * rig.distance + Vec3::Y * rig.height,
            position + forward * 4.0 + Vec3::Y * 0.75,
        ),
        (CameraView::Capot, _) => (
            position + rotation * Vec3::new(0.0, 0.62, -0.35),
            position + rotation * Vec3::new(0.0, 0.45, -12.0),
        ),
        (CameraView::Haut, _) => (
            position + Vec3::new(0.0, 46.0, 14.0),
            position + forward * 3.0,
        ),
    };
    // Jamais sous le sol, ni sous l'eau.
    let there = place - ground.track.origin + eye.as_dvec3();
    let (x, z) = (there.x as f32, there.z as f32);
    let floor = ground
        .height(x, z)
        .max(ground.water_level(x, z).unwrap_or(f32::MIN));
    let eye = eye.with_y(eye.y.max(floor + 0.6 - place.y as f32));
    (place + eye.as_dvec3(), se_ecs::look_rotation(look - eye))
}

/// Coups d'accélérateur du pilote `slot` sur la grille, `clock` secondes après le début du
/// compte à rebours : chacun à son rythme.
#[must_use]
pub fn grid_throttle(slot: u32, clock: f32) -> f32 {
    let nth = slot as f32;
    let beat = (clock * (0.8 + 0.35 * (nth * 0.618).fract()) + nth * 0.382).fract();
    if beat < 0.32 {
        0.45 + 0.5 * (nth * 0.277).fract()
    } else {
        0.0
    }
}

/// Ce que le bruit des voitures ne peut pas deviner : moteurs tournant au ralenti dans le menu,
/// coups d'accélérateur sur la grille, silence en pause.
fn engines(world: &mut World, list: &[CarView], state: &RaceState) {
    world.insert_resource(VehicleHush(state.paused));
    let held = !matches!(state.phase, Phase::Racing | Phase::Finished);
    let pedal = player_controls(world).map(|c| f32::from(c.throttle.max(0)));
    for view in list {
        let throttle = (state.phase == Phase::Countdown && !view.car.traffic).then(|| {
            pedal
                .filter(|_| view.car.slot == 0 && !state.autopilot)
                .unwrap_or_else(|| grid_throttle(view.car.slot, state.clock))
        });
        let hint = EngineHint {
            running: Some(true),
            throttle: throttle.or(held.then_some(0.0)),
            held,
        };
        let mut car = world.entity_mut(view.entity);
        if car.get::<EngineHint>() != Some(&hint) {
            car.insert(hint);
        }
        forget_loop(&mut car);
    }
    let camera = world
        .query_filtered::<Entity, With<RaceCamera>>()
        .iter(world)
        .next();
    if let Some(camera) = camera {
        forget_loop(&mut world.entity_mut(camera));
    }
}

/// Retire le bruit en boucle qu'une ancienne partie enregistrée garde sur ses
/// voitures : le moteur est maintenant calculé.
fn forget_loop(entity: &mut bevy_ecs::world::EntityWorldMut<'_>) {
    let old = ["audio/race/moteur.wav", "audio/race/crissement.wav"];
    if entity
        .get::<AudioEmitter>()
        .is_some_and(|a| old.contains(&a.sound.as_str()))
    {
        entity.remove::<AudioEmitter>();
    }
}

/// Résumé d'une partie, pour l'IA.
#[must_use]
pub fn race_report(world: &mut World) -> Option<serde_json::Value> {
    let (entity, game) = race_game(world)?;
    let state = world.get::<RaceState>(entity).cloned().unwrap_or_default();
    let list = cars(world);
    let standings: Vec<serde_json::Value> = rows(&list)
        .iter()
        .map(|r| {
            let p = &r.progress;
            let mut row = serde_json::json!({
                "rank": p.rank,
                "name": r.name,
                "laps": p.laps,
                "travelled_m": p.travelled.round(),
                "speed_kmh": (r.speed * 3.6).round(),
            });
            let mut set = |key: &str, on: bool, value: serde_json::Value| {
                if on {
                    row[key] = value;
                }
            };
            set("player", r.slot == 0, true.into());
            set("best_lap", p.best_lap > 0.0, clock_text(p.best_lap).into());
            set("finish", p.finish > 0.0, clock_text(p.finish).into());
            set("score", p.score > 0.0, p.score.round().into());
            set("respawns", p.respawns > 0, p.respawns.into());
            row
        })
        .collect();
    Some(serde_json::json!({
        "title": game.title,
        "mode": game.mode.name(),
        "phase": state.phase.label(),
        "clock": clock_text(state.clock),
        "laps": game.lap_count(),
        "autopilot": state.autopilot,
        "standings": standings,
    }))
}
