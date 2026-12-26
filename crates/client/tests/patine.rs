//! Validation phase 172 (Patine) : une matière se crée d'une phrase par MCP, se pose à sa taille
//! réelle, se règle, se modifie nœud par nœud, change pendant la partie et s'annule.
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

struct Session {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    capturer: Capturer,
    root: PathBuf,
}

fn png(reply: &[ToolContent]) -> ImageData {
    reply
        .iter()
        .find_map(|c| match c {
            ToolContent::Png(b) => Some(ImageData::from_png_bytes(b, "réponse").unwrap()),
            _ => None,
        })
        .unwrap()
}

fn info(reply: &[ToolContent]) -> Value {
    reply
        .iter()
        .find_map(|c| match c {
            ToolContent::Text(t) => serde_json::from_str(t).ok(),
            ToolContent::Json(v) => Some(v.clone()),
            ToolContent::Png(_) => None,
        })
        .unwrap()
}

/// Écart moyen entre deux images, sur 255.
fn difference(a: &ImageData, b: &ImageData) -> f64 {
    let sum: u64 = (a.rgba().iter().zip(b.rgba()))
        .map(|(a, b)| u64::from(a.abs_diff(*b)))
        .sum();
    sum as f64 / a.rgba().len() as f64
}

impl Session {
    fn new(name: &str) -> Option<Self> {
        let root = std::env::temp_dir().join(format!("se_patine_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let mut session = Self {
            engine: Engine::new(20.0).unwrap(),
            history: CommandHistory::default(),
            run: RunState::default(),
            log: McpLog::default(),
            capturer: Capturer::new(root.clone(), TextureFilter::Linear),
            root,
        };
        // Sans GPU, la première capture échoue : le test est ignoré.
        let args = json!({"width": 64, "height": 64, "eye": [0, 1, 3], "look_at": [0, 0, 0]});
        match session.call("screenshot", args) {
            Ok(_) => Some(session),
            Err(e) => {
                assert!(
                    std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1"),
                    "GPU requis : {e}"
                );
                eprintln!("ignoré : pas de GPU ({e})");
                None
            }
        }
    }

    fn call(&mut self, tool: &str, args: Value) -> Result<Vec<ToolContent>, String> {
        let (request, rx) = McpRequest::new("ia", tool, args);
        let assets = self.root.clone();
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
        info(
            &self
                .call("create_entity", json!({ "components": components }))
                .unwrap(),
        )["id"]
            .as_u64()
            .unwrap()
    }

    fn model(&mut self, model: &str, at: [f32; 3], scale: [f32; 3]) -> u64 {
        self.create(json!({
            "Model3d": { "model": model },
            "Transform3d": { "translation": at, "scale": scale },
        }))
    }

    fn shot(&mut self, name: &str, eye: [f32; 3], look_at: [f32; 3]) -> ImageData {
        let size = if std::env::var("SE_SHOT_DIR").is_ok() {
            (1280, 720)
        } else {
            (320, 180)
        };
        let reply = self
            .call(
                "screenshot",
                json!({"width": size.0, "height": size.1, "eye": eye, "look_at": look_at}),
            )
            .unwrap();
        let image = png(&reply);
        if let Ok(dir) = std::env::var("SE_SHOT_DIR") {
            std::fs::create_dir_all(&dir).unwrap();
            let path = PathBuf::from(dir).join(format!("{name}.png"));
            std::fs::write(path, image.to_png().unwrap()).unwrap();
        }
        image
    }
}

#[test]
fn a_sentence_makes_a_material_worn_at_its_real_size() {
    let Some(mut s) = Session::new("phrase") else {
        return;
    };
    s.create(json!({
        "DirectionalLight": { "direction": [-0.5, -0.75, -0.6], "intensity": 3.5 }
    }));
    let floor = s.model("@cube", [0.0, -0.1, 0.0], [12.0, 0.2, 8.0]);
    let wall = s.model("@cube", [-1.6, 1.25, -1.5], [4.0, 2.5, 0.3]);
    let low = s.model("@cube", [2.0, 0.5, -0.6], [1.6, 1.0, 0.3]);
    let ball = s.model("@sphere", [0.6, 0.5, 0.9], [1.0, 1.0, 1.0]);
    let view = ([1.2, 1.9, 4.6], [0.0, 0.8, -0.6]);
    let bare = s.shot("0-avant", view.0, view.1);

    let made = s
        .call(
            "patine_from_text",
            json!({ "text": "un mur de briques", "ids": [wall, low], "resolution": 512 }),
        )
        .unwrap();
    let report = info(&made);
    let file = report["file"].as_str().unwrap().to_owned();
    assert_eq!(file, "matieres/un-mur-de-briques.sepatine");
    assert_eq!(report["applied_to"], 2);
    assert_eq!(report["warnings"], json!([]), "{report}");
    for name in ["color.png", "normal.png", "surface.png", "patine.json"] {
        assert!(
            s.root
                .join("matieres/un-mur-de-briques.patine")
                .join(name)
                .is_file(),
            "{name} manque"
        );
    }
    s.call(
        "patine_from_text",
        json!({ "text": "vieux pavés moussus", "ids": [floor], "resolution": 512 }),
    )
    .unwrap();
    s.call(
        "patine_from_text",
        json!({ "text": "métal rouillé", "ids": [ball], "resolution": 512 }),
    )
    .unwrap();
    let dry = s.shot("1-sec", view.0, view.1);
    assert!(difference(&bare, &dry) > 8.0, "matière invisible");

    // La pluie mouille ce mur seul, sans toucher au fichier.
    s.call(
        "patine_apply",
        json!({ "ids": [wall], "file": file, "values": { "wet": 1.0 } }),
    )
    .unwrap();
    let wet = s.shot("2-mouille", view.0, view.1);
    assert!(difference(&dry, &wet) > 1.0, "le réglage ne change rien");
    s.call("undo", json!({})).unwrap();
    let back = s.shot("3-annule", view.0, view.1);
    assert!(
        difference(&dry, &back) < 0.5,
        "annuler ne rend pas l'image de départ : {}",
        difference(&dry, &back)
    );

    let error = s
        .call(
            "patine_apply",
            json!({ "ids": [wall], "file": file, "values": { "humide": 1.0 } }),
        )
        .unwrap_err();
    assert!(error.contains("wet"), "{error}");
    let error = s
        .call("patine_from_text", json!({ "text": "un mur de briques" }))
        .unwrap_err();
    assert!(error.contains("confirm"), "{error}");
    let error = s
        .call("patine_from_text", json!({ "text": "zorglub" }))
        .unwrap_err();
    assert!(error.contains("Briques"), "{error}");
}

#[test]
fn a_graph_is_built_node_by_node_through_mcp() {
    let Some(mut s) = Session::new("graphe") else {
        return;
    };
    let found = info(
        &s.call("patine_nodes", json!({ "search": "brique" }))
            .unwrap(),
    );
    assert!(
        found
            .as_array()
            .unwrap()
            .iter()
            .any(|n| n["name"] == "bricks3"),
        "{found}"
    );
    let details = info(
        &s.call("patine_nodes", json!({ "name": "bricks3" }))
            .unwrap(),
    );
    assert!(
        details["params"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["name"] == "rows")
    );

    let file = "matieres/damier.sepatine";
    let edit = |actions: Value| json!({ "file": file, "actions": actions });
    let done = s
        .call(
            "patine_edit",
            edit(json!([
                { "do": "settings", "resolution": 256, "meters": 1.5 },
                { "do": "add", "type": "bricks3", "name": "Motif", "params": { "rows": 4, "columns": 4 } },
                { "do": "add", "type": "colorize", "name": "Couleurs", "params": { "gradient": [
                    { "pos": 0, "color": "#101010" }, { "pos": 1, "color": "#30a0ff" } ] } },
                { "do": "add", "type": "normal_map2", "name": "Relief" },
                { "do": "connect", "from": "Motif", "to": "Couleurs" },
                { "do": "connect", "from": "Couleurs", "to": "Material", "to_port": "albedo" },
                { "do": "connect", "from": "Motif", "to": "Relief" },
                { "do": "connect", "from": "Relief", "to": "Material", "to_port": "normal" },
                { "do": "control", "name": "joint", "label": "Joint", "value": 0.2,
                  "targets": [{ "node": "Motif", "param": "mortar", "from": 0.0, "to": 0.5 }] }
            ])),
        )
        .unwrap();
    let blue = png(&done);
    let middle = blue
        .pixel(blue.width() / 16 * 3, blue.height() / 8)
        .unwrap();
    assert!(
        middle[2] > middle[0],
        "la brique devrait être bleue : {middle:?}"
    );

    // Une action refusée ne change rien, et dit quoi faire.
    let before = std::fs::read_to_string(s.root.join(file)).unwrap();
    for (action, hint) in [
        (json!({ "do": "add", "type": "brick" }), "bricks3"),
        (
            json!({ "do": "connect", "from": "Couleurs", "to": "Motif" }),
            "boucle",
        ),
        (
            json!({ "do": "set", "node": "Motif", "params": { "lignes": 3 } }),
            "rows",
        ),
        (
            json!({ "do": "set", "node": "Mur", "params": { "rows": 3 } }),
            "Couleurs",
        ),
        (
            json!({ "do": "connect", "from": "Motif", "to": "Material", "to_port": "couleur" }),
            "albedo",
        ),
    ] {
        let error = s
            .call(
                "patine_edit",
                edit(json!([{ "do": "settings", "meters": 3.0 }, action])),
            )
            .unwrap_err();
        assert!(error.contains(hint), "{error}");
    }
    assert_eq!(std::fs::read_to_string(s.root.join(file)).unwrap(), before);

    let node = s
        .call(
            "patine_preview",
            json!({ "file": file, "node": "Motif", "size": 128 }),
        )
        .unwrap();
    assert_eq!(png(&node).width(), 128);
    let read = info(&s.call("patine_read", json!({ "file": file })).unwrap());
    assert_eq!(read["nodes"].as_array().unwrap().len(), 4, "{read}");

    // Aller-retour par le format de Material Maker.
    s.call(
        "patine_export",
        json!({ "file": file, "to": "damier.ptex" }),
    )
    .unwrap();
    s.call(
        "patine_import",
        json!({ "file": "matieres/retour.sepatine", "source": "damier.ptex" }),
    )
    .unwrap();
    let show = |s: &mut Session, file: &str| {
        let args = json!({ "file": file, "map": "color", "size": 256 });
        png(&s.call("patine_preview", args).unwrap())
    };
    let (a, b) = (show(&mut s, file), show(&mut s, "matieres/retour.sepatine"));
    assert!(difference(&a, &b) < 1.0, "l'aller-retour change l'image");
}

#[test]
fn a_value_changed_by_the_game_shows_up_without_stopping() {
    let Some(mut s) = Session::new("vivant") else {
        return;
    };
    s.create(json!({ "DirectionalLight": { "direction": [-0.4, -0.6, -0.7] } }));
    let wall = s.model("@cube", [0.0, 1.0, 0.0], [3.0, 2.0, 0.2]);
    s.call(
        "patine_from_text",
        json!({ "text": "mur de pierres", "file": "mur.sepatine", "ids": [wall], "resolution": 256 }),
    )
    .unwrap();
    let view = ([0.0, 1.0, 3.0], [0.0, 1.0, 0.0]);
    let dry = s.shot("vivant-sec", view.0, view.1);
    // Comme un script : seul le composant change.
    s.call(
        "set_component",
        json!({ "id": wall, "component": "Material3d",
                "value": { "patine": { "file": "mur.sepatine", "values": { "snow": 1.0 } } } }),
    )
    .unwrap();
    let mut change = 0.0;
    for _ in 0..200 {
        change = difference(&dry, &s.shot("vivant-neige", view.0, view.1));
        if change > 5.0 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert!(change > 5.0, "la neige n'arrive pas : {change}");

    // Le fichier est modifié à la main : l'objet suit.
    let before = s.shot("vivant-neige", view.0, view.1);
    let path = s.root.join("mur.sepatine");
    let text = std::fs::read_to_string(&path).unwrap();
    let mut data: Value = serde_json::from_str(&text).unwrap();
    data["meters"] = json!(0.8);
    std::fs::write(&path, data.to_string()).unwrap();
    let follows = (0..20).any(|_| {
        std::thread::sleep(std::time::Duration::from_millis(100));
        difference(&before, &s.shot("vivant-petit", view.0, view.1)) > 0.5
    });
    assert!(follows, "fichier modifié ignoré");
}

#[test]
fn hollows_come_with_the_sentence_and_are_set_in_metres() {
    let Some(mut s) = Session::new("creux") else {
        return;
    };
    // Coupé en qualité basse, celle d'une machine sans vraie carte graphique.
    s.create(json!({ "RenderSettings": { "quality": "high" } }));
    s.create(json!({
        "DirectionalLight": { "direction": [-0.7, -0.5, -0.35], "intensity": 3.5 }
    }));
    let floor = s.model("@cube", [0.0, -0.1, 0.0], [6.0, 0.2, 6.0]);
    let made = info(
        &s.call(
            "patine_from_text",
            json!({ "text": "pavés", "ids": [floor], "resolution": 512 }),
        )
        .unwrap(),
    );
    assert!((made["depth"].as_f64().unwrap() - 0.03).abs() < 1e-6);
    assert_eq!(made["warnings"], json!([]));
    let view = ([0.2, 0.55, 2.6], [0.0, 0.0, 1.5]);
    let hollow = s.shot("creux-1-paves", view.0, view.1);

    // Coupé dans les effets, puis à zéro dans la matière : la même image plate.
    let effect = |on: bool| json!({ "effect": "relief", "settings": { "enabled": on } });
    s.call("set_render_effect", effect(false)).unwrap();
    let flat = s.shot("creux-2-coupe", view.0, view.1);
    assert!(difference(&hollow, &flat) > 1.0, "creux invisible");
    s.call("set_render_effect", effect(true)).unwrap();
    let file = made["file"].as_str().unwrap();
    let depth = |d: f64| json!({ "file": file, "actions": [{ "do": "settings", "depth": d }] });
    s.call("patine_edit", depth(0.0)).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let zero = s.shot("creux-3-zero", view.0, view.1);
    assert!(difference(&flat, &zero) < 0.5, "creux nul mais visible");

    // Plus profond : seule la fiche change, l'image suit.
    s.call("patine_edit", depth(0.03)).unwrap();
    let folder = s.root.join("matieres/paves.patine");
    let color = std::fs::metadata(folder.join("color.png")).unwrap().len();
    s.call("patine_edit", depth(0.08)).unwrap();
    assert_eq!(
        std::fs::metadata(folder.join("color.png")).unwrap().len(),
        color
    );
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let deep = s.shot("creux-4-profond", view.0, view.1);
    assert!(difference(&hollow, &deep) > 1.0, "profondeur sans effet");
    let read = info(&s.call("patine_read", json!({ "file": file })).unwrap());
    assert!((read["depth"].as_f64().unwrap() - 0.08).abs() < 1e-6);

    let error = s.call("patine_edit", depth(3.0)).unwrap_err();
    assert!(error.contains("0.4"), "{error}");
}

#[test]
fn a_model_gets_hollows_from_its_own_normal_map() {
    let Some(mut s) = Session::new("modele") else {
        return;
    };
    let car = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../render/tests/matieres/voiture.glb"
    );
    std::fs::copy(car, s.root.join("voiture.glb")).unwrap();
    // Coupé en qualité basse, celle d'une machine sans vraie carte graphique.
    s.create(json!({ "RenderSettings": { "quality": "high" } }));
    s.create(json!({
        "DirectionalLight": { "direction": [-0.7, -0.5, -0.35], "intensity": 3.5 }
    }));
    s.model("voiture.glb", [0.0; 3], [1.0; 3]);
    let view = ([2.6, 0.45, 2.9], [1.6, 0.0, 1.6]);
    let flat = s.shot("modele-1-plat", view.0, view.1);
    let carve = |depth: f64| json!({ "path": "voiture.glb", "material": "Sol", "depth": depth, "confirm": true });
    let error = s
        .call(
            "model_relief",
            json!({ "path": "voiture.glb", "material": "Sol", "depth": 0.05 }),
        )
        .unwrap_err();
    assert!(error.contains("confirm"), "{error}");
    let reply = s.call("model_relief", carve(0.05)).unwrap();
    png(&reply);
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let hollow = s.shot("modele-2-creux", view.0, view.1);
    assert!(difference(&flat, &hollow) > 0.5, "creux invisible");
    let info = info(
        &s.call("inspect_model", json!({ "path": "voiture.glb" }))
            .unwrap(),
    );
    let ground = (info["material_details"].as_array().unwrap().iter())
        .find(|m| m["name"] == "Sol")
        .unwrap();
    assert!(ground["hollow"].as_f64().unwrap() > 0.0, "{ground}");
    s.call("undo", json!({})).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let back = s.shot("modele-3-annule", view.0, view.1);
    assert!(
        difference(&flat, &back) < 0.5,
        "annuler ne remet pas le sol"
    );
}
