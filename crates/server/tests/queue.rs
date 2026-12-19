//! Validation de la phase 37 : **1200 arrivées pour 1000 places → 200 en file d'attente
//! qui entrent dans l'ordre**, pilotée par les outils MCP du serveur (`set_max_slots`,
//! `join_bots`, `list_queue`, `kick_bots`), puis un vrai test réseau (5 places, 15 vrais
//! clients UDP : messages de position, entrée dans l'ordre), et l'entrée par comptes
//! (mot de passe, liste blanche, prioritaires).
//!
//! `cargo test --release -p server --test queue -- --nocapture`
//! Graphique : `target/phase37/queue.png` (ou `SE_CAPTURE_DIR`).

#![allow(clippy::unwrap_used)]

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use se_lobby::AccountProof;
use se_net::{ClientOptions, ClientState, MoveInput, NetClient, ServerConfig};
use serde_json::{Map, Value, json};
use server::GameServer;
use server::mcp::call;

fn args(value: Value) -> Map<String, Value> {
    value.as_object().cloned().unwrap_or_default()
}

fn tool(game: &mut GameServer, name: &str, a: Value) -> Value {
    let (content, summary) = call(game, name, &args(a)).unwrap_or_else(|e| panic!("{name} : {e}"));
    println!("  [mcp] {name} → {summary}");
    match content.into_iter().next() {
        Some(se_mcp::ToolContent::Json(v)) => v,
        _ => Value::Null,
    }
}

fn config(slots: usize, queue: usize) -> ServerConfig {
    let mut config = ServerConfig {
        bind: [127, 0, 0, 1].into(),
        port: 0,
        slots,
        ..ServerConfig::default()
    };
    config.lobby.queue_size = queue;
    config
}

/// Un tick serveur complet (réception → file → logique → réplication).
fn server_step(game: &mut GameServer) {
    let step = game.engine.step();
    game.net.receive(step, &mut game.engine.world);
    game.tick();
}

/// Positions de chaque bot en file (numéro d'arrivée → position) à un instant.
type Frame = BTreeMap<u64, usize>;

#[test]
fn twelve_hundred_arrivals_two_hundred_wait_in_order() {
    let mut game = GameServer::new(&config(64, 256)).unwrap();
    // L'IA règle les places puis fait arriver 1200 bots par l'entrée normale.
    tool(&mut game, "set_max_slots", json!({ "slots": 1000 }));
    let began = Instant::now();
    let report = tool(&mut game, "join_bots", json!({ "n": 1200 }));
    let join_ms = began.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(report["admitted"], 1000);
    assert_eq!(report["queued"], 200);
    assert_eq!(report["refused"], 0);
    server_step(&mut game);

    let queue = tool(&mut game, "list_queue", json!({}));
    assert_eq!(queue["occupied"], 1000);
    assert_eq!(queue["queue_len"], 200);
    let rows = queue["queue"].as_array().unwrap();
    for (i, row) in rows.iter().enumerate() {
        assert_eq!(row["position"], i + 1);
        assert_eq!(row["ticket"], 1001 + i as u64, "ligne {row}");
    }
    let admissions = game.net.admissions();
    assert_eq!(admissions.len(), 1000);
    assert!(
        admissions
            .iter()
            .enumerate()
            .all(|(i, a)| a.ticket == i as u64 + 1 && !a.queued)
    );

    // Des places se libèrent par vagues irrégulières ; la file doit entrer strictement dans
    // l'ordre d'arrivée, sans jamais dépasser les 1000 places.
    let waves = [
        1usize, 7, 0, 13, 2, 25, 0, 40, 3, 18, 31, 9, 0, 22, 30, 17, 11, 5, 50,
    ];
    let mut frames: Vec<Frame> = vec![frame_of(&game)];
    let mut queue_len = vec![game.net.queue_len()];
    let mut tick_ms = Vec::new();
    let mut next_expected = 1001u64;
    for (round, &freed) in waves.iter().cycle().enumerate() {
        if game.net.queue_len() == 0 {
            break;
        }
        assert!(round < 200, "la file ne se vide pas");
        if freed > 0 {
            tool(&mut game, "kick_bots", json!({ "n": freed }));
        }
        let begin = Instant::now();
        server_step(&mut game);
        tick_ms.push(begin.elapsed().as_secs_f64() * 1000.0);
        assert!(game.net.occupied_slots() <= 1000);
        // Entrées de cette vague : exactement les suivants, dans l'ordre.
        let entered: Vec<u64> = game
            .net
            .admissions()
            .iter()
            .filter(|a| a.queued && a.ticket >= next_expected)
            .map(|a| a.ticket)
            .collect();
        let want = freed.min((1201 - next_expected) as usize);
        assert_eq!(
            entered.len(),
            want,
            "vague {round} : {freed} places libérées"
        );
        for (k, ticket) in entered.iter().enumerate() {
            assert_eq!(*ticket, next_expected + k as u64, "ordre d'entrée");
        }
        next_expected += entered.len() as u64;
        // La file restante est contiguë et ordonnée.
        let rows = game.net.queue_rows();
        for (i, row) in rows.iter().enumerate() {
            assert_eq!(row.position, i + 1);
            assert_eq!(row.ticket, next_expected + i as u64);
        }
        frames.push(frame_of(&game));
        queue_len.push(game.net.queue_len());
    }
    assert_eq!(next_expected, 1201);
    let queued: Vec<_> = game.net.admissions().iter().filter(|a| a.queued).collect();
    assert_eq!(queued.len(), 200);
    assert!(queued.windows(2).all(|w| w[0].ticket < w[1].ticket));
    assert!(queued.windows(2).all(|w| w[0].tick <= w[1].tick));
    let avg_tick = tick_ms.iter().sum::<f64>() / tick_ms.len() as f64;
    let max_wait = queued.iter().map(|a| a.waited_ticks).max().unwrap_or(0);
    println!(
        "\n=== Phase 37 : 1200 arrivées, 1000 places ===\n\
         entrées directes : 1000 | en file : 200 (positions 1..200) | refusés : 0\n\
         join_bots(1200) : {join_ms:.1} ms | vagues : {} | entrées depuis la file : 200, strictement dans l'ordre\n\
         attente max : {max_wait} ticks | tick moyen pendant la vidange : {avg_tick:.2} ms (1000 bots répliqués)",
        frames.len() - 1
    );
    let path = capture_dir().join("queue.png");
    draw_chart(&frames, &queue_len, &path);
    println!("graphique : {}", path.display());
}

fn frame_of(game: &GameServer) -> Frame {
    game.net
        .queue_rows()
        .iter()
        .map(|r| (r.ticket, r.position))
        .collect()
}

fn capture_dir() -> PathBuf {
    let dir = std::env::var_os("SE_CAPTURE_DIR").map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/phase37"),
        PathBuf::from,
    );
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn pump(game: &mut GameServer, clients: &mut [NetClient], dt: Duration) {
    game.poll();
    for c in clients.iter_mut() {
        c.update(dt, MoveInput::default());
    }
    std::thread::sleep(dt);
}

#[test]
fn fifteen_udp_clients_five_slots_enter_in_order() {
    let mut game = GameServer::new(&config(5, 20)).unwrap();
    let addr = game.net.local_addr().unwrap();
    let dt = Duration::from_millis(5);
    let mut clients: Vec<NetClient> = Vec::new();
    // Arrivées échelonnées : l'ordre d'arrivée est connu (client i arrive i-ème).
    for i in 0..15 {
        let mut options = ClientOptions::new(addr, format!("joueur_{i:02}"));
        options.reconnect_for = Duration::ZERO;
        clients.push(NetClient::connect(options).unwrap());
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            pump(&mut game, &mut clients, dt);
            let c = &clients[i];
            if c.state() == &ClientState::Connected || c.queue_status().is_some() {
                break;
            }
            assert!(Instant::now() < deadline, "client {i} ni entré ni en file");
        }
    }
    let connected = |clients: &[NetClient]| -> Vec<usize> {
        (0..clients.len())
            .filter(|i| clients[*i].state() == &ClientState::Connected)
            .collect()
    };
    assert_eq!(connected(&clients), [0, 1, 2, 3, 4]);
    for (k, c) in clients.iter().enumerate().skip(5) {
        let q = c.queue_status().unwrap();
        assert_eq!(q.position as usize, k - 4, "client {k}");
        assert_eq!(q.slots, 5);
    }
    println!("5 joueurs en jeu, 10 en file (positions 1..10 reçues par message `queued`)");

    // Positions vues par chaque client en file, au fil du temps.
    let mut seen: HashMap<usize, Vec<u32>> = HashMap::new();
    let mut order = Vec::new();
    let mut leaving = 0;
    while order.len() < 10 {
        // Le plus ancien joueur en jeu s'en va.
        clients[leaving].disconnect();
        leaving += 1;
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            pump(&mut game, &mut clients, dt);
            for (k, c) in clients.iter().enumerate() {
                if let Some(q) = c.queue_status() {
                    let v = seen.entry(k).or_default();
                    if v.last() != Some(&q.position) {
                        v.push(q.position);
                    }
                }
            }
            let now: Vec<usize> = connected(&clients)
                .into_iter()
                .filter(|k| *k >= 5 && !order.contains(k))
                .collect();
            if !now.is_empty() {
                assert_eq!(now.len(), 1, "une seule place libérée");
                order.push(now[0]);
                break;
            }
            assert!(
                Instant::now() < deadline,
                "personne n'entre après un départ"
            );
        }
    }
    assert_eq!(order, (5..15).collect::<Vec<_>>(), "ordre d'entrée");
    for (k, positions) in &seen {
        assert!(
            positions.windows(2).all(|w| w[1] == w[0] - 1),
            "client {k} : positions {positions:?}"
        );
        assert_eq!(*positions.last().unwrap(), 1, "client {k} : {positions:?}");
    }
    assert_eq!(game.net.queue_len(), 0);
    println!(
        "15 vrais clients UDP, 5 places : ordre d'entrée {order:?}\npositions vues par joueur_14 : {:?}",
        seen.get(&14)
    );
}

fn connect_until(
    game: &mut GameServer,
    clients: &mut Vec<NetClient>,
    options: ClientOptions,
) -> usize {
    clients.push(NetClient::connect(options).unwrap());
    let i = clients.len() - 1;
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        pump(game, clients, Duration::from_millis(5));
        let c = &clients[i];
        if matches!(c.state(), ClientState::Connected | ClientState::Rejected(_))
            || c.queue_status().is_some()
        {
            return i;
        }
        assert!(Instant::now() < deadline, "client {i} sans réponse");
    }
}

#[test]
fn accounts_password_whitelist_and_priority() {
    let dir = std::env::temp_dir().join(format!("se_phase37_wl_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut config = config(1, 4);
    config.lobby.accounts = vec!["dev".into()];
    config.lobby.password = Some("sesame".into());
    config.lobby.whitelist = Some(dir.join("whitelist.toml"));
    config.lobby.priority = vec![se_lobby::AccountId::parse("dev:admin").unwrap()];
    let mut game = GameServer::new(&config).unwrap();
    for a in ["dev:alice", "dev:bob", "dev:admin"] {
        tool(&mut game, "whitelist_add", json!({ "account": a }));
    }
    let listed = tool(&mut game, "whitelist_list", json!({}));
    assert_eq!(listed["accounts"].as_array().unwrap().len(), 3);
    let saved = std::fs::read_to_string(dir.join("whitelist.toml")).unwrap();
    assert!(
        saved.contains("version = 1") && saved.contains("dev:bob"),
        "{saved}"
    );
    let err = call(
        &mut game,
        "whitelist_add",
        &args(json!({ "account": "alice" })),
    )
    .unwrap_err();
    assert!(err.contains("fournisseur:id"), "{err}");

    let addr = game.net.local_addr().unwrap();
    let opts = |name: &str, account: Option<&str>, password: Option<&str>| {
        let mut o = ClientOptions::new(addr, name);
        o.reconnect_for = Duration::ZERO;
        o.account = account.map(AccountProof::dev);
        o.password = password.map(str::to_owned);
        o
    };
    let mut clients = Vec::new();
    let i = connect_until(
        &mut game,
        &mut clients,
        opts("sans mdp", Some("alice"), None),
    );
    assert!(matches!(clients[i].state(), ClientState::Rejected(m) if m.contains("Mot de passe")));
    let i = connect_until(
        &mut game,
        &mut clients,
        opts("anonyme", None, Some("sesame")),
    );
    assert!(
        matches!(clients[i].state(), ClientState::Rejected(m) if m.contains("liste blanche")),
        "{:?}",
        clients[i].state()
    );
    let i = connect_until(
        &mut game,
        &mut clients,
        opts("eve", Some("eve"), Some("sesame")),
    );
    assert!(
        matches!(clients[i].state(), ClientState::Rejected(m) if m.contains("dev:eve")),
        "{:?}",
        clients[i].state()
    );
    let alice = connect_until(
        &mut game,
        &mut clients,
        opts("", Some("alice"), Some("sesame")),
    );
    assert_eq!(clients[alice].state(), &ClientState::Connected);
    let bob = connect_until(
        &mut game,
        &mut clients,
        opts("bob", Some("bob"), Some("sesame")),
    );
    assert_eq!(clients[bob].queue_status().unwrap().position, 1);
    // L'admin arrive après Bob mais passe devant lui.
    let admin = connect_until(
        &mut game,
        &mut clients,
        opts("admin", Some("admin"), Some("sesame")),
    );
    assert_eq!(clients[admin].queue_status().unwrap().position, 1);
    for _ in 0..40 {
        pump(&mut game, &mut clients, Duration::from_millis(5));
    }
    assert_eq!(clients[bob].queue_status().unwrap().position, 2);
    let queue = tool(&mut game, "list_queue", json!({}));
    assert_eq!(queue["queue"][0]["account"], "dev:admin");
    assert_eq!(queue["queue"][0]["priority"], true);
    // Même compte deux fois : refusé.
    let dup = connect_until(
        &mut game,
        &mut clients,
        opts("alice2", Some("alice"), Some("sesame")),
    );
    assert!(
        matches!(clients[dup].state(), ClientState::Rejected(m) if m.contains("déjà connecté")),
        "{:?}",
        clients[dup].state()
    );
    // Alice part : l'admin entre, Bob devient premier.
    clients[alice].disconnect();
    let deadline = Instant::now() + Duration::from_secs(5);
    while clients[admin].state() != &ClientState::Connected {
        pump(&mut game, &mut clients, Duration::from_millis(5));
        assert!(Instant::now() < deadline, "l'admin n'entre pas");
    }
    while clients[bob].queue_status().map(|q| q.position) != Some(1) {
        pump(&mut game, &mut clients, Duration::from_millis(5));
        assert!(Instant::now() < deadline, "Bob n'avance pas");
    }
    // Le compte vérifié devient la clé de session (persistance par compte).
    let stats = game.net.connected_sessions(&game.engine.world);
    assert!(
        stats.iter().any(|s| s.token == "account:dev:admin"),
        "{stats:?}"
    );
    tool(
        &mut game,
        "whitelist_remove",
        json!({ "account": "dev:bob" }),
    );
    let status = tool(&mut game, "server_register_status", json!({}));
    assert_eq!(status["registered"], false);
    let _ = std::fs::remove_dir_all(&dir);
    println!("mot de passe, liste blanche, compte en double et prioritaire vérifiés");
}

// ---------------------------------------------------------------------------------------
// Graphique (crate `image` + police de l'éditeur via `ab_glyph`)

const W: u32 = 1200;
const H: u32 = 720;

fn draw_chart(frames: &[Frame], queue_len: &[usize], path: &std::path::Path) {
    use ab_glyph::{Font, FontRef, PxScale, ScaleFont};
    let font_data = include_bytes!("../../editor/assets/fonts/Manrope-SemiBold.ttf");
    let font = FontRef::try_from_slice(font_data).unwrap();
    let mut img = image::RgbaImage::from_pixel(W, H, image::Rgba([24, 26, 33, 255]));
    let text = |img: &mut image::RgbaImage, x: f32, y: f32, size: f32, s: &str, c: [u8; 3]| {
        let scaled = font.as_scaled(PxScale::from(size));
        let mut pen = x;
        for ch in s.chars() {
            let id = scaled.glyph_id(ch);
            let glyph = id.with_scale_and_position(size, ab_glyph::point(pen, y + scaled.ascent()));
            pen += scaled.h_advance(id);
            if let Some(outline) = font.outline_glyph(glyph) {
                let b = outline.px_bounds();
                outline.draw(|gx, gy, cov| {
                    let (px, py) = (b.min.x as i32 + gx as i32, b.min.y as i32 + gy as i32);
                    if px >= 0 && py >= 0 && (px as u32) < W && (py as u32) < H {
                        let p = img.get_pixel_mut(px as u32, py as u32);
                        for (dst, src) in p.0.iter_mut().zip(c) {
                            *dst = (f32::from(*dst) * (1.0 - cov) + f32::from(src) * cov) as u8;
                        }
                    }
                });
            }
        }
    };
    let rect = |img: &mut image::RgbaImage, x0: i32, y0: i32, x1: i32, y1: i32, c: [u8; 3]| {
        for y in y0.max(0)..y1.min(H as i32) {
            for x in x0.max(0)..x1.min(W as i32) {
                img.put_pixel(x as u32, y as u32, image::Rgba([c[0], c[1], c[2], 255]));
            }
        }
    };
    text(
        &mut img,
        40.0,
        18.0,
        30.0,
        "SimpleEngine — phase 37 : file d'attente",
        [235, 236, 240],
    );
    text(
        &mut img,
        40.0,
        56.0,
        18.0,
        "1200 arrivées pour 1000 places : 200 en file, positions qui avancent à chaque place libérée (entrée strictement dans l'ordre)",
        [160, 166, 180],
    );
    // Zone principale : x = vague, y = position dans la file (1 en bas).
    let (left, top, right, bottom) = (90, 110, 900, 660);
    rect(&mut img, left, top, right, bottom, [32, 35, 44]);
    let n = frames.len().max(2);
    let xs = |i: usize| left + ((right - left) as f32 * i as f32 / (n - 1) as f32) as i32;
    let ys = |pos: usize| bottom - ((bottom - top) as f32 * pos as f32 / 200.0) as i32;
    for p in (0..=200).step_by(50) {
        rect(&mut img, left, ys(p), right, ys(p) + 1, [52, 56, 70]);
        text(
            &mut img,
            40.0,
            ys(p) as f32 - 10.0,
            15.0,
            &format!("{p}"),
            [140, 146, 160],
        );
    }
    text(
        &mut img,
        left as f32,
        bottom as f32 + 12.0,
        15.0,
        "vagues de départs (temps) →",
        [140, 146, 160],
    );
    text(&mut img, 14.0, 84.0, 15.0, "position", [140, 146, 160]);
    // Chaque joueur en file : sa position au fil des vagues, couleur selon l'arrivée.
    for ticket in 1001..=1200u64 {
        let t = (ticket - 1001) as f32 / 199.0;
        let c = [
            (90.0 + 165.0 * t) as u8,
            (200.0 - 90.0 * t) as u8,
            (255.0 - 120.0 * t) as u8,
        ];
        let mut prev: Option<(i32, i32)> = None;
        for (i, f) in frames.iter().enumerate() {
            let Some(&pos) = f.get(&ticket) else {
                if let Some((px, py)) = prev {
                    // Entrée en jeu : trait jusqu'à 0.
                    rect(&mut img, px, py, xs(i) + 2, py + 2, c);
                    rect(&mut img, xs(i), ys(0) - 1, xs(i) + 2, py + 2, c);
                }
                break;
            };
            let (x, y) = (xs(i), ys(pos));
            if let Some((px, py)) = prev {
                rect(&mut img, px, py, x + 2, py + 2, c);
                rect(&mut img, x, y.min(py), x + 2, y.max(py) + 2, c);
            }
            prev = Some((x, y));
        }
    }
    // Panneau de droite : taille de la file.
    let (l2, r2) = (940, 1170);
    rect(&mut img, l2, top, r2, bottom, [32, 35, 44]);
    text(
        &mut img,
        l2 as f32 + 10.0,
        top as f32 + 8.0,
        17.0,
        "taille de la file",
        [235, 236, 240],
    );
    let bar_w = ((r2 - l2 - 20) as f32 / queue_len.len().max(1) as f32).max(1.0);
    for (i, &q) in queue_len.iter().enumerate() {
        let x = l2 + 10 + (bar_w * i as f32) as i32;
        let y = bottom - 10 - ((bottom - top - 60) as f32 * q as f32 / 200.0) as i32;
        rect(
            &mut img,
            x,
            y,
            x + bar_w.ceil() as i32 - 1,
            bottom - 10,
            [242, 170, 76],
        );
    }
    text(
        &mut img,
        l2 as f32 + 10.0,
        top as f32 + 34.0,
        15.0,
        &format!(
            "{} → 0 en {} vagues",
            queue_len.first().unwrap_or(&0),
            queue_len.len() - 1
        ),
        [160, 166, 180],
    );
    text(
        &mut img,
        40.0,
        690.0,
        15.0,
        "1000 joueurs en jeu en permanence · 200 entrées dans l'ordre d'arrivée · 0 refus · vérifié par crates/server/tests/queue.rs",
        [120, 200, 140],
    );
    img.save(path).unwrap();
}
