//! Objets prêts à poser par MCP : relier un modèle, des scripts, un son, une lampe et une
//! collision dans un seul prefab, le poser plusieurs fois, le changer, puis tout annuler.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use se_command::{CommandHistory, CommandSource};
use se_core::Engine;
use se_gen::{Material, Model, Part, shapes, write_glb};
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use serde_json::{Value, json};

struct Rig {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    assets: PathBuf,
}

const DOOR: &str = "prefabs/porte.seprefab";

impl Rig {
    fn new(name: &str) -> Self {
        let assets =
            std::env::temp_dir().join(format!("se_mcp_prefab_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&assets);
        for dir in ["scripts", "models", "audio"] {
            std::fs::create_dir_all(assets.join(dir)).unwrap();
        }
        for (file, size) in [("cadre", [1.2, 2.2, 0.2]), ("battant", [1.0, 2.0, 0.1])] {
            let model = Model {
                name: file.to_owned(),
                parts: vec![Part {
                    name: file.to_owned(),
                    mesh: shapes::cuboid(size),
                    material: Material {
                        name: "bois".to_owned(),
                        base_color: [0.5, 0.3, 0.1, 1.0],
                        roughness: 0.8,
                        metallic: 0.0,
                        emissive: [0.0; 3],
                        texture: None,
                    },
                }],
                skeleton: None,
            };
            std::fs::write(assets.join(format!("models/{file}.glb")), write_glb(&model)).unwrap();
        }
        std::fs::write(assets.join("audio/grince.ogg"), b"son").unwrap();
        std::fs::write(
            assets.join("scripts/porte.luau"),
            "function on_tick(self, dt)\nend\n",
        )
        .unwrap();
        std::fs::write(assets.join("scripts/lueur.luau"), "local x =\n").unwrap();
        let mut engine = Engine::new(20.0).unwrap();
        se_script::register_script_component(&mut engine.registry).unwrap();
        se_audio::register_audio_components(&mut engine.registry).unwrap();
        Self {
            engine,
            history: CommandHistory::default(),
            run: RunState { paused: true },
            log: McpLog::default(),
            assets,
        }
    }

    fn call(&mut self, tool: &str, args: Value) -> Result<Value, String> {
        let (request, mut rx) = McpRequest::new("test", tool, args);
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
        let content = rx.try_recv().unwrap()?;
        let text = content.iter().rev().find_map(|c| match c {
            ToolContent::Text(t) => Some(t.clone()),
            ToolContent::Json(v) => Some(v.to_string()),
            ToolContent::Png(_) => None,
        });
        let text = text.unwrap();
        Ok(serde_json::from_str(&text).unwrap_or(json!(text)))
    }

    fn ok(&mut self, tool: &str, args: Value) -> Value {
        self.call(tool, args.clone())
            .unwrap_or_else(|e| panic!("{tool} {args} : {e}"))
    }

    fn err(&mut self, tool: &str, args: Value) -> String {
        match self.call(tool, args) {
            Err(e) => e,
            Ok(v) => panic!("{tool} aurait dû refuser : {v}"),
        }
    }

    fn undo(&mut self) {
        let (world, registry) = (&mut self.engine.world, &self.engine.registry);
        self.history
            .undo(world, registry, CommandSource::Editor)
            .unwrap();
    }

    fn component(&mut self, id: &Value, name: &str) -> Value {
        self.call("get_component", json!({ "id": id, "name": name }))
            .unwrap_or_default()
    }

    fn door(&mut self) -> Value {
        self.ok("prefab_assemble", door())
    }

    fn place(&mut self, name: &str, x: f64, settings: Value) -> Value {
        let placed = self.ok(
            "prefab_instantiate",
            json!({ "path": DOOR, "name": name, "settings": settings,
                    "transform": { "translation": [x, 0, 0] } }),
        );
        placed["ids"][0].clone()
    }

    fn part(&mut self, id: &Value, part: &str) -> Value {
        self.ok("prefab_info", json!({ "id": id }))["parts"][part].clone()
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.assets);
    }
}

fn door() -> Value {
    json!({
        "path": DOOR,
        "description": "Porte qui s'ouvre",
        "model": "models/cadre.glb",
        "scripts": ["porte.luau", "lueur.luau"],
        "sound": { "sound": "audio/grince.ogg", "looping": false, "playing": false },
        "zone": { "size": [3, 3, 3] },
        "data": { "vitesse": 90, "ouverte": false },
        "parts": [
            { "name": "battant", "model": "models/battant.glb", "at": [0.5, 0, 0], "body": "kinematic" },
            { "name": "lampe", "at": [0, 2.5, 0], "light": { "range": 6 } }
        ],
        "settings": { "portée": { "entity": "lampe", "field": "PointLight.range", "min": 1, "max": 30 } }
    })
}

#[test]
fn one_call_links_a_model_its_scripts_and_everything_else() {
    let mut r = Rig::new("assemble");
    let made = r.door();
    assert_eq!(made["object"], "porte");
    assert_eq!(made["parts"].as_object().unwrap().len(), 3);
    assert_eq!(made["settings"]["vitesse"]["value"], 90);
    assert_eq!(made["settings"]["portée"]["max"], 30.0);
    // Une erreur de syntaxe est dite tout de suite.
    let warning = made["warnings"][0].as_str().unwrap();
    assert!(warning.contains("lueur.luau"), "{warning}");

    let a = r.place("porte 1", 0.0, json!({}));
    let b = r.place("porte 2", 5.0, json!({ "vitesse": 45 }));
    let script = r.component(&a, "Script");
    assert_eq!(
        script,
        json!({ "path": "porte.luau", "more": ["lueur.luau"] })
    );
    assert_eq!(r.component(&a, "AudioEmitter")["sound"], "audio/grince.ogg");
    assert_eq!(r.component(&a, "Data")["vitesse"], 90);
    assert_eq!(r.component(&b, "Data")["vitesse"], 45);
    // Cadre immobile : ses triangles exacts ; battant qui bouge : une forme pleine.
    assert!(r.component(&a, "Collider3d")["shape"]["mesh"].is_object());
    let leaf = r.part(&a, "battant");
    let shape = r.component(&leaf, "Collider3d")["shape"].clone();
    assert!(shape["mesh"].is_null() && shape.is_object(), "{shape}");
    assert_eq!(r.component(&leaf, "RigidBody3d")["kind"], "kinematic");
    // Une annulation enlève tout l'objet.
    assert_eq!(r.ok("query_entities", json!({}))["total"], 6);
    r.undo();
    assert_eq!(r.ok("query_entities", json!({}))["total"], 3);

    let list = r.ok("prefab_info", json!({}));
    assert_eq!(list["prefabs"][0]["placed"], 1);
    assert_eq!(list["prefabs"][0]["description"], "Porte qui s'ouvre");
}

#[test]
fn every_mistake_says_what_exists() {
    let mut r = Rig::new("erreurs");
    let with = |key: &str, value: Value| {
        let mut args = door();
        args[key] = value;
        args
    };
    for (args, words) in [
        (
            with("model", json!("models/absent.glb")),
            "models/battant.glb",
        ),
        (with("model", json!("@machin")), "@cube"),
        (with("scripts", json!(["absent.luau"])), "porte.luau"),
        (with("sound", json!("audio/non.ogg")), "audio/grince.ogg"),
        (with("animation", json!("danse")), "danse"),
        (with("collider", json!("patate")), "convex"),
        (with("settings", json!({ "x": "toit:Data.a" })), "battant"),
        (
            with("settings", json!({ "x": "Health.max" })),
            "AudioEmitter",
        ),
        (
            with("components", json!({ "Lampadaire": {} })),
            "Lampadaire",
        ),
        (
            with("parts", json!([{ "name": "a", "lumiere": true }])),
            "light",
        ),
        (with("body", json!("molle")), "molle"),
    ] {
        let e = r.err("prefab_assemble", args);
        assert!(e.contains(words), "« {words} » attendu : {e}");
        assert!(!r.assets.join(DOOR).exists(), "{e}");
    }
    r.door();
    assert!(r.err("prefab_assemble", door()).contains("confirm"));
    let e = r.err("prefab_edit", json!({ "path": DOOR, "remove": ["toit"] }));
    assert!(e.contains("battant, lampe"), "{e}");
    let e = r.err("prefab_edit", json!({ "path": "prefabs/x.seprefab" }));
    assert!(e.contains(DOOR), "{e}");
    let e = r.err(
        "prefab_instantiate",
        json!({ "path": DOOR, "settings": { "taille": 3 } }),
    );
    assert!(e.contains("vitesse"), "{e}");
    let loose = r.ok("create_entity", json!({ "components": { "Name": "seul" } }));
    let e = r.err("prefab_revert", json!({ "id": loose["id"] }));
    assert!(e.contains("prefab_assemble"), "{e}");
}

#[test]
fn an_edit_reaches_every_placed_object() {
    let mut r = Rig::new("edit");
    r.door();
    let a = r.place("a", 0.0, json!({}));
    let b = r.place("b", 5.0, json!({ "vitesse": 45, "portée": 12 }));
    let edited = r.ok(
        "prefab_edit",
        json!({ "path": DOOR, "scripts": "porte.luau", "data": { "vitesse": 120, "bruit": 1 },
                "parts": [
                    { "name": "lampe", "at": [0, 3, 0], "light": { "color": [1, 0.5, 0.2] } },
                    { "name": "poignee", "parent": "battant", "model": "@sphere", "scale": 0.1, "at": [0.4, 0, 0.1], "collider": false }
                ] }),
    );
    assert_eq!(edited["settings"]["bruit"]["value"], 1);
    for (id, x, speed, range) in [(&a, 0.0, 120, 6.0), (&b, 5.0, 45, 12.0)] {
        assert_eq!(r.component(id, "Script"), json!({ "path": "porte.luau" }));
        assert_eq!(r.component(id, "Data")["vitesse"], speed);
        assert_eq!(r.component(id, "Data")["bruit"], 1);
        let lamp = r.part(id, "lampe");
        let light = r.component(&lamp, "PointLight");
        assert_eq!(
            (&light["range"], &light["color"][0]),
            (&json!(range), &json!(1.0))
        );
        let at = r.component(&lamp, "Transform3d")["translation"].clone();
        assert_eq!(at, json!([x, 3.0, 0.0]));
        let handle = r.part(id, "poignee");
        assert_eq!(r.component(&handle, "Model3d")["model"], "@sphere");
        assert!(r.component(&handle, "Collider3d").is_null());
    }
    r.undo();
    assert_eq!(r.component(&a, "Data")["vitesse"], 90);
    assert!(r.part(&a, "poignee").is_null());

    // Un réglage retiré ne revient pas à la modification suivante.
    r.ok(
        "prefab_edit",
        json!({ "path": DOOR, "settings": { "ouverte": null } }),
    );
    r.ok("prefab_edit", json!({ "path": DOOR, "remove": ["lampe"] }));
    let info = r.ok("prefab_info", json!({ "path": DOOR }));
    assert!(info["settings"]["ouverte"].is_null());
    assert!(info["settings"]["portée"].is_null() && info["parts"]["lampe"].is_null());
    assert!(r.part(&b, "lampe").is_null());
}

#[test]
fn a_placed_object_is_set_applied_reverted_and_detached() {
    let mut r = Rig::new("objet");
    r.door();
    let a = r.place("a", 0.0, json!({}));
    let b = r.place("b", 5.0, json!({}));
    let leaf = r.part(&a, "battant");
    // N'importe quelle partie désigne l'objet.
    r.ok(
        "prefab_set",
        json!({ "id": leaf, "settings": { "vitesse": 10, "ouverte": true } }),
    );
    assert_eq!(
        r.component(&a, "Data"),
        json!({ "vitesse": 10, "ouverte": true })
    );
    r.undo();
    assert_eq!(
        r.component(&a, "Data"),
        json!({ "vitesse": 90, "ouverte": false })
    );
    let e = r.err(
        "prefab_set",
        json!({ "id": a, "settings": { "vitesse": 5, "portée": 900 } }),
    );
    assert!(e.contains("limites"), "{e}");
    assert_eq!(r.component(&a, "Data")["vitesse"], 90, "rien à moitié");

    r.ok(
        "prefab_set",
        json!({ "id": a, "settings": { "vitesse": 10 } }),
    );
    r.ok(
        "set_component",
        json!({ "id": leaf, "name": "Model3d", "value": { "model": "@cube" } }),
    );
    let info = r.ok("prefab_info", json!({ "id": a }));
    let fields: Vec<&str> = info["differences"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["field"].as_str().unwrap())
        .collect();
    assert_eq!(fields, ["Model3d.model", "Data.vitesse"]);
    r.ok("prefab_apply", json!({ "id": a }));
    let other = r.part(&b, "battant");
    assert_eq!(r.component(&other, "Model3d")["model"], "@cube");
    assert_eq!(r.component(&b, "Data")["vitesse"], 90);

    r.ok("delete_entity", json!({ "id": other, "confirm": true }));
    r.ok("prefab_revert", json!({ "id": b }));
    let back = r.part(&b, "battant");
    assert_eq!(r.component(&back, "Model3d")["model"], "@cube");
    r.ok("prefab_detach", json!({ "id": b }));
    assert!(
        r.err("prefab_info", json!({ "id": b }))
            .contains("n'est pas un objet posé")
    );
}

#[test]
fn an_object_built_in_the_scene_becomes_a_prefab() {
    let mut r = Rig::new("depuis");
    let post = r.ok("create_entity", json!({ "components": {
        "Name": "lampadaire", "Transform3d": { "translation": [4, 0, 2] }, "Model3d": { "model": "@cylindre" },
        "Script": { "path": "porte.luau" }, "Data": { "allumée": true } } }));
    r.ok(
        "create_entity",
        json!({ "components": {
        "Name": "ampoule", "Transform3d": { "translation": [4, 3, 2] }, "PointLight": {},
        "Parent": { "id": post["id"] } } }),
    );
    let rel = "prefabs/lampadaire.seprefab";
    let made = r.ok(
        "prefab_assemble",
        json!({ "path": rel, "from": post["id"], "description": "Lampadaire" }),
    );
    assert_eq!(made["placed_ids"], json!([post["id"]]));
    assert_eq!(made["settings"]["allumée"]["value"], true);
    let placed = r.ok(
        "prefab_instantiate",
        json!({ "path": rel, "name": "l2", "transform": { "translation": [0, 0, 0] } }),
    );
    let bulb = r.part(&placed["ids"][0], "ampoule");
    assert_eq!(
        r.component(&bulb, "Transform3d")["translation"],
        json!([0.0, 3.0, 0.0])
    );
    let info = r.ok("prefab_info", json!({ "id": post["id"] }));
    assert_eq!(info["differences"], json!([]));
}
