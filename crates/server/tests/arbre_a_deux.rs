//! Phase 178 : deux joueurs voient le même arbre abattu tomber au même endroit, puis la même
//! repousse ; celui qui arrive après aussi.
//!
//! `cargo test -p server --test arbre_a_deux -- --nocapture`

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::PathBuf;
use std::time::{Duration, Instant};

use client::net_game::{NetOptions, NetSession};
use glam::Vec3;
use se_core::Tick;
use se_ecs::entity::Entity;
use se_ecs::{EntityId, Model3d, Transform3d, find_entity};
use se_gameplay::{GrownTree, TreeStage, call_direct};
use se_net::{MoveInput, NetId, ServerConfig};
use serde_json::{Value, json};
use server::GameServer;

/// 20 Ko/s.
const LIMIT: u32 = 20 * 1024;
const STEP: Duration = Duration::from_millis(50);

struct Table {
    game: GameServer,
    screens: Vec<NetSession>,
    assets: PathBuf,
    shown: Duration,
    beat: (u32, Instant),
    /// Plus gros débit vu par un joueur (octets/s).
    rate: u32,
}

impl Table {
    fn new() -> Self {
        let assets = std::env::temp_dir().join(format!("se_arbre_net_{}", std::process::id()));
        std::fs::create_dir_all(&assets).unwrap();
        std::fs::write(
            assets.join("pre.sescene"),
            r#"{ "version": 2, "entities": [ { "components": { "Name": "sol",
                "Transform3d": { "translation": [0, -0.5, 0] },
                "Collider3d": { "shape": { "box": { "half_extents": [90, 0.5, 90] } } } } } ] }"#,
        )
        .unwrap();
        se_core::register_asset_root(assets.clone());
        let config = ServerConfig {
            bind: [127, 0, 0, 1].into(),
            port: 0,
            slots: 4,
            scene: Some(assets.join("pre.sescene")),
            player_model: Some("@capsule".into()),
            ..ServerConfig::default()
        };
        Self {
            game: GameServer::new(&config).unwrap(),
            screens: Vec::new(),
            assets,
            shown: Duration::ZERO,
            beat: (0, Instant::now()),
            rate: 0,
        }
    }

    fn join(&mut self) {
        let to = self.game.net.local_addr().unwrap().to_string();
        let args = ["--connect", &to, "--headless"].map(str::to_owned);
        let mut options = NetOptions::parse(args).unwrap();
        options.assets.clone_from(&self.assets);
        options.resource_cache = Some(self.assets.join(format!("cache{}", self.screens.len())));
        self.screens.push(NetSession::new(options).unwrap());
    }

    fn live(&mut self, seconds: f32) {
        let first = self.game.net.tick();
        let ticks = (seconds * 20.0) as u32;
        let limit = Instant::now() + Duration::from_secs(90);
        loop {
            self.game.poll();
            let done = self.game.net.tick() - first;
            let now = Instant::now();
            if self.beat.0 != first + done {
                self.beat = (first + done, now);
            }
            let within = (now - self.beat.1).min(STEP);
            let dt = (STEP * (first + done) + within).saturating_sub(self.shown);
            self.shown += dt;
            for s in &mut self.screens {
                s.advance(dt, MoveInput::default());
            }
            let stats = self.game.net.viewer_stats(&self.game.engine.world);
            let now_rate = stats.iter().map(|v| v.bytes_per_sec).max().unwrap_or(0);
            self.rate = self.rate.max(now_rate);
            if done >= ticks {
                return;
            }
            assert!(now < limit, "le serveur n'avance plus : {done} ticks");
            std::thread::sleep(Duration::from_millis(3));
        }
    }

    fn call(&mut self, name: &str, args: &Value) -> Value {
        let registry = self.game.engine.registry.clone();
        call_direct(&mut self.game.engine.world, &registry, name, args).unwrap()
    }

    fn entity(&mut self, id: u64) -> Entity {
        find_entity(&mut self.game.engine.world, EntityId(id)).unwrap()
    }

    fn stage(&mut self, id: u64) -> TreeStage {
        let e = self.entity(id);
        self.game.engine.world.get::<GrownTree>(e).unwrap().stage
    }

    /// Chaque écran montre l'objet `id` avec le modèle du serveur, à sa place ; renvoie le plus
    /// grand écart (m) et angle (degrés).
    fn check(&mut self, id: u64) -> (f32, f32) {
        let e = self.entity(id);
        let world = &self.game.engine.world;
        let net = world.get::<NetId>(e).unwrap().0;
        let model = &world.get::<Model3d>(e).unwrap().model;
        let truth = *world.get::<Transform3d>(e).unwrap();
        let mut worst = (0.0_f32, 0.0_f32);
        for (i, s) in self.screens.iter().enumerate() {
            let seen = s.net.mirror_entity(net).expect("arbre absent");
            let world = &s.engine.world;
            assert_eq!(
                &world.get::<Model3d>(seen).unwrap().model,
                model,
                "écran {i}"
            );
            let t = world.get::<Transform3d>(seen).unwrap();
            worst.0 = worst.0.max(t.translation.distance(truth.translation));
            worst.1 = worst
                .1
                .max(t.quat().angle_between(truth.quat()).to_degrees());
        }
        worst
    }
}

#[test]
fn two_players_see_the_same_fall_and_the_same_regrowth() {
    let mut table = Table::new();
    table.join();
    table.join();
    let grown = table.call(
        "trees.grow",
        &json!({ "phrase": "un épicéa de 25 ans", "x": 12.0, "z": -8.0, "seed": 3 }),
    );
    let id = grown["entity"].as_u64().unwrap();
    table.live(2.0);
    table.check(id);

    let blow = json!({ "entity": id, "x": 14.0, "z": -8.0 });
    let top = (0..60)
        .find_map(|_| {
            table.live(0.1);
            table.call("trees.strike", &blow)["piece"].as_u64()
        })
        .unwrap();
    // Pendant la chute, les deux écrans suivent le même arbre.
    let mut falling = 0;
    for _ in 0..60 {
        table.live(0.5);
        if table.stage(top) == TreeStage::Lying {
            break;
        }
        let seen: Vec<Transform3d> = {
            let e = table.entity(top);
            let net = table.game.engine.world.get::<NetId>(e).unwrap().0;
            (table.screens.iter())
                .filter_map(|s| {
                    let e = s.net.mirror_entity(net)?;
                    s.engine.world.get::<Transform3d>(e).copied()
                })
                .collect()
        };
        if let [a, b] = seen[..] {
            falling += 1;
            let angle = a.quat().angle_between(b.quat()).to_degrees();
            assert!(
                angle < 6.0,
                "les écrans divergent pendant la chute : {angle:.1}°"
            );
        }
    }
    assert!(falling > 2, "chute jamais vue");
    assert_eq!(table.stage(top), TreeStage::Lying);
    table.live(1.5);
    let lying = table.check(top);
    let stump = table.check(id);
    println!("couché : écart {lying:?}, souche {stump:?}");
    assert!(lying.0 < 0.05 && lying.1 < 1.0, "{lying:?}");
    let e = table.entity(top);
    let up = table
        .game
        .engine
        .world
        .get::<Transform3d>(e)
        .unwrap()
        .quat()
        * Vec3::Y;
    assert!(up.x > 0.8, "il tombe du côté frappé : {up:?}");

    // La souche repousse ; un troisième joueur arrivé entre-temps voit la même chose.
    table.join();
    let wait = se_tree::tree("spruce").unwrap().regrow_ticks;
    table
        .game
        .engine
        .world
        .get_mut::<GrownTree>(e)
        .unwrap()
        .regrows = false;
    let mut ages = Vec::new();
    for _ in 0..4 {
        let from = table.entity(id);
        // Le temps d'attente est déjà passé.
        table.game.engine.world.resource_mut::<Tick>().0 += wait;
        table.live(1.5);
        table.check(id);
        let tree = table.game.engine.world.get::<GrownTree>(from).unwrap();
        assert_eq!(tree.stage, TreeStage::Standing);
        ages.push(tree.recipe.age);
    }
    println!(
        "âges de la repousse : {ages:?}, débit au plus {} o/s",
        table.rate
    );
    assert!(ages.windows(2).all(|w| w[0] < w[1]), "{ages:?}");
    assert!((ages[3] - 25.0).abs() < 1e-3, "{ages:?}");
    assert!(table.rate < LIMIT, "{} o/s", table.rate);
}
