//! Contrôleur de personnage dans le monde physique 3D (voir [`crate::character`]).

use std::collections::HashMap;
use std::sync::Arc;

use glam::{DVec3, Quat, Vec3};
use rapier3d::parry::query::{ShapeCastOptions, contact};
use rapier3d::prelude as rp;
use se_ecs::entity::Entity;
use se_ecs::local_origin;
use se_ecs::world::World;

use crate::character::{
    Capsule, CharacterConfig, CharacterInput, CharacterPush, CharacterState, CharacterStep,
    CharacterWater, Space, Touch, free_place, step,
};
use crate::climb::Seen;
use crate::layers::{CollisionLayer, CollisionMask, layer_of};
use crate::physics3d::{Physics3d, RigidBody3d, exact, from_exact, from_v, pose_of, single, v};
use crate::query3d::owner;

/// Couches qui arrêtent un personnage : ni les autres personnages (deux joueurs se croisent
/// sans se bloquer ni fausser leur prédiction), ni les corps inertes, projectiles et débris.
#[must_use]
pub fn character_blockers() -> CollisionMask {
    CollisionMask::ALL
        .without(CollisionLayer::Character)
        .without(CollisionLayer::Ragdoll)
        .without(CollisionLayer::Projectile)
        .without(CollisionLayer::Debris)
}

/// Eau connue en un point (les pieds d'un personnage).
pub type WaterMap = Arc<dyn Fn(Vec3) -> Option<CharacterWater> + Send + Sync>;

/// Part de l'allure qu'un sol meuble laisse à qui a les pieds en ce point : 1 sur un sol dur.
pub type SoilMap = Arc<dyn Fn(DVec3) -> f32 + Send + Sync>;

/// Phase 113 : point du monde d'où mesurer les positions d'un personnage placé en `feet` : le
/// centre du monde près de lui, sinon le personnage lui-même, pour que ses pas ne soient pas
/// arrondis. Il ne dépend que de `feet` : serveur et client font le même calcul.
fn frame(feet: DVec3) -> DVec3 {
    if se_ecs::local_origin(feet) == DVec3::ZERO {
        DVec3::ZERO
    } else {
        feet.with_y(0.0)
    }
}

struct Space3d<'a> {
    waters: Option<&'a WaterMap>,
    soils: Option<&'a SoilMap>,
    world: &'a rp::PhysicsWorld,
    /// Point du monde d'où sont mesurées les positions.
    origin: rp::Vector,
    exclude: Option<Entity>,
    /// Ce que le personnage porte ne l'arrête pas.
    families: Option<&'a crate::family::Families>,
    /// Objets dont le jeu dit si l'on y grimpe.
    climbables: &'a HashMap<Entity, bool>,
}

impl Space3d<'_> {
    fn with<R>(&self, run: impl FnOnce(rp::QueryFilter<'_>) -> R) -> R {
        let layers = character_blockers();
        let accepts = |_: rp::ColliderHandle, c: &rp::Collider| {
            let groups = c.collision_groups();
            let me = CollisionMask::ALL.groups(CollisionLayer::Character);
            layers.contains(layer_of(c))
                && groups.filter.intersects(me.memberships)
                && self.exclude.is_none_or(|e| {
                    let other = owner(c);
                    e != other && !self.families.is_some_and(|f| f.same(e, other))
                })
        };
        run(rp::QueryFilter::default()
            .exclude_sensors()
            .predicate(&accepts))
    }
}

fn shape(capsule: Capsule) -> rp::Capsule {
    rp::Capsule::new_y(capsule.0.into(), capsule.1.into())
}

impl Space3d<'_> {
    fn at(&self, capsule: Capsule, p: Vec3) -> rp::Pose {
        let mut pose = pose_of(p + Vec3::Y * capsule.2, Quat::IDENTITY);
        pose.translation += self.origin;
        pose
    }
}

impl Space for Space3d<'_> {
    fn sweep(&self, capsule: Capsule, from: Vec3, delta: Vec3, skin: f32) -> Option<Touch> {
        // En mètres : les tolérances de `parry` sont des longueurs.
        let length = delta.length();
        let dir = delta.normalize_or_zero();
        let options = ShapeCastOptions {
            max_time_of_impact: length.into(),
            target_distance: skin.into(),
            // Déjà au contact : on peut s'en éloigner ou glisser le long.
            stop_at_penetration: false,
            compute_impact_geometry_on_penetration: true,
        };
        let shape = shape(capsule);
        let start = self.at(capsule, from);
        let (handle, hit) =
            self.with(|f| self.world.cast_shape(&start, v(dir), &shape, options, f))?;
        let collider = self.world.colliders.get(handle)?;
        let body = collider.parent().and_then(|h| self.world.bodies.get(h));
        // Le balayage s'arrête à un ou deux centimètres près quand il part du contact : la
        // distance exacte à l'arrivée donne la vraie normale et la vraie longueur.
        let mut travel = single(hit.time_of_impact);
        let (mut point, mut normal) = (from_v(hit.witness1 - self.origin), from_v(hit.normal1));
        let there = self.at(capsule, from + dir * travel);
        if let Ok(Some(near)) = contact(
            collider.position(),
            collider.shape(),
            &there,
            &shape,
            (2.0 * skin).into(),
        ) {
            let n = from_v(near.normal1);
            let closing = -dir.dot(n);
            (point, normal) = (from_v(near.point1 - self.origin), n);
            if closing > 1e-3 {
                travel += ((single(near.dist) - skin) / closing).min(0.0);
            }
        }
        Some(Touch {
            fraction: (travel.max(-skin) / length).min(1.0),
            point,
            normal,
            entity: owner(collider),
            velocity: body.map_or(Vec3::ZERO, |b| {
                from_v(b.velocity_at_point(v(point) + self.origin))
            }),
            dynamic: body.is_some_and(rp::RigidBody::is_dynamic),
        })
    }

    fn ray_down(&self, from: Vec3, depth: f32) -> Option<(f32, Vec3)> {
        let ray = rp::Ray::new(v(from) + self.origin, v(Vec3::NEG_Y));
        self.with(|f| {
            self.world
                .cast_ray_and_get_normal(&ray, depth.into(), true, f)
        })
        .map(|(_, hit)| (from.y - single(hit.time_of_impact), from_v(hit.normal)))
    }

    fn ray(&self, from: Vec3, dir: Vec3, far: f32) -> Option<Seen> {
        let ray = rp::Ray::new(v(from) + self.origin, v(dir));
        let (handle, hit) = self.with(|f| {
            self.world
                .cast_ray_and_get_normal(&ray, far.into(), true, f)
        })?;
        let collider = self.world.colliders.get(handle)?;
        let distance = single(hit.time_of_impact);
        let velocity = collider
            .parent()
            .and_then(|h| self.world.bodies.get(h))
            .map_or(Vec3::ZERO, |b| {
                from_v(b.velocity_at_point(ray.origin + v(dir * distance)))
            });
        Some(Seen {
            distance,
            normal: from_v(hit.normal),
            velocity,
            climbable: self.climbables.get(&owner(collider)).copied(),
            rock: layer_of(collider) == CollisionLayer::Terrain,
        })
    }

    fn water(&self, feet: Vec3) -> Option<CharacterWater> {
        self.waters
            .and_then(|water| water((from_exact(self.origin) + feet.as_dvec3()).as_vec3()))
    }

    fn pace(&self, feet: Vec3) -> f32 {
        (self.soils).map_or(1.0, |pace| pace(from_exact(self.origin) + feet.as_dvec3()))
    }

    fn penetration(&self, capsule: Capsule, p: Vec3) -> Option<Vec3> {
        let shape = shape(capsule);
        let here = self.at(capsule, p);
        let mut deepest = Vec3::ZERO;
        self.with(|f| {
            for (_, c) in self.world.intersect_shape(here, &shape, f) {
                if let Ok(Some(hit)) = contact(c.position(), c.shape(), &here, &shape, 0.0) {
                    let out = from_v(hit.normal1) * -single(hit.dist);
                    if hit.dist < -1e-3 && out.length_squared() > deepest.length_squared() {
                        deepest = out;
                    }
                }
            }
        });
        (deepest != Vec3::ZERO).then_some(deepest)
    }
}

impl Physics3d {
    /// Eau à la verticale de `p`, telle que les personnages la sentent ; `None` au sec.
    #[must_use]
    pub fn water_at(&self, p: Vec3) -> Option<CharacterWater> {
        self.waters.as_ref().and_then(|water| water(p))
    }

    /// Eau où les personnages marchent, nagent et dérivent. Donnée par `se_liquid`.
    pub fn set_waters(&mut self, waters: Option<WaterMap>) {
        self.waters = waters;
    }

    /// Sols meubles qui ralentissent les personnages. Donnés par `se_grains`.
    pub fn set_soils(&mut self, soils: Option<SoilMap>) {
        self.soils = soils;
    }

    /// Part de l'allure que le sol laisse aux pieds posés en `p`.
    #[must_use]
    pub fn pace_at(&self, p: DVec3) -> f32 {
        self.soils.as_ref().map_or(1.0, |pace| pace(p))
    }

    /// Un pas de personnage : `feet` est la position de ses pieds. Lecture seule (utilisable
    /// en parallèle pour une foule) ; appliquer ensuite [`Physics3d::push_bodies`] là où la
    /// physique fait autorité.
    #[must_use]
    pub fn move_character(
        &self,
        config: &CharacterConfig,
        feet: Vec3,
        state: &CharacterState,
        input: &CharacterInput,
        dt: f32,
        exclude: Option<Entity>,
    ) -> CharacterStep {
        let space = Space3d {
            waters: self.waters.as_ref(),
            soils: self.soils.as_ref(),
            world: self.rapier(),
            origin: rp::Vector::ZERO,
            exclude,
            families: Some(&self.families),
            climbables: &self.climbables,
        };
        step(&space, config, feet, state, input, dt, false)
    }

    /// Comme [`Physics3d::move_character`], position exacte même à 100 km du centre du monde
    /// (phase 113) : elle est renvoyée à part, [`CharacterStep::position`] n'en est que
    /// l'arrondi.
    #[must_use]
    pub fn move_character_exact(
        &self,
        config: &CharacterConfig,
        feet: DVec3,
        state: &CharacterState,
        input: &CharacterInput,
        dt: f32,
        exclude: Option<Entity>,
    ) -> (CharacterStep, DVec3) {
        let origin = frame(feet);
        let space = Space3d {
            waters: self.waters.as_ref(),
            soils: self.soils.as_ref(),
            world: self.rapier(),
            origin: exact(origin),
            exclude,
            families: Some(&self.families),
            climbables: &self.climbables,
        };
        let feet = (feet - origin).as_vec3();
        let mut out = step(&space, config, feet, state, input, dt, false);
        let place = out.position.as_dvec3() + origin;
        out.position = place.as_vec3();
        (out, place)
    }

    /// Prise la plus proche de `near` pour une main ou un pied d'un corps tourné vers `ahead` :
    /// point du monde et normale. `rough` : la paroi tient partout (roche, grillage, tronc).
    #[must_use]
    pub fn hold_near(
        &self,
        near: DVec3,
        ahead: Vec3,
        rough: bool,
        exclude: Option<Entity>,
    ) -> Option<(DVec3, Vec3)> {
        let origin = frame(near);
        let space = Space3d {
            waters: None,
            soils: None,
            world: self.rapier(),
            origin: exact(origin),
            exclude,
            families: Some(&self.families),
            climbables: &self.climbables,
        };
        crate::climb::hold_near(&space, (near - origin).as_vec3(), ahead, rough)
            .map(|(p, n)| (origin + p.as_dvec3(), n))
    }

    /// Pousse les objets rencontrés par un personnage : chacun prend au plus la vitesse de
    /// marche, avec une force bornée (un camion ne bouge pas).
    pub fn push_bodies(&mut self, pushes: &[CharacterPush]) {
        for push in pushes {
            let Some(body) = self
                .body_of(push.entity)
                .and_then(|h| self.rapier_mut().bodies.get_mut(h))
            else {
                continue;
            };
            let dir = push.velocity.normalize_or_zero();
            let missing = push.velocity.length() - from_v(body.linvel()).dot(dir);
            let impulse = (missing * single(body.mass()))
                .max(0.0)
                .min(push.max_impulse);
            if body.is_dynamic() && impulse > 0.0 {
                // Au centre de masse : un appui ne fait pas basculer une caisse.
                body.apply_impulse(v(dir * impulse), true);
            }
        }
    }

    /// Écrit dans l'ECS la vitesse donnée par une poussée faite entre deux ticks (joueur du
    /// réseau, balle) : une partie enregistrée la rejoue comme tout changement extérieur.
    pub fn publish_velocity(&self, world: &mut World, entity: Entity) {
        if let Some(from) = self
            .body_of(entity)
            .and_then(|h| self.rapier().bodies.get(h))
            && let Some(mut body) = world.get_mut::<RigidBody3d>(entity)
        {
            body.velocity = from_v(from.linvel());
            body.angular_velocity = from_v(from.angvel());
        }
    }

    /// Ligne droite de `from` à `to` pour un personnage debout : au but, ou contre le premier
    /// obstacle (téléportation, ruée). Les marches et les trottoirs passent.
    #[must_use]
    pub fn glide(&self, config: &CharacterConfig, from: Vec3, to: Vec3) -> Vec3 {
        let space = Space3d {
            waters: self.waters.as_ref(),
            soils: self.soils.as_ref(),
            world: self.rapier(),
            origin: rp::Vector::ZERO,
            exclude: None,
            families: None,
            climbables: &self.climbables,
        };
        let raised = Vec3::Y * config.step_height;
        let mut capsule = config.capsule(false);
        capsule.0 = (capsule.0 - config.step_height * 0.5).max(0.0);
        capsule.2 -= config.step_height * 0.5;
        let delta = to - from;
        match space.sweep(capsule, from + raised, delta, 0.01) {
            Some(touch) => from + delta * touch.fraction.max(0.0),
            None => to,
        }
    }

    /// Pose le collider de `entity` ailleurs, sans toucher à l'ECS, et met les requêtes à
    /// jour (plateforme avancée par la prédiction d'un client).
    pub fn place(&mut self, entity: Entity, at: Vec3) {
        self.place_exact(entity, at.as_dvec3());
    }

    /// Comme [`Self::place`], sans perdre de précision loin du centre du monde.
    pub fn place_exact(&mut self, entity: Entity, at: DVec3) {
        let Some((body, collider, offset)) = self.handles_of(entity) else {
            return;
        };
        let world = self.rapier_mut();
        if let Some(body) = body.and_then(|h| world.bodies.get_mut(h)) {
            let mut pose = *body.position();
            pose.translation = exact(at);
            body.set_position(pose, false);
        } else if let Some(c) = world.colliders.get_mut(collider) {
            let mut pose = *c.position();
            pose.translation = exact(at) + pose.rotation * v(offset);
            c.set_position(pose);
        }
        self.refresh_queries();
    }

    /// Endroit libre le plus proche pour faire apparaître un personnage : posé sur le sol de
    /// ce point (le plus proche sous `feet`, sinon le plus haut), hors des murs.
    #[must_use]
    pub fn stand_at(&self, config: &CharacterConfig, feet: Vec3) -> Vec3 {
        self.stand_at_exact(config, feet.as_dvec3()).as_vec3()
    }

    /// Comme [`Self::stand_at`], au dixième de millimètre même loin du centre du monde.
    #[must_use]
    pub fn stand_at_exact(&self, config: &CharacterConfig, feet: DVec3) -> DVec3 {
        let origin = local_origin(feet);
        let space = Space3d {
            waters: self.waters.as_ref(),
            soils: self.soils.as_ref(),
            world: self.rapier(),
            origin: exact(origin),
            exclude: None,
            families: None,
            climbables: &self.climbables,
        };
        let capsule = config.capsule(false);
        let down = |from: Vec3| {
            let ray = rp::Ray::new(exact(origin + from.as_dvec3()), v(Vec3::NEG_Y));
            space
                .with(|f| self.rapier().cast_ray(&ray, 4000.0, true, f))
                .map(|(_, toi)| from.y - single(toi))
        };
        let local = (feet - origin).as_vec3();
        let found = free_place(&space, capsule, local, Vec3::Z, |p| {
            let y = down(p + Vec3::Y * config.step_height)
                .or_else(|| down(Vec3::new(p.x, 2000.0, p.z)));
            Vec3::new(p.x, y.unwrap_or(p.y), p.z)
        });
        origin + found.as_dvec3()
    }
}
