//! Essai jetable : coût en « ultra » du soleil renvoyé par les vitres (`three::panes`).
//! zz_vitres [images] [largeur] [hauteur] [dossier des images]
//! Même rue, sous trois cas (ciel fermé, soleil sans vitrine, soleil avec 40 vitrines), avec le
//! programme général puis le programme taillé à la scène.
use std::collections::BTreeMap;

use anyhow::{Context, Result, anyhow};
use client::view3d::{SceneModels, with_offscreen_frame};
use glam::Vec3;
use se_command::CommandHistory;
use se_core::Engine;
use se_ecs::{Camera3d, Transform3d};
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use se_render::{OffscreenRenderer, PostSettings, Quality, RenderError};
use serde_json::{Value, json};

struct Game {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    root: std::path::PathBuf,
}
impl Game {
    fn call(&mut self, tool: &str, args: Value) -> Result<Value> {
        let (request, answer) = McpRequest::new("banc", tool, args);
        let mut ctx = ToolContext {
            engine: &mut self.engine,
            history: &mut self.history,
            run: &mut self.run,
            log: &mut self.log,
            assets_root: &self.root,
            screenshot: None,
            asset_server: None,
        };
        handle_request(&mut ctx, request);
        let reply = answer
            .blocking_recv()?
            .map_err(|e| anyhow!("{tool} : {e}"))?;
        Ok(reply
            .iter()
            .find_map(|c| match c {
                ToolContent::Text(t) => serde_json::from_str(t).ok(),
                _ => None,
            })
            .unwrap_or(Value::Null))
    }

    fn new(root: std::path::PathBuf, closed: bool, windows: bool) -> Result<Self> {
        let mut g = Self {
            engine: Engine::new(20.0)?,
            history: CommandHistory::default(),
            run: RunState { paused: true },
            log: McpLog::default(),
            root,
        };
        let mut place = |name: String, model: &str, at: [f32; 3], scale: [f32; 3], look: Value| {
            g.call(
                "create_entity",
                json!({"components": {
                    "Name": name, "Model3d": {"model": model}, "Material3d": look,
                    "Transform3d": {"translation": at, "scale": scale}
                }}),
            )
            .map(|_| ())
        };
        let road = json!({"base_color": [0.1, 0.1, 0.1, 1.0], "roughness": 0.9});
        place("sol".into(), "@plan", [0.0; 3], [3000.0, 1.0, 3000.0], road)?;
        for i in 0..40 {
            let (side, z) = (if i % 2 == 0 { -1.0 } else { 1.0 }, -20.0 * (i / 2) as f32);
            let wall = json!({"base_color": [0.55, 0.4, 0.3, 1.0], "roughness": 0.8});
            place(
                format!("immeuble {i}"),
                "@cube",
                [side * 18.0, 6.0, z],
                [12.0, 12.0, 14.0],
                wall,
            )?;
            if !windows { continue; }
            let glass = json!({
                "base_color": [0.95, 0.97, 0.97, 1.0], "roughness": 0.02,
                "shading": "glass", "opacity": 0.05
            });
            place(
                format!("vitrine {i}"),
                "@cube",
                [side * 11.8, 1.6, z],
                [0.02, 2.4, 10.0],
                glass,
            )?;
        }
        g.call("set_time_of_day", json!({"hour": 15, "day_length": 0}))?;
        let stratus = if closed { 1 } else { 0 };
        g.call("set_sky", json!({"stratus": stratus, "cumulus": 0, "cirrus": 0, "rain": 0, "speed": 60}))?;
        g.engine.run_ticks(200);
        g.call("set_sky", json!({"speed": 1}))?;
        Ok(g)
    }
}

fn main() -> Result<()> {
    let a: Vec<String> = std::env::args().collect();
    let number = |i: usize, or: u32| a.get(i).and_then(|v| v.parse().ok()).unwrap_or(or);
    let (frames, size) = (number(1, 240), (number(2, 1920), number(3, 1080)));
    let mut r = OffscreenRenderer::new(size.0, size.1).context("pas de GPU")?;
    println!("{}", r.gpu().adapter_summary());
    for fitted in [false, true] {
        for (name, closed, windows) in [("ferme", true, true), ("soleil-nu", false, false), ("soleil-vitres", false, true)] {
            let root = std::env::temp_dir().join("se-zz-vitres");
            std::fs::create_dir_all(&root)?;
            let mut game = Game::new(root.clone(), closed, windows)?;
            let mut post = PostSettings::preset(Quality::Ultra);
            post.exposure.auto = false;
            let place = Transform3d { translation: Vec3::new(1.0, 1.6, 9.0), rotation: Vec3::new(-6.0, 0.0, 0.0), ..Transform3d::default() };
            game.engine.world.spawn((Camera3d::default(), place));
            let mut models = SceneModels::new(root);
            r.renderer_3d()?.fit_light_now = fitted;
            let warm = 60.min(frames);
            let (mut gpu, mut passes) = (Vec::new(), BTreeMap::<String, Vec<f32>>::new());
            for frame in 0..warm + frames {
                let last = frame + 1 == warm + frames;
                let image = with_offscreen_frame(&mut r, size, &mut game.engine, &mut models, |r, f| {
                    let mut f = f.clone();
                    f.post = post.clone();
                    f.time = frame as f32 / 60.0;
                    f.dt = 1.0 / 60.0;
                    // La caméra avance : sinon, l'image immobile change de réglages.
                    f.camera.position.z -= frame as f32 * 0.02;
                    if last { return r.render_3d(&f).map(Some); }
                    r.draw_3d(&f)?;
                    Ok::<_, RenderError>(None)
                })?;
                r.gpu().wait_idle()?;
                if let (Some(image), Some(dir)) = (image, a.get(4)) {
                    std::fs::create_dir_all(dir)?;
                    std::fs::write(format!("{dir}/{name}-{fitted}.png"), image.to_png()?)?;
                }
                if frame >= warm && !last {
                    let p = r.renderer_3d()?.profile();
                    gpu.push(p.gpu_ms);
                    for pass in &p.passes { passes.entry(pass.name.clone()).or_default().push(pass.ms); }
                }
            }
            let mid = |v: &mut Vec<f32>| { v.sort_by(f32::total_cmp); v[v.len() / 2] };
            let rays: String = passes.iter_mut().filter(|(n, _)| n.contains("ultra")).map(|(n, v)| format!(" | {} {:.3}", n.replace("éclairage ultra : ", ""), mid(v))).collect();
            println!("CAS {name} {} : image {:.3} ms{rays}", if fitted { "taille" } else { "general" }, mid(&mut gpu));
        }
    }
    Ok(())
}
