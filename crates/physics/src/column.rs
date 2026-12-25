//! Décor autour d'un corps, retrouvé une fois pour toutes les questions d'un pas : une voiture
//! lance une vingtaine de rayons vers le sol, tous au même endroit.

use glam::{DVec3, Vec3};
use rapier3d::parry::bounding_volume::{Aabb, BoundingVolume};
use rapier3d::prelude as rp;

use crate::convert::{exact, from_v, pose_at, single};
use crate::layers::layer_of;
use crate::physics3d::Physics3d;
use crate::query3d::{QueryFilter3d, RayHit3d, owner};
use crate::walls::SolidShape;

/// Hauteur (m) au-dessus et en dessous du centre : tout ce qu'un rayon vers le sol peut toucher.
const TALL: f64 = 1.0e5;

/// Solides immobiles d'une colonne du monde, de bas en haut.
#[derive(Clone)]
pub struct Column<'a> {
    center: DVec3,
    reach: f64,
    found: Vec<&'a rp::Collider>,
}

impl Physics3d {
    /// Solides immobiles à moins de `reach` mètres de `center` à plat, à toute hauteur.
    /// `filter` dit ce qui compte ; il est relu à chaque question.
    #[must_use]
    pub fn column(&self, center: Vec3, reach: f32, filter: &QueryFilter3d) -> Column<'_> {
        let filter = QueryFilter3d {
            fixed_only: true,
            ..*filter
        };
        let center = filter.place(center);
        let reach = f64::from(reach);
        let half = DVec3::new(reach, TALL, reach);
        let around = Aabb::new(exact(center - half), exact(center + half));
        let world = self.rapier();
        let mut found: Vec<rp::ColliderHandle> = filter.with(&|_| true, |f| {
            world
                .query_pipeline_with_filter(f)
                .intersect_aabb_conservative(around)
                .map(|(handle, _)| handle)
                .collect()
        });
        // Un ordre fixe : deux surfaces à la même hauteur donnent toujours la même.
        found.sort_unstable_by_key(|handle| handle.into_raw_parts());
        Column {
            center,
            reach,
            found: found
                .into_iter()
                .filter_map(|handle| world.colliders.get(handle))
                .collect(),
        }
    }
}

impl Column<'_> {
    /// Vrai si le point `at`, élargi de `radius`, reste dans la colonne.
    #[must_use]
    pub fn holds(&self, at: Vec3, radius: f32, filter: &QueryFilter3d) -> bool {
        let gap = (filter.place(at) - self.center).abs();
        gap.x.max(gap.z) + f64::from(radius) <= self.reach
    }

    /// Vrai si rien de solide ne peut toucher `shape` pendant son trajet de `from` à
    /// `from + delta`. Dans le doute, faux.
    #[must_use]
    pub fn is_clear(
        &self,
        shape: &SolidShape,
        (from, rotation): (Vec3, glam::Quat),
        delta: Vec3,
        filter: &QueryFilter3d,
    ) -> bool {
        if self.found.is_empty() {
            let wide = shape.radius() + delta.length();
            return self.holds(from, wide, filter);
        }
        let start = shape.bounds_at(&pose_at(filter.place(from), rotation));
        let end = shape.bounds_at(&pose_at(filter.place(from + delta), rotation));
        // Une marge : la recherche exacte compte aussi les surfaces à peine effleurées.
        let path = start.merged(&end).loosened(0.05);
        let (low, high) = (path.mins, path.maxs);
        let inside = low.x >= self.center.x - self.reach
            && high.x <= self.center.x + self.reach
            && low.z >= self.center.z - self.reach
            && high.z <= self.center.z + self.reach;
        inside
            && !self
                .found
                .iter()
                .any(|c| filter.accepts(c) && c.compute_aabb().intersects(&path))
    }

    /// Comme [`Physics3d::ground_below`], pour un point que la colonne contient.
    #[must_use]
    pub fn ground_below(&self, from: Vec3, depth: f32, filter: &QueryFilter3d) -> Option<RayHit3d> {
        if self.found.is_empty() || depth.is_nan() || depth <= 0.0 {
            return None;
        }
        let ray = rp::Ray::new(exact(filter.place(from)), exact(DVec3::NEG_Y));
        let mut nearest: Option<(&rp::Collider, rp::RayIntersection)> = None;
        for c in self.found.iter().filter(|c| filter.accepts(c)) {
            let far = nearest
                .as_ref()
                .map_or(f64::from(depth), |(_, hit)| hit.time_of_impact);
            if let Some(hit) = c
                .shape()
                .cast_ray_and_get_normal(c.position(), &ray, far, true)
                && nearest
                    .as_ref()
                    .is_none_or(|(_, n)| hit.time_of_impact < n.time_of_impact)
            {
                nearest = Some((c, hit));
            }
        }
        nearest.map(|(c, hit)| {
            let distance = single(hit.time_of_impact);
            RayHit3d {
                entity: owner(c),
                distance,
                point: from + Vec3::NEG_Y * distance,
                normal: from_v(hit.normal),
                layer: layer_of(c),
            }
        })
    }
}
