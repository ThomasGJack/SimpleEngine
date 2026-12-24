//! Phase 171 : le jeu « 8 voitures sur une île » joué à quatre sur le vrai serveur. Les
//! joueurs prennent les quatre premières voitures, l'IA garde les autres ; chacun construit
//! la même route chez lui, voit son compteur et prédit sa voiture ; un départ rend la voiture
//! à l'IA.

#![allow(clippy::unwrap_used)]

use std::path::Path;
use std::time::{Duration, Instant};

use client::net_game::{BotPattern, NetOptions, NetSession};
use se_net::{MoveInput, ServerConfig};
use se_race::state::{Phase, RaceCar, RaceProgress};
use se_race::{brief::Brief, project};
use server::GameServer;

/// Fait tourner le serveur et les clients jusqu'à `done` (vrai) ou `limit`. `longest` retient le
/// plus long arrêt entre deux tours.
fn run(
    server: &mut GameServer,
    clients: &mut [NetSession],
    limit: f32,
    longest: &mut Duration,
    mut done: impl FnMut(&mut GameServer, &mut [NetSession]) -> bool,
) -> bool {
    let start = Instant::now();
    let mut last = Instant::now();
    while start.elapsed().as_secs_f32() < limit {
        server.poll();
        if last.elapsed() >= Duration::from_millis(12) {
            let dt = last.elapsed();
            *longest = dt.max(*longest);
            last = Instant::now();
            for client in clients.iter_mut() {
                client.frame(dt, MoveInput::default());
            }
        }
        if done(server, clients) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    false
}

fn write(root: &Path, files: &[(String, Vec<u8>)]) {
    for (path, bytes) in files {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }
}

fn cars(server: &mut GameServer) -> Vec<(RaceCar, RaceProgress)> {
    let world = &mut server.engine.world;
    let mut list: Vec<_> = world
        .query::<(&RaceCar, &RaceProgress)>()
        .iter(world)
        .map(|(c, p)| (c.clone(), p.clone()))
        .collect();
    list.sort_by_key(|c| c.0.slot);
    list
}

#[test]
fn four_players_race_against_four_ai() {
    play("fais-moi un jeu de course avec 8 voitures sur une île", 8);
}

#[test]
fn four_players_race_on_motorbikes() {
    play("une course de 6 motos en montagne", 6);
}

#[test]
fn four_players_race_on_boats() {
    play("une course de 6 bateaux autour d'une île", 6);
}

/// Une machine qui se fige prive le serveur des commandes des joueurs : l'écart est alors normal.
/// La partie est rejouée, et la dernière fois rien n'est excusé.
fn play(sentence: &str, count: usize) {
    for _ in 0..2 {
        match race(sentence, count, Duration::from_millis(100)) {
            None => return,
            Some(gap) => eprintln!("machine figée {gap:?} pendant la course : on recommence"),
        }
    }
    assert_eq!(race(sentence, count, Duration::MAX), None);
}

/// Quatre joueurs et l'IA, `count` véhicules en tout. Renvoie l'arrêt, sans juger la route, si la
/// machine s'est figée plus de `frozen` depuis le compte à rebours.
fn race(sentence: &str, count: usize, frozen: Duration) -> Option<Duration> {
    let root = std::env::temp_dir().join(format!(
        "se_course_{count}_{:?}_{}",
        std::thread::current().id(),
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    let assets = root.join("assets");
    let brief = Brief::from_text(sentence);
    let built = project::build_project(&brief).unwrap();
    write(&assets, &built.files);
    write(&assets, &built.scene.files);

    // Le `.seserver` livré avec le jeu, sur un port libre.
    let mut config = ServerConfig::load(assets.join(project::SERVER_FILE)).unwrap();
    config.bind = [127, 0, 0, 1].into();
    config.port = 0;
    let mut server = GameServer::new(&config).unwrap();
    let address = server.net.local_addr().unwrap();

    let mut clients: Vec<NetSession> = ["Ana", "Bob", "Chloé", "Dan"]
        .iter()
        .enumerate()
        .map(|(i, name)| {
            // Le premier a les fichiers du jeu, les autres n'ont rien : tout est reconstruit.
            let dir = if i == 0 {
                assets.clone()
            } else {
                root.join(format!("joueur{i}"))
            };
            let mut options = NetOptions::parse(
                [
                    "--connect",
                    &address.to_string(),
                    "--name",
                    name,
                    "--assets",
                    &dir.to_string_lossy(),
                    "--resource-cache",
                    &root.join(format!("cache{i}")).to_string_lossy(),
                ]
                .map(str::to_owned),
            )
            .unwrap();
            options.bot = BotPattern::Pilot;
            NetSession::new(options).unwrap()
        })
        .collect();

    // Tout le monde est assis et voit le compte à rebours, sans bouger.
    let mut longest = Duration::ZERO;
    let seated = run(
        &mut server,
        &mut clients,
        20.0,
        &mut longest,
        |_, clients| {
            clients
                .iter()
                .all(|c| c.race.state().is_some_and(|s| s.phase == Phase::Countdown))
        },
    );
    let states: Vec<_> = clients.iter().map(|c| c.race.state().cloned()).collect();
    assert!(seated, "{states:?}");
    let mut slots: Vec<u32> = states.iter().flatten().map(|s| s.slot).collect();
    slots.sort_unstable();
    assert_eq!(slots, [0, 1, 2, 3]);

    // Départ : les quatre joueurs et les quatre IA avancent. La connexion a pu prendre son temps.
    longest = Duration::ZERO;
    let moving = run(
        &mut server,
        &mut clients,
        30.0,
        &mut longest,
        |server, _| cars(server).iter().all(|(_, p)| p.travelled > 60.0),
    );
    if longest > frozen {
        let _ = std::fs::remove_dir_all(root);
        return Some(longest);
    }
    let list = cars(&mut server);
    assert!(moving, "{list:?}");
    assert_eq!(list.len(), count);
    let mut names: Vec<&str> = list[..4].iter().map(|c| c.0.name.as_str()).collect();
    names.sort_unstable();
    assert_eq!(names, ["Ana", "Bob", "Chloé", "Dan"]);

    for client in &mut clients {
        let state = client.race.state().unwrap().clone();
        assert!(state.hud.speed > 20, "{:?}", state.hud);
        assert_eq!(state.hud.of, format!("/ {count}"));
        // L'écran du jeu montre ce compteur, et ne l'efface pas.
        let errors = client::race_view::headless_ui(
            &mut client.engine.world,
            &client.engine.registry,
            &assets,
            glam::Vec2::new(1280.0, 720.0),
        );
        assert!(errors.is_empty(), "{errors:?}");
        let world = &mut client.engine.world;
        let shown = world.query::<&se_race::RaceHud>().iter(world).next();
        assert_eq!(shown, Some(&state.hud));
        // La ligne marquée du classement est la sienne.
        let mine = state.hud.standings.iter().find(|l| l.starts_with('›'));
        let name = &list[state.slot as usize].0.name;
        assert!(mine.is_some_and(|l| l.contains(name)), "{:?}", state.hud);
        // La route du joueur est celle du serveur : la prédiction ne dérape pas.
        let stats = client.vehicles.stats();
        assert!(stats.reconciliations > 50, "{stats:?}");
        // Seul un replacement par le serveur déplace le véhicule d'un coup.
        let slot = state.slot as usize;
        let put = cars(&mut server)[slot].1.respawns > 0;
        assert!(
            put || stats.max_correction < 0.8,
            "{sentence} {slot} {stats:?}"
        );
        // Chaque voiture affichée a son moteur, qui suit sa vitesse.
        let mut audio = None;
        for _ in 0..30 {
            client.play_audio(&mut audio, Duration::from_millis(50));
        }
        let world = &mut client.engine.world;
        let engines: Vec<_> = world
            .query::<&se_audio::EngineDrive>()
            .iter(world)
            .map(|d| (d.running, d.rpm / d.design.idle_rpm))
            .collect();
        assert_eq!(engines.len(), count, "{engines:?}");
        assert!(engines.iter().all(|e| e.0), "{engines:?}");
        let mut cars = client.engine.world.query::<&se_vehicle::Vehicle>();
        assert_eq!(cars.iter(&client.engine.world).count(), count);
        // Chacun voit les feux de toutes les voitures conduites ; un bateau n'en a pas.
        let mut lights = client.engine.world.query::<&se_vehicle::VehicleLights>();
        let lit = lights.iter(&client.engine.world).filter(|l| l.running);
        let on_road = !sentence.contains("bateaux");
        assert_eq!(lit.count(), if on_road { count } else { 0 }, "{sentence}");
    }

    // Le compteur et la liste des joueurs se lisent par `bind`, sans toucher à la scène.
    for client in &mut clients {
        let engine = &mut client.engine;
        let mut read = |field: &str| {
            let path = format!("Joueur local.PlayerHud.{field}");
            client::game_ui::resolve_path(&mut engine.world, &engine.registry, &path).unwrap()
        };
        assert_eq!(read("player_count"), 4);
        assert_eq!(
            (read("driving"), read("in_vehicle")),
            (true.into(), true.into())
        );
        let (rpm, red, max) = (read("rpm"), read("rpm_red"), read("rpm_max"));
        let gear = read("gear").as_str().unwrap().to_owned();
        if sentence.contains("bateaux") {
            // Un bateau n'a ni compte-tours ni boîte de vitesses.
            assert_eq!((&rpm, &max, gear.as_str()), (&0.into(), &0.into(), ""));
        } else {
            assert!(
                rpm.as_u64() >= Some(700) && red.as_u64() < max.as_u64(),
                "{rpm} {red} {max}"
            );
            assert!(!gear.is_empty());
        }
        assert!(read("speed").as_u64() > Some(20));
    }
    if let Ok(dir) = std::env::var("SE_INTERFACE_PNG") {
        std::fs::create_dir_all(&dir).unwrap();
        clients[1]
            .screenshot(&Path::new(&dir).join("course_en_ligne.png"))
            .unwrap();
    }

    // Un joueur part : l'IA reprend sa voiture et son nom.
    let first = |c: &NetSession| c.race.state().unwrap().slot == 0;
    let index = clients.iter().position(first).unwrap();
    let gone = clients.remove(index);
    let slot = 0u32;
    drop(gone);
    let taken = run(
        &mut server,
        &mut clients,
        25.0,
        &mut longest,
        |server, _| cars(server)[slot as usize].0.name == "Ordinateur",
    );
    assert!(taken);
    let before = cars(&mut server)[slot as usize].1.travelled;
    assert!(run(
        &mut server,
        &mut clients,
        8.0,
        &mut longest,
        |server, _| { cars(server)[slot as usize].1.travelled > before + 40.0 }
    ));
    std::fs::remove_dir_all(root).unwrap();
    None
}
