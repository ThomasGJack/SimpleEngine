//! Outil `inspect_model` : ce que contient un `.glb` (taille, maillages, matériaux, os,
//! animations), sans GPU. Sert à l'IA pour placer un modèle à la bonne échelle et choisir
//! le nom d'un clip pour le composant `Animator`.

use std::path::Path;

use serde_json::{Value, json};

/// Résumé JSON d'un fichier `.glb`.
///
/// # Errors
/// Fichier absent ou pas un glTF binaire valide (message lisible).
pub fn inspect_glb(path: &Path, rel: &str) -> Result<Value, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("modèle « {rel} » illisible : {e}"))?;
    let gltf = se_anim::glb::open_glb(&bytes).map_err(|e| {
        format!("modèle « {rel} » invalide ({e}) ; seul le glTF binaire (.glb) est accepté")
    })?;
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    let mut triangles = 0usize;
    for mesh in gltf.meshes() {
        for primitive in mesh.primitives() {
            let bounds = primitive.bounding_box();
            for i in 0..3 {
                min[i] = min[i].min(bounds.min[i]);
                max[i] = max[i].max(bounds.max[i]);
            }
            triangles += primitive.indices().map_or_else(
                || {
                    primitive
                        .get(&gltf::Semantic::Positions)
                        .map_or(0, |a| a.count())
                },
                |a| a.count(),
            ) / 3;
        }
    }
    let bounds = if min[0].is_finite() {
        json!({ "min": min, "max": max,
                "size": [max[0] - min[0], max[1] - min[1], max[2] - min[2]] })
    } else {
        Value::Null
    };
    let animations: Vec<Value> = gltf
        .animations()
        .enumerate()
        .map(|(i, a)| {
            let duration = a
                .channels()
                .filter_map(|c| {
                    c.sampler()
                        .input()
                        .max()
                        .and_then(|m| m.as_array()?.first()?.as_f64())
                })
                .fold(0.0, f64::max);
            json!({ "name": a.name().map_or_else(|| format!("animation {i}"), str::to_owned),
                    "duration": duration })
        })
        .collect();
    let joints: Vec<&str> = gltf
        .skins()
        .flat_map(|s| {
            s.joints()
                .map(|j| j.name().unwrap_or("?"))
                .collect::<Vec<_>>()
        })
        .collect();
    Ok(json!({
        "path": rel,
        "meshes": gltf.meshes().map(|m| m.name().unwrap_or("?").to_owned()).collect::<Vec<_>>(),
        "triangles": triangles,
        "materials": gltf.materials().map(|m| m.name().unwrap_or("?").to_owned()).collect::<Vec<_>>(),
        "bounds_m": bounds,
        "joints": joints,
        "animations": animations,
        "hint": "Repère Y vers le haut, 1 unité = 1 m. Placer : {\"Model3d\": {\"model\": chemin}, \"Transform3d\": {...}} ; animer : {\"Animator\": {\"clip\": nom}}."
    }))
}
