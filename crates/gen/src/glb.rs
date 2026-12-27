//! Écriture d'un modèle en glTF binaire (`.glb`) : maillages, matériaux PBR, textures PNG
//! intégrées, squelette (`skin`) avec poids. Lisible par Blender et par `se_render`.

use serde_json::{Value, json};

use crate::Model;

const ARRAY_BUFFER: u32 = 34962;
const ELEMENT_ARRAY_BUFFER: u32 = 34963;
const FLOAT: u32 = 5126;
const UNSIGNED_INT: u32 = 5125;
const UNSIGNED_SHORT: u32 = 5123;

struct Builder {
    bin: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
}

impl Builder {
    fn view(&mut self, bytes: &[u8], target: Option<u32>) -> usize {
        while !self.bin.len().is_multiple_of(4) {
            self.bin.push(0);
        }
        let mut v = json!({ "buffer": 0, "byteOffset": self.bin.len(), "byteLength": bytes.len() });
        if let Some(t) = target {
            v["target"] = json!(t);
        }
        self.bin.extend_from_slice(bytes);
        self.views.push(v);
        self.views.len() - 1
    }

    fn floats(&mut self, data: &[f32], kind: &str, count: usize, minmax: bool) -> usize {
        let bytes: Vec<u8> = data.iter().flat_map(|f| f.to_le_bytes()).collect();
        let view = self.view(&bytes, Some(ARRAY_BUFFER));
        let mut a =
            json!({ "bufferView": view, "componentType": FLOAT, "count": count, "type": kind });
        if minmax && count > 0 {
            let n = data.len() / count;
            let mut lo = vec![f32::MAX; n];
            let mut hi = vec![f32::MIN; n];
            for c in data.chunks_exact(n) {
                for i in 0..n {
                    lo[i] = lo[i].min(c[i]);
                    hi[i] = hi[i].max(c[i]);
                }
            }
            a["min"] = json!(lo);
            a["max"] = json!(hi);
        }
        self.accessors.push(a);
        self.accessors.len() - 1
    }

    fn raw(
        &mut self,
        bytes: &[u8],
        component: u32,
        kind: &str,
        count: usize,
        target: Option<u32>,
    ) -> usize {
        let view = self.view(bytes, target);
        self.accessors.push(
            json!({ "bufferView": view, "componentType": component, "count": count, "type": kind }),
        );
        self.accessors.len() - 1
    }
}

/// Matrice 4×4 de translation (ordre colonnes, comme glTF).
fn translation(t: [f32; 3]) -> [f32; 16] {
    [
        1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, t[0], t[1], t[2], 1.0,
    ]
}

/// Os et poids des `count` sommets de la partie `part` ; `None` : elle n'a pas de peau.
fn skin_of(sk: &crate::Skeleton, part: usize, count: usize) -> Option<Vec<([u16; 4], [f32; 4])>> {
    if let Some(blend) = sk.blends.get(part).filter(|b| b.len() == count) {
        return Some(blend.clone());
    }
    let rigid = sk.joints.get(part).filter(|j| j.len() == count)?;
    let whole = |j: &u16| ([*j, 0, 0, 0], [1.0, 0.0, 0.0, 0.0]);
    Some(rigid.iter().map(whole).collect())
}

/// Encode `model` en `.glb`.
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn write_glb(model: &Model) -> Vec<u8> {
    let mut b = Builder {
        bin: Vec::new(),
        views: Vec::new(),
        accessors: Vec::new(),
    };
    let mut materials = Vec::new();
    let mut images = Vec::new();
    let mut textures = Vec::new();
    let mut meshes = Vec::new();
    let mut nodes = Vec::new();
    let mut roots = Vec::new();

    let skeleton = model.skeleton.as_ref().filter(|s| !s.bones.is_empty());
    for (pi, part) in model.parts.iter().enumerate() {
        let m = &part.mesh;
        let count = m.positions.len();
        let pos: Vec<f32> = m.positions.iter().flatten().copied().collect();
        let nor: Vec<f32> = m.normals.iter().flatten().copied().collect();
        let mut attributes = serde_json::Map::new();
        attributes.insert(
            "POSITION".into(),
            json!(b.floats(&pos, "VEC3", count, true)),
        );
        if m.normals.len() == count {
            attributes.insert("NORMAL".into(), json!(b.floats(&nor, "VEC3", count, false)));
        }
        if m.uvs.len() == count {
            let uv: Vec<f32> = m.uvs.iter().flatten().copied().collect();
            attributes.insert(
                "TEXCOORD_0".into(),
                json!(b.floats(&uv, "VEC2", count, false)),
            );
        }
        if let Some(skin) = skeleton.and_then(|sk| skin_of(sk, pi, count)) {
            let jb: Vec<u8> = skin
                .iter()
                .flat_map(|(j, _)| j)
                .flat_map(|j| j.to_le_bytes())
                .collect();
            attributes.insert(
                "JOINTS_0".into(),
                json!(b.raw(&jb, UNSIGNED_SHORT, "VEC4", count, Some(ARRAY_BUFFER))),
            );
            let w: Vec<f32> = skin.iter().flat_map(|(_, w)| *w).collect();
            attributes.insert(
                "WEIGHTS_0".into(),
                json!(b.floats(&w, "VEC4", count, false)),
            );
        }
        let ib: Vec<u8> = m.indices.iter().flat_map(|i| i.to_le_bytes()).collect();
        let indices = b.raw(
            &ib,
            UNSIGNED_INT,
            "SCALAR",
            m.indices.len(),
            Some(ELEMENT_ARRAY_BUFFER),
        );

        let mat = &part.material;
        let mut pbr = json!({
            "baseColorFactor": mat.base_color,
            "metallicFactor": mat.metallic,
            "roughnessFactor": mat.roughness,
        });
        if let Some(png) = &mat.texture {
            let view = b.view(png, None);
            images.push(json!({ "bufferView": view, "mimeType": "image/png" }));
            textures.push(json!({ "source": images.len() - 1 }));
            pbr["baseColorTexture"] = json!({ "index": textures.len() - 1 });
        }
        let mut material = json!({ "name": mat.name, "pbrMetallicRoughness": pbr });
        if mat.emissive != [0.0; 3] {
            material["emissiveFactor"] = json!(mat.emissive.map(|v| v.clamp(0.0, 1.0)));
        }
        materials.push(material);
        meshes.push(json!({
            "name": part.name,
            "primitives": [{ "attributes": attributes, "indices": indices, "material": materials.len() - 1 }]
        }));
        nodes.push(json!({ "name": part.name, "mesh": meshes.len() - 1 }));
        roots.push(nodes.len() - 1);
    }

    let mut skins = Vec::new();
    if let Some(sk) = skeleton {
        let first = nodes.len();
        for (i, bone) in sk.bones.iter().enumerate() {
            let parent_head = bone
                .parent
                .and_then(|p| sk.bones.get(p))
                .map_or([0.0; 3], |p| p.head);
            let local = [
                bone.head[0] - parent_head[0],
                bone.head[1] - parent_head[1],
                bone.head[2] - parent_head[2],
            ];
            let children: Vec<usize> = sk
                .bones
                .iter()
                .enumerate()
                .filter(|(_, c)| c.parent == Some(i))
                .map(|(j, _)| first + j)
                .collect();
            let mut node = json!({ "name": bone.name, "translation": local });
            if !children.is_empty() {
                node["children"] = json!(children);
            }
            nodes.push(node);
            if bone.parent.is_none() {
                roots.push(first + i);
            }
        }
        let ibm: Vec<f32> = sk
            .bones
            .iter()
            .flat_map(|bone| translation([-bone.head[0], -bone.head[1], -bone.head[2]]))
            .collect();
        let ibm_acc = b.floats(&ibm, "MAT4", sk.bones.len(), false);
        skins.push(json!({
            "name": format!("{}_squelette", model.name),
            "inverseBindMatrices": ibm_acc,
            "joints": (first..first + sk.bones.len()).collect::<Vec<_>>(),
        }));
        for (pi, _) in model.parts.iter().enumerate() {
            if skin_of(sk, pi, model.parts[pi].mesh.positions.len()).is_some() {
                nodes[pi]["skin"] = json!(0);
            }
        }
    }

    while !b.bin.len().is_multiple_of(4) {
        b.bin.push(0);
    }
    let mut doc = json!({
        "asset": { "version": "2.0", "generator": "SimpleEngine se_gen" },
        "scene": 0,
        "scenes": [{ "name": model.name, "nodes": roots }],
        "nodes": nodes,
        "meshes": meshes,
        "materials": materials,
        "accessors": b.accessors,
        "bufferViews": b.views,
        "buffers": [{ "byteLength": b.bin.len() }],
    });
    if !images.is_empty() {
        doc["images"] = json!(images);
        doc["textures"] = json!(textures);
    }
    if !skins.is_empty() {
        doc["skins"] = json!(skins);
    }
    let mut text = doc.to_string().into_bytes();
    while !text.len().is_multiple_of(4) {
        text.push(b' ');
    }
    let total = 12 + 8 + text.len() + 8 + b.bin.len();
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(text.len() as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&text);
    out.extend_from_slice(&(b.bin.len() as u32).to_le_bytes());
    out.extend_from_slice(b"BIN\0");
    out.extend_from_slice(&b.bin);
    out
}

type Mat4 = [[f32; 4]; 4];

fn mul(a: &Mat4, b: &Mat4) -> Mat4 {
    let mut r = [[0.0; 4]; 4];
    for (c, col) in r.iter_mut().enumerate() {
        for (row, v) in col.iter_mut().enumerate() {
            *v = (0..4).map(|k| a[k][row] * b[c][k]).sum();
        }
    }
    r
}

fn point(m: &Mat4, p: [f32; 3]) -> [f32; 3] {
    let f = |r: usize| m[0][r] * p[0] + m[1][r] * p[1] + m[2][r] * p[2] + m[3][r];
    [f(0), f(1), f(2)]
}

fn normal(m: &Mat4, n: [f32; 3]) -> [f32; 3] {
    // Échelles quelconques : approximation par la partie linéaire puis renormalisation
    // (exacte pour rotations et échelles uniformes, ce que produit Blender par défaut).
    let f = |r: usize| m[0][r] * n[0] + m[1][r] * n[1] + m[2][r] * n[2];
    let v = [f(0), f(1), f(2)];
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if len > 1e-12 {
        [v[0] / len, v[1] / len, v[2] / len]
    } else {
        [0.0, 1.0, 0.0]
    }
}

/// Lit un `.glb` (glTF binaire) en [`Model`] : chaque primitive triangulée devient une
/// partie, transformations des nœuds appliquées, matériau PBR et texture PNG intégrée
/// conservés. Les squelettes ne sont pas relus.
///
/// # Errors
/// Texte lisible : fichier non glTF, primitive non triangulée, données manquantes.
pub fn read_glb(bytes: &[u8]) -> Result<Model, String> {
    let gltf = se_anim::glb::open_glb(bytes).map_err(|e| format!("glTF illisible : {e}"))?;
    let blob = gltf.blob.as_deref();
    let doc = &gltf.document;
    let mut model = Model::default();
    let identity: Mat4 = [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ];
    let mut stack: Vec<(gltf::Node, Mat4)> = doc
        .default_scene()
        .or_else(|| doc.scenes().next())
        .map(|s| s.nodes().map(|n| (n, identity)).collect())
        .unwrap_or_default();
    while let Some((node, parent)) = stack.pop() {
        let world = mul(&parent, &node.transform().matrix());
        for child in node.children() {
            stack.push((child, world));
        }
        let Some(mesh) = node.mesh() else { continue };
        for (pi, prim) in mesh.primitives().enumerate() {
            let pname = node
                .name()
                .or(mesh.name())
                .map_or_else(|| format!("partie{}", model.parts.len()), str::to_owned);
            if prim.mode() != gltf::mesh::Mode::Triangles {
                return Err(format!(
                    "« {pname} » : primitive {:?} non prise en charge, trianguler à l'export",
                    prim.mode()
                ));
            }
            let reader = prim.reader(|b| match b.source() {
                gltf::buffer::Source::Bin => blob,
                gltf::buffer::Source::Uri(_) => None,
            });
            let positions: Vec<[f32; 3]> = reader
                .read_positions()
                .ok_or_else(|| format!("« {pname} » : positions manquantes"))?
                .map(|p| point(&world, p))
                .collect();
            let normals: Vec<[f32; 3]> = reader
                .read_normals()
                .map(|n| n.map(|v| normal(&world, v)).collect())
                .unwrap_or_default();
            let uvs: Vec<[f32; 2]> = reader
                .read_tex_coords(0)
                .map(|t| t.into_f32().collect())
                .unwrap_or_default();
            let indices: Vec<u32> = reader.read_indices().map_or_else(
                || (0..positions.len() as u32).collect(),
                |i| i.into_u32().collect(),
            );
            let mat = prim.material();
            let pbr = mat.pbr_metallic_roughness();
            let texture =
                pbr.base_color_texture()
                    .and_then(|info| match info.texture().source().source() {
                        gltf::image::Source::View { view, .. } => {
                            let start = view.offset();
                            blob.and_then(|b| b.get(start..start + view.length()))
                                .map(<[u8]>::to_vec)
                        }
                        gltf::image::Source::Uri { .. } => None,
                    });
            let mut mesh_data = crate::Mesh {
                positions,
                normals,
                uvs,
                indices,
            };
            if mesh_data.normals.len() != mesh_data.positions.len() {
                mesh_data.smooth_normals();
            }
            model.parts.push(crate::Part {
                name: if mesh.primitives().len() > 1 {
                    format!("{pname}_{pi}")
                } else {
                    pname
                },
                mesh: mesh_data,
                material: crate::Material {
                    name: mat.name().unwrap_or("defaut").to_owned(),
                    base_color: pbr.base_color_factor(),
                    roughness: pbr.roughness_factor(),
                    metallic: pbr.metallic_factor(),
                    emissive: mat.emissive_factor(),
                    texture,
                },
            });
        }
    }
    if model.parts.is_empty() {
        return Err("aucun maillage dans le fichier glTF".to_owned());
    }
    Ok(model)
}

#[cfg(test)]
mod read_tests {
    use super::*;
    use crate::{StyleGuide, text_to_model};

    #[test]
    fn write_then_read_keeps_geometry_and_materials() {
        let g = text_to_model("un tonneau", "tonneau", &StyleGuide::default(), 1)
            .unwrap_or_else(|e| panic!("{e}"));
        let back = read_glb(&write_glb(&g.model)).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(back.parts.len(), g.model.parts.len());
        assert_eq!(back.triangle_count(), g.model.triangle_count());
        let names: Vec<_> = back.parts.iter().map(|p| p.material.name.clone()).collect();
        let orig: Vec<_> = g
            .model
            .parts
            .iter()
            .map(|p| p.material.name.clone())
            .collect();
        let mut a = names.clone();
        let mut b = orig.clone();
        a.sort();
        b.sort();
        assert_eq!(a, b);
    }

    #[test]
    fn garbage_is_a_readable_error() {
        let e = read_glb(b"pas un glb").err().unwrap_or_default();
        assert!(e.contains("glTF illisible"), "{e}");
    }
}
