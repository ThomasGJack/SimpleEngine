//! Validation phase 59 : « une cinématique de 30 s créée par l'IA et exportée en vidéo ».
//!
//! Une IA, uniquement par les outils MCP sur un vrai serveur HTTP (127.0.0.1, jeton), charge
//! le village 3D, crée une cinématique de 30 s (survol de la caméra, soleil qui tourne,
//! événements), vérifie un aperçu puis l'exporte en vidéo AVI MJPEG. Rendu GPU réel
//! (matériel ou logiciel) par `client::capture::Capturer`.
//!
//! Sans GPU : ignoré, sauf si `SE_REQUIRE_GPU=1`. `SE_SHOT_DIR=dossier` y copie l'aperçu
//! et la vidéo.

#![allow(clippy::unwrap_used)]

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use client::capture::Capturer;
use se_command::{CommandHistory, world_snapshot};
use se_core::Engine;
use se_mcp::{
    McpConfig, McpLog, McpServer, RunState, ScreenshotRequest, ToolContext, handle_request,
};
use se_render::TextureFilter;
use serde_json::{Value, json};

const SECONDS: f64 = 30.0;
const FPS: u32 = 12;

fn post(
    addr: SocketAddr,
    token: &str,
    session: Option<&str>,
    body: &Value,
) -> (Option<String>, Vec<Value>) {
    let body = body.to_string();
    let mut stream = TcpStream::connect(addr).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(900)))
        .unwrap();
    let mut head = format!(
        "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nContent-Type: application/json\r\n\
         Accept: application/json, text/event-stream\r\nConnection: close\r\nContent-Length: {}\r\n\
         Authorization: Bearer {token}\r\n",
        addr.port(),
        body.len()
    );
    if let Some(s) = session {
        head.push_str(&format!("Mcp-Session-Id: {s}\r\n"));
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes()).unwrap();
    stream.write_all(body.as_bytes()).unwrap();
    let mut raw = Vec::new();
    let mut buf = [0u8; 65536];
    loop {
        match stream.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => raw.extend_from_slice(&buf[..n]),
        }
        let text = String::from_utf8_lossy(&raw);
        if text.contains("\"jsonrpc\"") && text.ends_with("\n\n") {
            break;
        }
        if text.starts_with("HTTP/1.1 202")
            && text.contains("\r\n\r\n")
            && !text.contains("chunked")
        {
            break;
        }
    }
    let text = String::from_utf8_lossy(&raw).into_owned();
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
    (session_id, messages)
}

struct Ai {
    addr: SocketAddr,
    token: String,
    session: Option<String>,
    next_id: u64,
}

impl Ai {
    fn connect(addr: SocketAddr, token: &str) -> Self {
        let (session, msgs) = post(
            addr,
            token,
            None,
            &json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {
                "protocolVersion": "2025-06-18", "capabilities": {},
                "clientInfo": {"name": "ia-cineaste", "version": "1"}}}),
        );
        assert_eq!(msgs[0]["result"]["serverInfo"]["name"], "simpleengine");
        post(
            addr,
            token,
            session.as_deref(),
            &json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
        );
        Self {
            addr,
            token: token.to_owned(),
            session,
            next_id: 1,
        }
    }

    /// Appelle un outil ; `Err(texte)` si l'outil renvoie une erreur.
    fn call(&mut self, tool: &str, args: Value) -> Result<Value, String> {
        self.next_id += 1;
        let (_, msgs) = post(
            self.addr,
            &self.token,
            self.session.as_deref(),
            &json!({"jsonrpc": "2.0", "id": self.next_id, "method": "tools/call",
                    "params": {"name": tool, "arguments": args}}),
        );
        let result = msgs.into_iter().find(|m| m["id"] == self.next_id).unwrap()["result"].clone();
        if result["isError"] == json!(true) {
            Err(result["content"][0]["text"]
                .as_str()
                .unwrap_or_default()
                .to_owned())
        } else {
            Ok(result)
        }
    }
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            // Sous-dossiers (ex. `models/building` de la phase 29) copiés aussi.
            copy_dir(&path, &to.join(entry.file_name()));
        } else {
            std::fs::copy(&path, to.join(entry.file_name())).unwrap();
        }
    }
}

/// Clés d'un survol circulaire du village, une toutes les 2,5 s.
fn orbit_keys() -> Vec<Value> {
    let mut keys = Vec::new();
    let steps = 12;
    for i in 0..=steps {
        let t = SECONDS * f64::from(i) / f64::from(steps);
        let angle = std::f64::consts::TAU * f64::from(i) / f64::from(steps) + 0.7;
        let radius = 17.0 - 5.0 * (f64::from(i) / f64::from(steps));
        let height = 9.0 - 4.0 * (std::f64::consts::PI * f64::from(i) / f64::from(steps)).sin();
        keys.push(json!({
            "target": "camera", "component": "Transform3d", "field": "translation",
            "t": t, "value": [radius * angle.cos(), height, radius * angle.sin()],
            "ease": if i == 0 { "ease_in" } else { "linear" }
        }));
    }
    keys
}

#[test]
fn ai_creates_a_30_second_cinematic_and_exports_it_as_video() {
    let dir = std::env::temp_dir().join(format!("se_cine_video_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let repo_assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    copy_dir(&repo_assets.join("models"), &dir.join("models"));
    copy_dir(&repo_assets.join("scenes"), &dir.join("scenes"));

    let mut config = McpConfig::with_client("ia-cineaste");
    config.port = 0;
    let token = config.clients[0].token.clone();
    let server = McpServer::start_http(config).unwrap();
    let addr = server.addr().unwrap();

    let (done_tx, done_rx) = mpsc::channel::<Result<Value, String>>();
    let ai = thread::spawn(move || {
        let mut ai = Ai::connect(addr, &token);
        let mut run = || -> Result<Value, String> {
            ai.call("load_scene", json!({"path": "scenes/village3d.sescene"}))?;
            ai.call(
                "cine_create",
                json!({"path": "cine/survol.secine", "duration": SECONDS, "fps": FPS, "name": "Survol du village"}),
            )?;
            let mut keys = orbit_keys();
            keys.extend([
                json!({"target": "camera", "component": "Camera3d", "field": "target", "t": 0, "value": [0, 0.8, 0]}),
                json!({"target": "camera", "component": "Camera3d", "field": "target", "t": 30, "value": [1.5, 0.5, -1], "ease": "smoothstep"}),
                json!({"target": "camera", "component": "Camera3d", "field": "fov", "t": 0, "value": 50}),
                json!({"target": "camera", "component": "Camera3d", "field": "fov", "t": 30, "value": 38, "ease": "ease_in_out"}),
                json!({"target": "soleil", "component": "DirectionalLight", "field": "direction", "t": 0, "value": [-0.45, -1.0, -0.35]}),
                json!({"target": "soleil", "component": "DirectionalLight", "field": "direction", "t": 30, "value": [0.7, -0.45, 0.25], "ease": "smoothstep"}),
                json!({"event": "Titre : Le village", "t": 0.5}),
                json!({"event": "La caméra descend vers la place", "t": 15}),
                json!({"event": "Fondu de fin", "t": 29}),
            ]);
            ai.call(
                "cine_add_key",
                json!({"path": "cine/survol.secine", "keys": keys}),
            )?;
            let info = ai.call("cine_list", json!({"path": "cine/survol.secine"}))?;
            let shot = ai.call(
                "cine_preview",
                json!({"path": "cine/survol.secine", "t": 15, "width": 480, "height": 270}),
            );
            let preview = match shot {
                Ok(r) => r["content"][0]["data"].as_str().unwrap().to_owned(),
                Err(e)
                    if std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1")
                        && e.contains("capture impossible") =>
                {
                    return Ok(json!({"skipped": e}));
                }
                Err(e) => return Err(e),
            };
            let export = ai.call(
                "cine_export_video",
                json!({"path": "cine/survol.secine", "output": "videos/survol.avi",
                       "width": 320, "height": 180, "quality": 80, "vignette": 0.35, "contrast": 1.05}),
            )?;
            let photo = ai.call("photo_capture", json!({"width": 480, "height": 270, "eye": [10, 6, 10], "look_at": [0, 0.5, 0], "monochrome": true, "vignette": 0.5}))?;
            Ok(
                json!({"info": info, "export": export, "preview": preview, "photo": photo["content"][0]["data"]}),
            )
        };
        done_tx.send(run()).unwrap();
    });

    let mut engine = Engine::new(20.0).unwrap();
    let mut history = CommandHistory::default();
    let mut run = RunState::default();
    let mut log = McpLog::default();
    let mut capturer = Capturer::new(dir.clone(), TextureFilter::Linear);
    let start = Instant::now();
    let outcome = loop {
        if let Ok(outcome) = done_rx.try_recv() {
            break outcome;
        }
        assert!(start.elapsed() < Duration::from_secs(1200), "délai dépassé");
        while let Ok(request) = server.requests.try_recv() {
            let mut capture =
                |engine: &mut Engine, req: &ScreenshotRequest| capturer.capture(engine, req);
            let mut ctx = ToolContext {
                engine: &mut engine,
                history: &mut history,
                run: &mut run,
                log: &mut log,
                assets_root: &dir,
                screenshot: Some(&mut capture),
                asset_server: None,
            };
            handle_request(&mut ctx, request);
        }
        thread::sleep(Duration::from_millis(2));
    };
    ai.join().unwrap();
    let outcome = outcome.unwrap();
    if let Some(reason) = outcome.get("skipped") {
        eprintln!("test GPU ignoré : {reason}");
        return;
    }

    // Le fichier est une vraie vidéo AVI MJPEG de 30 s.
    let avi = std::fs::read(dir.join("videos/survol.avi")).unwrap();
    let info = se_cine::inspect_avi(&avi).unwrap();
    assert_eq!(info.codec, "MJPG");
    assert_eq!((info.width, info.height, info.fps), (320, 180, FPS));
    let expected = (SECONDS * f64::from(FPS)) as u32;
    assert_eq!(info.frames, expected, "{info:?}");
    assert_eq!(info.declared_frames, expected);
    assert_eq!(info.index_entries, expected);
    let export_text = outcome["export"]["content"][0]["text"].as_str().unwrap();
    let export: Value = serde_json::from_str(export_text).unwrap();
    assert_eq!(export["frames"], json!(expected));
    assert_eq!(export["events"].as_array().unwrap().len(), 3, "{export}");
    eprintln!("export : {export}");

    // La cinématique n'a pas modifié durablement le monde : caméra d'origine.
    let snap = world_snapshot(&mut engine.world, &engine.registry).unwrap();
    let camera = snap
        .values()
        .find(|c| c.get("Name") == Some(&json!("camera")))
        .unwrap();
    assert_eq!(
        camera["Transform3d"]["translation"],
        json!([11.0, 7.5, 13.0])
    );
    // Le .secine et la vidéo sont dans le journal IA, et annulables.
    assert!(
        log.entries()
            .any(|e| e.tool == "cine_export_video" && e.result.is_ok())
    );
    assert!(history.undo_len() >= 3);

    // Les images changent au fil de la vidéo (la caméra bouge vraiment).
    let jpegs = jpeg_frames(&avi);
    assert_eq!(jpegs.len(), expected as usize);
    assert_ne!(jpegs[0], jpegs[jpegs.len() / 2]);

    if let Ok(shots) = std::env::var("SE_SHOT_DIR") {
        let shots = PathBuf::from(shots);
        std::fs::create_dir_all(&shots).unwrap();
        std::fs::copy(
            dir.join("videos/survol.avi"),
            shots.join("phase59_survol.avi"),
        )
        .unwrap();
        if dir.join("videos/survol.mp4").exists() {
            std::fs::copy(
                dir.join("videos/survol.mp4"),
                shots.join("phase59_survol.mp4"),
            )
            .unwrap();
        }
        std::fs::copy(
            dir.join("cine/survol.secine"),
            shots.join("phase59_survol.secine"),
        )
        .unwrap();
        use base64::Engine as _;
        for (key, name) in [
            ("preview", "phase59_apercu_15s.png"),
            ("photo", "phase59_mode_photo.png"),
        ] {
            if let Some(b64) = outcome[key].as_str() {
                let png = base64::engine::general_purpose::STANDARD
                    .decode(b64)
                    .unwrap();
                std::fs::write(shots.join(name), png).unwrap();
            }
        }
        for (i, jpeg) in [0, jpegs.len() / 3, 2 * jpegs.len() / 3, jpegs.len() - 1]
            .iter()
            .enumerate()
        {
            std::fs::write(shots.join(format!("phase59_image_{i}.jpg")), &jpegs[*jpeg]).unwrap();
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Images JPEG (`00dc`) d'un AVI, dans l'ordre.
fn jpeg_frames(avi: &[u8]) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let mut at = 12;
    let mut stack = vec![avi.len()];
    while let Some(&end) = stack.last() {
        if at + 8 > end {
            stack.pop();
            if stack.is_empty() {
                break;
            }
            continue;
        }
        let id = &avi[at..at + 4];
        let size = u32::from_le_bytes(avi[at + 4..at + 8].try_into().unwrap()) as usize;
        if id == b"LIST" {
            stack.push(at + 8 + size);
            at += 12;
            continue;
        }
        if id == b"00dc" {
            out.push(avi[at + 8..at + 8 + size].to_vec());
        }
        at += 8 + size + size % 2;
    }
    out
}
