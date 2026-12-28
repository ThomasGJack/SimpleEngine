//! Validation phase 22 (rendu) : l'IA compose un paysage (sol, forêt, lac, rivière, herbe)
//! puis change la météo, l'heure et la saison uniquement par MCP ; une capture par météo.
//! Rendu GPU réel ; sans GPU : ignoré, sauf si `SE_REQUIRE_GPU=1`.
//! `SE_SHOT_DIR=dossier` enregistre les captures.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use client::capture::Capturer;
use se_command::CommandHistory;
use se_core::Engine;
use se_mcp::{
    McpLog, McpRequest, RunState, ScreenshotRequest, ToolContent, ToolContext, handle_request,
};
use se_render::{ImageData, TextureFilter};
use serde_json::{Value, json};

fn assets() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets")
}

struct Session {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    capturer: Capturer,
}

impl Session {
    fn call(&mut self, tool: &str, args: Value) -> Result<Vec<ToolContent>, String> {
        let (request, rx) = McpRequest::new("ia", tool, args);
        let assets = assets();
        let capturer = &mut self.capturer;
        let mut capture =
            |engine: &mut Engine, req: &ScreenshotRequest| capturer.capture(engine, req);
        let mut ctx = ToolContext {
            engine: &mut self.engine,
            history: &mut self.history,
            run: &mut self.run,
            log: &mut self.log,
            assets_root: &assets,
            screenshot: Some(&mut capture),
            asset_server: None,
        };
        handle_request(&mut ctx, request);
        rx.blocking_recv().unwrap()
    }

    fn create(&mut self, components: Value) -> u64 {
        let reply = self
            .call("create_entity", json!({ "components": components }))
            .unwrap();
        reply
            .iter()
            .find_map(|c| match c {
                ToolContent::Json(v) => v["id"].as_u64(),
                ToolContent::Text(t) => serde_json::from_str::<Value>(t).ok()?["id"].as_u64(),
                ToolContent::Png(_) => None,
            })
            .unwrap()
    }

    fn shot(&mut self, name: &str) -> Result<ImageData, String> {
        let reply = self.call(
            "screenshot",
            json!({"width": 480, "height": 270, "eye": [0, 6, 40], "look_at": [0, 4, 0]}),
        )?;
        let png = reply
            .into_iter()
            .find_map(|c| match c {
                ToolContent::Png(bytes) => Some(bytes),
                _ => None,
            })
            .unwrap();
        if let Ok(dir) = std::env::var("SE_SHOT_DIR") {
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(PathBuf::from(dir).join(format!("{name}.png")), &png).unwrap();
        }
        Ok(ImageData::from_png_bytes(&png, name).unwrap())
    }
}

fn mean(image: &ImageData) -> [f32; 3] {
    let mut sum = [0.0f64; 3];
    for p in image.rgba().as_chunks::<4>().0 {
        for k in 0..3 {
            sum[k] += f64::from(p[k]);
        }
    }
    let n = (image.rgba().len() / 4) as f64;
    sum.map(|s| (s / n) as f32)
}

fn landscape(s: &mut Session) -> u64 {
    // Sans les effets d'image : les coins assombris de la qualité haute, les mêmes par tous les
    // temps, cachaient une partie de ce que le brouillard efface.
    s.create(json!({"RenderSettings": {"display_effects": false}}));
    let env = s.create(json!({
        "Name": "environnement",
        "Environment": {"time_of_day": 11.0, "day_length": 0, "weather": "clear"}
    }));
    s.create(json!({
        "Name": "sol",
        "Model3d": {"model": "@plan", "tint": [0.3, 0.36, 0.2, 1.0]},
        "Transform3d": {"translation": [0, 0, 0], "scale": [3000, 1, 3000]}
    }));
    s.create(json!({
        "Name": "forêt",
        "Transform3d": {"translation": [0, 0, -400]},
        "ScatterField": {"model": "@sapin", "count": 60000, "area": [1200, 700], "seed": 4}
    }));
    s.create(json!({
        "Name": "lac",
        "Transform3d": {"translation": [0, 0.3, 10]},
        "Water": {"size": [200, 30], "wave_height": 0.3}
    }));
    s.create(json!({
        "Name": "rivière",
        "Transform3d": {"translation": [-30, 0.2, -10]},
        "Water": {"kind": "river", "size": [8, 60], "flow": [0, 1.5]}
    }));
    s.create(json!({
        "Name": "prairie",
        "Transform3d": {"translation": [0, 0, 30]},
        "GrassField": {"area": [80, 30], "density": 30, "radius": 35}
    }));
    env
}

#[test]
fn ai_drives_weather_time_and_season_through_mcp() {
    let mut s = Session {
        engine: Engine::new(20.0).unwrap(),
        history: CommandHistory::default(),
        run: RunState::default(),
        log: McpLog::default(),
        capturer: Capturer::new(assets(), TextureFilter::Linear),
    };
    let env = landscape(&mut s);
    s.call("pause", json!({})).unwrap();
    let clear = match s.shot("meteo_clear") {
        Ok(image) => image,
        Err(err) if std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1") => {
            eprintln!("test GPU ignoré : {err}");
            return;
        }
        Err(err) => panic!("GPU requis (SE_REQUIRE_GPU=1) : {err}"),
    };
    let [r, g, b] = mean(&clear);
    // Ciel bleu en haut de l'image.
    let top = &clear.rgba()[..480 * 40 * 4];
    let blue = top
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| p[2] > p[0] + 20)
        .count();
    assert!(
        blue > 480 * 40 / 2,
        "ciel pas bleu : {blue} ; moyenne {r} {g} {b}"
    );

    let mut shots = vec![("clear", clear)];
    for weather in ["cloudy", "rain", "storm", "fog", "snow"] {
        s.call(
            "set_component",
            json!({"id": env, "name": "Environment",
                   "value": {"time_of_day": 11.0, "day_length": 0, "weather": weather,
                             "snow": if weather == "snow" { 1.0 } else { 0.0 },
                             "season": if weather == "snow" { "winter" } else { "summer" }}}),
        )
        .unwrap();
        s.call("step", json!({"n": 3})).unwrap();
        shots.push((weather, s.shot(&format!("meteo_{weather}")).unwrap()));
    }
    // Chaque météo donne une image différente des autres.
    for i in 0..shots.len() {
        for j in i + 1..shots.len() {
            let (a, b) = (mean(&shots[i].1), mean(&shots[j].1));
            let d: f32 = (0..3).map(|k| (a[k] - b[k]).abs()).sum();
            assert!(d > 4.0, "{} ≈ {} ({d})", shots[i].0, shots[j].0);
        }
    }
    // Brouillard : image beaucoup plus uniforme que par temps clair.
    let fog = &shots[4].1;
    let spread = |img: &ImageData| {
        let m = mean(img);
        img.rgba()
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| (f32::from(p[1]) - m[1]).abs())
            .sum::<f32>()
            / (img.rgba().len() / 4) as f32
    };
    let (veiled, sharp) = (spread(fog), spread(&shots[0].1));
    assert!(veiled < sharp * 0.7, "brouillard {veiled}, clair {sharp}");
    // Neige : image plus claire.
    let snow = mean(&shots[5].1);
    assert!(snow.iter().sum::<f32>() > mean(&shots[2].1).iter().sum::<f32>());

    // Nuit, puis automne au coucher du soleil.
    s.call(
        "set_component",
        json!({"id": env, "name": "Environment",
               "value": {"time_of_day": 0.5, "day_length": 0, "weather": "clear"}}),
    )
    .unwrap();
    let night = s.shot("heure_nuit").unwrap();
    assert!(
        mean(&night).iter().sum::<f32>() < 90.0,
        "{:?}",
        mean(&night)
    );
    s.call(
        "set_component",
        json!({"id": env, "name": "Environment",
               "value": {"time_of_day": 17.6, "day_length": 0, "weather": "clear", "season": "autumn"}}),
    )
    .unwrap();
    let autumn = s.shot("saison_automne_couchant").unwrap();
    let [ar, _, ab] = mean(&autumn);
    assert!(ar > ab, "couchant d'automne chaud : {:?}", mean(&autumn));
}
