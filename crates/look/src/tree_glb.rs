//! Un arbre de `se_tree` en fichier `.glb`, pour Blender et les autres logiciels (phase 178).

use se_render::{ImageData, RenderError};
use se_tree::{Detail, Shape};
use serde_json::{Value, json};

use crate::tree::{BRIGHTEST, wrong};

/// Contenu binaire du fichier, et ce qui le décrit.
#[derive(Default)]
struct Glb {
    bytes: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
}

impl Glb {
    fn view(&mut self, bytes: &[u8], target: Option<u32>) -> usize {
        while !self.bytes.len().is_multiple_of(4) {
            self.bytes.push(0);
        }
        let mut view = json!({
            "buffer": 0,
            "byteOffset": self.bytes.len(),
            "byteLength": bytes.len(),
        });
        if let Some(target) = target {
            view["target"] = json!(target);
        }
        self.bytes.extend_from_slice(bytes);
        self.views.push(view);
        self.views.len() - 1
    }

    fn floats<const N: usize>(&mut self, values: &[[f32; N]], bounds: bool) -> usize {
        let bytes: Vec<u8> = (values.iter().flatten())
            .flat_map(|v| v.to_le_bytes())
            .collect();
        let view = self.view(&bytes, Some(34962));
        let kind = ["SCALAR", "VEC2", "VEC3", "VEC4"][N - 1];
        let mut accessor = json!({
            "bufferView": view, "componentType": 5126, "count": values.len(), "type": kind,
        });
        if bounds {
            let fold = |start: f32, pick: fn(f32, f32) -> f32| {
                values.iter().fold([start; N], |mut out, v| {
                    for i in 0..N {
                        out[i] = pick(out[i], v[i]);
                    }
                    out
                })
            };
            accessor["min"] = json!(fold(f32::INFINITY, f32::min).to_vec());
            accessor["max"] = json!(fold(f32::NEG_INFINITY, f32::max).to_vec());
        }
        self.accessors.push(accessor);
        self.accessors.len() - 1
    }

    fn indices(&mut self, values: &[u32]) -> usize {
        let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
        let view = self.view(&bytes, Some(34963));
        self.accessors.push(json!({
            "bufferView": view, "componentType": 5125, "count": values.len(), "type": "SCALAR",
        }));
        self.accessors.len() - 1
    }

    fn finish(mut self, mut document: Value) -> Vec<u8> {
        while !self.bytes.len().is_multiple_of(4) {
            self.bytes.push(0);
        }
        document["buffers"] = json!([{ "byteLength": self.bytes.len() }]);
        document["bufferViews"] = json!(self.views);
        document["accessors"] = json!(self.accessors);
        let mut text = document.to_string().into_bytes();
        while !text.len().is_multiple_of(4) {
            text.push(b' ');
        }
        let total = 12 + 8 + text.len() + 8 + self.bytes.len();
        let mut out = Vec::with_capacity(total);
        let word = |v: u32| v.to_le_bytes();
        out.extend(b"glTF");
        out.extend(word(2));
        out.extend(word(total as u32));
        out.extend(word(text.len() as u32));
        out.extend(b"JSON");
        out.extend(text);
        out.extend(word(self.bytes.len() as u32));
        out.extend(b"BIN\0");
        out.extend(self.bytes);
        out
    }
}

/// Fichier `.glb` de l'arbre `shape` : une pièce par matière, ses images et ses teintes.
///
/// # Errors
/// Recette invalide ou image impossible à compresser.
pub fn tree_glb(shape: &Shape, detail: Detail) -> Result<Vec<u8>, RenderError> {
    let growth = shape.grow().map_err(|e| wrong("arbre", &e))?;
    let mut glb = Glb::default();
    let (mut primitives, mut materials) = (Vec::new(), Vec::new());
    let (mut images, mut textures) = (Vec::new(), Vec::new());
    for mut part in growth.mesh(detail).parts {
        let mut texture = Vec::new();
        for picture in std::mem::take(&mut part.pictures) {
            texture.push(match picture {
                Some(p) => {
                    let png = ImageData::from_rgba(p.width, p.height, p.rgba)?.to_png()?;
                    let view = glb.view(&png, None);
                    images.push(json!({ "bufferView": view, "mimeType": "image/png" }));
                    textures.push(json!({ "source": images.len() - 1, "sampler": 0 }));
                    Some(json!({ "index": textures.len() - 1 }))
                }
                None => None,
            });
        }
        let [color, normal, surface] = <[Option<Value>; 3]>::try_from(texture).unwrap_or_default();
        let base = part.color.map(|c| (c * BRIGHTEST).min(1.0));
        let mut material = json!({
            "name": part.name,
            "pbrMetallicRoughness": {
                "baseColorFactor": [base[0], base[1], base[2], 1.0],
                "metallicFactor": 0.0,
                "roughnessFactor": if surface.is_some() { 1.0 } else { part.roughness },
            },
        });
        if let Some(color) = color {
            material["pbrMetallicRoughness"]["baseColorTexture"] = color;
        }
        if let Some(surface) = surface {
            material["pbrMetallicRoughness"]["metallicRoughnessTexture"] = surface.clone();
            material["occlusionTexture"] = surface;
        }
        if let Some(normal) = normal {
            material["normalTexture"] = normal;
        }
        if part.cut {
            material["alphaMode"] = json!("MASK");
            material["alphaCutoff"] = json!(0.45);
        }
        if part.thin > 0.0 {
            // Feuille mince : la lumière la traverse (lu par le moteur).
            material["doubleSided"] = json!(true);
            material["extras"] = json!({ "se_leaf": part.thin });
        }
        materials.push(material);
        let list = &part.vertices;
        let places: Vec<_> = list.iter().map(|v| v.at.to_array()).collect();
        let normals: Vec<_> = list.iter().map(|v| v.normal.to_array()).collect();
        let tangents: Vec<_> = (list.iter())
            .map(|v| v.tangent.normalize_or(glam::Vec3::X).extend(1.0).to_array())
            .collect();
        let uvs: Vec<_> = list.iter().map(|v| v.uv.to_array()).collect();
        let tints: Vec<_> = (list.iter())
            .map(|v| {
                let [r, g, b] = v.tint.map(|c| c / BRIGHTEST);
                [r, g, b, 1.0]
            })
            .collect();
        let attributes = json!({
            "POSITION": glb.floats(&places, true),
            "NORMAL": glb.floats(&normals, false),
            "TANGENT": glb.floats(&tangents, false),
            "TEXCOORD_0": glb.floats(&uvs, false),
            "COLOR_0": glb.floats(&tints, false),
        });
        let indices = glb.indices(&part.indices);
        primitives.push(json!({
            "attributes": attributes, "indices": indices, "material": materials.len() - 1,
        }));
    }
    let name = growth.kind.label;
    let mut document = json!({
        "asset": { "version": "2.0", "generator": "SimpleEngine" },
        "scene": 0,
        "scenes": [{ "nodes": [0] }],
        "nodes": [{ "name": name, "mesh": 0 }],
        "meshes": [{ "name": name, "primitives": primitives }],
        "materials": materials,
    });
    if !images.is_empty() {
        document["images"] = json!(images);
        document["textures"] = json!(textures);
        document["samplers"] = json!([{ "magFilter": 9729, "minFilter": 9987 }]);
    }
    Ok(glb.finish(document))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    /// Le fichier se relit avec le chargeur du moteur : mêmes triangles, mêmes matières.
    #[test]
    fn an_exported_tree_reads_back() {
        let recipe = se_tree::Recipe::from_phrase("un jeune pommier", None).unwrap();
        let shape = Shape::from(recipe);
        let bytes = tree_glb(&shape, Detail::Step(1)).unwrap();
        let read = se_render::ModelData::from_glb_bytes(&bytes, "arbre.glb").unwrap();
        let made = shape.grow().unwrap().mesh(Detail::Step(1));
        let count = |n: usize| n / 3;
        let triangles: usize = read.meshes.iter().map(|m| count(m.indices.len())).sum();
        let wanted: usize = made.parts.iter().map(|p| count(p.indices.len())).sum();
        assert_eq!(triangles, wanted);
        assert_eq!(read.meshes.len(), made.parts.len());
        assert!(read.materials.iter().any(|m| m.maps.leaf > 0.0));
        assert!(read.notes.is_empty(), "{:?}", read.notes);
    }
}
