//! Validation phase 90 (partie serveur) : **un serveur avec anti-triche refuse un client
//! qui annonce un mod natif**, avec un message qui le nomme ; sans anti-triche, il entre.

#![allow(clippy::unwrap_used)]

use std::time::{Duration, Instant};

use se_net::{ClientOptions, ClientState, HelloMod, MoveInput, NetClient, ServerConfig};
use server::GameServer;
use server::mods::install_server_mods;

fn join(anticheat: bool) -> ClientState {
    let root = std::env::temp_dir().join(format!(
        "se_native_refused_{anticheat}_{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("mods")).unwrap();
    let config = ServerConfig {
        bind: [127, 0, 0, 1].into(),
        port: 0,
        ..ServerConfig::default()
    };
    let mut game = GameServer::new(&config).unwrap();
    game.admin.config.anticheat.enabled = anticheat;
    install_server_mods(
        &mut game,
        &root.join("mods"),
        &root.join("travail"),
        "127.0.0.1:0".parse().unwrap(),
        Vec::new(),
        Vec::new(),
    )
    .unwrap();
    // Le mod natif est optionnel côté client : liste blanche pour qu'il ne soit refusé
    // que pour son code natif.
    game.mods
        .as_ref()
        .unwrap()
        .policy
        .lock()
        .unwrap()
        .client_whitelist
        .insert("thomas.natif".to_owned(), "sha256:ab".to_owned());
    let mut options = ClientOptions::new(game.net.local_addr().unwrap(), "joueur");
    options.reconnect_for = Duration::ZERO;
    options.mods = vec![HelloMod {
        id: "thomas.natif".into(),
        version: "0.1.0".into(),
        hash: "sha256:ab".into(),
        native: true,
    }];
    let mut client = NetClient::connect(options).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    let dt = Duration::from_millis(5);
    loop {
        game.poll();
        client.update(dt, MoveInput::default());
        std::thread::sleep(dt);
        match client.state() {
            ClientState::Connecting => {}
            other => {
                let _ = std::fs::remove_dir_all(&root);
                return other.clone();
            }
        }
        assert!(Instant::now() < deadline, "pas de réponse du serveur");
    }
}

#[test]
fn anticheat_server_refuses_a_native_mod() {
    match join(true) {
        ClientState::Rejected(message) => {
            println!("refusé : {message}");
            assert!(message.contains("thomas.natif"), "{message}");
            assert!(message.contains("anti-triche"), "{message}");
        }
        other => panic!("attendu un refus, reçu {other:?}"),
    }
    assert_eq!(join(false), ClientState::Connected);
}
