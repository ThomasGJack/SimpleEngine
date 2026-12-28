//! Outil `inspect_model` : ce que contient un `.glb` (taille, maillages, matériaux, os,
//! animations), sans GPU. Sert à l'IA pour placer un modèle à la bonne échelle et choisir
//! le nom d'un clip pour le composant `Animator`.

use std::path::Path;

use serde_json::{Value, json};

/// Ce que le moteur montre d'une matière : ses cartes et ses réglages hors du cas courant.
fn material(m: &se_render::MaterialData) -> Value {
    let maps = &m.maps;
    let mut shown = Vec::new();
    if m.base_color_texture.is_some() {
        shown.push("couleur");
    }
    if maps.normal.is_some() {
        shown.push("relief");
    }
    if maps.has_roughness {
        shown.push("rugosité et métal");
    }
    if maps.occlusion > 0.0 {
        shown.push("occlusion");
    }
    if maps.emissive.is_some() {
        shown.push("émission");
    }
    let mut info = json!({
        "name": m.name,
        "maps": shown,
        "base_color": m.base_color,
        "metallic": m.metallic,
        "roughness": m.roughness,
        "emissive": m.emissive,
    });
    let mut set = |key: &str, value: Value| {
        info[key] = value;
    };
    if maps.hollow() > 0.0 {
        set("hollow", json!(maps.hollow()));
    }
    if maps.coat > 0.0 {
        set("clearcoat", json!(maps.coat));
        set("clearcoat_roughness", json!(maps.coat_roughness));
    }
    if maps.transmission > 0.0 {
        set("transmission", json!(maps.transmission));
        set("ior", json!(maps.ior));
    }
    match maps.alpha {
        se_render::AlphaMode::Plain => {}
        se_render::AlphaMode::Cut(limit) => set("alpha_cutoff", json!(limit)),
        se_render::AlphaMode::Blend => set("alpha", json!("transparent")),
    }
    if maps.unlit {
        set("unlit", json!(true));
    }
    info
}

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
    // Lu comme par le jeu : ce qui est dit ici est ce qui s'affichera.
    let model = se_render::ModelData::from_glb_bytes(&bytes, rel).map_err(|e| format!("{e}"))?;
    let vertex_colors = model
        .meshes
        .iter()
        .flat_map(|m| &m.detail)
        .any(|v| v.color != u32::MAX);
    let details: Vec<Value> = model.materials.iter().map(material).collect();
    Ok(json!({
        "path": rel,
        "meshes": gltf.meshes().map(|m| m.name().unwrap_or("?").to_owned()).collect::<Vec<_>>(),
        "triangles": triangles,
        "materials": gltf.materials().map(|m| m.name().unwrap_or("?").to_owned()).collect::<Vec<_>>(),
        "material_details": details,
        "vertex_colors": vertex_colors,
        "images": model.images.iter().map(|i| json!([i.width(), i.height()])).collect::<Vec<_>>(),
        "warnings": model.notes,
        "bounds_m": bounds,
        "joints": joints,
        "animations": animations,
        "hint": "Repère Y vers le haut, 1 unité = 1 m. Placer : {\"Model3d\": {\"model\": chemin}, \"Transform3d\": {...}} ; animer : {\"Animator\": {\"clip\": nom}}."
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_maps_of_each_material_are_listed() {
        let path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../render/tests/matieres/voiture.glb");
        let info = inspect_glb(&path, "voiture.glb").unwrap();
        let of = |name: &str| {
            let list = info["material_details"].as_array().unwrap();
            list.iter().find(|m| m["name"] == name).unwrap().clone()
        };
        assert_eq!(
            of("Sol")["maps"],
            json!(["couleur", "relief", "rugosité et métal", "occlusion"])
        );
        assert_eq!(of("Peinture")["clearcoat"], 1.0);
        assert_eq!(of("Vitre")["transmission"], 1.0);
        assert_eq!(info["vertex_colors"], true);
        assert_eq!(info["warnings"], json!([]));
    }
}
