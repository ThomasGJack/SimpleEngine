//! Ce qu'un créateur pose dans sa scène, le joueur en ligne le voit et l'entend comme en solo :
//! lampes, feux, eau, particules, sons… même loin du centre d'un grand objet.
#![allow(clippy::unwrap_used)]

use std::path::PathBuf;
use std::time::{Duration, Instant};

use client::net_game::{NetOptions, NetSession};
use glam::Vec3;
use se_ecs::Transform3d;
use se_net::{MoveInput, Player, ServerConfig};
use serde_json::{Value, json};
use server::{GameServer, shown::SHOWN};

/// Composants et valeurs de la scène, tous à côté du point d'arrivée.
fn decor() -> Vec<(&'static str, Value)> {
    vec![
        ("AdvancedRendering", json!({})),
        ("AudioEmitter", json!({"sound": "audio/pluie.ogg"})),
        (
            "AudioOccluder",
            json!({"size": [4.0, 3.0, 0.2], "material": "brick"}),
        ),
        (
            "Billboard",
            json!({"image": "sprites/arbre.png", "size": [2.0, 3.0]}),
        ),
        ("Decal3d", json!({"size": [1.0, 1.0, 1.0]})),
        ("FootIk", json!({})),
        ("GrassField", json!({"area": [10.0, 10.0]})),
        ("Light2d", json!({"radius": 5.0})),
        (
            "LiquidTank",
            json!({"size": [1.0, 1.0, 1.0], "layers": [{"liquid": "water", "volume": 0.5}]}),
        ),
        ("MusicTrigger", json!({"state": "calme", "radius": 5.0})),
        ("ParticleEmitter", json!({"rate": 20.0})),
        ("PlayerCamera", json!({"distance": 4.0})),
        ("PointLight", json!({"intensity": 40.0, "range": 12.0})),
        (
            "BakedLighting",
            json!({"file": "lumiere/salle.selight", "enabled": true}),
        ),
        ("ReflectionProbe", json!({})),
        (
            "SoilBench",
            json!({"trial": "step", "soil": "snow", "at": 0.3}),
        ),
        ("RenderSettings", json!({})),
        ("RenderStyle", json!({"style": "toon"})),
        (
            "ReverbZone",
            json!({"size": [8.0, 4.0, 8.0], "preset": "hall"}),
        ),
        ("BeastGait", json!({})),
        (
            "Flock",
            json!({"species": "starling", "count": 200, "radius": 90.0}),
        ),
        ("SmokeFire", json!({"power": 100.0})),
        ("Stride", json!({})),
        ("SpriteAnimation", json!({"anim": "sprites/piece.seanim"})),
        ("Water", json!({"size": [6.0, 6.0]})),
        ("Weather2d", json!({"kind": "rain"})),
    ]
}

struct Online {
    game: GameServer,
    player: NetSession,
    last: Instant,
}

impl Online {
    fn start(name: &str, entities: &[Value]) -> Self {
        let dir = std::env::temp_dir().join(format!("se-decor-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let scene = dir.join("scene.sescene");
        std::fs::write(
            &scene,
            json!({"version": 2, "entities": entities}).to_string(),
        )
        .unwrap();
        let assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let config = ServerConfig {
            port: 0,
            scene: Some(scene),
            player_model: Some("@capsule".into()),
            ..ServerConfig::default()
        };
        let game = GameServer::new(&config).unwrap();
        let mut args = vec!["--connect".to_owned()];
        args.push(game.net.local_addr().unwrap().to_string());
        args.push("--headless".to_owned());
        let mut options = NetOptions::parse(args).unwrap();
        options.assets = assets;
        options.resource_cache = Some(dir.join("cache"));
        Self {
            game,
            player: NetSession::new(options).unwrap(),
            last: Instant::now(),
        }
    }

    /// Fait tourner le jeu jusqu'à `done`, au plus `seconds`.
    fn until(&mut self, seconds: u64, mut done: impl FnMut(&mut Self) -> bool) -> bool {
        let end = Instant::now() + Duration::from_secs(seconds);
        while Instant::now() < end {
            self.game.poll();
            let now = Instant::now();
            self.player.advance(now - self.last, MoveInput::default());
            self.last = now;
            if done(self) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        false
    }

    /// Valeur du composant `name` vue par le joueur, sur la première entité qui l'a.
    fn seen(&mut self, name: &str) -> Option<Value> {
        let engine = &mut self.player.engine;
        let entities: Vec<_> = engine
            .world
            .query::<se_ecs::entity::Entity>()
            .iter(&engine.world)
            .collect();
        entities
            .into_iter()
            .find_map(|e| engine.registry.get(&engine.world, e, name).ok().flatten())
    }

    fn move_player(&mut self, to: Vec3) {
        let world = &mut self.game.engine.world;
        for (_, mut t) in world.query::<(&Player, &mut Transform3d)>().iter_mut(world) {
            t.translation = to;
        }
    }
}

fn at(x: f32, components: Value) -> Value {
    let mut c = components;
    c["Transform3d"] = json!({"translation": [x, 0.0, 0.0]});
    json!({"components": c})
}

#[test]
fn a_player_sees_everything_placed_in_the_scene() {
    let decor = decor();
    let entities: Vec<Value> = decor
        .iter()
        .enumerate()
        .map(|(i, (name, value))| {
            let mut c = json!({ *name: value });
            if *name == "SpriteAnimation" {
                c["Sprite"] = json!({"image": "sprites/piece.png", "size": [1.0, 1.0]});
            }
            at(i as f32, c)
        })
        .collect();
    let mut online = Online::start("tout", &entities);
    let names: Vec<&str> = decor.iter().map(|(n, _)| *n).collect();
    online.until(10, |o| names.iter().all(|n| o.seen(n).is_some()));
    let missing: Vec<&str> = names
        .iter()
        .copied()
        .filter(|n| online.seen(n).is_none())
        .collect();
    assert!(missing.is_empty(), "invisibles en ligne : {missing:?}");
    assert_eq!(online.seen("PointLight").unwrap()["range"], 12.0);
    for name in SHOWN {
        assert!(online.game.net.replicates(name), "{name} n'est pas envoyé");
    }

    // Un réglage changé en jeu (script, IA par MCP) arrive aussi.
    let world = &mut online.game.engine.world;
    for mut fire in world.query::<&mut se_ecs::SmokeFire>().iter_mut(world) {
        fire.power = 900.0;
    }
    let changed = online.until(5, |o| {
        o.seen("SmokeFire").is_some_and(|f| f["power"] == 900.0)
    });
    assert!(changed, "le feu n'a pas grandi chez le joueur");
}

#[test]
fn a_big_ground_and_the_sun_stay_when_the_player_walks_away() {
    let mut online = Online::start(
        "loin",
        &[
            at(
                0.0,
                json!({"Name": "sol", "Collider3d": {"shape": {"box": {"half_extents": [400.0, 0.5, 400.0]}}}}),
            ),
            at(
                0.0,
                json!({"DirectionalLight": {"direction": [0.2, -1.0, 0.1]}}),
            ),
            at(
                0.0,
                json!({"Name": "lampe", "PointLight": {"intensity": 10.0, "range": 8.0}}),
            ),
        ],
    );
    assert!(online.until(10, |o| o.seen("Collider3d").is_some()
        && o.seen("DirectionalLight").is_some()
        && o.seen("PointLight").is_some()));
    // Une petite lampe disparaît, comme avant ; le sol sous les pieds du joueur reste.
    online.move_player(Vec3::new(330.0, 2.0, 0.0));
    assert!(
        online.until(10, |o| o.seen("PointLight").is_none()),
        "lampe à 330 m gardée"
    );
    online.until(1, |_| false);
    assert!(
        online.seen("Collider3d").is_some(),
        "le sol a disparu sous le joueur"
    );
    assert!(
        online.seen("DirectionalLight").is_some(),
        "le soleil a disparu"
    );
    // Sa pose reste exacte, hors de portée des instantanés comme au retour.
    let ground = |o: &mut Online| {
        let world = &mut o.player.engine.world;
        world
            .query::<(&se_physics::Collider3d, &Transform3d)>()
            .iter(world)
            .map(|(_, t)| t.translation)
            .next()
            .unwrap()
    };
    assert!(
        ground(&mut online).length() < 0.02,
        "{}",
        ground(&mut online)
    );
    online.move_player(Vec3::new(0.0, 2.0, 0.0));
    assert!(
        online.until(10, |o| o.seen("PointLight").is_some()),
        "lampe jamais revenue"
    );
    assert!(
        ground(&mut online).length() < 0.02,
        "{}",
        ground(&mut online)
    );
}

/// Une caisse qui bascule, un rotor posé debout et un ballon qui gonfle : le joueur voit la même
/// chose que le serveur, avec le léger retard d'affichage habituel.
#[test]
fn a_tipping_crate_and_a_growing_ball_are_seen_as_they_are() {
    // Une machine figée prive l'affichage de positions : l'écart est alors normal. À 9° par tick,
    // un tick en retard de 50 ms suffit pour 4,5°. La scène est rejouée, et la dernière fois rien
    // n'est excusé.
    for _ in 0..2 {
        match tip_and_grow(Duration::from_millis(30)) {
            None => return,
            Some(gap) => eprintln!("machine figée {gap:?} pendant la bascule : on recommence"),
        }
    }
    assert_eq!(tip_and_grow(Duration::MAX), None);
}

/// Joue et vérifie la scène. Rien n'est vérifié, et l'arrêt est renvoyé, si la machine s'est figée
/// plus de `frozen` entre deux images de la bascule.
fn tip_and_grow(frozen: Duration) -> Option<Duration> {
    let mut online = Online::start(
        "bascule",
        &[
            at(
                3.0,
                json!({"Name": "caisse", "Model3d": {"model": "@cube"}}),
            ),
            at(
                6.0,
                json!({"Name": "ballon", "Model3d": {"model": "@sphere"}}),
            ),
        ],
    );
    let pose = |engine: &mut se_core::Engine, name: &str| {
        let world = &mut engine.world;
        world
            .query::<(&se_ecs::Name, &Transform3d)>()
            .iter(world)
            .find(|(n, _)| n.0 == name)
            .map(|(_, t)| *t)
    };
    assert!(online.until(10, |o| pose(&mut o.player.engine, "ballon").is_some()));
    online.until(1, |_| false);
    // Un tour complet autour de X en deux secondes, à la verticale comprise.
    let mut truth: Vec<(f64, Transform3d)> = Vec::new();
    let (mut worst, mut seen) = (0.0f32, 0);
    let first = online.game.net.tick();
    let (mut last, mut longest) = (Instant::now(), Duration::ZERO);
    online.until(3, |o| {
        longest = longest.max(last.elapsed());
        last = Instant::now();
        let tick = o.game.net.tick();
        if truth.last().is_none_or(|(t, _)| *t < f64::from(tick)) {
            if let Some(t) = pose(&mut o.game.engine, "caisse") {
                truth.push((f64::from(tick), t));
            }
            let turned = (tick - first).min(40) as f32;
            let world = &mut o.game.engine.world;
            for (name, mut t) in world
                .query::<(&se_ecs::Name, &mut Transform3d)>()
                .iter_mut(world)
            {
                match name.0.as_str() {
                    "caisse" => {
                        let q = glam::Quat::from_rotation_x((turned * 9.0).to_radians());
                        let (y, x, z) = q.to_euler(glam::EulerRot::YXZ);
                        t.rotation = Vec3::new(x, y, z) * 180.0 / std::f32::consts::PI;
                    }
                    "ballon" => t.scale = Vec3::splat(1.0 + turned / 20.0),
                    _ => {}
                }
            }
        }
        let (Some(at), Some(shown)) = (
            o.player.net.display_tick(),
            pose(&mut o.player.engine, "caisse"),
        ) else {
            return false;
        };
        let after = truth.partition_point(|(t, _)| *t <= at);
        if let (Some((a, from)), Some((_, to))) =
            (after.checked_sub(1).map(|i| truth[i]), truth.get(after))
        {
            let right = from.quat().slerp(to.quat(), (at - a) as f32);
            worst = worst.max(right.angle_between(shown.quat()).to_degrees());
            seen += 1;
        }
        false
    });
    if longest > frozen {
        return Some(longest);
    }
    println!("bascule : écart {worst:.2}° au pire sur {seen} images");
    assert!(
        seen > 100 && worst < 3.0,
        "écart {worst}° sur {seen} images"
    );
    let ball = pose(&mut online.player.engine, "ballon").unwrap();
    assert!((ball.scale.x - 3.0).abs() < 1e-3, "{ball:?}");
    // Au repos depuis longtemps : la pose exacte, sans trame.
    online.until(2, |_| false);
    let (right, shown) = (
        pose(&mut online.game.engine, "caisse").unwrap(),
        pose(&mut online.player.engine, "caisse").unwrap(),
    );
    assert!(
        right.quat().angle_between(shown.quat()) < 0.01,
        "{right:?} / {shown:?}"
    );
    None
}

/// Un objectif de quête reste sur la carte de tous, même à 600 m et en mouvement.
#[test]
fn a_far_moving_objective_stays_on_the_map() {
    let mut online = Online::start(
        "objectif",
        &[at(
            600.0,
            json!({"Name": "convoi", "MapMarker": {"label": "Convoi", "edge": true}}),
        )],
    );
    assert!(
        online.until(10, |o| o.seen("MapMarker").is_some()),
        "objectif absent de la carte"
    );
    let shown = |o: &mut Online| {
        let world = &mut o.player.engine.world;
        world
            .query::<(&se_ecs::MapMarker, &Transform3d)>()
            .iter(world)
            .map(|(_, t)| t.translation.z)
            .next()
            .unwrap()
    };
    // 15 m/s pendant 4 s, sans jamais s'arrêter.
    let mut worst = 0.0f32;
    let start = std::time::Instant::now();
    online.until(4, |o| {
        let z = start.elapsed().as_secs_f32() * 15.0;
        let world = &mut o.game.engine.world;
        for (_, mut t) in world
            .query::<(&se_ecs::MapMarker, &mut Transform3d)>()
            .iter_mut(world)
        {
            t.translation.z = z;
        }
        worst = worst.max((shown(o) - z).abs());
        false
    });
    assert!(worst < 25.0, "retard de {worst:.0} m sur la carte");
}

/// Un composant nouveau est soit envoyé aux joueurs, soit rangé ici parce qu'ils n'ont pas à le
/// recevoir. Sans ce choix, il marche en solo et manque en ligne sans que personne le voie.
const SERVER_ONLY: &[&str] = &[
    "Aircraft",
    "AuctionHouse",
    "AudioListener",
    "Autonomy",
    "Brain",
    "BrainFocus",
    "BrainMotor",
    "BrainOutput",
    "BrainVars",
    "BuildPiece",
    "Burden",
    "Camera2d",
    "Camera3d",
    "CameraFollow",
    "CharacterController",
    "CinePlayback",
    "CityPiece",
    "Climate",
    "Combatant",
    "ContactSound",
    "Crafting",
    "CraftingStation",
    "Creature",
    "CreatureBody",
    "CreatureLife",
    "CreatureSpawner",
    "CreatureWalk",
    "CriminalRecord",
    "Crop",
    "CrowdGait",
    "CrowdPriority",
    "Data",
    "DayCycle",
    "DestructionSettings",
    "DialogueState",
    "Director",
    "Dispatch",
    "Door",
    "DungeonInstance",
    "EconomyLedger",
    "ElectricState",
    "Environment",
    "Estate",
    "Fallen",
    // L'arbre coupé se voit par son modèle, la neige par ses particules.
    "FallingSnow",
    "Furniture",
    "GaitProbe",
    "GasBlast",
    "GasLink",
    "GasPiston",
    "GasVolume",
    "GroundEdit",
    "GrownTree",
    "Hands",
    "HeatSource",
    "HeatState",
    "HelmKeys",
    "Herd",
    "HerdMember",
    "ImposedDrag",
    "Inventory",
    "Job",
    "JointLine",
    "Joints2d",
    "Joints3d",
    "Key",
    "Landmark",
    "Ledger",
    "LifeActivity",
    "LifeMemory",
    "LifeObject",
    "LifePlace",
    "Living",
    "LivingCity",
    "LivingPart",
    "LivingPlace",
    "LivingSky",
    "MachineState",
    "Monster",
    "Mood",
    "NavAgent",
    "NavAlarm",
    "NavCover",
    "NavCrowd",
    "NavElevator",
    "NavExit",
    "NavGroup",
    "NavLink",
    "NavObstacle",
    "NavPress",
    "NavQueue",
    "NavQueueTicket",
    "NavSurface",
    "NavTrip",
    "NavWander",
    "Needs",
    "NetAudible",
    "NetImportance",
    "NetReach",
    "NoiseMaker",
    "Npc",
    "NpcMemory",
    "NpcObserver",
    "NpcPlace",
    "OpenVessel",
    "Party",
    "Perception",
    "Phone",
    "PhysicsBudget",
    "PhysicsTrial",
    "Plant",
    "PlantLife",
    "Player",
    "PlayerView",
    "PrefabLink",
    "Pulley",
    "Property",
    "QuestLog",
    "RaceCamera",
    "RaceCar",
    "RaceGame",
    "RaceHud",
    "RacePiece",
    "RaceProgress",
    "RaceState",
    "RealMaterial",
    "Relationships",
    "Resident",
    "ResourceNode",
    "RigidBody",
    "RigidBody3d",
    "RoomAir",
    "Rope",
    "RopeState",
    "RubbleShards",
    "Script",
    "ScriptState",
    "Seats",
    "SeeThrough",
    "Senses",
    "Shop",
    "SimLod",
    "SimViewer",
    "Skills",
    "SoftShape",
    "SpaceFlight",
    "Stroll",
    "StructurePart",
    "StructureWear",
    "SuspensionBridge",
    "TalkMemory",
    "TalkNpc",
    "Town",
    "TrackPoint",
    "TrafficCar",
    "TrailObstacle",
    "TrailPlayback",
    "TrailRecorder",
    "Tree",
    "Trek",
    "Vegetation",
    "VehicleAi",
    "VehicleControls",
    "VehicleShell",
    "VehicleState",
    "Vitals",
    "Wallet",
    "Wildfire",
    "WorldObject",
    "Zone",
    // Le visage filmé d'un joueur ne quitte jamais sa machine.
    "FaceCapture",
    // Eau, gouttes et terrain creusé : envoyés par leur propre flux (`se_liquid::stream`).
    "FlowField",
    "GroundBed",
    "LiquidDrops",
    "LiquidFlow",
    "LiquidGate",
    "LiquidSource",
    "LiquidSurge",
    "TerrainWear",
];

#[test]
fn every_component_is_sent_or_known_to_stay_on_the_server() {
    let config = ServerConfig {
        port: 0,
        ..ServerConfig::default()
    };
    let game = GameServer::new(&config).unwrap();
    let names = game.engine.registry.names();
    let forgotten: Vec<&str> = names
        .iter()
        .copied()
        .filter(|n| !game.net.replicates(n) && !SERVER_ONLY.contains(n))
        .collect();
    assert!(
        forgotten.is_empty(),
        "visibles ou audibles : à ajouter à SHOWN (crates/server/src/shown.rs) ; sinon, à \
         SERVER_ONLY : {forgotten:?}"
    );
    let useless: Vec<&&str> = SERVER_ONLY
        .iter()
        .filter(|n| game.net.replicates(n) || !names.contains(n))
        .collect();
    assert!(useless.is_empty(), "à retirer de SERVER_ONLY : {useless:?}");
}

/// Un personnage qui tombe ou pose le pied sur un plancher surélevé y trouve ce plancher chez le
/// joueur aussi, et non un sol plat à sa propre hauteur.
#[test]
fn feet_and_falling_bodies_find_the_real_floor_online() {
    let mut online = Online::start(
        "plancher",
        &[json!({"components": {
            "Name": "plancher",
            "Transform3d": {"translation": [4.0, 2.0, 0.0]},
            "Collider3d": {"shape": {"box": {"half_extents": [2.0, 0.25, 2.0]}}},
        }})],
    );
    let floor = |o: &mut Online| {
        let world = &o.player.engine.world;
        let ground = world.resource::<se_anim::GroundProvider>();
        (ground.0)(world, Vec3::new(4.0, 5.0, 0.0))
    };
    let found = online.until(10, |o| floor(o).is_some_and(|y| (y - 2.25).abs() < 0.01));
    assert!(found, "{:?}", floor(&mut online));
}

/// Une créature marche au serveur ; le joueur la voit avancer et bouger ses pattes, sans rien
/// calculer.
#[test]
fn a_creature_walks_in_front_of_a_player_online() {
    let plan = se_creature::describe("un crabe").unwrap().plan;
    let height = plan.stand_height();
    let mut online = Online::start(
        "creature",
        &[
            json!({"components": {
                "Name": "sol",
                "Transform3d": {"translation": [0.0, -0.5, 0.0], "scale": [60.0, 1.0, 60.0]},
                "Collider3d": {"shape": {"box": {"half_extents": [0.5, 0.5, 0.5]}}},
            }}),
            json!({"components": {
                "Transform3d": {"translation": [2.0, height, -2.0]},
                "Model3d": {"model": "models/caisse.glb"},
                "CreatureBody": {"plan": plan},
                "CreatureWalk": {"goal": [2.0, 0.0, -20.0]},
            }}),
        ],
    );
    let seen = |o: &mut Online| {
        let world = &mut o.player.engine.world;
        let mut query = world.query::<(&se_ecs::CreaturePose, &Transform3d)>();
        query
            .iter(world)
            .next()
            .map(|(p, t)| (p.tick, p.turns(), t.translation))
    };
    assert!(online.until(20, |o| seen(o).is_some()), "jamais vue");
    let (tick, turns, start) = seen(&mut online).unwrap();
    assert_eq!(turns.len(), 16, "deux os par patte");
    let walked = online.until(20, |o| {
        seen(o).is_some_and(|(_, _, at)| start.z - at.z > 0.5)
    });
    let (later, moved, at) = seen(&mut online).unwrap();
    assert!(walked, "partie de {start}, arrivée en {at}");
    assert!(later > tick);
    let widest = turns
        .iter()
        .zip(&moved)
        .map(|(a, b)| a.angle_between(*b))
        .fold(0.0, f32::max);
    assert!(widest > 0.02, "ses pattes ne bougent pas : {widest}");
}

/// Un éclair ne dure que 0,4 s et tombe souvent à des kilomètres : chacun le voit pendant qu'il
/// brille.
#[test]
fn a_distant_lightning_bolt_is_seen_while_it_lasts() {
    let mut online = Online::start("eclair", &[]);
    assert!(online.until(10, |o| o.seen("Name").is_some()
        || o.player.net.player().is_some()));
    let place = Vec3::new(2500.0, 0.0, -1800.0);
    online.game.engine.world.spawn((
        se_ecs::Bolt::default(),
        Transform3d::from_xyz(place.x, place.y, place.z),
    ));
    let bolts = |o: &mut Online| {
        let world = &mut o.player.engine.world;
        let mut bolts = world.query::<(&se_ecs::Bolt, &Transform3d)>();
        bolts.iter(world).next().map(|(b, t)| (*b, *t))
    };
    let mut seen = None;
    online.until(2, |o| {
        seen = bolts(o);
        seen.is_some()
    });
    let (bolt, t) = seen.expect("éclair jamais vu");
    let to = Vec3::from_array(bolt.to.expect("point frappé inconnu"));
    assert!(to.distance(place) < 200.0, "frappé en {to}");
    assert!(t.translation.distance(to) > 300.0, "part de {t:?}");
    assert!(online.until(3, |o| bolts(o).is_none()), "éclair resté");
}

/// Ce qu'une IA ou un script pose pendant la partie est vu comme ce qui vient de la scène.
#[test]
fn things_placed_during_the_game_are_seen_too() {
    let placed = [
        ("PointLight", json!({"intensity": 40.0, "range": 12.0})),
        ("Water", json!({"size": [6.0, 6.0]})),
        ("ParticleEmitter", json!({"rate": 20.0})),
        ("AudioEmitter", json!({"sound": "audio/pluie.ogg"})),
        (
            "Collider3d",
            json!({"shape": {"box": {"half_extents": [1.0, 1.0, 0.1]}}}),
        ),
        (
            "Billboard",
            json!({"image": "sprites/arbre.png", "size": [2.0, 3.0]}),
        ),
    ];
    let mut online = Online::start("pose", &[]);
    assert!(online.until(10, |o| o.player.net.player().is_some()));
    let mut history = se_command::CommandHistory::default();
    for (i, (name, value)) in placed.iter().enumerate() {
        let engine = &mut online.game.engine;
        let mut components = serde_json::Map::new();
        components.insert(
            "Transform3d".into(),
            json!({"translation": [i as f32, 0.0, 4.0]}),
        );
        components.insert((*name).into(), value.clone());
        history
            .execute(
                &mut engine.world,
                &engine.registry,
                se_command::CommandSource::Mcp {
                    client: "essai".into(),
                    tool: "create_entity".into(),
                },
                se_command::Command::CreateEntity {
                    scene_order: None,
                    id: None,
                    components: serde_json::from_value(Value::Object(components)).unwrap(),
                },
            )
            .unwrap();
    }
    for (name, _) in &placed {
        assert!(
            online.until(5, |o| o.seen(name).is_some()),
            "{name} jamais vu"
        );
    }
}

/// Deux joueurs voient le même troupeau, à la même place, fuir du même côté.
#[test]
fn two_players_see_the_same_herd_flee_the_same_way() {
    let mut online = Online::start(
        "troupeau",
        &[at(
            90.0,
            json!({"Herd": {"species": "deer", "ages": [2, 3, 3], "home": [90.0, 0.0], "range": 20.0}}),
        )],
    );
    let address = online.game.net.local_addr().unwrap().to_string();
    let args = ["--connect".to_owned(), address, "--headless".to_owned()];
    let mut options = NetOptions::parse(args.to_vec()).unwrap();
    options.assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let mut other = NetSession::new(options).unwrap();
    let mut last = Instant::now();
    fn herd(world: &mut se_ecs::world::World) -> Vec<Vec3> {
        let mut query = world.query::<(&se_anim::beast::BeastGait, &Transform3d)>();
        query.iter(world).map(|(_, t)| t.translation).collect()
    }
    let middle = |all: &[Vec3]| all.iter().sum::<Vec3>() / all.len().max(1) as f32;
    let ready = online.until(25, |o| {
        other.advance(last.elapsed(), MoveInput::default());
        last = Instant::now();
        herd(&mut o.player.engine.world).len() == 8 && herd(&mut other.engine.world).len() == 8
    });
    assert!(ready, "le troupeau n'est pas arrivé chez les deux joueurs");
    let start = middle(&herd(&mut online.game.engine.world));
    // Un coup de feu à côté d'eux.
    let from = start + Vec3::new(-14.0, 0.0, 5.0);
    let noise = se_command::Noise {
        position: from,
        loudness: 130.0,
        kind: "shot".into(),
        source: None,
        flat: false,
    };
    (online
        .game
        .engine
        .world
        .resource_mut::<se_command::Noises>())
    .push(noise);
    let fled = online.until(12, |o| {
        other.advance(last.elapsed(), MoveInput::default());
        last = Instant::now();
        middle(&herd(&mut o.game.engine.world)).distance(start) > 14.0
    });
    assert!(fled, "ils ne se sont pas enfuis");
    let (a, b) = (
        middle(&herd(&mut online.player.engine.world)) - start,
        middle(&herd(&mut other.engine.world)) - start,
    );
    assert!(a.normalize().dot(b.normalize()) > 0.99, "{a} et {b}");
    assert!(a.distance(b) < 2.0, "{a} et {b}");
    assert!(a.normalize().dot((start - from).normalize()) > 0.7, "{a}");
}

/// Un incendie de prairie est vu des joueurs, même loin, et disparaît quand il est éteint.
#[test]
fn a_grass_fire_is_seen_by_the_players() {
    let mut online = Online::start(
        "incendie",
        &[
            json!({"components": {
                "Environment": {"year": {"day": 220.0, "seconds_per_day": 86400.0}},
                "Climate": {"rain": 0.0},
            }}),
            at(
                150.0,
                json!({"Planting": {
                    "area": [120.0, 120.0],
                    "plants": [{"species": "grass", "density": 1.0}],
                }}),
            ),
        ],
    );
    assert!(online.until(15, |o| o.seen("PlantView").is_some()));
    let world = &mut online.game.engine.world;
    for mut life in world.query::<&mut se_ecs::PlantLife>().iter_mut(world) {
        for z in &mut life.zones {
            (z.grass, z.water) = (400.0, 0.0);
        }
    }
    let lit = se_heat::light_plants(world, Vec3::new(150.0, 0.0, 0.0), 6.0);
    assert_eq!(lit.len(), 1);
    let mut fire = Value::Null;
    let burning = online.until(15, |o| {
        fire = o.seen("WildfireView").unwrap_or_default();
        fire[0]["power"].as_f64().is_some_and(|p| p > 100.0)
    });
    assert!(burning, "{fire}");
    let world = &mut online.game.engine.world;
    let mut q =
        world.query_filtered::<se_ecs::entity::Entity, se_ecs::query::With<se_ecs::WildfireView>>();
    let found: Vec<_> = q.iter(world).collect();
    for e in found {
        world
            .entity_mut(e)
            .remove::<(se_ecs::Wildfire, se_ecs::WildfireView)>();
    }
    assert!(online.until(10, |o| o.seen("WildfireView").is_none()));
}
