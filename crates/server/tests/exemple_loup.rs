//! Validation phase 109 : l'exemple `loup` se joue à deux sur le vrai serveur. Le rôle passe
//! d'un joueur à l'autre au contact, et celui qui s'échappe marque des points.
#![allow(clippy::unwrap_used)]

use std::net::{SocketAddr, UdpSocket};
use std::path::Path;
use std::time::{Duration, Instant};

use se_net::{ClientOptions, MoveInput, NetClient, ServerConfig};
use server::{GameServer, ServerSetup};

const NAMES: [&str; 2] = ["Alice", "Bob"];

/// Tableau des scores reçu par ce client.
fn board(client: &NetClient) -> String {
    client
        .entities()
        .iter()
        .find_map(|(_, e)| e.components.get("UiLabel")?["text"].as_str())
        .unwrap_or_default()
        .to_owned()
}

/// Déplacement vers l'autre joueur, d'après ce que ce client affiche.
fn chase(client: &NetClient) -> MoveInput {
    let place = |id: &u32| Some(client.display_transform(*id)?.translation);
    let mine = client.player();
    let other = client.entities().iter().find_map(|(id, e)| {
        let image = e.components.get("Sprite")?["image"].as_str()?;
        (Some(*id) != mine && image == "images/joueur.png").then_some(id)
    });
    let (Some(from), Some(to)) = (mine.as_ref().and_then(place), other.and_then(place)) else {
        return MoveInput::default();
    };
    let axis = |i: usize| match to[i] - from[i] {
        d if d > 0.3 => 1,
        d if d < -0.3 => -1,
        _ => 0,
    };
    MoveInput::new(axis(0), axis(1))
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
    let mut clients = NAMES.map(|name| NetClient::connect(ClientOptions::new(addr, name)).unwrap());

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
        // Le premier loup court vers l'autre joueur, qui l'attend.
        let changed = first.is_some() && now_wolf.is_some() && first != now_wolf;
        let now = Instant::now();
        for (client, name) in clients.iter_mut().zip(NAMES) {
            let hunts = !changed && now_wolf.as_deref() == Some(name);
            let input = if hunts {
                chase(client)
            } else {
                MoveInput::default()
            };
            client.update(now - last, input);
        }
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
