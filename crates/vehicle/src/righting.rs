//! Voiture ou moto renversée : [`BUTTON_RIGHTING`] tenu une seconde la remet sur ses roues, au
//! même endroit. Le serveur décide ; le conducteur qui prédit est recalé.

use glam::{Vec2, Vec3};
use se_ecs::component::Component;
use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_net::MoveInput;

use crate::controls::BUTTON_RIGHTING;
use crate::ground::Ground;
use crate::lights::has_lights;
use crate::params::VehicleParams;
use crate::physics::resting_height;
use crate::solid::WorldGround;
use crate::state::VehicleState;

/// Temps (s) à tenir la touche : pas de geste par erreur au milieu d'un tonneau.
pub const HOLD: f32 = 1.0;
/// Au-delà (m/s), le véhicule roule ou glisse encore.
const STILL: f32 = 3.0;

/// Depuis combien de temps (s) la touche est tenue (serveur, non sérialisé).
#[derive(Component, Debug, Clone, Copy, PartialEq, Default)]
struct Held(f32);

/// Le véhicule est sur le toit ou sur le flanc, et ne repartira pas seul.
#[must_use]
pub fn is_overturned(params: &VehicleParams, state: &VehicleState) -> bool {
    has_lights(params) && (state.land.fallen || state.pitch.cos() * state.roll.cos() < 0.5)
}

/// Le même véhicule debout, arrêté, sans rien réparer. Il se pose sur le sol qu'il touche : un
/// pont au-dessus de lui ne compte pas.
#[must_use]
pub fn righted(params: &VehicleParams, state: &VehicleState, ground: &dyn Ground) -> VehicleState {
    let origin = ground.origin();
    let near = state.seen_from(origin);
    let at = Vec2::new(near.position.x, near.position.z);
    let rest = resting_height(params, ground, at) - ground.height(at.x, at.y);
    let floor = ground.height_from(at.x, at.y, near.position.y);
    let mut up = VehicleState {
        position: near.position.with_y(floor + rest + 0.05),
        velocity: Vec3::ZERO,
        pitch: 0.0,
        roll: 0.0,
        yaw_rate: 0.0,
        steer: 0.0,
        speed: 0.0,
        sink: 0.0,
        ..near
    };
    (up.car.pitch_rate, up.car.roll_rate) = (0.0, 0.0);
    up.car.wheel_speed = Default::default();
    up.land.wheels = Default::default();
    up.land.fallen = false;
    up.placed_from(origin)
}

/// Vrai si le bouton qui redresse `vehicle` est tenu, ou vient d'être lâché.
pub(crate) fn is_held(world: &World, vehicle: Entity) -> bool {
    world.get::<Held>(vehicle).is_some()
}

/// Compte le temps tenu, puis redresse `vehicle`.
pub(crate) fn update(
    world: &mut World,
    vehicle: Entity,
    params: &VehicleParams,
    input: MoveInput,
    dt: f32,
) {
    if input.buttons & BUTTON_RIGHTING == 0 {
        if world.get::<Held>(vehicle).is_some() {
            world.entity_mut(vehicle).remove::<Held>();
        }
        return;
    }
    let Some(state) = world.get::<VehicleState>(vehicle).copied() else {
        return;
    };
    if !is_overturned(params, &state) || state.velocity.length() > STILL {
        return;
    }
    let held = world.get::<Held>(vehicle).map_or(0.0, |h| h.0) + dt;
    if held < HOLD {
        world.entity_mut(vehicle).insert(Held(held));
        return;
    }
    let up = {
        let ground = WorldGround::around(world, Some(vehicle), state.exact());
        righted(params, &state, &ground)
    };
    world.entity_mut(vehicle).remove::<Held>();
    crate::systems::settle(world, vehicle, up);
}

#[cfg(test)]
mod tests {
    use std::f32::consts::PI;

    use super::*;
    use crate::{SimpleGround, VehicleKind};

    #[test]
    fn it_stands_up_where_it_is_with_its_damage() {
        let params = VehicleParams::default_for(VehicleKind::Car);
        let ground = SimpleGround::default();
        let mut state = VehicleState::at(Vec3::new(4.0, 0.6, -7.0), 1.2);
        assert!(!is_overturned(&params, &state));
        state.roll = PI;
        state.car.damage[0] = 0.4;
        assert!(is_overturned(&params, &state));
        let up = righted(&params, &state, &ground);
        assert!(!is_overturned(&params, &up));
        assert_eq!((up.position.x, up.position.z, up.yaw), (4.0, -7.0, 1.2));
        assert_eq!(up.car.damage[0], 0.4, "rien n'est réparé");
        // Un bateau se remet à flot autrement.
        let boat = VehicleParams::default_for(VehicleKind::Boat);
        assert!(!is_overturned(&boat, &state));
    }
}
