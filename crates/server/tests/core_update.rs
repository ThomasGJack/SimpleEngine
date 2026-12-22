//! Validation de la phase 13 : mise à jour du cœur (niveau 3).
//!
//! 10 vrais clients UDP en jeu sur l'arène réseau. Le serveur annonce une mise à jour
//! (compte à rebours réannoncé chaque seconde, comme la commande console `update`), puis
//! [`GameServer::shutdown_for_update`] : sauvegarde des joueurs, message « redémarrage »,
//! instantané du monde, arrêt. Un nouveau serveur démarre sur le même port avec
//! `restore` (l'équivalent de `--restore`) et le même stockage des joueurs. Critère :
//! les 10 clients se reconnectent seuls avec leur jeton, à leur position d'avant, en
//! moins de 30 s, et le monde (scène) est restauré depuis l'instantané.

#![allow(clippy::unwrap_used)]

use std::net::{SocketAddr, UdpSocket};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use glam::Vec2;
use se_net::{ClientOptions, ClientState, MoveInput, NetClient, RespawnMode, ServerConfig};
use se_persist::{BatchSaver, MemoryStore};
use server::{GameServer, Persistence, ServerSetup};

const CLIENTS: usize = 10;
const MESSAGE: &str = "version 0.2";

fn free_port() -> u16 {
    UdpSocket::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn position(client: &NetClient) -> Option<Vec2> {
    Some(client.display_transform(client.player()?)?.translation)
}

fn all_connected(clients: &[NetClient]) -> bool {
    clients
        .iter()
        .all(|c| c.state() == &ClientState::Connected && position(c).is_some())
}

/// Fait tourner les clients (et le serveur s'il y en a un) jusqu'à `done`.
fn run_until(
    clients: &mut [NetClient],
    inputs: &[MoveInput],
    mut server: Option<&mut GameServer>,
    limit: Duration,
    what: &str,
    mut done: impl FnMut(&[NetClient]) -> bool,
) {
    let start = Instant::now();
    let mut last = Instant::now();
    while !done(clients) {
        std::thread::sleep(Duration::from_millis(5));
        if let Some(server) = server.as_deref_mut() {
            server.poll();
        }
        let now = Instant::now();
        for (client, input) in clients.iter_mut().zip(inputs) {
            client.update(now - last, *input);
        }
        last = now;
        assert!(
            start.elapsed() < limit,
            "{what} : délai dépassé ; états {:?}",
            clients.iter().map(NetClient::state).collect::<Vec<_>>()
        );
    }
}

fn start_server(config: &ServerConfig, store: &MemoryStore, save_dir: &Path) -> GameServer {
    let saver = BatchSaver::new(store.clone(), Duration::from_millis(200)).unwrap();
    GameServer::with_setup(
        config,
        ServerSetup {
            restore: Some(save_dir),
            persistence: Some(Persistence::new(saver, "memory")),
            ..ServerSetup::default()
        },
    )
    .unwrap()
}

#[test]
fn ten_clients_survive_a_core_update() {
    let save_dir = std::env::temp_dir().join(format!("se-core-update-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&save_dir);
    let config = ServerConfig {
        port: free_port(),
        bind: [127, 0, 0, 1].into(),
        respawn_mode: RespawnMode::LastPosition,
        scene: Some(
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/scenes/net_arena.sescene"),
        ),
        ..ServerConfig::default()
    };
    let addr = SocketAddr::from(([127, 0, 0, 1], config.port));
    let store = MemoryStore::new();
    let mut game = start_server(&config, &store, &save_dir);
    assert!(!game.restored, "aucun instantané au premier démarrage");

    let mut clients: Vec<NetClient> = (0..CLIENTS)
        .map(|i| NetClient::connect(ClientOptions::new(addr, format!("Joueur{i}"))).unwrap())
        .collect();
    let still = vec![MoveInput::default(); CLIENTS];
    run_until(
        &mut clients,
        &still,
        Some(&mut game),
        Duration::from_secs(20),
        "connexion",
        all_connected,
    );
    let tokens: Vec<String> = clients
        .iter()
        .map(|c| c.session_token().unwrap().to_owned())
        .collect();

    // Chacun part dans sa direction pendant 1,5 s, puis s'arrête.
    let dirs = [
        (1, 0),
        (0, 1),
        (-1, 0),
        (0, -1),
        (1, 1),
        (-1, 1),
        (1, -1),
        (-1, -1),
    ];
    let moves: Vec<MoveInput> = (0..CLIENTS)
        .map(|i| {
            let (x, y) = dirs[i % dirs.len()];
            MoveInput::new(x, y)
        })
        .collect();
    let spawned: Vec<Vec2> = clients.iter().map(|c| position(c).unwrap()).collect();
    let begin = Instant::now();
    run_until(
        &mut clients,
        &moves,
        Some(&mut game),
        Duration::from_secs(5),
        "déplacement",
        |_| begin.elapsed() >= Duration::from_millis(1500),
    );

    // Compte à rebours de 3 s, réannoncé chaque seconde (comme `update 3 version 0.2`).
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut announced = 0;
    while Instant::now() < deadline {
        let left = deadline
            .saturating_duration_since(Instant::now())
            .as_secs_f32();
        assert_eq!(game.net.announce_update(left, MESSAGE), CLIENTS);
        announced += 1;
        let next = (Instant::now() + Duration::from_secs(1)).min(deadline);
        run_until(
            &mut clients,
            &still,
            Some(&mut game),
            Duration::from_secs(2),
            "compte à rebours",
            |_| Instant::now() >= next,
        );
    }
    assert!(announced >= 3, "{announced} annonces seulement");
    for client in &clients {
        let notice = client
            .update_notice()
            .expect("annonce de mise à jour reçue");
        assert!(!notice.restarting);
        assert!(notice.text().contains(MESSAGE), "texte : {}", notice.text());
    }
    let before: Vec<Vec2> = clients.iter().map(|c| position(c).unwrap()).collect();
    // Distance parcourue depuis l'apparition (pas depuis l'origine : un joueur peut
    // apparaître à 6 m et revenir pile en (0, 0) selon l'ordre de connexion).
    for (p, s) in before.iter().zip(&spawned) {
        assert!(p.distance(*s) > 1.0, "un joueur n'a pas bougé : {s} → {p}");
    }

    // Fin du compte à rebours : sauvegarde, « redémarrage », instantané, arrêt.
    let update_started = Instant::now();
    let done = game.shutdown_for_update(MESSAGE, &save_dir).unwrap();
    println!("arrêt pour mise à jour : {done:?}");
    assert_eq!(done.players, Ok(CLIENTS));
    assert_eq!(done.notified, CLIENTS);
    assert!(done.entities > 0, "instantané vide");
    assert!(done.snapshot.is_file());
    // Les clients voient l'écran « redémarrage » puis passent en reconnexion.
    run_until(
        &mut clients,
        &still,
        None,
        Duration::from_secs(10),
        "message de redémarrage",
        |c| {
            c.iter().all(|c| {
                c.update_notice().is_some_and(|n| n.restarting)
                    || matches!(c.state(), ClientState::Reconnecting(_))
            })
        },
    );

    // Nouveau binaire : même port, même stockage, monde restauré.
    let mut game = start_server(&config, &store, &save_dir);
    assert!(game.restored, "le monde doit venir de l'instantané");
    run_until(
        &mut clients,
        &still,
        Some(&mut game),
        Duration::from_secs(30),
        "reconnexion automatique",
        |c| all_connected(c) && c.iter().all(|c| c.reconnects() == 1),
    );
    let back_after = update_started.elapsed();
    let begin = Instant::now();
    run_until(
        &mut clients,
        &still,
        Some(&mut game),
        Duration::from_secs(5),
        "premiers instantanés",
        |_| begin.elapsed() >= Duration::from_millis(500),
    );
    for (i, client) in clients.iter().enumerate() {
        let after = position(client).unwrap();
        assert_eq!(client.session_token(), Some(tokens[i].as_str()));
        assert!(
            client.update_notice().is_none(),
            "écran de mise à jour encore affiché"
        );
        assert!(
            (after - before[i]).length() < 0.05,
            "Joueur{i} : réapparu en {after}, attendu {}",
            before[i]
        );
    }
    println!(
        "mise à jour du cœur : {CLIENTS} clients revenus à leur position en {back_after:.1?} \
         (critère < 30 s), {} entités restaurées",
        done.entities
    );
    assert!(back_after < Duration::from_secs(30));
    let _ = std::fs::remove_dir_all(&save_dir);
}

/// Le monde restauré reprend au même tick : une poignée de main commencée avant la mise à jour
/// se termine après. Repartie de zéro, l'horloge l'aurait bloquée aussi longtemps que le
/// serveur avait déjà tourné.
#[test]
fn the_world_clock_goes_on_after_an_update() {
    let save_dir = std::env::temp_dir().join(format!("se-core-horloge-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&save_dir);
    let config = ServerConfig {
        port: free_port(),
        bind: [127, 0, 0, 1].into(),
        ..ServerConfig::default()
    };
    let store = MemoryStore::new();
    let mut game = start_server(&config, &store, &save_dir);
    let world = &mut game.engine.world;
    // Un serveur allumé depuis longtemps.
    world.insert_resource(se_core::Tick(100_000));
    let pair = [0.0, 1.0].map(|x| {
        let place = se_ecs::Transform3d::from_xyz(x, 0.0, 0.0);
        world.spawn((place, se_net::Replicated)).id()
    });
    se_command::assign_ids(world, &game.engine.registry);
    for (me, other) in [(pair[0], pair[1]), (pair[1], pair[0])] {
        let other = world.get::<se_ecs::EntityId>(other).unwrap().0;
        let hello = se_anim::Interaction::handshake(other);
        world.entity_mut(me).insert(hello);
    }
    let hands = |game: &mut GameServer| {
        let world = &mut game.engine.world;
        world.query::<&se_anim::Interaction>().iter(world).count()
    };
    for _ in 0..10 {
        game.tick();
    }
    let before = game.engine.tick_count();
    assert_eq!(hands(&mut game), 2, "poignée de main en cours");
    game.shutdown_for_update(MESSAGE, &save_dir).unwrap();

    let mut game = start_server(&config, &store, &save_dir);
    assert!(game.restored);
    assert_eq!(game.engine.tick_count(), before);
    assert_eq!(
        u64::from(game.net.tick()),
        before,
        "tick envoyé aux joueurs"
    );
    assert_eq!(hands(&mut game), 2, "la poignée de main continue");
    for _ in 0..80 {
        game.tick();
    }
    assert_eq!(hands(&mut game), 0, "et se termine");
    let _ = std::fs::remove_dir_all(&save_dir);
}
