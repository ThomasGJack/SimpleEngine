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
        let root =
            std::env::temp_dir().join(format!("se-fluides161-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        se_terrain::install_terrain_solids(&mut engine, &root).unwrap();
        se_liquid::install_liquids(&mut engine);
        se_physics::add_physics3d_systems(&mut engine, se_physics::Physics3dConfig::default());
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

    /// Image de travail, comme une image de plus à l'écran.
    fn view(&mut self, [width, height]: [u32; 2]) {
        let args = json!({ "width": width, "height": height,
                           "eye": [38, 3.2, 20], "look_at": [-4, 0, -6] });
        self.call("screenshot", args).unwrap();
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

/// La houle entre par le large, se dresse sur la plage et s'y brise en écume.
#[test]
fn swell_breaks_white_on_the_beach() {
    let mut s = Session::new("plage");
    if !s.gpu() {
        return;
    }
    s.create(json!({ "Environment": { "time_of_day": 9.0 } }));
    // Plage de pente 1/15, de 4 m sous l'eau à 1,3 m au-dessus.
    let slope = (1.0f32 / 15.0).atan();
    let beach = s.create(json!({
        "Name": "plage",
        "Transform3d": { "translation": [0.0, -1.35 - 2.0 / slope.cos(), 0.0],
                         "rotation": [0.0, 0.0, slope.to_degrees()], "scale": [90.0, 4.0, 60.0] },
        "Model3d": { "model": "@cube" },
        "Collider3d": { "shape": { "box": { "half_extents": [0.5, 0.5, 0.5] } } },
        "RigidBody3d": { "kind": "fixed" }
    }));
    s.json("matter_apply", json!({ "id": beach, "material": "sable" }));
    let sea = s.json(
        "liquid_flow",
        json!({ "size": [80, 50], "cell": 0.25, "edges":
                [{ "swell": { "height": 1.1, "period": 6.5 } }, "wall", "wall", "wall"] }),
    );
    s.step(30.0);
    let size = [960, 540];
    for i in 0..2 {
        // Petites images rapprochées : l'écume se dépose d'une image à la suivante.
        for _ in 0..20 {
            s.step(0.1);
            s.view([64, 36]);
        }
        let (eye, at) = (json!([38, 3.2, 20]), json!([-4, 0, -6]));
        s.shot(&format!("plage_{i}"), eye, at, size);
    }
    s.shot("plage_haut", json!([10, 40, 45]), json!([5, 0, 0]), size);
    let state = s.json("liquid_state", json!({ "id": sea["id"] }));
    println!("{state}");
}

/// Un seau d'eau et un de miel lâchés, une cuve percée, un seau qui se remplit.
#[test]
fn drops_fall_splash_and_fill() {
    let mut s = Session::new("gouttes");
    if !s.gpu() {
        return;
    }
    s.create(json!({ "Environment": { "time_of_day": 10.0 } }));
    s.block("sol", [0.0, -0.5, 0.0], [20.0, 1.0, 20.0], "beton");
    s.block("table", [0.0, 0.35, -1.6], [2.4, 0.7, 0.8], "chene");
    let tank = s.json(
        "liquid_tank",
        json!({ "position": [-0.7, 0.7, -1.6], "size": [0.4, 0.5, 0.4],
                "contents": [{ "liquid": "eau", "liters": 60 }] }),
    );
    let hole = s.json(
        "liquid_source",
        json!({ "from": tank["id"], "jet": [0, 0, 1], "radius": 0.008 }),
    );
    s.step(0.2);
    s.json(
        "liquid_pour",
        json!({ "position": [0.6, 1.2, 0.2], "liters": 8, "velocity": [-1.0, 0.0, 0.0] }),
    );
    s.json(
        "liquid_pour",
        json!({ "position": [1.6, 0.9, 0.2], "liters": 3, "liquid": "miel" }),
    );
    let size = [960, 540];
    let (eye, at) = (json!([0.9, 1.3, 2.6]), json!([0.2, 0.45, -0.4]));
    s.shot("gouttes_0", eye.clone(), at.clone(), size);
    for i in 1..=5 {
        s.step([0.25, 0.15, 0.2, 0.5, 2.0][i - 1]);
        s.shot(&format!("gouttes_{i}"), eye.clone(), at.clone(), size);
    }
    let state = s.json("liquid_state", json!({}));
    println!("{hole} {state}");
}

/// Une digue de terre retient un lac dans une vallée d'herbe. L'eau passe par une encoche,
/// creuse la brèche et étale la terre plus bas.
#[test]
fn a_flood_carves_its_bed_through_the_grass() {
    let mut s = Session::new("erosion");
    let mut terrain =
        se_terrain::Terrain::flat("vallee", glam::Vec2::new(128.0, 64.0), 1.0, 0.0).unwrap();
    for j in 0..terrain.heights.rows() {
        for i in 0..terrain.heights.cols() {
            let p = terrain.heights.sample_pos(i, j);
            let sides = ((p.y.abs() - 14.0).max(0.0) * 0.25).min(4.0);
            let notch = if (p.y - 2.0).abs() < 2.5 { 0.6 } else { 0.0 };
            let dam = 3.2 - notch - ((p.x + 20.0).abs() - 2.0).max(0.0) * 0.45;
            let wavy = 0.12 * (p.x * 0.35).sin() * (p.y * 0.5).cos();
            let ground = -0.03 * p.x + sides + wavy;
            (terrain.heights).set(i, j, ground.max(dam + 0.6));
        }
    }
    terrain.water_level = -50.0;
    let folder = s.root.join("terrains");
    terrain.save(&folder.join("vallee.seterrain")).unwrap();
    s.json(
        "terrain_bake",
        json!({ "path": "terrains/vallee.seterrain", "chunk_size": 64, "lods": 1 }),
    );
    let flow = s.json(
        "liquid_flow",
        json!({ "position": [0, -2, 0], "size": [124, 60], "cell": 1, "erosion": 1,
                "soil": "sand", "edges": ["wall", "open", "wall", "wall"],
                "pools": [ { "level": 3.45, "min": [-62, -30], "max": [-20, 30] } ] }),
    )["id"]
        .clone();
    s.create(json!({
        "DirectionalLight": { "direction": [-0.45, -0.75, -0.5], "intensity": 3.0 }
    }));
    let shown = s.gpu();
    let look = |s: &mut Session, name: &str| {
        shown.then(|| s.shot(name, json!([12, 11, 20]), json!([-14, 0, 1]), [1280, 720]))
    };
    s.step(1.0);
    let whole = look(&mut s, "erosion_0");
    for i in 1..=4 {
        s.step(90.0);
        let state = s.json("liquid_state", json!({}));
        println!("{} {}", state["worn_grounds"], state["flows"][0]["erosion"]);
        look(&mut s, &format!("erosion_{i}"));
    }
    let state = s.json("liquid_state", json!({}));
    let worn = &state["worn_grounds"][0];
    assert!(worn["dug_cubic_meters"].as_f64().unwrap() > 50.0, "{worn}");
    // Sans eau, on voit le lit creusé.
    s.json(
        "liquid_flow",
        json!({ "id": flow, "pools": [], "erosion": 0 }),
    );
    s.call(
        "remove_component",
        json!({ "id": flow, "name": "LiquidFlow" }),
    )
    .unwrap();
    s.step(1.0);
    let dry = look(&mut s, "erosion_sec");
    if let (Some(a), Some(b)) = (whole, dry) {
        let changed = (a.rgba().as_chunks::<4>().0.iter())
            .zip(b.rgba().as_chunks::<4>().0)
            .filter(|(a, b)| a.iter().zip(*b).any(|(a, b)| a.abs_diff(*b) > 24))
            .count();
        println!("{changed} pixels changés");
        assert!(changed > 20_000, "{changed}");
    }
}

/// Une coulée de boue et une coulée de lave descendent la même pente : la boue est mate et
/// s'arrête en bourrelet, la lave luit entre ses plaques de croûte.
#[test]
fn mud_and_lava_run_down_a_slope() {
    let mut s = Session::new("boue");
    let shown = s.gpu();
    let sky = s.create(json!({ "Environment": { "time_of_day": 16.0 } }));
    let slope = 0.12_f32.atan();
    let ramp = s.create(json!({
        "Name": "pente",
        "Transform3d": { "translation": [0.0, -1.0, 0.0],
                         "rotation": [0.0, 0.0, -slope.to_degrees()], "scale": [44.0, 2.0, 30.0] },
        "Model3d": { "model": "@cube" },
        "Collider3d": { "shape": { "box": { "half_extents": [0.5, 0.5, 0.5] } } },
        "RigidBody3d": { "kind": "fixed" }
    }));
    s.json("matter_apply", json!({ "id": ramp, "material": "basalte" }));
    // Un mur blanc, éclairé par la lave la nuit.
    s.block("mur", [-4.0, 1.5, -13.6], [12.0, 4.0, 0.4], "platre");
    let mut flows = Vec::new();
    for (liquid, z) in [("boue", 7.0), ("lave", -7.0)] {
        let flow = s.json(
            "liquid_flow",
            json!({ "position": [0, 0, z], "size": [40, 12], "cell": 0.25,
                    "edges": "wall", "liquid": liquid }),
        );
        s.json(
            "liquid_source",
            json!({ "position": [-16, 2, z], "liters_per_second": 500, "radius": 1.0 }),
        );
        flows.push(flow["id"].clone());
    }
    let (eye, at) = (json!([17, 6, 1]), json!([-3, 0, 0]));
    for i in 0..3 {
        s.step(12.0);
        if shown {
            let name = format!("boue_lave_{i}");
            s.shot(&name, eye.clone(), at.clone(), [1280, 720]);
        }
    }
    s.json(
        "set_component",
        json!({ "id": sky, "name": "Environment", "value": { "time_of_day": 21.0 } }),
    );
    if shown {
        s.shot("boue_lave_nuit", eye, at, [1280, 720]);
    }
    for id in &flows {
        let state = s.json("liquid_state", json!({ "id": id }));
        let flow = &state["flows"][0];
        println!("{flow}");
        assert!(
            flow["fastest_meters_per_second"].as_f64().unwrap() < 4.0,
            "{flow}"
        );
        assert!(flow["deepest_meters"].as_f64().unwrap() > 0.04, "{flow}");
    }
}
