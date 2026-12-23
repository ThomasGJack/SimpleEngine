//! Objets d'un `.glb` d'après son en-tête : nom, boîte et origine de chacun, sans lire un seul
//! sommet. Le serveur en tire la taille d'un modèle, les véhicules leurs pièces.

use std::io::Read;

use glam::{BVec3, Mat4, Quat, Vec3};
use serde_json::Value;

/// En-tête le plus long lu (octets).
const MAX_HEADER: u32 = 64 << 20;

/// Objet d'un modèle, dans le repère du modèle.
#[derive(Debug, Clone, PartialEq)]
pub struct GlbObject {
    /// Nom de l'objet, sinon de sa forme.
    pub name: Option<String>,
    /// Coin bas de sa boîte.
    pub low: Vec3,
    /// Coin haut.
    pub high: Vec3,
    /// Son origine, si son auteur l'a déplacée.
    pub pivot: Option<Vec3>,
    /// Propriété « axis » posée par son auteur.
    pub axis: Option<Vec3>,
}

/// En-tête JSON d'un `.glb` ; `None` s'il est illisible. Le reste du fichier n'est pas lu.
pub fn glb_header(mut file: impl Read) -> Option<Value> {
    let mut head = [0u8; 20];
    file.read_exact(&mut head).ok()?;
    let size = u32::from_le_bytes([head[12], head[13], head[14], head[15]]);
    if !head.starts_with(b"glTF") || !head.ends_with(b"JSON") || size > MAX_HEADER {
        return None;
    }
    let mut json = Vec::new();
    file.take(u64::from(size)).read_to_end(&mut json).ok()?;
    serde_json::from_slice(&json).ok()
}

/// Objets de la scène décrite par `header` qui ont une forme.
#[must_use]
pub fn glb_objects(header: &Value) -> Vec<GlbObject> {
    let list = |key: &str| header[key].as_array().map_or(&[][..], Vec::as_slice);
    let (nodes, meshes, accessors) = (list("nodes"), list("meshes"), list("accessors"));
    let index = |v: &Value| v.as_u64().and_then(|i| usize::try_from(i).ok());
    let scene = &header["scenes"][index(&header["scene"]).unwrap_or(0)]["nodes"];
    let mut stack: Vec<(usize, Mat4)> = scene
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| Some((index(v)?, Mat4::IDENTITY)))
        .collect();
    let mut found = Vec::new();
    // Un fichier abîmé peut faire tourner ses nœuds en rond.
    let mut left = nodes.len();
    while let Some((i, parent)) = stack.pop() {
        if left == 0 {
            break;
        }
        let Some(node) = nodes.get(i) else { continue };
        left -= 1;
        let world = parent * matrix(node);
        for child in node["children"].as_array().into_iter().flatten() {
            stack.extend(index(child).map(|c| (c, world)));
        }
        let Some(mesh) = index(&node["mesh"]).and_then(|m| meshes.get(m)) else {
            continue;
        };
        let mut bounds: Option<(Vec3, Vec3)> = None;
        for primitive in mesh["primitives"].as_array().into_iter().flatten() {
            let Some(points) =
                index(&primitive["attributes"]["POSITION"]).and_then(|a| accessors.get(a))
            else {
                continue;
            };
            let (Some(lo), Some(hi)) = (vec3(&points["min"]), vec3(&points["max"])) else {
                continue;
            };
            for k in 0..8 {
                let pick = BVec3::new(k & 1 == 0, k & 2 == 0, k & 4 == 0);
                let p = world.transform_point3(Vec3::select(pick, lo, hi));
                let (l, h) = bounds.unwrap_or((p, p));
                bounds = Some((l.min(p), h.max(p)));
            }
        }
        let Some((low, high)) = bounds else { continue };
        let pivot = world.w_axis.truncate();
        found.push(GlbObject {
            name: (node["name"].as_str().or_else(|| mesh["name"].as_str())).map(str::to_owned),
            low,
            high,
            pivot: (pivot.length_squared() > 1e-6).then_some(pivot),
            axis: vec3(&node["extras"]["axis"]).map(|a| world.transform_vector3(a)),
        });
    }
    found
}

/// Vecteur écrit `[x, y, z]`.
#[must_use]
pub fn vec3(v: &Value) -> Option<Vec3> {
    let n = |i: usize| v.get(i)?.as_f64().map(|f| f as f32);
    Some(Vec3::new(n(0)?, n(1)?, n(2)?))
}

/// Placement d'un nœud dans celui de son parent.
#[must_use]
pub fn matrix(node: &Value) -> Mat4 {
    if let Some(m) = node["matrix"].as_array().filter(|m| m.len() == 16) {
        let mut cells = [0.0f32; 16];
        for (c, v) in cells.iter_mut().zip(m) {
            *c = v.as_f64().unwrap_or(0.0) as f32;
        }
        return Mat4::from_cols_array(&cells);
    }
    let r = &node["rotation"];
    let turn = match (vec3(r), r.get(3).and_then(Value::as_f64)) {
        (Some(v), Some(w)) => Quat::from_xyzw(v.x, v.y, v.z, w as f32),
        _ => Quat::IDENTITY,
    };
    Mat4::from_scale_rotation_translation(
        vec3(&node["scale"]).unwrap_or(Vec3::ONE),
        turn,
        vec3(&node["translation"]).unwrap_or(Vec3::ZERO),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn nested_objects_are_placed_in_the_model() {
        let header = json!({
            "scenes": [{"nodes": [0]}],
            "nodes": [
                {"translation": [100.0, 0.0, 0.0], "children": [1]},
                {"name": "toit", "scale": [2.0, 2.0, 2.0], "mesh": 0}
            ],
            "meshes": [{"primitives": [{"attributes": {"POSITION": 0}}]}],
            "accessors": [{"min": [-1.0, 0.0, 0.0], "max": [5.0, 0.0, 0.0]}]
        });
        let objects = glb_objects(&header);
        assert_eq!(objects.len(), 1);
        assert_eq!(objects[0].name.as_deref(), Some("toit"));
        assert!((objects[0].low.x - 98.0).abs() < 1e-3 && (objects[0].high.x - 110.0).abs() < 1e-3);
    }

    #[test]
    fn damaged_headers_end_quietly() {
        let looping = json!({"scenes": [{"nodes": [0]}], "nodes": [{"children": [0, 0]}]});
        assert!(glb_objects(&looping).is_empty());
        assert!(glb_header(&b"glTF"[..]).is_none());
        let mut huge = b"glTF\x02\0\0\0\0\0\0\0\xff\xff\xff\xffJSON".to_vec();
        assert!(glb_header(&huge[..]).is_none());
        huge[12..16].copy_from_slice(&9u32.to_le_bytes());
        assert!(glb_header(&huge[..]).is_none());
    }
}
