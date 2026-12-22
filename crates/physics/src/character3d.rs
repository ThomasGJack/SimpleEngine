//! Contrôleur de personnage dans le monde physique 3D (voir [`crate::character`]).

use std::sync::Arc;

use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use glam::{Quat, Vec3};
use rapier3d::parry::query::{ShapeCastOptions, contact};
use rapier3d::prelude as rp;

use crate::character::{
    Capsule, CharacterConfig, CharacterInput, CharacterPush, CharacterState, CharacterStep,
    CharacterWater, Space, Touch, free_place, step,
};
use crate::layers::{CollisionLayer, CollisionMask, layer_of};
use crate::physics3d::{Physics3d, RigidBody3d, from_v, pose_of, v};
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

struct Space3d<'a> {
    waters: Option<&'a WaterMap>,
    world: &'a rp::PhysicsWorld,
    exclude: Option<Entity>,
}

impl Space3d<'_> {
    fn with<R>(&self, run: impl FnOnce(rp::QueryFilter<'_>) -> R) -> R {
        let layers = character_blockers();
        let accepts = |_: rp::ColliderHandle, c: &rp::Collider| {
            let groups = c.collision_groups();
            let me = CollisionMask::ALL.groups(CollisionLayer::Character);
            layers.contains(layer_of(c))
                && groups.filter.intersects(me.memberships)
                && self.exclude != Some(owner(c))
        };
        run(rp::QueryFilter::default()
            .exclude_sensors()
            .predicate(&accepts))
    }
}

fn shape(capsule: Capsule) -> rp::Capsule {
    rp::Capsule::new_y(capsule.0, capsule.1)
}

fn at(capsule: Capsule, p: Vec3) -> rp::Pose {
    pose_of(p + Vec3::Y * capsule.2, Quat::IDENTITY)
}

impl Space for Space3d<'_> {
    fn sweep(&self, capsule: Capsule, from: Vec3, delta: Vec3, skin: f32) -> Option<Touch> {
        // En mètres : les tolérances de `parry` sont des longueurs.
        let length = delta.length();
        let dir = delta.normalize_or_zero();
        let options = ShapeCastOptions {
            max_time_of_impact: length,
            target_distance: skin,
            // Déjà au contact : on peut s'en éloigner ou glisser le long.
            stop_at_penetration: false,
            compute_impact_geometry_on_penetration: true,
        };
        let shape = shape(capsule);
        let start = at(capsule, from);
        let (handle, hit) =
            self.with(|f| self.world.cast_shape(&start, v(dir), &shape, options, f))?;
        let collider = self.world.colliders.get(handle)?;
        let body = collider.parent().and_then(|h| self.world.bodies.get(h));
        // Le balayage s'arrête à un ou deux centimètres près quand il part du contact : la
        // distance exacte à l'arrivée donne la vraie normale et la vraie longueur.
        let mut travel = hit.time_of_impact;
        let (mut point, mut normal) = (from_v(hit.witness1), from_v(hit.normal1));
        let there = at(capsule, from + dir * travel);
        if let Ok(Some(near)) = contact(
            collider.position(),
            collider.shape(),
            &there,
            &shape,
            2.0 * skin,
        ) {
            let n = from_v(near.normal1);
            let closing = -dir.dot(n);
            (point, normal) = (from_v(near.point1), n);
            if closing > 1e-3 {
                travel += ((near.dist - skin) / closing).min(0.0);
            }
        }
        Some(Touch {
            fraction: (travel.max(-skin) / length).min(1.0),
            point,
            normal,
            entity: owner(collider),
            velocity: body.map_or(Vec3::ZERO, |b| from_v(b.velocity_at_point(v(point)))),
            dynamic: body.is_some_and(rp::RigidBody::is_dynamic),
        })
    }

    fn ray_down(&self, from: Vec3, depth: f32) -> Option<(f32, Vec3)> {
        let ray = rp::Ray::new(v(from), v(Vec3::NEG_Y));
        self.with(|f| self.world.cast_ray_and_get_normal(&ray, depth, true, f))
            .map(|(_, hit)| (from.y - hit.time_of_impact, from_v(hit.normal)))
    }

    fn water(&self, feet: Vec3) -> Option<CharacterWater> {
        self.waters.and_then(|water| water(feet))
    }

    fn penetration(&self, capsule: Capsule, p: Vec3) -> Option<Vec3> {
        let shape = shape(capsule);
        let here = at(capsule, p);
        let mut deepest = Vec3::ZERO;
        self.with(|f| {
            for (_, c) in self.world.intersect_shape(here, &shape, f) {
                if let Ok(Some(hit)) = contact(c.position(), c.shape(), &here, &shape, 0.0) {
                    let out = from_v(hit.normal1) * -hit.dist;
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
            world: self.rapier(),
            exclude,
        };
        step(&space, config, feet, state, input, dt, false)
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
            let impulse = (missing * body.mass()).clamp(0.0, push.max_impulse);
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
            world: self.rapier(),
            exclude: None,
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
        let Some((body, collider, offset)) = self.handles_of(entity) else {
            return;
        };
        let world = self.rapier_mut();
        if let Some(body) = body.and_then(|h| world.bodies.get_mut(h)) {
            let mut pose = *body.position();
            pose.translation = v(at);
            body.set_position(pose, false);
        } else if let Some(c) = world.colliders.get_mut(collider) {
            let mut pose = *c.position();
            pose.translation = v(at) + pose.rotation * v(offset);
            c.set_position(pose);
        }
        self.refresh_queries();
    }

    /// Endroit libre le plus proche pour faire apparaître un personnage : posé sur le sol de
    /// ce point (le plus proche sous `feet`, sinon le plus haut), hors des murs.
    #[must_use]
    pub fn stand_at(&self, config: &CharacterConfig, feet: Vec3) -> Vec3 {
        let space = Space3d {
            waters: self.waters.as_ref(),
            world: self.rapier(),
            exclude: None,
        };
        let capsule = config.capsule(false);
        let down = |from: Vec3| {
            let ray = rp::Ray::new(v(from), v(Vec3::NEG_Y));
            space
                .with(|f| self.rapier().cast_ray(&ray, 4000.0, true, f))
                .map(|(_, toi)| from.y - toi)
        };
        free_place(&space, capsule, feet, Vec3::Z, |p| {
            let y = down(p + Vec3::Y * config.step_height)
                .or_else(|| down(Vec3::new(p.x, 2000.0, p.z)));
            Vec3::new(p.x, y.unwrap_or(p.y), p.z)
        })
    }
}
