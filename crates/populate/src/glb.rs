//! Petit écrivain glTF binaire (`.glb`) : maillages à facettes (normales plates) et
//! matériaux PBR unis. Sert à générer les pièces des kits et la végétation sans Blender.

use glam::Vec3;
use serde_json::{Value, json};

/// Une partie d'un modèle : un matériau uni et ses triangles.
#[derive(Debug, Clone)]
pub struct MeshPart {
    /// Nom du matériau.
    pub name: String,
    /// Couleur de base RGBA (linéaire).
    pub color: [f32; 4],
    /// Rugosité PBR.
    pub roughness: f32,
    /// Métal PBR.
    pub metallic: f32,
    pub(crate) positions: Vec<[f32; 3]>,
    pub(crate) normals: Vec<[f32; 3]>,
    pub(crate) indices: Vec<u32>,
}

impl MeshPart {
    fn new(name: &str, color: [f32; 4]) -> Self {
        Self {
            name: name.to_owned(),
            color,
            roughness: 0.8,
            metallic: 0.0,
            positions: Vec::new(),
            normals: Vec::new(),
            indices: Vec::new(),
        }
    }

    /// Nombre de triangles.
    #[must_use]
    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }

    /// Polygone convexe plan (sommets dans l'ordre), orienté vers `outward`.
    pub fn polygon(&mut self, corners: &[Vec3], outward: Vec3) {
        if corners.len() < 3 {
            return;
        }
        let mut n = (corners[1] - corners[0]).cross(corners[2] - corners[0]);
        let mut pts: Vec<Vec3> = corners.to_vec();
        if n.dot(outward) < 0.0 {
            pts.reverse();
            n = -n;
        }
        let n = n.normalize_or(outward.normalize_or(Vec3::Y));
        let base = self.positions.len() as u32;
        for p in &pts {
            self.positions.push(p.to_array());
            self.normals.push(n.to_array());
        }
        for i in 1..pts.len() as u32 - 1 {
            self.indices.extend([base, base + i, base + i + 1]);
        }
    }

    /// Pavé aligné sur les axes.
    pub fn cuboid(&mut self, min: Vec3, max: Vec3) {
        let c = (min + max) * 0.5;
        let corner = |x: bool, y: bool, z: bool| {
            Vec3::new(
                if x { max.x } else { min.x },
                if y { max.y } else { min.y },
                if z { max.z } else { min.z },
            )
        };
        let faces = [
            [
                corner(true, false, false),
                corner(true, true, false),
                corner(true, true, true),
                corner(true, false, true),
            ],
            [
                corner(false, false, false),
                corner(false, false, true),
                corner(false, true, true),
                corner(false, true, false),
            ],
            [
                corner(false, true, false),
                corner(false, true, true),
                corner(true, true, true),
                corner(true, true, false),
            ],
            [
                corner(false, false, false),
                corner(true, false, false),
                corner(true, false, true),
                corner(false, false, true),
            ],
            [
                corner(false, false, true),
                corner(true, false, true),
                corner(true, true, true),
                corner(false, true, true),
            ],
            [
                corner(false, false, false),
                corner(false, true, false),
                corner(true, true, false),
                corner(true, false, false),
            ],
        ];
        for face in faces {
            let center = face.iter().copied().sum::<Vec3>() / 4.0;
            self.polygon(&face, center - c);
        }
    }

    /// Tronc de cône (ou prisme si `r_top == r_bottom`, cône si `r_top == 0`) d'axe Y.
    pub fn frustum(&mut self, base: Vec3, r_bottom: f32, r_top: f32, height: f32, sides: u32) {
        let sides = sides.max(3);
        let ring = |r: f32, y: f32| -> Vec<Vec3> {
            (0..sides)
                .map(|i| {
                    let a = i as f32 / sides as f32 * std::f32::consts::TAU;
                    base + Vec3::new(a.cos() * r, y, a.sin() * r)
                })
                .collect()
        };
        let bottom = ring(r_bottom, 0.0);
        let top = ring(r_top, height);
        let axis_mid = base + Vec3::Y * (height * 0.5);
        for i in 0..sides as usize {
            let j = (i + 1) % sides as usize;
            let mid = (bottom[i] + bottom[j] + top[i] + top[j]) * 0.25;
            let outward = (mid - axis_mid) * Vec3::new(1.0, 0.0, 1.0)
                + Vec3::Y * (r_bottom - r_top).max(0.0) * 0.5;
            if r_top <= 1e-4 {
                self.polygon(&[bottom[i], bottom[j], top[i]], outward);
            } else {
                self.polygon(&[bottom[i], bottom[j], top[j], top[i]], outward);
            }
        }
        self.polygon(&bottom, -Vec3::Y);
        if r_top > 1e-4 {
            self.polygon(&top, Vec3::Y);
        }
    }
}

/// Modèle en construction.
#[derive(Debug, Clone, Default)]
pub struct GlbBuilder {
    /// Parties (une primitive glTF chacune).
    pub parts: Vec<MeshPart>,
}

impl GlbBuilder {
    /// Modèle vide.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Nouvelle partie de couleur `color` (rugosité 0,8, non métallique).
    pub fn part(&mut self, name: &str, color: [f32; 4]) -> &mut MeshPart {
        self.parts.push(MeshPart::new(name, color));
        let last = self.parts.len() - 1;
        &mut self.parts[last]
    }

    /// Nombre de triangles.
    #[must_use]
    pub fn triangle_count(&self) -> usize {
        self.parts.iter().map(MeshPart::triangle_count).sum()
    }

    /// Octets du fichier `.glb` (glTF 2.0 binaire, un nœud, une primitive par partie).
    #[must_use]
    pub fn to_glb(&self, name: &str) -> Vec<u8> {
        let mut bin: Vec<u8> = Vec::new();
        let mut views = Vec::new();
        let mut accessors = Vec::new();
        let mut primitives = Vec::new();
        let mut materials = Vec::new();
        for part in self.parts.iter().filter(|p| !p.indices.is_empty()) {
            let mut min = [f32::INFINITY; 3];
            let mut max = [f32::NEG_INFINITY; 3];
            for p in &part.positions {
                for k in 0..3 {
                    min[k] = min[k].min(p[k]);
                    max[k] = max[k].max(p[k]);
                }
            }
            let mut push_view = |bytes: &[u8], target: u32| -> usize {
                while !bin.len().is_multiple_of(4) {
                    bin.push(0);
                }
                let offset = bin.len();
                bin.extend_from_slice(bytes);
                views.push(json!({"buffer": 0, "byteOffset": offset, "byteLength": bytes.len(), "target": target}));
                views.len() - 1
            };
            let pos: Vec<u8> = part
                .positions
                .iter()
                .flatten()
                .flat_map(|f| f.to_le_bytes())
                .collect();
            let nrm: Vec<u8> = part
                .normals
                .iter()
                .flatten()
                .flat_map(|f| f.to_le_bytes())
                .collect();
            let idx: Vec<u8> = part.indices.iter().flat_map(|i| i.to_le_bytes()).collect();
            let vp = push_view(&pos, 34962);
            let vn = push_view(&nrm, 34962);
            let vi = push_view(&idx, 34963);
            let count = part.positions.len();
            accessors.push(json!({"bufferView": vp, "componentType": 5126, "count": count, "type": "VEC3", "min": min, "max": max}));
            accessors.push(
                json!({"bufferView": vn, "componentType": 5126, "count": count, "type": "VEC3"}),
            );
            accessors.push(json!({"bufferView": vi, "componentType": 5125, "count": part.indices.len(), "type": "SCALAR"}));
            let a = accessors.len();
            materials.push(json!({
                "name": part.name,
                "pbrMetallicRoughness": {
                    "baseColorFactor": part.color,
                    "metallicFactor": part.metallic,
                    "roughnessFactor": part.roughness,
                }
            }));
            primitives.push(json!({
                "attributes": {"POSITION": a - 3, "NORMAL": a - 2},
                "indices": a - 1,
                "material": materials.len() - 1,
            }));
        }
        while !bin.len().is_multiple_of(4) {
            bin.push(0);
        }
        let doc: Value = json!({
            "asset": {"version": "2.0", "generator": "SimpleEngine se_populate"},
            "scene": 0,
            "scenes": [{"nodes": [0]}],
            "nodes": [{"name": name, "mesh": 0}],
            "meshes": [{"name": name, "primitives": primitives}],
            "materials": materials,
            "accessors": accessors,
            "bufferViews": views,
            "buffers": [{"byteLength": bin.len()}],
        });
        let mut text = serde_json::to_vec(&doc).unwrap_or_default();
        while !text.len().is_multiple_of(4) {
            text.push(b' ');
        }
        let total = 12 + 8 + text.len() + 8 + bin.len();
        let mut out = Vec::with_capacity(total);
        out.extend_from_slice(b"glTF");
        out.extend_from_slice(&2u32.to_le_bytes());
        out.extend_from_slice(&(total as u32).to_le_bytes());
        out.extend_from_slice(&(text.len() as u32).to_le_bytes());
        out.extend_from_slice(b"JSON");
        out.extend_from_slice(&text);
        out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
        out.extend_from_slice(b"BIN\0");
        out.extend_from_slice(&bin);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cuboid_faces_point_outward_and_glb_header_is_valid() {
        let mut b = GlbBuilder::new();
        b.part("pierre", [0.5, 0.5, 0.5, 1.0])
            .cuboid(Vec3::new(-1.0, 0.0, -2.0), Vec3::new(1.0, 3.0, 2.0));
        let part = &b.parts[0];
        assert_eq!(part.triangle_count(), 12);
        for (p, n) in part.positions.iter().zip(&part.normals) {
            let p = Vec3::from(*p) - Vec3::new(0.0, 1.5, 0.0);
            assert!(p.dot(Vec3::from(*n)) > 0.0);
        }
        let glb = b.to_glb("caisse");
        assert_eq!(&glb[0..4], b"glTF");
        assert_eq!(
            u32::from_le_bytes(glb[8..12].try_into().unwrap()) as usize,
            glb.len()
        );
        assert_eq!(glb.len() % 4, 0);
    }
}
