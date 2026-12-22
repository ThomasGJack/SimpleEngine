//! Contrôleur de personnage dans le monde physique 2D (voir [`crate::character`]) : vue de
//! dessus ou vue de côté selon [`CharacterView`]. La position est le centre du sprite.

use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use glam::{Vec2, Vec3};
use rapier2d::parry::query::{ShapeCastOptions, contact};
use rapier2d::prelude as rp;

use crate::RigidBody;
use crate::character::{
    Capsule, CharacterConfig, CharacterInput, CharacterPush, CharacterState, CharacterStep,
    CharacterView, Space, Touch, free_place, step,
};
use crate::world::Physics;

struct Space2d<'a> {
    world: &'a rp::PhysicsWorld,
    exclude: Option<Entity>,
}

fn v(x: Vec3) -> rp::Vector {
    rp::Vector::new(x.x, x.y)
}

fn from_v(x: rp::Vector) -> Vec3 {
    Vec3::new(x.x, x.y, 0.0)
}

pub(crate) fn owner(c: &rp::Collider) -> Entity {
    Entity::from_bits(c.user_data as u64)
}

fn at(capsule: Capsule, p: Vec3) -> rp::Pose {
    rp::Pose::new(v(p + Vec3::Y * capsule.2), 0.0)
}

fn shape(capsule: Capsule) -> rp::Capsule {
    rp::Capsule::new_y(capsule.0, capsule.1)
}

impl Space2d<'_> {
    fn with<R>(&self, run: impl FnOnce(rp::QueryFilter<'_>) -> R) -> R {
        let accepts = |_: rp::ColliderHandle, c: &rp::Collider| self.exclude != Some(owner(c));
        run(rp::QueryFilter::default()
            .exclude_sensors()
            .predicate(&accepts))
    }
}

impl Space for Space2d<'_> {
    fn sweep(&self, capsule: Capsule, from: Vec3, delta: Vec3, skin: f32) -> Option<Touch> {
        // En mètres : les tolérances de `parry` sont des longueurs.
        let length = delta.length();
        let dir = delta.normalize_or_zero();
        let options = ShapeCastOptions {
            max_time_of_impact: length,
            target_distance: skin,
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

impl Physics {
    /// Un pas de personnage 2D : `center` est le centre du sprite. Même règle que
    /// [`crate::Physics3d::move_character`].
    #[must_use]
    pub fn move_character(
        &self,
        config: &CharacterConfig,
        center: Vec2,
        state: &CharacterState,
        input: &CharacterInput,
        dt: f32,
        exclude: Option<Entity>,
    ) -> CharacterStep {
        let space = Space2d {
            world: self.rapier(),
            exclude,
        };
        let center = center.extend(0.0);
        match config.view {
            CharacterView::TopDown => step(&space, config, center, state, input, dt, true),
            CharacterView::Side => {
                // Les pieds restent en place quand on s'accroupit.
                let feet = Vec3::Y * config.height * 0.5;
                let mut out = step(&space, config, center - feet, state, input, dt, false);
                out.position += feet;
                out
            }
        }
    }

    /// Pousse les objets rencontrés par un personnage, avec une force bornée.
    pub fn push_bodies(&mut self, pushes: &[CharacterPush]) {
        for push in pushes {
            let Some(body) = self.body_mut(push.entity) else {
                continue;
            };
            let dir = push.velocity.normalize_or_zero();
            let missing = push.velocity.length() - from_v(body.linvel()).dot(dir);
            let impulse = (missing * body.mass()).clamp(0.0, push.max_impulse);
            if body.is_dynamic() && impulse > 0.0 {
                body.apply_impulse(v(dir * impulse), true);
            }
        }
    }

    /// Écrit dans l'ECS la vitesse donnée par une poussée faite entre deux ticks (joueur du
    /// réseau, balle) : une partie enregistrée la rejoue comme tout changement extérieur.
    pub fn publish_velocity(&self, world: &mut World, entity: Entity) {
        if let Some((linear, angular)) = self.velocity_of(entity)
            && let Some(mut body) = world.get_mut::<RigidBody>(entity)
        {
            (body.velocity, body.angular_velocity) = (linear, angular);
        }
    }

    /// Comme [`crate::Physics3d::place`], en 2D.
    pub fn place(&mut self, entity: Entity, at: Vec2) {
        self.teleport(entity, at);
    }

    /// Endroit libre le plus proche de `center` pour faire apparaître un personnage.
    #[must_use]
    pub fn stand_at(&self, config: &CharacterConfig, center: Vec2) -> Vec2 {
        let space = Space2d {
            world: self.rapier(),
            exclude: None,
        };
        let half = match config.view {
            CharacterView::TopDown => 0.0,
            CharacterView::Side => config.height * 0.5 - config.radius,
        };
        let capsule = (half, config.radius, 0.0);
        free_place(&space, capsule, center.extend(0.0), Vec3::Y, |p| p).truncate()
    }
}
