//! Formes allégées pour les ombres.
//!
//! Une carte d'ombre ne lit ni couleur, ni relief, ni normale : seule compte la place des
//! surfaces. Les niveaux de détail de l'image gardent les coutures des textures et les bords de
//! chaque pièce, et une carrosserie de 75 000 triangles n'y descend presque pas. Ici, toutes les
//! pièces opaques d'un modèle deviennent une seule forme, soudée par position, simplifiée autant
//! que l'écart permis par la finesse de la carte.

use std::collections::HashMap;

use super::living::Nature;
use super::model::{MeshData, ModelData, Vertex3d};
use super::simplify::{LodLevel, simplify_shape};

/// Une forme plus simple que cela coûte autant que la chercher.
const MIN_TRIANGLES: usize = 256;
/// Niveaux essayés.
const MAX_LEVELS: usize = 8;
/// Écart du premier niveau, en part de la taille du modèle ; il double à chaque niveau.
const FIRST_ERROR: f32 = 1.0 / 2048.0;
/// Un niveau doit retirer cette part des triangles du précédent pour prendre de la mémoire.
const WORTH: f32 = 0.35;
/// La simplification additionne les écarts aux plans d'origine : sur les voitures de Dernier
/// Virage, 99 % des points sont à moins de la moitié de l'écart qu'elle annonce.
const CAUTION: f32 = 2.0;

/// Le maillage `mesh` peut entrer dans la forme : matière pleine, sans os ni expressions.
pub(super) fn is_solid(model: &ModelData, mesh: &MeshData) -> bool {
    mesh.skin.is_empty()
        && mesh.morph_targets.is_empty()
        && model.materials.get(mesh.material).is_some_and(|m| {
            m.maps.nature == Nature::None
                && !m.maps.see_through()
                && m.maps.shadow_cut().is_none()
                && m.base_color[3] >= 1.0
        })
}

/// Formes de plus en plus simples des maillages pleins de `model`, réunis. Vide si ses niveaux de
/// détail `usual` suffisent déjà.
pub(super) fn silhouettes(model: &ModelData, usual: &[LodLevel]) -> Vec<LodLevel> {
    let total = model.triangle_count();
    let radius = (model.bounds()).map_or(0.0, |(lo, hi)| (hi - lo).length() * 0.5);
    let count = |meshes: &[MeshData]| meshes.iter().map(|m| m.indices.len() / 3).sum::<usize>();
    let enough = |l: &LodLevel| l.error <= radius / 64.0 && count(&l.meshes) * 3 <= total;
    let solid = || model.meshes.iter().filter(|m| is_solid(model, m));
    let drawn: usize = solid().map(|m| m.indices.len() / 3).sum();
    if radius <= 0.0 || model.is_skinned() || drawn * 4 < total * 3 || usual.iter().any(enough) {
        return Vec::new();
    }
    let material = solid().next().map_or(0, |m| m.material);
    let Some(mut shape) = weld(solid(), material) else {
        return Vec::new();
    };
    let mut levels: Vec<LodLevel> = Vec::new();
    let mut done = 0.0;
    for k in 0..MAX_LEVELS {
        let error = radius * FIRST_ERROR * (1u32 << k) as f32;
        let before = levels.last().map_or(drawn, |l| count(&l.meshes));
        // L'écart de chaque niveau s'ajoute à celui du précédent, dont il part.
        let (simpler, more) = simplify_shape(&shape, 1, error * CAUTION - done);
        let simpler = without_crumbs(&simpler, error);
        if simpler.indices.is_empty() {
            break;
        }
        done += more;
        shape = simpler;
        let now = count(std::slice::from_ref(&shape));
        if now as f32 > before as f32 * (1.0 - WORTH) {
            continue;
        }
        levels.push(LodLevel {
            meshes: vec![shape.clone()],
            error,
        });
        if now < MIN_TRIANGLES / 4 {
            break;
        }
    }
    levels
}

/// Les maillages réunis en un seul, un sommet par position.
fn weld<'a>(meshes: impl Iterator<Item = &'a MeshData>, material: usize) -> Option<MeshData> {
    let mut known: HashMap<[u32; 3], u32> = HashMap::new();
    let mut out = MeshData::empty("ombre", material);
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

    /// Boule faite de bandes séparées, comme une carrosserie faite de pièces : chaque bande a ses
    /// sommets, et sa couture de texture.
    fn body() -> ModelData {
        let mut model = ModelData::sphere(2.0, [1.0; 4]);
        let mut mesh = MeshData::empty("bandes", 0);
        let (bands, turns) = (48, 96);
        for band in 0..bands {
            let first = mesh.vertices.len() as u32;
            for (row, turn) in (0..2).flat_map(|r| (0..=turns).map(move |t| (r, t))) {
                let up = (band + row) as f32 / bands as f32 * std::f32::consts::PI;
                let round = (turn % turns) as f32 / turns as f32 * std::f32::consts::TAU;
                let normal = [up.sin() * round.cos(), up.cos(), up.sin() * round.sin()];
                mesh.vertices.push(Vertex3d {
                    position: normal,
                    normal,
                    uv: [turn as f32, row as f32],
                });
            }
            for t in 0..turns {
                let (a, b) = (first + t, first + t + turns + 1);
                mesh.indices.extend([a, a + 1, b, a + 1, b + 1, b]);
            }
        }
        model.meshes = vec![mesh];
        model
    }

    #[test]
    fn a_shape_made_of_parts_gets_light_and_stays_close() {
        let model = body();
        let levels = silhouettes(&model, &[]);
        let all = weld(model.meshes.iter(), 0).unwrap();
        assert!(levels.len() >= 3, "{}", levels.len());
        let mut before = all.indices.len();
        for l in &levels {
            let now = l.meshes[0].indices.len();
            assert!(now as f32 <= before as f32 * (1.0 - WORTH) + 3.0);
            before = now;
            let most = gaps(&all, &l.meshes[0])[2].max(gaps(&l.meshes[0], &all)[2]);
            assert!(
                most <= l.error * 1e3,
                "{most} mm pour {} m annoncés",
                l.error
            );
        }
    }

    #[test]
    fn see_through_and_light_models_have_no_shape() {
        let mut model = body();
        model.materials[0].base_color[3] = 0.5;
        assert!(silhouettes(&model, &[]).is_empty());
        assert!(silhouettes(&ModelData::cube(1.0, [1.0; 4]), &[]).is_empty());
    }

    #[test]
    fn crumbs_leave_and_large_parts_stay() {
        let mut mesh = weld(body().meshes.iter(), 0).unwrap();
        let (kept, next) = (mesh.indices.len(), mesh.vertices.len() as u32);
        for corner in [[3.0, 0.0, 0.0], [3.01, 0.0, 0.0], [3.0, 0.01, 0.0]] {
            mesh.vertices.push(Vertex3d {
                position: corner,
                normal: [0.0; 3],
                uv: [0.0; 2],
            });
        }
        mesh.indices.extend([next, next + 1, next + 2]);
        assert_eq!(without_crumbs(&mesh, 0.1).indices.len(), kept);
        assert_eq!(without_crumbs(&mesh, 0.001).indices.len(), kept + 3);
    }
}
