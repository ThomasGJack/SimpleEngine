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
    ClientOptions, ClientState, MoveInput, NetClient, NetReach, NetServer, Replicated,
    ReplicationRegistry, ServerConfig,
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
        Self::with_cells(ServerConfig::default().aoi_cell_size)
    }

    fn with_cells(aoi_cell_size: f32) -> Self {
        let config = ServerConfig {
            bind: [127, 0, 0, 1].into(),
            port: 0,
            aoi_cell_size,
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

/// Un passager change de véhicule au tick où le premier disparaît : il reste affiché, sur le
/// second, et le jeu du joueur ne s'arrête pas.
#[test]
fn riders_survive_when_their_old_carrier_disappears() {
    let mut game = Game::new();
    let carrier = |world: &mut World, name: &str, x: f32| {
        world
            .spawn((
                Name::new(name),
                Transform3d::from_xyz(x, 0.0, 0.0),
                Replicated,
            ))
            .id()
    };
    let old = carrier(&mut game.world, "ancien", 5.0);
    let new = carrier(&mut game.world, "nouveau", -5.0);
    let riders: Vec<Entity> = (0..24)
        .map(|i| {
            let rider = carrier(&mut game.world, &format!("passager {i}"), 0.0);
            attach(&mut game.world, rider, old, Some(local([0.0, 1.0, 0.0]))).unwrap();
            rider
        })
        .collect();
    let place = |g: &mut Game, x: f32| {
        (0..24).all(|i| {
            pose(&mut g.mirror, &format!("passager {i}"))
                .is_some_and(|t| t.translation.distance(Vec3::new(x, 1.0, 0.0)) < 0.05)
        })
    };
    game.until("passagers à bord", |g| place(g, 5.0));
    let seen = |g: &mut Game| {
        let mut list: Vec<Entity> = g
            .mirror
            .query_filtered::<Entity, bevy_ecs::query::With<Parent>>()
            .iter(&g.mirror)
            .collect();
        list.sort_unstable();
        list
    };
    let before = seen(&mut game);
    for rider in riders {
        attach(&mut game.world, rider, new, Some(local([0.0, 1.0, 0.0]))).unwrap();
    }
    game.world.despawn(old);
    // Une saccade chez le joueur : il reçoit le changement et la disparition d'un seul coup.
    for _ in 0..8 {
        std::thread::sleep(STEP);
        game.server.receive(STEP, &mut game.world);
        game.server.send(&mut game.world, &game.registry);
    }
    game.until("passagers sur l'autre", |g| {
        pose(&mut g.mirror, "ancien").is_none() && place(g, -5.0) && seen(g).len() == 24
    });
    assert_eq!(before, seen(&mut game), "les mêmes entités, pas des copies");
}

/// Un circuit règle de grandes cellules d'intérêt pour voir toute la piste : une borne à 330 m,
/// posée ou déplacée, est à sa place et non ramenée à 256 m du joueur.
#[test]
fn wide_interest_cells_show_far_objects_where_they_are() {
    let mut game = Game::with_cells(400.0);
    let post = game
        .world
        .spawn((
            Name::new("borne"),
            Transform3d::from_xyz(330.0, 0.0, 12.0),
            Replicated,
        ))
        .id();
    let gap = |g: &mut Game, wanted: Vec3| {
        pose(&mut g.mirror, "borne").map_or(f32::MAX, |t| t.translation.distance(wanted))
    };
    game.until("borne affichée", |g| {
        pose(&mut g.mirror, "borne").is_some()
    });
    let begun = Instant::now();
    while begun.elapsed() < Duration::from_secs(2) {
        game.frame(|_| {});
        let off = gap(&mut game, Vec3::new(330.0, 0.0, 12.0));
        assert!(off < 0.05, "borne à {off} m de sa place");
    }
    let place = Vec3::new(-300.0, 0.0, 20.0);
    game.world.get_mut::<Transform3d>(post).unwrap().translation = place;
    game.until("borne déplacée", |g| gap(g, place) < 0.05);
}

/// Un objet visible de loin sort de la portée des instantanés (250 m) et s'arrête, ou se détache
/// là-bas : le joueur le voit à sa vraie place, pas là où il était en partant.
#[test]
fn an_object_that_stops_far_away_is_shown_where_it_is() {
    let mut game = Game::new();
    let far = |world: &mut World, name: &str, z: f32| {
        world
            .spawn((
                Name::new(name),
                Transform3d::from_xyz(0.0, 0.0, z),
                NetReach(1000.0),
                Replicated,
            ))
            .id()
    };
    let ball = far(&mut game.world, "ballon", 0.0);
    let balloon = far(&mut game.world, "montgolfière", 40.0);
    let basket = far(&mut game.world, "nacelle", 40.0);
    attach(
        &mut game.world,
        basket,
        balloon,
        Some(local([0.0, -2.0, 0.0])),
    )
    .unwrap();
    let at = |g: &mut Game, name: &str, wanted: Vec3| {
        pose(&mut g.mirror, name).is_some_and(|t| t.translation.distance(wanted) < 0.05)
    };
    game.until("objets affichés", |g| {
        at(g, "ballon", Vec3::ZERO) && at(g, "nacelle", Vec3::new(0.0, -2.0, 40.0))
    });
    // Tous deux avancent puis passent la limite en un pas.
    for x in [2.0, 4.0, 6.0, 8.0, 10.0, 400.0] {
        for (entity, z) in [(ball, 0.0), (balloon, 40.0)] {
            *game.world.get_mut::<Transform3d>(entity).unwrap() = Transform3d::from_xyz(x, 0.0, z);
        }
        let mut stepped = false;
        while !stepped {
            game.frame(|_| stepped = true);
        }
    }
    detach(&mut game.world, basket);
    let place = Vec3::new(380.0, -30.0, 40.0);
    game.world
        .get_mut::<Transform3d>(basket)
        .unwrap()
        .translation = place;
    game.until("ballon arrêté au loin", |g| {
        at(g, "ballon", Vec3::new(400.0, 0.0, 0.0))
    });
    game.until("nacelle posée au loin", |g| at(g, "nacelle", place));
}
