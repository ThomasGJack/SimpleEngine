//! Phase 78 : capture faciale locale par MCP — clip `.seface` depuis des images PNG et un
//! son, depuis la voix seule, puis joué par une Figure (annulable).

#![allow(clippy::unwrap_used)]

use se_character::{FaceCapture, FaceClip};
use se_command::{CommandHistory, EntityId, entity_by_id};
use se_core::Engine;
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use serde_json::{Value, json};

struct Harness {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    assets: std::path::PathBuf,
}

impl Harness {
    fn new() -> Self {
        let assets = std::env::temp_dir().join(format!("se_mirror_mcp_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&assets);
        std::fs::create_dir_all(assets.join("characters")).unwrap();
        let source = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/characters/catalog.json");
        std::fs::copy(source, assets.join("characters/catalog.json")).unwrap();
        Self {
            engine: Engine::new(20.0).unwrap(),
            history: CommandHistory::default(),
            run: RunState { paused: true },
            log: McpLog::default(),
            assets,
        }
    }

    fn call(&mut self, tool: &str, args: Value) -> Result<Vec<ToolContent>, String> {
        let (request, mut rx) = McpRequest::new("claude-code", tool, args);
        let mut ctx = ToolContext {
            engine: &mut self.engine,
            history: &mut self.history,
            run: &mut self.run,
            log: &mut self.log,
            assets_root: &self.assets,
            screenshot: None,
            asset_server: None,
        };
        handle_request(&mut ctx, request);
        rx.try_recv().unwrap()
    }

    fn ok(&mut self, tool: &str, args: Value) -> (Value, Vec<ToolContent>) {
        let out = self
            .call(tool, args.clone())
            .unwrap_or_else(|e| panic!("{tool} {args} : {e}"));
        let v = out
            .iter()
            .find_map(|c| match c {
                ToolContent::Text(t) => {
                    Some(serde_json::from_str(t).unwrap_or(Value::String(t.clone())))
                }
                ToolContent::Json(v) => Some(v.clone()),
                ToolContent::Png(_) => None,
            })
            .unwrap_or(Value::Null);
        (v, out)
    }
}

fn face_png(open: f32) -> Vec<u8> {
    let mut img = image::RgbaImage::new(120, 120);
    for (x, y, p) in img.enumerate_pixels_mut() {
        let (fx, fy) = (x as f32, y as f32);
        let e = |cx: f32, cy: f32, rx: f32, ry: f32| {
            ry > 0.0 && ((fx - cx) / rx).powi(2) + ((fy - cy) / ry).powi(2) <= 1.0
        };
        let mut c = [64u8, 80, 112];
        if e(60.0, 60.0, 38.0, 50.0) {
            c = [216, 160, 122];
        }
        if e(45.0, 47.0, 6.0, 4.0) || e(75.0, 47.0, 6.0, 4.0) {
            c = [26, 18, 16];
        }
        if e(60.0, 90.0, 14.0, 2.0 + open * 9.0) {
            c = [192, 74, 85];
        }
        if e(60.0, 90.0, 11.0, open * 8.0) {
            c = [32, 8, 8];
        }
        *p = image::Rgba([c[0], c[1], c[2], 255]);
    }
    let mut out = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    out
}

/// WAV PCM 16 bits mono : « a » chantés (harmoniques de 120 Hz) coupés de silences.
fn voice_wav(seconds: f32) -> Vec<u8> {
    let rate = 16_000u32;
    let n = (seconds * rate as f32) as usize;
    let mut data = Vec::with_capacity(n * 2);
    for i in 0..n {
        let t = i as f32 / rate as f32;
        let on = (t * 4.0).fract() < 0.6;
        let mut s = 0.0f32;
        if on {
            for k in 1..30 {
                let f = k as f32 * 120.0;
                let res = |c: f32| 1.0 / (1.0 + ((f - c) / 90.0).powi(2));
                s += (res(800.0) + 0.6 * res(1300.0)) * (std::f32::consts::TAU * f * t).sin();
            }
        }
        data.extend((((s * 0.12).clamp(-1.0, 1.0) * 30_000.0) as i16).to_le_bytes());
    }
    let mut wav = Vec::new();
    wav.extend(b"RIFF");
    wav.extend((36 + data.len() as u32).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend(1u16.to_le_bytes());
    wav.extend(1u16.to_le_bytes());
    wav.extend(rate.to_le_bytes());
    wav.extend((rate * 2).to_le_bytes());
    wav.extend(2u16.to_le_bytes());
    wav.extend(16u16.to_le_bytes());
    wav.extend(b"data");
    wav.extend((data.len() as u32).to_le_bytes());
    wav.extend(data);
    wav
}

#[test]
fn ai_captures_a_face_through_mcp() {
    let mut h = Harness::new();
    let frames = h.assets.join("prises/visage");
    std::fs::create_dir_all(&frames).unwrap();
    for i in 0..50 {
        let open = if (i / 5) % 2 == 0 { 0.0 } else { 1.0 };
        std::fs::write(frames.join(format!("{i:04}.png")), face_png(open)).unwrap();
    }
    std::fs::write(h.assets.join("prises/voix.wav"), voice_wav(2.0)).unwrap();

    let (video, _) = h.ok(
        "mirror_from_video",
        json!({ "frames": "prises/visage", "fps": 25, "sound": "prises/voix.wav", "save": "visages/prise.seface" }),
    );
    assert_eq!(video["frames"], 50, "{video}");
    assert!(video["confidence"].as_f64().unwrap() > 0.99, "{video}");
    let clip = FaceClip::from_file(&h.assets.join("visages/prise.seface")).unwrap();
    assert!(clip.sample(7.0 / 25.0)[0] > 0.6 && clip.sample(2.0 / 25.0)[0] < 0.3);
    let err = h
        .call(
            "mirror_from_video",
            json!({ "frames": "prises/visage", "save": "visages/prise.seface" }),
        )
        .unwrap_err();
    assert!(err.contains("confirm"), "{err}");
    let err = h
        .call(
            "mirror_from_video",
            json!({ "frames": "prises", "save": "visages/x.seface" }),
        )
        .unwrap_err();
    assert!(err.contains("ffmpeg"), "{err}");

    let (voice, _) = h.ok(
        "mirror_from_voice",
        json!({ "sound": "prises/voix.wav", "save": "visages/voix.seface" }),
    );
    assert_eq!(voice["source"], "voix", "{voice}");
    assert!(voice["mean_mouth_open"].as_f64().unwrap() > 0.2, "{voice}");

    let (fig, _) = h.ok(
        "figure_create",
        json!({ "description": "une femme", "seed": 1 }),
    );
    let id = fig["id"].as_u64().unwrap();
    h.ok(
        "mirror_apply",
        json!({ "id": id, "clip": "visages/prise.seface", "loop": true }),
    );
    let e = entity_by_id(&mut h.engine.world, EntityId(id)).unwrap();
    let cap = h.engine.world.get::<FaceCapture>(e).cloned().unwrap();
    assert!(cap.looping && cap.clip.is_some());
    h.ok("undo", json!({}));
    let e = entity_by_id(&mut h.engine.world, EntityId(id)).unwrap();
    assert!(h.engine.world.get::<FaceCapture>(e).is_none());
    let _ = std::fs::remove_dir_all(&h.assets);
}
