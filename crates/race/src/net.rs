//! Jeu de voiture en ligne : le serveur assoit chaque joueur dans une voiture libre (l'IA
//! tient les autres), enchaîne les parties et envoie le compteur ; le client reconstruit la
//! route et le décor chez lui, à l'identique, depuis les réglages et les points.

use std::collections::{BTreeMap, HashMap};

use glam::DVec3;
use se_command::EntityId;
use se_core::Engine;
use se_ecs::entity::Entity;
use se_ecs::query::{With, Without};
use se_ecs::world::World;
use se_ecs::{Model3d, Name, PlayerCamera, SerializedComponents};
use se_net::{
    Bot, ControlHook, ControlState, MoveInput, NetServer, Player, Replicated, ServerConfig,
    ServerEvent,
};
use se_vehicle::controls::BUTTON_USE;
use se_vehicle::seats::{ensure_id, enter_vehicle};
use se_vehicle::{Seated, Seats, VehicleControlHook};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::garage::{CarChoice, dress, racer};
use crate::scene::{BuiltFile, build_cars, build_road, ground_of, read_track};
use crate::settings::{CarSpec, RaceGame};
use crate::sim::grid_place;
use crate::state::{
    Phase, PieceKind, RaceCamera, RaceCar, RaceHud, RacePiece, RaceProgress, RaceState,
};
use crate::systems::{RaceServer, hud_of, race_game, race_world, return_to_menu, start_race};
use crate::track::Node;
use crate::{HUD_NAME, RaceError};

/// Réglages et points de la course, envoyés à l'arrivée d'un joueur.
pub const COURSE_KIND: &str = "race_course";
/// Étape et compteur, envoyés à chaque joueur.
pub const STATE_KIND: &str = "race_state";
/// Le joueur demande à être replacé sur la route.
pub const RESPAWN_KIND: &str = "race_respawn";

/// Le joueur demande une voiture et une couleur ([`CarChoice`]) ; le serveur répond sous le même
/// nom par un texte : vide si c'est accepté, sinon la raison du refus.
pub const CHOICE_KIND: &str = "race_choice";
/// Voitures peintes par leurs joueurs, dont chacun doit fabriquer le modèle ([`CarSpec`]).
pub const PAINTED_KIND: &str = "race_painted";

/// Distance (m) sous laquelle une voiture n'a pas quitté la grille.
const STILL: f32 = 3.0;

/// Ticks entre deux envois du compteur (4 par seconde à 20 Hz).
const STATE_EVERY: u64 = 5;
/// Résultats affichés avant la partie suivante (s).
pub const RESULTS: f32 = 12.0;
/// Temps laissé au premier joueur pour charger le circuit (s), avant le compte à rebours.
const FIRST_WAIT: f32 = 6.0;

/// Point de route sur le réseau.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
struct WireNode {
    p: [f64; 3],
    w: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    b: Option<f32>,
}

/// Course annoncée par le serveur.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Course {
    /// Réglages.
    pub game: RaceGame,
    /// Caméra qui suit la voiture.
    #[serde(default)]
    pub camera: RaceCamera,
    /// Réglages fins de cette caméra, si le jeu en a.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub player_camera: Option<PlayerCamera>,
    nodes: Vec<WireNode>,
}

impl Course {
    /// Course de réglages `game` et de points `nodes`.
    #[must_use]
    pub fn new(game: RaceGame, camera: RaceCamera, nodes: &[Node]) -> Self {
        let wire = |n: &Node| WireNode {
            p: n.position.to_array(),
            w: n.width,
            b: n.bank,
        };
        Self {
            game,
            camera,
            player_camera: None,
            nodes: nodes.iter().map(wire).collect(),
        }
    }

    /// Points de la route.
    #[must_use]
    pub fn nodes(&self) -> Vec<Node> {
        let node = |n: &WireNode| Node {
            position: DVec3::from(n.p),
            width: n.w,
            bank: n.b,
        };
        self.nodes.iter().map(node).collect()
    }

    /// Ce que le client pose chez lui : l'entité du jeu, les points, la route et son décor.
    /// Les fichiers comprennent les voitures, que le serveur ne désigne que par leur chemin.
    ///
    /// # Errors
    /// Réglages ou tracé refusés.
    pub fn build(&self) -> Result<(Vec<SerializedComponents>, Vec<BuiltFile>), RaceError> {
        let nodes = self.nodes();
        let ground = ground_of(&self.game, &nodes)?;
        let road = build_road(&self.game, &nodes, &ground);
        let mut files = road.files;
        files.extend(build_cars(&self.game, &ground)?.files);
        let mut entities = vec![components(json!({
            "Name": HUD_NAME,
            "RaceGame": self.game,
            "RaceState": RaceState::default(),
            "RaceHud": RaceHud::default(),
        }))];
        entities.extend(nodes.iter().enumerate().map(|(i, n)| {
            components(json!({
                "TrackPoint": { "index": i, "width": n.width, "bank": n.bank.map(f32::to_degrees) },
                "Transform3d": { "translation": n.position.to_array() },
            }))
        }));
        entities.extend(road.entities);
        Ok((entities, files))
    }
}

fn components(value: Value) -> SerializedComponents {
    match value {
        Value::Object(map) => map.into_iter().collect(),
        _ => SerializedComponents::default(),
    }
}

/// Étape et compteur reçus par un joueur.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StateMessage {
    /// Étape de la partie.
    pub phase: Phase,
    /// Temps passé dans l'étape (s).
    pub clock: f32,
    /// Place du joueur sur la grille.
    pub slot: u32,
    /// Compteur.
    pub hud: RaceHud,
}

/// Conduite en course : comme les autres véhicules, sauf que l'on ne descend pas de voiture
/// et que rien ne bouge avant le départ.
struct RaceHook(VehicleControlHook);

impl ControlHook for RaceHook {
    fn apply_input(
        &mut self,
        world: &mut World,
        avatar: Entity,
        input: MoveInput,
        dt: f32,
    ) -> bool {
        let moving = world
            .query::<&RaceState>()
            .iter(world)
            .next()
            .is_some_and(|s| matches!(s.phase, Phase::Racing | Phase::Finished) && !s.paused);
        if !moving || world.get::<Seated>(avatar).is_none() {
            // Pas de promenade à pied sur la grille.
            return true;
        }
        let input = MoveInput {
            buttons: input.buttons & !BUTTON_USE,
            ..input
        };
        self.0.apply_input(world, avatar, input, dt)
    }

    fn control_state(&mut self, world: &World, avatar: Entity) -> Option<ControlState> {
        self.0.control_state(world, avatar)
    }
}

/// Jeu de voiture tenu par un serveur.
#[derive(Debug)]
pub struct RaceHost {
    course: Value,
    digest: u64,
    tick: u64,
    phase: Phase,
    /// Voiture demandée par chaque joueur, gardée d'une partie à l'autre.
    choices: HashMap<u64, CarChoice>,
    /// Voiture donnée à chaque place, si ce n'est pas celle du jeu.
    dressed: BTreeMap<u32, CarSpec>,
}

/// Joueurs connectés, assis ou non.
fn clients(world: &mut World) -> Vec<u64> {
    world
        .query_filtered::<&Player, Without<Bot>>()
        .iter(world)
        .map(|p| p.client_id)
        .collect()
}

impl RaceHost {
    /// Prépare la scène chargée si c'est un jeu de voiture (`None` sinon) : la route et son
    /// décor ne passent pas par le réseau.
    ///
    /// # Errors
    /// Réglages ou tracé impossibles.
    pub fn from_scene(engine: &mut Engine) -> Result<Option<Self>, RaceError> {
        let Some(track) = read_track(&mut engine.world) else {
            return Ok(None);
        };
        ground_of(&track.game, &track.nodes)?;
        engine.world.insert_resource(RaceServer);
        let world = &mut engine.world;
        race_world(world);
        let host = Self {
            course: course_value(world, &track.game, &track.nodes)?,
            digest: track.digest,
            tick: 0,
            phase: Phase::Menu,
            choices: HashMap::new(),
            dressed: BTreeMap::new(),
        };
        hide_local(world);
        Ok(Some(host))
    }

    /// Les avatars sont en 3D (assis dans la voiture, ils la suivent) ; leur modèle ne sert pas.
    pub fn configure(&self, config: &mut ServerConfig) {
        if config.player_model.is_none() {
            config.player_model = Some("@cube".to_owned());
        }
    }

    /// Branche la conduite de course (à la place de celle des véhicules ordinaires).
    pub fn attach(&self, net: &mut NetServer) {
        net.set_control_hook(Box::new(RaceHook(VehicleControlHook)));
    }

    /// Arrivées : le circuit à construire chez le joueur.
    pub fn on_events(&self, net: &mut NetServer, world: &mut World, events: &[ServerEvent]) {
        for event in events {
            let ServerEvent::PlayerJoined {
                client_id, net_id, ..
            } = event
            else {
                continue;
            };
            net.send_extension(*client_id, COURSE_KIND, self.course.clone());
            if let Some(painted) = self.painted() {
                net.send_extension(*client_id, PAINTED_KIND, painted);
            }
            // Le pilote est caché dans sa voiture.
            if let Some(entity) = net.entity_of(*net_id) {
                world.entity_mut(entity).remove::<Model3d>();
            }
        }
    }

    /// À appeler souvent : place les joueurs, enchaîne les parties, envoie les compteurs.
    pub fn pump(&mut self, net: &mut NetServer, engine: &mut Engine) {
        for message in net.drain_extensions_of(RESPAWN_KIND) {
            if let Some(avatar) = net.entity_of(message.net_id) {
                crate::systems::ask_respawn(&mut engine.world, avatar);
            }
        }
        for message in net.drain_extensions_of(CHOICE_KIND) {
            let answer = self.choose(&mut engine.world, message.client_id, message.payload);
            net.send_extension(
                message.client_id,
                CHOICE_KIND,
                Value::String(answer.err().unwrap_or_default()),
            );
        }
        let tick = engine.tick_count();
        if tick == self.tick {
            return;
        }
        self.tick = tick;
        let world = &mut engine.world;
        let players = self.seat_players(world);
        let Some((entity, _)) = race_game(world) else {
            return;
        };
        let state = world.get::<RaceState>(entity).cloned().unwrap_or_default();
        let result = match state.phase {
            Phase::Menu if !players.is_empty() => start_race(world).map(|()| {
                if let Some(mut s) = world.get_mut::<RaceState>(entity) {
                    s.clock = -FIRST_WAIT;
                }
            }),
            Phase::Finished if players.is_empty() || state.clock < RESULTS => Ok(()),
            Phase::Finished => start_race(world),
            Phase::Countdown | Phase::Racing if players.is_empty() => return_to_menu(world),
            _ => Ok(()),
        };
        if let Err(e) = result {
            eprintln!("jeu de voiture : {e}");
        }
        let phase = world
            .get::<RaceState>(entity)
            .map_or(Phase::Menu, |s| s.phase);
        if phase != Phase::Finished && self.dress_cars(world, &players) {
            let painted = self.painted().unwrap_or_else(|| json!([]));
            for client_id in clients(world) {
                net.send_extension(client_id, PAINTED_KIND, painted.clone());
            }
        }
        if phase == Phase::Finished
            && self.phase != phase
            && let Some((_, hud)) = hud_of(world, 0)
        {
            let lines = hud.standings.iter().map(|l| l.trim_matches(['›', ' ']));
            let lines: Vec<&str> = lines.filter(|l| !l.is_empty()).collect();
            eprintln!("course terminée : {}", lines.join(" · "));
        }
        if tick.is_multiple_of(STATE_EVERY) || phase != self.phase {
            self.phase = phase;
            for (client_id, slot) in players {
                let Some((state, hud)) = hud_of(world, slot) else {
                    continue;
                };
                let message = StateMessage {
                    phase: state.phase,
                    clock: state.clock,
                    slot,
                    hud,
                };
                if let Ok(value) = serde_json::to_value(&message) {
                    net.send_extension(client_id, STATE_KIND, value);
                }
            }
        }
        // Circuit retouché en direct (MCP du serveur) : chaque joueur le reconstruit.
        if tick.is_multiple_of(20)
            && let Some(track) = read_track(world)
            && track.digest != self.digest
            && let Ok(course) = course_value(world, &track.game, &track.nodes)
        {
            self.digest = track.digest;
            self.course = course;
            hide_local(world);
            for client_id in clients(world) {
                net.send_extension(client_id, COURSE_KIND, self.course.clone());
            }
        }
    }

    /// Vérifie la voiture demandée par un joueur ; elle lui sera donnée avant le prochain départ.
    fn choose(&mut self, world: &mut World, client: u64, payload: Value) -> Result<(), String> {
        let choice: CarChoice = serde_json::from_value(payload)
            .map_err(|_| "choix de voiture illisible : jeu à jour ?".to_owned())?;
        if choice.is_empty() {
            self.choices.remove(&client);
            return Ok(());
        }
        let (_, game) = race_game(world).ok_or("pas de course sur ce serveur")?;
        let first = game.cars.first().ok_or("course sans voiture")?;
        game.choose(first, &choice)?;
        self.choices.insert(client, choice);
        Ok(())
    }

    /// Voitures dont le modèle est à fabriquer chez les joueurs.
    fn painted(&self) -> Option<Value> {
        let list: Vec<&CarSpec> = self.dressed.values().collect();
        (!list.is_empty())
            .then(|| serde_json::to_value(list).ok())
            .flatten()
    }

    /// Donne à chaque place la voiture de son joueur, et aux autres celle du jeu. `true` si une
    /// voiture a changé.
    fn dress_cars(&mut self, world: &mut World, players: &[(u64, u32)]) -> bool {
        // Le choix d'un joueur qui attend une place est gardé ; celui d'un joueur parti, non.
        let present = clients(world);
        self.choices.retain(|client, _| present.contains(client));
        let Some((_, game)) = race_game(world) else {
            return false;
        };
        let mut changed = false;
        for (slot, plain) in game.cars.iter().enumerate() {
            let slot = slot as u32;
            let wanted = match players.iter().find(|p| p.1 == slot) {
                Some((client, _)) => {
                    let own = game.player_car(plain);
                    // Couleur seule : la voiture prévue à cette place est repeinte.
                    let chosen = (self.choices.get(client))
                        .and_then(|choice| game.choose(&own, choice).ok());
                    chosen.or_else(|| (own.paint || own != *plain).then_some(own))
                }
                None => plain.paint.then(|| plain.clone()),
            };
            if self.dressed.get(&slot) == wanted.as_ref() {
                continue;
            }
            let Some(entity) = racer(world, slot) else {
                continue;
            };
            // Une voiture ne change pas sous son pilote. Partie lancée, un joueur au
            // chargement plus long que le compte à rebours a encore la sienne s'il n'a pas
            // démarré.
            let started = race_world(world)
                .zip(world.get::<RaceProgress>(entity))
                .is_some_and(|(ground, p)| {
                    let (start, _) = grid_place(&ground.track, slot as usize);
                    ground.track.advance(start, p.s).abs() > STILL
                });
            if started {
                continue;
            }
            if let Err(e) = dress(world, entity, wanted.as_ref().unwrap_or(plain)) {
                eprintln!("jeu de voiture : {e}");
            }
            match wanted {
                Some(car) => self.dressed.insert(slot, car),
                None => self.dressed.remove(&slot),
            };
            changed = true;
        }
        changed
    }

    /// Assoit les joueurs debout dans les voitures libres, de la première place à la
    /// dernière. Rend chaque joueur au volant : client et place.
    fn seat_players(&self, world: &mut World) -> Vec<(u64, u32)> {
        let mut players: Vec<(Entity, u64, String, Option<EntityId>)> = world
            .query_filtered::<(Entity, &Player, Option<&Seated>), Without<Bot>>()
            .iter(world)
            .map(|(e, p, s)| (e, p.client_id, p.name.clone(), s.map(|s| s.vehicle)))
            .collect();
        players.sort_by_key(|p| p.1);
        let mut cars: Vec<(Entity, RaceCar, Option<EntityId>, bool)> = world
            .query::<(Entity, &RaceCar, Option<&EntityId>, Option<&Seats>)>()
            .iter(world)
            .filter(|(_, c, ..)| !c.traffic)
            .map(|(e, c, id, seats)| {
                (
                    e,
                    c.clone(),
                    id.copied(),
                    seats.and_then(Seats::driver).is_some(),
                )
            })
            .collect();
        cars.sort_by_key(|c| c.1.slot);
        let mut names: Vec<String> = race_game(world)
            .map(|(_, g)| g.cars.into_iter().map(|c| c.name).collect())
            .unwrap_or_default();
        // La première place porte le nom du joueur en solo.
        if let Some(first) = names.first_mut() {
            *first = "Ordinateur".to_owned();
        }
        let mut out = Vec::new();
        let mut drivers: Vec<Option<String>> = vec![None; cars.len()];
        for (player, client_id, name, vehicle) in players {
            let index = match vehicle {
                Some(id) => cars.iter().position(|c| c.2 == Some(id)),
                None => {
                    let free = cars.iter().position(|c| !c.3);
                    free.filter(|i| {
                        ensure_id(world, player);
                        enter_vehicle(world, player, cars[*i].0, Some(0)).is_ok()
                    })
                }
            };
            // Plus de voitures que de joueurs : les réglages du serveur le garantissent.
            let Some(index) = index else { continue };
            cars[index].3 = true;
            out.push((client_id, cars[index].1.slot));
            drivers[index] = Some(name);
        }
        // Le classement montre le nom des joueurs ; l'IA reprend le sien.
        for ((entity, car, ..), driver) in cars.iter().zip(drivers) {
            let wanted = driver
                .or_else(|| names.get(car.slot as usize).cloned())
                .unwrap_or_else(|| car.name.clone());
            if wanted != car.name
                && let Some(mut c) = world.get_mut::<RaceCar>(*entity)
            {
                c.name = wanted;
            }
        }
        out
    }
}

fn course_value(world: &mut World, game: &RaceGame, nodes: &[Node]) -> Result<Value, RaceError> {
    let camera = world
        .query::<(&RaceCamera, Option<&PlayerCamera>)>()
        .iter(world)
        .next()
        .map(|(race, fine)| (race.clone(), fine.cloned()));
    let (camera, player_camera) = camera.unwrap_or_default();
    let course = Course {
        player_camera,
        ..Course::new(game.clone(), camera, nodes)
    };
    serde_json::to_value(course)
        .map_err(|e| RaceError::Settings(format!("course impossible à envoyer : {e}")))
}

/// Retire de la réplication ce que le client construit lui-même.
fn hide_local(world: &mut World) {
    let hidden: Vec<Entity> = world
        .query_filtered::<(
            Entity,
            Option<&RacePiece>,
            se_ecs::query::Has<crate::TrackPoint>,
            se_ecs::query::Has<RaceGame>,
            se_ecs::query::Has<RaceCamera>,
        ), With<Replicated>>()
        .iter(world)
        .filter(|(_, piece, point, game, camera)| {
            piece.is_some_and(|p| {
                matches!(
                    p.kind,
                    PieceKind::Route | PieceKind::Terrain | PieceKind::Mer | PieceKind::Decor
                )
            }) || *point
                || *game
                || *camera
        })
        .map(|(e, ..)| e)
        .collect();
    for entity in hidden {
        world.entity_mut(entity).remove::<Replicated>();
    }
}

/// Entité du jeu dans le monde d'un client, par son nom.
pub fn course_entity(world: &mut World) -> Option<Entity> {
    world
        .query_filtered::<(Entity, &Name), With<RaceGame>>()
        .iter(world)
        .next()
        .map(|(e, _)| e)
}
