//! **Validation phase 32** : « 50 personnages différents générés par l'IA et sauvegardés ».
//!
//! Un client MCP passe par le vrai serveur HTTP (127.0.0.1, jeton) et, **uniquement par des
//! outils MCP**, liste les pièces, génère 50 personnages (hasard + retouches), les
//! sauvegarde en `.secharacter`, les relit (aperçu depuis le fichier) et assemble la planche
//! des 50 aperçus. Le moteur tourne sur ce fil avec le vrai rendu GPU (lavapipe suffit).
//!
//! `SE_SHOT_DIR=dossier` écrit `phase32_50_personnages.png`. Sans GPU : aperçus ignorés,
//! sauf avec `SE_REQUIRE_GPU=1`.

#![allow(clippy::unwrap_used)]

use std::collections::HashSet;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::PathBuf;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use base64::Engine as _;
use se_character::Character;
use se_command::CommandHistory;
use se_core::Engine;
use se_mcp::{McpConfig, McpLog, McpServer, RunState, ToolContext, handle_request};
use se_render::ImageData;
use serde_json::{Value, json};

/// Requête HTTP/1.1 minimale ; renvoie (statut, en-tête de session, messages JSON-RPC).
fn post(
    addr: SocketAddr,
    token: Option<&str>,
    session: Option<&str>,
    body: &Value,
) -> (u16, Option<String>, Vec<Value>) {
    let body = body.to_string();
    let mut stream = TcpStream::connect(addr).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(30)))
        .unwrap();
    let mut head = format!(
        "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nContent-Type: application/json\r\n\
         Accept: application/json, text/event-stream\r\nConnection: close\r\nContent-Length: {}\r\n",
        addr.port(),
        body.len()
    );
    if let Some(t) = token {
        head.push_str(&format!("Authorization: Bearer {t}\r\n"));
    }
    if let Some(s) = session {
        head.push_str(&format!("Mcp-Session-Id: {s}\r\n"));
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes()).unwrap();
    stream.write_all(body.as_bytes()).unwrap();
    let mut raw = Vec::new();
    // Les réponses SSE restent ouvertes : on lit jusqu'au premier message complet.
    let mut buf = [0u8; 8192];
    loop {
        match stream.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => raw.extend_from_slice(&buf[..n]),
        }
        let text = String::from_utf8_lossy(&raw);
        if text.contains("\"jsonrpc\"") && text.ends_with("\n\n") {
            break;
        }
        if (text.starts_with("HTTP/1.1 202") || text.starts_with("HTTP/1.1 401"))
            && text.contains("\r\n\r\n")
            && !text.contains("chunked")
        {
            break;
        }
    }
    let text = String::from_utf8_lossy(&raw).into_owned();
    let status: u16 = text[9..12].parse().unwrap();
    let session_id = text.lines().find_map(|l| {
        l.to_ascii_lowercase()
            .starts_with("mcp-session-id:")
            .then(|| l[15..].trim().to_owned())
    });
    let messages = text
        .lines()
        .filter_map(|l| l.strip_prefix("data:"))
        .filter_map(|d| serde_json::from_str(d.trim()).ok())
        .collect();
    (status, session_id, messages)
}

struct Client {
    addr: SocketAddr,
    token: String,
    session: Option<String>,
    next_id: u64,
}

impl Client {
    fn new(addr: SocketAddr, token: &str) -> Self {
        let mut c = Self {
            addr,
            token: token.to_owned(),
            session: None,
            next_id: 1,
        };
        let (status, session, msgs) = post(
            addr,
            Some(token),
            None,
            &json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {
                "protocolVersion": "2025-06-18", "capabilities": {},
                "clientInfo": {"name": "test", "version": "1"}}}),
        );
        assert_eq!(status, 200, "{msgs:?}");
        assert_eq!(msgs[0]["result"]["serverInfo"]["name"], "simpleengine");
        c.session = session;
        post(
            addr,
            Some(token),
            c.session.as_deref(),
            &json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
        );
        c
    }

    fn call(&mut self, tool: &str, args: Value) -> Value {
        self.next_id += 1;
        let (_, _, msgs) = post(
            self.addr,
            Some(&self.token),
            self.session.as_deref(),
            &json!({"jsonrpc": "2.0", "id": self.next_id, "method": "tools/call",
                    "params": {"name": tool, "arguments": args}}),
        );
        msgs.into_iter().find(|m| m["id"] == self.next_id).unwrap()["result"].clone()
    }
}

fn text(result: &Value) -> String {
    result["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| c["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

fn ok(result: Value) -> Value {
    assert_eq!(result["isError"], json!(false), "{result}");
    result
}

const TILE: (u32, u32) = (160, 240);
const COUNT: usize = 50;

/// Fil de l'IA : uniquement des appels d'outils MCP. Renvoie les aperçus PNG (s'il y a un GPU).
fn ai_session(addr: SocketAddr, token: &str) -> Vec<Vec<u8>> {
    let mut ai = Client::new(addr, token);
    let parts: Value =
        serde_json::from_str(&text(&ok(ai.call("character_list_parts", json!({}))))).unwrap();
    let hats: Vec<String> = parts["slots"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["slot"] == "chapeau")
        .unwrap()["parts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["id"].as_str().unwrap().to_owned())
        .collect();
    assert!(!hats.is_empty());
    for i in 0..COUNT {
        let position = [(i % 10) as f64 * 1.2, 0.0, (i / 10) as f64 * -1.5];
        let created = ok(ai.call(
            "character_create",
            json!({"seed": 1000 + i, "position": position, "animation": "repos"}),
        ));
        let id = serde_json::from_str::<Value>(&text(&created)).unwrap()["id"]
            .as_u64()
            .unwrap();
        // Retouches comme le ferait une IA : un chapeau sur un sur trois, un sourire, un nom.
        let mut changes = json!({"name": format!("PNJ {:02}", i + 1), "morphs": {"sourire": 0.7}});
        if i % 3 == 0 {
            changes["parts"] = json!({"chapeau": hats[i % hats.len()]});
            changes["colors"] =
                json!({"chapeau": format!("#{:02x}40{:02x}", 40 + i * 4, 200 - i * 3)});
        }
        ok(ai.call("character_set", json!({"id": id, "changes": changes})));
        if i % 10 == 9 {
            ok(ai.call(
                "character_randomize",
                json!({"id": id, "seed": 77 + i, "keep": ["name", "corps", "tete"]}),
            ));
        }
        let path = format!("generes/pnj_{:02}.secharacter", i + 1);
        ok(ai.call("character_save", json!({"id": id, "path": path})));
    }
    // Écraser sans confirmation est refusé.
    let again = ai.call(
        "character_save",
        json!({"id": 1, "path": "generes/pnj_01.secharacter"}),
    );
    assert!(text(&again).contains("confirmation requise"), "{again}");
    // Erreur lisible : pièce inconnue.
    let bad = ai.call(
        "character_set",
        json!({"id": 1, "changes": {"parts": {"cheveux": "crete"}}}),
    );
    assert_eq!(bad["isError"], json!(true));
    assert!(text(&bad).contains("cheveux_longs"), "{bad}");
    // Relecture : aperçu de chaque fichier sauvegardé.
    let mut previews = Vec::new();
    for i in 0..COUNT {
        let r = ai.call(
            "character_preview",
            json!({"path": format!("generes/pnj_{:02}.secharacter", i + 1), "width": TILE.0, "height": TILE.1}),
        );
        if r["isError"] == json!(true) {
            let msg = text(&r);
            assert!(
                std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1"),
                "GPU requis : {msg}"
            );
            eprintln!("aperçus ignorés (pas de GPU) : {msg}");
            break;
        }
        let data = r["content"][0]["data"].as_str().unwrap();
        previews.push(
            base64::engine::general_purpose::STANDARD
                .decode(data)
                .unwrap(),
        );
    }
    previews
}

#[test]
fn ai_generates_and_saves_50_distinct_characters() {
    let repo_assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    // Dossier d'assets temporaire : pièces réelles (lien), personnages écrits à côté.
    let assets = std::env::temp_dir().join(format!("se_phase32_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&assets);
    std::fs::create_dir_all(&assets).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(repo_assets.join("characters"), assets.join("characters")).unwrap();
    #[cfg(not(unix))]
    copy_dir(&repo_assets.join("characters"), &assets.join("characters"));

    let mut config = McpConfig::with_client("claude-code");
    config.port = 0;
    let token = config.clients[0].token.clone();
    let server = McpServer::start_http(config).unwrap();
    let addr = server.addr().unwrap();
    let (done_tx, done_rx) = mpsc::channel();
    let ai = thread::spawn(move || {
        let previews = ai_session(addr, &token);
        done_tx.send(()).unwrap();
        previews
    });

    let mut engine = Engine::new(20.0).unwrap();
    se_character::install_character(&mut engine).unwrap();
    client::character_view::install_preview(&mut engine.world, assets.clone());
    let mut history = CommandHistory::default();
    let mut run = RunState::default();
    let mut log = McpLog::default();
    let start = Instant::now();
    while done_rx.try_recv().is_err() {
        assert!(start.elapsed() < Duration::from_secs(900), "délai dépassé");
        while let Ok(request) = server.requests.try_recv() {
            let mut ctx = ToolContext {
                engine: &mut engine,
                history: &mut history,
                run: &mut run,
                log: &mut log,
                assets_root: &assets,
                screenshot: None,
                asset_server: None,
            };
            handle_request(&mut ctx, request);
        }
        thread::sleep(Duration::from_millis(1));
    }
    let previews = ai.join().unwrap();

    // 50 fichiers sauvegardés, relus, valides et tous différents.
    let catalog = se_character::Catalog::load(&assets).unwrap();
    let mut distinct = HashSet::new();
    for i in 0..COUNT {
        let path = assets.join(format!("generes/pnj_{:02}.secharacter", i + 1));
        let character = Character::from_file(&path).unwrap();
        character.validate(&catalog).unwrap();
        assert_eq!(character.version, se_character::CHARACTER_VERSION);
        assert!(character.name.starts_with("PNJ "));
        let mut key = character.clone();
        key.name.clear();
        distinct.insert(key.to_pretty_json());
    }
    assert_eq!(distinct.len(), COUNT, "personnages en double");
    // Tout est passé par les commandes : annulable et journalisé.
    assert!(
        log.entries()
            .filter(|e| e.tool == "character_save" && e.result.is_ok())
            .count()
            == COUNT
    );
    assert!(history.next_undo_source().is_some());

    if previews.len() == COUNT {
        let (cols, rows) = (10u32, 5u32);
        let (w, h) = TILE;
        let mut board = vec![0u8; (w * cols * h * rows * 4) as usize];
        let mut tiles_differ = HashSet::new();
        for (k, png) in previews.iter().enumerate() {
            let tile = ImageData::from_png_bytes(png, "aperçu").unwrap();
            assert_eq!((tile.width(), tile.height()), (w, h));
            // L'aperçu n'est pas vide : le personnage couvre une bonne part de l'image.
            let background = tile.pixel(0, 0).unwrap();
            let covered = tile
                .rgba()
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|p| p.iter().zip(background).any(|(a, b)| a.abs_diff(b) > 12))
                .count();
            assert!(
                covered > (w * h / 12) as usize,
                "aperçu {k} presque vide ({covered} px)"
            );
            tiles_differ.insert(tile.rgba().to_vec());
            let (cx, cy) = (k as u32 % cols, k as u32 / cols);
            for y in 0..h {
                let src = (y * w * 4) as usize;
                let dst = (((cy * h + y) * w * cols + cx * w) * 4) as usize;
                board[dst..dst + (w * 4) as usize]
                    .copy_from_slice(&tile.rgba()[src..src + (w * 4) as usize]);
            }
        }
        assert_eq!(tiles_differ.len(), COUNT, "aperçus identiques");
        if let Ok(dir) = std::env::var("SE_SHOT_DIR") {
            std::fs::create_dir_all(&dir).unwrap();
            let image = ImageData::from_rgba(w * cols, h * rows, board).unwrap();
            std::fs::write(
                PathBuf::from(dir).join("phase32_50_personnages.png"),
                image.to_png().unwrap(),
            )
            .unwrap();
        }
    }
    let _ = std::fs::remove_dir_all(&assets);
}

#[cfg(not(unix))]
fn copy_dir(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}
