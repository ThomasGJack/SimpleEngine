//! Chaîne de traitement d'un modèle généré : retopologie (soudure + nettoyage),
//! simplification par grille, dépliage UV, niveaux de détail (LOD) et squelette automatique.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::mesh::{Bone, Mesh, Model, Skeleton, face_normal};

/// Soude les sommets confondus (à `epsilon` près, normales proches) et retire les triangles
/// dégénérés. Renvoie le nombre de sommets supprimés.
pub fn retopologize(mesh: &mut Mesh, epsilon: f32) -> usize {
    let before = mesh.positions.len();
    let q = |v: f32| (v / epsilon.max(1e-6)).round() as i64;
    let mut map: HashMap<[i64; 6], u32> = HashMap::new();
    let mut remap = Vec::with_capacity(before);
    let mut out = Mesh::default();
    let has_uv = mesh.uvs.len() == before;
    for i in 0..before {
        let p = mesh.positions[i];
        let n = mesh.normals.get(i).copied().unwrap_or([0.0, 1.0, 0.0]);
        // Les normales comptent (au dixième) : on garde les arêtes vives du style low poly.
        let key = [
            q(p[0]),
            q(p[1]),
            q(p[2]),
            (n[0] * 10.0).round() as i64,
            (n[1] * 10.0).round() as i64,
            (n[2] * 10.0).round() as i64,
        ];
        let id = *map.entry(key).or_insert_with(|| {
            out.positions.push(p);
            out.normals.push(n);
            if has_uv {
                out.uvs.push(mesh.uvs[i]);
            }
            (out.positions.len() - 1) as u32
        });
        remap.push(id);
    }
    for t in mesh.indices.as_chunks::<3>().0 {
        let (a, b, c) = (
            remap[t[0] as usize],
            remap[t[1] as usize],
            remap[t[2] as usize],
        );
        if a != b && b != c && a != c {
            out.indices.extend_from_slice(&[a, b, c]);
        }
    }
    *mesh = out;
    before - mesh.positions.len()
}

/// Simplifie par regroupement des sommets sur une grille de pas `cell` (mètres).
/// Les triangles écrasés disparaissent ; les normales deviennent celles des faces.
#[must_use]
pub fn decimate(mesh: &Mesh, cell: f32) -> Mesh {
    let cell = cell.max(1e-4);
    let key = |p: [f32; 3]| {
        [
            (p[0] / cell).floor() as i64,
            (p[1] / cell).floor() as i64,
            (p[2] / cell).floor() as i64,
        ]
    };
    let mut sums: HashMap<[i64; 3], ([f32; 3], u32)> = HashMap::new();
    for p in &mesh.positions {
        let e = sums.entry(key(*p)).or_insert(([0.0; 3], 0));
        for (acc, v) in e.0.iter_mut().zip(p) {
            *acc += v;
        }
        e.1 += 1;
    }
    let mut out = Mesh::default();
    let mut seen = std::collections::HashSet::new();
    for t in mesh.indices.as_chunks::<3>().0 {
        let ks = [
            key(mesh.positions[t[0] as usize]),
            key(mesh.positions[t[1] as usize]),
            key(mesh.positions[t[2] as usize]),
        ];
        if ks[0] == ks[1] || ks[1] == ks[2] || ks[0] == ks[2] {
            continue;
        }
        let mut sorted = ks;
        sorted.sort_unstable();
        if !seen.insert((sorted, ks)) {
            continue;
        }
        let ps: Vec<[f32; 3]> = ks
            .iter()
            .map(|k| {
                let (s, n) = sums[k];
                [s[0] / n as f32, s[1] / n as f32, s[2] / n as f32]
            })
            .collect();
        let n = face_normal(ps[0], ps[1], ps[2]);
        let base = out.positions.len() as u32;
        out.positions.extend_from_slice(&ps);
        out.normals.extend_from_slice(&[n; 3]);
        out.indices.extend_from_slice(&[base, base + 1, base + 2]);
    }
    out
}

/// Dépliage UV par projection sur la face dominante de la boîte (triplanaire) :
/// 1 mètre = 1 tuile de texture. Les sommets partagés entre faces d'axes différents sont
/// dupliqués.
pub fn unwrap_uvs(mesh: &mut Mesh) {
    let mut out = Mesh::default();
    for t in mesh.indices.as_chunks::<3>().0 {
        let p: Vec<[f32; 3]> = t.iter().map(|&i| mesh.positions[i as usize]).collect();
        let n = face_normal(p[0], p[1], p[2]);
        let (ax, ay, az) = (n[0].abs(), n[1].abs(), n[2].abs());
        let base = out.positions.len() as u32;
        for (k, &i) in t.iter().enumerate() {
            let q = p[k];
            let uv = if ay >= ax && ay >= az {
                [q[0], q[2]]
            } else if ax >= az {
                [q[2], -q[1]]
            } else {
                [q[0], -q[1]]
            };
            out.positions.push(q);
            out.normals
                .push(mesh.normals.get(i as usize).copied().unwrap_or(n));
            out.uvs.push(uv);
        }
        out.indices.extend_from_slice(&[base, base + 1, base + 2]);
    }
    *mesh = out;
    retopologize(mesh, 1e-4);
}

/// Un niveau de détail.
#[derive(Debug, Clone, PartialEq)]
pub struct Lod {
    /// Distance (mètres) à partir de laquelle ce niveau s'affiche.
    pub distance: f32,
    /// Modèle simplifié.
    pub model: Model,
}

/// Réglages des LOD : pas de grille de chaque niveau, en fraction de la taille du modèle.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LodSettings {
    /// `(distance, pas relatif)` par niveau, du plus proche au plus loin.
    pub levels: Vec<(f32, f32)>,
}

impl Default for LodSettings {
    fn default() -> Self {
        Self {
            levels: vec![(25.0, 0.08), (60.0, 0.2)],
        }
    }
}

/// Construit les LOD (le niveau 0 est le modèle lui-même, non inclus).
#[must_use]
pub fn generate_lods(model: &Model, settings: &LodSettings) -> Vec<Lod> {
    let size = model.bounds().map_or(1.0, |(lo, hi)| {
        (hi[0] - lo[0]).max(hi[1] - lo[1]).max(hi[2] - lo[2])
    });
    // Chaque niveau part du précédent : le nombre de triangles ne peut que baisser.
    let mut previous = model.clone();
    let mut out = Vec::new();
    for &(distance, rel) in &settings.levels {
        let mut lod = Model {
            name: model.name.clone(),
            parts: Vec::new(),
            skeleton: None,
        };
        for part in &previous.parts {
            let mut mesh = decimate(&part.mesh, size * rel);
            if mesh.indices.is_empty() {
                continue;
            }
            unwrap_uvs(&mut mesh);
            let mut p = part.clone();
            p.mesh = mesh;
            lod.parts.push(p);
        }
        previous = lod.clone();
        out.push(Lod {
            distance,
            model: lod,
        });
    }
    out
}

/// Squelette humanoïde automatique : os placés d'après la boîte englobante, chaque sommet
/// attaché à l'os le plus proche (peau rigide).
pub fn auto_rig_humanoid(model: &mut Model) {
    let Some((lo, hi)) = model.bounds() else {
        return;
    };
    let h = hi[1] - lo[1];
    let cx = (lo[0] + hi[0]) / 2.0;
    let cz = (lo[2] + hi[2]) / 2.0;
    let y = |f: f32| lo[1] + h * f;
    let w = (hi[0] - lo[0]) / 2.0;
    let bone = |name: &str, parent: Option<usize>, head: [f32; 3], tail: [f32; 3]| Bone {
        name: name.to_owned(),
        parent,
        head,
        tail,
    };
    let bones = vec![
        bone("hanches", None, [cx, y(0.45), cz], [cx, y(0.55), cz]),
        bone("colonne", Some(0), [cx, y(0.55), cz], [cx, y(0.8), cz]),
        bone("tete", Some(1), [cx, y(0.8), cz], [cx, y(1.0), cz]),
        bone(
            "bras_g",
            Some(1),
            [cx - w * 0.45, y(0.78), cz],
            [cx - w, y(0.45), cz],
        ),
        bone(
            "bras_d",
            Some(1),
            [cx + w * 0.45, y(0.78), cz],
            [cx + w, y(0.45), cz],
        ),
        bone(
            "jambe_g",
            Some(0),
            [cx - w * 0.25, y(0.45), cz],
            [cx - w * 0.25, y(0.0), cz],
        ),
        bone(
            "jambe_d",
            Some(0),
            [cx + w * 0.25, y(0.45), cz],
            [cx + w * 0.25, y(0.0), cz],
        ),
    ];
    let dist = |p: [f32; 3], b: &Bone| {
        let ab = [
            b.tail[0] - b.head[0],
            b.tail[1] - b.head[1],
            b.tail[2] - b.head[2],
        ];
        let ap = [p[0] - b.head[0], p[1] - b.head[1], p[2] - b.head[2]];
        let len2 = ab[0] * ab[0] + ab[1] * ab[1] + ab[2] * ab[2];
        let t = if len2 > 0.0 {
            ((ap[0] * ab[0] + ap[1] * ab[1] + ap[2] * ab[2]) / len2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let d = [ap[0] - ab[0] * t, ap[1] - ab[1] * t, ap[2] - ab[2] * t];
        d[0] * d[0] + d[1] * d[1] + d[2] * d[2]
    };
    let joints = model
        .parts
        .iter()
        .map(|part| {
            part.mesh
                .positions
                .iter()
                .map(|&p| {
                    bones
                        .iter()
                        .enumerate()
                        .min_by(|a, b| dist(p, a.1).total_cmp(&dist(p, b.1)))
                        .map_or(0, |(i, _)| i as u16)
                })
                .collect()
        })
        .collect();
    model.skeleton = Some(Skeleton {
        bones,
        joints,
        blends: Vec::new(),
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::shapes;

    #[test]
    fn weld_decimate_unwrap() {
        let mut s = shapes::sphere(1.0, 12, 16);
        let removed = retopologize(&mut s, 1e-4);
        assert!(removed > 0, "les coutures de la sphère sont soudées");
        let tris = s.triangle_count();
        let low = decimate(&s, 0.6);
        assert!(
            low.triangle_count() < tris / 2,
            "{} vs {tris}",
            low.triangle_count()
        );
        let mut c = shapes::cuboid([1.0, 2.0, 1.0]);
        unwrap_uvs(&mut c);
        assert_eq!(c.uvs.len(), c.positions.len());
        assert_eq!(c.triangle_count(), 12);
    }

    #[test]
    fn shapes_normals_point_outward() {
        for m in [
            shapes::cuboid([1.0, 1.0, 1.0]),
            shapes::frustum(0.5, 0.2, 1.0, 6),
            shapes::frustum(0.5, 0.0, 1.0, 6),
            shapes::gable(2.0, 1.0, 0.8),
        ] {
            let (lo, hi) = m.bounds().unwrap();
            let c = [
                (lo[0] + hi[0]) / 2.0,
                (lo[1] + hi[1]) / 2.0,
                (lo[2] + hi[2]) / 2.0,
            ];
            for t in m.indices.as_chunks::<3>().0 {
                let p: Vec<[f32; 3]> = t.iter().map(|&i| m.positions[i as usize]).collect();
                let n = face_normal(p[0], p[1], p[2]);
                let mid = [
                    (p[0][0] + p[1][0] + p[2][0]) / 3.0 - c[0],
                    (p[0][1] + p[1][1] + p[2][1]) / 3.0 - c[1],
                    (p[0][2] + p[1][2] + p[2][2]) / 3.0 - c[2],
                ];
                assert!(
                    n[0] * mid[0] + n[1] * mid[1] + n[2] * mid[2] > -1e-4,
                    "face tournée vers l'intérieur"
                );
            }
        }
    }
}
