//! Validation phase 47 : depuis une seule description, un mini-jeu RP multijoueur jouable.
//!
//! Le projet est généré sur disque, le vrai serveur le charge (scène + ressource Luau
//! générée), deux vrais clients UDP se connectent. Alice va voir le policier : elle est
//! embauchée, avance dans la quête d'accueil et touche son salaire. Bob reste sur la place :
//! il a son argent de départ et reste sans emploi. Tout est décidé par le serveur.

#![allow(clippy::unwrap_used)]

use std::net::{SocketAddr, UdpSocket};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use glam::Vec2;
use se_gamegen::{create_game, load_project, write_core_script};
use se_net::{ClientOptions, ClientState, MoveInput, NetClient, ServerConfig};
use serde_json::Value;
use server::{GameServer, ServerSetup};

const DESCRIPTION: &str = "Un petit serveur RP pour 16 joueurs dans un port de pêche, \
avec un policier, un médecin et un pêcheur.";

fn free_port() -> u16 {
    UdpSocket::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn position(c: &NetClient) -> Option<Vec2> {
    Some(c.display_transform(c.player()?)?.translation)
}

fn player_data(server: &mut GameServer, name: &str) -> Option<Value> {
    let scene = se_core::world_to_scene(&mut server.engine.world, &server.engine.registry).unwrap();
    scene
        .entities
        .iter()
        .find(|e| e.components.get("Name").and_then(Value::as_str) == Some(name))
        .and_then(|e| e.components.get("Data").cloned())
}

fn step(
    server: &mut GameServer,
    clients: &mut [NetClient],
    inputs: &[MoveInput],
    last: &mut Instant,
) {
    std::thread::sleep(Duration::from_millis(5));
    server.poll();
    let now = Instant::now();
    for (c, i) in clients.iter_mut().zip(inputs) {
        c.update(now - *last, *i);
    }
    *last = now;
}

#[test]
fn one_description_gives_a_playable_multiplayer_rp_game() {
    let dir = std::env::temp_dir().join(format!("se_gamegen_rp_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let engine_assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let (project, written) = create_game(DESCRIPTION, &dir, 7, Some(&engine_assets)).unwrap();
    assert_eq!(project.spec.template.as_str(), "rp");
    assert_eq!(project.spec.slots, 16);
    assert!(written.project_file.exists() && written.scene.exists());
    se_build::ProjectFile::load(&written.project_file).unwrap();

    // Paie toutes les secondes pour le test (même chaîne que l'outil balance_game).
    let mut project = load_project(&dir).unwrap();
    assert_eq!(project.npcs.len(), 4, "guide + 3 métiers");
    project.economy.pay_interval_secs = 1;
    write_core_script(&project, &dir).unwrap();
    let police = project
        .npcs
        .iter()
        .find(|n| n.role == "policier")
        .unwrap()
        .clone();
    let start_money = project.economy.start_money;

    let mut config = ServerConfig::load(&written.server_config).unwrap();
    let port = free_port();
    config.port = port;
    let mut server = GameServer::with_setup(
        &config,
        ServerSetup {
            resources: Some(&written.resources),
            ..ServerSetup::default()
        },
    )
    .unwrap();
    {
        let host = server
            .engine
            .world
            .get_non_send::<se_script::ScriptHost>()
            .unwrap();
        let loaded = host.loaded();
        assert!(
            loaded.iter().any(|n| n.contains("coeur")),
            "script généré non chargé : {loaded:?}"
        );
        for n in &loaded {
            assert!(
                host.load_error(n).is_none(),
                "script {n} invalide : {:?}",
                host.load_error(n)
            );
        }
    }

    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let mut clients: Vec<NetClient> = ["Alice", "Bob"]
        .iter()
        .map(|n| NetClient::connect(ClientOptions::new(addr, *n)).unwrap())
        .collect();
    let mut last = Instant::now();
    let begin = Instant::now();
    let still = [MoveInput::default(); 2];
    while !clients
        .iter()
        .all(|c| c.state() == &ClientState::Connected && position(c).is_some())
    {
        step(&mut server, &mut clients, &still, &mut last);
        assert!(
            begin.elapsed() < Duration::from_secs(20),
            "connexion trop longue"
        );
    }

    // Alice marche jusqu'au policier (devant le commissariat).
    let target = Vec2::from(police.position);
    let begin = Instant::now();
    loop {
        let p = position(&clients[0]).unwrap();
        let d = target - p;
        if d.length() < 0.8 {
            break;
        }
        let axis = |v: f32| {
            if v > 0.3 {
                1
            } else if v < -0.3 {
                -1
            } else {
                0
            }
        };
        let inputs = [MoveInput::new(axis(d.x), axis(d.y)), MoveInput::default()];
        step(&mut server, &mut clients, &inputs, &mut last);
        assert!(
            begin.elapsed() < Duration::from_secs(30),
            "Alice n'atteint pas le policier : {p} → {target}"
        );
    }
    // Quelques secondes sur place : embauche, étape de quête, paies.
    let begin = Instant::now();
    while begin.elapsed() < Duration::from_secs(3) {
        step(&mut server, &mut clients, &still, &mut last);
    }

    let alice = player_data(&mut server, "Alice")
        .expect("Alice sans Data : le script serveur ne tourne pas");
    assert_eq!(alice["metier"], "policier", "{alice}");
    assert_eq!(alice["quete"], "quete_accueil", "{alice}");
    assert!(
        alice["etape"].as_u64().unwrap() >= 2,
        "étape de quête : {alice}"
    );
    assert!(alice["paies"].as_u64().unwrap() >= 1, "{alice}");
    assert!(
        alice["argent"].as_u64().unwrap() > u64::from(start_money),
        "{alice}"
    );
    let bob = player_data(&mut server, "Bob").unwrap();
    assert_eq!(bob["metier"], "sans emploi", "{bob}");
    assert_eq!(
        bob["argent"].as_u64().unwrap(),
        u64::from(start_money),
        "{bob}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
