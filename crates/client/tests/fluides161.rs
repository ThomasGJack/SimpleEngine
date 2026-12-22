//! Phase 161 par MCP : l'eau qui coule, dessinée. Un barrage cède au-dessus d'une rue, une rivière
//! descend une pente, et les images montrent le front blanc, le fond et les reflets.
//! Demande un GPU ; sans GPU : ignoré, sauf si `SE_REQUIRE_GPU=1`.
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

struct Session {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    capturer: Option<Capturer>,
    root: PathBuf,
}

impl Session {
    fn new(name: &str) -> Self {
        let mut engine = Engine::new(20.0).unwrap();
        se_physics::register_physics_components(&mut engine.registry).unwrap();
        se_physics::register_physics3d_components(&mut engine.registry).unwrap();
        se_audio::register_audio_components(&mut engine.registry).unwrap();
        se_liquid::install_liquids(&mut engine);
        se_physics::add_physics3d_systems(&mut engine, se_physics::Physics3dConfig::default());
        let root =
            std::env::temp_dir().join(format!("se-fluides161-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        Self {
            engine,
            history: CommandHistory::default(),
            run: RunState { paused: true },
            log: McpLog::default(),
            capturer: None,
            root,
        }
    }

    fn call(&mut self, tool: &str, args: Value) -> Result<Vec<ToolContent>, String> {
        let (request, rx) = McpRequest::new("ia", tool, args);
        let capturer = &mut self.capturer;
        let mut capture = |engine: &mut Engine, req: &ScreenshotRequest| match capturer {
            Some(c) => c.capture(engine, req),
            None => Err("pas de GPU".to_owned()),
        };
        let mut ctx = ToolContext {
            engine: &mut self.engine,
            history: &mut self.history,
            run: &mut self.run,
            log: &mut self.log,
            assets_root: &self.root,
            screenshot: Some(&mut capture),
            asset_server: None,
        };
        handle_request(&mut ctx, request);
        rx.blocking_recv().unwrap()
    }

    fn json(&mut self, tool: &str, args: Value) -> Value {
        let reply = self
            .call(tool, args.clone())
            .unwrap_or_else(|e| panic!("{tool} {args} : {e}"));
        reply
            .into_iter()
            .find_map(|c| match c {
                ToolContent::Json(v) => Some(v),
                ToolContent::Text(t) => serde_json::from_str(&t).ok(),
                ToolContent::Png(_) => None,
            })
            .unwrap()
    }

    fn shot(&mut self, name: &str, eye: Value, at: Value, [width, height]: [u32; 2]) -> ImageData {
        let args = json!({ "width": width, "height": height, "eye": eye, "look_at": at });
        let png = self
            .call("screenshot", args)
            .unwrap()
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
        ImageData::from_png_bytes(&png, name).unwrap()
    }

    fn create(&mut self, components: Value) -> u64 {
        self.json("create_entity", json!({ "components": components }))["id"]
            .as_u64()
            .unwrap()
    }

    fn step(&mut self, seconds: f32) {
        self.call("step", json!({ "n": (seconds * 20.0) as u32 }))
            .unwrap();
    }

    /// `false` : pas de GPU, la partie rendu est ignorée.
    fn gpu(&mut self) -> bool {
        self.capturer = Some(Capturer::new(self.root.clone(), TextureFilter::Nearest));
        match self.call("screenshot", json!({ "width": 64, "height": 64 })) {
            Ok(_) => true,
            Err(e) => {
                assert!(
                    std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1"),
                    "GPU requis (SE_REQUIRE_GPU=1) : {e}"
                );
                eprintln!("rendu ignoré : {e}");
                false
            }
        }
    }

    /// Bloc fixe posé dans la scène (centre, taille).
    fn block(&mut self, name: &str, at: [f32; 3], size: [f32; 3], material: &str) -> u64 {
        let id = self.create(json!({
            "Name": name,
            "Transform3d": { "translation": at, "scale": size },
            "Model3d": { "model": "@cube" },
            "Collider3d": { "shape": { "box": { "half_extents": [0.5, 0.5, 0.5] } } },
            "RigidBody3d": { "kind": "fixed" }
        }));
        self.json("matter_apply", json!({ "id": id, "material": material }));
        id
    }
}

#[test]
fn a_dam_break_runs_white_down_the_street() {
    let mut s = Session::new("rue");
    if !s.gpu() {
        return;
    }
    s.create(json!({ "Environment": { "time_of_day": 10.0 } }));
    s.block("sol", [20.0, -0.5, 0.0], [120.0, 1.0, 80.0], "beton");
    let dam = s.block("barrage", [-14.0, 3.0, 0.0], [1.0, 6.0, 80.0], "beton");
    for x in 0..3 {
        for z in [-1.0_f32, 1.0] {
            let at = [4.0 + x as f32 * 22.0, 4.0, z * 14.0];
            s.block("maison", at, [16.0, 8.0, 16.0], "brique");
        }
    }
    s.json(
        "liquid_flow",
        json!({ "position": [20, 0, 0], "size": [120, 80], "cell": 0.5, "ground": "concrete",
                "edges": "wall", "pools": [ { "level": 4, "min": [-40, -40], "max": [-14, 40] } ] }),
    );
    s.step(0.5);
    let size = [960, 540];
    let street = (json!([34, 7, 1]), json!([0, 0.5, 0]));
    let above = (json!([10, 45, 48]), json!([8, 0, 0]));
    s.shot("rue_0_avant", above.0.clone(), above.1.clone(), size);
    s.json("delete_entity", json!({ "id": dam, "confirm": true }));
    for (name, wait) in [("1", 1.5), ("2", 2.0), ("3", 3.0)] {
        s.step(wait);
        s.shot(
            &format!("rue_{name}_rue"),
            street.0.clone(),
            street.1.clone(),
            size,
        );
        s.shot(
            &format!("rue_{name}_haut"),
            above.0.clone(),
            above.1.clone(),
            size,
        );
    }
    s.step(120.0);
    s.shot("rue_4_calme", street.0, street.1, size);
    s.shot("rue_4_haut", above.0, above.1, size);
}
