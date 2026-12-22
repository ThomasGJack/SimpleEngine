//! Trois défauts vus dans une démo : un essai de l'IA faisait bannir le joueur, un objet lâché
//! restait en l'air, un joueur à vie nulle continuait de marcher.
#![allow(clippy::unwrap_used)]

use std::time::{Duration, Instant};

use bevy_ecs::entity::Entity;
use se_action::Action;
use se_combat::Health;
use se_ecs::Transform3d;
use se_nav::NavDoor;
use se_net::{ClientOptions, MoveInput, NetClient, NetId, Replicated, ServerConfig};
use se_xr::Grabbable;
use serde_json::json;
use server::GameServer;

struct Table {
    game: GameServer,
    client: NetClient,
    last: Instant,
}

impl Table {
    fn open() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "se-gestes-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let scene = dir.join("scene.sescene");
        let ground = json!({"version": 2, "entities": [{"components": {
            "Name": "sol",
            "Transform3d": {"translation": [0.0, -0.5, 0.0]},
            "Collider3d": {"shape": {"box": {"half_extents": [50.0, 0.5, 50.0]}}},
        }}]});
        std::fs::write(&scene, ground.to_string()).unwrap();
        let config = ServerConfig {
            bind: [127, 0, 0, 1].into(),
            port: 0,
            scene: Some(scene),
            player_model: Some("@capsule".into()),
            ..ServerConfig::default()
        };
        let game = GameServer::new(&config).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        let options = ClientOptions::new(game.net.local_addr().unwrap(), "Ana");
        let mut table = Self {
            game,
            client: NetClient::connect(options).unwrap(),
            last: Instant::now(),
        };
        table.play(1.5, MoveInput::default());
        assert!(table.client.player().is_some());
        table
    }

    fn play(&mut self, seconds: f32, input: MoveInput) {
        let end = Instant::now() + Duration::from_secs_f32(seconds);
        while Instant::now() < end {
            std::thread::sleep(Duration::from_millis(5));
            self.game.poll();
            let now = Instant::now();
            self.client.update(now - self.last, input);
            self.last = now;
        }
    }

    fn me(&self) -> u32 {
        self.client.player().unwrap()
    }

    fn avatar(&self) -> Entity {
        self.game.net.entity_of(self.me()).unwrap()
    }

    fn at(&self, e: Entity) -> glam::Vec3 {
        let world = &self.game.engine.world;
        world.get::<Transform3d>(e).unwrap().translation
    }

    fn act(&mut self, action: Action) -> se_action::ActionResult {
        let (me, tick) = (self.me(), self.game.net.tick());
        let game = &mut self.game;
        let (world, registry) = (&mut game.engine.world, &game.engine.registry);
        game.actions
            .rehearse(world, registry, &mut game.xr, me, action, tick, 20.0)
    }

    /// Pose un objet et renvoie son identifiant réseau.
    fn place(
        &mut self,
        at: glam::Vec3,
        component: impl bevy_ecs::component::Component,
    ) -> (Entity, u32) {
        let world = &mut self.game.engine.world;
        let pose = Transform3d {
            scale: glam::Vec3::splat(0.4),
            ..Transform3d::from_xyz(at.x, at.y, at.z)
        };
        let model = serde_json::from_value::<se_ecs::Model3d>(json!({"model": "@cylindre"}));
        let e = world
            .spawn((pose, model.unwrap(), component, Replicated))
            .id();
        self.game.net.assign_net_ids(world);
        (e, world.get::<NetId>(e).unwrap().0)
    }
}

#[test]
fn a_try_by_the_ai_is_not_held_against_the_player() {
    let mut table = Table::open();
    let (_, door) = table.place(glam::Vec3::new(30.0, 1.0, 0.0), NavDoor::default());
    for _ in 0..40 {
        let refused = table.act(Action::Door {
            target: door,
            open: true,
        });
        assert!(refused.reason.unwrap().contains("hors de portée"));
    }
    table.play(0.5, MoveInput::default());
    assert_eq!(table.game.actions.stats().suspicious, 0);
    assert!(table.game.admin.guard.detections(None).is_empty());
    assert!(
        table.game.net.entity_of(table.me()).is_some(),
        "toujours là"
    );
}

#[test]
fn a_dropped_object_falls_to_the_ground() {
    let mut table = Table::open();
    let near = table.at(table.avatar()) + glam::Vec3::X * 0.8;
    let (reel, id) = table.place(near.with_y(0.9), Grabbable { reach: 1.0 });
    let advice = table.act(Action::Take { target: id }).reason.unwrap();
    assert!(advice.contains("grab"), "{advice}");
    assert!(table.act(Action::Grab { target: id }).accepted);
    table.play(0.5, MoveInput::default());
    let carried = table.at(reel).y;
    assert!(carried > 0.5, "porté à {carried} m");
    assert!(table.act(Action::Drop {}).accepted);
    table.play(1.2, MoveInput::default());
    let y = table.at(reel).y;
    assert!((y - 0.2).abs() < 0.02, "posé sur le sol : {y}");
}

#[test]
fn a_player_without_life_stops_walking_until_healed() {
    let mut table = Table::open();
    let walk = MoveInput {
        x: 1,
        ..MoveInput::default()
    };
    let avatar = table.avatar();
    let set = |table: &mut Table, life: f32| {
        let health = Health {
            current: life,
            max: 100.0,
        };
        table.game.engine.world.entity_mut(avatar).insert(health);
        table.play(0.3, walk);
        let before = table.at(avatar);
        table.play(0.8, walk);
        table.at(avatar).distance(before)
    };
    assert!(set(&mut table, 100.0) > 1.0);
    assert!(set(&mut table, 0.0) < 0.05);
    assert!(set(&mut table, 50.0) > 1.0);
}
