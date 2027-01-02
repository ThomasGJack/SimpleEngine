//! Lumière précalculée du décor fixe, pilotée uniquement par MCP : une IA bâtit une pièce, la fait
//! calculer par `light_bake`, et le jeu la lit ensuite en qualité basse.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use client::capture::Capturer;
use se_command::CommandHistory;
use se_core::Engine;
use se_mcp::{
    McpLog, McpRequest, RunState, ScreenshotRequest, ToolContent, ToolContext, handle_request,
};
use se_render::TextureFilter;
use serde_json::{Value, json};

struct Session {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    capturer: Capturer,
    root: PathBuf,
}

impl Session {
    fn new(root: PathBuf) -> Self {
        let mut engine = Engine::new(20.0).unwrap();
        se_physics::register_physics3d_components(&mut engine.registry).unwrap();
        Self {
            engine,
            history: CommandHistory::default(),
            run: RunState::default(),
            log: McpLog::default(),
            capturer: Capturer::new(root.clone(), TextureFilter::Linear),
            root,
        }
    }

    fn call(&mut self, tool: &str, args: Value) -> Result<Vec<ToolContent>, String> {
        let (request, rx) = McpRequest::new("ia", tool, args);
        let capturer = &mut self.capturer;
        // Petites images : ce test vérifie le chemin, pas la finesse.
        let mut capture = |engine: &mut Engine, req: &ScreenshotRequest| {
            let small = ScreenshotRequest {
                width: 160,
                height: 90,
                ..*req
            };
            capturer.capture(engine, &small)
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
        let reply = self.call(tool, args).unwrap();
        (reply.iter())
            .find_map(|c| match c {
                ToolContent::Json(v) => Some(v.clone()),
                ToolContent::Text(t) => serde_json::from_str(t).ok(),
                ToolContent::Png(_) => None,
            })
            .unwrap()
    }

    fn make(&mut self, components: Value) -> u64 {
        let made = self.json("create_entity", json!({ "components": components }));
        made["id"].as_u64().unwrap()
    }

    fn block(&mut self, name: &str, at: [f32; 3], size: [f32; 3], more: Value) -> u64 {
        let mut components = json!({
            "Name": name,
            "Transform3d": {"translation": at, "scale": size},
            "Model3d": {"model": "@cube"},
            "Material3d": {"base_color": [0.7, 0.7, 0.68, 1.0], "roughness": 0.9},
        });
        for (key, value) in more.as_object().unwrap() {
            components[key] = value.clone();
        }
        self.make(components)
    }

    /// État de la lumière précalculée à la dernière image.
    fn read(&mut self) -> Value {
        self.call("screenshot", json!({})).unwrap();
        self.json("get_render_settings", json!({}))["baked_light"].clone()
    }
}

#[test]
fn an_ai_bakes_the_light_of_a_room() {
    let root = std::env::temp_dir().join(format!("se-lumiere-decor-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let mut s = Session::new(root.clone());
    s.block("sol", [0.0, -0.1, 0.0], [5.0, 0.2, 4.0], json!({}));
    s.block("fond", [0.0, 1.25, -2.1], [5.0, 2.5, 0.2], json!({}));
    s.block("mur", [-2.6, 1.25, 0.0], [0.2, 2.5, 4.0], json!({}));
    s.block("meuble", [1.0, 0.4, -1.0], [0.8, 0.8, 0.8], json!({}));
    let ball = s.block(
        "caisse qui tombe",
        [0.0, 1.0, 0.0],
        [0.3, 0.3, 0.3],
        json!({"RigidBody3d": {"kind": "dynamic"}}),
    );
    let lid = s.block("couvercle", [0.0, 1.5, 0.0], [0.2, 0.1, 0.2], json!({}));
    s.json("attach_entity", json!({"id": lid, "parent": ball}));
    let lamp = s.make(json!({
        "Name": "lampe",
        "Transform3d": {"translation": [0.0, 2.2, 0.0]},
        "PointLight": {"intensity": 20, "range": 12},
    }));
    s.make(json!({
        "Name": "caméra",
        "Transform3d": {"translation": [2.3, 1.6, 2.6]},
        "Camera3d": {"target": [-0.4, 0.8, -0.8], "fov": 60},
    }));
    s.make(json!({"Name": "rendu", "RenderSettings": {"quality": "low"}}));

    // Les mauvaises demandes disent quoi corriger.
    for (args, word) in [
        (json!({"file": "../dehors.selight"}), "relatif"),
        (json!({"file": "lumiere.png"}), "selight"),
        (json!({"quality": "max"}), "draft"),
        (json!({"seconds": 0}), "seconds"),
        (json!({"moving": [9999]}), "9999"),
    ] {
        let err = s.call("light_bake", args).unwrap_err();
        assert!(
            err.contains(word) || err.contains("calcul impossible"),
            "{err}"
        );
    }

    let args = json!({"quality": "draft", "seconds": 8, "max_megabytes": 1});
    let first = s.call("light_bake", args.clone());
    let caps = s.json("get_render_capabilities", json!({}));
    if caps["path_tracing"] != true {
        let err = first.unwrap_err();
        assert!(err.contains("rayons"), "{err}");
        return;
    }
    first.unwrap();
    let mut before = 0.0;
    let state = loop {
        let state = s.json("light_bake", args.clone());
        let done = state["done"].as_f64().unwrap();
        assert!(
            done >= before,
            "le calcul continue au lieu de repartir : {state}"
        );
        before = done;
        if state["finished"] == true {
            break state;
        }
    };
    println!("{state:#}");
    assert_eq!(state["still"], 4);
    assert_eq!(state["left_out"], 2, "la caisse et ce qui y est attaché");
    assert_eq!(state["file"], "lumiere/decor.selight");
    assert!(root.join("lumiere/decor.selight.bin").exists());
    assert_eq!(state["baked_light"]["active"], true, "{state}");

    // Un objet mobile déplacé ne périme rien ; une lampe du décor éteinte, si.
    s.call("set_component", json!({"id": ball, "name": "Transform3d", "value": {"translation": [1.5, 0.3, 0.8], "scale": [0.3, 0.3, 0.3]}})).unwrap();
    assert_eq!(s.read()["active"], true);
    s.call("light_set", json!({"id": lamp, "values": {"intensity": 1}}))
        .unwrap();
    let off = s.read();
    assert_eq!(off["active"], false);
    assert!(off["reason"].as_str().unwrap().contains("lampe"), "{off}");
    s.call("undo", json!({})).unwrap();
    assert_eq!(s.read()["active"], true);

    // Sans son entité, la scène s'éclaire de nouveau en direct ; le fichier reste.
    let id = state["entity"].as_u64().unwrap();
    s.call("delete_entity", json!({"id": id, "confirm": true}))
        .unwrap();
    assert_eq!(s.read()["active"], false);
    let _ = std::fs::remove_dir_all(&root);
}
