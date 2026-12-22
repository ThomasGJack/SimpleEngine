//! Le poste de pilotage : touches, aide près du sol, et ce qui arrive quand le pilote part.

#![allow(clippy::unwrap_used)]

use se_command::EntityId;
use se_core::Engine;
use se_ecs::{Transform3d, find_entity};
use se_physics::{Physics3dConfig, add_physics3d_systems, register_physics3d_components};
use se_space::authoring::{Plan, board_command, describe, fly_command, ship_command};
use se_space::helm::{HelmKeys, Use, use_key};
use se_space::{Goal, Helm, SpaceFlight, install_space};
use serde_json::{Value, json};

struct Game {
    engine: Engine,
    ship: EntityId,
    pilot: EntityId,
}

impl Game {
    /// Un vaisseau posé et quelqu'un à son bord, aux commandes.
    fn new(kind: &str) -> Self {
        let mut engine = Engine::new(20.0).unwrap();
        register_physics3d_components(&mut engine.registry).unwrap();
        install_space(&mut engine).unwrap();
        add_physics3d_systems(&mut engine, Physics3dConfig::default());
        let asked = serde_json::from_value(json!({ "kind": kind })).unwrap();
        let plan = ship_command(&mut engine.world, asked).unwrap();
        let ship = plan.id;
        apply(&mut engine, plan);
        let mut game = Self {
            engine,
            ship,
            pilot: EntityId(0),
        };
        game.pilot = game.person();
        game.board(json!({ "id": game.pilot, "ship": ship, "pilot": true }))
            .unwrap();
        game.engine.run_ticks(2);
        game
    }

    fn person(&mut self) -> EntityId {
        let e = self.engine.world.spawn(Transform3d::default()).id();
        se_ecs::ensure_id(&mut self.engine.world, e).unwrap()
    }

    fn board(&mut self, args: Value) -> Result<(), String> {
        let request = serde_json::from_value(args).unwrap();
        let plan = board_command(&mut self.engine.world, &request)?;
        apply(&mut self.engine, plan);
        Ok(())
    }

    fn keys(&mut self, keys: &[&str], ticks: u32) {
        let request = serde_json::from_value(json!({ "id": self.ship, "keys": keys })).unwrap();
        let plan = fly_command(&mut self.engine.world, &request).unwrap();
        apply(&mut self.engine, plan);
        self.engine.run_ticks(u64::from(ticks));
    }

    fn flight(&mut self) -> SpaceFlight {
        let e = find_entity(&mut self.engine.world, self.ship).unwrap();
        self.engine.world.get::<SpaceFlight>(e).unwrap().clone()
    }

    fn helm(&mut self) -> Option<Helm> {
        let e = find_entity(&mut self.engine.world, self.ship).unwrap();
        self.engine.world.get::<Helm>(e).cloned()
    }

    fn state(&mut self) -> Value {
        describe(&mut self.engine.world, Some(self.ship)).unwrap()["ships"][0].clone()
    }

    fn height(&mut self) -> f64 {
        self.flight().reading.height
    }
}

fn apply(engine: &mut Engine, plan: Plan) {
    plan.command
        .apply_forward(&mut engine.world, &engine.registry)
        .unwrap();
}

#[test]
fn a_beginner_lands_the_shuttle_by_holding_one_key() {
    let mut game = Game::new("shuttle");
    game.keys(&["push"], 60);
    assert_eq!(game.state()["helm"]["keys"], json!(["push"]));
    game.keys(&[], 100);
    let high = game.height();
    assert!(high > 300.0, "{high} m");
    game.keys(&[], 60);
    assert!((game.height() - high).abs() < 0.5, "elle reste en l'air");
    // Un peu penchée, puis « reculer » jusqu'au bout.
    game.keys(&["nose_down"], 10);
    for _ in 0..60 {
        game.keys(&["back"], 20);
        if game.flight().state.landed {
            break;
        }
    }
    let end = game.flight().state;
    assert!(end.landed && end.destroyed.is_none(), "{end:?}");
    // Renversée au ras du sol, elle s'arrête au lieu de s'écraser.
    game.keys(&["push"], 15);
    game.keys(&["push", "nose_down"], 400);
    let end = game.flight().state;
    assert!(end.destroyed.is_none(), "{end:?}");
}

#[test]
fn one_pilot_at_a_time() {
    let mut game = Game::new("shuttle");
    let other = game.person();
    let ship = game.ship;
    let refused = game
        .board(json!({ "id": other, "ship": ship, "pilot": true }))
        .unwrap_err();
    assert!(refused.contains("un seul pilote"), "{refused}");
    game.board(json!({ "id": other, "ship": ship })).unwrap();
    assert!(game.board(json!({ "id": other, "pilot": true })).is_err());
    assert!(game.board(json!({ "id": other, "pilot": false })).is_err());
    let pilot = game.pilot;
    game.board(json!({ "id": pilot, "pilot": false })).unwrap();
    assert_eq!(game.helm(), None);
    game.board(json!({ "id": other, "pilot": true })).unwrap();
    assert_eq!(game.helm().unwrap().pilot, other);
    // Sans pilote, pas de touches à tenir ; un nom faux donne la liste.
    let ask = |game: &mut Game, args: Value| {
        fly_command(
            &mut game.engine.world,
            &serde_json::from_value(args).unwrap(),
        )
        .unwrap_err()
    };
    let wrong = ask(&mut game, json!({ "id": ship, "keys": ["gaz"] }));
    assert!(wrong.contains("nose_down"), "{wrong}");
    let mixed = json!({ "id": ship, "keys": ["push"], "throttle": 1.0 });
    assert!(ask(&mut game, mixed).contains("seul"));
}

#[test]
fn a_shuttle_left_by_its_pilot_stays_in_the_air() {
    let mut game = Game::new("shuttle");
    game.keys(&["push", "right"], 60);
    let pilot = find_entity(&mut game.engine.world, game.pilot).unwrap();
    game.engine.world.despawn(pilot);
    game.engine.run_ticks(100);
    assert_eq!(game.helm(), None);
    let (high, controls) = (game.height(), game.flight().controls);
    assert_eq!((controls.throttle, controls.turn), (0.0, glam::DVec3::ZERO));
    game.engine.run_ticks(200);
    let drift = game.height() - high;
    assert!(high > 300.0 && drift.abs() < 0.5, "{high} m, {drift} m");
}

#[test]
fn a_rocket_left_by_its_pilot_lands_by_itself() {
    let mut game = Game::new("rocket");
    game.keys(&["push"], 20 * 25);
    assert!(game.height() > 1_000.0);
    let pilot = game.pilot;
    game.board(json!({ "id": pilot, "pilot": false })).unwrap();
    assert_eq!(game.flight().pilot.goal, Goal::Land);
    for _ in 0..300 {
        game.engine.run_ticks(20);
        if game.flight().state.landed {
            break;
        }
    }
    let end = game.flight().state;
    assert!(end.landed && end.destroyed.is_none(), "{end:?}");
}

#[test]
fn a_goal_goes_on_without_its_pilot() {
    let mut game = Game::new("rocket");
    game.keys(&["orbit"], 40);
    game.keys(&[], 40);
    let pilot = game.pilot;
    game.board(json!({ "id": pilot, "pilot": false })).unwrap();
    game.engine.run_ticks(20);
    assert!(matches!(game.flight().pilot.goal, Goal::Orbit { .. }));
    assert!(game.flight().controls.throttle > 0.0);
}

#[test]
fn a_silent_connection_releases_the_keys() {
    let mut game = Game::new("shuttle");
    let ship = find_entity(&mut game.engine.world, game.ship).unwrap();
    game.engine.world.entity_mut(ship).insert(HelmKeys {
        push: true,
        left: 10,
        ..HelmKeys::default()
    });
    game.engine.run_ticks(9);
    assert!(game.flight().controls.throttle > 0.0);
    game.engine.run_ticks(3);
    assert!(game.flight().controls.throttle <= 0.0);
    assert!(game.helm().is_some(), "il garde sa place");
}

#[test]
fn the_same_key_boards_pilots_and_leaves() {
    let mut game = Game::new("shuttle");
    let world = &mut game.engine.world;
    let ship = find_entity(world, game.ship).unwrap();
    let pilot = find_entity(world, game.pilot).unwrap();
    let inside = world.get::<Transform3d>(pilot).unwrap().position();
    let ground = glam::DVec3::new(6.0, 0.0, 0.0);
    assert_eq!(use_key(world, None, ground), Some(Use::Board(ship)));
    assert_eq!(use_key(world, None, ground * 5.0), None);
    assert_eq!(use_key(world, Some(ship), inside), Some(Use::Release(ship)));
    assert_eq!(use_key(world, None, inside), Some(Use::Leave(ship)));
    let further = inside - glam::DVec3::Z * 2.0;
    assert_eq!(use_key(world, None, further), None, "déjà un pilote");
    world.entity_mut(ship).remove::<Helm>();
    assert_eq!(use_key(world, None, further), Some(Use::Take(ship)));
    // Vaisseau fermé : seuls les scripts décident.
    let mut vessel = world.get_mut::<se_space::Spaceship>(ship).unwrap();
    vessel.cabin.as_mut().unwrap().open = false;
    assert_eq!(use_key(world, None, further), None);
    assert_eq!(use_key(world, None, ground), None);
}
