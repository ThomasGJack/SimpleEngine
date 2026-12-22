//! Formes de collision 3D (phases 18 et 116).

use glam::{EulerRot, Quat, Vec3};
use rapier3d::parry::shape::TriMeshFlags;
use rapier3d::prelude as rp;
use serde::{Deserialize, Serialize};

use crate::physics3d::{from_v, pose_of, single, v};
use crate::points::Shared;

/// Points d'une forme convexe au plus : au-delà, `collider_fit` la simplifie.
pub const MAX_CONVEX_POINTS: usize = 256;

/// Forme d'un collider 3D, en mètres, avant l'échelle du `Transform3d`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase", deny_unknown_fields)]
pub enum ColliderShape3d {
    /// Boîte : `{"box": {"half_extents": [x, y, z]}}`.
    Box {
        /// Demi-tailles.
        half_extents: Vec3,
    },
    /// Sphère : `{"sphere": {"radius": r}}`.
    Sphere {
        /// Rayon.
        radius: f32,
    },
    /// Capsule verticale (personnages) : `{"capsule": {"half_height": h, "radius": r}}`.
    Capsule {
        /// Demi-hauteur du cylindre central (hauteur totale = 2 × (half_height + radius)).
        half_height: f32,
        /// Rayon.
        radius: f32,
    },
    /// Cylindre vertical (tonneau, poteau, roue couchée) :
    /// `{"cylinder": {"half_height": h, "radius": r}}`.
    Cylinder {
        /// Demi-hauteur.
        half_height: f32,
        /// Rayon.
        radius: f32,
    },
    /// Forme convexe : la plus petite enveloppe sans creux autour des points.
    /// `{"convex": {"points": [[x, y, z], …]}}`.
    Convex {
        /// Points (4 à 256), dans n'importe quel ordre.
        points: Shared<Vec3>,
    },
    /// Triangles quelconques, creux compris, pour ce qui ne tombe pas (décor, porte, grue
    /// cinématique) : `{"mesh": {"vertices": [[x, y, z], …], "triangles": [[0, 1, 2], …]}}`.
    Mesh {
        /// Sommets.
        vertices: Shared<Vec3>,
        /// Triangles, par indices de sommets.
        triangles: Shared<[u32; 3]>,
    },
    /// Plusieurs formes simples d'un seul bloc (chaise, crochet) :
    /// `{"compound": {"parts": [{"shape": {…}, "offset": [x, y, z], "rotation": [x, y, z]}]}}`.
    Compound {
        /// Morceaux.
        parts: Shared<ShapePart3d>,
    },
}

/// Morceau d'une forme composée.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShapePart3d {
    /// Forme (ni `mesh`, ni `compound`).
    pub shape: ColliderShape3d,
    /// Centre dans le repère du collider (m).
    #[serde(default)]
    pub offset: Vec3,
    /// Rotation en degrés (même convention que `Transform3d`).
    #[serde(default)]
    pub rotation: Vec3,
}

impl ShapePart3d {
    /// Rotation du morceau.
    #[must_use]
    pub fn quat(&self) -> Quat {
        let r = self.rotation;
        Quat::from_euler(
            EulerRot::YXZ,
            r.y.to_radians(),
            r.x.to_radians(),
            r.z.to_radians(),
        )
    }
}

/// Écriture attendue de chaque forme, pour les messages d'erreur.
pub const SHAPES_3D: &str = "{\"box\": {\"half_extents\": [x, y, z]}}, \
    {\"sphere\": {\"radius\": r}}, {\"capsule\": {\"half_height\": h, \"radius\": r}}, \
    {\"cylinder\": {\"half_height\": h, \"radius\": r}}, {\"convex\": {\"points\": [[x, y, z], …]}}, \
    {\"mesh\": {\"vertices\": [[x, y, z], …], \"triangles\": [[0, 1, 2], …]}}, \
    {\"compound\": {\"parts\": [{\"shape\": {…}, \"offset\": [x, y, z], \"rotation\": [x, y, z]}]}}";

/// Plus grande dimension d'une forme (m). Au-delà, les calculs débordent et la physique de tout
/// le monde s'arrête, pas seulement celle de cette forme.
pub(crate) const MAX_SHAPE_SIZE: f32 = 1_000_000.0;

/// Plus grande coordonnée d'un objet physique : au-delà, l'écart entre deux nombres voisins
/// dépasse la taille des objets et les contacts n'ont plus de sens.
pub(crate) const MAX_PLACE: f32 = 1.0e12;

/// Refuse une forme trop grande une fois à l'échelle : des contacts entre un objet normal et un
/// objet de 10^30 m n'ont pas de sens, et arrêtaient toute la physique.
pub(crate) fn scaled_size(size: f32) -> Result<(), String> {
    if size.abs() <= MAX_SHAPE_SIZE {
        Ok(())
    } else {
        Err(format!(
            "{size:e} m avec l'échelle de l'objet : {MAX_SHAPE_SIZE} m au plus"
        ))
    }
}

/// Refuse une position hors du monde physique.
pub(crate) fn within_world(place: &[f32]) -> Result<(), String> {
    match place.iter().find(|c| c.abs() > MAX_PLACE) {
        Some(far) => Err(format!(
            "position trop lointaine ({far:e}) : {MAX_PLACE:e} m au plus dans chaque direction"
        )),
        None => Ok(()),
    }
}

/// Dimension d'une forme.
pub(crate) fn size(name: &str, v: f32) -> Result<(), String> {
    if v > 0.0 && v <= MAX_SHAPE_SIZE {
        Ok(())
    } else {
        Err(format!(
            "{name} = {v} (doit être > 0, et de {MAX_SHAPE_SIZE} m au plus)"
        ))
    }
}

pub(crate) fn positive(name: &str, v: f32) -> Result<(), String> {
    if v.is_finite() && v > 0.0 {
        Ok(())
    } else {
        Err(format!("{name} = {v} (doit être > 0)"))
    }
}

/// Premier point non fini ou trop loin.
fn finite(name: &str, points: &[Vec3]) -> Result<(), String> {
    let near = |p: &Vec3| p.is_finite() && p.abs().max_element() <= MAX_SHAPE_SIZE;
    match points.iter().position(|p| !near(p)) {
        Some(i) => Err(format!(
            "{name}[{i}] = {} (valeur non finie ou au-delà de {MAX_SHAPE_SIZE} m)",
            points[i]
        )),
        None => Ok(()),
    }
}

impl ColliderShape3d {
    /// Vérifie que les tailles sont positives et finies, et que les listes se tiennent.
    ///
    /// # Errors
    /// La valeur fautive.
    pub fn validate(&self) -> Result<(), String> {
        match self {
            Self::Box { half_extents } => {
                size("half_extents.x", half_extents.x)?;
                size("half_extents.y", half_extents.y)?;
                size("half_extents.z", half_extents.z)
            }
            Self::Sphere { radius } => size("radius", *radius),
            Self::Capsule {
                half_height,
                radius,
            } => {
                size("radius", *radius)?;
                if (0.0..=MAX_SHAPE_SIZE).contains(half_height) {
                    Ok(())
                } else {
                    Err(format!(
                        "half_height = {half_height} (entre 0 et {MAX_SHAPE_SIZE} m)"
                    ))
                }
            }
            Self::Cylinder {
                half_height,
                radius,
            } => {
                size("radius", *radius)?;
                size("half_height", *half_height)
            }
            Self::Convex { points } => {
                if !(4..=MAX_CONVEX_POINTS).contains(&points.len()) {
                    return Err(format!(
                        "convex : {} points (entre 4 et {MAX_CONVEX_POINTS} attendus)",
                        points.len()
                    ));
                }
                finite("points", points)
            }
            Self::Mesh {
                vertices,
                triangles,
            } => {
                if triangles.is_empty() {
                    return Err("mesh sans triangle".to_owned());
                }
                let count = vertices.len();
                if let Some((i, t)) = triangles
                    .iter()
                    .enumerate()
                    .find(|(_, t)| t.iter().any(|v| *v as usize >= count))
                {
                    return Err(format!(
                        "triangles[{i}] = {t:?} vise un sommet absent (sommets : 0 à {})",
                        count.saturating_sub(1)
                    ));
                }
                finite("vertices", vertices)
            }
            Self::Compound { parts } => {
                if parts.is_empty() {
                    return Err("compound sans morceau (« parts » vide)".to_owned());
                }
                for (i, part) in parts.iter().enumerate() {
                    if matches!(part.shape, Self::Mesh { .. } | Self::Compound { .. }) {
                        return Err(format!(
                            "parts[{i}] : un morceau est box, sphere, capsule, cylinder ou convex"
                        ));
                    }
                    finite("offset", &[part.offset]).map_err(|e| format!("parts[{i}] : {e}"))?;
                    if !part.rotation.is_finite() {
                        return Err(format!("parts[{i}] : rotation non finie"));
                    }
                    part.shape
                        .validate()
                        .map_err(|e| format!("parts[{i}] : {e}"))?;
                }
                Ok(())
            }
        }
    }

    /// `true` pour une simple surface, sans intérieur : elle n'a pas de masse et ne peut donc
    /// pas tomber.
    #[must_use]
    pub fn is_surface(&self) -> bool {
        matches!(self, Self::Mesh { .. })
    }

    /// Coins opposés de la boîte qui contient la forme, avant l'échelle.
    #[must_use]
    pub fn bounds(&self) -> (Vec3, Vec3) {
        let around = |half: Vec3| (-half, half);
        let hull = |points: &[Vec3]| {
            points
                .iter()
                .copied()
                .map(|p| (p, p))
                .reduce(|(a, b), (p, q)| (a.min(p), b.max(q)))
                .unwrap_or_default()
        };
        match self {
            Self::Box { half_extents } => around(*half_extents),
            Self::Sphere { radius } => around(Vec3::splat(*radius)),
            Self::Capsule {
                half_height,
                radius,
            } => around(Vec3::new(*radius, half_height + radius, *radius)),
            Self::Cylinder {
                half_height,
                radius,
            } => around(Vec3::new(*radius, *half_height, *radius)),
            Self::Convex { points } => hull(points),
            Self::Mesh { vertices, .. } => hull(vertices),
            Self::Compound { parts } => {
                let corners: Vec<Vec3> = parts
                    .iter()
                    .flat_map(|part| {
                        let (a, b) = part.shape.bounds();
                        let (q, offset) = (part.quat(), part.offset);
                        (0..8).map(move |i| {
                            let pick = |bit: u8, a, b| if i & bit == 0 { a } else { b };
                            offset
                                + q * Vec3::new(
                                    pick(1, a.x, b.x),
                                    pick(2, a.y, b.y),
                                    pick(4, a.z, b.z),
                                )
                        })
                    })
                    .collect();
                hull(&corners)
            }
        }
    }

    /// Demi-tailles de la boîte qui contient la forme, avant l'échelle.
    #[must_use]
    pub fn half_size(&self) -> Vec3 {
        let (a, b) = self.bounds();
        (b - a) * 0.5
    }

    /// La même forme à l'échelle `scale`, comme la voit la physique.
    #[must_use]
    pub fn scaled(&self, scale: Vec3) -> Self {
        let scale = scale.abs();
        let round = scale.x.max(scale.z);
        let all = |points: &[Vec3]| points.iter().map(|p| *p * scale).collect::<Vec<_>>();
        match self {
            Self::Box { half_extents } => Self::Box {
                half_extents: *half_extents * scale,
            },
            Self::Sphere { radius } => Self::Sphere {
                radius: radius * scale.max_element(),
            },
            Self::Capsule {
                half_height,
                radius,
            } => Self::Capsule {
                half_height: half_height * scale.y,
                radius: radius * round,
            },
            Self::Cylinder {
                half_height,
                radius,
            } => Self::Cylinder {
                half_height: half_height * scale.y,
                radius: radius * round,
            },
            Self::Convex { points } => Self::Convex {
                points: all(points).into(),
            },
            Self::Mesh {
                vertices,
                triangles,
            } => Self::Mesh {
                vertices: all(vertices).into(),
                triangles: triangles.clone(),
            },
            Self::Compound { parts } => Self::Compound {
                parts: parts
                    .iter()
                    .map(|part| {
                        let q = part.quat();
                        let along = |axis: Vec3| (scale * (q * axis)).length();
                        let local = Vec3::new(along(Vec3::X), along(Vec3::Y), along(Vec3::Z));
                        ShapePart3d {
                            shape: part.shape.scaled(local),
                            offset: part.offset * scale,
                            rotation: part.rotation,
                        }
                    })
                    .collect::<Vec<_>>()
                    .into(),
            },
        }
    }

    /// Volume (m³) ; 0 pour une simple surface.
    #[must_use]
    pub fn volume(&self) -> f32 {
        use std::f32::consts::PI;
        match self {
            Self::Box { half_extents: h } => 8.0 * h.x * h.y * h.z,
            Self::Sphere { radius: r } => 4.0 / 3.0 * PI * r * r * r,
            Self::Capsule {
                half_height,
                radius: r,
            } => PI * r * r * (2.0 * half_height + 4.0 / 3.0 * r),
            Self::Cylinder {
                half_height,
                radius: r,
            } => 2.0 * PI * r * r * half_height,
            Self::Mesh { .. } => 0.0,
            Self::Convex { .. } | Self::Compound { .. } => {
                self.polyhedron(Vec3::ONE).map_or(0.0, |p| p.volume)
            }
        }
    }

    /// Forme `rapier3d` d'une forme déjà à l'échelle ; `None` si elle est inutilisable.
    #[must_use]
    pub fn shared(&self) -> Option<rp::SharedShape> {
        self.build(Vec3::ONE).ok()
    }

    /// Forme `rapier3d`, à l'échelle `scale` (positive).
    ///
    /// # Errors
    /// Points qui ne forment pas un volume, triangles inutilisables.
    /// Surface de la forme en triangles, étirée de `scale` : sommets et indices.
    ///
    /// # Errors
    /// Forme sans volume.
    pub fn triangles(&self, scale: Vec3) -> Result<(Vec<Vec3>, Vec<[u32; 3]>), String> {
        fn add(shape: &rp::SharedShape, at: &rp::Pose, out: &mut (Vec<Vec3>, Vec<[u32; 3]>)) {
            /// Facettes d'un tour.
            const ROUND: u32 = 20;
            use rp::TypedShape as T;
            let (points, faces) = match shape.as_typed_shape() {
                T::Cuboid(s) => s.to_trimesh(),
                T::Ball(s) => s.to_trimesh(ROUND, ROUND / 2),
                T::Capsule(s) => s.to_trimesh(ROUND, ROUND / 4),
                T::Cylinder(s) => s.to_trimesh(ROUND),
                T::ConvexPolyhedron(s) => s.to_trimesh(),
                T::TriMesh(s) => (s.vertices().to_vec(), s.indices().to_vec()),
                T::Compound(s) => {
                    for (place, part) in s.shapes() {
                        add(part, &(*at * *place), out);
                    }
                    return;
                }
                _ => return,
            };
            let first = out.0.len() as u32;
            out.0
                .extend(points.into_iter().map(|p| from_v(at.transform_point(p))));
            out.1.extend(faces.iter().map(|f| f.map(|i| i + first)));
        }
        let mut out = (Vec::new(), Vec::new());
        add(&self.build(scale)?, &rp::Pose::IDENTITY, &mut out);
        Ok(out)
    }

    pub(crate) fn build(&self, scale: Vec3) -> Result<rp::SharedShape, String> {
        let scaled = |points: &[Vec3]| points.iter().map(|p| v(*p * scale)).collect::<Vec<_>>();
        let round = scale.x.max(scale.z);
        let farthest = |points: &[Vec3]| {
            let reach = |p: &Vec3| (*p * scale).abs().max_element();
            points.iter().map(reach).fold(0.0, f32::max)
        };
        scaled_size(match self {
            Self::Box { half_extents } => (*half_extents * scale).max_element(),
            Self::Sphere { radius } => radius * scale.max_element(),
            Self::Capsule {
                half_height,
                radius,
            }
            | Self::Cylinder {
                half_height,
                radius,
            } => (half_height * scale.y).max(radius * round),
            Self::Convex { points } => farthest(points),
            Self::Mesh { vertices, .. } => farthest(vertices),
            // Chaque morceau vérifie sa taille en se construisant.
            Self::Compound { parts } => {
                let reach = |p: &ShapePart3d| (p.offset * scale).abs().max_element();
                parts.iter().map(reach).fold(0.0, f32::max)
            }
        })?;
        Ok(match self {
            Self::Box { half_extents } => {
                let h = *half_extents * scale;
                rp::SharedShape::cuboid(h.x.into(), h.y.into(), h.z.into())
            }
            Self::Sphere { radius } => rp::SharedShape::ball((radius * scale.max_element()).into()),
            Self::Capsule {
                half_height,
                radius,
            } => {
                rp::SharedShape::capsule_y((half_height * scale.y).into(), (radius * round).into())
            }
            Self::Cylinder {
                half_height,
                radius,
            } => rp::SharedShape::cylinder((half_height * scale.y).into(), (radius * round).into()),
            Self::Convex { points } => rp::SharedShape::convex_hull(&scaled(points))
                .filter(|hull| hull.mass_properties(1.0).mass() > 1e-9)
                .ok_or("convex : ces points ne forment pas un volume (tous sur un même plan ?)")?,
            Self::Mesh {
                vertices,
                triangles,
            } => rp::SharedShape::trimesh_with_flags(
                scaled(vertices),
                triangles.to_vec(),
                // Un objet qui glisse n'accroche pas les arêtes entre deux triangles, et une
                // simple tôle arrête des deux côtés.
                TriMeshFlags::FIX_INTERNAL_EDGES_TWO_SIDED,
            )
            .map_err(|e| format!("mesh inutilisable : {e}"))?,
            Self::Compound { parts } => rp::SharedShape::compound(
                parts
                    .iter()
                    .enumerate()
                    .map(|(i, part)| {
                        // Échelle vue le long des axes du morceau : exacte s'il est aligné sur
                        // ceux du collider, ou si l'échelle est la même partout.
                        let q = part.quat();
                        let along = |axis: Vec3| (scale * (q * axis)).length();
                        let local = Vec3::new(along(Vec3::X), along(Vec3::Y), along(Vec3::Z));
                        let shape = part
                            .shape
                            .build(local)
                            .map_err(|e| format!("parts[{i}] : {e}"))?;
                        Ok((pose_of(part.offset * scale, q), shape))
                    })
                    .collect::<Result<Vec<_>, String>>()?,
            ),
        })
    }

    /// Volume, centre, inertie et surface fermée de la forme à l'échelle `scale`, pour les
    /// calculs qui en ont besoin (liquides). `None` si la forme est inutilisable.
    #[must_use]
    pub fn polyhedron(&self, scale: Vec3) -> Option<Polyhedron> {
        let shape = self.build(scale.abs()).ok()?;
        let mass = shape.mass_properties(1.0);
        let volume = mass.mass();
        if !(volume.is_finite() && volume > 0.0) {
            return None;
        }
        let mut faces = Vec::new();
        surface(&shape, &rp::Pose::IDENTITY, &mut faces);
        let inertia = mass.reconstruct_inertia_matrix();
        Some(Polyhedron {
            volume: single(volume),
            center: from_v(mass.local_com),
            unit_inertia: Vec3::new(
                single(inertia.x_axis.x / volume),
                single(inertia.y_axis.y / volume),
                single(inertia.z_axis.z / volume),
            ),
            faces,
        })
    }
}

/// Solide fermé dans le repère de son entité. Voir [`ColliderShape3d::polyhedron`].
#[derive(Debug, Clone, PartialEq)]
pub struct Polyhedron {
    /// Volume (m³).
    pub volume: f32,
    /// Centre de masse.
    pub center: Vec3,
    /// Moments d'inertie autour des axes de l'entité, pour une masse de 1 kg.
    pub unit_inertia: Vec3,
    /// Triangles tournés vers l'extérieur.
    pub faces: Vec<[Vec3; 3]>,
}

fn surface(shape: &rp::SharedShape, pose: &rp::Pose, out: &mut Vec<[Vec3; 3]>) {
    const AROUND: u32 = 24;
    if let Some(compound) = shape.as_compound() {
        for (local, part) in compound.shapes() {
            surface(part, &(*pose * *local), out);
        }
        return;
    }
    let (points, triangles) = if let Some(s) = shape.as_convex_polyhedron() {
        s.to_trimesh()
    } else if let Some(s) = shape.as_cylinder() {
        s.to_trimesh(AROUND)
    } else if let Some(s) = shape.as_cuboid() {
        s.to_trimesh()
    } else if let Some(s) = shape.as_ball() {
        s.to_trimesh(AROUND, AROUND / 2)
    } else if let Some(s) = shape.as_capsule() {
        s.to_trimesh(AROUND, AROUND / 2)
    } else {
        return;
    };
    let points: Vec<Vec3> = points.into_iter().map(|p| from_v(*pose * p)).collect();
    let start = out.len();
    out.extend(triangles.iter().map(|t| t.map(|i| points[i as usize])));
    // Une surface tournée vers l'intérieur aurait un volume négatif.
    let origin = points.first().copied().unwrap_or_default();
    let volume: f32 = out[start..]
        .iter()
        .map(|[a, b, c]| (*a - origin).dot((*b - origin).cross(*c - origin)))
        .sum();
    if volume < 0.0 {
        for face in &mut out[start..] {
            face.swap(1, 2);
        }
    }
}
