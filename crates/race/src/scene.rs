//! De la scène aux objets affichés : lit les réglages et les points, produit la route, le
//! terrain, le décor et les voitures.
//!
//! Les objets produits portent [`RacePiece`] ou [`RaceCar`] ; les autres entités de la scène
//! (ajoutées à la main) ne sont jamais touchées.

use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use glam::{DVec3, Quat, Vec2, Vec3};
use se_command::{Command, EntityId};
use se_ecs::{SerializedComponents, Transform3d};
use se_gen::write_glb;
use serde_json::{Value, json};

use crate::RaceError;
use crate::cars::car_glb;
use crate::ground::{Obstacle, RaceGround, sea_level};
use crate::mesh::{road_model, terrain_model};
use crate::props::{LAMP_BULB, LAMP_LIT, place_props, prop_model};
use crate::settings::{CarSpec, CarStyle, Handling, RaceGame, TrackPoint};
use crate::sim::{grid_place, lap_length, start_line, state_at};
use crate::state::{PieceKind, RaceCar, RacePiece};
use crate::track::{Node, Track, origin_of};

/// Dossier des modèles produits, dans les assets.
pub const MODEL_DIR: &str = "models/race";

/// Empreinte stable d'un texte.
fn hash(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// Course lue dans une scène.
#[derive(Debug, Clone)]
pub struct SceneTrack {
    /// Réglages.
    pub game: RaceGame,
    /// Points de la route, dans l'ordre.
    pub nodes: Vec<Node>,
    /// Décor solide.
    pub obstacles: Vec<Obstacle>,
    /// Empreinte de tout ce qui change le sol.
    pub digest: u64,
}

/// Points de tracé de la scène, dans l'ordre : identifiant, réglage et place.
pub fn track_points(world: &mut World) -> Vec<(Option<EntityId>, TrackPoint, Transform3d)> {
    let mut q = world.query::<(Entity, Option<&EntityId>, &TrackPoint, &Transform3d)>();
    let mut points: Vec<_> = q
        .iter(world)
        .map(|(e, id, p, t)| (e, id.copied(), *p, *t))
        .collect();
    points.sort_by_key(|(e, id, p, _)| (p.index, *id, *e));
    points.into_iter().map(|(_, id, p, t)| (id, p, t)).collect()
}

/// Nœud de route d'un point de la scène.
#[must_use]
pub fn node_of(game: &RaceGame, point: &TrackPoint, transform: &Transform3d) -> Node {
    Node {
        position: transform.position(),
        width: point.width.unwrap_or(game.width),
        bank: point.bank.map(f32::to_radians),
    }
}

/// Points tels que la course les suit : à plat, au niveau de l'eau, pour des bateaux.
#[must_use]
pub fn course_nodes(game: &RaceGame, nodes: &[Node]) -> Vec<Node> {
    let mut nodes = nodes.to_vec();
    if game.on_water() {
        for node in &mut nodes {
            node.position.y = 0.0;
            node.bank = Some(0.0);
        }
    }
    nodes
}

/// Course de la scène, `None` s'il n'y a pas de [`RaceGame`].
pub fn read_track(world: &mut World) -> Option<SceneTrack> {
    let game = world.query::<&RaceGame>().iter(world).next()?.clone();
    let nodes: Vec<Node> = track_points(world)
        .iter()
        .map(|(_, p, t)| node_of(&game, p, t))
        .collect();
    let nodes = course_nodes(&game, &nodes);
    let origin = origin_of(&nodes);
    let mut obstacles: Vec<Obstacle> = world
        .query::<(&RacePiece, &Transform3d)>()
        .iter(world)
        .filter(|(p, _)| p.solid > 0.0)
        .map(|(p, t)| {
            let at = t.seen_from(origin).translation;
            Obstacle {
                center: Vec2::new(at.x, at.z),
                radius: p.solid,
            }
        })
        .collect();
    let key = |o: &Obstacle| (o.center.x.to_bits(), o.center.y.to_bits());
    obstacles.sort_by_key(key);
    let solid = obstacles.iter().fold(0u64, |h, o| {
        let bits = (u64::from(o.center.x.to_bits()) << 32) | u64::from(o.center.y.to_bits());
        h.rotate_left(5) ^ bits ^ u64::from(o.radius.to_bits())
    });
    let digest = road_digest_value(&game, &nodes) ^ solid;
    Some(SceneTrack {
        game,
        nodes,
        obstacles,
        digest,
    })
}

/// Tout ce qui change la route, le relief ou le décor.
fn road_digest_value(game: &RaceGame, nodes: &[Node]) -> u64 {
    let nodes = course_nodes(game, nodes);
    let origin = origin_of(&nodes);
    let nodes: Vec<[f32; 5]> = nodes
        .iter()
        .map(|n| {
            let p = (n.position - origin).as_vec3();
            [p.x, p.y, p.z, n.width, n.bank.unwrap_or(-9.0)]
        })
        .collect();
    let mut text = json!([
        6, // à augmenter quand les modèles changent
        game.closed,
        game.on_water(),
        game.banking,
        game.barriers,
        game.landscape.name(),
        game.decor,
        game.lit,
        game.seed,
        game.mode.name(),
        game.cars.len(),
        nodes,
    ])
    .to_string();
    if origin != DVec3::ZERO {
        // La même route ailleurs dans le monde est une autre route.
        text.push_str(&format!("{} {}", origin.x, origin.z));
    }
    hash(text.as_bytes())
}

/// Empreinte des réglages de la route, notée sur le morceau `route`.
#[must_use]
pub fn road_digest(game: &RaceGame, nodes: &[Node]) -> String {
    format!("{:016x}", road_digest_value(game, nodes))
}

/// Fichier produit : chemin relatif aux assets, contenu.
pub type BuiltFile = (String, Vec<u8>);

/// Objets et fichiers produits.
#[derive(Debug, Clone, Default)]
pub struct Built {
    /// Fichiers à écrire dans les assets.
    pub files: Vec<BuiltFile>,
    /// Composants de chaque entité à créer.
    pub entities: Vec<SerializedComponents>,
}

fn components(value: Value) -> SerializedComponents {
    match value {
        Value::Object(map) => map.into_iter().collect(),
        _ => SerializedComponents::default(),
    }
}

/// Sol de `nodes`, décor solide compris.
///
/// # Errors
/// Réglages hors limites ou tracé impossible.
pub fn ground_of(game: &RaceGame, nodes: &[Node]) -> Result<RaceGround, RaceError> {
    game.validate()?;
    let nodes = course_nodes(game, nodes);
    let track = Track::build(&nodes, game.closed, game.banking.to_radians())?;
    Ok(ground_on(track, game))
}

/// Sol autour de `track` : terre ou plan d'eau.
#[must_use]
pub fn ground_on(track: Track, game: &RaceGame) -> RaceGround {
    if game.on_water() {
        RaceGround::on_water(track, game.landscape, game.seed, game.barriers)
    } else {
        RaceGround::new(track, game.landscape, game.seed, game.barriers)
    }
}

/// Route, terrain, mer et décor.
#[must_use]
pub fn build_road(game: &RaceGame, nodes: &[Node], ground: &RaceGround) -> Built {
    let digest = road_digest(game, nodes);
    // Les modèles et le décor se mesurent depuis l'origine de la route.
    let origin = ground.track.origin;
    let mut out = Built::default();
    let mut piece = |name: &str, kind: PieceKind, model: String, digest: String| {
        out.entities.push(components(json!({
            "Name": name,
            "Transform3d": { "translation": origin.to_array() },
            "Model3d": { "model": model },
            "RacePiece": RacePiece { kind, solid: 0.0, digest },
        })));
    };
    let road = format!("{MODEL_DIR}/circuit_{digest}.glb");
    let terrain = format!("{MODEL_DIR}/terrain_{digest}.glb");
    piece("Route", PieceKind::Route, road.clone(), digest);
    piece(
        "Terrain",
        PieceKind::Terrain,
        terrain.clone(),
        String::new(),
    );
    let sea = sea_level(game.landscape);
    if let Some(level) = sea.or(ground.water.then_some(0.0)) {
        let center = (ground.terrain.origin + ground.terrain.max()) * 0.5;
        // Un lac s'arrête à la carte ; la mer va jusqu'à l'horizon. Peu de houle en course.
        let size = if sea.is_some() {
            [6000.0, 6000.0]
        } else {
            (ground.terrain.max() - ground.terrain.origin).to_array()
        };
        let waves = if ground.water { 0.15 } else { 0.35 };
        out.entities.push(components(json!({
            "Name": if sea.is_some() { "Mer" } else { "Lac" },
            "Transform3d": { "translation": (origin + Vec3::new(center.x, level, center.y).as_dvec3()).to_array() },
            "Water": { "kind": "ocean", "size": size, "wave_height": waves, "color": [0.01, 0.11, 0.15] },
            "RacePiece": RacePiece { kind: PieceKind::Mer, ..RacePiece::default() },
        })));
    }
    let props = place_props(ground, game);
    let mut used: Vec<&str> = props.iter().map(|p| p.model).collect();
    used.sort_unstable();
    used.dedup();
    for name in used {
        if let Some(model) = prop_model(name) {
            out.files
                .push((format!("{MODEL_DIR}/{name}.glb"), write_glb(&model)));
        }
    }
    let round = |v: f32| (v * 1000.0).round() / 1000.0;
    let place = |p: Vec3| (origin + Vec3::from(p.to_array().map(round)).as_dvec3()).to_array();
    for p in props {
        if p.model == LAMP_LIT {
            // Sous l'ampoule, au bout du bras (vers +X du modèle).
            let bulb = p.position + Quat::from_rotation_y(p.yaw) * LAMP_BULB;
            out.entities.push(components(json!({
                "Name": "Lumière",
                "Transform3d": { "translation": place(bulb) },
                "PointLight": { "color": [1.0, 0.8, 0.55], "intensity": 60.0, "range": 34.0, "shadows": false },
                "RacePiece": RacePiece { kind: PieceKind::Decor, solid: 0.0, digest: String::new() },
            })));
        }
        out.entities.push(components(json!({
            "Name": p.model,
            "Transform3d": {
                "translation": place(p.position),
                "rotation": [0.0, round(p.yaw.to_degrees()), 0.0],
                "scale": p.scale.to_array().map(round),
            },
            "Model3d": { "model": format!("{MODEL_DIR}/{}.glb", p.model) },
            "RacePiece": RacePiece { kind: PieceKind::Decor, solid: round(p.solid), digest: String::new() },
        })));
    }
    out.files.push((road, write_glb(&road_model(ground, game))));
    out.files
        .push((terrain, write_glb(&terrain_model(ground, game))));
    out
}

/// Voiture n° `index` de la circulation ; des vedettes sur l'eau.
fn traffic_spec(index: u32, water: bool) -> CarSpec {
    let colors = [
        "#8d949b", "#e7e5df", "#33415c", "#7b2d26", "#2f5d50", "#c9a227",
    ];
    CarSpec {
        name: format!("Circulation {}", index + 1),
        style: if water {
            CarStyle::Launch
        } else {
            CarStyle::City
        },
        color: colors[index as usize % colors.len()].to_owned(),
        handling: Handling::Easy,
        ..CarSpec::default()
    }
}

/// Voitures de la grille et de la circulation.
///
/// # Errors
/// Couleur illisible.
pub fn build_cars(game: &RaceGame, ground: &RaceGround) -> Result<Built, RaceError> {
    let mut out = Built::default();
    let track = &ground.track;
    let racers = game.cars.iter().cloned().map(|c| (c, false));
    let traffic = (0..game.traffic).map(|i| (traffic_spec(i, game.on_water()), true));
    for (i, (spec, traffic)) in racers.chain(traffic).enumerate() {
        let params = spec.params();
        let slot = if traffic { i - game.cars.len() } else { i };
        let (s, lateral) = if traffic {
            let share = (slot + 1) as f32 / (game.traffic + 1) as f32;
            let s = track.wrap(start_line(track) + lap_length(track) * share);
            (s, track.sample(s).half * 0.5)
        } else {
            grid_place(track, slot)
        };
        let state = state_at(ground, &params, s, lateral);
        let model = match &spec.model {
            Some(path) => path.clone(),
            None => {
                let bytes = car_glb(&spec, &params)?;
                // Le nom suit le contenu : une couleur changée se voit tout de suite.
                let short = hash(&bytes) as u32;
                let path = format!("{MODEL_DIR}/voiture_{}_{short:08x}.glb", spec.style.name());
                if !out.files.iter().any(|(p, _)| *p == path) {
                    out.files.push((path.clone(), bytes));
                }
                path
            }
        };
        let transform = state.transform(&Transform3d::default());
        let mut car = components(json!({
            "Name": format!("Voiture {}", spec.name),
            "Transform3d": transform,
            "Model3d": { "model": model },
            "Vehicle": { "type_name": spec.style.name(), "params": params, "seats": 1 },
            "VehicleState": state,
            "RaceCar": RaceCar { slot: slot as u32, name: spec.name.clone(), traffic },
        }));
        if let Some(sound) = &spec.engine_sound {
            car.insert("EngineSound".to_owned(), json!(sound));
        }
        out.entities.push(car);
    }
    Ok(out)
}

/// Ce qui est à refaire.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rebuild {
    /// Route, terrain, décor et voitures.
    All,
    /// Voitures seulement.
    Cars,
}

/// Commandes qui remplacent les objets produits par ceux de `game` et `nodes`.
/// `resolve` donne le chemin complet d'un fichier d'après son chemin relatif aux assets.
///
/// # Errors
/// Réglages hors limites ou tracé impossible.
pub fn rebuild_commands(
    world: &mut World,
    game: &RaceGame,
    nodes: &[Node],
    what: Rebuild,
    resolve: &dyn Fn(&str) -> std::path::PathBuf,
) -> Result<Vec<Command>, RaceError> {
    let ground = ground_of(game, nodes)?;
    let mut built = build_cars(game, &ground)?;
    let mut old: Vec<EntityId> = world
        .query::<(&EntityId, &RaceCar)>()
        .iter(world)
        .map(|(id, _)| *id)
        .collect();
    let mut models = Vec::new();
    if what == Rebuild::All {
        let road = build_road(game, nodes, &ground);
        built.files.extend(road.files);
        built.entities.extend(road.entities);
        for (id, piece, model) in world
            .query::<(&EntityId, &RacePiece, Option<&se_ecs::Model3d>)>()
            .iter(world)
        {
            old.push(*id);
            if matches!(piece.kind, PieceKind::Route | PieceKind::Terrain)
                && let Some(m) = model
            {
                models.push(m.model.clone());
            }
        }
    }
    old.sort_unstable();
    let mut commands: Vec<Command> = old
        .into_iter()
        .map(|id| Command::DeleteEntity { id })
        .collect();
    // Les modèles de l'ancienne route ne servent plus à personne.
    for model in models {
        if model.starts_with(MODEL_DIR) && !built.files.iter().any(|(p, _)| *p == model) {
            commands.push(Command::WriteFile {
                path: resolve(&model).to_string_lossy().into_owned(),
                contents: None,
            });
        }
    }
    for (path, bytes) in built.files {
        let full = resolve(&path);
        if std::fs::read(&full).is_ok_and(|old| old == bytes) {
            continue;
        }
        commands.push(Command::WriteFile {
            path: full.to_string_lossy().into_owned(),
            contents: Some(bytes),
        });
    }
    commands.extend(
        built
            .entities
            .into_iter()
            .map(|components| Command::CreateEntity {
                id: None,
                components,
                scene_order: None,
            }),
    );
    Ok(commands)
}

/// La route affichée ne correspond plus aux points ou aux réglages (point déplacé à la main).
pub fn is_stale(world: &mut World) -> bool {
    let Some(track) = read_track(world) else {
        return false;
    };
    let wanted = road_digest(&track.game, &track.nodes);
    let mut q = world.query::<&RacePiece>();
    !q.iter(world)
        .any(|p| p.kind == PieceKind::Route && p.digest == wanted)
}
