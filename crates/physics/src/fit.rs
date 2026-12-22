//! Forme de collision tirée d'un modèle 3D (phase 116) : enveloppe convexe, découpage d'un
//! objet creux en morceaux convexes, triangles exacts ou forme simple.

use glam::Vec3;
use rapier3d::parry::transformation::vhacd::{VHACD, VHACDParameters};
use rapier3d::prelude as rp;

use crate::physics3d::{from_v, single, v};
use crate::points::Shared;
use crate::{ColliderShape3d, ShapePart3d};

/// Triangles d'une forme `mesh` au plus : au-delà, un modèle simplifié est attendu.
pub const MAX_MESH_TRIANGLES: usize = 50_000;

/// Creux (part du volume) toléré avant de découper un objet en morceaux.
const HOLLOW: f32 = 0.05;

/// Genre de forme demandé.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FitKind {
    /// Au mieux : triangles pour un décor, enveloppe convexe pour un objet plein, morceaux
    /// convexes pour un objet creux.
    Auto,
    /// Boîte englobante.
    Box,
    /// Sphère englobante.
    Sphere,
    /// Capsule verticale englobante.
    Capsule,
    /// Cylindre vertical englobant.
    Cylinder,
    /// Enveloppe convexe.
    Convex,
    /// Morceaux convexes.
    Compound,
    /// Triangles du modèle.
    Mesh,
}

impl FitKind {
    /// Tous les genres, avec leur nom dans les outils.
    pub const ALL: [(&'static str, Self); 8] = [
        ("auto", Self::Auto),
        ("box", Self::Box),
        ("sphere", Self::Sphere),
        ("capsule", Self::Capsule),
        ("cylinder", Self::Cylinder),
        ("convex", Self::Convex),
        ("compound", Self::Compound),
        ("mesh", Self::Mesh),
    ];

    /// Genre de ce nom.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.iter().find(|(n, _)| *n == name).map(|(_, k)| *k)
    }
}

/// Forme qui épouse un modèle, et décalage de son centre.
///
/// `moves` : l'objet doit pouvoir tomber (pas de forme `mesh`). `max_points` limite les points
/// d'un morceau convexe, `max_parts` le nombre de morceaux.
///
/// # Errors
/// Modèle vide ou plat, ou trop de triangles.
pub fn fit_shape(
    kind: FitKind,
    vertices: &[Vec3],
    triangles: &[[u32; 3]],
    moves: bool,
    max_points: usize,
    max_parts: u32,
) -> Result<(ColliderShape3d, Vec3), String> {
    let used: Vec<Vec3> = {
        let mut seen: Vec<u32> = triangles.iter().flatten().copied().collect();
        seen.sort_unstable();
        seen.dedup();
        seen.iter()
            .filter_map(|i| vertices.get(*i as usize).copied())
            .collect()
    };
    let Some((low, high)) = used
        .iter()
        .map(|p| (*p, *p))
        .reduce(|(a, b), (p, q)| (a.min(p), b.max(q)))
    else {
        return Err("modèle sans triangle".to_owned());
    };
    let (center, half) = (
        (low + high) * 0.5,
        ((high - low) * 0.5).max(Vec3::splat(1e-3)),
    );
    let around = |axis: Vec3| {
        used.iter()
            .map(|p| ((*p - center) * axis).length())
            .fold(1e-3, f32::max)
    };
    let shape = match kind {
        FitKind::Auto => {
            let chosen = if !moves && triangles.len() <= MAX_MESH_TRIANGLES {
                FitKind::Mesh
            } else if hollow(&used, vertices, triangles) > HOLLOW {
                FitKind::Compound
            } else {
                FitKind::Convex
            };
            return fit_shape(chosen, vertices, triangles, moves, max_points, max_parts);
        }
        FitKind::Box => ColliderShape3d::Box { half_extents: half },
        FitKind::Sphere => ColliderShape3d::Sphere {
            radius: around(Vec3::ONE),
        },
        FitKind::Cylinder => ColliderShape3d::Cylinder {
            half_height: half.y,
            radius: around(Vec3::new(1.0, 0.0, 1.0)),
        },
        FitKind::Capsule => {
            let radius = around(Vec3::new(1.0, 0.0, 1.0));
            ColliderShape3d::Capsule {
                half_height: (half.y - radius).max(0.0),
                radius,
            }
        }
        FitKind::Convex => {
            return Ok((
                ColliderShape3d::Convex {
                    points: hull(&used, max_points)
                        .ok_or("modèle plat : prendre « box » ou « mesh »")?,
                },
                Vec3::ZERO,
            ));
        }
        FitKind::Compound => {
            let points: Vec<rp::Vector> = vertices.iter().copied().map(v).collect();
            let settings = VHACDParameters {
                max_convex_hulls: max_parts.max(1),
                ..VHACDParameters::default()
            };
            let pieces = VHACD::decompose(&settings, &points, triangles, true)
                .compute_exact_convex_hulls(&points, triangles);
            let parts: Shared<ShapePart3d> = pieces
                .into_iter()
                .filter_map(|(points, _)| {
                    let points: Vec<Vec3> = points.into_iter().map(from_v).collect();
                    Some(ShapePart3d {
                        shape: ColliderShape3d::Convex {
                            points: hull(&points, max_points)?,
                        },
                        offset: Vec3::ZERO,
                        rotation: Vec3::ZERO,
                    })
                })
                .collect();
            if parts.is_empty() {
                return Err("modèle trop fin pour être découpé : prendre « convex »".to_owned());
            }
            return Ok((ColliderShape3d::Compound { parts }, Vec3::ZERO));
        }
        FitKind::Mesh => {
            if moves {
                return Err(
                    "un objet qui tombe ne peut pas avoir la forme « mesh » : prendre « compound »"
                        .to_owned(),
                );
            }
            if triangles.len() > MAX_MESH_TRIANGLES {
                return Err(format!(
                    "{} triangles (au plus {MAX_MESH_TRIANGLES}) : simplifier le modèle, ou prendre « compound »",
                    triangles.len()
                ));
            }
            return Ok((
                ColliderShape3d::Mesh {
                    vertices: vertices.to_vec().into(),
                    triangles: triangles.to_vec().into(),
                },
                Vec3::ZERO,
            ));
        }
    };
    Ok((shape, center))
}

/// Sommets de l'enveloppe convexe, au plus `max`. `None` si les points sont sur un plan.
fn hull(points: &[Vec3], max: usize) -> Option<Shared<Vec3>> {
    let max = max.clamp(4, crate::shape3d::MAX_CONVEX_POINTS);
    let exact = |points: &[Vec3]| {
        let list: Vec<rp::Vector> = points.iter().copied().map(v).collect();
        let shape = rp::SharedShape::convex_hull(&list)?;
        (shape.mass_properties(1.0).mass() > 1e-9).then_some(())?;
        Some(
            shape
                .as_convex_polyhedron()?
                .points()
                .iter()
                .copied()
                .map(from_v)
                .collect::<Vec<Vec3>>(),
        )
    };
    let full = exact(points)?;
    if full.len() <= max {
        return Some(full.into());
    }
    // Garde les sommets extrêmes dans des directions réparties sur la sphère.
    let golden = std::f32::consts::PI * (3.0 - 5f32.sqrt());
    let mut kept: Vec<usize> = (0..max)
        .filter_map(|i| {
            let y = 1.0 - 2.0 * (i as f32 + 0.5) / max as f32;
            let r = (1.0 - y * y).sqrt();
            let (s, c) = (golden * i as f32).sin_cos();
            let dir = Vec3::new(r * c, y, r * s);
            (0..full.len()).max_by(|a, b| dir.dot(full[*a]).total_cmp(&dir.dot(full[*b])))
        })
        .collect();
    kept.sort_unstable();
    kept.dedup();
    let few: Vec<Vec3> = kept.into_iter().map(|i| full[i]).collect();
    exact(&few).map(Into::into)
}

/// Part du volume de l'enveloppe convexe que le modèle ne remplit pas (0 : objet convexe).
fn hollow(used: &[Vec3], vertices: &[Vec3], triangles: &[[u32; 3]]) -> f32 {
    let list: Vec<rp::Vector> = used.iter().copied().map(v).collect();
    let Some(shape) = rp::SharedShape::convex_hull(&list) else {
        return 0.0;
    };
    let around = single(shape.mass_properties(1.0).mass());
    // Volume signé d'une surface fermée.
    let volume: f32 = triangles
        .iter()
        .filter_map(|t| {
            let [a, b, c] = t.map(|i| vertices.get(i as usize).copied());
            Some((a?, b?, c?))
        })
        .map(|(a, b, c)| (a - used[0]).dot((b - used[0]).cross(c - used[0])) / 6.0)
        .sum::<f32>()
        .abs();
    if around <= 1e-9 {
        return 0.0;
    }
    (1.0 - volume / around).max(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Boîte de coins `low` et `high`, triangles vers l'extérieur.
    fn cube(low: Vec3, high: Vec3, out: &mut (Vec<Vec3>, Vec<[u32; 3]>)) {
        let base = out.0.len() as u32;
        for i in 0..8 {
            let pick = |bit: u32, a: f32, b: f32| if i & bit == 0 { a } else { b };
            out.0.push(Vec3::new(
                pick(1, low.x, high.x),
                pick(2, low.y, high.y),
                pick(4, low.z, high.z),
            ));
        }
        for [a, b, c, d] in [
            [0, 4, 6, 2],
            [1, 3, 7, 5],
            [0, 1, 5, 4],
            [2, 6, 7, 3],
            [0, 2, 3, 1],
            [4, 5, 7, 6],
        ] {
            out.1.push([a, b, c].map(|i| i + base));
            out.1.push([a, c, d].map(|i| i + base));
        }
    }

    #[test]
    fn a_solid_box_is_convex_and_a_table_is_cut_in_parts() {
        let mut solid = (Vec::new(), Vec::new());
        cube(Vec3::ZERO, Vec3::new(1.0, 2.0, 3.0), &mut solid);
        let fit = |m: &(Vec<Vec3>, Vec<[u32; 3]>), kind, moves| {
            fit_shape(kind, &m.0, &m.1, moves, 32, 16).unwrap()
        };
        let (shape, _) = fit(&solid, FitKind::Auto, true);
        assert!(matches!(&shape, ColliderShape3d::Convex { points } if points.len() == 8));
        assert_eq!(shape.bounds(), (Vec3::ZERO, Vec3::new(1.0, 2.0, 3.0)));
        let (_, center) = fit(&solid, FitKind::Box, true);
        assert_eq!(center, Vec3::new(0.5, 1.0, 1.5));
        assert!(matches!(
            fit(&solid, FitKind::Auto, false).0,
            ColliderShape3d::Mesh { .. }
        ));

        // Un plateau et deux pieds : on doit pouvoir passer dessous.
        let mut table = (Vec::new(), Vec::new());
        cube(
            Vec3::new(-1.0, 0.9, -0.5),
            Vec3::new(1.0, 1.0, 0.5),
            &mut table,
        );
        cube(
            Vec3::new(-1.0, 0.0, -0.5),
            Vec3::new(-0.8, 0.9, 0.5),
            &mut table,
        );
        cube(
            Vec3::new(0.8, 0.0, -0.5),
            Vec3::new(1.0, 0.9, 0.5),
            &mut table,
        );
        let (shape, _) = fit(&table, FitKind::Auto, true);
        assert!(matches!(&shape, ColliderShape3d::Compound { parts } if parts.len() >= 3));
        shape.validate().unwrap();
        let ray = |x: f32| {
            crate::ray_shape(
                &crate::RayQuery3d {
                    origin: Vec3::new(x, 0.4, 5.0),
                    dir: Vec3::NEG_Z,
                    max_distance: 10.0,
                },
                &shape,
                Vec3::ZERO,
                glam::Quat::IDENTITY,
            )
        };
        assert!(ray(0.0).is_none(), "le dessous de la table est bouché");
        assert!(ray(0.9).is_some());
    }
}
