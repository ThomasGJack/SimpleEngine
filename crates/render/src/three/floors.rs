//! Relevé des sols d'un modèle : ce qu'une verticale traverse, en quelques milliers de points.
//!
//! La sonde de réflexion posée d'office s'en sert pour ne pas tomber sous le terrain : la boîte
//! d'un terrain vallonné contient aussi l'air au-dessus des creux, elle ne dit rien du sol.

use glam::{Mat4, Vec3};

use super::model::ModelData;

/// Côté visé d'une case, dans l'unité du modèle.
const CELL: f32 = 2.0;
/// Cases au plus sur un axe : un grand terrain a des cases plus larges.
const MAX_CELLS: usize = 64;
/// Un objet moins large (m) n'est pas un sol : la sonde en sort par le côté.
const SMALLEST_FLOOR: f32 = 8.0;

/// Première surface rencontrée en montant.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Above {
    /// Un sol vu par dessous, à cette hauteur : le point est enterré.
    Ground(f32),
    /// Un plafond : le point est dans un lieu couvert.
    Ceiling(f32),
}

impl Above {
    fn height(self) -> f32 {
        match self {
            Self::Ground(y) | Self::Ceiling(y) => y,
        }
    }

    /// La plus basse des deux surfaces.
    pub(crate) fn lowest(a: Option<Self>, b: Option<Self>) -> Option<Self> {
        match (a, b) {
            (Some(a), Some(b)) => Some(if b.height() < a.height() { b } else { a }),
            (a, b) => a.or(b),
        }
    }
}

/// Surfaces traversées par la verticale de chaque nœud d'une grille posée sur le modèle.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Floors {
    origin: [f32; 2],
    step: [f32; 2],
    cells: [usize; 2],
    /// Début des surfaces de chaque nœud dans `faces`, plus la fin du dernier.
    starts: Vec<u32>,
    /// (hauteur, tournée vers le haut), de bas en haut dans chaque nœud.
    faces: Vec<(f32, bool)>,
}

impl Floors {
    /// Contenu à garder sur le disque (voir [`Self::from_parts`]).
    pub(crate) fn parts(&self) -> ([f32; 6], &[u32], Vec<[f32; 2]>) {
        let [ox, oz] = self.origin;
        let [sx, sz] = self.step;
        // Moins de 2^24 nœuds par côté : exacts en flottants.
        let [cx, cz] = self.cells.map(|c| c as f32);
        let faces = self
            .faces
            .iter()
            .map(|(y, up)| [*y, f32::from(u8::from(*up))]);
        ([ox, oz, sx, sz, cx, cz], &self.starts, faces.collect())
    }

    /// Relevé relu ; `None` si ses listes ne vont pas ensemble.
    pub(crate) fn from_parts(
        [ox, oz, sx, sz, cx, cz]: [f32; 6],
        starts: Vec<u32>,
        faces: Vec<[f32; 2]>,
    ) -> Option<Self> {
        let fits = starts.is_sorted() && starts.last().map_or(0, |s| *s as usize) == faces.len();
        fits.then(|| Self {
            origin: [ox, oz],
            step: [sx, sz],
            cells: [cx as usize, cz as usize],
            starts,
            faces: faces.into_iter().map(|[y, up]| (y, up > 0.5)).collect(),
        })
    }

    /// Relève les surfaces de `model` ; `None` s'il est animé ou sans étendue.
    pub(crate) fn new(model: &ModelData) -> Option<Self> {
        if model.is_skinned() {
            return None;
        }
        let (lo, hi) = model.bounds()?;
        let size = [hi.x - lo.x, hi.z - lo.z];
        if !size.iter().all(|s| s.is_finite() && *s > 1e-4) {
            return None;
        }
        let cells = size.map(|s| ((s / CELL).ceil() as usize).clamp(1, MAX_CELLS));
        let origin = [lo.x, lo.z];
        let step = [size[0] / cells[0] as f32, size[1] / cells[1] as f32];
        let row = cells[0] + 1;
        let mut found: Vec<(u32, f32, bool)> = Vec::new();
        for mesh in &model.meshes {
            for corners in mesh.indices.as_chunks::<3>().0 {
                let [Some(a), Some(b), Some(c)] = corners.map(|i| mesh.vertices.get(i as usize))
                else {
                    continue;
                };
                let up = a.normal[1] + b.normal[1] + c.normal[1] > 0.0;
                let [a, b, c] = [a, b, c].map(|v| {
                    // Coordonnées en cases, depuis le coin de la grille.
                    let [x, y, z] = v.position;
                    [(x - origin[0]) / step[0], y, (z - origin[1]) / step[1]]
                });
                let area = (b[0] - a[0]) * (c[2] - a[2]) - (c[0] - a[0]) * (b[2] - a[2]);
                // Paroi verticale : la verticale d'un nœud ne la traverse pas.
                if area.abs() < 1e-9 {
                    continue;
                }
                let span = |k: usize| {
                    let low = a[k].min(b[k]).min(c[k]);
                    let high = a[k].max(b[k]).max(c[k]);
                    let last = cells[k / 2] as f32;
                    // Un arrondi ne doit pas ouvrir un trou au bord du modèle.
                    let first = (low - 1e-3).ceil().clamp(0.0, last + 1.0);
                    let end = (high + 1e-3).floor().clamp(-1.0, last);
                    (first as i64, end as i64)
                };
                let ((x0, x1), (z0, z1)) = (span(0), span(2));
                for z in z0..=z1 {
                    for x in x0..=x1 {
                        let (px, pz) = (x as f32, z as f32);
                        let side = |p: [f32; 3], q: [f32; 3]| {
                            ((q[0] - p[0]) * (pz - p[2]) - (px - p[0]) * (q[2] - p[2])) / area
                        };
                        let (u, v, w) = (side(b, c), side(c, a), side(a, b));
                        if u.min(v).min(w) >= -1e-3 {
                            let y = a[1] * u + b[1] * v + c[1] * w;
                            found.push(((z as usize * row + x as usize) as u32, y, up));
                        }
                    }
                }
            }
        }
        if found.is_empty() {
            return None;
        }
        found.sort_unstable_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
        // Deux triangles voisins donnent la même surface au nœud de leur arête commune.
        found.dedup_by(|b, a| a.0 == b.0 && a.2 == b.2 && (a.1 - b.1).abs() < 1e-3);
        let nodes = row * (cells[1] + 1);
        let mut starts = vec![0u32; nodes + 1];
        for (node, ..) in &found {
            starts[*node as usize + 1] += 1;
        }
        for i in 0..nodes {
            starts[i + 1] += starts[i];
        }
        Some(Self {
            origin,
            step,
            cells,
            starts,
            faces: found.into_iter().map(|(_, y, up)| (y, up)).collect(),
        })
    }

    /// Trop étroit pour servir de sol tant qu'il n'est pas agrandi ([`Self::above_in_world`]).
    pub(crate) fn is_too_narrow(model: &ModelData) -> bool {
        let bounds = model.bounds();
        bounds.is_none_or(|(lo, hi)| (hi.x - lo.x).min(hi.z - lo.z) < 0.99 * SMALLEST_FLOOR)
    }

    /// Première surface au-dessus de `p` (repère du modèle), entre les quatre nœuds voisins.
    fn above(&self, p: Vec3) -> Option<Above> {
        let at = [
            (p.x - self.origin[0]) / self.step[0],
            (p.z - self.origin[1]) / self.step[1],
        ];
        if !(0..2).all(|k| at[k] >= 0.0 && at[k] <= self.cells[k] as f32) {
            return None;
        }
        let cell = [0, 1].map(|k| (at[k] as usize).min(self.cells[k] - 1));
        let part = [0, 1].map(|k| at[k] - cell[k] as f32);
        let mut ceiling: Option<f32> = None;
        let (mut sum, mut weight) = (0.0, 0.0);
        for corner in 0..4 {
            let (dx, dz) = (corner & 1, corner >> 1);
            let node = (cell[1] + dz) * (self.cells[0] + 1) + cell[0] + dx;
            let faces = &self.faces[self.starts[node] as usize..self.starts[node + 1] as usize];
            let next = faces.partition_point(|f| f.0 <= p.y);
            let height = match faces.get(next) {
                Some(&(y, false)) => {
                    ceiling = Some(ceiling.map_or(y, |c: f32| c.min(y)));
                    continue;
                }
                Some(&(y, true)) => y,
                // Rien au-dessus : le sol de ce nœud est celui du dessous.
                None => match faces.iter().rev().find(|f| f.1) {
                    Some(f) => f.0,
                    None => continue,
                },
            };
            let share = |k: usize, d: usize| if d == 1 { part[k] } else { 1.0 - part[k] };
            let w = share(0, dx) * share(1, dz) + 1e-4;
            sum += height * w;
            weight += w;
        }
        if let Some(y) = ceiling {
            return Some(Above::Ceiling(y));
        }
        let ground = (weight > 0.0).then(|| sum / weight)?;
        (ground > p.y).then_some(Above::Ground(ground))
    }

    /// Première surface de l'objet posé par `transform` au-dessus de `p` (monde). `None` aussi
    /// pour un objet trop étroit ou penché : ce n'est pas un sol.
    pub(crate) fn above_in_world(&self, transform: Mat4, p: Vec3) -> Option<Above> {
        let axis = |v: glam::Vec4| v.truncate();
        let (x, y, z) = (
            axis(transform.x_axis),
            axis(transform.y_axis),
            axis(transform.z_axis),
        );
        let wide = |k: usize, v: Vec3| self.step[k] * self.cells[k] as f32 * v.length();
        if wide(0, x).min(wide(1, z)) < SMALLEST_FLOOR || y.y < 0.999 * y.length() {
            return None;
        }
        let local = transform.inverse().transform_point3(p);
        let world = |h: f32| {
            let hit = Vec3::new(local.x, h, local.z);
            transform.transform_point3(hit).y
        };
        Some(match self.above(local)? {
            Above::Ground(h) => Above::Ground(world(h)),
            Above::Ceiling(h) => Above::Ceiling(world(h)),
        })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    /// Colline de 10 m de haut au milieu d'un carré de 200 m.
    fn hill() -> ModelData {
        let mut model = ModelData::plane(200.0, [0.5; 4]);
        let n = 40u32;
        let mesh = &mut model.meshes[0];
        let up = mesh.vertices[0];
        mesh.vertices.clear();
        mesh.indices.clear();
        for z in 0..=n {
            for x in 0..=n {
                let (x, z) = (x as f32 * 5.0 - 100.0, z as f32 * 5.0 - 100.0);
                let mut v = up;
                v.position = [x, 10.0 * (-(x * x + z * z) / 1800.0).exp(), z];
                mesh.vertices.push(v);
            }
        }
        for z in 0..n {
            for x in 0..n {
                let i = z * (n + 1) + x;
                mesh.indices
                    .extend([i, i + n + 1, i + 1, i + 1, i + n + 1, i + n + 2]);
            }
        }
        model
    }

    #[test]
    fn a_point_under_a_hill_is_buried_and_one_above_is_free() {
        let floors = Floors::new(&hill()).unwrap();
        let Some(Above::Ground(top)) =
            floors.above_in_world(Mat4::IDENTITY, Vec3::new(0.0, 1.5, 0.0))
        else {
            panic!("le point sous la colline n'est pas vu enterré");
        };
        assert!((top - 10.0).abs() < 0.2, "sommet à {top} m");
        let over = |x, y| floors.above_in_world(Mat4::IDENTITY, Vec3::new(x, y, 0.0));
        assert_eq!(over(0.0, 11.0), None);
        // Dans la plaine, bien plus bas que le sommet, l'air est libre.
        assert_eq!(over(90.0, 1.5), None);
        assert_eq!(over(500.0, 1.5), None);
    }

    #[test]
    fn scale_and_place_are_followed() {
        let floors = Floors::new(&hill()).unwrap();
        let placed = Mat4::from_translation(Vec3::new(30.0, 4.0, 0.0))
            * Mat4::from_rotation_y(0.7)
            * Mat4::from_scale(Vec3::splat(0.5));
        let Some(Above::Ground(top)) = floors.above_in_world(placed, Vec3::new(30.0, 5.0, 0.0))
        else {
            panic!("colline déplacée non vue");
        };
        assert!((top - 9.0).abs() < 0.2, "sommet à {top} m");
        // Trop petit pour être un sol, ou renversé.
        let small = Mat4::from_scale(Vec3::splat(0.01));
        assert_eq!(
            floors.above_in_world(small, Vec3::new(0.0, 0.01, 0.0)),
            None
        );
        let tipped = Mat4::from_rotation_x(1.0);
        assert_eq!(
            floors.above_in_world(tipped, Vec3::new(0.0, 1.0, 0.0)),
            None
        );
    }

    #[test]
    fn a_slab_buries_the_point_inside_and_shelters_the_one_below() {
        let floors = Floors::new(&ModelData::cube(1.0, [1.0; 4])).unwrap();
        let slab = Mat4::from_scale(Vec3::new(40.0, 6.0, 40.0));
        let at = |y| floors.above_in_world(slab, Vec3::new(3.0, y, 3.0));
        assert_eq!(at(0.0), Some(Above::Ground(3.0)));
        assert_eq!(at(-5.0), Some(Above::Ceiling(-3.0)));
        assert_eq!(at(4.0), None);
        let lowest = Above::lowest(at(-5.0), Some(Above::Ground(1.0)));
        assert_eq!(lowest, Some(Above::Ceiling(-3.0)));
    }
}
