//! Marche et course des joueurs réglées en cours de partie : outil MCP `walk_settings`, et allure des joueurs
//! donnée à leur graphe d'animation ([`GraphFeed`]) ou à leur foulée ([`give_stride`]).

use glam::DVec3;
use se_anim::{Allure, AnimAssets, AnimGraph};
use se_command::EntityId;
use se_ecs::component::Component;
use se_ecs::entity::Entity;
use se_ecs::query::{Added, Or, QueryState, With, Without};
use se_ecs::system::{Commands, Query};
use se_ecs::world::World;
use se_ecs::{Model3d, Transform3d};
use se_mcp::{Permission, ToolContent, ToolDef, ToolHints};
use se_net::{Player, WalkState};
use se_vehicle::{Seated, VehicleState};
use se_walk::{ServerCharacters, WalkConfig};
use serde_json::{Map, Value, json};

use crate::GameServer;

type Out = Result<(Vec<ToolContent>, String), String>;

/// Réglages de l'allure ; la taille du corps, elle, se règle avant de lancer le serveur.
const FIELDS: [&str; 12] = [
    "motion",
    "sprint_speed",
    "acceleration",
    "braking",
    "stamina",
    "stamina_recovery",
    "crouch_speed",
    "jump_height",
    "climb",
    "climb_speed",
    "swims",
    "buoyancy",
];

/// Outils de ce module.
#[must_use]
pub fn tool_defs() -> Vec<ToolDef> {
    let positive = json!({ "type": "number", "minimum": 0 });
    vec![ToolDef {
        name: "walk_settings",
        description: "Lit ou règle la marche et la course des joueurs. Sans argument : réglages en vigueur. `motion` : `nervous` (défaut, obéit tout de suite) ou `realistic` (élan, arrêt en plusieurs pas, ralentit avant de tourner et dans un escalier ; `acceleration` et `braking` ne servent alors pas) ; `sprint_speed` : vitesse en tenant Maj, en multiple de la marche (défaut 1 = on ne court pas ; 2 à 3 pour une course réaliste) ; `acceleration` et `braking` : élan et freinage en m/s² (défaut 0 = immédiat ; 8 et 12 pour un corps qui a du poids) ; `stamina` : secondes de course avant l'essoufflement (défaut 0 = sans limite) ; `stamina_recovery` : secondes pour récupérer ; `crouch_speed` : part de la vitesse gardée accroupi ; `jump_height` en mètres ; `climb` et `swims` : grimper et nager (défaut oui) ; `climb_speed` : vitesse d'escalade, en multiple d'une personne ; `buoyancy` : flottaison des habits en litres (15 : gilet de sauvetage, négatif : armure). La même réserve `stamina` sert à courir, grimper, nager et porter : 0 coupe la fatigue. Appliqué tout de suite à tous les joueurs ; `previous` donne les valeurs d'avant, à renvoyer pour annuler. Pour garder un réglage après un redémarrage : section [character] du .seserver.",
        schema: json!({ "type": "object", "properties": {
            "motion": { "type": "string", "enum": ["nervous", "realistic"] },
            "sprint_speed": { "type": "number", "minimum": 1, "maximum": 10 },
            "acceleration": positive, "braking": positive,
            "stamina": positive, "stamina_recovery": positive,
            "crouch_speed": { "type": "number", "minimum": 0, "maximum": 1 },
            "jump_height": positive,
            "climb": { "type": "boolean" }, "swims": { "type": "boolean" },
            "climb_speed": positive, "buoyancy": { "type": "number", "minimum": -200, "maximum": 200 }
        } }),
        permission: Permission::Run,
        hints: ToolHints::SET,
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

/// Vitesse (m/s) au-delà de laquelle un déplacement est un téléport.
const TELEPORT: f32 = 30.0;
/// Braquage (rad) qui donne un volant tourné à fond.
const FULL_STEER: f32 = 0.6;

/// Place du joueur au tick précédent et vitesse lissée.
#[derive(Component, Debug, Clone, Copy)]
struct Stride {
    last: DVec3,
    speed: f32,
}

type Newcomer = (
    Added<Player>,
    With<Model3d>,
    Without<se_anim::Stride>,
    Without<AnimGraph>,
    Without<Allure>,
);
type Animated = (
    With<Player>,
    With<se_anim::Stride>,
    Or<(Added<AnimGraph>, Added<Allure>)>,
);

/// Un joueur marche comme une personne dès qu'il arrive : ses pieds ne glissent chez personne.
/// Le jeu qui lui donne son propre graphe d'animation, ou Allure, garde la main.
pub fn give_stride(
    mut commands: Commands,
    new: Query<Entity, Newcomer>,
    animated: Query<Entity, Animated>,
) {
    for player in &new {
        commands.entity(player).insert(se_anim::Stride::default());
    }
    for player in &animated {
        commands.entity(player).remove::<se_anim::Stride>();
    }
}

type Players = QueryState<(
    Entity,
    &'static WalkState,
    &'static AnimGraph,
    &'static Transform3d,
    Option<&'static Stride>,
    Option<&'static Seated>,
)>;

/// Donne aux graphes d'animation des joueurs leur allure du tick ([`GRAPH_PARAMS`]). Requêtes et
/// tampons gardés d'un tick à l'autre.
#[derive(Default)]
pub struct GraphFeed {
    queries: Option<(
        Players,
        QueryState<(&'static EntityId, &'static VehicleState)>,
    )>,
    fed: Vec<(Entity, Stride, [Option<f32>; GRAPH_PARAMS.len()])>,
}

impl GraphFeed {
    /// À appeler après les entrées du tick, qui dure `dt` secondes.
    pub fn run(&mut self, world: &mut World, dt: f32) {
        let Some(assets) = world.remove_resource::<AnimAssets>() else {
            return;
        };
        let (players, vehicles) = self
            .queries
            .get_or_insert_with(|| (world.query(), world.query()));
        // `iter_manual` ne connaît pas de lui-même les véhicules apparus depuis.
        vehicles.update_archetypes(world);
        self.fed.clear();
        for (entity, walk, graph, transform, stride, seated) in players.iter(world) {
            let Ok(asset) = assets.graph(&graph.graph) else {
                continue; // déjà signalé par l'animation
            };
            let steer = seated
                .and_then(|s| {
                    vehicles
                        .iter_manual(world)
                        .find(|(id, _)| **id == s.vehicle)
                })
                // Roues : radians, positif à gauche ; volant : part du braquage, positif à droite.
                .map_or(0.0, |(_, v)| (-v.steer / FULL_STEER).clamp(-1.0, 1.0));
            let place = transform.position();
            let moved = stride.map_or(DVec3::ZERO, |s| place - s.last);
            let now = moved.with_y(0.0).length() as f32 / dt.max(1e-3);
            // Deux entrées dans un tick puis aucune : la moyenne cache ce battement du réseau.
            // Un téléport n'est pas une course.
            let speed = match stride {
                Some(s) if now < TELEPORT => s.speed + (now - s.speed) * 0.4,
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
                steer,
            ];
            let mut news = [None; GRAPH_PARAMS.len()];
            for ((name, value), new) in GRAPH_PARAMS.iter().zip(values).zip(&mut news) {
                let value = (value / STEP).round() * STEP;
                *new = Some(value).filter(|v| {
                    asset.parameters.contains_key(*name) && graph.param(&asset, name) != *v
                });
            }
            self.fed.push((entity, Stride { last: place, speed }, news));
        }
        world.insert_resource(assets);
        for (entity, stride, news) in self.fed.drain(..) {
            if news.iter().any(Option::is_some)
                && let Some(mut graph) = world.get_mut::<AnimGraph>(entity)
            {
                for (name, value) in GRAPH_PARAMS.iter().zip(news) {
                    let Some(value) = value else { continue };
                    match graph.params.get_mut(*name) {
                        Some(old) => *old = value,
                        None => {
                            graph.params.insert((*name).to_owned(), value);
                        }
                    }
                }
            }
            match world.get_mut::<Stride>(entity) {
                Some(mut old) => *old = stride,
                None => {
                    world.entity_mut(entity).insert(stride);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use se_anim::AnimGraphAsset;

    use super::*;

    fn world(parameters: &str) -> (World, Entity) {
        let graph = AnimGraphAsset::from_json(&format!(
            r#"{{"version": 1, "parameters": {{{parameters}}}, "entry": "sol",
                "states": {{"sol": {{"motion": {{"clip": {{"name": "repos"}}}}}}}},
                "transitions": []}}"#
        ))
        .unwrap();
        let mut world = World::new();
        let assets = AnimAssets::default();
        assets.insert_graph("joueur", graph);
        world.insert_resource(assets);
        let player = world
            .spawn((
                WalkState::STANDING,
                AnimGraph::new("joueur"),
                Transform3d::IDENTITY,
            ))
            .id();
        (world, player)
    }

    fn param(world: &World, player: Entity, name: &str) -> Option<f32> {
        let graph = world.get::<AnimGraph>(player).unwrap();
        graph.params.get(name).copied()
    }

    #[test]
    fn un_graphe_recoit_l_allure_qu_il_declare() {
        let (mut world, player) = world(
            r#""walk.speed": {"kind": "float"}, "walk.grounded": {"kind": "bool", "default": 1},
               "drive.seat": {"kind": "float"}, "drive.steer": {"kind": "float"}"#,
        );
        let mut feed = GraphFeed::default();
        for tick in 0..40 {
            let mut at = world.get_mut::<Transform3d>(player).unwrap();
            at.set_position(DVec3::new(f64::from(tick) * 0.25, 0.0, 0.0));
            feed.run(&mut world, 0.05);
        }
        assert!((param(&world, player, "walk.speed").unwrap() - 5.0).abs() < 1e-3);
        // Rien de changé, ou pas déclaré : rien à envoyer.
        assert_eq!(param(&world, player, "walk.grounded"), None);
        assert_eq!(param(&world, player, "walk.crouched"), None);
        // Un téléport n'est pas une course.
        world
            .get_mut::<Transform3d>(player)
            .unwrap()
            .set_position(DVec3::new(500.0, 0.0, 0.0));
        feed.run(&mut world, 0.05);
        assert_eq!(param(&world, player, "walk.speed"), Some(0.0));
        // En l'air, puis au volant d'une voiture qui tourne à droite.
        world.get_mut::<WalkState>(player).unwrap().grounded = false;
        let car = EntityId(7);
        world.spawn((
            car,
            VehicleState {
                steer: -0.3,
                ..VehicleState::default()
            },
        ));
        world.entity_mut(player).insert(Seated {
            vehicle: car,
            seat: 0,
        });
        feed.run(&mut world, 0.05);
        assert_eq!(param(&world, player, "walk.grounded"), Some(0.0));
        assert_eq!(param(&world, player, "drive.seat"), Some(1.0));
        assert!((param(&world, player, "drive.steer").unwrap() - 0.5).abs() < 1e-3);
    }

    #[test]
    fn un_graphe_existant_ne_change_pas() {
        let (mut world, player) = world(r#""speed": {"kind": "float"}"#);
        let before = world.get::<AnimGraph>(player).unwrap().clone();
        GraphFeed::default().run(&mut world, 0.05);
        assert_eq!(world.get::<AnimGraph>(player), Some(&before));
    }
}
