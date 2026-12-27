//! Composant `CharacterController` (phase 115) : personnage solide d'une scène, piloté par un
//! script, un PNJ ou le MCP. Les joueurs d'un serveur passent par les mêmes fonctions, mais
//! leurs entrées viennent du réseau (crate `se_walk`).

use glam::{DVec3, Quat, Vec3};
use se_ecs::component::Component;
use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_ecs::{Transform, Transform3d};
use serde::{Deserialize, Serialize};

use crate::burden::{Burden, show_gesture};
use crate::character::{CharacterConfig, CharacterInput, CharacterState, CharacterStep};
use crate::momentum::{CharacterMotion, turn_toward};
use crate::{Physics, Physics3d, PhysicsError};

/// Personnage qui marche, saute et s'accroupit sans traverser le décor.
///
/// Écrire `input` suffit à le piloter : `{"input": {"wish": [2, 0, 0]}}` le fait marcher à
/// 2 m/s vers +X. En 3D, la position de l'entité est celle de ses pieds et il regarde où il
/// va ; en 2D (`Transform`), c'est le centre du sprite.
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CharacterController {
    /// Taille, pente, marche, saut, gravité.
    pub config: CharacterConfig,
    /// Ce que veut le personnage, gardé tant qu'on ne le change pas.
    pub input: CharacterInput,
    /// État calculé par le moteur (au sol, accroupi, vitesse de chute).
    pub state: CharacterState,
}

fn present(world: &World) -> bool {
    world.component_id::<CharacterController>().is_some()
}

fn report(world: &World, entity: Entity, message: &str) {
    let error = PhysicsError::EntitySkipped {
        entity: world
            .get::<se_command::EntityId>(entity)
            .map_or_else(|| format!("{entity} (sans ID)"), |id| id.0.to_string()),
        reason: message.to_owned(),
    };
    eprintln!("physique : {error}");
}

/// Avance d'un pas les [`CharacterController`] 3D, puis pousse les objets rencontrés.
/// Appelé par [`crate::physics3d_step`] avant la simulation.
pub(crate) fn step_3d(world: &mut World, dt: f32) {
    if !present(world) {
        return;
    }
    crate::trek::step(world, dt);
    let mut query = world.query::<(Entity, &Transform3d, &CharacterController)>();
    let walkers: Vec<(Entity, DVec3, CharacterController)> = query
        .iter(world)
        .map(|(e, t, c)| {
            let mut c = *c;
            if let Some(burden) = world.get::<Burden>(e) {
                burden.weigh(&mut c.state);
            }
            if c.state.climb.is_none()
                && c.input.facing.is_none()
                && c.config.motion == CharacterMotion::Realistic
                && c.input.wish != Vec3::ZERO
            {
                // Il avance dans la direction de son corps, qui tourne à la vitesse d'une personne.
                let body = Quat::from_rotation_y(t.rotation.y.to_radians()) * Vec3::NEG_Z;
                let speed = c.state.moving.length();
                c.input.facing = Some(turn_toward(body, c.input.wish, Vec3::Y, speed, dt));
            }
            (e, t.position(), c)
        })
        .collect();
    if walkers.is_empty() {
        return;
    }
    let mut physics = world.remove_resource::<Physics3d>().unwrap_or_default();
    if physics.is_fresh() {
        physics.mirror(world);
    }
    let steps: Vec<Result<(CharacterStep, DVec3), String>> =
        se_core::par_map(&walkers, 16, |_, w| {
            let (entity, feet, c) = w;
            c.config.validate()?;
            Ok(physics.move_character_exact(
                &c.config,
                *feet,
                &c.state,
                &c.input,
                dt,
                Some(*entity),
            ))
        });
    for ((entity, feet, controller), step) in walkers.into_iter().zip(steps) {
        match step {
            Ok((step, place)) => {
                // Accroché, il fait face à la paroi.
                let wish = step.state.climb.map_or_else(
                    || controller.input.facing.unwrap_or(controller.input.wish),
                    |climb| -climb.normal,
                );
                let turns = wish.x != 0.0 || wish.z != 0.0;
                if (place != feet || turns)
                    && let Some(mut t) = world.get_mut::<Transform3d>(entity)
                {
                    t.set_position(place);
                    if turns {
                        t.rotation.y = (-wish.x).atan2(-wish.z).to_degrees();
                    }
                }
                store(world, entity, step.state);
                show_gesture(
                    world,
                    entity,
                    &controller.config,
                    &step.state,
                    &controller.input,
                    step.deep,
                );
                physics.push_bodies(&step.pushes);
            }
            Err(message) => report(world, entity, &message),
        }
    }
    world.insert_resource(physics);
}

/// Comme [`step_3d`], en 2D ; appelé par [`crate::physics_step`].
pub(crate) fn step_2d(world: &mut World, dt: f32) {
    if !present(world) {
        return;
    }
    let mut query = world.query::<(Entity, &Transform, &CharacterController)>();
    let walkers: Vec<(Entity, glam::Vec2, CharacterController)> = query
        .iter(world)
        .map(|(e, t, c)| (e, t.translation, *c))
        .collect();
    if walkers.is_empty() {
        return;
    }
    let mut physics = world.remove_resource::<Physics>().unwrap_or_default();
    if physics.is_fresh() {
        physics.mirror(world);
    }
    for (entity, center, c) in walkers {
        if let Err(message) = c.config.validate() {
            report(world, entity, &message);
            continue;
        }
        let step = physics.move_character(&c.config, center, &c.state, &c.input, dt, Some(entity));
        if step.position.truncate() != center
            && let Some(mut t) = world.get_mut::<Transform>(entity)
        {
            t.translation = step.position.truncate();
        }
        store(world, entity, step.state);
        physics.push_bodies(&step.pushes);
    }
    world.insert_resource(physics);
}

fn store(world: &mut World, entity: Entity, state: CharacterState) {
    if let Some(mut c) = world.get_mut::<CharacterController>(entity)
        && c.state != state
    {
        c.state = state;
    }
}
