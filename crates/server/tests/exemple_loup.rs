//! Validation phase 109 : l'exemple `loup` se joue à deux sur le vrai serveur. Le rôle passe
//! d'un joueur à l'autre au contact, et celui qui s'échappe marque des points.
#![allow(clippy::unwrap_used)]

use std::net::{SocketAddr, UdpSocket};
use std::path::Path;
use std::time::{Duration, Instant};

use se_net::{ClientOptions, MoveInput, NetClient, ServerConfig};
use server::{GameServer, ServerSetup};

/// Tableau des scores reçu par ce client.
fn board(client: &NetClient) -> String {
    client
        .entities()
        .iter()
        .find_map(|(_, e)| e.components.get("UiLabel")?["text"].as_str())
        .unwrap_or_default()
        .to_owned()
}

fn wolf(board: &str) -> Option<&str> {
    board
        .lines()
        .find(|l| l.ends_with("(loup)"))?
        .split(" : ")
        .next()
}

fn points(board: &str, name: &str) -> u32 {
    board
        .lines()
        .find_map(|l| l.strip_prefix(name)?.strip_prefix(" : "))
        .and_then(|rest| rest.split(' ').next()?.parse().ok())
        .unwrap_or(0)
}

#[test]
fn the_wolf_role_changes_hands_and_the_runner_scores() {
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/loup/assets");
    let mut config = ServerConfig::load(assets.join("serveur.seserver")).unwrap();
    config.port = UdpSocket::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    config.bind = [127, 0, 0, 1].into();
    let addr = SocketAddr::from(([127, 0, 0, 1], config.port));
    let resources = assets.join("resources");
    let mut game = GameServer::with_setup(
        &config,
        ServerSetup {
            resources: Some(&resources),
            ..ServerSetup::default()
        },
    )
    .unwrap();
    let mut clients =
        ["Alice", "Bob"].map(|name| NetClient::connect(ClientOptions::new(addr, name)).unwrap());

    let start = Instant::now();
    let mut last = Instant::now();
    let mut first: Option<String> = None;
    loop {
        std::thread::sleep(Duration::from_millis(5));
        game.poll();
        let text = board(&clients[0]);
        let now_wolf = wolf(&text).map(str::to_owned);
        if first.is_none() {
            first.clone_from(&now_wolf);
        }
        // Les deux joueurs naissent au même endroit : le loup touche l'autre dès qu'il peut.
        // Alice s'enfuit ensuite, et marque des points tant qu'elle n'est plus le loup.
        let changed = first.is_some() && now_wolf.is_some() && first != now_wolf;
        let flee = if changed || clients[0].player().is_none() {
            -1
        } else {
            0
        };
        let now = Instant::now();
        clients[0].update(now - last, MoveInput::new(flee, 0));
        clients[1].update(now - last, MoveInput::default());
        last = now;
        let texts = clients.each_ref().map(board);
        let scored = |t: &String| points(t, "Alice") + points(t, "Bob") >= 2;
        if changed && texts.iter().all(scored) {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(30),
            "loup d'origine {first:?}, tableaux : {texts:?}"
        );
    }
    game.net.shutdown();
}
