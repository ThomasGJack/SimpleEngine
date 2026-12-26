//! Validation de la phase 41 : « 10 types de triches simulées par des bots sont tous
//! détectés ».
//!
//! Sept bots trichent côté monde (vitesse, téléportation, sortie du monde, or, objets
//! dupliqués, vie impossible, actions trop rapides) et trois vrais clients UDP trichent
//! côté réseau (rafale d'entrées, paquets falsifiés, spam et insultes dans le chat, jetons
//! d'admin faux). L'anti-triche doit reconnaître **les 12 types**, bannir tout seul le
//! troll qui cumule 3 avertissements, et l'IA (outils `anticheat_reports`,
//! `moderation_queue`, `moderation_decide`, `list_reports`, `resolve_report`,
//! `gdpr_export_player`, `gdpr_delete_player`) doit pouvoir tout traiter. Un second test
//! vérifie le chiffrement : un serveur `secure` refuse un client sans jeton de connexion.
//!
//! `cargo test -p server --test anticheat -- --nocapture`

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::thread;
use std::time::{Duration, Instant};

use se_net::{ClientOptions, ClientState, InputFrame, MoveInput, NetClient, ServerConfig};
use se_persist::{BatchSaver, MemoryStore, PlayerStore};
use serde_json::{Map, Value, json};
use server::persistence::Persistence;
use server::{AdminSetup, GameServer, ServerSetup, admin};

const KINDS: [&str; 12] = [
    "speed",
    "teleport",
    "out_of_bounds",
    "gold_gain",
    "item_duplication",
    "stat_tampering",
    "action_rate",
    "input_flood",
    "malformed_packets",
    "chat_spam",
    "toxic_chat",
    "admin_bruteforce",
];

fn ai(game: &mut GameServer, tool: &str, args: Value) -> Value {
    let Value::Object(args) = args else {
        panic!("arguments objet attendus")
    };
    match admin::call(game, "mcp:claude-code", tool, &args) {
        Ok((content, summary)) => {
            println!("IA → {tool} : {summary}");
            match content.into_iter().find_map(|c| match c {
                se_mcp::ToolContent::Json(v) => Some(v),
                _ => None,
            }) {
                Some(v) => v,
                None => json!({ "summary": summary }),
            }
        }
        Err(e) => panic!("{tool} : {e}"),
    }
}

fn data(value: Value) -> se_script::Data {
    let Value::Object(map) = value else {
        panic!("objet attendu")
    };
    se_script::Data(map)
}

fn set_pos(game: &mut GameServer, entity: se_ecs::entity::Entity, x: f32, y: f32) {
    if let Some(mut t) = game.engine.world.get_mut::<se_ecs::Transform>(entity) {
        t.translation.x = x;
        t.translation.y = y;
    }
}

#[test]
fn ten_cheat_kinds_are_all_detected() {
    let assets = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let dir = std::env::temp_dir().join(format!("se_anticheat_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let admin_toml = dir.join("admin.toml");
    std::fs::write(
        &admin_toml,
        format!(
            "version = 1\nhistory_interval = 1\n\n[web]\nport = 0\n\n\
             [anticheat]\nbounds = [-2000.0, -2000.0, 2000.0, 2000.0]\n\n\
             [[admins]]\nname = \"Thomas\"\nrole = \"owner\"\ntoken_sha256 = \"{}\"\n",
            se_admin::hash_token("jeton-de-thomas")
        ),
    )
    .unwrap();
    let mut config = ServerConfig::load(assets.join("server.seserver")).unwrap();
    config.bind = [127, 0, 0, 1].into();
    config.port = 0;
    let store = MemoryStore::new();
    let saver = BatchSaver::new(store.clone(), Duration::from_millis(200)).unwrap();
    let mut game = GameServer::with_setup(
        &config,
        ServerSetup {
            persistence: Some(Persistence::new(saver, "memory")),
            admin: AdminSetup {
                config: Some(admin_toml),
                data_dir: Some(dir.join("admin")),
                web_port: None,
                web_bind: None,
                no_web: true,
            },
            ..ServerSetup::default()
        },
    )
    .unwrap();

    // 7 bots tricheurs + 1 honnête, chacun avec un inventaire et des stats.
    let ids = game.net.spawn_bots(&mut game.engine.world, 8);
    let honest = json!({
        "inventaire": { "or": 10, "potions": 2 },
        "stats": { "vie": 100, "vie_max": 100, "actions": 0 }
    });
    let mut bots = Vec::new();
    for id in &ids {
        let v = game.net.viewer_info(*id).unwrap();
        game.engine
            .world
            .entity_mut(v.entity)
            .insert(data(honest.clone()));
        bots.push(v);
    }
    let names: Vec<String> = bots.iter().map(|b| b.name.clone()).collect();

    let udp = game.net.local_addr().unwrap();
    let mut flooder = NetClient::connect(ClientOptions::new(udp, "Flooder")).unwrap();
    let mut forger = NetClient::connect(ClientOptions::new(udp, "Faussaire")).unwrap();
    let mut troll = NetClient::connect(ClientOptions::new(udp, "Troll")).unwrap();
    let mut bob = NetClient::connect(ClientOptions::new(udp, "Bob")).unwrap();

    let mut last = Instant::now();
    let mut pump = |game: &mut GameServer, clients: &mut [&mut NetClient]| {
        game.poll();
        let now = Instant::now();
        for c in clients.iter_mut() {
            c.update(now - last, MoveInput::default());
        }
        last = now;
        thread::sleep(game.until_next_tick().min(Duration::from_millis(1)));
    };
    // La connexion n'est pas ce que l'on mesure : un PC chargé peut y mettre plus d'une seconde.
    let start = Instant::now();
    while [&flooder, &forger, &troll, &bob]
        .iter()
        .any(|c| c.state() != &ClientState::Connected)
    {
        assert!(
            start.elapsed() < Duration::from_secs(30),
            "joueurs toujours pas connectés : {:?}",
            [&flooder, &forger, &troll, &bob].map(NetClient::state)
        );
        pump(
            &mut game,
            &mut [&mut flooder, &mut forger, &mut troll, &mut bob],
        );
    }
    // 1,5 s de jeu honnête : aucune détection attendue.
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(1500) {
        pump(
            &mut game,
            &mut [&mut flooder, &mut forger, &mut troll, &mut bob],
        );
    }
    for c in [&flooder, &forger, &troll, &bob] {
        assert_eq!(c.state(), &ClientState::Connected);
    }
    let before = ai(&mut game, "anticheat_reports", json!({}));
    assert_eq!(before["total"], 0, "faux positifs : {before:#}");

    // Les triches.
    let e = |i: usize| bots[i].entity;
    // 4 : or ; 5 : objets dupliqués ; 6 : vie impossible.
    game.engine.world.entity_mut(e(3)).insert(data(json!({
        "inventaire": { "or": 250_000, "potions": 2 },
        "stats": { "vie": 100, "vie_max": 100, "actions": 0 }
    })));
    game.engine.world.entity_mut(e(4)).insert(data(json!({
        "inventaire": { "or": 10, "potions": 5000 },
        "stats": { "vie": 100, "vie_max": 100, "actions": 0 }
    })));
    game.engine.world.entity_mut(e(5)).insert(data(json!({
        "inventaire": { "or": 10, "potions": 2 },
        "stats": { "vie": 9999, "vie_max": 100, "actions": 0 }
    })));
    // 2 : téléportation ; 3 : hors du monde.
    set_pos(&mut game, e(1), 300.0, 300.0);
    set_pos(&mut game, e(2), 5000.0, 0.0);
    // Clients : paquets falsifiés, rafale d'entrées, chat, jetons d'admin faux.
    for _ in 0..8 {
        forger.send_raw(true, b"{\"give_gold\": 1000000}".to_vec());
    }
    let frame = InputFrame {
        first_seq: 1,
        inputs: vec![MoveInput::default()],
    }
    .encode();
    for _ in 0..150 {
        flooder.send_raw(false, frame.clone());
    }
    troll.send_chat("t'es qu'un connard");
    for i in 0..8 {
        troll.send_chat(&format!("achetez mon or {i}"));
    }
    for _ in 0..7 {
        troll.send_admin("faux-jeton", "/ban Bob 1h");
    }
    bob.send_report("Troll", "il insulte tout le monde");
    bob.send_chat("bonjour à tous");

    // 3 s de triche : 1 vitesse (25 m/s), 7 actions (50 par seconde).
    let start = Instant::now();
    let speed_origin = game.net.viewer_info(ids[0]).unwrap();
    let (x0, y0) = game
        .engine
        .world
        .get::<se_ecs::Transform>(speed_origin.entity)
        .map(|t| (t.translation.x, t.translation.y))
        .unwrap();
    let mut actions = 0;
    let mut last_action = Instant::now();
    while start.elapsed() < Duration::from_millis(3000) {
        let t = start.elapsed().as_secs_f32();
        set_pos(&mut game, speed_origin.entity, x0 + 25.0 * t, y0);
        if last_action.elapsed() >= Duration::from_millis(100) {
            last_action = Instant::now();
            actions += 5;
            game.engine.world.entity_mut(e(6)).insert(data(json!({
                "inventaire": { "or": 10, "potions": 2 },
                "stats": { "vie": 100, "vie_max": 100, "actions": actions }
            })));
        }
        if start.elapsed() < Duration::from_millis(400) {
            for _ in 0..10 {
                flooder.send_raw(false, frame.clone());
            }
        }
        pump(
            &mut game,
            &mut [&mut flooder, &mut forger, &mut troll, &mut bob],
        );
    }

    // L'IA lit le rapport de l'anti-triche.
    let report = ai(&mut game, "anticheat_reports", json!({ "limit": 200 }));
    let by_kind = report["by_kind"].as_object().unwrap();
    println!("détections par type : {by_kind:?}");
    let missing: Vec<&str> = KINDS
        .iter()
        .copied()
        .filter(|k| !by_kind.contains_key(*k))
        .collect();
    assert!(
        missing.is_empty(),
        "types non détectés : {missing:?}\n{report:#}"
    );
    assert!(by_kind.len() >= 10);
    // Chaque bot tricheur est bien celui qui est accusé ; le bot honnête jamais.
    let accused = |kind: &str| -> Vec<String> {
        report["detections"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|d| d["kind"] == kind)
            .map(|d| d["player"].as_str().unwrap().to_owned())
            .collect()
    };
    for (i, kind) in [
        "speed",
        "teleport",
        "out_of_bounds",
        "gold_gain",
        "item_duplication",
        "stat_tampering",
        "action_rate",
    ]
    .iter()
    .enumerate()
    {
        assert!(
            accused(kind).contains(&names[i]),
            "{kind} : {} attendu, accusés {:?}",
            names[i],
            accused(kind)
        );
    }
    let honest_name = &names[7];
    assert!(
        !report["detections"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["player"] == honest_name.as_str()),
        "le bot honnête {honest_name} est accusé"
    );
    assert!(accused("input_flood").contains(&"Flooder".to_owned()));
    assert!(accused("malformed_packets").contains(&"Faussaire".to_owned()));
    assert!(accused("toxic_chat").contains(&"Troll".to_owned()));
    // Le troll cumule spam + insulte + jetons faux = 3 avertissements → banni tout seul.
    assert!(
        report["auto_bans"].as_u64().unwrap() >= 1,
        "pas de ban automatique : {report:#}"
    );
    match troll.state() {
        ClientState::Rejected(message) => {
            println!("Troll a reçu : {message}");
            assert!(message.contains("banni"), "{message}");
        }
        other => panic!("Troll devrait être banni, état {other:?}"),
    }
    // Le message honnête de Bob a été diffusé, pas les insultes.
    let chat: Vec<String> = bob
        .chat()
        .iter()
        .map(|(f, t)| format!("{f}: {t}"))
        .collect();
    println!("chat vu par Bob : {chat:?}");
    assert!(chat.iter().any(|l| l == "Bob: bonjour à tous"));
    assert!(!chat.iter().any(|l| l.contains("connard")));

    // Modération IA : la file d'examen contient l'insulte ; l'IA tranche.
    let queue = ai(&mut game, "moderation_queue", json!({}));
    let insult = queue["messages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["text"].as_str().unwrap_or_default().contains("connard"))
        .cloned()
        .expect("insulte dans la file");
    ai(
        &mut game,
        "moderation_decide",
        json!({ "id": insult["id"], "action": "mute", "reason": "insultes", "seconds": 600 }),
    );
    let reports = ai(&mut game, "list_reports", json!({}));
    let first = &reports["reports"][0];
    assert_eq!(first["target"], "Troll");
    assert_eq!(first["reporter"], "Bob");
    ai(
        &mut game,
        "resolve_report",
        json!({ "id": first["id"], "decision": "Troll banni par l'anti-triche puis rendu muet" }),
    );
    assert_eq!(ai(&mut game, "list_reports", json!({}))["total"], 0);

    // RGPD : export puis effacement du compte de Bob.
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(600) {
        pump(&mut game, &mut [&mut bob]);
    }
    let export = ai(&mut game, "gdpr_export_player", json!({ "player": "Bob" }));
    assert_eq!(export["player"], "Bob");
    assert!(!export["chat"].as_array().unwrap().is_empty());
    assert!(!export["reports"].as_array().unwrap().is_empty());
    let file = export["file"].as_str().unwrap().to_owned();
    assert!(std::path::Path::new(&file).exists(), "{file}");
    game.save_players().unwrap();
    let token = game
        .net
        .viewers_info()
        .into_iter()
        .find(|v| v.name == "Bob")
        .and_then(|v| v.token)
        .unwrap();
    assert!(store.clone().load(&token).unwrap().is_some(), "Bob en base");
    let deleted = ai(
        &mut game,
        "gdpr_delete_player",
        json!({ "player": "Bob", "confirm": true }),
    );
    assert_eq!(deleted["database"], true);
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(800) {
        pump(&mut game, &mut [&mut bob]);
    }
    game.save_players().unwrap();
    assert!(
        store.clone().load(&token).unwrap().is_none(),
        "Bob doit avoir disparu de la base"
    );
    assert!(matches!(bob.state(), ClientState::Rejected(_)));
    let after = ai(&mut game, "gdpr_export_player", json!({ "player": "Bob" }));
    assert!(after["chat"].as_array().unwrap().is_empty());
    // Sans confirmation, rien n'est effacé.
    let mut args = Map::new();
    args.insert("player".into(), json!("Faussaire"));
    assert!(admin::call(&mut game, "mcp:x", "gdpr_delete_player", &args).is_err());
    let metrics = admin::prometheus(&game);
    assert!(metrics.contains("se_cheats_detected_total"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn secure_server_refuses_clients_without_connect_token() {
    let assets = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let mut config = ServerConfig::load(assets.join("server.seserver")).unwrap();
    config.bind = [127, 0, 0, 1].into();
    config.port = 0;
    config.secure = true;
    let key = se_net::parse_net_key(&se_net::new_net_key()).unwrap();
    let mut net = se_net::NetServer::bind_with_key(
        &config,
        se_net::ReplicationRegistry::default(),
        Some(key),
    )
    .unwrap();
    assert!(net.is_secure());
    let mut world = se_ecs::world::World::new();
    let registry = se_ecs::ComponentRegistry::new();
    let udp = net.local_addr().unwrap();
    let mut intruder = NetClient::connect(ClientOptions::new(udp, "Intrus")).unwrap();
    let mut options = ClientOptions::new(udp, "Alice");
    options.connect_token = Some(net.issue_connect_token(42).unwrap());
    let mut alice = NetClient::connect(options).unwrap();
    let start = Instant::now();
    let mut last = Instant::now();
    while start.elapsed() < Duration::from_secs(3) {
        net.receive(Duration::from_millis(5), &mut world);
        net.send(&mut world, &registry);
        let now = Instant::now();
        intruder.update(now - last, MoveInput::default());
        alice.update(now - last, MoveInput::default());
        last = now;
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(alice.state(), &ClientState::Connected, "jeton valide");
    assert_ne!(
        intruder.state(),
        &ClientState::Connected,
        "sans jeton, pas d'entrée"
    );
}

/// Porté par un train à 15 m/s ou bousculé par un engin à 9 m/s, un joueur n'y est pour rien :
/// trois fausses alertes le banniraient.
#[test]
fn a_player_moved_by_the_world_is_not_a_cheater() {
    use glam::Vec3;
    use se_ecs::Transform3d;
    use se_physics::{BodyKind, Collider3d, ColliderShape3d, RigidBody3d};

    const TRAIN: f32 = 15.0;
    const PLOUGH: f32 = 9.0;
    let assets = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let mut config = ServerConfig::load(assets.join("server3d.seserver")).unwrap();
    config.bind = [127, 0, 0, 1].into();
    config.port = 0;
    config.scene = None;
    let mut game = GameServer::new(&config).unwrap();
    let ids = game.net.spawn_bots(&mut game.engine.world, 2);
    let avatars: Vec<_> = ids
        .iter()
        .map(|id| game.net.viewer_info(*id).unwrap().entity)
        .collect();
    let mut block = |at: Vec3, size: Vec3, kind: BodyKind| {
        let body = (
            Transform3d::from_xyz(at.x, at.y, at.z),
            RigidBody3d::new(kind),
            Collider3d::new(ColliderShape3d::Box {
                half_extents: size * 0.5,
            }),
        );
        game.engine.world.spawn(body).id()
    };
    block(
        Vec3::new(0.0, -0.5, 100.0),
        Vec3::new(300.0, 1.0, 30.0),
        BodyKind::Fixed,
    );
    let train = block(
        Vec3::new(0.0, 49.5, 0.0),
        Vec3::new(60.0, 1.0, 60.0),
        BodyKind::Kinematic,
    );
    let plough = block(
        Vec3::new(-3.0, 1.5, 100.0),
        Vec3::new(1.0, 3.0, 30.0),
        BodyKind::Kinematic,
    );
    let starts = [Vec3::new(0.0, 50.0, 0.0), Vec3::new(0.0, 0.0, 100.0)];
    for (avatar, at) in avatars.iter().zip(starts) {
        let mut t = game.engine.world.get_mut::<Transform3d>(*avatar).unwrap();
        t.translation = at;
    }
    let tick = config.tick_rate as f32;
    // Quatre secondes de jeu, comptées en ticks : une machine en retard n'écourte pas le trajet.
    for _ in 0..(4.0 * config.tick_rate).round() as u32 {
        thread::sleep(game.until_next_tick());
        for (entity, speed) in [(train, TRAIN), (plough, PLOUGH)] {
            let mut t = game.engine.world.get_mut::<Transform3d>(entity).unwrap();
            t.translation.x += speed / tick;
        }
        game.poll();
    }
    let gone = avatars.iter().zip(starts).map(|(avatar, at)| {
        let t = game.engine.world.get::<Transform3d>(*avatar).unwrap();
        t.translation.x - at.x
    });
    let gone: Vec<f32> = gone.collect();
    println!("trajets : {gone:?} m");
    assert!(gone[0] > 35.0 && gone[1] > 20.0, "pas emmenés : {gone:?}");
    let report = ai(&mut game, "anticheat_reports", json!({}));
    assert_eq!(report["total"], 0, "accusés à tort : {report:#}");
}

/// Un téléporteur écrit en Luau, ou l'IA qui déplace un joueur par MCP : c'est le jeu qui
/// décide, le joueur n'est accusé de rien.
#[test]
fn a_player_teleported_by_the_game_is_not_a_cheater() {
    const TELEPORTER: &str = r#"--!strict
local ticks = 0
function on_tick(_dt: number)
    ticks += 1
    if ticks % 10 == 0 then
        for _, id in world.query("Player", "Transform") do
            if entity.get(id, "Player").name == "bot_0001" then
                local t = entity.get(id, "Transform")
                t.translation[1] = if t.translation[1] > 0 then -60 else 60
                entity.set(id, "Transform", t)
            end
        end
    end
end
"#;
    let root = std::env::temp_dir().join(format!("se_teleporteur_{}", std::process::id()));
    let res = root.join("resources/teleporteur");
    std::fs::create_dir_all(res.join("server")).unwrap();
    std::fs::write(
        res.join("teleporteur.seres"),
        "version = 1\nname = \"teleporteur\"\nserver_scripts = [\"server/t.luau\"]\n",
    )
    .unwrap();
    std::fs::write(res.join("server/t.luau"), TELEPORTER).unwrap();
    let config = ServerConfig {
        bind: [127, 0, 0, 1].into(),
        port: 0,
        ..ServerConfig::default()
    };
    let setup = ServerSetup {
        resources: Some(&root.join("resources")),
        ..ServerSetup::default()
    };
    let mut game = GameServer::with_setup(&config, setup).unwrap();
    let mut mcp_config = se_mcp::McpConfig::with_client("claude-code");
    mcp_config.port = 0;
    let token = mcp_config.clients[0].token.clone();
    let tools = server::server_tool_defs();
    let server = se_mcp::McpServer::start_http_with_tools(mcp_config, tools).unwrap();
    let addr = server.addr().unwrap();
    game.mcp = Some(server::ServerMcp {
        server,
        history: se_command::CommandHistory::default(),
        run: se_mcp::RunState::default(),
        log: se_mcp::McpLog::default(),
        assets_root: root.clone(),
    });
    let ids = game.net.spawn_bots(&mut game.engine.world, 2);
    let bots: Vec<_> = ids
        .iter()
        .map(|id| game.net.viewer_info(*id).unwrap())
        .collect();
    println!("bots : {} et {}", bots[0].name, bots[1].name);
    let registry = &game.engine.registry;
    se_command::assign_ids(&mut game.engine.world, registry);
    let moved = *game
        .engine
        .world
        .get::<se_command::EntityId>(bots[1].entity)
        .unwrap();
    let hand = thread::spawn(move || {
        let mut ai = common::Ai::new(addr, token);
        for i in 0..5 {
            let x = if i % 2 == 0 { 70 } else { -70 };
            ai.call(
                "set_component",
                json!({ "id": moved.0, "name": "Transform",
                        "value": { "translation": [x, 0] } }),
            );
            thread::sleep(Duration::from_millis(600));
        }
    });
    let x = |game: &GameServer, i: usize| {
        let t = game.engine.world.get::<se_ecs::Transform>(bots[i].entity);
        t.unwrap().translation.x
    };
    let mut jumps = [0; 2];
    let mut last = [x(&game, 0), x(&game, 1)];
    let start = Instant::now();
    while !hand.is_finished() || start.elapsed() < Duration::from_secs(4) {
        assert!(start.elapsed() < Duration::from_secs(20), "trop long");
        thread::sleep(game.until_next_tick().min(Duration::from_millis(5)));
        game.poll();
        for i in 0..2 {
            let now = x(&game, i);
            jumps[i] += u32::from((now - last[i]).abs() > 40.0);
            last[i] = now;
        }
    }
    hand.join().unwrap();
    assert!(jumps[0] >= 4 && jumps[1] >= 4, "sauts : {jumps:?}");
    let report = ai(&mut game, "anticheat_reports", json!({}));
    assert_eq!(report["total"], 0, "accusés à tort : {report:#}");
    let _ = std::fs::remove_dir_all(&root);
}
