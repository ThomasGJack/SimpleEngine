//! Validation de la phase 10 : persistance et reconnexion.
//!
//! - `killed_server_restarts_and_clients_come_back` : **vrai processus** `server` avec
//!   PostgreSQL, tué (`kill -9`) en pleine partie puis relancé sur le même port ; les vrais
//!   clients UDP se reconnectent seuls avec leur jeton et réapparaissent à leur dernière
//!   position sauvegardée. Ignoré sans `SE_TEST_DATABASE_URL` (obligatoire avec
//!   `SE_REQUIRE_DB=1`) :
//!
//!   ```text
//!   ./scripts/dev-postgres.sh start
//!   SE_TEST_DATABASE_URL=$(./scripts/dev-postgres.sh url) cargo test -p server --test reconnect -- --nocapture
//!   ```
//!
//! - `respawn_modes_with_memory_store` : serveur dans le test, stockage en mémoire partagé
//!   entre deux serveurs successifs ; `respawn_mode = "last_position"` puis `"spawn"`.

#![allow(clippy::unwrap_used)]

use std::net::{SocketAddr, UdpSocket};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use glam::Vec2;
use se_net::{ClientOptions, ClientState, MoveInput, NetClient, RespawnMode, ServerConfig};
use se_persist::{BatchSaver, MemoryStore};
use server::{GameServer, Persistence, ServerSetup};

fn database_url() -> Option<String> {
    match std::env::var("SE_TEST_DATABASE_URL") {
        Ok(url) if !url.is_empty() => Some(url),
        _ => {
            assert!(
                std::env::var("SE_REQUIRE_DB").as_deref() != Ok("1"),
                "SE_REQUIRE_DB=1 mais SE_TEST_DATABASE_URL est absente"
            );
            eprintln!("SE_TEST_DATABASE_URL absente : test du serveur tué ignoré");
            None
        }
    }
}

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

/// Fait tourner les clients (et le serveur dans le test s'il y en a un) jusqu'à `done`.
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

fn all_connected(clients: &[NetClient]) -> bool {
    clients
        .iter()
        .all(|c| c.state() == &ClientState::Connected && position(c).is_some())
}

fn spawn_server(config: &Path, url: &str) -> Child {
    Command::new(env!("CARGO_BIN_EXE_server"))
        .args(["--config", &config.display().to_string(), "--database", url])
        .stdin(Stdio::piped()) // console : rien à lire, mais pas fermée
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .spawn()
        .unwrap()
}

#[test]
fn killed_server_restarts_and_clients_come_back() {
    let Some(url) = database_url() else { return };
    let port = free_port();
    let dir = std::env::temp_dir().join(format!("se-reconnect-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let config = dir.join("test.seserver");
    std::fs::write(
        &config,
        format!(
            "version = 1\nname = \"Test reconnexion\"\nbind = \"127.0.0.1\"\nport = {port}\n\
             spawn = [0.0, 0.0]\nrespawn_mode = \"last_position\"\n"
        ),
    )
    .unwrap();
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let mut server = spawn_server(&config, &url);

    let names = ["Alice", "Bob", "Chloé"];
    let mut clients: Vec<NetClient> = names
        .iter()
        .map(|n| NetClient::connect(ClientOptions::new(addr, *n)).unwrap())
        .collect();
    let still = vec![MoveInput::default(); names.len()];
    run_until(
        &mut clients,
        &still,
        None,
        Duration::from_secs(20),
        "connexion",
        all_connected,
    );
    let tokens: Vec<String> = clients
        .iter()
        .map(|c| c.session_token().unwrap().to_owned())
        .collect();

    // Chacun part dans une direction pendant 2 s, puis s'arrête.
    let moves = vec![
        MoveInput::new(1, 0),
        MoveInput::new(0, 1),
        MoveInput::new(-1, -1),
    ];
    let begin = Instant::now();
    run_until(
        &mut clients,
        &moves,
        None,
        Duration::from_secs(5),
        "déplacement",
        |_| begin.elapsed() >= Duration::from_secs(2),
    );
    // Attente d'un lot de sauvegarde (positions confiées chaque seconde, lot toutes les 5 s).
    let begin = Instant::now();
    run_until(
        &mut clients,
        &still,
        None,
        Duration::from_secs(10),
        "sauvegarde",
        |_| begin.elapsed() >= Duration::from_secs(7),
    );
    let before: Vec<Vec2> = clients.iter().map(|c| position(c).unwrap()).collect();
    for p in &before {
        assert!(p.length() > 3.0, "le joueur n'a pas bougé : {p}");
    }

    // Arrêt brutal (SIGKILL : aucune sauvegarde de dernière minute), puis relance.
    server.kill().unwrap();
    server.wait().unwrap();
    let killed = Instant::now();
    let begin = Instant::now();
    run_until(
        &mut clients,
        &still,
        None,
        Duration::from_secs(10),
        "détection de la coupure",
        |c| {
            c.iter()
                .all(|c| matches!(c.state(), ClientState::Reconnecting(_)))
                || begin.elapsed() >= Duration::from_secs(1)
        },
    );
    let mut server = spawn_server(&config, &url);
    run_until(
        &mut clients,
        &still,
        None,
        Duration::from_secs(30),
        "reconnexion automatique",
        |c| all_connected(c) && c.iter().all(|c| c.reconnects() == 1),
    );
    let back_after = killed.elapsed();
    // Laisse arriver les premiers instantanés.
    let begin = Instant::now();
    run_until(
        &mut clients,
        &still,
        None,
        Duration::from_secs(5),
        "premiers instantanés",
        |_| begin.elapsed() >= Duration::from_millis(500),
    );
    for (i, client) in clients.iter().enumerate() {
        let after = position(client).unwrap();
        println!(
            "{} : avant {:?}, après {:?}, jeton conservé : {}",
            names[i],
            before[i],
            after,
            client.session_token() == Some(tokens[i].as_str())
        );
        assert_eq!(client.session_token(), Some(tokens[i].as_str()));
        assert!(
            (after - before[i]).length() < 0.05,
            "{} : réapparu en {after}, attendu {}",
            names[i],
            before[i]
        );
    }
    println!("serveur tué puis relancé : clients revenus en {back_after:.1?}");
    server.kill().unwrap();
    server.wait().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

fn memory_server(config: &ServerConfig, store: &MemoryStore) -> GameServer {
    let saver = BatchSaver::new(store.clone(), Duration::from_millis(200)).unwrap();
    GameServer::with_setup(
        config,
        ServerSetup {
            persistence: Some(Persistence::new(saver, "memory")),
            ..ServerSetup::default()
        },
    )
    .unwrap()
}

#[test]
fn respawn_modes_with_memory_store() {
    for mode in [RespawnMode::LastPosition, RespawnMode::Spawn] {
        let store = MemoryStore::new();
        let mut config = ServerConfig {
            port: free_port(),
            bind: [127, 0, 0, 1].into(),
            spawn: Vec2::new(10.0, 0.0),
            respawn_mode: mode,
            ..ServerConfig::default()
        };
        config.scene = None;
        let addr = SocketAddr::from(([127, 0, 0, 1], config.port));
        let mut game = memory_server(&config, &store);
        let mut clients = vec![NetClient::connect(ClientOptions::new(addr, "Dana")).unwrap()];
        run_until(
            &mut clients,
            &[MoveInput::default()],
            Some(&mut game),
            Duration::from_secs(15),
            "connexion",
            all_connected,
        );
        let begin = Instant::now();
        run_until(
            &mut clients,
            &[MoveInput::new(0, 1)],
            Some(&mut game),
            Duration::from_secs(5),
            "déplacement",
            |_| begin.elapsed() >= Duration::from_secs(1),
        );
        let begin = Instant::now();
        run_until(
            &mut clients,
            &[MoveInput::default()],
            Some(&mut game),
            Duration::from_secs(5),
            "arrêt",
            |_| begin.elapsed() >= Duration::from_millis(500),
        );
        let before = position(&clients[0]).unwrap();
        // Arrêt du serveur (sauvegarde des joueurs comme à l'arrêt normal), puis relance.
        assert_eq!(game.save_players().unwrap(), 1);
        game.net.shutdown();
        drop(game);
        let mut game = memory_server(&config, &store);
        run_until(
            &mut clients,
            &[MoveInput::default()],
            Some(&mut game),
            Duration::from_secs(20),
            "reconnexion",
            |c| all_connected(c) && c[0].reconnects() == 1,
        );
        let begin = Instant::now();
        run_until(
            &mut clients,
            &[MoveInput::default()],
            Some(&mut game),
            Duration::from_secs(5),
            "instantanés",
            |_| begin.elapsed() >= Duration::from_millis(300),
        );
        let after = position(&clients[0]).unwrap();
        let expected = match mode {
            RespawnMode::LastPosition => before,
            RespawnMode::Spawn => config.spawn,
        };
        println!("{mode:?} : avant {before}, après {after}");
        assert!(
            (after - expected).length() < 0.05,
            "{mode:?} : réapparu en {after}, attendu {expected}"
        );
        let metrics = game.metrics().persistence.unwrap();
        assert_eq!(metrics.backend, "memory");
    }
}
