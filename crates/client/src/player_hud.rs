//! Valeurs du joueur de cet écran, lues par les écrans `.seui` : `bind: "Joueur local.PlayerHud.speed"`.
//!
//! Elles vivent à côté de la scène, dans une ressource : rien n'est envoyé sur le réseau ni écrit
//! dans une sauvegarde. Voir `docs/wiki/Formats-de-fichiers.md`.

use bevy_ecs::entity::Entity;
use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;
use se_ecs::{EntityId, Name};
use se_net::NetClient;
use se_net::roster::Roster;
use se_vehicle::{Dashboard, Seated, Vehicle, VehicleClient, VehicleControls, VehicleState};
use serde::Serialize;

/// Nom de l'entité dans un chemin `bind`.
pub const LOCAL_PLAYER: &str = "Joueur local";
/// Nom du composant dans un chemin `bind`.
pub const COMPONENT: &str = "PlayerHud";

/// Ce que l'affichage en jeu sait du joueur local.
#[derive(Resource, Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct PlayerHud {
    /// Vitesse (km/h).
    pub speed: u32,
    /// Vitesse maximale du cadran (km/h).
    pub speed_max: u32,
    /// Régime (tr/min).
    pub rpm: u32,
    /// Régime maximal du cadran (tr/min).
    pub rpm_max: u32,
    /// Début de la zone rouge (tr/min).
    pub rpm_red: u32,
    /// Rapport : « R », « N », « 1 »…
    pub gear: String,
    /// Nom affiché du véhicule.
    pub vehicle: String,
    /// Assis dans un véhicule, conducteur ou passager.
    pub in_vehicle: bool,
    /// Conduit le véhicule.
    pub driving: bool,
    /// Aller-retour avec le serveur (ms) ; 0 en solo.
    pub ping: u32,
    /// Noms des joueurs de la partie.
    pub players: Vec<String>,
    /// Lignes prêtes pour la liste des joueurs (« 1. Ana (toi) »).
    pub player_lines: Vec<String>,
    /// Nombre de joueurs.
    pub player_count: u32,
    /// Partie en ligne.
    pub online: bool,
}

/// Valeur JSON de `component` (`None` : pas ce composant, ou rien encore).
#[must_use]
pub fn value(world: &World, component: &str) -> Option<serde_json::Value> {
    if component != COMPONENT {
        return None;
    }
    serde_json::to_value(world.get_resource::<PlayerHud>()?).ok()
}

fn publish(world: &mut World, hud: PlayerHud) {
    if world.get_resource::<PlayerHud>() != Some(&hud) {
        world.insert_resource(hud);
    }
}

impl PlayerHud {
    fn board(&mut self, board: Dashboard) {
        self.speed = board.speed;
        self.speed_max = board.speed_max;
        self.rpm = board.rpm;
        self.rpm_max = board.rpm_max;
        self.rpm_red = board.rpm_red;
        self.gear = board.gear;
    }
}

/// Nom à l'écran d'un véhicule : son type (`muscle_67` → « Muscle 67 »), sinon son nom dans la
/// scène.
fn vehicle_name(world: &World, entity: Entity) -> String {
    let kind = world
        .get::<Vehicle>(entity)
        .map(|v| v.type_name.replace('_', " "))
        .filter(|n| !n.trim().is_empty());
    let name = kind.or_else(|| world.get::<Name>(entity).map(|n| n.0.clone()));
    let name = name.unwrap_or_default();
    let mut letters = name.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(letters).collect()
    })
}

/// Met à jour les valeurs d'un joueur en ligne, à chaque image.
pub fn online(world: &mut World, net: &NetClient, vehicles: &VehicleClient, roster: &Roster) {
    let mut hud = PlayerHud {
        ping: (net.rtt() * 1000.0).round().clamp(0.0, 9999.0) as u32,
        online: true,
        ..PlayerHud::default()
    };
    let driven = vehicles.vehicle();
    hud.driving = driven.is_some();
    let ride = driven.or(roster.seat().map(|(id, _)| id));
    hud.in_vehicle = ride.is_some();
    if let Some(entity) = ride.and_then(|id| net.mirror_entity(id)) {
        hud.vehicle = vehicle_name(world, entity);
        if let (Some(vehicle), Some(state)) =
            (world.get::<Vehicle>(entity), vehicles.predicted_state())
        {
            hud.board(Dashboard::read(&vehicle.params, &state));
        }
    }
    let me = net.player();
    for (i, player) in roster.players().iter().enumerate() {
        let you = if Some(player.id) == me { " (toi)" } else { "" };
        hud.player_lines
            .push(format!("{}. {}{you}", i + 1, player.name));
        hud.players.push(player.name.clone());
    }
    hud.player_count = hud.players.len() as u32;
    publish(world, hud);
}

/// Avant de remplir les écrans : en ligne, la partie tient déjà les valeurs à jour.
pub(crate) fn refresh(world: &mut World) {
    if !world.get_resource::<PlayerHud>().is_some_and(|h| h.online) {
        solo(world);
    }
}

/// Met à jour les valeurs d'une partie en solo : le véhicule du joueur, celui de la première
/// place d'une course, sinon celui que conduit le joueur ou une commande locale.
pub fn solo(world: &mut World) {
    let race = world
        .query::<(Entity, &se_race::state::RaceCar)>()
        .iter(world)
        .find(|(_, car)| car.slot == 0 && !car.traffic)
        .map(|(e, _)| e);
    let seat = world
        .query_filtered::<&Seated, bevy_ecs::query::With<se_script::Player>>()
        .iter(world)
        .next()
        .copied();
    let seated = seat.and_then(|s| Some((se_ecs::peek_entity(world, s.vehicle)?, s.seat)));
    let (vehicle, driving) = match (race, seated) {
        (Some(car), _) => (Some(car), true),
        (None, Some((car, seat))) => (Some(car), seat == 0),
        (None, None) => {
            let driven = world
                .query::<(Entity, &EntityId, &Vehicle, &VehicleControls)>()
                .iter(world)
                .min_by_key(|(_, id, ..)| **id)
                .map(|(e, ..)| e);
            (driven, driven.is_some())
        }
    };
    let mut hud = PlayerHud {
        in_vehicle: vehicle.is_some(),
        driving,
        ..PlayerHud::default()
    };
    if let Some(entity) = vehicle {
        hud.vehicle = match world.get::<se_race::state::RaceCar>(entity) {
            Some(car) if !car.name.is_empty() => car.name.clone(),
            _ => vehicle_name(world, entity),
        };
        if let (Some(vehicle), Some(state)) = (
            world.get::<Vehicle>(entity),
            world.get::<VehicleState>(entity),
        ) {
            hud.board(Dashboard::read(&vehicle.params, state));
        }
    }
    publish(world, hud);
}

#[cfg(test)]
mod tests {
    use super::*;
    use se_core::Engine;
    use serde_json::json;

    #[test]
    fn a_screen_reads_the_vehicle_and_nothing_enters_the_scene() {
        let mut engine = Engine::new(20.0).unwrap();
        se_vehicle::register_vehicle_components(&mut engine.registry).unwrap();
        let mut vehicle = Vehicle::new(se_vehicle::VehicleKind::Car);
        vehicle.type_name = "muscle_67".into();
        let state = VehicleState {
            velocity: glam::Vec3::new(0.0, 0.0, -10.0),
            ..VehicleState::default()
        };
        let id = EntityId(5);
        engine
            .world
            .spawn((id, vehicle, state, VehicleControls::default()));
        let count = |world: &mut World| world.query::<&EntityId>().iter(world).count();
        solo(&mut engine.world);
        assert_eq!(count(&mut engine.world), 1);
        let mut read = |field: &str| {
            let path = format!("Joueur local.PlayerHud.{field}");
            crate::game_ui::resolve_path(&mut engine.world, &engine.registry, &path)
        };
        assert_eq!(read("speed"), Some(json!(36)));
        assert_eq!(read("vehicle"), Some(json!("Muscle 67")));
        assert_eq!(read("driving"), Some(json!(true)));
        assert_eq!(read("gear"), Some(json!("2")));
        assert_eq!(read("players.0"), None);
        assert_eq!(read("inconnu"), None);
    }
}
