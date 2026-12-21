//! Validation de la phase 69 : un jeu de démo **buildé** (`examples/mini-vie`, ressource
//! officielle `mini-vie` embarquée dans le `.sepak` avec son cerveau et les modèles de
//! dialogue) tourne sur le vrai serveur avec 200 mini vies ; la logique tient largement
//! dans une image à 60 i/s sur 2 fils ; puis un cerveau réentraîné est poussé pendant la
//! partie (`restart mini-vie`) sans déconnecter les joueurs ni perdre l'état des PNJ.
//!
//! Release seulement (`cargo test --release -p server --test mini_vie`) : en debug, la
//! mesure de temps n'a pas de sens.

#![allow(clippy::unwrap_used)]

use std::net::{SocketAddr, UdpSocket};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use glam::Vec2;
use se_assets::AssetManifest;
use se_brain::bench::{BENCH_PLACES, mini_vie_spec};
use se_brain::living::{Living, LivingPlace};
use se_brain::routine::{RoutineOptions, train_routine};
use se_brain::talk::ecs::{TalkNpc, talk_ask};
use se_brain::{BrainLibrary, BrainSettings, load_brain, save_brain};
use se_build::{ProjectFile, mount_pak, stage_resources, write_pak};
use se_command::EntityId;
use se_nav::NavAgent;
use se_net::{ClientOptions, ClientState, MoveInput, NetClient, ServerConfig, ServerEvent};
use se_resources::ResourceManager;
use server::{GameServer, ServerSetup};

const CLIENTS: usize = 4;
const BRAIN: &str = "mini-vie/data/villageois.sebrain";

fn free_port() -> u16 {
    UdpSocket::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn workspace() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Build du jeu de démo comme `sebuild` (sans recompiler le runtime) puis montage.
fn build_and_mount(tmp: &Path) -> (PathBuf, PathBuf) {
    let project_path = workspace().join("examples/mini-vie/mini-vie.seproj");
    let project = ProjectFile::load(&project_path).unwrap();
    assert_eq!(project.resources, vec!["mini-vie".to_owned()]);
    let staging = tmp.join("staging");
    let added = stage_resources(
        &project,
        &workspace().join("examples/mini-vie/assets"),
        &workspace().join("assets"),
        &staging,
    )
    .unwrap();
    assert!(
        added.contains(&"resources/mini-vie".to_owned()),
        "{added:?}"
    );
    let pak = tmp.join("data.sepak");
    let report = write_pak(&project, &staging, &pak).unwrap();
    for f in [
        "resources/mini-vie/data/villageois.sebrain",
        "resources/mini-vie/data/villageois.sebrain.bin",
        "talk/micro.setalk.bin",
        "talk/base.setalk.bin",
    ] {
        assert!(report.files.iter().any(|x| x == f), "{f} absent du .sepak");
    }
    let mounted = mount_pak(&pak, &tmp.join("cache")).unwrap();
    (mounted.start_scene(), mounted.assets_dir())
}

fn all_connected(clients: &[NetClient]) -> bool {
    clients.iter().all(|c| {
        c.state() == &ClientState::Connected
            && c.player().and_then(|p| c.display_transform(p)).is_some()
    })
}

/// Serveur et clients en temps réel jusqu'à `done` ; renvoie les déconnexions vues.
fn run_until(
    game: &mut GameServer,
    clients: &mut [NetClient],
    limit: Duration,
    what: &str,
    mut done: impl FnMut(&mut GameServer, &[NetClient]) -> bool,
) -> usize {
    let start = Instant::now();
    let mut last = Instant::now();
    let mut disconnects = 0;
    while !done(game, clients) {
        std::thread::sleep(Duration::from_millis(5));
        for e in game.poll() {
            if matches!(e, ServerEvent::Disconnected { .. }) {
                disconnects += 1;
            }
        }
        let now = Instant::now();
        for c in clients.iter_mut() {
            c.update(now - last, MoveInput::default());
        }
        last = now;
        assert!(start.elapsed() < limit, "{what} : délai dépassé");
    }
    disconnects
}

fn living_count(game: &mut GameServer) -> usize {
    let mut q = game.engine.world.query::<&Living>();
    q.iter(&game.engine.world).count()
}

/// (satisfaction moyenne, arrivées cumulées, positions) des mini vies.
fn village(game: &mut GameServer) -> (f32, u32, Vec<Vec2>) {
    let mut q = game
        .engine
        .world
        .query::<(&Living, &NavAgent, &se_ecs::Transform3d)>();
    let mut sat = 0.0;
    let mut arrivals = 0;
    let mut pos = Vec::new();
    for (l, a, t) in q.iter(&game.engine.world) {
        sat += l.satisfaction();
        arrivals += a.arrivals;
        pos.push(Vec2::new(t.translation.x, t.translation.z));
    }
    (sat / pos.len().max(1) as f32, arrivals, pos)
}

fn vm_hwm_mb() -> Option<u64> {
    let s = std::fs::read_to_string("/proc/self/status").ok()?;
    let l = s.lines().find(|l| l.starts_with("VmHWM:"))?;
    Some(l.split_whitespace().nth(1)?.parse::<u64>().ok()? / 1024)
}

#[test]
#[cfg_attr(debug_assertions, ignore = "mesure de performance : release seulement")]
fn built_mini_vie_runs_200_npcs_and_swaps_brain_live() {
    let tmp = std::env::temp_dir().join(format!("se_p69_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let (scene, assets) = build_and_mount(&tmp);
    let resources = assets.join("resources");

    let config = ServerConfig {
        port: free_port(),
        bind: [127, 0, 0, 1].into(),
        scene: Some(scene),
        ..ServerConfig::default()
    };
    let addr = SocketAddr::from(([127, 0, 0, 1], config.port));
    let mut game = GameServer::with_setup(
        &config,
        ServerSetup {
            resources: Some(&resources),
            ..ServerSetup::default()
        },
    )
    .unwrap();
    // PC visé : 2 cœurs.
    game.engine.world.insert_resource(BrainSettings {
        threads: 2,
        parallel_min: 64,
        ..BrainSettings::default()
    });
    let mut clients: Vec<NetClient> = (0..CLIENTS)
        .map(|i| NetClient::connect(ClientOptions::new(addr, format!("Joueur{i}"))).unwrap())
        .collect();
    let lost = run_until(
        &mut game,
        &mut clients,
        Duration::from_secs(20),
        "connexion",
        |_, c| all_connected(c),
    );
    assert_eq!(lost, 0);
    assert_eq!(
        living_count(&mut game),
        200,
        "200 mini vies créées par la ressource"
    );

    // 30 s de jeu (600 ticks) au pas fixe, mesurées.
    let (sat0, _, pos0) = village(&mut game);
    let mut worst = 0.0f64;
    let begin = Instant::now();
    for _ in 0..600 {
        let t = Instant::now();
        game.tick();
        worst = worst.max(t.elapsed().as_secs_f64() * 1000.0);
    }
    let tick_ms = begin.elapsed().as_secs_f64() * 1000.0 / 600.0;
    let (sat1, arrivals, pos1) = village(&mut game);
    let moved = pos0
        .iter()
        .zip(&pos1)
        .filter(|(a, b)| a.distance(**b) > 2.0)
        .count();
    println!(
        "200 mini vies : tick moyen {tick_ms:.2} ms (pire {worst:.2} ms), {moved} PNJ ont bougé, \
         {arrivals} arrivées, satisfaction {sat0:.2} → {sat1:.2}, mémoire max {:?} Mo",
        vm_hwm_mb()
    );
    // Logique à 20 Hz : un tick toutes les 3 images à 60 i/s. On exige qu'un tick complet
    // (cerveaux, navigation, besoins, réseau) tienne dans un tiers d'image (5,5 ms).
    assert!(tick_ms < 5.5, "tick moyen {tick_ms:.2} ms");
    assert!(moved >= 150, "seulement {moved} PNJ ont bougé");
    assert!(arrivals >= 100, "seulement {arrivals} arrivées à un lieu");
    if let Some(mb) = vm_hwm_mb() {
        assert!(mb < 1024, "mémoire max {mb} Mo");
    }

    // Les mini vies parlent : modèle (micro ou petit selon la machine) ou réplique écrite.
    let npc = {
        let mut q = game.engine.world.query::<(&EntityId, &TalkNpc)>();
        q.iter(&game.engine.world).map(|(id, _)| *id).min().unwrap()
    };
    let player = EntityId(1);
    let a = talk_ask(
        &mut game.engine.world,
        npc,
        player,
        "Bonjour, tu fais quoi ici ?",
    )
    .unwrap();
    println!("dialogue ({} / {}) : {}", a.tier, a.model, a.text);
    assert!(!a.text.trim().is_empty());

    // Cerveau réentraîné (autre graine), arrivé par le manifeste des assets (niveau 2).
    let before = AssetManifest::scan(&assets).unwrap();
    let old = load_brain(&resources, BRAIN).unwrap();
    let names: Vec<&str> = BENCH_PLACES.iter().map(|p| p.0).collect();
    let places: Vec<(String, Vec2, LivingPlace)> = BENCH_PLACES
        .iter()
        .map(|(n, p, need)| {
            (
                (*n).to_owned(),
                Vec2::from(*p),
                LivingPlace {
                    satisfies: vec![(*need).to_owned()],
                    ..LivingPlace::default()
                },
            )
        })
        .collect();
    let mut spec = mini_vie_spec(&names);
    spec.name = "villageois".into();
    let opts = RoutineOptions {
        generations: 6,
        seed: 2026,
        ..RoutineOptions::default()
    };
    let retrained = train_routine(&spec, &old.net, &places, &opts, |_| {}).unwrap();
    save_brain(&resources, BRAIN, &mut spec, &retrained.net).unwrap();
    let after = AssetManifest::scan(&assets).unwrap();
    let changes = se_assets::diff(&before, &after, &se_assets::ZoneSet::All);
    assert!(
        changes
            .download
            .iter()
            .any(|f| f == "resources/mini-vie/data/villageois.sebrain.bin"),
        "le manifeste doit signaler le nouveau cerveau : {changes:?}"
    );
    assert_ne!(spec.weights_sha256, old.spec.weights_sha256);

    // `restart mini-vie` (console du serveur), joueurs connectés.
    let (_, _, pos_before) = village(&mut game);
    let mut manager = game
        .engine
        .world
        .remove_non_send::<ResourceManager>()
        .unwrap();
    let out = server::resources::console_line(&mut game.engine, &mut manager, "restart mini-vie");
    game.engine.world.insert_non_send(manager);
    println!("console : {out}");
    let mut ticks = 0;
    let lost = run_until(
        &mut game,
        &mut clients,
        Duration::from_secs(10),
        "après le restart",
        |g, c| {
            ticks += 1;
            ticks > 100 && all_connected(c) && g.engine.tick_count() > 0
        },
    );
    assert_eq!(
        lost, 0,
        "aucune déconnexion pendant le remplacement du cerveau"
    );
    assert!(all_connected(&clients));
    let lib = game.engine.world.resource::<BrainLibrary>();
    let live = lib.get(BRAIN).unwrap();
    assert_eq!(
        live.spec.weights_sha256, spec.weights_sha256,
        "le serveur utilise le cerveau réentraîné"
    );
    assert_eq!(living_count(&mut game), 200, "aucun PNJ recréé ni perdu");
    let (_, _, pos_after) = village(&mut game);
    let jumped = pos_before
        .iter()
        .zip(&pos_after)
        .filter(|(a, b)| a.distance(**b) > 15.0)
        .count();
    assert_eq!(jumped, 0, "les PNJ gardent leur position (état dans l'ECS)");
    let _ = std::fs::remove_dir_all(&tmp);
}
