//! Validation de la phase 29 : « 200 bots construisent en même temps et tout revient après
//! un redémarrage ».
//!
//! Un vrai [`GameServer`] reçoit 200 bots bâtisseurs ; chacun construit sa maison action
//! par action (validée par le serveur, appliquée par `Command`) pendant que le monde est
//! sauvegardé par lots. On mesure le tick moyen / max, on arrête le serveur (écriture à
//! l'arrêt), on en démarre un nouveau sur le même stockage et on compare la photographie
//! complète du monde modifiable : elle doit être identique.
//!
//! - `memory_store_restart` : stockage en mémoire, toujours exécuté. Produit aussi une
//!   capture d'écran faite par l'outil MCP `screenshot` (dossier `SE_CAPTURE_DIR`, sinon
//!   le dossier temporaire).
//! - `postgres_restart` : PostgreSQL réel. Ignoré sans `SE_TEST_DATABASE_URL`
//!   (obligatoire avec `SE_REQUIRE_DB=1`) :
//!
//!   ```text
//!   ./scripts/dev-postgres.sh start
//!   SE_TEST_DATABASE_URL=$(./scripts/dev-postgres.sh url) cargo test --release -p server --test building_restart -- --nocapture
//!   ```

#![allow(clippy::unwrap_used)]

use std::net::UdpSocket;
use std::time::{Duration, Instant};

use se_building::{ObjectData, ObjectKind};
use se_net::ServerConfig;
use se_persist::{MemoryWorldStore, PostgresWorldStore, WorldSaver};
use server::{GameServer, ServerSetup, WorldPersistence};

const BOTS: usize = 200;

fn free_port() -> u16 {
    UdpSocket::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn config() -> ServerConfig {
    let mut config = ServerConfig {
        port: free_port(),
        bind: [127, 0, 0, 1].into(),
        ..ServerConfig::default()
    };
    config.scene = None;
    config
}

fn start(make: &dyn Fn() -> WorldPersistence) -> GameServer {
    GameServer::with_setup(
        &config(),
        ServerSetup {
            world_persistence: Some(make()),
            ..ServerSetup::default()
        },
    )
    .unwrap()
}

fn count(objects: &[ObjectData], kind: ObjectKind) -> usize {
    objects.iter().filter(|o| o.kind == kind.id()).count()
}

/// Construit, arrête, redémarre ; renvoie le serveur redémarré.
fn build_and_restart(
    label: &str,
    make: &dyn Fn() -> WorldPersistence,
    mut during: Option<&mut dyn FnMut(&mut GameServer)>,
) -> GameServer {
    let mut a = start(make);
    a.building.spawn_builders(&mut a.engine, BOTS).unwrap();
    let plan: usize = a.building.builders.iter().map(|b| b.plan_len()).sum();
    let begin = Instant::now();
    let mut ticks = 0u64;
    while !a.building.builders_done() {
        a.tick();
        a.building.queue_due(&mut a.engine);
        ticks += 1;
        if ticks == 72
            && let Some(f) = during.as_mut()
        {
            f(&mut a);
        }
        assert!(ticks < 10_000, "les bots n'ont pas fini en 10 000 ticks");
    }
    // Quelques secondes de jeu en plus : les plantes poussent, l'horloge avance.
    for _ in 0..100 {
        a.tick();
        a.building.queue_due(&mut a.engine);
    }
    let elapsed = begin.elapsed();
    let metrics = a.metrics();
    let b = &metrics.building;
    println!(
        "[{label}] {BOTS} bots, {plan} actions prévues : {} acceptées, {} refusées en {ticks} ticks ({:.1} s réelles)",
        b.accepted,
        b.refused,
        elapsed.as_secs_f64()
    );
    println!(
        "[{label}] tick moyen {:.2} ms, max {:.2} ms ; {} objets ; {} écrits en base en cours de partie",
        metrics.tick_ms_avg, metrics.tick_ms_max, b.objects, b.records_written
    );
    assert_eq!(
        b.refused,
        0,
        "refus inattendu : {}",
        b.last_refusal.clone().unwrap_or_default()
    );
    assert_eq!(b.accepted as usize, plan);
    assert_eq!(b.builders_done, BOTS);
    assert!(b.records_written > 0, "aucun lot écrit pendant la partie");
    if !cfg!(debug_assertions) {
        assert!(
            metrics.tick_ms_avg < 25.0,
            "tick moyen {:.2} ms ≥ 25 ms",
            metrics.tick_ms_avg
        );
    }

    let before = se_building::snapshot(&mut a.engine.world, &a.engine.registry);
    let pieces = count(&before, ObjectKind::Piece);
    println!(
        "[{label}] avant arrêt : {} pièces, {} meubles, {} plantes, {} arbres, {} trous, {} propriétés, {} clés",
        pieces,
        count(&before, ObjectKind::Furniture),
        count(&before, ObjectKind::Plant),
        count(&before, ObjectKind::Tree),
        count(&before, ObjectKind::GroundEdit),
        count(&before, ObjectKind::Property),
        count(&before, ObjectKind::Key)
    );
    assert_eq!(pieces, BOTS * 29);
    assert_eq!(count(&before, ObjectKind::Furniture), BOTS * 4);
    assert_eq!(count(&before, ObjectKind::Key), BOTS);
    let stopping = Instant::now();
    let last = a.save_world().unwrap();
    a.net.shutdown();
    drop(a);
    println!(
        "[{label}] arrêt : {last} objet(s) au dernier lot, écrit en {:.0} ms",
        stopping.elapsed().as_secs_f64() * 1000.0
    );

    let restarting = Instant::now();
    let mut b = start(make);
    let after = se_building::snapshot(&mut b.engine.world, &b.engine.registry);
    println!(
        "[{label}] redémarrage : {} objets rechargés en {:.0} ms",
        b.building.loaded,
        restarting.elapsed().as_secs_f64() * 1000.0
    );
    assert_eq!(b.building.loaded, before.len() - 1);
    assert_eq!(before.len(), after.len());
    for (x, y) in before.iter().zip(&after) {
        assert_eq!(x, y, "objet {} différent après redémarrage", x.uid);
    }
    // Le monde rechargé reste jouable : les règles s'appliquent aux objets rechargés.
    let door = after
        .iter()
        .find(|o| o.data.get("Door").is_some())
        .map(|o| o.uid)
        .unwrap();
    let err = se_building::apply(
        &mut b.engine.world,
        &b.engine.registry,
        &se_building::Actor::Player("intrus".into()),
        &se_building::BuildRequest::ToggleDoor { uid: door },
    )
    .unwrap_err();
    assert!(err.to_string().contains("verrouillée"), "{err}");
    b.tick();
    b
}

#[test]
fn memory_store_restart() {
    let store = MemoryWorldStore::new();
    let make = || {
        WorldPersistence::new(
            WorldSaver::new(store.clone(), Duration::from_millis(100)).unwrap(),
            "memory",
        )
        .with_interval(Duration::from_millis(200))
    };
    let mut during = |game: &mut GameServer| {
        capture(
            game,
            "phase29_chantier_en_cours.png",
            [-6.0, 16.0, -8.0],
            [10.0, 2.0, 10.0],
        );
    };
    let mut game = build_and_restart("mémoire", &make, Some(&mut during));
    println!(
        "[mémoire] {} lots écrits, {} objets stockés",
        store.batches_written(),
        store.snapshot().len()
    );
    capture(
        &mut game,
        "phase29_200_maisons_apres_redemarrage.png",
        [-14.0, 34.0, -16.0],
        [22.0, 0.0, 20.0],
    );
    capture(
        &mut game,
        "phase29_maison_detail.png",
        [-5.0, 9.0, -7.0],
        [5.0, 2.5, 5.0],
    );
}

#[test]
fn postgres_restart() {
    let url = match std::env::var("SE_TEST_DATABASE_URL") {
        Ok(url) if !url.is_empty() => url,
        _ => {
            assert!(
                std::env::var("SE_REQUIRE_DB").as_deref() != Ok("1"),
                "SE_REQUIRE_DB=1 mais SE_TEST_DATABASE_URL est absente"
            );
            eprintln!("SE_TEST_DATABASE_URL absente : variante PostgreSQL ignorée");
            return;
        }
    };
    let world = format!("test_building_{}", std::process::id());
    let cleared = PostgresWorldStore::connect(&url, &world)
        .unwrap()
        .clear()
        .unwrap();
    assert_eq!(cleared, 0);
    let make = || {
        WorldPersistence::new(
            WorldSaver::connect_postgres(&url, &world, Duration::from_millis(100)).unwrap(),
            "postgres",
        )
        .with_interval(Duration::from_millis(200))
    };
    let game = build_and_restart("postgres", &make, None);
    drop(game);
    let mut store = PostgresWorldStore::connect(&url, &world).unwrap();
    let removed = store.clear().unwrap();
    println!("[postgres] {removed} lignes nettoyées après le test");
}

/// L'IA regarde les constructions des bots par l'outil MCP `screenshot`.
fn capture(game: &mut GameServer, name: &str, eye: [f32; 3], look_at: [f32; 3]) {
    use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
    let assets = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let mut capturer = client::capture::Capturer::new(&assets, se_render::TextureFilter::Linear);
    let mut shot = |engine: &mut se_core::Engine, request: &se_mcp::ScreenshotRequest| {
        capturer.capture(engine, request)
    };
    let mut history = se_command::CommandHistory::default();
    let mut run = RunState::default();
    let mut log = McpLog::default();
    let mut call = |game: &mut GameServer, tool: &str, args: serde_json::Value| {
        let (request, mut rx) = McpRequest::new("claude-code", tool, args);
        let mut ctx = ToolContext {
            engine: &mut game.engine,
            history: &mut history,
            run: &mut run,
            log: &mut log,
            assets_root: &assets,
            screenshot: Some(&mut shot),
            asset_server: None,
        };
        handle_request(&mut ctx, request);
        rx.try_recv().unwrap()
    };
    // Sol et soleil pour la vue (hors monde modifiable, non persistés), une seule fois.
    let decorated = game
        .engine
        .world
        .query::<&se_ecs::DirectionalLight>()
        .iter(&game.engine.world)
        .next()
        .is_some();
    if !decorated {
        decorate(game, &mut call);
    }
    let out = call(
        game,
        "screenshot",
        serde_json::json!({ "width": 1280, "height": 720, "eye": eye, "look_at": look_at }),
    );
    let png = match out {
        Ok(content) => content.into_iter().find_map(|c| match c {
            ToolContent::Png(p) => Some(p),
            _ => None,
        }),
        Err(e) => {
            eprintln!("capture impossible (pas de GPU ?) : {e}");
            None
        }
    };
    let Some(png) = png else {
        return;
    };
    let dir = std::env::var("SE_CAPTURE_DIR")
        .map_or_else(|_| std::env::temp_dir(), std::path::PathBuf::from);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, &png).unwrap();
    println!("capture MCP : {} ({} octets)", path.display(), png.len());
}

type Call<'a> = dyn FnMut(&mut GameServer, &str, serde_json::Value) -> Result<Vec<se_mcp::ToolContent>, String>
    + 'a;

fn decorate(game: &mut GameServer, call: &mut Call<'_>) {
    call(
        game,
        "create_entity",
        serde_json::json!({ "components": {
            "Transform3d": { "translation": [96.0, -0.3, 80.0], "scale": [260.0, 0.6, 230.0] },
            "Model3d": { "model": "models/building/cube.glb", "tint": [0.42, 0.62, 0.33, 1.0] }
        }}),
    )
    .unwrap();
    call(
        game,
        "create_entity",
        serde_json::json!({ "components": {
            "DirectionalLight": { "direction": [-0.5, -1.0, -0.35], "intensity": 3.0 }
        }}),
    )
    .unwrap();
}
