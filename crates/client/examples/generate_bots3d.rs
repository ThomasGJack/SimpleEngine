//! Génère une scène 3D de bots animés (phase 18).
//!
//! `cargo run -p client --example generate_bots3d -- assets/scenes/bots3d.sescene [N]`
//!
//! Chaque bot : modèle `personnage.glb`, animation « marche », capsule physique cinématique,
//! script `bot_marche.luau` qui le fait marcher en rond.

use anyhow::{Context, Result};
use serde_json::{Value, json};

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let out = args.first().context("chemin de sortie manquant")?;
    let count: usize = args.get(1).map_or(Ok(200), |s| s.parse()).context("N")?;
    let mut entities: Vec<Value> = vec![
        json!({"components": {"Name": "camera",
            "Transform3d": {"translation": [0.0, 22.0, 46.0]},
            "Camera3d": {"fov": 50.0, "far": 400.0, "target": [0.0, 0.0, 2.0]}}}),
        json!({"components": {"Name": "soleil",
            "DirectionalLight": {"direction": [-0.35, -1.0, -0.45], "intensity": 3.0}}}),
        json!({"components": {"Name": "sol",
            "Transform3d": {"translation": [0.0, 0.0, 0.0]},
            "Model3d": {"model": "models/sol.glb"},
            "Collider3d": {"shape": {"box": {"half_extents": [60.0, 0.01, 60.0]}}}}}),
        json!({"components": {"Name": "village",
            "Transform3d": {"translation": [0.0, 0.02, -36.0]},
            "Model3d": {"model": "models/village.glb"}}}),
    ];
    for i in 0..count {
        let (x, z) = (((i % 20) as f32 - 9.5) * 5.0, ((i / 20) as f32 - 5.0) * 5.0);
        entities.push(json!({"components": {
            "Name": format!("bot {i}"),
            "Transform3d": {"translation": [x, 0.0, z]},
            "Model3d": {"model": "models/personnage.glb",
                        "tint": [0.6 + (i % 3) as f32 * 0.2, 0.8, 1.0 - (i % 4) as f32 * 0.15, 1.0]},
            "Animator": {"clip": "marche", "time": (i as f32 * 0.37) % 1.0},
            "RigidBody3d": {"kind": "kinematic"},
            "Collider3d": {"shape": {"capsule": {"half_height": 0.6, "radius": 0.3}}},
            "Script": {"path": "bot_marche.luau"}
        }}));
    }
    let scene = json!({"version": 1, "entities": entities});
    std::fs::write(out, serde_json::to_string_pretty(&scene)?)?;
    println!("{count} bots écrits dans {out}");
    Ok(())
}
