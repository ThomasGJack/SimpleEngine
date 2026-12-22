//! Phase 38 : la session du navigateur (même code que dans la page) joue contre un vrai
//! serveur, à côté d'un client PC. Ici la session passe par une socket UDP ; dans le
//! navigateur, la même session passe par WebTransport ou WebSocket (test `browser.mjs`).

#![allow(clippy::unwrap_used)]

use std::net::{SocketAddr, UdpSocket};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use bevy_ecs::world::World;
use renet2_netcode::{ClientAuthentication, NativeSocket, NetcodeClientTransport};
use se_ecs::ComponentRegistry;
use se_net::{
    ClientOptions, ClientState, MoveInput, NETCODE_PROTOCOL_ID, NetClient, NetServer,
    ReplicationRegistry, ServerConfig,
};
use se_web::{SessionState, WebSession};

fn now() -> Duration {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap()
}

struct Web {
    session: WebSession,
    transport: NetcodeClientTransport,
}

impl Web {
    fn connect(server: SocketAddr, name: &str) -> Self {
        let socket = NativeSocket::new(UdpSocket::bind("127.0.0.1:0").unwrap()).unwrap();
        let auth = ClientAuthentication::Unsecure {
            socket_id: 0,
            server_addr: server,
            client_id: 0xC0FFEE,
            user_data: None,
            protocol_id: NETCODE_PROTOCOL_ID,
        };
        Self {
            session: WebSession::new(name, false),
            transport: NetcodeClientTransport::new(now(), auth, socket).unwrap(),
        }
    }

    fn update(&mut self, dt: Duration, input: MoveInput) {
        self.transport.update(dt, &mut self.session.client).unwrap();
        self.session.update(dt, input);
        self.transport
            .send_packets(&mut self.session.client)
            .unwrap();
    }
}

#[test]
fn browser_session_and_pc_player_see_each_other() {
    let config = ServerConfig {
        bind: [127, 0, 0, 1].into(),
        port: 0,
        ..ServerConfig::default()
    };
    let mut server = NetServer::bind(&config, ReplicationRegistry::base()).unwrap();
    let addr = server.local_addr().unwrap();
    let mut world = World::new();
    let registry = ComponentRegistry::with_base_components();
    let mut pc = NetClient::connect(ClientOptions::new(addr, "PC")).unwrap();
    let mut web = Web::connect(addr, "Navigateur");

    let step = Duration::from_millis(50);
    let mut acc = Duration::ZERO;
    let mut last = Instant::now();
    let start = Instant::now();
    let mut moved_from = None;
    loop {
        std::thread::sleep(Duration::from_millis(8));
        let t = Instant::now();
        let dt = t - last;
        last = t;
        server.receive(dt, &mut world);
        acc += dt;
        while acc >= step {
            acc -= step;
            server.apply_inputs(&mut world, step.as_secs_f32());
            server.send(&mut world, &registry);
        }
        // Le joueur navigateur va à droite après la connexion.
        let ready =
            web.session.state() == &SessionState::Connected && web.session.view().len() == 2;
        let input = if ready {
            MoveInput {
                x: 1,
                y: 0,
                ..MoveInput::default()
            }
        } else {
            MoveInput::default()
        };
        web.update(dt, input);
        pc.update(dt, MoveInput::default());

        let web_id = web.session.player();
        if let (true, Some(id)) = (ready, web_id)
            && moved_from.is_none()
        {
            moved_from = pc.display_transform(id).map(|t| t.translation.x);
        }
        let pc_sees_web_move = match (moved_from, web_id) {
            (Some(x0), Some(id)) => pc
                .display_transform(id)
                .is_some_and(|t| t.translation.x > x0 + 1.0),
            _ => false,
        };
        if pc_sees_web_move {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "trop lent : navigateur {:?}, PC {:?}, statut {}",
            web.session.state(),
            pc.state(),
            serde_json::to_string(&web.session.status()).unwrap()
        );
    }
    assert_eq!(pc.state(), &ClientState::Connected);
    // Le navigateur voit le joueur PC, et lui-même (prédit).
    let status = web.session.status();
    let pc_id = pc.player().unwrap();
    assert!(status.entities.iter().any(|e| e.net_id == pc_id && !e.own));
    assert!(status.entities.iter().any(|e| e.own && e.position[0] > 0.5));
    assert!(pc.entities().contains_key(&web.session.player().unwrap()));
    // Ce que le navigateur dessine : les deux joueurs avec le sprite répliqué du serveur,
    // aux poses affichées (le sien prédit), en 2D.
    let scene = web.session.scene();
    assert!(!scene.is_3d);
    assert_eq!(scene.entities.len(), 2);
    for e in &scene.entities {
        let sprite = e.look.sprite.as_ref().expect("sprite répliqué");
        assert_eq!(sprite.image, se_net::ServerConfig::default().player_sprite);
    }
    let own = scene.own().unwrap();
    assert!(
        (own.transform.translation.x - status.entities.iter().find(|e| e.own).unwrap().position[0])
            .abs()
            < 1e-4
    );
}

/// Phase 113 : le navigateur demande les fichiers du terrain de la carte et en tire le même
/// sol que le PC, à 100 km du centre aussi.
#[test]
fn browser_loads_the_terrain_files() {
    use glam::{Vec2, Vec3};
    use se_terrain::{Heightmap, Terrain, TerrainComponent};

    let folder = std::env::temp_dir().join(format!("toile_terrain_{}", std::process::id()));
    let mut terrain = Terrain::flat("colline", Vec2::splat(64.0), 1.0, 0.0).unwrap();
    let origin = Vec2::new(100_000.0, -100_000.0);
    let (cols, rows) = (terrain.heights.cols(), terrain.heights.rows());
    let data = (0..cols * rows)
        .map(|k| ((k % cols) as f32 * 0.3).sin() * 2.0 + (k / cols) as f32 * 0.1)
        .collect();
    terrain.heights = Heightmap::from_data(cols, rows, 1.0, origin, data).unwrap();
    terrain
        .save(&folder.join("terrains/colline.seterrain"))
        .unwrap();

    let config = ServerConfig {
        bind: [127, 0, 0, 1].into(),
        port: 0,
        ..ServerConfig::default()
    };
    let mut world = World::new();
    let mut registry = ComponentRegistry::with_base_components();
    se_terrain::register_terrain_components(&mut registry).unwrap();
    let mut replicated = ReplicationRegistry::base();
    replicated
        .add(se_terrain::TERRAIN_COMPONENT, &registry)
        .unwrap();
    let mut server = NetServer::bind(&config, replicated).unwrap();
    let place = |path: &str| {
        (
            TerrainComponent {
                path: path.to_owned(),
                chunk_size: 256.0,
                lod: 0,
            },
            se_ecs::Transform3d::IDENTITY,
            se_net::Replicated,
        )
    };
    world.spawn(place("terrains/colline.seterrain"));
    // Un serveur ne peut pas faire lire au navigateur un fichier hors des assets.
    world.spawn(place("../secret.seterrain"));

    let mut web = Web::connect(server.local_addr().unwrap(), "Navigateur");
    let step = Duration::from_millis(50);
    let mut asked = Vec::new();
    let spot = Vec3::new(origin.x + 20.5, 50.0, origin.y + 31.25);
    let start = Instant::now();
    let ground = loop {
        std::thread::sleep(Duration::from_millis(8));
        server.receive(step, &mut world);
        server.apply_inputs(&mut world, 0.05);
        server.send(&mut world, &registry);
        web.update(step, MoveInput::default());
        for path in web.session.wanted_files() {
            let content = std::fs::read(folder.join(&path)).map_err(|e| e.to_string());
            web.session.give_file(&path, content);
            asked.push(path);
        }
        if let Some(y) = web.session.ground(spot) {
            break y;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "pas de sol : fichiers demandés {asked:?}"
        );
    };
    std::fs::remove_dir_all(&folder).unwrap();
    assert!(
        (ground - terrain.height_at(spot.x, spot.z)).abs() < 0.01,
        "{ground}"
    );
    assert_eq!(asked.len(), 5, "{asked:?}");
    assert!(
        asked.iter().all(|p| p.starts_with("terrains/")),
        "{asked:?}"
    );
}

/// Rechargement de la page : avec son jeton, le joueur retrouve sa partie et sa place ; les
/// messages du serveur lui parviennent.
#[test]
fn a_reloaded_page_resumes_its_game() {
    let config = ServerConfig {
        bind: [127, 0, 0, 1].into(),
        port: 0,
        ..ServerConfig::default()
    };
    let mut server = NetServer::bind(&config, ReplicationRegistry::base()).unwrap();
    let addr = server.local_addr().unwrap();
    let mut world = World::new();
    let registry = ComponentRegistry::with_base_components();
    let step = Duration::from_millis(50);
    let mut play = |web: &mut Web, x: i8, done: &mut dyn FnMut(&Web) -> bool| {
        for _ in 0..400 {
            std::thread::sleep(Duration::from_millis(2));
            server.receive(step, &mut world);
            server.apply_inputs(&mut world, step.as_secs_f32());
            server.send(&mut world, &registry);
            web.update(
                step,
                MoveInput {
                    x,
                    ..MoveInput::default()
                },
            );
            if done(web) {
                return;
            }
        }
        panic!("{}", serde_json::to_string(&web.session.status()).unwrap());
    };
    let place = |web: &Web| web.session.scene().own().map(|e| e.transform.translation.x);

    let mut first = Web::connect(addr, "Léa");
    play(&mut first, 0, &mut |w| place(w).is_some());
    let start = place(&first).unwrap();
    play(&mut first, 1, &mut |w| place(w).unwrap() > start + 2.0);
    let token = first.session.token().unwrap().to_owned();
    let (left, player) = (place(&first).unwrap(), first.session.player());
    // La page se recharge.
    first.session.client.disconnect();
    first.transport.disconnect();
    let mut wait = 0;
    let mut again = Web::connect(addr, "Léa");
    again.session.resume(token.clone());
    play(&mut again, 0, &mut |w| {
        wait += 1;
        wait > 20 && place(w).is_some()
    });
    assert_eq!(again.session.token(), Some(token.as_str()));
    let back = place(&again).unwrap();
    assert!((back - left).abs() < 1.0, "{left} → {back} ({player:?})");
}

/// Une caisse qui bascule, une lampe posée dessus et la même lampe décrochée : le navigateur
/// montre ce que montre le PC.
#[test]
fn tilting_and_attached_objects_match_the_pc() {
    use glam::Vec3;
    use se_ecs::{EntityId, LocalTransform, Parent, PointLight, Transform3d};
    let config = ServerConfig {
        bind: [127, 0, 0, 1].into(),
        port: 0,
        ..ServerConfig::default()
    };
    let mut registry = ReplicationRegistry::base();
    let components = ComponentRegistry::with_base_components();
    registry.add("PointLight", &components).unwrap();
    let mut server = NetServer::bind(&config, registry).unwrap();
    let addr = server.local_addr().unwrap();
    let mut world = World::new();
    let step = Duration::from_millis(50);
    let pose = |rotation: Vec3| Transform3d {
        rotation,
        ..Transform3d::from_xyz(3.0, 1.0, 0.0)
    };
    let crate_box = world
        .spawn((EntityId(1), pose(Vec3::ZERO), se_net::Replicated))
        .id();
    let local = Transform3d::from_xyz(0.0, 1.0, 0.0);
    let lamp = world
        .spawn((
            EntityId(2),
            PointLight::default(),
            local,
            Parent {
                id: EntityId(1),
                local: Some(LocalTransform::D3(local)),
            },
            se_net::Replicated,
        ))
        .id();
    let mut web = Web::connect(addr, "Navigateur");
    let mut shown = Vec::new();
    for i in 0..260 {
        std::thread::sleep(Duration::from_millis(1));
        server.receive(step, &mut world);
        // La caisse tombe sur le côté, entre les tours 100 et 145.
        let angle = ((i - 100) as f32 * 2.0).clamp(0.0, 90.0);
        world
            .entity_mut(crate_box)
            .insert(pose(Vec3::new(0.0, 0.0, angle)));
        se_ecs::propagate_attachments(&mut world);
        server.send(&mut world, &components);
        server.send_tilts(&world, |_, _| false);
        server.flush();
        web.update(step, MoveInput::default());
        let scene = web.session.scene();
        let lit = scene.entities.iter().find(|e| e.look.light.is_some());
        if let Some(at) = lit.and_then(|e| e.transform3d) {
            shown.push(at.position().as_vec3());
        }
    }
    let real = world.get::<Transform3d>(lamp).unwrap().position().as_vec3();
    assert!((real - Vec3::new(2.0, 1.0, 0.0)).length() < 0.01, "{real}");
    let last = *shown.last().expect("la lampe arrive avec la caisse");
    assert!((last - real).length() < 0.05, "{last} au lieu de {real}");
    // En chemin, elle a suivi l'arc sans saut.
    let jump = shown
        .windows(2)
        .map(|w| w[0].distance(w[1]))
        .fold(0.0, f32::max);
    assert!(jump < 0.12, "saut de {jump} m");
    assert!(shown.iter().any(|p| p.x < 2.7 && p.y > 1.4), "pas d'arc");
}

/// Un orage local atteint le joueur navigateur comme le joueur PC : même endroit, même pluie.
#[test]
fn a_storm_is_the_same_in_the_browser() {
    let config = ServerConfig {
        bind: [127, 0, 0, 1].into(),
        port: 0,
        ..ServerConfig::default()
    };
    let mut server = NetServer::bind(&config, ReplicationRegistry::base()).unwrap();
    let addr = server.local_addr().unwrap();
    let mut world = World::new();
    let env = se_ecs::Environment::default();
    let mut sky = se_ecs::LivingSky::default();
    sky.add(se_ecs::WeatherSystem {
        velocity: Some([15.0, 0.0]),
        ..se_ecs::WeatherSystem::of_kind(se_ecs::WeatherSystemKind::Storm, [0.0, 0.0])
    });
    sky.advance(1200.0, &env);
    let entity = world.spawn((env, sky)).id();
    let registry = ComponentRegistry::with_base_components();
    let mut web = Web::connect(addr, "Navigateur");
    let step = Duration::from_millis(50);
    let (mut acc, mut last, start) = (Duration::ZERO, Instant::now(), Instant::now());
    let mut seen = 0;
    while seen < 60 {
        assert!(start.elapsed() < Duration::from_secs(20), "aucun ciel reçu");
        std::thread::sleep(Duration::from_millis(8));
        let dt = last.elapsed();
        last += dt;
        server.receive(dt, &mut world);
        acc += dt;
        while acc >= step {
            acc -= step;
            let mut sky = world.get_mut::<se_ecs::LivingSky>(entity).unwrap();
            sky.advance(step.as_secs_f32(), &env);
            server.sync_environment(&mut world, step.as_secs_f32());
            server.apply_inputs(&mut world, step.as_secs_f32());
            server.send(&mut world, &registry);
        }
        web.update(dt, MoveInput::default());
        let scene = web.session.scene();
        let Some(shown) = scene.living_sky.filter(|_| scene.time > 0.0) else {
            continue;
        };
        seen += 1;
        let real = world.get::<se_ecs::LivingSky>(entity).unwrap();
        // L'affichage suit le serveur avec le retard de l'interpolation, comme les joueurs.
        let late = real.clock - shown.clock;
        assert!((-0.1..1.0).contains(&late), "{late} s d'écart");
        let core = se_sky::SkyNow::new(real, &env);
        let place = real.position_of(&real.systems[0]);
        let here = se_sky::SkyNow::new(&shown, &env).sample(place[0], place[1]);
        assert!(here.rain > 10.0, "{} mm/h sous l'orage", here.rain);
        assert!((here.rain - core.sample(place[0], place[1]).rain).abs() < 2.0);
    }
}
