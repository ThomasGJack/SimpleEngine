//! Un jeu solo passé en ligne par `make_online` se joue vraiment : deux joueurs rejoignent le
//! serveur, l'un ramasse un objet du décor solo et les deux voient son point.
#![allow(clippy::unwrap_used)]

use std::net::{SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

use glam::Vec2;
use se_net::{BUTTON_WALK_JUMP, ClientOptions, MoveInput, NetClient, ServerConfig};
use se_starter::{OnlineView, SoloGame, make_online};
use server::{GameServer, ServerSetup};

/// Tableau des joueurs et position des objets nommés `pickup`, reçus par ce client.
fn seen(client: &NetClient, pickup: &str) -> (String, Vec<Vec2>) {
    let mut board = String::new();
    let mut items = Vec::new();
    for (id, e) in client.entities() {
        let name = e.components.get("Name").and_then(|n| n.as_str());
        if name == Some("scores en ligne") {
            board = e.components["UiLabel"]["text"].as_str().unwrap().to_owned();
        } else if name.is_some_and(|n| n.starts_with(pickup))
            && let Some(t) = client.display_transform(*id)
        {
            items.push(t.translation);
        }
    }
    (board, items)
}

/// Crée le modèle `template`, le passe en ligne et y joue jusqu'au premier point.
fn play(template: &str, scene: &str, view: OnlineView, pickup: &str) {
    let tmp = std::env::temp_dir().join(format!("se_solo_{template}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let project = se_starter::create_project("Mon jeu", &tmp, template).unwrap();
    let assets = project.dir.join("assets");
    let read = |path: &str| std::fs::read_to_string(assets.join(path)).unwrap();
    let online = make_online(&SoloGame {
        name: "Mon jeu",
        project_text: &std::fs::read_to_string(&project.file).unwrap(),
        scene_path: scene,
        scene: &serde_json::from_str(&read(scene)).unwrap(),
        hero: None,
        keep_solo: false,
        script: &|name| Some(read(&format!("scripts/{name}"))),
    })
    .unwrap();
    assert_eq!((online.view, online.pickup.as_str()), (view, pickup));
    for (path, text) in &online.files {
        let path = assets.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    let mut config = ServerConfig::load(assets.join(se_starter::ONLINE_SERVER)).unwrap();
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
    let mut last = start;
    let side = view == OnlineView::Side;
    let mut back = false;
    loop {
        std::thread::sleep(Duration::from_millis(5));
        game.poll();
        // Alice va vers l'objet le plus proche, en sautant ; Bob attend.
        let (_, mut items) = seen(&clients[0], pickup);
        let me = clients[0]
            .player()
            .and_then(|id| Some(clients[0].display_transform(id)?.translation));
        let mut input = MoveInput::default();
        if let Some(me) = me {
            items.sort_by(|a, b| a.distance(me).total_cmp(&b.distance(me)));
        }
        // Hors d'atteinte depuis 5 s (juste au-dessus d'elle) : au suivant.
        let turn = start.elapsed().as_secs() as usize / 5;
        if let Some(me) = me
            && let Some(item) = items.get(turn % items.len().max(1))
        {
            let axis = |d: f32| if d.abs() < 0.2 { 0 } else { d.signum() as i8 };
            input = MoveInput::new(axis(item.x - me.x), axis(item.y - me.y));
            // De côté, l'objet est sur une plateforme : sous elle, un saut se cogne. Elle recule
            // et saute avec de l'élan, où qu'elle en soit (l'heure du saut n'y change rien).
            let away = (item.x - me.x).abs();
            let above = item.y - me.y > 1.0;
            back = side && above && (away < 3.0 || back && away < 4.8);
            if back {
                input = MoveInput::new(-axis(item.x - me.x + 0.3), 0);
            }
            let jump = if side {
                !back && away < 4.8
            } else {
                start.elapsed().as_millis() % 1000 < 300
            };
            if jump {
                input = input.with_buttons(BUTTON_WALK_JUMP);
            }
        }
        let now = Instant::now();
        clients[0].update(now - last, input);
        clients[1].update(now - last, MoveInput::default());
        last = now;
        let boards = clients.each_ref().map(|c| seen(c, pickup).0);
        if boards
            .iter()
            .all(|b| b.contains("Alice : 1") && b.contains("Bob : 0"))
        {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(30),
            "aucun point chez les deux joueurs : {boards:?}, Alice en {me:?}, objets {items:?}",
        );
    }
    game.net.shutdown();
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn the_platform_game_is_played_by_two() {
    play(
        "plateforme-2d",
        "scenes/niveau1.sescene",
        OnlineView::Side,
        "piece",
    );
}

#[test]
fn the_3d_game_is_played_by_two() {
    play(
        "collecte-3d",
        "scenes/ile.sescene",
        OnlineView::ThreeD,
        "cristal",
    );
}
