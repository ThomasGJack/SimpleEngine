//! Validation phase 26 : une IA, par le vrai serveur MCP HTTP, crée une région de
//! 2 km × 2 km (4 km²) depuis un texte, vérifie les reliefs, la cuit en morceaux `.glb`
//! et la regarde avec `screenshot` (rendu GPU hors écran réel).
//!
//! `cargo test -p client --test terrain26 -- --nocapture`. Sans GPU, la partie capture est
//! ignorée, sauf si `SE_REQUIRE_GPU=1`. `SE_SHOT_DIR=dossier` y copie la vue aérienne.

#![allow(clippy::unwrap_used)]

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::PathBuf;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use base64::Engine as _;
use client::capture::Capturer;
use se_command::CommandHistory;
use se_core::Engine;
use se_mcp::{
    McpConfig, McpLog, McpServer, RunState, ScreenshotRequest, ToolContext, handle_request,
};
use se_render::{ImageData, ModelData, TextureFilter};
use serde_json::{Value, json};

const TEXT: &str = "Une vallée verte traversée par une rivière, un lac au centre, des montagnes enneigées au nord, une route ouest-est, une grotte dans la falaise. Région de 2 km × 2 km.";

fn post(
    addr: SocketAddr,
    token: &str,
    session: Option<&str>,
    body: &Value,
) -> (Option<String>, Vec<Value>) {
    let body = body.to_string();
    let mut stream = TcpStream::connect(addr).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(600)))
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
                "clientInfo": {"name": "test", "version": "1"}}}),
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

    /// Appel d'outil : (JSON du premier contenu texte, PNG éventuel). Échoue si erreur.
    fn call(&mut self, tool: &str, args: Value) -> (Value, Option<Vec<u8>>) {
        self.next_id += 1;
        let start = Instant::now();
        let (_, msgs) = post(
            self.addr,
            &self.token,
            self.session.as_deref(),
            &json!({"jsonrpc": "2.0", "id": self.next_id, "method": "tools/call",
                    "params": {"name": tool, "arguments": args}}),
        );
        let result = msgs.into_iter().find(|m| m["id"] == self.next_id).unwrap()["result"].clone();
        let content = result["content"].as_array().cloned().unwrap_or_default();
        let first_text = content
            .iter()
            .find_map(|c| c["text"].as_str())
            .unwrap_or_default()
            .to_owned();
        assert_eq!(result["isError"], json!(false), "{tool} : {first_text}");
        let png = content.iter().find_map(|c| {
            (c["type"] == "image").then(|| {
                base64::engine::general_purpose::STANDARD
                    .decode(c["data"].as_str().unwrap())
                    .unwrap()
            })
        });
        println!("[ia] {tool} : {:.2} s", start.elapsed().as_secs_f32());
        (
            serde_json::from_str(&first_text).unwrap_or(Value::String(first_text)),
            png,
        )
    }

    fn call_err(&mut self, tool: &str, args: Value) -> String {
        self.next_id += 1;
        let (_, msgs) = post(
            self.addr,
            &self.token,
            self.session.as_deref(),
            &json!({"jsonrpc": "2.0", "id": self.next_id, "method": "tools/call",
                    "params": {"name": tool, "arguments": args}}),
        );
        let result = msgs.into_iter().find(|m| m["id"] == self.next_id).unwrap()["result"].clone();
        assert_eq!(result["isError"], json!(true), "{result}");
        result["content"][0]["text"]
            .as_str()
            .unwrap_or_default()
            .to_owned()
    }
}

fn f(v: &Value) -> f32 {
    v.as_f64().unwrap() as f32
}

fn distinct_colors(image: &ImageData) -> usize {
    let mut colors: Vec<[u8; 3]> = image
        .rgba()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| [p[0] & 0xF0, p[1] & 0xF0, p[2] & 0xF0])
        .collect();
    colors.sort_unstable();
    colors.dedup();
    colors.len()
}

#[test]
#[allow(clippy::too_many_lines)]
fn ai_creates_a_4km2_region_from_text_through_mcp() {
    let assets: PathBuf = std::env::temp_dir().join(format!("se_terrain26_{}", std::process::id()));
    std::fs::create_dir_all(&assets).unwrap();
    let mut config = McpConfig::with_client("claude-code");
    config.port = 0;
    let token = config.clients[0].token.clone();
    let server = McpServer::start_http(config).unwrap();
    let addr = server.addr().unwrap();
    let (done_tx, done_rx) = mpsc::channel();

    let ai = thread::spawn(move || {
        let mut ai = Ai::connect(addr, &token);
        let path = "terrains/vallee.seterrain";

        // 1. Création depuis le texte : l'outil renvoie la recette qu'il a utilisée.
        let (created, preview) =
            ai.call("terrain_create", json!({"path": path, "description": TEXT}));
        assert!(preview.is_some(), "vue de dessus attendue");
        let recipe = &created["recipe"];
        let summary = &created["summary"];
        println!(
            "[ia] compris : {}",
            serde_json::to_string_pretty(&created["understood"]).unwrap()
        );
        assert_eq!(summary["size_m"], json!([2000.0, 2000.0]));
        assert!((f(&summary["area_km2"]) - 4.0).abs() < 1e-3);
        let features = recipe["features"].as_array().unwrap();
        let kinds: Vec<&str> = features
            .iter()
            .map(|x| x["type"].as_str().unwrap())
            .collect();
        for k in ["mountain", "lake", "river", "road", "cave", "valley"] {
            assert!(kinds.contains(&k), "{k} absent de {kinds:?}");
        }
        assert_eq!(summary["rivers"], 1);
        assert_eq!(summary["roads"], 1);
        assert_eq!(summary["caves"].as_array().unwrap().len(), 1);
        assert!(
            summary["holes"].as_u64().unwrap() > 0,
            "entrée de grotte percée"
        );

        // Écraser sans confirmation : refusé.
        assert!(
            ai.call_err("terrain_create", json!({"path": path, "description": TEXT}))
                .contains("confirmation requise")
        );

        // 2. Mesures des reliefs.
        let mountains: Vec<[f32; 2]> = features
            .iter()
            .filter(|x| x["type"] == "mountain")
            .map(|x| [f(&x["center"][0]), f(&x["center"][1])])
            .collect();
        let lake = features.iter().find(|x| x["type"] == "lake").unwrap();
        let lake_c = [f(&lake["center"][0]), f(&lake["center"][1])];
        let road = features.iter().find(|x| x["type"] == "road").unwrap()["points"]
            .as_array()
            .unwrap()
            .clone();
        let road_mid = &road[road.len() / 2];
        let river = features.iter().find(|x| x["type"] == "river").unwrap()["points"]
            .as_array()
            .unwrap()
            .clone();
        let river_a = &river[1];
        let cave = &summary["caves"][0];
        println!("[ia] grotte : {cave}");
        let mid = &cave["points"][2];
        let cave_mid = [f(&mid[0]), f(&mid[2])];
        let mut points = vec![
            lake_c,
            [f(&road_mid[0]), f(&road_mid[1])],
            [f(&river_a[0]), f(&river_a[1])],
            cave_mid,
            [0.0, 700.0],
        ];
        points.extend(&mountains);
        let (measured, _) = ai.call("terrain_height_at", json!({"path": path, "points": points}));
        let s = measured["samples"].as_array().unwrap();
        let h = |k: usize| f(&s[k]["height"]);
        let water = f(&summary["water_level"]);
        println!(
            "[mesure] lac {:.1} m (eau {water}), route {:.1} m ({}), rivière {:.1} m, grotte {:?}, sud {:.1} m",
            h(0),
            h(1),
            s[1]["layer"],
            h(2),
            s[3]["cave"],
            h(4)
        );
        assert!(h(0) < water, "fond du lac sous l'eau");
        assert!(s[0]["water_surface"].is_number());
        assert_eq!(s[1]["layer"], "road", "la route est peinte");
        assert!(
            s[2]["water_surface"].is_number(),
            "la rivière a de l'eau : {}",
            s[2]
        );
        assert!(
            s[3]["cave"].is_array(),
            "tunnel de grotte sous le point : {}",
            s[3]
        );
        let peak = (5..s.len()).map(h).fold(f32::MIN, f32::max);
        let snowy = (5..s.len()).filter(|k| s[*k]["layer"] == "snow").count();
        println!(
            "[mesure] sommets : {:?} ; neige sur {snowy}",
            (5..s.len()).map(h).collect::<Vec<_>>()
        );
        assert!(
            mountains.iter().all(|m| m[1] < -300.0),
            "montagnes au nord : {mountains:?}"
        );
        assert!(
            peak > h(4) + 150.0,
            "montagnes ({peak} m) bien plus hautes que la vallée ({} m)",
            h(4)
        );
        assert!(snowy >= 1, "sommets enneigés");

        // 3. Retouche : un pinceau relève une butte de 25 m (annulable comme le reste).
        let (sculpted, _) = ai.call("terrain_sculpt", json!({"path": path, "kind": "raise", "points": [[600, 600]], "radius": 60, "strength": 25}));
        let before = f(&s[4]["height"]);
        let _ = before;
        assert!(sculpted["result"]["changed_samples"].as_u64().unwrap() > 1000);

        // 4. Cuisson + entités + capture aérienne.
        let (baked, _) = ai.call("terrain_bake", json!({"path": path, "lod": 1}));
        let chunks = baked["chunks"].as_array().unwrap().len();
        println!(
            "[cuisson] {chunks} morceaux, {} triangles (niveau 0), {} octets, {} entités",
            baked["triangles_lod0"],
            baked["bytes"],
            baked["entities"].as_array().unwrap().len()
        );
        assert_eq!(chunks, 64);
        assert!(baked["water"].is_string() && baked["caves"].as_array().unwrap().len() == 1);
        ai.call("create_entity", json!({"components": {"Name": "soleil",
            "DirectionalLight": {"direction": [-0.4, -1.0, -0.5], "intensity": 3.0, "shadows": false}}}));
        let eye = baked["suggested_screenshot"]["eye"].clone();
        let look = baked["suggested_screenshot"]["look_at"].clone();
        let shot = ai_screenshot(
            &mut ai,
            json!({"width": 1280, "height": 720, "eye": eye, "look_at": look}),
        );
        let top = ai_screenshot(
            &mut ai,
            json!({"width": 720, "height": 720, "eye": [0, 2400, 1], "look_at": [0, 0, 0]}),
        );
        // Gros plan sur l'entrée de la grotte, depuis l'extérieur de la falaise.
        let e = [
            f(&cave["entrance"][0]),
            f(&cave["entrance"][1]),
            f(&cave["entrance"][2]),
        ];
        let p1 = &cave["points"][1];
        let (dx, dz) = (f(&p1[0]) - e[0], f(&p1[2]) - e[2]);
        let l = (dx * dx + dz * dz).sqrt().max(1e-3);
        let cave_eye = json!([e[0] - dx / l * 70.0, e[1] + 25.0, e[2] - dz / l * 70.0]);
        let close = ai_screenshot(
            &mut ai,
            json!({"width": 960, "height": 540, "eye": cave_eye, "look_at": e}),
        );
        done_tx.send((baked, shot, top, close)).unwrap();
    });

    let mut engine = Engine::new(20.0).unwrap();
    let mut history = CommandHistory::default();
    let mut run = RunState::default();
    let mut log = McpLog::default();
    let mut capturer = Capturer::new(assets.clone(), TextureFilter::Linear);
    let start = Instant::now();
    let (baked, shot, top, close) = loop {
        if let Ok(r) = done_rx.try_recv() {
            break r;
        }
        assert!(start.elapsed() < Duration::from_secs(1200), "délai dépassé");
        if ai.is_finished() {
            if let Ok(r) = done_rx.try_recv() {
                break r;
            }
            panic!("le fil IA s'est arrêté sans résultat (voir son message d'échec plus haut)");
        }
        while let Ok(request) = server.requests.try_recv() {
            let mut capture =
                |engine: &mut Engine, req: &ScreenshotRequest| capturer.capture(engine, req);
            let mut ctx = ToolContext {
                engine: &mut engine,
                history: &mut history,
                run: &mut run,
                log: &mut log,
                assets_root: &assets,
                screenshot: Some(&mut capture),
                asset_server: None,
            };
            handle_request(&mut ctx, request);
        }
        thread::sleep(Duration::from_millis(2));
    };
    ai.join().unwrap();
    println!("[total] {:.1} s", start.elapsed().as_secs_f32());

    // Les morceaux sont des .glb standard relus par le rendu, texture cuite embarquée.
    let first = baked["chunks"][0]["lods"].as_array().unwrap();
    assert_eq!(first.len(), 3, "3 niveaux de détail");
    let lod0 = ModelData::from_glb_bytes(
        &std::fs::read(assets.join(first[0].as_str().unwrap())).unwrap(),
        "lod0",
    )
    .unwrap();
    let lod2 = ModelData::from_glb_bytes(
        &std::fs::read(assets.join(first[2].as_str().unwrap())).unwrap(),
        "lod2",
    )
    .unwrap();
    assert_eq!(lod0.images.len(), 1, "texture embarquée");
    assert!(
        lod0.triangle_count() > lod2.triangle_count() * 8,
        "{} / {}",
        lod0.triangle_count(),
        lod2.triangle_count()
    );
    assert!(assets.join("terrains/vallee.heights.png").exists());

    if let Ok(dir) = std::env::var("SE_SHOT_DIR") {
        std::fs::create_dir_all(&dir).unwrap();
        let overview = baked["overview"].as_str().unwrap();
        std::fs::copy(
            assets.join(overview),
            PathBuf::from(&dir).join("terrain_couleurs_cuites.png"),
        )
        .unwrap();
    }

    // Toutes les modifications de l'IA sont annulables : la cuisson part d'un undo.
    let entities = se_command::existing_ids(&mut engine.world).len();
    history
        .undo(
            &mut engine.world,
            &engine.registry,
            se_command::CommandSource::Editor,
        )
        .unwrap(); // soleil
    history
        .undo(
            &mut engine.world,
            &engine.registry,
            se_command::CommandSource::Editor,
        )
        .unwrap(); // cuisson
    assert_eq!(
        se_command::existing_ids(&mut engine.world).len(),
        0,
        "{entities} entités avant undo"
    );

    if let (Some(shot), Some(top)) = (shot, top) {
        let img = ImageData::from_png_bytes(&shot, "vue").unwrap();
        let colors = distinct_colors(&img);
        let px = img.rgba().as_chunks::<4>().0.iter();
        let white = px
            .clone()
            .filter(|p| p[0] > 200 && p[1] > 200 && p[2] > 200)
            .count();
        let blue = px
            .clone()
            .filter(|p| p[2] > p[0].saturating_add(25) && p[2] > p[1])
            .count();
        let green = px
            .filter(|p| p[1] > p[0].saturating_add(10) && p[1] > p[2].saturating_add(10))
            .count();
        println!("[capture] {colors} couleurs, blanc {white} px, bleu {blue} px, vert {green} px");
        assert!(colors > 60);
        assert!(white > 500, "neige visible");
        assert!(green > 20_000, "vallée verte");
        if let Ok(dir) = std::env::var("SE_SHOT_DIR") {
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(PathBuf::from(&dir).join("terrain_aerien.png"), &shot).unwrap();
            std::fs::write(PathBuf::from(&dir).join("terrain_dessus.png"), &top).unwrap();
            if let Some(close) = &close {
                std::fs::write(PathBuf::from(&dir).join("terrain_grotte.png"), close).unwrap();
            }
        }
    }
    std::fs::remove_dir_all(&assets).ok();
}

fn ai_screenshot(ai: &mut Ai, args: Value) -> Option<Vec<u8>> {
    ai.next_id += 1;
    let (_, msgs) = post(
        ai.addr,
        &ai.token,
        ai.session.as_deref(),
        &json!({"jsonrpc": "2.0", "id": ai.next_id, "method": "tools/call",
                "params": {"name": "screenshot", "arguments": args}}),
    );
    let result = msgs.into_iter().find(|m| m["id"] == ai.next_id).unwrap()["result"].clone();
    if result["isError"] == json!(true) {
        assert!(
            std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1"),
            "GPU requis : {result}"
        );
        eprintln!("capture ignorée (pas de GPU) : {result}");
        return None;
    }
    let data = result["content"]
        .as_array()?
        .iter()
        .find(|c| c["type"] == "image")?["data"]
        .as_str()?
        .to_owned();
    Some(
        base64::engine::general_purpose::STANDARD
            .decode(data)
            .unwrap(),
    )
}
