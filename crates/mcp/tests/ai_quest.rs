//! Validation phase 43 : l'IA termine une quête toute seule et rédige un rapport de bugs.
//!
//! L'« IA » de ce test est un agent minimal qui n'utilise **que les outils MCP**, comme
//! le ferait un LLM : `read_ui` pour lire l'objectif, `observe` pour voir où aller,
//! `press_action` pour marcher et interagir comme un joueur, `view_from` / `record_video`
//! pour regarder, puis `playtest_report`. Il teste aussi en explorateur : il appuie sur
//! « interact » en chemin, ce qui révèle le bug volontaire de la démo (la clé se ramasse
//! de trop loin).

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};

use se_command::CommandHistory;
use se_core::Engine;
use se_mcp::{
    McpLog, McpRequest, RunState, ScreenshotRequest, ToolContent, ToolContext, handle_request,
};
use se_script::{ScriptActions, ScriptHost, register_script_component, run_scripts};
use serde_json::{Value, json};

struct Rig {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    assets: PathBuf,
    shots: usize,
}

/// Fausse capture (pas de GPU dans ce test) : une image unie dont la teinte suit le tick.
fn fake_capture(engine: &mut Engine, req: &ScreenshotRequest) -> Result<Vec<u8>, String> {
    #[allow(clippy::cast_possible_truncation)]
    let shade = (engine.tick_count() % 255) as u8;
    let img =
        image::RgbaImage::from_pixel(req.width, req.height, image::Rgba([shade, 40, 60, 255]));
    let mut png = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    Ok(png)
}

impl Rig {
    fn call_full(&mut self, tool: &str, args: Value) -> Result<Vec<ToolContent>, String> {
        let (request, mut rx) = McpRequest::new("ia-testeuse", tool, args);
        let mut capture = fake_capture;
        let mut ctx = ToolContext {
            engine: &mut self.engine,
            history: &mut self.history,
            run: &mut self.run,
            log: &mut self.log,
            assets_root: &self.assets,
            screenshot: Some(&mut capture),
            asset_server: None,
        };
        handle_request(&mut ctx, request);
        let out = rx.try_recv().unwrap();
        if let Ok(content) = &out {
            self.shots += content
                .iter()
                .filter(|c| matches!(c, ToolContent::Png(_)))
                .count();
        }
        out
    }

    fn call(&mut self, tool: &str, args: Value) -> Result<String, String> {
        self.call_full(tool, args).map(|content| {
            content
                .into_iter()
                .filter_map(|c| match c {
                    ToolContent::Text(t) => Some(t),
                    ToolContent::Json(v) => Some(v.to_string()),
                    ToolContent::Png(_) => None,
                })
                .collect::<Vec<_>>()
                .join("\n")
        })
    }

    /// Dernier bloc JSON d'une réponse.
    fn json(&mut self, tool: &str, args: Value) -> Value {
        let text = self.call(tool, args).unwrap();
        let start = text.find("\n{").map_or(0, |i| i + 1);
        serde_json::from_str(&text[start..]).unwrap_or_else(|e| panic!("{tool} : {e} : {text}"))
    }
}

fn demo_assets() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/quete/assets")
}

/// Copie la démo dans un dossier temporaire (le rapport et la vidéo y sont écrits).
fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let path = entry.unwrap().path();
        let dest = to.join(path.file_name().unwrap());
        if path.is_dir() {
            copy_dir(&path, &dest);
        } else {
            std::fs::copy(&path, &dest).unwrap();
        }
    }
}

fn rig() -> Rig {
    let assets = std::env::temp_dir().join(format!("se_ai_quest_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&assets);
    copy_dir(&demo_assets(), &assets);
    let mut engine = Engine::new(20.0).unwrap();
    register_script_component(&mut engine.registry).unwrap();
    let host = ScriptHost::new(assets.join("scripts"), engine.registry.clone()).unwrap();
    engine.world.insert_non_send(host);
    engine.add_fixed_systems(run_scripts);
    // Actions d'input.toml, comme GameIo dans le client.
    let input: toml::Table =
        toml::from_str(&std::fs::read_to_string(assets.join("input.toml")).unwrap()).unwrap();
    let names: Vec<String> = input["actions"]
        .as_table()
        .unwrap()
        .keys()
        .cloned()
        .collect();
    engine.world.insert_resource(ScriptActions::new(names));
    Rig {
        engine,
        history: CommandHistory::default(),
        run: RunState { paused: true },
        log: McpLog::default(),
        assets,
        shots: 0,
    }
}

/// Ce que l'IA déduit de l'objectif affiché : le nom de l'entité à rejoindre.
fn target_of(objective: &str) -> Option<&'static str> {
    [("clé", "cle"), ("porte", "porte"), ("gardien", "gardien")]
        .into_iter()
        .find(|(word, _)| objective.contains(word))
        .map(|(_, name)| name)
}

#[test]
fn ai_finishes_the_quest_and_reports_bugs() {
    let mut ai = rig();
    ai.call("load_scene", json!({ "path": "scenes/quete.sescene" }))
        .unwrap();
    let found = ai.json("query_entities", json!({ "name_contains": "joueur" }));
    let me = found["entities"][0]["id"].as_u64().unwrap();
    let actions = ai.call("list_input_actions", json!({})).unwrap();
    assert!(actions.contains("interact"), "{actions}");

    // Premier regard : vue du dessus et vue personnage, interface.
    ai.call("view_from", json!({ "view": "top" })).unwrap();
    ai.call("view_from", json!({ "view": "character", "target": me }))
        .unwrap();
    let err = ai
        .call("view_from", json!({ "view": "character" }))
        .unwrap_err();
    assert!(err.contains("target"), "{err}");

    let mut steps: Vec<String> = Vec::new();
    let mut bugs: Vec<Value> = Vec::new();
    let mut objective = String::new();
    for _round in 0..200 {
        let ui = ai.json("read_ui", json!({}));
        let current = ui["labels"]
            .as_array()
            .unwrap()
            .iter()
            .find(|l| l["role"] == "objectif")
            .map(|l| l["text"].as_str().unwrap().to_owned())
            .expect("objectif affiché");
        if current != objective {
            steps.push(format!("Objectif lu à l'écran : « {current} »"));
            objective = current;
        }
        if objective.contains("terminée") {
            break;
        }
        let target = target_of(&objective).expect("objectif compréhensible");
        let seen = ai.json("observe", json!({ "id": me, "radius": 40 }));
        let Some(thing) = seen["around"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["name"] == target)
            .cloned()
        else {
            panic!("« {target} » invisible : {seen}");
        };
        let [dx, dy] = [
            thing["offset"][0].as_f64().unwrap(),
            thing["offset"][1].as_f64().unwrap(),
        ];
        let dist = thing["distance"].as_f64().unwrap();
        // Arrivé (ou bloqué contre la porte) : interagir.
        let mut held: Vec<&str> = Vec::new();
        if dx > 0.3 {
            held.push("move_right");
        } else if dx < -0.3 {
            held.push("move_left");
        }
        if dy > 0.3 {
            held.push("move_up");
        } else if dy < -0.3 {
            held.push("move_down");
        }
        let blocked = target == "porte" && dist < 0.8;
        if held.is_empty() || blocked {
            ai.call(
                "press_action",
                json!({ "actions": ["interact"], "mouse": [1.5, -2.0] }),
            )
            .unwrap();
            let aimed = ai.engine.world.resource::<se_core::MousePoint>().0;
            assert_eq!(aimed, Some([1.5, -2.0]));
            steps.push(format!(
                "Arrivé à {dist:.1} m de « {target} », appui sur interact"
            ));
        } else {
            ai.call(
                "press_action",
                json!({ "actions": held, "ticks": 3, "watch": me }),
            )
            .unwrap();
            // Testeur explorateur : il essaie d'interagir en chemin.
            ai.call("press_action", json!({ "actions": ["interact"] }))
                .unwrap();
        }
        // L'objectif a-t-il changé de loin ?
        let ui = ai.json("read_ui", json!({}));
        let changed = ui["labels"]
            .as_array()
            .unwrap()
            .iter()
            .any(|l| l["role"] == "objectif" && l["text"] != objective.as_str());
        if changed && dist > 2.0 {
            bugs.push(json!({
                "title": format!("« {target} » utilisable de trop loin"),
                "severity": "mineur",
                "steps": format!("Marcher vers « {target} » en appuyant sur interact"),
                "expected": "Interaction à moins de 1,5 m, comme la porte et le gardien",
                "actual": format!("Interaction réussie à {dist:.1} m"),
            }));
        }
    }
    assert!(
        objective.contains("terminée"),
        "quête non terminée : {objective}"
    );
    let ui = ai.call("read_ui", json!({})).unwrap();
    assert!(ui.contains("Le village est sauvé"), "{ui}");

    // Une courte vidéo de fin, puis le rapport.
    let video = ai
        .call("record_video", json!({ "ticks": 20, "frames": 4, "view": "character", "target": me, "path": "captures/fin.gif" }))
        .unwrap();
    assert!(video.contains("captures/fin.gif"), "{video}");
    let gif = std::fs::read(ai.assets.join("captures/fin.gif")).unwrap();
    assert_eq!(&gif[..3], b"GIF");
    assert_eq!(
        bugs.len(),
        1,
        "le bug volontaire (clé ramassée de loin) doit être trouvé"
    );
    let report = ai
        .call(
            "playtest_report",
            json!({
                "title": "Playtest IA — La clé du gardien",
                "result": "quête terminée",
                "summary": "L'IA a lu l'objectif à l'écran, s'est orientée avec observe et a joué avec les actions d'input.toml.",
                "steps": steps,
                "bugs": bugs,
            }),
        )
        .unwrap();
    assert!(report.contains("1 bug(s)"), "{report}");
    let md = std::fs::read_to_string(ai.assets.join("reports/playtest.md")).unwrap();
    assert!(md.contains("quête terminée"));
    assert!(md.contains("utilisable de trop loin"));
    assert!(md.contains("Objectif lu à l'écran"));
    assert!(ai.shots >= 3, "l'IA a regardé la scène");
    // Le rapport est annulable comme tout le reste.
    let again = ai
        .call("playtest_report", json!({ "title": "x" }))
        .unwrap_err();
    assert!(again.contains("confirm"), "{again}");
    if let Ok(dir) = std::env::var("SE_REPORT_DIR") {
        std::fs::copy(
            ai.assets.join("reports/playtest.md"),
            Path::new(&dir).join("playtest.md"),
        )
        .unwrap();
    }
}
