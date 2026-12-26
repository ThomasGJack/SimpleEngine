//! Souffle des rotors sur le sol (phase 169) : chaque appareil en vol pousse l'air vers le bas,
//! et cet air porte les tissus, la fumée et les objets légers (`se_wind::RotorWashes`).

use glam::Vec3;
use se_ecs::Transform3d;
use se_ecs::world::World;
use se_wind::{RotorWash, RotorWashes};

use crate::components::Vehicle;
use crate::flight::Air;
use crate::ground::Ground;
use crate::machine::{Built, Core, Element};
use crate::params::VehicleParams;
use crate::physics::GRAVITY;
use crate::solid::kept;
use crate::state::{FLAG_GROUNDED, VehicleState};

/// Souffle des rotors porteurs de `built`, posé en `at`, allant à `speed` (m/s).
/// `share` : part du poids que portent les rotors, 1 en vol.
pub fn rotor_washes(
    built: &Built,
    at: &Transform3d,
    speed: f32,
    share: f32,
) -> impl Iterator<Item = RotorWash> + use<> {
    let lifting: Vec<(Vec3, Vec3, f32)> = match &built.core {
        Core::Machine(m) => m
            .elements
            .iter()
            .filter_map(|(p, _, e)| match e {
                Element::Rotor(r) if r.spin != 0.0 => Some((*p, r.axis, r.radius)),
                _ => None,
            })
            .collect(),
        Core::Car(_) => Vec::new(),
    };
    let disc: f32 = lifting.iter().map(|(_, _, r)| r * r).sum::<f32>() * std::f32::consts::PI;
    let rho = Air::standard(at.translation.y).density;
    // Froude : `T = 2 ρ A v²` en vol stationnaire, et l'air soufflé diminue avec la vitesse
    // (Glauert).
    let hover2 = if disc > 0.0 {
        built.masses.mass * GRAVITY * share.max(0.0) / (2.0 * rho * disc)
    } else {
        0.0
    };
    let half = 0.5 * speed * speed;
    let induced = ((half * half + hover2 * hover2).sqrt() - half)
        .max(0.0)
        .sqrt();
    let rotation = at.quat();
    let origin = at.translation;
    lifting.into_iter().map(move |(p, axis, radius)| RotorWash {
        position: origin + rotation * p,
        down: (rotation * -axis).normalize_or(Vec3::NEG_Y),
        // Le jet se resserre : deux fois plus vite, dans une surface deux fois plus petite.
        radius: radius * std::f32::consts::FRAC_1_SQRT_2,
        speed: 2.0 * induced,
    })
}

/// Part du poids portée par les rotors d'un appareil simulé ici.
fn carried(built: &Built, state: &VehicleState) -> f32 {
    let Core::Machine(m) = &built.core else {
        return 0.0;
    };
    let turning = state.machine.flight.rotor.clamp(0.0, 1.0).powi(2);
    if state.flags & FLAG_GROUNDED == 0 {
        turning
    } else {
        (state.throttle * (1.0 + m.hover_margin())).clamp(0.0, 1.0) * turning
    }
}

/// Relève tous les rotors en marche. Sans `VehicleState` (véhicule vu par un client), il compte
/// comme en vol dès qu'il a quitté le sol ; `speed` donne alors sa vitesse.
pub fn update_washes(world: &mut World, speed: impl Fn(se_ecs::entity::Entity) -> f32) {
    let mut washes = Vec::new();
    type Flyer = (
        se_ecs::entity::Entity,
        &'static Vehicle,
        &'static Transform3d,
        Option<&'static VehicleState>,
    );
    kept::<Flyer, (), _>(world, |query, world| {
        for (entity, vehicle, t, state) in query.iter(world) {
            let VehicleParams::Built(built) = &vehicle.params else {
                continue;
            };
            if !built.flies() {
                continue;
            }
            let (speed, share) = match state {
                Some(s) => (s.velocity.length(), carried(built, s)),
                None => {
                    let ground = crate::WorldGround::new(world, Some(entity));
                    let p = t.translation;
                    let above = p.y - ground.height_from(p.x, p.z, p.y) - built.rest();
                    (speed(entity), (above / 0.5).clamp(0.0, 1.0))
                }
            };
            if share > 0.01 {
                washes.extend(rotor_washes(built, t, speed, share));
            }
        }
    });
    // Même ordre partout, quel que soit celui des entités.
    washes.sort_by(|a, b| {
        a.position
            .x
            .total_cmp(&b.position.x)
            .then(a.position.z.total_cmp(&b.position.z))
            .then(a.position.y.total_cmp(&b.position.y))
    });
    match world.get_resource_mut::<RotorWashes>() {
        Some(mut old) => old.0 = washes,
        None if washes.is_empty() => {}
        None => world.insert_resource(RotorWashes(washes)),
    }
}
