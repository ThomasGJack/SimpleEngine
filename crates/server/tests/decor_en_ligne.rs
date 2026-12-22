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
        ("GrassField", json!({"area": [10.0, 10.0]})),
        ("Light2d", json!({"radius": 5.0})),
        (
            "LiquidTank",
            json!({"size": [1.0, 1.0, 1.0], "layers": [{"liquid": "water", "volume": 0.5}]}),
        ),
        ("MusicTrigger", json!({"state": "calme", "radius": 5.0})),
        ("ParticleEmitter", json!({"rate": 20.0})),
        ("PointLight", json!({"intensity": 40.0, "range": 12.0})),
        ("ReflectionProbe", json!({})),
        ("RenderSettings", json!({})),
        ("RenderStyle", json!({"style": "toon"})),
        (
            "ReverbZone",
            json!({"size": [8.0, 4.0, 8.0], "preset": "hall"}),
        ),
        ("SmokeFire", json!({"power": 100.0})),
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
            .query::<bevy_ecs::entity::Entity>()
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
