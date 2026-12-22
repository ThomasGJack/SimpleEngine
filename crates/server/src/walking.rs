//! Marche et course des joueurs réglées en cours de partie : outil MCP `walk_settings`, et allure des joueurs
//! donnée à leur graphe d'animation ([`feed_graphs`]).

use std::collections::HashMap;

use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::query::With;
use bevy_ecs::world::World;
use glam::DVec3;
use se_anim::{AnimAssets, AnimGraph};
use se_ecs::Transform3d;
use se_mcp::{Permission, ToolContent, ToolDef};
use se_net::WalkState;
use se_vehicle::{Seated, VehicleState};
use se_walk::{ServerCharacters, WalkConfig};
use serde_json::{Map, Value, json};

use crate::GameServer;

type Out = Result<(Vec<ToolContent>, String), String>;

/// Réglages de l'allure ; la taille du corps, elle, se règle avant de lancer le serveur.
const FIELDS: [&str; 7] = [
    "sprint_speed",
    "acceleration",
    "braking",
    "stamina",
    "stamina_recovery",
    "crouch_speed",
    "jump_height",
];

/// Outils de ce module.
#[must_use]
pub fn tool_defs() -> Vec<ToolDef> {
    let positive = json!({ "type": "number", "minimum": 0 });
    vec![ToolDef {
        name: "walk_settings",
        description: "Lit ou règle la marche et la course des joueurs. Sans argument : réglages en vigueur. `sprint_speed` : vitesse en tenant Maj, en multiple de la marche (défaut 1 = on ne court pas ; 2 à 3 pour une course réaliste) ; `acceleration` et `braking` : élan et freinage en m/s² (défaut 0 = immédiat ; 8 et 12 pour un corps qui a du poids) ; `stamina` : secondes de course avant l'essoufflement (défaut 0 = sans limite) ; `stamina_recovery` : secondes pour récupérer ; `crouch_speed` : part de la vitesse gardée accroupi ; `jump_height` en mètres. Appliqué tout de suite à tous les joueurs ; `previous` donne les valeurs d'avant, à renvoyer pour annuler. Pour garder un réglage après un redémarrage : section [character] du .seserver.",
        schema: json!({ "type": "object", "properties": {
            "sprint_speed": { "type": "number", "minimum": 1, "maximum": 10 },
            "acceleration": positive, "braking": positive,
            "stamina": positive, "stamina_recovery": positive,
            "crouch_speed": { "type": "number", "minimum": 0, "maximum": 1 },
            "jump_height": positive
        } }),
        permission: Permission::Run,
    }]
}

/// Exécute un outil de ce module ; `None` si `tool` n'en fait pas partie.
pub fn call(game: &mut GameServer, tool: &str, args: &Map<String, Value>) -> Option<Out> {
    (tool == "walk_settings").then(|| set(game, args))
}

fn pace(config: &WalkConfig) -> Result<Map<String, Value>, String> {
    let all = serde_json::to_value(config.character).map_err(|e| e.to_string())?;
    Ok(FIELDS
        .iter()
        .map(|name| ((*name).to_owned(), all[*name].clone()))
        .collect())
}

fn set(game: &mut GameServer, args: &Map<String, Value>) -> Out {
    if let Some(unknown) = args.keys().find(|k| !FIELDS.contains(&k.as_str())) {
        return Err(format!(
            "réglage « {unknown} » inconnu ; réglages : {}",
            FIELDS.join(", ")
        ));
    }
    let three_d = game.net.config().is_3d();
    let section = game.net.config().character.clone();
    let previous = pace(&WalkConfig::from_section(section.as_ref(), three_d)?)?;
    let mut wanted = match section {
        Some(Value::Object(fields)) => fields,
        _ => Map::new(),
    };
    wanted.extend(args.iter().map(|(k, v)| (k.clone(), v.clone())));
    let wanted = Value::Object(wanted);
    let config = WalkConfig::from_section(Some(&wanted), three_d)?;
    let settings = pace(&config)?;
    let told = if settings == previous {
        0
    } else {
        game.net
            .replace_walker(wanted, Box::new(ServerCharacters::new(config)))
    };
    let walk = game.net.config().player_speed;
    let summary = format!(
        "marche à {walk} m/s, course à {} m/s",
        walk * config.character.sprint_speed
    );
    let value = json!({
        "settings": settings,
        "previous": previous,
        "walk_speed": walk,
        "run_speed": walk * config.character.sprint_speed,
        "players_told": told,
    });
    Ok((vec![ToolContent::Json(value)], summary))
}

/// Allure d'un joueur, donnée à son graphe d'animation : la course, la chute ou la conduite se
/// voient sans une ligne de script. Un graphe reçoit les paramètres de cette liste qu'il
/// déclare, et eux seuls :
///
/// | Paramètre | Valeur |
/// |---|---|
/// | `walk.speed` | vitesse dans le plan du sol (m/s) |
/// | `walk.rise` | vitesse verticale en l'air (m/s, négative en chute) |
/// | `walk.grounded` | 1 au sol |
/// | `walk.crouched` | 1 accroupi |
/// | `walk.winded` | 1 essoufflé |
/// | `drive.seat` | 0 à pied, 1 au volant, 2 et plus passager |
/// | `drive.steer` | volant, de -1 (gauche) à 1 (droite) |
pub const GRAPH_PARAMS: [&str; 7] = [
    "walk.speed",
    "walk.rise",
    "walk.grounded",
    "walk.crouched",
    "walk.winded",
    "drive.seat",
    "drive.steer",
];

/// Pas des valeurs envoyées : une vitesse qui tremble d'un centimètre ne part pas à chaque tick.
const STEP: f32 = 0.1;

/// Braquage (rad) qui donne un volant tourné à fond.
const FULL_STEER: f32 = 0.6;

/// Place du joueur au tick précédent et vitesse lissée.
#[derive(Component, Debug, Clone, Copy)]
struct Stride {
    last: DVec3,
    speed: f32,
}

/// Donne aux graphes d'animation des joueurs leur allure du tick. Appelé après les entrées.
pub fn feed_graphs(world: &mut World, dt: f32) {
    let drivers: Vec<(Entity, Seated)> = world
        .query_filtered::<(Entity, &Seated), With<AnimGraph>>()
        .iter(world)
        .map(|(e, s)| (e, *s))
        .collect();
    let mut steers = HashMap::new();
    for (entity, seated) in drivers {
        if let Some(state) =
            se_vehicle::entity_of(world, seated.vehicle).and_then(|v| world.get::<VehicleState>(v))
        {
            // Roues : radians, positif à gauche ; volant : part du braquage, positif à droite.
            steers.insert(entity, (-state.steer / FULL_STEER).clamp(-1.0, 1.0));
        }
    }
    let Some(assets) = world.remove_resource::<AnimAssets>() else {
        return;
    };
    let mut players = world.query::<(
        Entity,
        &WalkState,
        &AnimGraph,
        &Transform3d,
        Option<&Stride>,
        Option<&Seated>,
    )>();
    let mut fed = Vec::new();
    for (entity, walk, graph, transform, stride, seated) in players.iter(world) {
        let Ok(asset) = assets.graph(&graph.graph) else {
            continue; // déjà signalé par l'animation
        };
        let place = transform.position();
        let moved = stride.map_or(DVec3::ZERO, |s| place - s.last);
        let now = (moved.with_y(0.0).length() as f32) / dt.max(1e-3);
        // Deux entrées dans un tick puis aucune : la moyenne cache ce battement du réseau. Un
        // téléport n'est pas une course.
        let speed = match stride {
            Some(s) if now < 30.0 => s.speed + (now - s.speed) * 0.4,
            _ => 0.0,
        };
        let bit = |on: bool| f32::from(u8::from(on));
        let values = [
            speed,
            walk.vertical_speed,
            bit(walk.grounded),
            bit(walk.crouched),
            bit(walk.winded),
            seated.map_or(0.0, |s| f32::from(s.seat) + 1.0),
            steers.get(&entity).copied().unwrap_or(0.0),
        ];
        let news: Vec<(&str, f32)> = GRAPH_PARAMS
            .into_iter()
            .zip(values)
            .filter(|(name, _)| asset.parameters.contains_key(*name))
            .map(|(name, value)| (name, (value / STEP).round() * STEP))
            .filter(|(name, value)| graph.param(&asset, name) != *value)
            .collect();
        fed.push((entity, Stride { last: place, speed }, news));
    }
    world.insert_resource(assets);
    for (entity, stride, news) in fed {
        if !news.is_empty()
            && let Some(mut graph) = world.get_mut::<AnimGraph>(entity)
        {
            for (name, value) in news {
                graph.params.insert(name.to_owned(), value);
            }
        }
        world.entity_mut(entity).insert(stride);
    }
}
