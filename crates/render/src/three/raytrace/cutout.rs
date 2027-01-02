//! Feuilles découpées à leur vraie forme pour les ombres ray tracées.
//!
//! Une feuille est un triangle dont la texture efface une partie. Un rayon ne lit pas cette
//! texture : il traversait chaque feuille en perdant une part moyenne de sa lumière, après deux
//! recherches et jusqu'à trente-deux faces. Ici chaque triangle est découpé en morceaux pleins au
//! chargement : le premier morceau touché arrête le rayon, et l'ombre a la forme de la feuille.

use glam::Vec3;

use super::super::maps::{AlphaMode, UvPlace};
use super::super::model::{MeshData, ModelData};
use crate::ImageData;

/// Côté d'un triangle, en morceaux.
const SIDE: usize = 4;
/// Lectures de la texture sur le côté d'un morceau.
const READS: usize = 6;
/// Triangles découpés d'un modèle, au plus : au-delà, la structure pèse plus qu'elle ne rapporte.
const MAX_TRIANGLES: usize = 60_000;

/// Partie pleine des matières découpées d'un modèle, dans son repère.
#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct Cutout {
    /// Maillages remplacés.
    pub meshes: Vec<usize>,
    pub positions: Vec<Vec3>,
    pub indices: Vec<u32>,
}

/// Point d'un triangle, en pas de `1 / SIDE` depuis son premier sommet.
type Step = [usize; 2];

impl Cutout {
    /// `None` si le modèle n'a pas de matière découpée, ou trop de feuilles.
    pub fn new(model: &ModelData) -> Option<Self> {
        let cut = |mesh: &MeshData| {
            let m = model.materials.get(mesh.material)?;
            let AlphaMode::Cut(at) = m.maps.alpha else {
                return None;
            };
            let still = mesh.skin.is_empty() && mesh.morph_targets.is_empty();
            let image = model.images.get(m.base_color_texture?)?;
            (still && !mesh.indices.is_empty() && !m.maps.see_through()).then_some((
                image,
                m.maps.color_place,
                at / m.base_color[3].max(1e-6),
            ))
        };
        let found: Vec<_> = (model.meshes.iter().enumerate())
            .filter_map(|(i, mesh)| Some((i, mesh, cut(mesh)?)))
            .collect();
        let triangles: usize = found.iter().map(|(_, m, _)| m.indices.len() / 3).sum();
        if triangles == 0 || triangles > MAX_TRIANGLES {
            return None;
        }
        let mut out = Self::default();
        for (index, mesh, (image, place, at)) in found {
            out.meshes.push(index);
            out.add(mesh, (image, place), at);
        }
        (!out.indices.is_empty()).then_some(out)
    }

    /// `place` : pose de l'image sur le maillage, `at` : alpha de l'image à partir duquel un point
    /// reste, pour un sommet sans couleur.
    fn add(&mut self, mesh: &MeshData, (image, place): (&ImageData, UvPlace), at: f32) {
        let pixels = image.rgba().as_chunks::<4>().0;
        let (w, h) = (image.width() as usize, image.height() as usize);
        // Coordonnées dans l'image et alpha d'un sommet, comme les lit `fs_cut`.
        let look = |i: u32| {
            let detail = mesh.detail.get(i as usize);
            let uv = match detail {
                Some(d) if place.set == 1 => d.uv,
                _ => mesh.vertices.get(i as usize)?.uv,
            };
            let [u, v] = place.apply(uv);
            Some([u, v, detail.map_or(1.0, |d| d.color()[3])])
        };
        let least = pixels.iter().map(|p| p[3]).min().unwrap_or(255);
        let wrap = |v: f32, n: usize| ((v - v.floor()) * n as f32) as usize % n.max(1);
        // Ce qui manque ou dépasse après chaque morceau passe au suivant : la surface totale reste
        // celle de la texture, et l'ombre garde sa densité.
        let mut carry = 0.0_f32;
        for corners in mesh.indices.as_chunks::<3>().0 {
            let [Some(a), Some(b), Some(c)] = corners.map(|i| mesh.vertices.get(i as usize)) else {
                continue;
            };
            let [Some(la), Some(lb), Some(lc)] = corners.map(look) else {
                continue;
            };
            let solid = |p: &[u8; 4], alpha: f32| f32::from(p[3]) * alpha >= at * 255.0;
            let full = f32::from(least) * la[2].min(lb[2]).min(lc[2]) >= at * 255.0;
            let mut kept = [[false; 2]; SIDE * SIDE];
            for (k, cell) in kept.iter_mut().enumerate() {
                for (half, keep) in cell.iter_mut().enumerate() {
                    let (i, j) = (k / SIDE, k % SIDE);
                    if i + j + half >= SIDE {
                        continue;
                    }
                    let covered = if full {
                        1.0
                    } else {
                        let uv = |s: f32, t: f32| {
                            let at = |x: usize| la[x] + (lb[x] - la[x]) * s + (lc[x] - la[x]) * t;
                            let p = wrap(at(1), h) * w + wrap(at(0), w);
                            pixels.get(p).is_some_and(|p| solid(p, at(2)))
                        };
                        share([i, j], half == 1, uv)
                    };
                    *keep = covered > 0.0 && covered + carry >= 0.5;
                    carry += covered - f32::from(u8::from(*keep));
                }
            }
            let [a, b, c] = [a, b, c].map(|v| Vec3::from_array(v.position));
            let mut known = [u32::MAX; (SIDE + 1) * (SIDE + 1)];
            let mut corner = |[i, j]: Step| {
                let slot = &mut known[i * (SIDE + 1) + j];
                if *slot == u32::MAX {
                    *slot = self.positions.len() as u32;
                    let (s, t) = (i as f32 / SIDE as f32, j as f32 / SIDE as f32);
                    self.positions.push(a + (b - a) * s + (c - a) * t);
                }
                *slot
            };
            let whole = [[0, 0], [SIDE, 0], [0, SIDE]];
            let mut pieces = Vec::new();
            if gather(whole, &kept, &mut pieces) {
                pieces.push(whole);
            }
            for piece in pieces {
                self.indices.extend(piece.map(&mut corner));
            }
        }
    }
}

/// Part pleine du morceau dont le coin est `[i, j]`, à l'endroit ou retourné (`flipped`).
fn share([i, j]: Step, flipped: bool, solid: impl Fn(f32, f32) -> bool) -> f32 {
    let step = 1.0 / (SIDE * READS) as f32;
    let (mut inside, mut n) = (0_u32, 0_u32);
    for x in 0..READS {
        for y in 0..READS - x {
            for third in [1.0, 2.0] {
                if third == 2.0 && x + y + 1 >= READS {
                    continue;
                }
                let mut s = (x as f32 + third / 3.0) * step;
                let mut t = (y as f32 + third / 3.0) * step;
                if flipped {
                    let side = 1.0 / SIDE as f32;
                    (s, t) = (side - s, side - t);
                }
                let at = |k: usize, v: f32| k as f32 / SIDE as f32 + v;
                inside += u32::from(solid(at(i, s), at(j, t)));
                n += 1;
            }
        }
    }
    inside as f32 / n as f32
}

/// Morceaux gardés sous `[a, b, c]`, réunis quand ils le remplissent : rend vrai s'il est plein (et
/// n'écrit rien, c'est au demandeur de le prendre entier).
fn gather([a, b, c]: [Step; 3], kept: &[[bool; 2]; SIDE * SIDE], out: &mut Vec<[Step; 3]>) -> bool {
    let size = a[0].abs_diff(b[0]);
    if size == 1 {
        let flipped = b[0] < a[0];
        let low = if flipped { [b[0], c[1]] } else { a };
        return kept[low[0] * SIDE + low[1]][usize::from(flipped)];
    }
    let half = |p: Step, q: Step| [(p[0] + q[0]) / 2, (p[1] + q[1]) / 2];
    let (ab, bc, ca) = (half(a, b), half(b, c), half(c, a));
    let quarters = [[a, ab, ca], [ab, b, bc], [ca, bc, c], [bc, ca, ab]];
    let start = out.len();
    let full = quarters.map(|q| gather(q, kept, out));
    if full == [true; 4] {
        out.truncate(start);
        return true;
    }
    out.extend((quarters.iter().zip(full)).filter_map(|(q, full)| full.then_some(*q)));
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::three::maps::DetailVertex;
    use crate::three::model::Vertex3d;

    /// Carré de 1 m, dont la texture garde les pixels que `solid` choisit.
    fn leaf(solid: impl Fn(u32, u32) -> bool) -> ModelData {
        let pixels = (0..64 * 64)
            .flat_map(|k| [255, 255, 255, u8::from(solid(k % 64, k / 64)) * 255])
            .collect();
        let corner = |x: f32, y: f32| Vertex3d {
            position: [x, y, 0.0],
            normal: [0.0, 0.0, 1.0],
            uv: [x, y],
        };
        let mut leaf = ModelData::plane(1.0, [1.0; 4]);
        leaf.meshes[0].vertices = vec![
            corner(0.0, 0.0),
            corner(1.0, 0.0),
            corner(1.0, 1.0),
            corner(0.0, 1.0),
        ];
        leaf.meshes[0].indices = vec![0, 1, 2, 0, 2, 3];
        leaf.materials[0].base_color_texture = Some(0);
        leaf.materials[0].maps.alpha = AlphaMode::Cut(0.5);
        leaf.images = vec![ImageData::from_rgba(64, 64, pixels).unwrap()];
        leaf
    }

    fn area(cut: &Cutout) -> f32 {
        let corner = |i: u32| cut.positions[i as usize];
        let cross = |t: &[u32; 3]| {
            let [a, b, c] = t.map(corner);
            (b - a).cross(c - a)
        };
        let triangles = cut.indices.as_chunks::<3>().0;
        // Chaque morceau regarde du même côté que le triangle d'où il vient.
        assert!(triangles.iter().all(|t| cross(t).z > 0.0));
        triangles.iter().map(|t| cross(t).length() * 0.5).sum()
    }

    #[test]
    fn a_full_leaf_keeps_its_triangles() {
        let cut = Cutout::new(&leaf(|_, _| true)).unwrap();
        assert_eq!((cut.indices.len(), cut.meshes), (6, vec![0]));
        assert!(Cutout::new(&leaf(|_, _| false)).is_none());
    }

    /// L'image posée autrement (échelle, second jeu de coordonnées) et l'alpha des sommets comptent,
    /// comme à l'écran.
    #[test]
    fn the_cut_shape_follows_what_the_screen_shows() {
        // L'image tient deux feuilles : le modèle montre la moitié pleine, puis la moitié vide.
        for (offset, kept) in [(0.0, 1.0), (0.5, 0.0)] {
            let mut model = leaf(|x, _| x < 32);
            model.materials[0].maps.color_place = UvPlace::new(0, [offset, 0.0], 0.0, [0.5, 1.0]);
            let cut = Cutout::new(&model);
            assert_eq!(cut.as_ref().map_or(0.0, area), kept, "{offset}");
        }
        let detail =
            |color: f32, u: f32| DetailVertex::new(Vec3::X, 1.0, [1.0, 1.0, 1.0, color], [u, 0.5]);
        let mut second = leaf(|x, _| x < 32);
        second.materials[0].maps.color_place.set = 1;
        second.meshes[0].detail = vec![detail(1.0, 0.25); 4];
        assert_eq!(area(&Cutout::new(&second).unwrap()), 1.0);
        // Transparente à gauche (alpha 0), pleine à droite : la moitié de la surface.
        let mut faded = leaf(|_, _| true);
        faded.meshes[0].detail = [0.0, 1.0, 1.0, 0.0].map(|a| detail(a, 0.0)).to_vec();
        let cut = Cutout::new(&faded).unwrap();
        assert!((area(&cut) - 0.5).abs() < 0.1, "{}", area(&cut));
        assert!(cut.positions.iter().all(|p| p.x >= 0.24));
    }

    #[test]
    fn the_cut_shape_follows_the_texture_and_keeps_its_area() {
        // Moitié gauche : aucun morceau à droite.
        let half = Cutout::new(&leaf(|x, _| x < 32)).unwrap();
        assert!((area(&half) - 0.5).abs() < 0.03, "{}", area(&half));
        assert!(half.positions.iter().all(|p| p.x <= 0.5001));
        // Aiguilles plus fines qu'un morceau, et disque : même surface, à un morceau près (1/32).
        for (shape, expected) in [
            (leaf(|x, _| x % 8 < 3), 3.0 / 8.0),
            (
                leaf(|x, y| (x as f32 - 31.5).hypot(y as f32 - 31.5) < 24.0),
                0.4418,
            ),
        ] {
            let cut = Cutout::new(&shape).unwrap();
            assert!((area(&cut) - expected).abs() < 0.035, "{}", area(&cut));
        }
    }
}
