//! Murs vus par un gros corps en plusieurs morceaux (caisse d'un véhicule) : balayage,
//! dégagement et point de contact, d'après toute la surface touchée et non un seul point.

use std::sync::Arc;

use glam::{Quat, Vec3};
use rapier3d::parry::query::{ContactManifold, DefaultQueryDispatcher, PersistentQueryDispatcher};
use rapier3d::prelude as rp;

use crate::convert::{from_exact, from_v, pose_at, single, v};
use crate::physics3d::{ColliderShape3d, Physics3d};
use crate::query3d::{QueryFilter3d, SweepHit3d, owner};

/// Forme prête pour les requêtes : à garder d'un tick à l'autre, la construire coûte cher.
#[derive(Clone)]
pub struct SolidShape(rp::SharedShape, f32);

impl std::fmt::Debug for SolidShape {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "SolidShape({:?})", self.0.shape_type())
    }
}

impl SolidShape {
    /// Prépare `shape`.
    ///
    /// # Errors
    /// Forme sans volume.
    pub fn new(shape: &ColliderShape3d) -> Result<Self, String> {
        let shape = shape.build(Vec3::ONE)?;
        let bounds = shape.compute_local_aabb();
        let radius = from_exact(bounds.mins.abs().max(bounds.maxs.abs())).length() as f32;
        Ok(Self(shape, radius))
    }

    /// Rayon (m) d'une boule centrée sur son origine qui la contient, quel que soit son sens.
    #[must_use]
    pub fn radius(&self) -> f32 {
        self.1
    }

    /// Boîte qui l'entoure, posée en `at`.
    pub(crate) fn bounds_at(&self, at: &rp::Pose) -> rapier3d::parry::bounding_volume::Aabb {
        self.0.compute_aabb(at)
    }
}

/// Mur dans lequel un corps s'est enfoncé.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WallContact {
    /// Chemin à plat pour en sortir (m).
    pub push: Vec3,
    /// Milieu de la surface touchée.
    pub point: Vec3,
}

/// Obstacles praticables qu'un balayage enjambe avant d'abandonner.
const SKIPPED: usize = 4;
/// Deux contacts dont les normales s'écartent de moins de 20° sont le même mur.
const SAME_WALL: f32 = 0.94;

impl Physics3d {
    /// Premier mur sur le trajet de `shape`. Une surface dont la normale monte à plus de
    /// `walkable_y` est un sol : il ne cache pas le mur qui vient derrière.
    #[must_use]
    pub fn sweep_to_wall(
        &self,
        shape: &SolidShape,
        (from, rotation): (Vec3, Quat),
        delta: Vec3,
        walkable_y: f32,
        filter: &QueryFilter3d,
    ) -> Option<SweepHit3d> {
        let mut floors = Vec::new();
        for _ in 0..SKIPPED {
            let hit = self.sweep_shape(&shape.0, (from, rotation), delta, filter, &|e| {
                !floors.contains(&e)
            })?;
            if hit.normal.y.abs() <= walkable_y && hit.normal.dot(delta) < 0.0 {
                return Some(hit);
            }
            floors.push(hit.entity);
        }
        None
    }

    /// Mur le plus enfoncé dans le corps fait de `parts`, posé en `at`. `around` englobe tous
    /// les morceaux : loin de tout, lui seul est essayé et ils ne sont pas demandés.
    #[must_use]
    pub fn wall_contact(
        &self,
        around: &SolidShape,
        parts: &dyn Fn() -> Arc<Vec<SolidShape>>,
        (at, rotation): (Vec3, Quat),
        walkable_y: f32,
        filter: &QueryFilter3d,
    ) -> Option<WallContact> {
        let here = pose_at(filter.place(at), rotation);
        let mut ready = None;
        let mut found: Vec<(Vec3, Vec3)> = Vec::new();
        let mut manifolds: Vec<ContactManifold<(), ()>> = Vec::new();
        filter.with(&|_| true, |f| {
            for (_, c) in self.rapier().intersect_shape(here, &*around.0, f) {
                let between = c.position().inv_mul(&here);
                for part in ready.get_or_insert_with(parts).iter() {
                    manifolds.clear();
                    let known = DefaultQueryDispatcher.contact_manifolds(
                        &between,
                        c.shape(),
                        &*part.0,
                        0.0,
                        &mut manifolds,
                        &mut None,
                    );
                    if known.is_err() {
                        continue;
                    }
                    for m in &manifolds {
                        let place = m
                            .subshape_pos1()
                            .map_or(*c.position(), |local| *c.position() * *local);
                        let n = from_v(place.rotation * m.local_n1);
                        let mut flat = Vec3::new(n.x, 0.0, n.z);
                        let along = flat.length();
                        if n.y.abs() > walkable_y || along < 1e-3 {
                            continue;
                        }
                        let outward = flat;
                        for p in &m.points {
                            flat = outward;
                            let mut deep = -single(p.dist);
                            if deep <= 1e-4 {
                                continue;
                            }
                            let point = from_exact(place * p.local_p1) - filter.origin;
                            // Mur mince franchi de plus de sa moitié : le chemin le plus court
                            // sort de l'autre côté. Le corps reste du côté de son milieu.
                            if flat.dot(at - point.as_vec3()) < 0.0 {
                                let Some(s) = part.0.as_support_map() else {
                                    continue;
                                };
                                let end = s.support_point(&here, v(flat));
                                let end = (from_exact(end) - filter.origin).as_vec3();
                                deep = (end - point.as_vec3()).dot(flat) / along;
                                flat = -flat;
                                if deep <= 1e-4 {
                                    continue;
                                }
                            }
                            // Distance à parcourir à plat pour sortir d'une paroi inclinée.
                            found.push((flat * (deep / (along * along)), point.as_vec3()));
                        }
                    }
                }
            }
        });
        // L'ordre des colliders rendus par l'arbre ne doit pas changer le résultat.
        found.sort_unstable_by(|a, b| {
            let key = |x: &(Vec3, Vec3)| [x.0.x, x.0.z, x.1.x, x.1.y, x.1.z];
            key(a)
                .iter()
                .zip(key(b))
                .map(|(a, b)| a.total_cmp(&b))
                .find(|o| o.is_ne())
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        middle_of(&found).map(|(push, point)| WallContact { push, point })
    }

    /// Balayage d'une forme prête, sans les entités que `accept` refuse.
    fn sweep_shape(
        &self,
        shape: &rp::SharedShape,
        (from, rotation): (Vec3, Quat),
        delta: Vec3,
        filter: &QueryFilter3d,
        accept: &dyn Fn(bevy_ecs::entity::Entity) -> bool,
    ) -> Option<SweepHit3d> {
        if delta.length_squared() < 1e-12 || !delta.is_finite() {
            return None;
        }
        let options = rapier3d::parry::query::ShapeCastOptions {
            max_time_of_impact: 1.0,
            stop_at_penetration: false,
            ..Default::default()
        };
        let start = pose_at(filter.place(from), rotation);
        let (handle, hit) = filter.with(accept, |f| {
            self.rapier()
                .cast_shape(&start, v(delta), &**shape, options, f)
        })?;
        let collider = self.rapier().colliders.get(handle)?;
        Some(SweepHit3d {
            entity: owner(collider),
            fraction: single(hit.time_of_impact).clamp(0.0, 1.0),
            point: (from_exact(hit.witness1) - filter.origin).as_vec3(),
            normal: from_v(hit.normal1),
            layer: crate::layers::layer_of(collider),
        })
    }
}

/// Plus grand enfoncement, et milieu de la surface touchée : entre les deux bouts du contact
/// sur ce mur, plus près du plus enfoncé.
fn middle_of(found: &[(Vec3, Vec3)]) -> Option<(Vec3, Vec3)> {
    let (push, _) = found.iter().copied().reduce(|a, b| {
        if b.0.length_squared() > a.0.length_squared() {
            b
        } else {
            a
        }
    })?;
    let way = push.normalize_or_zero();
    let side = way.cross(Vec3::Y);
    let wall: Vec<(f32, f32, Vec3)> = found
        .iter()
        .map(|(p, at)| (p.dot(way), at.dot(side), *at))
        .zip(found)
        .filter(|((deep, ..), (p, _))| *deep >= SAME_WALL * p.length())
        .map(|(x, _)| x)
        .collect();
    let (left, right) = wall
        .iter()
        .fold((f32::MAX, f32::MIN), |(l, r), w| (l.min(w.1), r.max(w.1)));
    // Au bout, le plus enfoncé des points compte.
    let end = |along: f32| {
        wall.iter()
            .filter(|w| (w.1 - along).abs() < 0.05)
            .copied()
            .reduce(|a, b| if b.0 > a.0 { b } else { a })
    };
    let ((da, _, a), (db, _, b)) = (end(left)?, end(right)?);
    Some((push, (a * da + b * db) / (da + db)))
}
