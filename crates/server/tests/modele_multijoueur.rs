//! Validation phase 108 : le modèle « Arène multijoueur », compilé comme le fait le bouton
//! Build, tourne sur le vrai serveur ; deux joueurs se connectent, l'un ramasse une pièce et
//! les deux voient le même tableau des scores.
#![allow(clippy::unwrap_used)]

use std::net::{SocketAddr, UdpSocket};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use glam::Vec2;
use se_net::{ClientOptions, MoveInput, NetClient, ServerConfig};
use se_resources::{ClientResources, ResourceBundle};
use se_script::ScriptHost;
use server::{GameServer, ServerSetup};

fn free_port() -> u16 {
    UdpSocket::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

/// Tableau des scores et position des pièces, tels que ce client les reçoit.
fn seen(client: &NetClient) -> (Option<String>, Vec<Vec2>) {
    let mut board = None;
    let mut coins = Vec::new();
    for (id, entity) in client.entities() {
        if let Some(label) = entity.components.get("UiLabel") {
            board = label["text"].as_str().map(str::to_owned);
        }
        let image = entity.components.get("Sprite").map(|s| &s["image"]);
        if image.is_some_and(|i| i == "images/piece.png")
            && let Some(t) = client.display_transform(*id)
        {
            coins.push(t.translation);
        }
    }
    (board, coins)
}

fn position(client: &NetClient) -> Option<Vec2> {
    Some(client.display_transform(client.player()?)?.translation)
}

#[test]
fn two_players_share_the_arena_score() {
    let tmp = std::env::temp_dir().join(format!("se_modele_arene_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let project = se_starter::create_project("Mon arène", &tmp, "arene-multijoueur").unwrap();
    let assets: PathBuf = project.dir.join("assets");
    let mut config = ServerConfig::load(assets.join("serveur.seserver")).unwrap();
    config.port = free_port();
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

    // Côté client, les règles de l'arène restent sur le serveur : seul le manifeste arrive.
    let mut scripts = ClientResources::new(tmp.join("cache")).unwrap();
    let mut host = ScriptHost::new(
        tmp.join("cache"),
        se_ecs::ComponentRegistry::with_base_components(),
    )
    .unwrap();

    let start = Instant::now();
    let mut last = Instant::now();
    loop {
        std::thread::sleep(Duration::from_millis(5));
        game.poll();
        // Alice marche vers la pièce la plus proche ; Bob ne bouge pas.
        let (_, coins) = seen(&clients[0]);
        let mut input = MoveInput::default();
        if let Some(me) = position(&clients[0])
            && let Some(coin) = coins
                .iter()
                .min_by(|a, b| a.distance(me).total_cmp(&b.distance(me)))
        {
            let axis = |d: f32| if d.abs() < 0.3 { 0 } else { d.signum() as i8 };
            input = MoveInput::new(axis(coin.x - me.x), axis(coin.y - me.y));
        }
        let now = Instant::now();
        clients[0].update(now - last, input);
        clients[1].update(now - last, MoveInput::default());
        last = now;
        for value in clients[0].drain_resources() {
            let bundle: ResourceBundle = serde_json::from_value(value).unwrap();
            scripts.apply(&bundle, &mut host).unwrap();
        }
        let boards = clients.each_ref().map(|c| seen(c).0.unwrap_or_default());
        let scored = |text: &String| {
            text.lines().any(|l| {
                l.strip_prefix("Alice : ")
                    .is_some_and(|n| n.parse::<u32>().is_ok_and(|n| n >= 1))
            }) && text.contains("Bob : ")
        };
        if boards.iter().all(scored) {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(30),
            "aucun point affiché chez les deux joueurs : {boards:?}, Alice en {:?}, pièces {:?}",
            position(&clients[0]),
            seen(&clients[0]).1,
        );
    }
    game.net.shutdown();
    let _ = std::fs::remove_dir_all(&tmp);
}
