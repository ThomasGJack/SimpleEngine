//! Maillage d'un corps mou : tétraèdres dans une grille épousant la forme. Le même chez le
//! serveur (calcul) et chez les clients (affichage).

use glam::Vec3;
use se_physics::ColliderShape3d;

use crate::components::SoftBody;
use crate::geometry::sphere_point;

/// Cellules le long du plus grand côté.
pub const CELLS: (u8, u8) = (2, 10);

/// Forme au repos, dans le repère de l'objet et à l'échelle.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SoftMesh {
    /// Points.
    pub points: Vec<Vec3>,
    /// Tétraèdres, de volume positif.
    pub cells: Vec<[u32; 4]>,
    /// Triangles de la peau, tournés vers l'extérieur.
    pub surface: Vec<[u32; 3]>,
    /// Points du dessous, ceux que `pinned` tient en place.
    pub base: Vec<u32>,
}

fn volume6(p: &[Vec3], c: [u32; 4]) -> f32 {
    let [a, b, d, e] = c.map(|i| p[i as usize]);
    (b - a).cross(d - a).dot(e - a)
}

/// Point du cube [-1, 1]³ placé dans la forme.
fn warp(shape: &ColliderShape3d, u: Vec3) -> Vec3 {
    match shape {
        ColliderShape3d::Box { half_extents } => u * *half_extents,
        ColliderShape3d::Sphere { radius } => sphere_point(u) * *radius,
        ColliderShape3d::Capsule {
            half_height,
            radius,
        } => {
            let y = u.y * (half_height + radius);
            let cap = ((y.abs() - half_height) / radius).clamp(0.0, 1.0);
            let p = sphere_point(Vec3::new(u.x, cap, u.z)) * *radius;
            let body = y.clamp(-half_height, *half_height);
            Vec3::new(p.x, body + p.y.copysign(y), p.z)
        }
        ColliderShape3d::Cylinder {
            half_height,
            radius,
        } => {
            // Carré envoyé sur le disque.
            let p = sphere_point(Vec3::new(u.x, 0.0, u.z)) * *radius;
            Vec3::new(p.x, u.y * half_height, p.z)
        }
        // Refusées à la création (voir `SoftMesh::accepts`).
        ColliderShape3d::Convex { .. }
        | ColliderShape3d::Mesh { .. }
        | ColliderShape3d::Compound { .. } => u * shape.half_size(),
    }
}

impl SoftMesh {
    /// Vérifie que la forme peut devenir molle.
    ///
    /// # Errors
    /// Forme sans maillage régulier, avec les formes acceptées.
    pub fn accepts(shape: &ColliderShape3d) -> Result<(), String> {
        shape.validate()?;
        match shape {
            ColliderShape3d::Convex { .. }
            | ColliderShape3d::Mesh { .. }
            | ColliderShape3d::Compound { .. } => Err(
                "un corps mou est une boîte, une boule, une capsule ou un cylindre ; donner \
                 « shape » et « size » pour en choisir un"
                    .to_owned(),
            ),
            _ => Ok(()),
        }
    }

    /// Maillage de `body` à l'échelle `scale`.
    #[must_use]
    pub fn new(body: &SoftBody, scale: Vec3) -> Self {
        let shape = body.shape.scaled(scale);
        let half = crate::pattern::half_extents(&shape);
        let cells = f32::from(body.cells.clamp(CELLS.0, CELLS.1));
        // Une seule couche de tétraèdres serait bien trop raide en flexion.
        let n = (half / half.max_element().max(1e-6) * cells)
            .round()
            .max(Vec3::splat(2.0));
        let [nx, ny, nz] = n.to_array().map(|v| v as u32 + 1);
        let index = |x: u32, y: u32, z: u32| (x * ny + y) * nz + z;
        let mut mesh = Self::default();
        for x in 0..nx {
            for y in 0..ny {
                for z in 0..nz {
                    let u = Vec3::new(x as f32, y as f32, z as f32) / n * 2.0 - Vec3::ONE;
                    mesh.points.push(warp(&shape, u));
                    if y == 0 {
                        mesh.base.push(index(x, y, z));
                    }
                }
            }
        }
        // Cinq tétraèdres par case, en damier : deux cases voisines partagent leur diagonale.
        const EVEN: [[usize; 4]; 5] = [
            [0, 3, 5, 6],
            [1, 0, 3, 5],
            [2, 0, 3, 6],
            [4, 0, 5, 6],
            [7, 3, 5, 6],
        ];
        const ODD: [[usize; 4]; 5] = [
            [1, 2, 4, 7],
            [0, 1, 2, 4],
            [3, 1, 2, 7],
            [5, 1, 4, 7],
            [6, 2, 4, 7],
        ];
        for x in 0..nx - 1 {
            for y in 0..ny - 1 {
                for z in 0..nz - 1 {
                    let corner: [u32; 8] = std::array::from_fn(|c| {
                        let bit = |s: usize| ((c >> s) & 1) as u32;
                        index(x + bit(0), y + bit(1), z + bit(2))
                    });
                    let five = if (x + y + z) % 2 == 0 { EVEN } else { ODD };
                    for t in five {
                        let mut t = t.map(|i| corner[i]);
                        if volume6(&mesh.points, t) < 0.0 {
                            t.swap(2, 3);
                        }
                        mesh.cells.push(t);
                    }
                }
            }
        }
        mesh.surface = skin(&mesh.cells);
        // Une forme ronde faite de facettes est un peu trop petite : on lui rend son volume.
        let grow = (shape.volume() / mesh.volume(&mesh.points).max(1e-12)).cbrt();
        for p in &mut mesh.points {
            *p *= grow;
        }
        mesh
    }

    /// Points de la peau, par numéro croissant.
    #[must_use]
    pub fn skin(&self) -> Vec<u32> {
        let mut all: Vec<u32> = self.surface.iter().flatten().copied().collect();
        all.sort_unstable();
        all.dedup();
        all
    }

    /// Volume (m³) avec les points donnés.
    #[must_use]
    pub fn volume(&self, points: &[Vec3]) -> f32 {
        self.cells.iter().map(|c| volume6(points, *c)).sum::<f32>() / 6.0
    }

    /// Masse de chaque point (kg), pour une densité donnée.
    #[must_use]
    pub fn masses(&self, density: f32) -> Vec<f32> {
        let mut masses = vec![0.0; self.points.len()];
        for c in &self.cells {
            let share = volume6(&self.points, *c) / 24.0 * density;
            for i in c {
                masses[*i as usize] += share;
            }
        }
        masses
    }

    /// Arêtes les plus courtes (m) : finesse du maillage.
    #[must_use]
    pub fn finest(&self) -> f32 {
        self.surface
            .iter()
            .flat_map(|t| [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])])
            .map(|(a, b)| self.points[a as usize].distance(self.points[b as usize]))
            .fold(f32::MAX, f32::min)
    }
}

/// Faces qui n'appartiennent qu'à un tétraèdre.
fn skin(cells: &[[u32; 4]]) -> Vec<[u32; 3]> {
    let mut faces: Vec<([u32; 3], [u32; 3])> = Vec::with_capacity(cells.len() * 4);
    for [a, b, c, d] in cells {
        for face in [[*a, *c, *b], [*a, *b, *d], [*a, *d, *c], [*b, *c, *d]] {
            let mut key = face;
            key.sort_unstable();
            faces.push((key, face));
        }
    }
    faces.sort_unstable();
    let alone = |i: usize| {
        (i == 0 || faces[i - 1].0 != faces[i].0)
            && faces.get(i + 1).is_none_or(|f| f.0 != faces[i].0)
    };
    (0..faces.len())
        .filter(|i| alone(*i))
        .map(|i| faces[i].1)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_shape_is_closed_and_keeps_its_volume() {
        for shape in [
            ColliderShape3d::Box {
                half_extents: Vec3::new(0.5, 0.1, 0.3),
            },
            ColliderShape3d::Sphere { radius: 0.4 },
            ColliderShape3d::Capsule {
                half_height: 0.5,
                radius: 0.2,
            },
        ] {
            for cells in [2, 4, 7, 10] {
                let body = SoftBody {
                    cells,
                    ..SoftBody::new(shape.clone())
                };
                let m = SoftMesh::new(&body, Vec3::ONE);
                let exact = shape.volume();
                assert!((m.volume(&m.points) - exact).abs() < 1e-3 * exact);
                // Volume enfermé par la peau : elle est fermée et tournée vers l'extérieur.
                let skin: f32 = m
                    .surface
                    .iter()
                    .map(|t| {
                        let [a, b, c] = t.map(|i| m.points[i as usize]);
                        a.dot(b.cross(c)) / 6.0
                    })
                    .sum();
                assert!((skin - exact).abs() < 1e-3 * exact, "{skin} contre {exact}");
                let mean = 6.0 * exact / m.cells.len() as f32;
                let worst = m
                    .cells
                    .iter()
                    .map(|c| volume6(&m.points, *c))
                    .fold(f32::MAX, f32::min);
                assert!(worst > 0.05 * mean, "{shape:?} {cells} : {}", worst / mean);
                let mass: f32 = m.masses(100.0).iter().sum();
                assert!((mass - 100.0 * exact).abs() < 0.1 * exact);
            }
        }
    }
}
