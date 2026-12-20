//! Fournisseur Blender : un vrai Blender (exécutable ou module `bpy`) construit un puits
//! depuis un script Python, le modèle revient dans la chaîne (LOD, manifeste, note de
//! style) et se relit avec le lecteur `.glb` du moteur.
//!
//! Sans Blender sur la machine, les tests le disent et passent (Blender est facultatif).

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use se_gen::{
    BlenderProvider, GeneratedManifest, ModelRequest, StyleGuide, find_blender,
    generate_model_files,
};
use se_render::ModelData;

const PUITS: &str = r#"
# Margelle : anneau de pierre
bpy.ops.mesh.primitive_cylinder_add(vertices=24, radius=0.8, depth=0.9, location=(0, 0, 0.45))
margelle = bpy.context.active_object
interieur = bpy.data.objects.new("vide", None)
bpy.ops.mesh.primitive_cylinder_add(vertices=24, radius=0.6, depth=1.2, location=(0, 0, 0.6))
trou = bpy.context.active_object
bool_mod = margelle.modifiers.new("trou", "BOOLEAN")
bool_mod.object = trou
bool_mod.operation = "DIFFERENCE"
bpy.context.view_layer.objects.active = margelle
bpy.ops.object.modifier_apply(modifier="trou")
bpy.data.objects.remove(trou, do_unlink=True)
margelle.name = "margelle"
se_assign(margelle, "pierre")
se_smooth(margelle)
# Deux poteaux et un toit
for x in (-0.7, 0.7):
    bpy.ops.mesh.primitive_cube_add(size=1, location=(x, 0, 1.4), scale=(0.08, 0.08, 1.0))
    se_assign(bpy.context.active_object, "bois")
bpy.ops.mesh.primitive_cone_add(vertices=4, radius1=1.2, depth=0.6, location=(0, 0, 2.2))
toit = bpy.context.active_object
toit.rotation_euler[2] = math.pi / 4
se_assign(toit, "toit")
print("puits construit, graine", SE_SEED)
"#;

fn blender() -> Option<BlenderProvider> {
    let found = find_blender();
    if found.is_none() {
        eprintln!(
            "Blender introuvable : test sauté ({})",
            se_gen::BLENDER_INSTALL_HINT
        );
    }
    found.map(BlenderProvider::new)
}

fn out_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("se_gen_blender_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

#[test]
fn blender_script_builds_a_well_that_the_engine_reads() {
    let Some(provider) = blender() else { return };
    let mut provider = provider.with_script(PUITS);
    let style = StyleGuide::default();
    let dir = out_dir("puits");
    let req = ModelRequest {
        prompt: "un vieux puits en pierre".into(),
        name: "puits".into(),
        seed: 3,
        lods: true,
    };
    let entry = generate_model_files(&mut provider, &req, &style, &dir).unwrap();
    assert_eq!(entry.provider, "blender");
    assert!(entry.triangles > 100, "{} triangles", entry.triangles);
    // Y vers le haut : le puits fait ~2,5 m de haut, 2,4 m de large.
    assert!(
        (2.0..3.0).contains(&entry.size[1]),
        "taille {:?}",
        entry.size
    );
    assert!(!entry.lods.is_empty());
    assert!(entry.style.is_coherent(), "{:?}", entry.style);
    assert!(
        provider.last_log.contains("puits construit, graine 3"),
        "{}",
        provider.last_log
    );

    let data = ModelData::from_glb_file(dir.join(&entry.file)).unwrap();
    assert!(!data.meshes.is_empty());
    let manifest = GeneratedManifest::load_or_new(&dir, &style).unwrap();
    assert_eq!(manifest.models[0].provider, "blender");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn blender_finishes_the_builtin_model() {
    let Some(mut provider) = blender() else {
        return;
    };
    let style = StyleGuide::default();
    let dir = out_dir("tonneau");
    let req = ModelRequest {
        prompt: "un tonneau".into(),
        name: "tonneau".into(),
        seed: 1,
        lods: false,
    };
    let entry = generate_model_files(&mut provider, &req, &style, &dir).unwrap();
    assert_eq!(entry.object, "tonneau");
    assert!(entry.triangles > 0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn blender_script_error_names_the_line() {
    let Some(provider) = blender() else { return };
    let mut provider = provider.with_script("x = 1\ny = 2\ncube_inconnu.location = (0, 0, 0)\n");
    let dir = out_dir("erreur");
    let req = ModelRequest {
        prompt: "rien".into(),
        name: "rien".into(),
        seed: 0,
        lods: false,
    };
    let err = generate_model_files(&mut provider, &req, &StyleGuide::default(), &dir)
        .err()
        .unwrap()
        .to_string();
    assert!(err.contains("line 3"), "{err}");
    assert!(err.contains("cube_inconnu"), "{err}");
    let _ = std::fs::remove_dir_all(&dir);
}
