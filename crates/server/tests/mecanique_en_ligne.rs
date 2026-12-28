//! Mécanique visible en ligne (phase 183) : le conducteur et un passant voient le même rapport,
//! entendent le même régime et ont la même panne, puis le même bloc moteur (phase 219), sans que le serveur envoie une seule pièce.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;
use std::time::{Duration, Instant};

use client::net_game::{NetOptions, NetSession};
use glam::Vec3;
use se_audio::{EngineDrive, EngineSound, Horn, HornDrive};
use se_command::EntityId;
use se_ecs::entity::Entity;
use se_ecs::{Model3d, Transform3d};
use se_net::{MoveInput, NetId, ServerConfig};
use se_vehicle::block::engine_command;
use se_vehicle::controls::drive_input;
use se_vehicle::mechanics::tools::mechanics_command;
use se_vehicle::{
    EngineHeat, RealCarParams, Vehicle, VehicleGears, VehicleKind, VehicleMechanics, VehicleParams,
    VehicleState, enter_vehicle, update_vehicle_sounds,
};
use serde_json::{Value, json};
use server::GameServer;

const STEP: Duration = Duration::from_millis(50);

struct Table {
    game: GameServer,
    screens: Vec<NetSession>,
    dir: PathBuf,
    shown: Duration,
    beat: (u32, Instant),
}

impl Table {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "se_mecanique_net_{}_{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("sol.sescene"),
            r#"{ "version": 2, "entities": [ { "components": { "Name": "sol",
                "Transform3d": { "translation": [0, -0.5, 0] },
                "Collider3d": { "shape": { "box": { "half_extents": [900, 0.5, 900] } } } } } ] }"#,
        )
        .unwrap();
        let config = ServerConfig {
            bind: [127, 0, 0, 1].into(),
            port: 0,
            slots: 4,
            scene: Some(dir.join("sol.sescene")),
            player_model: Some("@capsule".into()),
            ..ServerConfig::default()
        };
        Self {
            game: GameServer::new(&config).unwrap(),
            screens: Vec::new(),
            dir,
            shown: Duration::ZERO,
            beat: (0, Instant::now()),
        }
    }

    fn join(&mut self) {
        let to = self.game.net.local_addr().unwrap().to_string();
        let args = ["--connect", &to, "--headless"].map(str::to_owned);
        let mut options = NetOptions::parse(args).unwrap();
        options.assets.clone_from(&self.dir);
        options.resource_cache = Some(self.dir.join(format!("cache{}", self.screens.len())));
        self.screens.push(NetSession::new(options).unwrap());
    }

    /// `seconds` du temps du serveur ; `input` conduit le premier joueur.
    fn live(&mut self, seconds: f32, input: MoveInput) {
        let first = self.game.net.tick();
        let ticks = (seconds * 20.0) as u32;
        let limit = Instant::now() + Duration::from_secs(60);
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
            for (i, s) in self.screens.iter_mut().enumerate() {
                s.advance(dt, if i == 0 { input } else { MoveInput::default() });
                let own = s.vehicles.predicted_state();
                let own = own.and_then(|state| {
                    let car = s.engine.world.query::<(Entity, &Vehicle)>();
                    let mut car = car;
                    Some((car.iter(&s.engine.world).next()?.0, state))
                });
                update_vehicle_sounds(&mut s.engine.world, dt.as_secs_f32(), own);
            }
            if done >= ticks {
                return;
            }
            assert!(now < limit, "le serveur n'avance plus : {done} ticks");
            std::thread::sleep(Duration::from_millis(3));
        }
    }

    /// Pose ou change le moteur de `car` (phase 219).
    fn fit(&mut self, car: Entity, value: &Value) {
        let world = &mut self.game.engine.world;
        let id = *world.get::<EntityId>(car).unwrap();
        let command = engine_command(world, id, value.as_object().unwrap()).unwrap();
        let registry = &self.game.engine.registry;
        command.apply(world, registry).unwrap();
    }

    fn ask(&mut self, car: Entity, value: &Value) {
        let world = &mut self.game.engine.world;
        let id = *world.get::<EntityId>(car).unwrap();
        let command = mechanics_command(world, id, value.as_object().unwrap()).unwrap();
        let registry = &self.game.engine.registry;
        command.apply(world, registry).unwrap();
    }
}

#[test]
fn two_players_share_the_gear_and_the_fault() {
    let mut table = Table::new();
    table.join();
    table.join();
    table.live(2.0, MoveInput::default());
    let state = VehicleState {
        position: Vec3::new(6.0, 0.5, 0.0),
        ..VehicleState::default()
    };
    let params = RealCarParams::preset("propulsion").unwrap();
    let vehicle = Vehicle {
        params: VehicleParams::RealCar(params),
        ..Vehicle::new(VehicleKind::Car)
    };
    let id = EntityId(9001);
    let car = table.game.engine.world.spawn((
        id,
        vehicle,
        Model3d::new("@cube"),
        state.transform(&Transform3d::IDENTITY),
        state,
    ));
    let car = car.id();
    let avatar = table.screens[0].net.player().unwrap();
    let avatar = table.game.net.entity_of(avatar).unwrap();
    enter_vehicle(&mut table.game.engine.world, avatar, car, Some(0)).unwrap();
    table.live(1.0, MoveInput::default());
    let faults = json!({ "faults": { "dead_cylinders": [3] }, "gear": 1, "labels": true });
    table.ask(car, &faults);
    table.live(3.0, drive_input(1, 0, 0));
    table.ask(car, &json!({ "gear": 2 }));
    table.live(1.5, drive_input(1, 0, 0));

    let world = &table.game.engine.world;
    let truth = *world.get::<VehicleState>(car).unwrap();
    let mechanics = world.get::<VehicleMechanics>(car).unwrap().clone();
    let net = world.get::<NetId>(car).unwrap().0;
    assert_eq!(truth.car.gear, 2);
    assert!((truth.car.health.power() - 0.73).abs() < 0.01);
    for (i, s) in table.screens.iter().enumerate() {
        let seen = s.net.mirror_entity(net).unwrap();
        let world = &s.engine.world;
        assert_eq!(
            world.get::<VehicleMechanics>(seen),
            Some(&mechanics),
            "écran {i}"
        );
        assert_eq!(
            world.get::<VehicleGears>(seen).unwrap().gear,
            2,
            "écran {i}"
        );
        // Même panne et même régime à l'oreille.
        let heard = world.get::<EngineDrive>(seen).unwrap();
        assert_eq!(heard.faults.dead, 0b10, "écran {i}");
        assert_eq!(heard.gear, 2, "écran {i}");
        println!(
            "écran {i} : {:.0} tr/min pour {:.0}",
            heard.rpm, truth.car.rpm
        );
        assert!((heard.rpm / truth.car.rpm - 1.0).abs() < 0.12, "écran {i}");
    }
    let mine = table.screens[0].vehicles.predicted_state().unwrap();
    assert_eq!(
        (mine.car.gear, mine.car.health),
        (truth.car.gear, truth.car.health)
    );

    // Le même outil répare chez tout le monde.
    table.ask(car, &json!({ "repair": true }));
    table.live(1.0, MoveInput::default());
    for s in &table.screens {
        let seen = s.net.mirror_entity(net).unwrap();
        let own = s.engine.world.get::<VehicleMechanics>(seen).unwrap();
        assert!(!own.touches());
    }

    // Un moteur décrit d'une phrase : même son, même régime et même température partout.
    table.fit(
        car,
        &json!({ "describe": "un V8 6,2 L froid avec double sortie sport" }),
    );
    table.live(2.0, drive_input(1, 0, 0));
    let world = &table.game.engine.world;
    let sound = world.get::<EngineSound>(car).unwrap().clone();
    let truth = *world.get::<VehicleState>(car).unwrap();
    assert_eq!((sound.cylinders, sound.exhaust_parts().outlets), (8, 2));
    let heat = *world.get::<EngineHeat>(car).unwrap();
    assert!(heat.celsius < 60, "{heat:?}");
    for (i, s) in table.screens.iter().enumerate() {
        let seen = s.net.mirror_entity(net).unwrap();
        let world = &s.engine.world;
        assert_eq!(world.get::<EngineSound>(seen), Some(&sound), "écran {i}");
        let shown = world.get::<EngineHeat>(seen).unwrap();
        assert!((shown.celsius - heat.celsius).abs() <= 5, "écran {i}");
        let heard = world.get::<EngineDrive>(seen).unwrap();
        assert!(heard.warmth < 0.9, "écran {i} : {}", heard.warmth);
        assert!((heard.rpm / truth.car.rpm - 1.0).abs() < 0.12, "écran {i}");
    }
}

#[test]
fn a_horn_is_heard_by_the_other_players() {
    let mut table = Table::new();
    table.join();
    table.join();
    table.live(2.0, MoveInput::default());
    let state = VehicleState {
        position: Vec3::new(6.0, 0.5, 0.0),
        ..VehicleState::default()
    };
    let car = table.game.engine.world.spawn((
        EntityId(9001),
        Vehicle::new(VehicleKind::Car),
        Model3d::new("@cube"),
        state.transform(&Transform3d::IDENTITY),
        state,
    ));
    let car = car.id();
    let avatar = table.screens[0].net.player().unwrap();
    let avatar = table.game.net.entity_of(avatar).unwrap();
    enter_vehicle(&mut table.game.engine.world, avatar, car, Some(0)).unwrap();
    table.live(1.0, MoveInput::default());
    let net = table.game.engine.world.get::<NetId>(car).unwrap().0;
    let heard = |table: &Table| -> Vec<Option<HornDrive>> {
        let drive = |s: &NetSession| {
            let seen = s.net.mirror_entity(net).unwrap();
            s.engine.world.get::<HornDrive>(seen).cloned()
        };
        table.screens.iter().map(drive).collect()
    };
    let held = |table: &Table| -> Vec<bool> {
        let drives = heard(table);
        drives
            .iter()
            .map(|d| d.as_ref().is_some_and(|d| d.held))
            .collect()
    };
    assert_eq!(held(&table), [false, false]);
    let honk = MoveInput::default().with_horn(true);
    table.live(1.0, honk);
    assert_eq!(held(&table), [true, true]);
    table.live(1.0, MoveInput::default());
    assert_eq!(held(&table), [false, false]);

    // Un autre avertisseur posé par le jeu : tout le monde entend celui-là.
    let ship = Horn::preset("paquebot").unwrap();
    table.game.engine.world.entity_mut(car).insert(ship.clone());
    table.live(1.0, honk);
    for (i, drive) in heard(&table).into_iter().enumerate() {
        assert_eq!(*drive.unwrap().design, ship, "écran {i}");
    }

    // Descendu sans relâcher : il s'arrête.
    let world = &mut table.game.engine.world;
    se_vehicle::exit_vehicle(world, avatar, true).unwrap();
    table.live(1.5, MoveInput::default());
    assert_eq!(held(&table), [false, false]);
}
