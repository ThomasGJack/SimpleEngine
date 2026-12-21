//! Démo Blender : un puits et une lanterne construits par des scripts Python Blender, à
//! côté des mêmes objets du générateur intégré, rendus par le moteur.
//! Écrit `blender_puits.png` dans le dossier donné. Nécessite Blender (voir `blender_status`).
//!
//! `cargo run -p se_gen --example blender_puits -- <dossier>`

use std::path::PathBuf;

use anyhow::Result;
use client::capture::Capturer;
use se_core::Engine;
use se_gen::{BlenderProvider, BuiltinGenerator, ModelRequest, StyleGuide, generate_model_files};
use se_mcp::ScreenshotRequest;
use se_render::TextureFilter;
use serde_json::json;

const PUITS: &str = r#"
bpy.ops.mesh.primitive_cylinder_add(vertices=32, radius=0.8, depth=0.9, location=(0, 0, 0.45))
margelle = bpy.context.active_object
bpy.ops.mesh.primitive_cylinder_add(vertices=32, radius=0.62, depth=1.2, location=(0, 0, 0.6))
trou = bpy.context.active_object
m = margelle.modifiers.new("trou", "BOOLEAN"); m.object = trou; m.operation = "DIFFERENCE"
bpy.context.view_layer.objects.active = margelle
bpy.ops.object.modifier_apply(modifier="trou")
bpy.data.objects.remove(trou, do_unlink=True)
b = margelle.modifiers.new("biseau", "BEVEL"); b.width = 0.03; b.segments = 2
se_assign(margelle, "pierre"); se_smooth(margelle)
for x in (-0.72, 0.72):
    bpy.ops.mesh.primitive_cube_add(size=1, location=(x, 0, 1.4), scale=(0.09, 0.09, 1.0))
    se_assign(bpy.context.active_object, "bois")
bpy.ops.mesh.primitive_cylinder_add(vertices=16, radius=0.06, depth=1.5, location=(0, 0, 1.75), rotation=(0, math.pi / 2, 0))
se_assign(bpy.context.active_object, "bois")
bpy.ops.mesh.primitive_cylinder_add(vertices=16, radius=0.16, depth=0.22, location=(0, 0, 1.35))
se_assign(bpy.context.active_object, "bois")
bpy.ops.mesh.primitive_cone_add(vertices=4, radius1=1.25, depth=0.7, location=(0, 0, 2.3), rotation=(0, 0, math.pi / 4))
se_assign(bpy.context.active_object, "toit")
"#;

const LANTERNE: &str = r#"
bpy.ops.mesh.primitive_cylinder_add(vertices=12, radius=0.07, depth=2.6, location=(0, 0, 1.3))
se_assign(bpy.context.active_object, "metal")
bpy.ops.mesh.primitive_torus_add(major_radius=0.35, minor_radius=0.035, location=(0.35, 0, 2.6), rotation=(math.pi / 2, 0, 0))
se_assign(bpy.context.active_object, "metal")
bpy.ops.mesh.primitive_uv_sphere_add(segments=16, ring_count=10, radius=0.17, location=(0.7, 0, 2.35))
se_assign(bpy.context.active_object, "lumiere"); se_smooth(bpy.context.active_object)
bpy.ops.mesh.primitive_cone_add(vertices=8, radius1=0.24, depth=0.18, location=(0.7, 0, 2.55))
se_assign(bpy.context.active_object, "metal")
bpy.ops.mesh.primitive_cylinder_add(vertices=8, radius=0.25, depth=0.12, location=(0, 0, 0.06))
se_assign(bpy.context.active_object, "pierre")
"#;

fn main() -> Result<()> {
    let out = PathBuf::from(
        std::env::args()
            .nth(1)
            .unwrap_or_else(|| "target/blender_puits".into()),
    );
    let assets = out.join("assets");
    let gen_dir = assets.join("generated");
    std::fs::create_dir_all(&gen_dir)?;
    let style = StyleGuide::default();
    let blender = BlenderProvider::detect().map_err(anyhow::Error::msg)?;
    println!("Blender : {}", blender.runner().describe());
    let req = |name: &str, prompt: &str| ModelRequest {
        prompt: prompt.into(),
        name: name.into(),
        seed: 1,
        lods: false,
    };
    let mut entities = vec![
        json!({"components": {"Name": "soleil", "DirectionalLight": {"direction": [-0.45, -1.0, -0.35], "intensity": 3.2}}}),
    ];
    let mut place = |file: &str, x: f32, z: f32| {
        entities.push(json!({"components": {
            "Name": file,
            "Model3d": {"model": format!("generated/{file}")},
            "Transform3d": {"translation": [x, 0.0, z]}
        }}));
    };
    let mut sol = blender.clone().with_script(
        "bpy.ops.mesh.primitive_plane_add(size=1)\nbpy.context.active_object.scale = (14, 10, 1)\nse_assign(bpy.context.active_object, \"terre\")\n",
    );
    let s = generate_model_files(&mut sol, &req("sol", "un sol"), &style, &gen_dir)
        .map_err(anyhow::Error::msg)?;
    place(&s.file, 0.0, 0.0);
    // Rangée du fond : générateur intégré ; devant : Blender.
    let a = generate_model_files(
        &mut BuiltinGenerator,
        &req("puits_integre", "un vieux puits"),
        &style,
        &gen_dir,
    )
    .map_err(anyhow::Error::msg)?;
    place(&a.file, -2.0, -2.5);
    let b = generate_model_files(
        &mut BuiltinGenerator,
        &req("lanterne_integre", "un lampadaire"),
        &style,
        &gen_dir,
    )
    .map_err(anyhow::Error::msg)?;
    place(&b.file, 2.0, -2.5);
    let mut p = blender.clone().with_script(PUITS);
    let c = generate_model_files(
        &mut p,
        &req("puits_blender", "un vieux puits"),
        &style,
        &gen_dir,
    )
    .map_err(anyhow::Error::msg)?;
    place(&c.file, -2.0, 1.5);
    let mut p = blender.with_script(LANTERNE);
    let d = generate_model_files(
        &mut p,
        &req("lanterne_blender", "un lampadaire"),
        &style,
        &gen_dir,
    )
    .map_err(anyhow::Error::msg)?;
    place(&d.file, 2.0, 1.5);
    for e in [&a, &b, &c, &d] {
        println!(
            "{:18} {:5} triangles, style {}/100 ({})",
            e.name, e.triangles, e.style.score, e.provider
        );
    }
    let scene = json!({"version": 1, "entities": entities});
    std::fs::write(
        assets.join("blender.sescene"),
        serde_json::to_string_pretty(&scene)?,
    )?;
    let mut engine = Engine::new(20.0)?;
    engine.load_scene(assets.join("blender.sescene"))?;
    let mut capturer = Capturer::new(assets.clone(), TextureFilter::Linear);
    let png = capturer
        .capture(
            &mut engine,
            &ScreenshotRequest {
                width: 1280,
                height: 720,
                center: None,
                view_height: None,
                eye: Some([0.0, 5.0, 9.5]),
                look_at: Some([0.0, 1.0, -0.5]),
            },
        )
        .map_err(anyhow::Error::msg)?;
    std::fs::write(out.join("blender_puits.png"), png)?;
    Ok(())
}
