//! Requêtes spatiales du monde physique unique (phase 114) : rayons, balayages,
//! chevauchements et dégagement. Une seule API pour tout le moteur (tirs, caméra, sol des
//! personnages et des véhicules, IA, scripts, MCP).
//!
//! Lecture seule. Les résultats reflètent la fin du dernier pas ; après avoir posé ou retiré
//! des colliders entre deux pas, appeler [`Physics3d::refresh_queries`].

use glam::{DVec3, Quat, Vec3};
use rapier3d::parry::query::{ShapeCastOptions, contact};
use rapier3d::prelude as rp;
use se_ecs::entity::Entity;

use crate::convert::{exact, from_exact, from_v, pose_at, pose_of, single, v};
use crate::layers::{CollisionLayer, CollisionMask, layer_of};
use crate::physics3d::{ColliderShape3d, Physics3d};

/// Rayon pour [`Physics3d::cast_ray`] et [`Physics3d::cast_rays`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RayQuery3d {
    /// Origine.
    pub origin: Vec3,
    /// Direction (normalisée par le moteur).
    pub dir: Vec3,
    /// Distance maximale (m).
    pub max_distance: f32,
}

/// Impact d'un rayon.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RayHit3d {
    /// Entité touchée.
    pub entity: Entity,
    /// Distance depuis l'origine (m).
    pub distance: f32,
    /// Point d'impact.
    pub point: Vec3,
    /// Normale de la surface au point d'impact.
    pub normal: Vec3,
    /// Couche du collider touché.
    pub layer: CollisionLayer,
}

/// Impact d'un balayage de forme.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SweepHit3d {
    /// Entité touchée.
    pub entity: Entity,
    /// Part du déplacement parcourue avant le contact (0 à 1).
    pub fraction: f32,
    /// Point de contact.
    pub point: Vec3,
    /// Normale de la surface touchée.
    pub normal: Vec3,
    /// Couche du collider touché.
    pub layer: CollisionLayer,
}

/// Ce qu'une requête a le droit de toucher. Les capteurs sont toujours ignorés.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct QueryFilter3d {
    /// Couches testées (toutes par défaut).
    pub layers: CollisionMask,
    /// Seulement ce qui ne bouge pas (terrain, bâtiments, corps `fixed`).
    pub fixed_only: bool,
    /// Entité ignorée (celui qui tire, qui marche…), avec tous ses colliders.
    pub exclude: Option<Entity>,
    /// Phase 113 : point du monde d'où sont mesurées les positions de la question et de la
    /// réponse (voir [`se_ecs::local_origin`]). Le centre du monde par défaut.
    pub origin: DVec3,
    /// Ignore le sable, la neige et la boue posés en morceaux [`SOFT_PART`] (phase 176) : on s'y
    /// enfonce, on ne s'y cogne pas.
    pub hard_only: bool,
}

/// Bits du haut de la clé d'un morceau de sol meuble, donnée à
/// [`Physics3d::insert_static`](crate::Physics3d::insert_static).
pub const SOFT_PART: u64 = 0x50f7 << 48;

/// Vrai pour un morceau de sol meuble.
fn is_soft(collider: &rp::Collider) -> bool {
    ((collider.user_data >> 64) as u64) >> 48 == SOFT_PART >> 48
}

impl QueryFilter3d {
    /// Le même filtre, sans les sols meubles.
    #[must_use]
    pub fn hard(mut self) -> Self {
        self.hard_only = true;
        self
    }

    /// Décor immobile seulement.
    #[must_use]
    pub fn fixed() -> Self {
        Self {
            fixed_only: true,
            ..Self::default()
        }
    }

    /// Sol et murs : tout sauf les personnages et leurs membres.
    #[must_use]
    pub fn solid_ground() -> Self {
        Self {
            layers: CollisionMask::ALL
                .without(CollisionLayer::Character)
                .without(CollisionLayer::Ragdoll)
                .without(CollisionLayer::Projectile),
            ..Self::default()
        }
    }

    /// Le même filtre, qui ignore aussi `entity`.
    #[must_use]
    pub fn excluding(mut self, entity: Entity) -> Self {
        self.exclude = Some(entity);
        self
    }

    /// Le même filtre, pour des positions mesurées depuis `origin`.
    #[must_use]
    pub fn measured_from(mut self, origin: DVec3) -> Self {
        self.origin = origin;
        self
    }

    /// Place exacte, dans le monde, du point `at` de la question.
    pub(crate) fn place(&self, at: Vec3) -> DVec3 {
        self.origin + at.as_dvec3()
    }

    /// Le même filtre, limité aux couches `layers`.
    #[must_use]
    pub fn layers(mut self, layers: CollisionMask) -> Self {
        self.layers = layers;
        self
    }

    pub(crate) fn accepts(&self, collider: &rp::Collider) -> bool {
        self.layers.contains(layer_of(collider))
            && self.exclude.is_none_or(|e| e != owner(collider))
            && !(self.hard_only && is_soft(collider))
    }

    /// Exécute `run` avec le filtre `rapier3d` équivalent.
    pub(crate) fn with<R>(
        &self,
        accept: &dyn Fn(Entity) -> bool,
        run: impl FnOnce(rp::QueryFilter<'_>) -> R,
    ) -> R {
        let predicate =
            |_: rp::ColliderHandle, c: &rp::Collider| self.accepts(c) && accept(owner(c));
        let base = if self.fixed_only {
            rp::QueryFilter::only_fixed()
        } else {
            rp::QueryFilter::default()
        };
        run(base.exclude_sensors().predicate(&predicate))
    }
}

/// Entité propriétaire d'un collider du monde commun.
pub(crate) fn owner(collider: &rp::Collider) -> Entity {
    Entity::from_bits(collider.user_data as u64)
}

/// Distance (m) à laquelle un rayon touche `shape` posée en `at`, sans passer par le monde
/// physique : cible rembobinée d'un tir, aperçu.
#[must_use]
pub fn ray_shape(
    query: &RayQuery3d,
    shape: &ColliderShape3d,
    at: Vec3,
    rotation: Quat,
) -> Option<f32> {
    let dir = query.dir.normalize_or_zero();
    if dir == Vec3::ZERO || query.max_distance.is_nan() || query.max_distance <= 0.0 {
        return None;
    }
    let ray = rp::Ray::new(v(query.origin), v(dir));
    shape
        .build(Vec3::ONE)
        .ok()?
        .cast_ray(
            &pose_of(at, rotation),
            &ray,
            query.max_distance.into(),
            true,
        )
        .map(single)
}

/// Rayon dans un monde `rapier3d` (utilisable pendant un pas, par un pilote).
#[must_use]
pub fn ray_in(
    world: &rp::PhysicsWorld,
    query: &RayQuery3d,
    filter: &QueryFilter3d,
) -> Option<RayHit3d> {
    ray_where(world, query, filter, &|_| true)
}

/// Surface la plus proche de `at`, à moins de `reach` mètres : point, et `true` si `at` est
/// dans le solide.
#[must_use]
pub fn surface_in(
    world: &rp::PhysicsWorld,
    at: Vec3,
    reach: f32,
    filter: &QueryFilter3d,
) -> Option<(Vec3, bool)> {
    let (_, near) = filter.with(&|_| true, |f| {
        world.query_pipeline_with_filter(f).project_point(
            exact(filter.place(at)),
            reach.into(),
            false,
        )
    })?;
    let point = (from_exact(near.point) - filter.origin).as_vec3();
    Some((point, near.is_inside))
}

/// Corps mobile du solide où `at` est enfoncé, et le plus court déplacement qui l'en sort. `None` si
/// `at` est dehors, ou si le solide ne bouge pas.
#[must_use]
pub fn sunk_in(
    world: &rp::PhysicsWorld,
    at: Vec3,
    filter: &QueryFilter3d,
) -> Option<(rp::RigidBodyHandle, Vec3)> {
    let place = exact(filter.place(at));
    // Le plus proche point de surface est à moins d'un mètre dans tout objet qu'un corps déplace.
    let (collider, near) = filter.with(&|_| true, |mut f| {
        f.flags |= rp::QueryFilterFlags::EXCLUDE_FIXED;
        let solids = world.query_pipeline_with_filter(f);
        // Le plus souvent `at` n'est dans la boîte de rien : inutile de chercher la surface. Cinq
        // centimètres de plus, pour un objet que ce sous-pas vient de déplacer.
        let margin = rp::Vector::splat(0.05);
        let here = rp::Aabb::new(place - margin, place + margin);
        solids.intersect_aabb_conservative(here).next()?;
        solids.project_point(place, 1.0, false)
    })?;
    let body = world.colliders.get(collider)?.parent()?;
    let out = (from_exact(near.point) - from_exact(place)).as_vec3();
    let mobile = world.bodies.get(body)?.is_dynamic();
    (near.is_inside && mobile).then_some((body, out))
}

/// Point de surface le plus proche de `at`, à moins de `reach` mètres. `None` si rien n'est à
/// portée ou si `at` est déjà dans un solide.
#[must_use]
pub fn nearest_in(
    world: &rp::PhysicsWorld,
    at: Vec3,
    reach: f32,
    filter: &QueryFilter3d,
) -> Option<Vec3> {
    let (_, near) = filter.with(&|_| true, |f| {
        world.query_pipeline_with_filter(f).project_point(
            exact(filter.place(at)),
            reach.into(),
            true,
        )
    })?;
    (!near.is_inside).then(|| (from_exact(near.point) - filter.origin).as_vec3())
}

fn ray_where(
    world: &rp::PhysicsWorld,
    query: &RayQuery3d,
    filter: &QueryFilter3d,
    accept: &dyn Fn(Entity) -> bool,
) -> Option<RayHit3d> {
    let dir = query.dir.normalize_or_zero();
    if dir == Vec3::ZERO || query.max_distance.is_nan() || query.max_distance <= 0.0 {
        return None;
    }
    let ray = rp::Ray::new(exact(filter.place(query.origin)), v(dir));
    let (handle, hit) = filter.with(accept, |f| {
        world.cast_ray_and_get_normal(&ray, query.max_distance.into(), true, f)
    })?;
    let collider = world.colliders.get(handle)?;
    Some(RayHit3d {
        entity: owner(collider),
        distance: single(hit.time_of_impact),
        point: query.origin + dir * single(hit.time_of_impact),
        normal: from_v(hit.normal),
        layer: layer_of(collider),
    })
}

impl Physics3d {
    /// Premier impact d'un rayon.
    #[must_use]
    pub fn cast_ray(&self, query: &RayQuery3d, filter: &QueryFilter3d) -> Option<RayHit3d> {
        ray_in(self.rapier(), query, filter)
    }

    /// Comme [`Physics3d::cast_ray`], en ignorant les entités que `accept` refuse.
    #[must_use]
    pub fn cast_ray_where(
        &self,
        query: &RayQuery3d,
        filter: &QueryFilter3d,
        accept: &dyn Fn(Entity) -> bool,
    ) -> Option<RayHit3d> {
        ray_where(self.rapier(), query, filter, accept)
    }

    /// Pousse le corps dynamique de `entity` d'une impulsion (N·s) au point `at` (balle,
    /// explosion). `false` s'il n'en a pas.
    pub fn apply_impulse(&mut self, entity: Entity, impulse: Vec3, at: DVec3) -> bool {
        let Some(handle) = self.body_of(entity) else {
            return false;
        };
        let Some(body) = self.rapier_mut().bodies.get_mut(handle) else {
            return false;
        };
        if !body.is_dynamic() {
            return false;
        }
        body.apply_impulse_at_point(v(impulse), exact(at), true);
        true
    }

    /// Requêtes spatiales groupées : lance tous les rayons d'un coup, en parallèle sur les
    /// cœurs (le monde physique est en lecture seule). Résultats dans l'ordre des rayons ;
    /// les capteurs sont ignorés.
    #[must_use]
    pub fn cast_rays(&self, rays: &[RayQuery3d]) -> Vec<Option<RayHit3d>> {
        self.cast_rays_filtered(rays, &QueryFilter3d::default())
    }

    /// Comme [`Physics3d::cast_rays`], avec un filtre.
    #[must_use]
    pub fn cast_rays_filtered(
        &self,
        rays: &[RayQuery3d],
        filter: &QueryFilter3d,
    ) -> Vec<Option<RayHit3d>> {
        se_core::par_map(rays, 64, |_, q| self.cast_ray(q, filter))
    }

    /// Sol sous `from` (rayon vers le bas, sur `depth` mètres).
    #[must_use]
    pub fn ground_below(&self, from: Vec3, depth: f32, filter: &QueryFilter3d) -> Option<RayHit3d> {
        self.cast_ray(
            &RayQuery3d {
                origin: from,
                dir: Vec3::NEG_Y,
                max_distance: depth,
            },
            filter,
        )
    }

    /// Déplace `shape` de `from` à `from + delta` et renvoie le premier contact.
    #[must_use]
    pub fn sweep(
        &self,
        shape: &ColliderShape3d,
        from: Vec3,
        rotation: Quat,
        delta: Vec3,
        filter: &QueryFilter3d,
    ) -> Option<SweepHit3d> {
        if delta.length_squared() < 1e-12 || !delta.is_finite() {
            return None;
        }
        let options = ShapeCastOptions {
            max_time_of_impact: 1.0,
            // Une forme déjà au contact peut s'en éloigner ou glisser le long.
            stop_at_penetration: false,
            ..ShapeCastOptions::default()
        };
        let shape = shape.build(Vec3::ONE).ok()?;
        let start = pose_at(filter.place(from), rotation);
        let (handle, hit) = filter.with(&|_| true, |f| {
            self.rapier()
                .cast_shape(&start, v(delta), &*shape, options, f)
        })?;
        let collider = self.rapier().colliders.get(handle)?;
        Some(SweepHit3d {
            entity: owner(collider),
            fraction: single(hit.time_of_impact).clamp(0.0, 1.0),
            point: (from_exact(hit.witness1) - filter.origin).as_vec3(),
            normal: from_v(hit.normal1),
            layer: layer_of(collider),
        })
    }

    /// Entités dont un collider chevauche `shape`, sans doublon, dans un ordre fixe.
    #[must_use]
    pub fn overlap(
        &self,
        shape: &ColliderShape3d,
        at: Vec3,
        rotation: Quat,
        filter: &QueryFilter3d,
    ) -> Vec<Entity> {
        let Ok(shape) = shape.build(Vec3::ONE) else {
            return Vec::new();
        };
        let mut found: Vec<Entity> = filter.with(&|_| true, |f| {
            self.rapier()
                .intersect_shape(pose_at(filter.place(at), rotation), &*shape, f)
                .map(|(_, c)| owner(c))
                .collect()
        });
        found.sort_unstable();
        found.dedup();
        found
    }

    /// Position corrigée de `shape` posée en `at`, sortie des murs à l'horizontale. Une
    /// surface dont la normale monte à plus de `walkable_y` est un sol, pas un mur.
    #[must_use]
    pub fn push_out(
        &self,
        shape: &ColliderShape3d,
        at: Vec3,
        rotation: Quat,
        walkable_y: f32,
        filter: &QueryFilter3d,
    ) -> Vec3 {
        let Ok(shape) = shape.build(Vec3::ONE) else {
            return at;
        };
        let mut p = at;
        // Un coin entre deux murs demande quelques passes.
        for _ in 0..6 {
            let here = pose_at(filter.place(p), rotation);
            let mut deepest = Vec3::ZERO;
            filter.with(&|_| true, |f| {
                for (_, c) in self.rapier().intersect_shape(here, &*shape, f) {
                    let Ok(Some(hit)) = contact(c.position(), c.shape(), &here, &*shape, 0.0)
                    else {
                        continue;
                    };
                    let n = from_v(hit.normal1);
                    if hit.dist >= -1e-4 || n.y.abs() > walkable_y {
                        continue;
                    }
                    let flat = Vec3::new(n.x, 0.0, n.z);
                    let along = flat.length();
                    if along < 1e-3 {
                        continue;
                    }
                    // Distance à parcourir à plat pour sortir d'une paroi inclinée.
                    let push = flat / along * (-single(hit.dist) / along);
                    if push.length_squared() > deepest.length_squared() {
                        deepest = push;
                    }
                }
            });
            if deepest == Vec3::ZERO {
                break;
            }
            p += deepest;
        }
        p
    }

    /// Met les requêtes à jour sans avancer la simulation (après avoir posé, déplacé ou
    /// retiré des colliders entre deux pas ; monde miroir d'un client).
    pub fn refresh_queries(&mut self) {
        // Pas de durée nulle, et non `detect_collisions` : celui-ci oublie d'éveiller les corps
        // neufs, qui resteraient figés ensuite.
        self.apply_changes();
        self.statics_changed = false;
    }
}
