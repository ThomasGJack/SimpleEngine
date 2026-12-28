//! Petit écrivain glTF binaire (`.glb`) : maillages (positions, normales, UV, indices),
//! matériaux PBR et textures PNG embarquées. Assez pour que `se_render::ModelData` affiche
//! le terrain sans modifier le moteur de rendu.

use serde_json::{Value, json};

use crate::TerrainError;
use crate::mesh::TerrainMesh;

/// Matériau PBR simple.
#[derive(Debug, Clone, PartialEq)]
pub struct GlbMaterial {
    /// Nom.
    pub name: String,
    /// Couleur de base RGBA linéaire (multipliée par la texture).
    pub base_color: [f32; 4],
    /// Métal (0 à 1).
    pub metallic: f32,
    /// Rugosité (0 à 1).
    pub roughness: f32,
    /// Texture de couleur (PNG), embarquée dans le fichier.
    pub texture_png: Option<Vec<u8>>,
}

/// Maillage à écrire : nom, géométrie, indice du matériau.
pub struct GlbPart<'a> {
    /// Nom du nœud.
    pub name: String,
    /// Géométrie.
    pub mesh: &'a TerrainMesh,
    /// Indice dans la liste des matériaux.
    pub material: usize,
}

struct Builder {
    bin: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
}

impl Builder {
    fn align(&mut self) {
        while !self.bin.len().is_multiple_of(4) {
            self.bin.push(0);
        }
    }

    fn view(&mut self, bytes: &[u8], target: Option<u32>) -> usize {
        self.align();
        let offset = self.bin.len();
        self.bin.extend_from_slice(bytes);
        let mut v = json!({ "buffer": 0, "byteOffset": offset, "byteLength": bytes.len() });
        if let Some(t) = target {
            v["target"] = json!(t);
        }
        self.views.push(v);
        self.views.len() - 1
    }

    fn floats(&mut self, data: &[f32], comps: usize, kind: &str, bounds: bool) -> usize {
        let bytes: Vec<u8> = data.iter().flat_map(|f| f.to_le_bytes()).collect();
        let view = self.view(&bytes, Some(34962));
        let mut acc = json!({
            "bufferView": view, "componentType": 5126,
            "count": data.len() / comps, "type": kind
        });
        if bounds {
            let mut min = vec![f32::MAX; comps];
            let mut max = vec![f32::MIN; comps];
            for c in data.chunks_exact(comps) {
                for k in 0..comps {
                    min[k] = min[k].min(c[k]);
                    max[k] = max[k].max(c[k]);
                }
            }
            acc["min"] = json!(min);
            acc["max"] = json!(max);
        }
        self.accessors.push(acc);
        self.accessors.len() - 1
    }

    /// Couleurs sur 16 bits, opaques.
    fn colors(&mut self, data: &[[f32; 3]]) -> usize {
        let to16 = |v: f32| (v.clamp(0.0, 1.0) * 65535.0).round() as u16;
        let bytes: Vec<u8> = (data.iter())
            .flat_map(|[r, g, b]| [to16(*r), to16(*g), to16(*b), u16::MAX])
            .flat_map(u16::to_le_bytes)
            .collect();
        let view = self.view(&bytes, Some(34962));
        self.accessors.push(json!({
            "bufferView": view, "componentType": 5123, "normalized": true,
            "count": data.len(), "type": "VEC4"
        }));
        self.accessors.len() - 1
    }

    fn indices(&mut self, idx: &[u32], vertex_count: usize) -> usize {
        let (bytes, ctype): (Vec<u8>, u32) = if vertex_count <= usize::from(u16::MAX) {
            (
                idx.iter().flat_map(|i| (*i as u16).to_le_bytes()).collect(),
                5123,
            )
        } else {
            (idx.iter().flat_map(|i| i.to_le_bytes()).collect(), 5125)
        };
        let view = self.view(&bytes, Some(34963));
        self.accessors.push(json!({
            "bufferView": view, "componentType": ctype, "count": idx.len(), "type": "SCALAR"
        }));
        self.accessors.len() - 1
    }
}

/// Écrit un `.glb` avec un nœud par partie.
///
/// # Errors
/// Partie vide, incohérente (normales/UV) ou matériau inexistant.
pub fn write_glb(
    parts: &[GlbPart<'_>],
    materials: &[GlbMaterial],
) -> Result<Vec<u8>, TerrainError> {
    let mut b = Builder {
        bin: Vec::new(),
        views: Vec::new(),
        accessors: Vec::new(),
    };
    let mut images = Vec::new();
    let mut textures = Vec::new();
    let mut mats = Vec::new();
    for m in materials {
        let mut pbr = json!({
            "baseColorFactor": m.base_color,
            "metallicFactor": m.metallic,
            "roughnessFactor": m.roughness,
        });
        if let Some(png) = &m.texture_png {
            let view = b.view(png, None);
            images.push(json!({ "bufferView": view, "mimeType": "image/png" }));
            textures.push(json!({ "source": images.len() - 1, "sampler": 0 }));
            pbr["baseColorTexture"] = json!({ "index": textures.len() - 1 });
        }
        mats.push(json!({ "name": m.name, "pbrMetallicRoughness": pbr, "doubleSided": true }));
    }
    let mut meshes = Vec::new();
    let mut nodes = Vec::new();
    for part in parts {
        let m = part.mesh;
        let n = m.positions.len();
        if n == 0 || m.indices.is_empty() {
            continue;
        }
        if m.normals.len() != n || m.uvs.len() != n || !(m.colors.is_empty() || m.colors.len() == n)
        {
            return Err(TerrainError::Invalid(format!(
                "maillage « {} » : {n} positions, {} normales, {} UV, {} couleurs",
                part.name,
                m.normals.len(),
                m.uvs.len(),
                m.colors.len()
            )));
        }
        if part.material >= materials.len() {
            return Err(TerrainError::Invalid(format!(
                "maillage « {} » : matériau {} inexistant ({} matériaux)",
                part.name,
                part.material,
                materials.len()
            )));
        }
        let pos: Vec<f32> = m.positions.iter().flatten().copied().collect();
        let nor: Vec<f32> = m.normals.iter().flatten().copied().collect();
        let uv: Vec<f32> = m.uvs.iter().flatten().copied().collect();
        let p = b.floats(&pos, 3, "VEC3", true);
        let no = b.floats(&nor, 3, "VEC3", false);
        let t = b.floats(&uv, 2, "VEC2", false);
        let i = b.indices(&m.indices, n);
        let mut attributes = json!({ "POSITION": p, "NORMAL": no, "TEXCOORD_0": t });
        if !m.colors.is_empty() {
            attributes["COLOR_0"] = json!(b.colors(&m.colors));
        }
        meshes.push(json!({
            "name": part.name,
            "primitives": [{
                "attributes": attributes,
                "indices": i, "material": part.material, "mode": 4
            }]
        }));
        nodes.push(json!({ "name": part.name, "mesh": meshes.len() - 1 }));
    }
    if nodes.is_empty() {
        return Err(TerrainError::Invalid(
            "aucun maillage à écrire (tout est vide ou percé)".into(),
        ));
    }
    b.align();
    let mut doc = json!({
        "asset": { "version": "2.0", "generator": "SimpleEngine se_terrain" },
        "scene": 0,
        "scenes": [{ "nodes": (0..nodes.len()).collect::<Vec<_>>() }],
        "nodes": nodes,
        "meshes": meshes,
        "materials": mats,
        "buffers": [{ "byteLength": b.bin.len() }],
        "bufferViews": b.views,
        "accessors": b.accessors,
    });
    if !images.is_empty() {
        doc["images"] = json!(images);
        doc["textures"] = json!(textures);
        // Linéaire + mipmaps, répétition bornée au bord (pas de couture entre morceaux).
        doc["samplers"] =
            json!([{ "magFilter": 9729, "minFilter": 9987, "wrapS": 33071, "wrapT": 33071 }]);
    }
    let mut json_bytes =
        serde_json::to_vec(&doc).map_err(|e| TerrainError::Invalid(e.to_string()))?;
    while json_bytes.len() % 4 != 0 {
        json_bytes.push(b' ');
    }
    let total = 12 + 8 + json_bytes.len() + 8 + b.bin.len();
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&json_bytes);
    out.extend_from_slice(&(b.bin.len() as u32).to_le_bytes());
    out.extend_from_slice(b"BIN\0");
    out.extend_from_slice(&b.bin);
    Ok(out)
}
