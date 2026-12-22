//! Validation de la phase 110 : une voiture avec quatre roues, deux phares et un passager se
//! déplace, se sauvegarde et se réplique d'un bloc.
//!
//! Vrais sockets UDP sur 127.0.0.1, en temps réel.

#![allow(clippy::unwrap_used)]

use std::time::{Duration, Instant};

use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use glam::Vec3;
use se_ecs::{
    ComponentRegistry, LocalTransform, Model3d, Name, Parent, PointLight, Transform3d, attach,
    detach,
};
use se_net::{
    ClientOptions, ClientState, MoveInput, NetClient, NetServer, Replicated, ReplicationRegistry,
    ServerConfig,
};

const PARTS: [(&str, [f32; 3]); 7] = [
    ("roue avant gauche", [-0.8, 0.3, -1.4]),
    ("roue avant droite", [0.8, 0.3, -1.4]),
    ("roue arrière gauche", [-0.8, 0.3, 1.4]),
    ("roue arrière droite", [0.8, 0.3, 1.4]),
    ("phare gauche", [-0.6, 0.6, -2.0]),
    ("phare droit", [0.6, 0.6, -2.0]),
    ("passager", [0.4, 0.5, 0.0]),
];

fn local(position: [f32; 3]) -> LocalTransform {
    LocalTransform::D3(Transform3d {
        translation: Vec3::from_array(position),
        ..Transform3d::IDENTITY
    })
}

fn spawn_car(world: &mut World) -> Entity {
    let car = world
        .spawn((
            Name::new("voiture"),
            Transform3d::from_xyz(5.0, 0.0, 0.0),
            Model3d::new("models/voiture.glb"),
            Replicated,
        ))
        .id();
    for (name, position) in PARTS {
        let part = world
            .spawn((Name::new(name), Transform3d::IDENTITY, Replicated))
            .id();
        if name.starts_with("phare") {
            world.entity_mut(part).insert(PointLight::default());
        } else {
            world
                .entity_mut(part)
                .insert(Model3d::new(format!("models/{}.glb", &name[..4])));
        }
        attach(world, part, car, Some(local(position))).unwrap();
    }
    car
}

fn pose(world: &mut World, wanted: &str) -> Option<Transform3d> {
    let mut query = world.query::<(&Name, &Transform3d)>();
    query
        .iter(world)
        .find(|(name, _)| name.0 == wanted)
        .map(|(_, t)| *t)
}

/// Écart le plus grand entre une pièce et la place qu'elle doit avoir sur la voiture.
fn worst_gap(world: &mut World) -> f32 {
    let car = LocalTransform::D3(pose(world, "voiture").unwrap());
    PARTS
        .iter()
        .map(|(name, position)| {
            let part = pose(world, name).unwrap_or_else(|| panic!("{name} absent"));
            let Some(LocalTransform::D3(expected)) = car.compose(&local(*position)) else {
                panic!("voiture en 2D");
            };
            part.translation.distance(expected.translation)
        })
        .fold(0.0, f32::max)
}

struct Game {
    server: NetServer,
    world: World,
    registry: ComponentRegistry,
    client: NetClient,
    mirror: World,
    last: Instant,
    accumulator: Duration,
}

const STEP: Duration = Duration::from_millis(50);

impl Game {
    fn new() -> Self {
        let config = ServerConfig {
            bind: [127, 0, 0, 1].into(),
            port: 0,
            ..ServerConfig::default()
        };
        let server = NetServer::bind(&config, ReplicationRegistry::base()).unwrap();
        let addr = server.local_addr().unwrap();
        Self {
            server,
            world: World::new(),
            registry: ComponentRegistry::with_base_components(),
            client: NetClient::connect(ClientOptions::new(addr, "Ana")).unwrap(),
            mirror: World::new(),
            last: Instant::now(),
            accumulator: Duration::ZERO,
        }
    }

    fn frame(&mut self, mut tick: impl FnMut(&mut World)) {
        std::thread::sleep(Duration::from_millis(8));
        let dt = self.last.elapsed();
        self.last += dt;
        self.server.receive(dt, &mut self.world);
        self.accumulator += dt;
        while self.accumulator >= STEP {
            self.accumulator -= STEP;
            tick(&mut self.world);
            self.server
                .apply_inputs(&mut self.world, STEP.as_secs_f32());
            self.server.send(&mut self.world, &self.registry);
        }
        self.client.update(dt, MoveInput::default());
        self.client.sync_world(&mut self.mirror, &self.registry);
    }

    fn until(&mut self, what: &str, mut done: impl FnMut(&mut Self) -> bool) {
        let start = Instant::now();
        while !done(self) {
            assert!(start.elapsed() < Duration::from_secs(10), "délai : {what}");
            self.frame(|_| {});
        }
    }
}

#[test]
fn a_car_with_its_parts_moves_saves_and_replicates_as_one() {
    let mut game = Game::new();
    let car = spawn_car(&mut game.world);
    game.until("connexion", |g| g.client.state() == &ClientState::Connected);

    // Dès que la voiture existe chez le client, toutes ses pièces y sont.
    game.until("apparition", |g| pose(&mut g.mirror, "voiture").is_some());
    assert!(worst_gap(&mut game.mirror) < 1e-3);

    // Elle avance en tournant : à chaque image, chaque pièce est à sa place.
    let start = pose(&mut game.mirror, "voiture").unwrap();
    let begun = Instant::now();
    while begun.elapsed() < Duration::from_secs(2) {
        game.frame(|world| {
            let mut t = world.get_mut::<Transform3d>(car).unwrap();
            t.rotation.y += 3.0;
            let forward = t.quat() * Vec3::NEG_Z;
            t.translation += forward * 0.5;
        });
        let gap = worst_gap(&mut game.mirror);
        assert!(gap < 1e-3, "pièce décalée de {gap} m chez le client");
        assert!(worst_gap(&mut game.world) < 1e-3);
    }
    let end = pose(&mut game.mirror, "voiture").unwrap();
    assert!(start.translation.distance(end.translation) > 3.0);

    // Sauvegarde et relecture dans un monde neuf.
    let text = se_core::scene_to_string(&mut game.world, &game.registry).unwrap();
    let mut loaded = World::new();
    se_core::load_scene_str(&mut loaded, &game.registry, &text, "voiture.sescene").unwrap();
    assert!(worst_gap(&mut loaded) < 1e-3);
    assert_eq!(loaded.query::<&Parent>().iter(&loaded).count(), PARTS.len());

    // Le passager descend : il reste où il est quand la voiture repart.
    let passenger = {
        let mut query = game.world.query::<(Entity, &Name)>();
        query
            .iter(&game.world)
            .find(|(_, n)| n.0 == "passager")
            .unwrap()
            .0
    };
    detach(&mut game.world, passenger);
    let left_at = pose(&mut game.world, "passager").unwrap().translation;
    game.until("descente", |g| {
        g.mirror.query::<&Parent>().iter(&g.mirror).count() == PARTS.len() - 1
            && pose(&mut g.mirror, "passager")
                .unwrap()
                .translation
                .distance(left_at)
                < 0.05
    });
    let begun = Instant::now();
    while begun.elapsed() < Duration::from_millis(600) {
        game.frame(|world| world.get_mut::<Transform3d>(car).unwrap().translation.x += 0.5);
        let seen = pose(&mut game.mirror, "passager").unwrap().translation;
        assert!(seen.distance(left_at) < 0.05, "{seen} au lieu de {left_at}");
    }

    // Un phare tombe et la voiture disparaît au même tick : ses pièces aussi, mais ni le
    // passager ni le phare tombé.
    let mut query = game.world.query::<(Entity, &Name)>();
    let light = query
        .iter(&game.world)
        .find(|(_, n)| n.0 == "phare gauche")
        .unwrap()
        .0;
    detach(&mut game.world, light);
    game.world.despawn(car);
    game.until("disparition", |g| pose(&mut g.mirror, "voiture").is_none());
    game.until("pièces retirées", |g| {
        g.mirror.query::<&Parent>().iter(&g.mirror).count() == 0
    });
    assert!(pose(&mut game.mirror, "phare droit").is_none());
    assert!(pose(&mut game.mirror, "phare gauche").is_some());
    assert!(pose(&mut game.mirror, "passager").is_some());

    // Un script du client supprime une entité du serveur : elle revient, sans planter.
    let mut query = game.mirror.query::<(Entity, &Name)>();
    let seen = query
        .iter(&game.mirror)
        .find(|(_, n)| n.0 == "passager")
        .unwrap()
        .0;
    game.mirror.despawn(seen);
    game.until("retour du passager", |g| {
        pose(&mut g.mirror, "passager").is_some()
    });
}
