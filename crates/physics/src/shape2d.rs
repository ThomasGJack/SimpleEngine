//! Formes de collision 2D (phases 15 et 116).

use glam::Vec2;
use rapier2d::prelude as rp;
use serde::{Deserialize, Serialize};

use crate::points::Shared;
use crate::shape3d::{MAX_CONVEX_POINTS, MAX_SHAPE_SIZE, scaled_size, size};

/// Forme d'un collider, en mètres, avant l'échelle du `Transform`.
///
/// JSON : `{"box": {"half_extents": [0.5, 0.5]}}` ou `{"circle": {"radius": 0.5}}`.
/// (Enum « externe » : la représentation `"type"` interne est incompatible avec les
/// nombres exacts de `serde_json` utilisés par les scènes.)
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase", deny_unknown_fields)]
pub enum ColliderShape {
    /// Rectangle centré, de demi-taille `half_extents`.
    Box {
        /// Demi-largeur et demi-hauteur.
        half_extents: Vec2,
    },
    /// Disque centré.
    Circle {
        /// Rayon.
        radius: f32,
    },
    /// Capsule verticale : `{"capsule": {"half_height": h, "radius": r}}`.
    Capsule {
        /// Demi-hauteur de la partie droite.
        half_height: f32,
        /// Rayon.
        radius: f32,
    },
    /// Polygone convexe, enveloppe des points : `{"convex": {"points": [[x, y], …]}}`.
    Convex {
        /// Points (3 à 256), dans n'importe quel ordre.
        points: Shared<Vec2>,
    },
    /// Ligne brisée, pour un sol ou un mur qui ne tombe pas :
    /// `{"line": {"points": [[x, y], …]}}`.
    Line {
        /// Points, dans l'ordre du tracé.
        points: Shared<Vec2>,
    },
    /// Plusieurs formes simples d'un seul bloc :
    /// `{"compound": {"parts": [{"shape": {…}, "offset": [x, y], "rotation": 0}]}}`.
    Compound {
        /// Morceaux.
        parts: Shared<ShapePart>,
    },
}

/// Morceau d'une forme composée 2D.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShapePart {
    /// Forme (ni `line`, ni `compound`).
    pub shape: ColliderShape,
    /// Centre dans le repère du collider (m).
    #[serde(default)]
    pub offset: Vec2,
    /// Rotation en radians, comme `Transform`.
    #[serde(default)]
    pub rotation: f32,
}

/// Écriture attendue de chaque forme, pour les messages d'erreur.
pub const SHAPES_2D: &str = "{\"box\": {\"half_extents\": [x, y]}}, {\"circle\": {\"radius\": r}}, \
    {\"capsule\": {\"half_height\": h, \"radius\": r}}, {\"convex\": {\"points\": [[x, y], …]}}, \
    {\"line\": {\"points\": [[x, y], …]}}, \
    {\"compound\": {\"parts\": [{\"shape\": {…}, \"offset\": [x, y], \"rotation\": a}]}}";

fn finite(points: &[Vec2]) -> Result<(), String> {
    let near = |p: &Vec2| p.is_finite() && p.abs().max_element() <= MAX_SHAPE_SIZE;
    match points.iter().position(|p| !near(p)) {
        Some(i) => Err(format!(
            "points[{i}] = {} (valeur non finie ou au-delà de {MAX_SHAPE_SIZE} m)",
            points[i]
        )),
        None => Ok(()),
    }
}

/// Aire (deux fois) de l'enveloppe, à un facteur près : nulle si les points sont alignés.
fn spread(points: &[Vec2]) -> f32 {
    let Some(a) = points.first() else {
        return 0.0;
    };
    let far = points
        .iter()
        .copied()
        .max_by(|p, q| p.distance_squared(*a).total_cmp(&q.distance_squared(*a)))
        .unwrap_or(*a);
    let dir = (far - *a).normalize_or_zero();
    points
        .iter()
        .map(|p| dir.perp_dot(*p - *a).abs())
        .fold(0.0, f32::max)
}

impl ColliderShape {
    /// Vérifie que les tailles sont positives et finies.
    ///
    /// # Errors
    /// La valeur fautive.
    pub fn validate(&self) -> Result<(), String> {
        match self {
            Self::Box { half_extents: h } => {
                size("half_extents.x", h.x)?;
                size("half_extents.y", h.y)
            }
            Self::Circle { radius } => size("radius", *radius),
            Self::Capsule {
                half_height,
                radius,
            } => {
                size("radius", *radius)?;
                size("half_height", *half_height)
            }
            Self::Convex { points } => {
                if !(3..=MAX_CONVEX_POINTS).contains(&points.len()) {
                    return Err(format!(
                        "convex : {} points (entre 3 et {MAX_CONVEX_POINTS} attendus)",
                        points.len()
                    ));
                }
                finite(points)?;
                if spread(points) < 1e-4 {
                    return Err("convex : tous les points sont alignés".to_owned());
                }
                Ok(())
            }
            Self::Line { points } => {
                if points.len() < 2 {
                    return Err(format!(
                        "line : {} point (au moins 2 attendus)",
                        points.len()
                    ));
                }
                finite(points)
            }
            Self::Compound { parts } => {
                if parts.is_empty() {
                    return Err("compound sans morceau (« parts » vide)".to_owned());
                }
                for (i, part) in parts.iter().enumerate() {
                    if matches!(part.shape, Self::Line { .. } | Self::Compound { .. }) {
                        return Err(format!(
                            "parts[{i}] : un morceau est box, circle, capsule ou convex"
                        ));
                    }
                    if !(part.offset.is_finite() && part.rotation.is_finite()) {
                        return Err(format!("parts[{i}] : position ou rotation non finie"));
                    }
                    part.shape
                        .validate()
                        .map_err(|e| format!("parts[{i}] : {e}"))?;
                }
                Ok(())
            }
        }
    }

    /// `true` pour une simple ligne, sans intérieur : elle n'a pas de masse.
    #[must_use]
    pub fn is_surface(&self) -> bool {
        matches!(self, Self::Line { .. })
    }

    /// Coins opposés du rectangle qui contient la forme, avant l'échelle.
    #[must_use]
    pub fn bounds(&self) -> (Vec2, Vec2) {
        let hull = |points: &[Vec2]| {
            points
                .iter()
                .copied()
                .map(|p| (p, p))
                .reduce(|(a, b), (p, q)| (a.min(p), b.max(q)))
                .unwrap_or_default()
        };
        match self {
            Self::Box { half_extents } => (-*half_extents, *half_extents),
            Self::Circle { radius } => (Vec2::splat(-radius), Vec2::splat(*radius)),
            Self::Capsule {
                half_height,
                radius,
            } => {
                let half = Vec2::new(*radius, half_height + radius);
                (-half, half)
            }
            Self::Convex { points } | Self::Line { points } => hull(points),
            Self::Compound { parts } => {
                let corners: Vec<Vec2> = parts
                    .iter()
                    .flat_map(|part| {
                        let (a, b) = part.shape.bounds();
                        let turn = Vec2::from_angle(part.rotation);
                        [a, b, Vec2::new(a.x, b.y), Vec2::new(b.x, a.y)]
                            .map(|c| part.offset + turn.rotate(c))
                    })
                    .collect();
                hull(&corners)
            }
        }
    }

    /// Demi-tailles du rectangle qui contient la forme, avant l'échelle.
    #[must_use]
    pub fn half_size(&self) -> Vec2 {
        let (a, b) = self.bounds();
        (b - a) * 0.5
    }

    /// Forme `rapier2d`, à l'échelle `scale` (positive).
    pub(crate) fn build(&self, scale: Vec2) -> Result<rp::SharedShape, String> {
        let scaled = |points: &[Vec2]| {
            points
                .iter()
                .map(|p| rp::Vector::new(p.x * scale.x, p.y * scale.y))
                .collect::<Vec<_>>()
        };
        let farthest = |points: &[Vec2]| {
            let reach = |p: &Vec2| (*p * scale).abs().max_element();
            points.iter().map(reach).fold(0.0, f32::max)
        };
        scaled_size(match self {
            Self::Box { half_extents } => (*half_extents * scale).max_element(),
            Self::Circle { radius } => radius * scale.max_element(),
            Self::Capsule {
                half_height,
                radius,
            } => (half_height * scale.y).max(radius * scale.x),
            Self::Convex { points } | Self::Line { points } => farthest(points),
            Self::Compound { parts } => {
                let reach = |p: &ShapePart| (p.offset * scale).abs().max_element();
                parts.iter().map(reach).fold(0.0, f32::max)
            }
        })?;
        Ok(match self {
            Self::Box { half_extents: h } => rp::SharedShape::cuboid(h.x * scale.x, h.y * scale.y),
            Self::Circle { radius } => rp::SharedShape::ball(radius * scale.max_element()),
            Self::Capsule {
                half_height,
                radius,
            } => rp::SharedShape::capsule_y(half_height * scale.y, radius * scale.x),
            Self::Convex { points } => rp::SharedShape::convex_hull(&scaled(points))
                .ok_or("convex : ces points ne forment pas un polygone")?,
            Self::Line { points } => rp::SharedShape::polyline(scaled(points), None),
            Self::Compound { parts } => rp::SharedShape::compound(
                parts
                    .iter()
                    .enumerate()
                    .map(|(i, part)| {
                        let turn = Vec2::from_angle(part.rotation);
                        let along = |axis: Vec2| (scale * turn.rotate(axis)).length();
                        let shape = part
                            .shape
                            .build(Vec2::new(along(Vec2::X), along(Vec2::Y)))
                            .map_err(|e| format!("parts[{i}] : {e}"))?;
                        let at = part.offset * scale;
                        Ok((
                            rp::Pose::new(rp::Vector::new(at.x, at.y), part.rotation),
                            shape,
                        ))
                    })
                    .collect::<Result<Vec<_>, String>>()?,
            ),
        })
    }
}
