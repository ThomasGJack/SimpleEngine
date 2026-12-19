//! Validation phase 62 (communauté) : un bannissement écrit dans `moderation.json` expulse
//! le joueur connecté et refuse ses reconnexions ; le serveur s'annonce à l'annuaire.

#![allow(clippy::unwrap_used)]

use std::net::{SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

use se_community::{
    Ban, DirectoryClient, DirectoryOptions, DirectoryServer, ModerationList, unix_now,
};
use se_net::{ClientOptions, ClientState, MoveInput, NetClient, ServerConfig};
use server::GameServer;

fn free_port() -> u16 {
    UdpSocket::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn pump(
    game: &mut GameServer,
    clients: &mut [NetClient],
    limit: Duration,
    what: &str,
    mut done: impl FnMut(&GameServer, &[NetClient]) -> bool,
) {
    let start = Instant::now();
    let mut last = Instant::now();
    while !done(game, clients) {
        std::thread::sleep(Duration::from_millis(5));
        game.poll();
        let now = Instant::now();
        for c in clients.iter_mut() {
            c.update(now - last, MoveInput::default());
        }
        last = now;
        assert!(
            start.elapsed() < limit,
            "{what} : délai dépassé ; états {:?}",
            clients.iter().map(NetClient::state).collect::<Vec<_>>()
        );
    }
}

#[test]
fn ban_kicks_and_refuses_then_directory_lists_server() {
    let dir = std::env::temp_dir().join(format!("se_moderation_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("moderation.json");
    let mut config = ServerConfig {
        port: free_port(),
        bind: [127, 0, 0, 1].into(),
        name: "Serveur de test".into(),
        ..ServerConfig::default()
    };
    config.scene = None;
    let addr = SocketAddr::from(([127, 0, 0, 1], config.port));
    let mut game = GameServer::new(&config).unwrap();
    game.enable_moderation(&file).unwrap();

    let directory =
        DirectoryServer::start("127.0.0.1:0".parse().unwrap(), DirectoryOptions::default())
            .unwrap();
    game.announce_to_directory(&directory.url(), None).unwrap();

    let mut clients = vec![
        NetClient::connect(ClientOptions::new(addr, "Troll")).unwrap(),
        NetClient::connect(ClientOptions::new(addr, "Alice")).unwrap(),
    ];
    pump(
        &mut game,
        &mut clients,
        Duration::from_secs(10),
        "connexion",
        |_, c| c.iter().all(|c| *c.state() == ClientState::Connected),
    );
    assert_eq!(game.net.player_count(), 2);

    // L'annuaire voit le serveur et ses joueurs (battement suivant ≤ 10 s : on attend le
    // premier, envoyé au démarrage, puis on vérifie seulement l'entrée).
    let browser = DirectoryClient::new(&directory.url());
    let deadline = Instant::now() + Duration::from_secs(5);
    let listing = loop {
        let l = browser.servers().unwrap();
        if !l.servers.is_empty() {
            break l;
        }
        assert!(Instant::now() < deadline, "serveur absent de l'annuaire");
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(listing.servers[0].name, "Serveur de test");
    assert_eq!(listing.servers[0].address, addr.to_string());

    // Bannissement écrit par un modérateur (ou l'outil MCP ban_player).
    let mut list = ModerationList::default();
    list.ban(Ban {
        player: "troll".into(),
        reason: "insultes répétées".into(),
        by: "ia:test".into(),
        at: unix_now(),
        until: None,
    });
    list.save(&file).unwrap();
    pump(
        &mut game,
        &mut clients,
        Duration::from_secs(10),
        "expulsion",
        |g, _| g.net.player_count() == 1,
    );
    assert_eq!(*clients[1].state(), ClientState::Connected, "Alice reste");

    // Reconnexion (automatique ou nouvelle) refusée avec la raison.
    let mut again = vec![NetClient::connect(ClientOptions::new(addr, "TROLL")).unwrap()];
    pump(
        &mut game,
        &mut again,
        Duration::from_secs(10),
        "refus",
        |_, c| matches!(c[0].state(), ClientState::Rejected(_)),
    );
    let ClientState::Rejected(message) = again[0].state() else {
        unreachable!()
    };
    assert!(
        message.contains("banni") && message.contains("insultes"),
        "{message}"
    );
    assert_eq!(game.net.player_count(), 1);
    std::fs::remove_dir_all(&dir).ok();
}
