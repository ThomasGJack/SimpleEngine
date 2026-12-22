//! Phase 36 sur le vrai réseau : 100 bots parlent (outil MCP `voice_bots_talk`), deux vrais
//! clients UDP reçoivent les trames de voix avec un gain qui suit la distance (rien au-delà
//! du rayon), parlent eux-mêmes, et échangent du chat (proximité, /me, global, traduction
//! livrée par l'IA via `chat_pending_translations` / `chat_submit_translation`).
//!
//! `cargo test --release -p server --test voice_chat -- --nocapture`

#![allow(clippy::unwrap_used, clippy::type_complexity)]

use std::collections::{BTreeMap, BTreeSet};
use std::thread;
use std::time::{Duration, Instant};

use glam::Vec2;
use se_chat::{ChatKind, ChatMessage};
use se_net::{ClientOptions, ClientState, MoveInput, NetClient, ServerConfig};
use se_voice::{
    DownFrame, UpFrame, VoiceConfig, VoiceEncoder, VoiceMixer, VoiceMode, rms, tone_frame,
};
use serde_json::{Map, Value, json};
use server::GameServer;
use server::mcp::call;
use server::server_tool_defs;

fn tool(game: &mut GameServer, name: &str, args: Value) -> Value {
    let args: Map<String, Value> = args.as_object().cloned().unwrap_or_default();
    let (content, _) = call(game, name, &args).unwrap_or_else(|e| panic!("{name} : {e}"));
    match &content[0] {
        se_mcp::ToolContent::Json(v) => v.clone(),
        other => panic!("{name} : réponse inattendue {other:?}"),
    }
}

struct Player {
    client: NetClient,
    chat: Vec<ChatMessage>,
    frames: Vec<(DownFrame, f32)>,
    mixer: VoiceMixer,
    mixed_rms: Vec<f32>,
    voice_bytes: usize,
}

impl Player {
    fn new(addr: std::net::SocketAddr, name: &str) -> Self {
        Self {
            client: NetClient::connect(ClientOptions::new(addr, name)).unwrap(),
            chat: Vec::new(),
            frames: Vec::new(),
            mixer: VoiceMixer::new(),
            mixed_rms: Vec::new(),
            voice_bytes: 0,
        }
    }

    fn position_of(&self, id: u32) -> Option<Vec2> {
        self.client
            .display_transform(id)
            .map(|t| Vec2::new(t.translation.x, t.translation.y))
    }

    fn pump(&mut self, dt: Duration) {
        self.client.update(dt, MoveInput::default());
        for m in self.client.drain_chat() {
            self.chat.push(ChatMessage::from_json(&m).unwrap());
        }
        let me = self.client.player().and_then(|p| self.position_of(p));
        for bytes in self.client.drain_voice() {
            self.voice_bytes += bytes.len() + 1;
            let frame = DownFrame::decode(&bytes).unwrap();
            let distance = match (me, self.position_of(frame.speaker)) {
                (Some(a), Some(b)) => a.distance(b),
                _ => f32::NAN,
            };
            self.mixer.push(&frame).unwrap();
            self.frames.push((frame, distance));
        }
        let n = self.mixer.buffered();
        if n > 0 {
            self.mixed_rms.push(rms(&self.mixer.mix(n)));
        }
    }
}

#[test]
fn hundred_bots_talk_over_udp_and_chat_works() {
    let assets = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let mut config = ServerConfig::load(assets.join("server.seserver")).unwrap();
    config.bind = [127, 0, 0, 1].into();
    config.port = 0;
    config.bot_area = Vec2::new(35.0, 35.0);
    let mut game = GameServer::new(&config).unwrap();
    let names: Vec<&str> = server_tool_defs().iter().map(|d| d.name).collect();
    for t in [
        "chat_send",
        "chat_history",
        "set_chat_filter",
        "chat_pending_translations",
        "chat_submit_translation",
        "voice_stats",
        "voice_codec_check",
        "voice_bots_talk",
        "set_voice_range",
    ] {
        assert!(names.contains(&t), "outil {t} absent");
    }
    let addr = game.net.local_addr().unwrap();
    let mut alice = Player::new(addr, "Alice");
    let mut bob = Player::new(addr, "Bob");

    let mut last = Instant::now();
    let mut run = |game: &mut GameServer,
                   alice: &mut Player,
                   bob: &mut Player,
                   secs: f32,
                   mut each: Box<dyn FnMut(&mut Player, u64) + '_>| {
        let end = Instant::now() + Duration::from_secs_f32(secs);
        let mut seq = 0u64;
        let mut next_voice = Instant::now();
        while Instant::now() < end {
            game.poll();
            let now = Instant::now();
            let dt = now - last;
            last = now;
            alice.pump(dt);
            bob.pump(dt);
            while now >= next_voice {
                each(alice, seq);
                seq += 1;
                next_voice += Duration::from_millis(20);
            }
            thread::sleep(game.until_next_tick().min(Duration::from_millis(1)));
        }
    };
    run(&mut game, &mut alice, &mut bob, 1.5, Box::new(|_, _| {}));
    assert_eq!(alice.client.state(), &ClientState::Connected);
    assert_eq!(bob.client.state(), &ClientState::Connected);

    // --- Chat ---
    tool(&mut game, "set_chat_filter", json!({ "words": ["zut"] }));
    bob.client.send_chat("/lang en");
    // Deux clients = deux flux UDP indépendants : on laisse la langue de Bob s'appliquer
    // avant d'écrire, sinon le message d'Alice peut passer en premier (pas de traduction).
    run(&mut game, &mut alice, &mut bob, 0.3, Box::new(|_, _| {}));
    alice.client.send_chat("bonjour Bob, zut !");
    alice.client.send_chat("/me salue de la main");
    alice.client.send_chat("/g annonce globale");
    run(&mut game, &mut alice, &mut bob, 0.6, Box::new(|_, _| {}));
    let jobs = tool(&mut game, "chat_pending_translations", json!({}));
    let jobs = jobs["jobs"].as_array().unwrap().clone();
    assert!(!jobs.is_empty(), "aucune traduction en attente");
    for job in &jobs {
        assert_eq!(job["to_language"], "en");
        let text = format!("(en) {}", job["text"].as_str().unwrap());
        tool(
            &mut game,
            "chat_submit_translation",
            json!({ "job": job["job"], "text": text }),
        );
    }
    tool(
        &mut game,
        "chat_send",
        json!({ "text": "le serveur vous salue" }),
    );
    run(&mut game, &mut alice, &mut bob, 0.6, Box::new(|_, _| {}));
    let lines: Vec<String> = bob.chat.iter().map(ChatMessage::display).collect();
    println!("chat reçu par Bob : {lines:#?}");
    assert!(
        lines
            .iter()
            .any(|l| l == "[Proximité] Alice : bonjour Bob, *** !"),
        "{lines:?}"
    );
    assert!(
        lines.iter().any(|l| l == "* Alice salue de la main"),
        "{lines:?}"
    );
    assert!(
        lines
            .iter()
            .any(|l| l == "[Global] Alice : annonce globale"),
        "{lines:?}"
    );
    assert!(
        lines.iter().any(|l| l.starts_with("[en] Alice : (en)")),
        "{lines:?}"
    );
    assert!(
        lines.iter().any(|l| l == "[Global] le serveur vous salue"),
        "{lines:?}"
    );
    assert!(alice.chat.iter().all(|m| m.kind != ChatKind::Translation));
    let me = bob.chat.iter().find(|m| m.kind == ChatKind::Me).unwrap();
    assert_eq!(me.bubble_text().as_deref(), Some("* salue de la main *"));
    let history = tool(&mut game, "chat_history", json!({ "n": 10 }));
    assert!(history["messages"].as_array().unwrap().len() >= 4);

    // --- Voix : 100 bots parlent en même temps ---
    let spawned = tool(&mut game, "spawn_bots", json!({ "n": 100 }));
    assert_eq!(spawned["bots"], 100);
    tool(&mut game, "set_voice_range", json!({ "max_streams": 16 }));
    let talking = tool(&mut game, "voice_bots_talk", json!({}));
    assert_eq!(talking["talking"], 100);
    let mut mouth = VoiceEncoder::new().unwrap();
    // Alice parle aussi (sinus 440 Hz), Bob l'entend de près.
    run(
        &mut game,
        &mut alice,
        &mut bob,
        3.0,
        Box::new(move |p: &mut Player, seq| {
            let up = UpFrame {
                seq: seq as u16,
                flags: 0,
                audio: mouth.encode(&tone_frame(440.0, 0.4, seq)).unwrap(),
            };
            p.client.send_voice(&up.encode());
        }),
    );
    let stats = tool(&mut game, "voice_stats", json!({}));
    println!("voice_stats : {stats:#}");
    let config = VoiceConfig {
        max_streams_per_listener: 16,
        ..VoiceConfig::default()
    };
    let alice_id = alice.client.player().unwrap();
    for (name, p) in [("Alice", &alice), ("Bob", &bob)] {
        let speakers: BTreeSet<u32> = p.frames.iter().map(|(f, _)| f.speaker).collect();
        // Gain moyen par tranche de 5 m, distance vue par le client (interpolée).
        let mut buckets: BTreeMap<u32, (f32, u32)> = BTreeMap::new();
        let mut worst: f32 = 0.0;
        for (frame, d) in &p.frames {
            assert_eq!(frame.mode, VoiceMode::Proximity);
            if d.is_nan() {
                continue;
            }
            assert!(
                *d < config.proximity_radius + 3.0,
                "{name} entend {} à {d} m",
                frame.speaker
            );
            let expected = config.gain_at(*d);
            worst = worst.max((frame.gain_f32() - expected).abs());
            let b = buckets.entry((*d / 5.0) as u32).or_default();
            b.0 += frame.gain_f32();
            b.1 += 1;
        }
        let secs = 3.0;
        println!(
            "{name} : {} trames de {} orateurs, {:.1} Ko/s de voix reçus, écart max gain/distance {worst:.3}, niveau mixé moyen {:.3}",
            p.frames.len(),
            speakers.len(),
            p.voice_bytes as f32 / secs / 1000.0,
            p.mixed_rms.iter().sum::<f32>() / p.mixed_rms.len().max(1) as f32,
        );
        for (b, (sum, n)) in &buckets {
            println!(
                "  {:>2}–{:>2} m : gain moyen {:.3} ({n} trames)",
                b * 5,
                b * 5 + 5,
                sum / *n as f32
            );
        }
        assert!(p.frames.len() > 100, "{name} n'entend rien");
        assert!(
            worst < 0.25,
            "{name} : gain incohérent avec la distance ({worst})"
        );
        let means: Vec<f32> = buckets.values().map(|(s, n)| s / *n as f32).collect();
        for w in means.windows(2) {
            assert!(
                w[1] <= w[0] + 0.05,
                "{name} : le gain ne baisse pas avec la distance : {means:?}"
            );
        }
    }
    // Bob, à côté d'Alice, l'entend presque à pleine voix.
    let from_alice: Vec<f32> = bob
        .frames
        .iter()
        .filter(|(f, _)| f.speaker == alice_id)
        .map(|(f, _)| f.gain_f32())
        .collect();
    assert!(!from_alice.is_empty(), "Bob n'entend pas Alice");
    assert!(from_alice.iter().all(|g| *g > 0.5), "{from_alice:?}");
    let router = &stats["router"];
    assert!(router["speakers"].as_u64().unwrap() >= 100, "{stats}");
    // Budget du tick (50 ms à 20 Hz) : 20 ms en release ; en debug, un pic isolé dépasse
    // parfois 20 ms (moyenne ≈ 10 ms), d'où 50 ms. Sur un runner de CI (variable `CI`), le
    // pic mesuré a atteint 53 et 74 ms quand la machine servait aussi à autre chose : on
    // tolère 100 ms pour le pic, et la moyenne du routage reste vérifiée juste après.
    let budget_us = if !cfg!(debug_assertions) {
        20_000.0
    } else if std::env::var_os("CI").is_some() {
        100_000.0
    } else {
        50_000.0
    };
    assert!(
        stats["social_tick_us_max"].as_f64().unwrap() < budget_us,
        "{stats}"
    );
    // La moyenne, elle, ne dépend pas d'un pic : 2,4 à 5,5 ms mesurés sur les runners.
    assert!(
        router["route_us_avg"].as_f64().unwrap() < 20_000.0,
        "{stats}"
    );
}

#[test]
fn shipped_chat_and_voice_files_load() {
    let assets = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let mut social = server::social::Social::new(20.0);
    social.load_files(&assets).unwrap();
    assert_eq!(social.voice.config(), &VoiceConfig::default());
    assert_eq!(social.chat.config(), &se_chat::ChatConfig::default());
}

/// Un appel sonne d'abord : le micro ne passe que si l'autre décroche.
#[test]
fn a_call_opens_only_when_the_other_player_answers() {
    let mut config = ServerConfig {
        port: 0,
        ..ServerConfig::default()
    };
    config.bind = [127, 0, 0, 1].into();
    let mut game = GameServer::new(&config).unwrap();
    let addr = game.net.local_addr().unwrap();
    let mut alice = Player::new(addr, "Alice");
    let mut bob = Player::new(addr, "Bob");
    let run = |game: &mut GameServer, players: [&mut Player; 2], secs: f32| {
        let [alice, bob] = players;
        let end = Instant::now() + Duration::from_secs_f32(secs);
        while Instant::now() < end {
            game.poll();
            alice.pump(Duration::from_millis(5));
            bob.pump(Duration::from_millis(5));
            thread::sleep(Duration::from_millis(5));
        }
    };
    let end = Instant::now() + Duration::from_secs(10);
    while alice.client.player().is_none() || bob.client.player().is_none() {
        assert!(Instant::now() < end, "connexion trop longue");
        run(&mut game, [&mut alice, &mut bob], 0.1);
    }
    let (a, b) = (alice.client.player().unwrap(), bob.client.player().unwrap());
    let line = |game: &GameServer, id| game.social.voice.member(id).and_then(|m| m.phone);
    let heard = |p: &Player, text: &str| p.chat.iter().any(|m| m.text.contains(text));

    alice.client.send_chat("/call Bob");
    run(&mut game, [&mut alice, &mut bob], 0.5);
    assert_eq!((line(&game, a), line(&game, b)), (None, None));
    assert!(heard(&bob, "Alice t'appelle"), "{:?}", bob.chat);

    bob.client.send_chat("/hangup");
    run(&mut game, [&mut alice, &mut bob], 0.5);
    assert!(heard(&alice, "appel refusé"), "{:?}", alice.chat);

    // Refusé : le rappel de Bob sonne chez Alice au lieu d'ouvrir la ligne.
    bob.client.send_chat("/call Alice");
    run(&mut game, [&mut alice, &mut bob], 0.5);
    assert_eq!(line(&game, a), None);
    alice.client.send_chat("/call Bob");
    run(&mut game, [&mut alice, &mut bob], 0.5);
    assert_eq!((line(&game, a), line(&game, b)), (Some(b), Some(a)));

    alice.client.send_chat("/hangup");
    run(&mut game, [&mut alice, &mut bob], 0.5);
    assert_eq!((line(&game, a), line(&game, b)), (None, None));
    assert!(heard(&bob, "l'autre a raccroché"));
}
