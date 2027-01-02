//! Ordre des triangles et des sommets d'un maillage.
//!
//! La carte graphique garde les derniers sommets calculés  : des triangles voisins qui se suivent
//! les réutilisent au lieu de les recalculer. Seul l'ordre des triangles change, jamais celui des
//! sommets, que d'autres systèmes désignent par leur place. Le maillage reste le même.

use super::living::Nature;
use super::model::{MeshData, ModelData};
use super::renderer::ModelPrep;

/// Sommets que la carte graphique garde, au plus bas des cartes courantes.
const KEPT: usize = 16;

/// Sommets calculés par triangle avec une mémoire de [`KEPT`] sommets : 3 au pire, 0,5 au mieux.
#[must_use]
pub fn vertices_per_triangle(indices: &[u32]) -> f32 {
    let mut kept = std::collections::VecDeque::with_capacity(KEPT + 1);
    let mut computed = 0_usize;
    for i in indices {
        if !kept.contains(i) {
            computed += 1;
            kept.push_back(*i);
            if kept.len() > KEPT {
                kept.pop_front();
            }
        }
    }
    computed as f32 / (indices.len() / 3).max(1) as f32
}

/// Range les triangles pour réutiliser les sommets (Sander, Nehab et Barczak, « Fast Triangle
/// Reordering for Vertex Locality and Reduced Overdraw », 2007). Chaque triangle garde son
/// premier sommet et son sens. `None` : un indice dépasse `vertices`.
#[must_use]
pub(crate) fn triangle_order(indices: &[u32], vertices: usize) -> Option<Vec<u32>> {
    let triangles = indices.as_chunks::<3>().0;
    // Triangles de chaque sommet, à la suite.
    let mut starts = vec![0_u32; vertices + 1];
    for i in triangles.as_flattened() {
        *starts.get_mut(*i as usize + 1)? += 1;
    }
    for v in 0..vertices {
        starts[v + 1] += starts[v];
    }
    let mut left: Vec<u32> = starts.windows(2).map(|w| w[1] - w[0]).collect();
    let mut next = starts.clone();
    let mut around = vec![0_u32; triangles.len() * 3];
    for (t, corners) in triangles.iter().enumerate() {
        for i in corners {
            let place = &mut next[*i as usize];
            around[*place as usize] = t as u32;
            *place += 1;
        }
    }
    let mut out = Vec::with_capacity(triangles.len() * 3);
    let mut done = vec![false; triangles.len()];
    // Moment où chaque sommet est entré dans la mémoire de la carte.
    let mut entered = vec![0_usize; vertices];
    let mut now = KEPT + 1;
    let mut recent: Vec<u32> = Vec::new();
    let mut cursor = 0;
    let mut fan = (vertices > 0).then_some(0_u32);
    let mut close: Vec<u32> = Vec::new();
    while let Some(center) = fan {
        close.clear();
        let (from, to) = (starts[center as usize], starts[center as usize + 1]);
        for &t in &around[from as usize..to as usize] {
            if std::mem::replace(&mut done[t as usize], true) {
                continue;
            }
            for &v in &triangles[t as usize] {
                out.push(v);
                recent.push(v);
                close.push(v);
                left[v as usize] -= 1;
                if now - entered[v as usize] > KEPT {
                    entered[v as usize] = now;
                    now += 1;
                }
            }
        }
        // Le sommet le plus ancien encore en mémoire une fois ses triangles dessinés.
        fan = (close.iter().copied())
            .filter(|v| left[*v as usize] > 0)
            .max_by_key(|v| {
                let age = now - entered[*v as usize];
                if age + 2 * left[*v as usize] as usize <= KEPT {
                    age
                } else {
                    0
                }
            });
        while fan.is_none()
            && let Some(v) = recent.pop()
        {
            fan = (left[v as usize] > 0).then_some(v);
        }
        while fan.is_none() && cursor < vertices {
            fan = (left[cursor] > 0).then_some(cursor as u32);
            cursor += 1;
        }
    }
    Some(out)
}

/// Range les triangles d'un modèle prêt et de ses niveaux de détail, pour la même image. Une matière
/// qu'on voit au travers garde son ordre, dont dépend le mélange des couleurs. Après
/// [`ModelPrep::new`] : la préparation gardée sur le disque est celle du fichier.
pub fn order_triangles(model: &mut ModelData, prep: &mut ModelPrep) {
    let solid: Vec<bool> = (model.materials.iter())
        .map(|m| !m.maps.see_through() && m.maps.nature == Nature::None && m.base_color[3] >= 1.0)
        .collect();
    let shapes = prep.shapes.iter_mut();
    let levels = (prep.lods.iter_mut().chain(shapes)).map(|l| &mut l.meshes);
    for mesh in std::iter::once(&mut model.meshes).chain(levels).flatten() {
        if solid.get(mesh.material) == Some(&true) {
            order_mesh(mesh);
        }
    }
}

fn order_mesh(mesh: &mut MeshData) {
    if let Some(better) = triangle_order(&mesh.indices, mesh.vertices.len())
        && better.len() == mesh.indices.len()
        && vertices_per_triangle(&better) < vertices_per_triangle(&mesh.indices)
    {
        mesh.indices = better;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::three::maps::AlphaMode;

    fn triangles(indices: &[u32]) -> Vec<[u32; 3]> {
        let mut all = indices.as_chunks::<3>().0.to_vec();
        all.sort_unstable();
        all
    }

    /// Grille dont les triangles sont donnés dans le désordre.
    fn shuffled(side: u32) -> Vec<u32> {
        let mut all = Vec::new();
        for i in (0..side * side).map(|i| i * 7919 % (side * side)) {
            let a = i / side * (side + 1) + i % side;
            let c = a + side + 1;
            all.extend([a, a + 1, c, a + 1, c + 1, c]);
        }
        all
    }

    #[test]
    fn the_same_triangles_need_far_fewer_vertices() {
        let (side, before) = (50, shuffled(50));
        let after = triangle_order(&before, (side + 1) * (side + 1)).unwrap();
        // Le même premier sommet et le même sens : rien ne se voit.
        assert_eq!(triangles(&after), triangles(&before));
        let (from, to) = (
            vertices_per_triangle(&before),
            vertices_per_triangle(&after),
        );
        assert!(from > 1.9 && to < 0.85, "{from} puis {to}");
        assert_eq!(triangle_order(&[0, 1, 9], 3), None);
        assert_eq!(triangle_order(&[], 0).as_deref(), Some(&[][..]));
    }

    #[test]
    fn glass_keeps_its_order() {
        let mut model = ModelData::sphere(1.0, [1.0; 4]);
        model.meshes[0].indices = shuffled(8);
        let mut glass = model.clone();
        glass.materials[0].maps.alpha = AlphaMode::Blend;
        let before = model.meshes[0].indices.clone();
        for m in [&mut model, &mut glass] {
            let mut prep = ModelPrep::new(m);
            order_triangles(m, &mut prep);
        }
        assert_ne!(model.meshes[0].indices, before);
        assert_eq!(glass.meshes[0].indices, before);
    }
}
