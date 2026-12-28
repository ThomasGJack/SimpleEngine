//! Marche solide à travers le réseau : ce que le serveur décide et ce que le client prédit
//! restent la même chose, sur une plateforme mobile comme après une coupure en plein saut.

#![allow(clippy::unwrap_used)]

use std::time::{Duration, Instant};

use glam::{DVec3, Vec2, Vec3};
use se_core::Engine;
use se_ecs::Transform3d;
use se_ecs::entity::Entity;
use se_net::{
    BUTTON_WALK_JUMP, BUTTON_WALK_SPRINT, ClientOptions, ClientState, LagSettings, MoveInput,
    NetClient, NetPose, NetServer, Replicated, ReplicationRegistry, ServerConfig,
};
use se_physics::{
    BodyKind, Burden, CharacterWater, Climbable, Collider3d, ColliderShape3d, Physics3d,
    Physics3dConfig, RigidBody3d, install_physics3d, register_physics3d_components,
};
use se_walk::{ClientCharacters, ServerCharacters, WalkConfig};

const STEP: Duration = Duration::from_millis(50);

struct Game {
    server: Engine,
    net: NetServer,
    client: Engine,
    player: NetClient,
    characters: ClientCharacters,
    platform: Entity,
    origin: DVec3,
    ticks: u32,
    /// Tick où la plateforme commence à monter et descendre.
    lift_from: u32,
}

impl Game {
    /// `z` : place de la plateforme sur l'axe qu'elle ne parcourt pas ; `origin` : où tout le
    /// monde est posé.
    fn new(z: f32, origin: DVec3) -> Self {
        Self::late(z, origin, 100)
    }

    /// Idem, avec `latency` ms d'aller et retour.
    fn late(z: f32, origin: DVec3, latency: u64) -> Self {
        let mut server = Engine::new(20.0).unwrap();
        install_physics3d(&mut server, Physics3dConfig::default()).unwrap();
        let solid = |size: Vec3| {
            Collider3d::new(ColliderShape3d::Box {
                half_extents: size * 0.5,
            })
        };
        server.world.spawn((
            Transform3d::at(origin + DVec3::new(0.0, -0.5, 0.0)),
            solid(Vec3::new(60.0, 1.0, 60.0)),
            Replicated,
        ));
        let platform = server
            .world
            .spawn((
                Transform3d::at(origin + DVec3::new(3.0, 0.1, f64::from(z))),
                RigidBody3d::new(BodyKind::Kinematic),
                solid(Vec3::new(3.0, 0.2, 3.0)),
                Replicated,
            ))
            .id();
        let mut replication = ReplicationRegistry::base();
        for name in ["Collider3d", "RigidBody3d", "Climbable"] {
            replication.add(name, &server.registry).unwrap();
        }
        let config = ServerConfig {
            bind: [127, 0, 0, 1].into(),
            port: 0,
            player_model: Some("models/avatar.glb".into()),
            character: Some(serde_json::json!({})),
            spawn: Vec2::new(origin.x as f32, -origin.z as f32),
            ..ServerConfig::default()
        };
        let walk = WalkConfig::from_section(config.character.as_ref(), true).unwrap();
        let mut net = NetServer::bind(&config, replication).unwrap();
        net.set_walker(Some(Box::new(ServerCharacters::new(walk))));
        let mut client = Engine::new(20.0).unwrap();
        register_physics3d_components(&mut client.registry).unwrap();
        let mut options = ClientOptions::new(net.local_addr().unwrap(), "Ada");
        options.lag = LagSettings {
            latency: Duration::from_millis(latency),
            ..LagSettings::default()
        };
        let mut player = NetClient::connect(options).unwrap();
        let characters = ClientCharacters::new();
        player.set_walker(characters.walker());
        Self {
            server,
            net,
            client,
            player,
            characters,
            platform,
            origin,
            ticks: 0,
            lift_from: u32::MAX,
        }
    }

    /// Le même vent chez le serveur et chez le client (`Environment` est répliqué).
    fn storm(&mut self, wind: f32) {
        se_wind::install_wind(&mut self.server);
        let environment = se_ecs::Environment {
            wind: [wind, 0.0],
            ..se_ecs::Environment::default()
        };
        self.server.world.spawn(environment);
        self.client.world.spawn(environment);
    }

    /// Un tick du serveur ; la plateforme va et vient à 1,5 m/s et, à partir de
    /// `lift_from`, monte et descend d'un mètre.
    fn serve(&mut self) {
        self.ticks += 1;
        let t = self.ticks as f32 * 0.05;
        let lift = self.ticks.saturating_sub(self.lift_from) as f32 * 0.05;
        let mut at = self
            .server
            .world
            .get_mut::<Transform3d>(self.platform)
            .unwrap();
        let mut place = at.position();
        place.x = self.origin.x + f64::from(3.0 + 3.0 * (t * 0.5).sin());
        place.y = f64::from(0.1 + 0.5 * (1.0 - lift.cos()));
        at.set_position(place);
        self.net.receive(STEP, &mut self.server.world);
        self.net.apply_inputs(&mut self.server.world, 0.05);
        self.server.tick();
        self.net.send(&mut self.server.world, &self.server.registry);
    }

    /// Une image du client, comme dans le jeu.
    fn play(&mut self, dt: Duration, input: MoveInput) {
        let world = &mut self.client.world;
        self.characters.lend(world, self.player.mirror_entities());
        self.player.update(dt, input);
        self.characters.take_back(world);
        self.player.sync_world(world, &self.client.registry);
        ClientCharacters::mirror(world);
        se_wind::refresh_field(world);
    }

    /// Joue `ticks` ticks en temps réel, quatre images par tick. `online = false` : le client
    /// ne reçoit ni n'envoie rien.
    fn run(&mut self, ticks: u32, online: bool, mut input: impl FnMut(&Self) -> MoveInput) {
        for _ in 0..ticks {
            let begin = Instant::now();
            self.serve();
            for k in 1..=4 {
                if online {
                    let wanted = input(self);
                    self.play(STEP / 4, wanted);
                }
                let due = begin + STEP * k / 4;
                std::thread::sleep(due.saturating_duration_since(Instant::now()));
            }
        }
    }

    fn join(&mut self) {
        for _ in 0..100 {
            self.run(1, true, |_| MoveInput::default());
            if self.player.state() == &ClientState::Connected && self.player.stats().snapshots > 20
            {
                return;
            }
        }
        panic!("jamais connecté : {:?}", self.player.state());
    }

    fn at_server(&mut self) -> Vec3 {
        let entity = self.net.entity_of(self.player.player().unwrap()).unwrap();
        self.server
            .world
            .get::<Transform3d>(entity)
            .unwrap()
            .seen_from(self.origin)
            .translation
    }

    fn shown(&self) -> NetPose {
        self.player
            .display_pose(self.player.player().unwrap())
            .unwrap()
    }
}

/// La plateforme telle que le client la montre.
fn platform_pose(g: &Game) -> Option<NetPose> {
    g.player.entities().iter().find_map(|(id, e)| {
        let body = e.components.get("RigidBody3d")?;
        let moving = body.to_string().to_lowercase().contains("kinematic");
        moving.then(|| g.player.display_pose(*id)).flatten()
    })
}

/// Un point à une centaine de kilomètres du centre du monde (phase 113).
const FAR: DVec3 = DVec3::new(100_000.3, 0.0, -73_210.7);

#[test]
fn une_plateforme_mobile_porte_le_joueur_sans_correction_visible() {
    ride(DVec3::ZERO);
}

#[test]
fn une_plateforme_porte_aussi_bien_a_cent_kilometres() {
    ride(FAR);
}

fn ride(origin: DVec3) {
    let mut game = Game::new(0.0, origin);
    game.join();
    // Marche vers la plateforme, monte dessus, puis se laisse porter.
    let stay = |g: &Game| {
        let Some(platform) = platform_pose(g) else {
            return MoveInput::default();
        };
        let gap = platform.since(&g.shown());
        let axis = |d: f32| {
            if d.abs() < 0.5 { 0 } else { d.signum() as i8 }
        };
        MoveInput::new(axis(gap.x), axis(gap.y))
    };
    game.run(80, true, stay);
    // Porté sans toucher à rien pendant que la plateforme monte et descend aussi : à l'écran,
    // le joueur ne bouge pas par rapport à elle.
    game.lift_from = game.ticks;
    let mut previous: Option<Vec3> = None;
    let (mut slip, mut gap) = (0.0f32, 0.0f32);
    game.run(140, true, |g| {
        if let Some(platform) = platform_pose(g) {
            let local = g.shown().since(&platform);
            if let Some(previous) = previous.replace(local) {
                slip = slip.max(previous.distance(local));
            }
            gap = gap.max((local.z - 0.1).abs());
        }
        MoveInput::default()
    });
    println!("plateforme : glisse de {slip} m par image, écart au sol {gap} m");
    assert!(
        slip < 0.01,
        "le joueur tremble sur la plateforme : {slip} m"
    );
    assert!(gap < 0.02, "le joueur flotte ou s'enfonce : {gap} m");
    let ridden = game.at_server();
    let platform = game
        .server
        .world
        .get::<Transform3d>(game.platform)
        .unwrap()
        .seen_from(origin)
        .translation;
    let gap = ridden - platform;
    assert!(
        gap.x.abs() < 1.5 && gap.z.abs() < 1.5 && (gap.y - 0.1).abs() < 0.03,
        "pas sur la plateforme : {ridden} / {platform}"
    );
}

#[test]
fn une_coupure_en_plein_saut_ne_corrige_rien() {
    jump_offline(DVec3::ZERO);
}

#[test]
fn ni_a_cent_kilometres_du_centre() {
    jump_offline(FAR);
}

/// À l'écran, un pas vaut un pas : la marche en ligne droite avance régulièrement, au
/// dixième de millimètre près, là où un `f32` sauterait de 8 mm en 8 mm.
#[test]
fn la_marche_avance_regulierement_a_cent_kilometres() {
    let mut game = Game::new(20.0, FAR);
    game.join();
    game.run(10, true, |_| MoveInput::new(1, 0));
    let before = game.player.stats().corrections;
    let start = game.at_server();
    game.run(20, true, |_| MoveInput::new(1, 0));
    let walked = game.at_server() - start;
    println!("marche : {walked} en 20 ticks, {:?}", game.player.stats());
    // Un pas par entrée reçue : le nombre exact dépend du rythme des paquets.
    let step = ServerConfig::default().player_speed * 0.05;
    let steps = (walked.x / step).round();
    assert!(steps >= 15.0, "{walked}");
    assert!((walked.x - steps * step).abs() < 1e-4, "{walked}");
    assert!(walked.z.abs() < 1e-4 && walked.y.abs() < 1e-3, "{walked}");
    assert_eq!(game.player.stats().corrections, before);
}

fn jump_offline(origin: DVec3) {
    let mut game = Game::new(20.0, origin);
    game.join();
    let mut held = 0;
    game.run(9, true, |_| {
        held += 1;
        MoveInput::new(0, 1).with_buttons(if held > 12 { BUTTON_WALK_JUMP } else { 0 })
    });
    assert!(game.at_server().y > 0.2, "le joueur devrait être en l'air");
    // Un peu plus d'une seconde de silence : pour les autres, il retombe.
    game.run(26, false, |_| MoveInput::default());
    assert!(game.at_server().y < 0.01, "resté en l'air sans connexion");
    game.run(30, true, |_| MoveInput::new(0, 1));
    let stats = game.player.stats();
    println!("coupure : {stats:?}");
    assert!(stats.max_correction < 1e-3, "{stats:?}");
    assert!(game.at_server().y < 0.01);
}

#[test]
fn le_vent_emporte_le_joueur_sans_correction() {
    storm(DVec3::ZERO);
}

#[test]
fn le_vent_emporte_aussi_sans_correction_a_cent_kilometres() {
    storm(FAR);
}

fn storm(origin: DVec3) {
    let mut game = Game::new(20.0, origin);
    game.storm(62.0);
    game.join();
    let start = game.at_server();
    // Face au vent, qui le fait reculer, avec un saut.
    let mut held = 0;
    game.run(50, true, |_| {
        held += 1;
        let jump = (80..84).contains(&held);
        MoveInput::new(-1, 0).with_buttons(if jump { BUTTON_WALK_JUMP } else { 0 })
    });
    let stats = game.player.stats();
    let gone = game.at_server() - start;
    println!("tempête : {gone}, {stats:?}");
    assert!(gone.x > 2.0, "pas emporté : {gone}");
    assert!(stats.max_correction < 0.02, "{stats:?}");
}

/// Courir, s'essouffler, freiner et buter dans la plateforme : le client prédit chaque pas,
/// même quand le serveur change les réglages en pleine course.
#[test]
fn la_course_se_predit_sans_correction() {
    let mut game = Game::new(20.0, DVec3::ZERO);
    game.join();
    let section = serde_json::json!({
        "sprint_speed": 2.5, "acceleration": 6.0, "braking": 10.0,
        "stamina": 1.5, "stamina_recovery": 2.0
    });
    let config = WalkConfig::from_section(Some(&section), true).unwrap();
    let walker = Box::new(ServerCharacters::new(config));
    assert_eq!(game.net.replace_walker(section, walker), 1);
    game.run(12, true, |_| MoveInput::default());
    let walk = ServerConfig::default().player_speed;
    assert!((game.net.top_speed() - 2.5 * walk).abs() < 1e-4);
    let before = game.player.stats().corrections;
    let start = game.at_server();
    let mut top = 0.0f32;
    let mut path = vec![start];
    let mut winded = false;
    for tick in 0..60 {
        let along = if tick < 45 { 1 } else { 0 };
        game.run(1, true, |_| {
            MoveInput::new(0, along).with_buttons(BUTTON_WALK_SPRINT)
        });
        winded |= game.player.walk_state().winded;
        path.push(game.at_server());
        // Deux entrées peuvent tomber dans le même tick : vitesse moyenne sur huit ticks.
        if let [first, .., last] = path[path.len().saturating_sub(9)..] {
            top = top.max((last - first).length() / 0.4);
        }
    }
    let stats = game.player.stats();
    println!(
        "course : {} m, {top} m/s au plus vite, {stats:?}",
        (path[path.len() - 1] - start).length()
    );
    assert!(winded, "jamais essoufflé après deux secondes de course");
    assert!(top > walk * 1.5, "le joueur ne court pas : {top} m/s");
    assert!(top < 2.75 * walk, "plus vite que la course : {top} m/s");
    assert_eq!(stats.corrections, before, "{stats:?}");
}

/// Grimper, nager et porter à 150 ms : le client trouve les mêmes prises, la même eau et le même
/// poids que le serveur. Personne ne voit le joueur revenir en arrière.
#[test]
fn grimper_nager_et_porter_sans_correction_a_150_ms() {
    let mut game = Game::late(20.0, DVec3::ZERO, 150);
    let section = serde_json::json!({ "motion": "realistic", "stamina": 20.0 });
    let config = WalkConfig::from_section(Some(&section), true).unwrap();
    // Un grillage haut de 2,4 m et épais d'un mètre à l'ouest, un bassin à l'est.
    let fence = Collider3d::new(ColliderShape3d::Box {
        half_extents: Vec3::new(0.5, 1.2, 4.0),
    });
    let at = Transform3d::from_xyz(-2.5, 1.2, 0.0);
    (game.server.world).spawn((at, fence, Climbable::default(), Replicated));
    let water: se_physics::WaterMap = std::sync::Arc::new(|p: Vec3| {
        (p.x < -4.0 && p.y < 2.2).then_some(CharacterWater {
            surface: 2.2,
            velocity: Vec3::ZERO,
            density: 1000.0,
        })
    });
    for world in [&mut game.server.world, &mut game.client.world] {
        world
            .get_resource_or_init::<Physics3d>()
            .set_waters(Some(water.clone()));
    }
    game.join();
    game.net
        .replace_walker(section, Box::new(ServerCharacters::new(config)));
    let me = game.net.entity_of(game.player.player().unwrap()).unwrap();
    game.server.world.entity_mut(me).insert(Burden {
        mass: 12.0,
        volume: 20.0,
        ahead: -0.2,
        ..Burden::default()
    });
    game.run(20, true, |_| MoveInput::default());
    let before = game.player.stats().corrections;
    let (mut climbed, mut top, mut swam) = (0, 0.0f32, 0);
    let mut largest = 0.0f32;
    for tick in 0..400 {
        let was = game.shown();
        game.run(1, true, |_| {
            // Le saut se relâche une fois en haut : dans l'eau il ferait plonger ou bondir.
            let jump = if (10..260).contains(&tick) {
                BUTTON_WALK_JUMP
            } else {
                0
            };
            MoveInput::new(-1, 0).with_buttons(jump)
        });
        let now = game.shown();
        let flat = now.transform.translation - was.transform.translation;
        largest = largest.max(flat.length().hypot(now.height - was.height));
        let state = game.player.walk_state();
        climbed += u32::from(state.climb.is_some());
        let feet = game.at_server();
        top = top.max(feet.y);
        swam += u32::from(feet.x < -4.2 && !state.grounded);
    }
    let stats = game.player.stats();
    println!(
        "grimpé {climbed} ticks, haut {top} m, nagé {swam} ticks, {largest} m par tick, {stats:?}"
    );
    assert!(climbed > 20 && top > 2.3, "{climbed} {top}");
    assert!(swam > 20, "{swam}");
    assert_eq!(stats.corrections, before, "{stats:?}");
}
