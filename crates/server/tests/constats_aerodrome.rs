//! Défauts relevés en construisant l'aérodrome et la soufflerie du jeu de démonstration : ce
//! qu'un script change ou crée en pleine partie, chaque joueur le voit.
#![allow(clippy::unwrap_used)]

use std::path::PathBuf;
use std::time::{Duration, Instant};

use bevy_ecs::entity::Entity;
use client::net_game::{NetOptions, NetSession};
use glam::{Vec2, Vec3};
use se_ecs::{Name, Transform, Transform3d};
use se_net::{MoveInput, ServerConfig};
use se_vehicle::workshop::edit::{self, Place, Wish};
use serde_json::{Value, json};
use server::{GameServer, ServerSetup};

struct Online {
    game: GameServer,
    player: NetSession,
    last: Instant,
}

impl Online {
    /// `client` : script exécuté chez le joueur.
    fn start(name: &str, flat: bool, entities: &Value, client: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("se-constats-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let scripts = dir.join("resources/essai/client");
        std::fs::create_dir_all(&scripts).unwrap();
        std::fs::write(
            dir.join("resources/essai/essai.seres"),
            "version = 1\nname = \"essai\"\nclient_scripts = [\"client/jeu.luau\"]\n",
        )
        .unwrap();
        std::fs::write(scripts.join("jeu.luau"), client).unwrap();
        let scene = dir.join("scenes/essai.sescene");
        std::fs::create_dir_all(dir.join("scenes")).unwrap();
        std::fs::write(
            &scene,
            json!({"version": 2, "entities": entities}).to_string(),
        )
        .unwrap();
        let config = ServerConfig {
            bind: [127, 0, 0, 1].into(),
            port: 0,
            scene: Some(scene),
            player_model: (!flat).then(|| "@capsule".into()),
            ..ServerConfig::default()
        };
        let game = GameServer::with_setup(
            &config,
            ServerSetup {
                resources: Some(&dir.join("resources")),
                ..ServerSetup::default()
            },
        )
        .unwrap();
        let mut args = vec!["--connect".to_owned()];
        args.push(game.net.local_addr().unwrap().to_string());
        args.extend(["--name", "Ana", "--headless"].map(str::to_owned));
        let mut options = NetOptions::parse(args).unwrap();
        options.assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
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

    /// Entité nommée `name` chez le joueur.
    fn seen(&mut self, name: &str) -> Option<Entity> {
        named(&mut self.player.engine.world, name)
    }
}

fn named(world: &mut bevy_ecs::world::World, name: &str) -> Option<Entity> {
    let mut query = world.query::<(Entity, &Name)>();
    query.iter(world).find(|(_, n)| n.0 == name).map(|(e, _)| e)
}

#[test]
fn a_resized_object_is_resized_for_every_player() {
    let at = |x: f32| json!({"translation": [x, 1.0, 0.0]});
    let mut online = Online::start(
        "taille",
        false,
        &json!([
            {"id": 11, "components": {"Name": "caisse", "Model3d": {"model": "@cube"}, "Transform3d": at(2.0)}},
            {"id": 12, "components": {"Name": "mur", "Model3d": {"model": "@cube"}, "Collider3d": {"shape": {"box": {"half_extents": [0.5, 0.5, 0.5]}}}, "Transform3d": at(4.0)}},
            {"id": 13, "components": {"Name": "lampe", "PointLight": {}, "Transform3d": at(5.0)}},
            {"id": 14, "components": {"Name": "drapeau", "Model3d": {"model": "@cube"}, "Transform3d": at(6.0), "Parent": {"id": 11, "local": at(0.0)}}}
        ]),
        "",
    );
    let world = &mut online.game.engine.world;
    let wish = Wish {
        text: Some("une berline".to_owned()),
        ..Wish::default()
    };
    let place = Place {
        name: "auto".to_owned(),
        at: Vec2::new(12.0, 0.0),
        ..Place::default()
    };
    let (car, _) = edit::create_command(world, wish.design().unwrap().0, &place).unwrap();
    car.apply_forward(world, &online.game.engine.registry)
        .unwrap();
    let names = ["caisse", "mur", "lampe", "drapeau", "auto"];
    assert!(online.until(15, |o| names.iter().all(|n| o.seen(n).is_some())));
    online.until(1, |_| false);
    let mut wrong = Vec::new();
    for size in [2.5, 1.0, 0.25] {
        for name in names {
            let world = &mut online.game.engine.world;
            let e = named(world, name).unwrap();
            if let Some(mut p) = world.get_mut::<se_ecs::Parent>(e) {
                if let Some(se_ecs::LocalTransform::D3(t)) = &mut p.local {
                    t.scale = Vec3::splat(size);
                }
            } else {
                world.get_mut::<Transform3d>(e).unwrap().scale = Vec3::splat(size);
            }
        }
        // Un objet qui bouge change de taille lui aussi.
        let mut pushed = Instant::now();
        online.until(4, |o| {
            if pushed.elapsed() > Duration::from_millis(40) {
                pushed = Instant::now();
                let world = &mut o.game.engine.world;
                let e = named(world, "caisse").unwrap();
                world.get_mut::<Transform3d>(e).unwrap().translation.x += 0.01;
            }
            false
        });
        for name in names {
            let world = &mut online.game.engine.world;
            let e = named(world, name).unwrap();
            let want = world.get::<Transform3d>(e).unwrap().scale;
            let e = online.seen(name).unwrap();
            let got = online
                .player
                .engine
                .world
                .get::<Transform3d>(e)
                .unwrap()
                .scale;
            if got != want {
                wrong.push(format!("{name} : {want} au serveur, {got} chez le joueur"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn a_resized_sprite_is_resized_for_every_player() {
    let mut online = Online::start(
        "sprite",
        true,
        &json!([{"id": 11, "components": {
            "Name": "ballon", "Sprite": {"image": "sprites/piece.png", "size": [1.0, 1.0]},
            "Transform": {"translation": [2.0, 1.0]}
        }}]),
        "",
    );
    assert!(online.until(15, |o| o.seen("ballon").is_some()));
    online.until(1, |_| false);
    for size in [2.5, 0.25] {
        let world = &mut online.game.engine.world;
        let e = named(world, "ballon").unwrap();
        world.get_mut::<Transform>(e).unwrap().scale = Vec2::splat(size);
        let mut got = None;
        let ok = online.until(4, |o| {
            let e = o.seen("ballon").unwrap();
            got = o.player.engine.world.get::<Transform>(e).map(|t| t.scale);
            got == Some(Vec2::splat(size))
        });
        assert!(ok, "{size} au serveur, {got:?} chez le joueur");
    }
}

#[test]
fn what_a_script_creates_is_seen_without_a_model() {
    let mut online = Online::start("cree", false, &json!([]), "");
    online.until(1, |_| false);
    let engine = &mut online.game.engine;
    let mut missing = Vec::new();
    let made = [
        ("cape", "WindCloth", json!({})),
        (
            "mur sourd",
            "AudioOccluder",
            json!({"size": [4.0, 3.0, 0.2]}),
        ),
        ("salle", "ReverbZone", json!({"size": [8.0, 4.0, 8.0]})),
        (
            "musique",
            "MusicTrigger",
            json!({"state": "calme", "radius": 5.0}),
        ),
        ("reflets", "ReflectionProbe", json!({})),
        (
            "arbres",
            "ScatterField",
            json!({"model": "@feuillu", "count": 10, "area": [5, 5]}),
        ),
        ("homme", "Character", json!({"parts": {}})),
        ("style", "RenderStyle", json!({"style": "toon"})),
        ("rendu", "RenderSettings", json!({})),
        ("eau", "LiquidFlow", json!({"size": [4.0, 4.0]})),
        ("camera", "PlayerCamera", json!({"distance": 4.0})),
        ("pluie", "Weather2d", json!({"kind": "rain"})),
        ("ombre", "Occluder2d", json!({})),
        ("fond", "ParallaxLayer", json!({})),
        ("jour", "Lighting2d", json!({})),
    ];
    for (i, (name, component, value)) in made.iter().enumerate() {
        let e = engine
            .world
            .spawn((
                se_ecs::EntityId(500 + i as u64),
                Name((*name).to_owned()),
                Transform3d::from_xyz(i as f32, 1.0, 0.0),
            ))
            .id();
        let mut e = engine.world.entity_mut(e);
        if let Err(e) = engine.registry.insert(&mut e, component, value.clone()) {
            missing.push(format!("{component} refusé : {e}"));
        }
    }
    online.until(8, |o| made.iter().all(|(n, ..)| o.seen(n).is_some()));
    for (name, component, _) in made {
        if online.seen(name).is_none() {
            missing.push(format!("{component} pas envoyé"));
        }
    }
    assert!(missing.is_empty(), "{missing:#?}");
}

#[test]
fn an_error_in_a_client_script_reaches_the_creator() {
    let mut online = Online::start(
        "erreur",
        false,
        &json!([]),
        "function on_start()\n    local rien = nil\n    rien.x = 1\nend\n",
    );
    let mut errors = Vec::new();
    online.until(15, |o| {
        let host = o
            .game
            .engine
            .world
            .get_non_send::<se_script::ScriptHost>()
            .unwrap();
        errors = host.logs.entries().cloned().collect();
        !errors.is_empty()
    });
    assert_eq!(errors.len(), 1, "{errors:?}");
    let error = &errors[0];
    assert_eq!(error.level, se_script::LogLevel::Error);
    assert_eq!(error.line, Some(3));
    assert!(error.file.ends_with("client/jeu.luau"), "{error:?}");
    assert!(error.message.starts_with("chez Ana : "), "{error:?}");
}

/// Terrain de 1 km de côté : une plaque dont les coins sont annoncés par le fichier.
fn terrain_glb() -> Vec<u8> {
    let points: [[f32; 3]; 3] = [
        [-500.0, 0.0, -500.0],
        [500.0, 0.0, -500.0],
        [0.0, 0.0, 500.0],
    ];
    let bin: Vec<u8> = points
        .iter()
        .flatten()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    let mut json = json!({
        "asset": {"version": "2.0"}, "scene": 0, "scenes": [{"nodes": [0]}],
        "nodes": [{"mesh": 0}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0}}]}],
        "accessors": [{"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3",
            "min": [-500.0, 0.0, -500.0], "max": [500.0, 0.0, 500.0]}],
        "bufferViews": [{"buffer": 0, "byteLength": bin.len()}],
        "buffers": [{"byteLength": bin.len()}]
    })
    .to_string()
    .into_bytes();
    json.resize(json.len().next_multiple_of(4), b' ');
    let mut out = b"glTF".to_vec();
    out.extend(2u32.to_le_bytes());
    out.extend(((28 + json.len() + bin.len()) as u32).to_le_bytes());
    for (kind, data) in [(b"JSON", &json), (b"BIN\0", &bin)] {
        out.extend((data.len() as u32).to_le_bytes());
        out.extend(kind);
        out.extend(data);
    }
    out
}

#[test]
fn a_big_model_is_sent_to_a_player_far_from_its_centre() {
    let assets = std::env::temp_dir().join(format!("se-constats-terrain-{}", std::process::id()));
    let mut online = Online::start("terrain", false, &json!([]), "");
    std::fs::write(assets.join("terrain.glb"), terrain_glb()).unwrap();
    assert!(online.until(10, |o| {
        let world = &mut o.game.engine.world;
        let mut players = world.query::<(&se_net::Player, &mut Transform3d)>();
        players
            .iter_mut(world)
            .map(|(_, mut t)| t.translation = Vec3::new(400.0, 0.0, 0.0))
            .count()
            > 0
    }));
    for (id, name, model) in [(700, "terrain", "terrain.glb"), (701, "borne", "@cube")] {
        online.game.engine.world.spawn((
            se_ecs::EntityId(id),
            Name(name.to_owned()),
            Transform3d::IDENTITY,
            se_ecs::Model3d::new(model),
        ));
    }
    assert!(
        online.until(8, |o| o.seen("terrain").is_some()),
        "terrain invisible à 400 m de son centre"
    );
    // Un petit objet au même endroit reste hors de vue.
    assert!(online.seen("borne").is_none());
}

/// `input.key_down` répond au clavier du joueur en ligne, comme en solo.
#[test]
fn an_online_script_reads_the_player_keyboard() {
    use client::keys;
    use client::winit::keyboard::{Key, KeyCode, PhysicalKey};
    const GREET: &str = r#"--!strict
function on_tick(_dt: number)
    if input.key_down("digit1") then
        if #world.query("Name") < 50 then
            entity.create({ Name = "salut", Transform = { translation = { 0, 0 } } })
        end
    end
end
"#;
    let mut online = Online::start("clavier", true, &json!([]), GREET);
    assert!(online.until(10, |o| o.player.net.player().is_some()));
    assert!(
        !online.until(1, |o| o.seen("salut").is_some()),
        "sans appui"
    );
    // La première touche des chiffres d'un clavier AZERTY.
    let one = PhysicalKey::Code(KeyCode::Digit1);
    let world = &mut online.player.engine.world;
    keys::apply(world, one, &Key::Character("&".into()), true);
    assert!(online.until(5, |o| o.seen("salut").is_some()), "pas lue");
}
