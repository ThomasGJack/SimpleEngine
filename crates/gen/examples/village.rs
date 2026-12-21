//! Démo phase 46 : génère 20 objets 3D depuis du texte et les place dans le village 3D.
//! Écrit `village_genere.png` (et le dossier d'assets utilisé) dans le dossier donné.
//!
//! `cargo run -p se_gen --example village -- <dossier>`

use std::path::PathBuf;

use anyhow::Result;
use client::capture::Capturer;
use se_core::Engine;
use se_gen::{BuiltinGenerator, ModelRequest, StyleGuide, generate_model_files};
use se_mcp::ScreenshotRequest;
use se_render::TextureFilter;
use serde_json::json;

const PROMPTS: [(&str, &str); 20] = [
    ("chene", "un grand chêne"),
    ("sapin", "un sapin"),
    ("buisson", "un buisson"),
    ("rocher", "un rocher"),
    ("maison", "une maison de village"),
    ("tour", "une tour de guet"),
    ("puits", "un vieux puits"),
    ("tonneau", "un tonneau"),
    ("caisse", "une caisse"),
    ("coffre", "un coffre"),
    ("cloture", "une clôture"),
    ("lampadaire", "un lampadaire"),
    ("banc", "un banc"),
    ("table", "une table"),
    ("charrette", "une charrette"),
    ("tente", "une tente de marchand"),
    ("fontaine", "une fontaine"),
    ("champignon", "un champignon géant"),
    ("etal", "un étal de marché"),
    ("villageois", "un villageois"),
];

fn main() -> Result<()> {
    let out = PathBuf::from(
        std::env::args()
            .nth(1)
            .unwrap_or_else(|| "target/village_genere".into()),
    );
    let assets = out.join("assets");
    std::fs::create_dir_all(assets.join("models"))?;
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    std::fs::copy(
        repo.join("models/village.glb"),
        assets.join("models/village.glb"),
    )?;
    let style = StyleGuide::default();
    let mut entities = vec![
        json!({"components": {"Name": "soleil", "DirectionalLight": {"direction": [-0.45, -1.0, -0.35], "intensity": 3.2}}}),
        json!({"components": {"Name": "village", "Model3d": {"model": "models/village.glb"}, "Transform3d": {"translation": [0.0, 0.0, 0.0]}}}),
    ];
    // Placement : une rue en arc autour du village existant.
    for (i, (name, prompt)) in PROMPTS.iter().enumerate() {
        let req = ModelRequest {
            prompt: (*prompt).into(),
            name: (*name).into(),
            seed: i as u64,
            lods: true,
        };
        let entry = generate_model_files(
            &mut BuiltinGenerator,
            &req,
            &style,
            &assets.join("generated"),
        )
        .map_err(anyhow::Error::msg)?;
        let a = i as f32 / 20.0 * std::f32::consts::TAU;
        let r = if i % 2 == 0 { 6.5 } else { 8.5 };
        entities.push(json!({"components": {
            "Name": name,
            "Model3d": {"model": format!("generated/{}", entry.file)},
            "Transform3d": {"translation": [r * a.cos(), 0.0, r * a.sin()], "rotation": [0.0, -a.to_degrees() - 90.0, 0.0]}
        }}));
        println!(
            "{name:12} {:5} triangles, style {}/100",
            entry.triangles, entry.style.score
        );
    }
    let scene = json!({"version": 1, "entities": entities});
    std::fs::write(
        assets.join("village_genere.sescene"),
        serde_json::to_string_pretty(&scene)?,
    )?;
    let mut engine = Engine::new(20.0)?;
    engine.load_scene(assets.join("village_genere.sescene"))?;
    let mut capturer = Capturer::new(assets.clone(), TextureFilter::Linear);
    let png = capturer
        .capture(
            &mut engine,
            &ScreenshotRequest {
                width: 1280,
                height: 720,
                center: None,
                view_height: None,
                eye: Some([15.0, 11.0, 17.0]),
                look_at: Some([0.0, 0.5, 0.0]),
            },
        )
        .map_err(anyhow::Error::msg)?;
    std::fs::write(out.join("village_genere.png"), png)?;
    Ok(())
}
