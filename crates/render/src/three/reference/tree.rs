//! Phase 151 — arbre des sources de lumière de l'éclairage « ultra ».
//!
//! Tirer une lampe au hasard parmi des milliers donne presque toujours une lampe trop lointaine
//! pour compter. Les sources sont rangées dans un arbre de boîtes ; à chaque étage, le tirage
//! descend du côté qui éclaire le plus l'endroit à éclairer (puissance / distance²). Technique :
//! Conty Estevez et Kulla 2018, « Importance Sampling of Many Lights with Adaptive Tree
//! Splitting », sans les cônes d'orientation.

use glam::Vec3;

/// Source à ranger : centre, demi-taille de sa boîte (m), puissance, numéro.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Source {
    pub center: Vec3,
    pub half: Vec3,
    pub power: f32,
    pub index: u32,
}

/// Marque d'une feuille ; le reste du nombre est le numéro de la source.
const LEAF: u32 = 1 << 31;

/// Lignes de l'arbre pour le GPU, deux par nœud : (coin minimal, puissance), (coin maximal,
/// premier des deux enfants ou feuille). La racine est le premier nœud.
///
/// Rend aussi, pour chaque source dans l'ordre reçu, le chemin de la racine à sa feuille : le bit
/// n° `étage` vaut 1 s'il passe par le deuxième enfant.
pub(crate) fn build(sources: &[Source]) -> (Vec<[f32; 4]>, Vec<u32>) {
    let mut trails = vec![0; sources.len()];
    if sources.is_empty() {
        return (Vec::new(), trails);
    }
    let mut order: Vec<usize> = (0..sources.len()).collect();
    let mut rows = vec![[0.0; 4]; 2];
    // Nœud, début et fin de ses sources dans `order`, chemin, étage.
    let mut todo = vec![(0usize, 0usize, sources.len(), 0u32, 0u32)];
    while let Some((node, from, to, trail, depth)) = todo.pop() {
        let own = &mut order[from..to];
        let (mut low, mut high) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
        let (mut center_low, mut center_high) = (low, high);
        let mut power = 0.0;
        for s in own.iter().map(|i| &sources[*i]) {
            low = low.min(s.center - s.half);
            high = high.max(s.center + s.half);
            center_low = center_low.min(s.center);
            center_high = center_high.max(s.center);
            power += s.power;
        }
        let child = if let [only] = own {
            trails[*only] = trail;
            LEAF | sources[*only].index
        } else {
            // Moitié-moitié sur le plus grand axe : la profondeur reste sous 32 étages.
            let size = center_high - center_low;
            let axis = size.max_position();
            let middle = own.len() / 2;
            own.select_nth_unstable_by(middle, |a, b| {
                let key = |i: &usize| sources[*i].center[axis];
                key(a).total_cmp(&key(b)).then(a.cmp(b))
            });
            let first = rows.len() / 2;
            rows.extend([[0.0; 4]; 4]);
            todo.push((first, from, from + middle, trail, depth + 1));
            todo.push((
                first + 1,
                from + middle,
                to,
                trail | (1 << depth),
                depth + 1,
            ));
            first as u32
        };
        rows[node * 2] = low.extend(power).to_array();
        rows[node * 2 + 1] = high.extend(f32::from_bits(child)).to_array();
    }
    (rows, trails)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn street(count: u32) -> Vec<Source> {
        (0..count)
            .map(|i| Source {
                center: Vec3::new((i * 37 % 101) as f32, 5.0, (i * 53 % 89) as f32),
                half: Vec3::splat(0.1),
                power: 1.0 + (i % 5) as f32,
                index: 1000 + i,
            })
            .collect()
    }

    #[test]
    fn every_trail_leads_to_its_source() {
        for count in [1, 2, 3, 100, 3061] {
            let sources = street(count);
            let (rows, trails) = build(&sources);
            assert_eq!(rows.len(), (2 * count as usize - 1) * 2);
            for (s, trail) in sources.iter().zip(&trails) {
                let (mut node, mut left) = (0usize, *trail);
                for _ in 0..32 {
                    let child = rows[node * 2 + 1][3].to_bits();
                    if child & LEAF != 0 {
                        break;
                    }
                    node = child as usize + (left & 1) as usize;
                    left >>= 1;
                }
                assert_eq!(rows[node * 2 + 1][3].to_bits(), LEAF | s.index);
            }
        }
    }

    #[test]
    fn a_node_holds_its_children() {
        let (rows, _) = build(&street(500));
        for node in 0..rows.len() / 2 {
            let child = rows[node * 2 + 1][3].to_bits();
            if child & LEAF != 0 {
                continue;
            }
            let children = [child as usize, child as usize + 1];
            let power: f32 = children.iter().map(|c| rows[c * 2][3]).sum();
            assert!((power - rows[node * 2][3]).abs() < 0.01 * power);
            for c in children {
                for axis in 0..3 {
                    assert!(rows[c * 2][axis] >= rows[node * 2][axis]);
                    assert!(rows[c * 2 + 1][axis] <= rows[node * 2 + 1][axis]);
                }
            }
        }
    }

    #[test]
    fn sources_at_the_same_place_are_split_too() {
        let same = vec![street(1)[0]; 70];
        let (rows, trails) = build(&same);
        assert_eq!(rows.len(), 139 * 2);
        assert!(trails.iter().all(|t| *t < 1 << 7));
    }
}
