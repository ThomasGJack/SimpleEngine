//! Formes allégées pour les ombres.
//!
//! Une carte d'ombre ne lit ni couleur, ni relief, ni normale : seule compte la place des
//! surfaces. Les niveaux de détail de l'image gardent les coutures des textures et les bords de
//! chaque pièce, et une carrosserie de 75 000 triangles n'y descend presque pas. Ici, toutes les
//! pièces opaques d'un modèle deviennent une seule forme, soudée par position, simplifiée autant
//! que l'écart permis par la finesse de la carte.

use std::collections::HashMap;

use super::model::{MeshData, Vertex3d};
use super::simplify::{LodLevel, simplify_shape};

/// Une forme plus simple que cela coûte autant que la chercher.
const MIN_TRIANGLES: usize = 256;
/// Niveaux au plus.
const MAX_LEVELS: usize = 7;
/// Écart du premier niveau, en part de la taille du modèle ; il double à chaque niveau.
const FIRST_ERROR: f32 = 1.0 / 4096.0;

/// Formes de plus en plus simples des maillages opaques `meshes`, réunis. Vide si rien n'y gagne.
pub(crate) fn silhouettes<'a>(
    meshes: impl Iterator<Item = &'a MeshData>,
    radius: f32,
) -> Vec<LodLevel> {
    let Some(mut shape) = weld(meshes) else {
        return Vec::new();
    };
    let mut levels: Vec<LodLevel> = Vec::new();
    let mut done = 0.0;
    for k in 0..MAX_LEVELS {
        let error = radius * FIRST_ERROR * (1u32 << k) as f32;
        let before = shape.indices.len();
        // L'écart de chaque niveau s'ajoute à celui du précédent, dont il part.
        let (simpler, more) = simplify_shape(&shape, 1, error - done);
        let simpler = without_crumbs(&simpler, error);
        if simpler.indices.is_empty() {
            break;
        }
        done = error.min(done + more.max(error * 0.5));
        let few = simpler.indices.len() * 5 > before * 4;
        shape = simpler;
        if few {
            continue;
        }
        levels.push(LodLevel {
            meshes: vec![shape.clone()],
            error,
        });
    }
    levels
}

/// Les maillages réunis en un seul, un sommet par position.
fn weld<'a>(meshes: impl Iterator<Item = &'a MeshData>) -> Option<MeshData> {
    let mut known: HashMap<[u32; 3], u32> = HashMap::new();
    let mut out = MeshData::empty("ombre", 0);
    for mesh in meshes {
        for t in mesh.indices.as_chunks::<3>().0 {
            let mut corners = [0; 3];
            for (c, &i) in corners.iter_mut().zip(t) {
                let position = mesh.vertices.get(i as usize)?.position.map(|v| v + 0.0);
                *c = *known.entry(position.map(f32::to_bits)).or_insert_with(|| {
                    out.vertices.push(Vertex3d {
                        position,
                        normal: [0.0; 3],
                        uv: [0.0; 2],
                    });
                    out.vertices.len() as u32 - 1
                });
            }
            let [a, b, c] = corners;
            if a != b && b != c && a != c {
                out.indices.extend(corners);
            }
        }
    }
    (out.indices.len() >= MIN_TRIANGLES * 3).then_some(out)
}

/// Retire les morceaux détachés plus petits que `size` : leur ombre n'a pas de texel à elle.
fn without_crumbs(mesh: &MeshData, size: f32) -> MeshData {
    let mut parent: Vec<u32> = (0..mesh.vertices.len() as u32).collect();
    fn root(parent: &mut [u32], mut i: u32) -> u32 {
        while parent[i as usize] != i {
            parent[i as usize] = parent[parent[i as usize] as usize];
            i = parent[i as usize];
        }
        i
    }
    for t in mesh.indices.as_chunks::<3>().0 {
        let a = root(&mut parent, t[0]);
        for &i in &t[1..] {
            let b = root(&mut parent, i);
            parent[b as usize] = a;
        }
    }
    let mut boxes: HashMap<u32, ([f32; 3], [f32; 3])> = HashMap::new();
    for (i, v) in mesh.vertices.iter().enumerate() {
        let r = root(&mut parent, i as u32);
        let b = boxes.entry(r).or_insert((v.position, v.position));
        for k in 0..3 {
            b.0[k] = b.0[k].min(v.position[k]);
            b.1[k] = b.1[k].max(v.position[k]);
        }
    }
    let large = |i: u32, parent: &mut [u32]| {
        boxes
            .get(&root(parent, i))
            .is_some_and(|(lo, hi)| (0..3).any(|k| hi[k] - lo[k] > size))
    };
    let mut out = mesh.clone();
    out.indices = (mesh.indices.as_chunks::<3>().0.iter())
        .filter(|t| large(t[0], &mut parent))
        .flatten()
        .copied()
        .collect();
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::three::ModelData;

    /// Distances (mm) de points pris sur `from` à la surface `to` : médiane, 90 %, 99 %, maximum.
    fn gaps(from: &MeshData, to: &MeshData) -> [f32; 4] {
        use glam::Vec3;
        let corner = |m: &MeshData, i: u32| Vec3::from(m.vertices[i as usize].position);
        let tris = from.indices.as_chunks::<3>().0;
        let mut out: Vec<f32> = (0..1000)
            .map(|k| {
                let t = tris[k * tris.len() / 1000];
                let p = (corner(from, t[0]) + corner(from, t[1]) + corner(from, t[2])) / 3.0;
                let near = to.indices.as_chunks::<3>().0.iter().map(|t| {
                    let [a, b, c] = t.map(|i| corner(to, i));
                    nearest(p, a, b, c).distance(p)
                });
                near.fold(f32::INFINITY, f32::min) * 1e3
            })
            .collect();
        out.sort_by(f32::total_cmp);
        [out[500], out[900], out[990], out[999]]
    }

    /// Point du triangle le plus proche de `p`.
    fn nearest(p: glam::Vec3, a: glam::Vec3, b: glam::Vec3, c: glam::Vec3) -> glam::Vec3 {
        let n = (b - a).cross(c - a);
        let inside = [(a, b), (b, c), (c, a)]
            .iter()
            .all(|(u, v)| (*v - *u).cross(p - *u).dot(n) >= 0.0);
        if inside && n.length_squared() > 1e-20 {
            return p - n * ((p - a).dot(n) / n.length_squared());
        }
        [(a, b), (b, c), (c, a)]
            .map(|(u, v)| {
                let d = v - u;
                u + d * ((p - u).dot(d) / d.length_squared().max(1e-20)).clamp(0.0, 1.0)
            })
            .into_iter()
            .min_by(|u, v| u.distance(p).total_cmp(&v.distance(p)))
            .unwrap()
    }

    #[test]
    #[ignore = "étude : triangles gardés par écart"]
    fn study() {
        let dir = std::env::var("SE_MODELES").unwrap();
        for file in std::fs::read_dir(dir).unwrap() {
            let path = file.unwrap().path();
            let Ok(model) = ModelData::from_glb_file(&path) else {
                continue;
            };
            let Some((lo, hi)) = model.bounds() else {
                continue;
            };
            let radius = (hi - lo).length() * 0.5;
            let started = std::time::Instant::now();
            let levels = silhouettes(model.meshes.iter(), radius);
            let spent = started.elapsed();
            let usual = crate::three::build_lods(&model, crate::three::LodBuild::default());
            let count = |l: &LodLevel| {
                let n = l.meshes.iter().map(|m| m.indices.len() / 3).sum::<usize>();
                format!("{:.1} mm : {n}", l.error * 1e3)
            };
            let all = weld(model.meshes.iter()).unwrap();
            for l in &levels {
                let (there, back) = (gaps(&all, &l.meshes[0]), gaps(&l.meshes[0], &all));
                println!("   niveau {:.1} mm : original → forme {there:.1?}, forme → original {back:.1?} (médiane, 90 %, 99 %, max en mm)", l.error * 1e3);
            }
            println!(
                "{} {} maillages, {} triangles, {spent:?}\n   ombre {:?}\n   image {:?}",
                path.file_name().unwrap().display(),
                model.meshes.len(),
                model.triangle_count(),
                levels.iter().map(count).collect::<Vec<_>>(),
                usual.iter().map(count).collect::<Vec<_>>(),
            );
        }
    }
}
