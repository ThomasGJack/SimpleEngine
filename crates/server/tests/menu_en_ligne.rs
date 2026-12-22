//! Héberger et rejoindre une partie depuis le menu du jeu, avec le vrai programme `server` ;
//! choix de la voiture et de la couleur, acceptés ou refusés par le serveur.

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use client::net_game::{NetOptions, NetSession};
use client::online_menu::{LocalServer, reach, start_server};
use se_ecs::Model3d;
use se_net::{MoveInput, ServerConfig};
use se_race::RaceGame;
use se_race::state::{Phase, RaceCar};
use se_race::{brief::Brief, project};
use server::GameServer;

/// Jeu de voiture écrit dans un dossier neuf ; rend son dossier et sa configuration.
fn game(name: &str, port: u16) -> (PathBuf, PathBuf) {
    let root = std::env::temp_dir().join(format!("se_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let assets = root.join("assets");
    let brief = Brief::from_text("fais-moi un jeu de course avec 6 voitures sur une île");
    let built = project::build_project(&brief).unwrap();
    for (path, bytes) in built.files.iter().chain(&built.scene.files) {
        let path = assets.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }
    let config = assets.join(project::SERVER_FILE);
    let text: String = std::fs::read_to_string(&config)
        .unwrap()
        .lines()
        .map(|line| match line.split_once('=') {
            Some((key, _)) if key.trim() == "port" => format!("port = {port}\n"),
            Some((key, _)) if key.trim() == "bind" => "bind = \"127.0.0.1\"\n".to_owned(),
            _ => format!("{line}\n"),
        })
        .collect();
    std::fs::write(&config, text).unwrap();
    assert_eq!(ServerConfig::load(&config).unwrap().port, port);
    (root, config)
}

fn free_port() -> u16 {
    let socket = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    socket.local_addr().unwrap().port()
}

fn join(address: &str, root: &Path, name: &str, more: &[&str]) -> NetSession {
    let folder = |kind: &str| root.join(format!("{kind}_{name}")).display().to_string();
    let (assets, cache) = (folder("assets"), folder("cache"));
    let mut args = vec!["--connect", address, "--name", name, "--assets", &assets];
    args.extend(["--resource-cache", &cache]);
    args.extend(more);
    let args = args.into_iter().map(str::to_owned);
    NetSession::new(NetOptions::parse(args).unwrap()).unwrap()
}

fn stops(server: &mut LocalServer) -> bool {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(20) {
        if !server.running() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    false
}

#[test]
fn a_player_hosts_and_the_server_leaves_with_the_game() {
    let program = Path::new(env!("CARGO_BIN_EXE_server"));
    let port = free_port();
    let (root, config) = game("heberge", port);
    let user = root.join("joueur");
    let address = format!("127.0.0.1:{port}");

    let mut server = start_server(program, &config, &user).unwrap();
    assert_eq!(server.port, port);
    reach(&address).unwrap();
    // Un second hôte sur le même port : refus clair, la première partie continue.
    let taken = start_server(program, &config, &user).unwrap_err();
    assert!(
        taken.contains(&port.to_string()) && taken.contains("déjà pris"),
        "{taken}"
    );

    // L'hôte joue : le serveur l'assoit dans une voiture.
    let mut host = join(&address, &root, "Hote", &[]);
    let start = Instant::now();
    while host.race.state().is_none() && start.elapsed() < Duration::from_secs(40) {
        host.frame(Duration::from_millis(16), MoveInput::default());
        std::thread::sleep(Duration::from_millis(16));
    }
    assert!(host.race.state().is_some(), "{}", host.status());

    // La fenêtre de la partie tient la laisse ; elle est tuée net, comme dans un plantage.
    let leash = server.take_leash().unwrap();
    #[cfg(unix)]
    {
        let mut window = std::process::Command::new("sleep")
            .arg("120")
            .stdin(leash)
            .spawn()
            .unwrap();
        std::thread::sleep(Duration::from_millis(400));
        assert!(
            server.running(),
            "le serveur vit tant que la fenêtre est ouverte"
        );
        window.kill().unwrap();
        window.wait().unwrap();
    }
    #[cfg(not(unix))]
    drop(leash);
    assert!(stops(&mut server), "serveur orphelin");
    let log = std::fs::read_to_string(user.join("serveur.log")).unwrap();
    assert!(log.contains("l'hôte a quitté la partie"), "{log}");

    // Le port est rendu ; un jeu abîmé dit pourquoi son serveur s'arrête.
    let text = std::fs::read_to_string(&config).unwrap();
    std::fs::write(&config, text.replace(".sescene", "_absente.sescene")).unwrap();
    let broken = start_server(program, &config, &user).unwrap_err();
    assert!(
        broken.contains("arrêté") && broken.contains("_absente"),
        "{broken}"
    );
    let nobody = reach(&address).unwrap_err();
    assert!(nobody.contains(&address), "{nobody}");
    let _ = std::fs::remove_dir_all(&root);
}

fn model_of(world: &mut bevy_ecs::world::World, slot: u32) -> Option<String> {
    world
        .query::<(&RaceCar, &Model3d)>()
        .iter(world)
        .find(|(car, _)| car.slot == slot)
        .map(|(_, model)| model.model.clone())
}

#[test]
fn each_player_brings_a_car_the_game_offers() {
    let (root, config) = game("garage", free_port());
    let mut config = ServerConfig::load(&config).unwrap();
    config.port = 0;
    let mut server = GameServer::new(&config).unwrap();
    let address = server.net.local_addr().unwrap().to_string();
    let world = &mut server.engine.world;
    let offered = world.query::<&RaceGame>().single(world).unwrap().offered();
    let before: Vec<_> = (0..6).map(|slot| model_of(world, slot).unwrap()).collect();
    let wanted = &offered.last().unwrap().name;

    let mut players = [
        join(
            &address,
            &root,
            "Ana",
            &["--car", wanted, "--color", "vert"],
        ),
        join(&address, &root, "Bob", &["--car", "../../triche"]),
    ];
    let start = Instant::now();
    let mut last = Instant::now();
    let painted = |root: &Path, model: &str| root.join("assets_Bob").join(model).is_file();
    let mut done = false;
    while !done && start.elapsed() < Duration::from_secs(60) {
        server.poll();
        if last.elapsed() >= Duration::from_millis(12) {
            let dt = std::mem::replace(&mut last, Instant::now()).elapsed();
            for player in &mut players {
                player.frame(dt, MoveInput::default());
            }
        }
        // Accepté, visible chez l'autre joueur, et prêt avant le départ.
        let slot = players[0].race.state().map(|s| s.slot);
        done = slot.is_some_and(|slot| {
            let model = model_of(&mut server.engine.world, slot).unwrap();
            model != before[slot as usize] && painted(&root, &model)
        }) && players[1].race.state().is_some();
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(done, "{}", players[0].status());
    let phase = players[0].race.state().unwrap().phase;
    assert!(matches!(phase, Phase::Countdown), "{phase:?}");
    let ana = players[0].race.state().unwrap().slot;
    let world = &mut server.engine.world;
    let style = world
        .query::<(&RaceCar, &se_vehicle::Vehicle)>()
        .iter(world)
        .find(|(car, _)| car.slot == ana)
        .map(|(_, v)| v.type_name.clone());
    assert_eq!(style.as_deref(), Some(offered.last().unwrap().style.name()));
    // Choix refusé : Bob garde la voiture prévue, et sait ce qui existe.
    let bob = players[1].race.state().unwrap().slot;
    assert_eq!(model_of(world, bob).unwrap(), before[bob as usize]);
    let told = &players[1].race.refusal;
    assert!(told.contains(wanted.as_str()), "« {told} »");
    let _ = std::fs::remove_dir_all(&root);
}
