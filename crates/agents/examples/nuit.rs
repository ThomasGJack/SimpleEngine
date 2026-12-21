//! Démo du mode nuit : quatre agents (faux modèle scripté, aucune clé API) travaillent en
//! parallèle sur un petit village 2D. Écrit dans le dossier donné (défaut `target/nuit`) :
//! `avant.png`, `apres.png`, `rapport.md` et `session.json`.
//!
//! `cargo run -p se_agents --example nuit -- <dossier>`

use std::path::PathBuf;

use anyhow::{Context, Result};
use client::capture::Capturer;
use se_agents::{
    EngineExecutor, MAIN_BRANCH, NightPlan, SceneBranches, ScriptedProvider, ToolCall, run_night,
};
use se_core::SceneFile;
use se_mcp::ScreenshotRequest;
use se_render::TextureFilter;
use serde_json::{Value, json};

fn sprite(name: &str, image: &str, pos: [f64; 2], size: [f64; 2], color: [f64; 4]) -> Value {
    json!({"Name": name, "Transform": {"translation": pos},
           "Sprite": {"image": image, "size": size, "color": color}})
}

fn create(components: Value) -> ToolCall {
    ToolCall::new("create_entity", json!({ "components": components }))
}

fn tree(name: &str, x: f64) -> Vec<ToolCall> {
    vec![
        create(sprite(
            &format!("{name}_tronc"),
            "test/box_16.png",
            [x, 0.9],
            [0.4, 1.2],
            [0.45, 0.3, 0.15, 1.0],
        )),
        create(sprite(
            name,
            "test/circle_32.png",
            [x, 2.0],
            [1.6, 1.6],
            [0.2, 0.65, 0.25, 1.0],
        )),
    ]
}

fn check(scene: &SceneFile) -> Result<(), String> {
    for e in &scene.entities {
        let name = e
            .components
            .get("Name")
            .and_then(Value::as_str)
            .ok_or("entité sans Name")?;
        let y = e.components["Transform"]["translation"][1]
            .as_f64()
            .unwrap_or(0.0);
        if y < -1.0 {
            return Err(format!("« {name} » sous le sol (y = {y})"));
        }
    }
    Ok(())
}

const PLAN: &str = r#"
version = 1
[[agents]]
name = "batisseur"
role = "level_design"
task = "Plante trois arbres autour de la maison."
[[agents]]
name = "decorateur"
role = "art"
task = "Donne un toit rouge à la maison."
[[agents]]
name = "testeur"
role = "qa"
task = "Avance 20 ticks et lis les logs."
[[agents]]
name = "maladroit"
role = "level_design"
task = "Ajoute un puits."
"#;

fn main() -> Result<()> {
    let out = PathBuf::from(
        std::env::args()
            .nth(1)
            .unwrap_or_else(|| "target/nuit".into()),
    );
    std::fs::create_dir_all(&out)?;
    let assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let initial: SceneFile = serde_json::from_value(json!({"version": 1, "entities": [
        {"components": sprite("ciel", "test/box_16.png", [0.0, 3.0], [16.0, 8.0], [0.55, 0.75, 0.95, 1.0])},
        {"components": sprite("sol", "test/box_16.png", [0.0, -0.5], [16.0, 1.0], [0.35, 0.55, 0.2, 1.0])},
        {"components": sprite("maison", "test/box_16.png", [0.0, 1.0], [2.5, 2.0], [0.85, 0.8, 0.7, 1.0])},
        {"components": sprite("toit", "test/box_16.png", [0.0, 2.3], [3.0, 0.6], [0.5, 0.5, 0.5, 1.0])}
    ]}))?;
    let dir = out.join("branches");
    let _ = std::fs::remove_dir_all(&dir);
    let branches = SceneBranches::open(&dir, &initial)?;
    let plan = NightPlan::from_toml_str(PLAN).map_err(anyhow::Error::msg)?;
    let tasks = plan.tasks(|a| {
        let turns = match a.name.as_str() {
            "batisseur" => vec![
                tree("arbre1", -4.0),
                tree("arbre2", 3.5),
                tree("arbre3", 5.5),
            ],
            "decorateur" => vec![vec![ToolCall::new(
                "set_component",
                json!({"id": 4, "name": "Sprite", "value": {"image": "test/box_16.png",
                       "size": [3.0, 0.6], "color": [0.8, 0.15, 0.1, 1.0]}}),
            )]],
            "testeur" => vec![vec![
                ToolCall::new("pause", json!({})),
                ToolCall::new("step", json!({"n": 20})),
                ToolCall::new("get_logs", json!({})),
            ]],
            _ => vec![vec![create(sprite(
                "puits",
                "test/circle_32.png",
                [-2.0, -2.0],
                [1.0, 1.0],
                [0.3, 0.3, 0.8, 1.0],
            ))]],
        };
        Box::new(ScriptedProvider::from_calls(turns))
    });

    let mut capturer = Capturer::new(assets.clone(), TextureFilter::Nearest);
    let request = ScreenshotRequest {
        width: 640,
        height: 360,
        center: Some([0.0, 2.0]),
        view_height: Some(7.0),
        eye: None,
        look_at: None,
    };
    let mut shot = |scene: &SceneFile, file: &str| -> Result<()> {
        let mut exec =
            EngineExecutor::with_scene(assets.clone(), scene).map_err(anyhow::Error::msg)?;
        let png = capturer
            .capture(&mut exec.engine, &request)
            .map_err(anyhow::Error::msg)?;
        std::fs::write(out.join(file), png).with_context(|| file.to_owned())
    };
    shot(&branches.load(MAIN_BRANCH)?, "avant.png")?;

    let report = run_night(
        &branches,
        tasks,
        |s| EngineExecutor::with_scene(assets.clone(), s),
        check,
    );
    shot(&branches.load(MAIN_BRANCH)?, "apres.png")?;
    let md = report.to_markdown();
    std::fs::write(out.join("rapport.md"), &md)?;
    report.session.save(&out.join("session.json"))?;
    println!("{md}");
    Ok(())
}
