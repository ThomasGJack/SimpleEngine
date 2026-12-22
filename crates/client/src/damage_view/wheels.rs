//! Roues et ressorts à l'écran : tour, braquage, chaque roue posée sur le sol, et la caisse
//! qui penche. Tout se
//! déduit de la place affichée de la voiture : aucune donnée en plus sur le réseau.

use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use glam::{DVec3, Mat4, Vec3};
use se_render::ModelInstance;
use se_vehicle::occupants::OpenDoors;
use se_vehicle::real::engine::likely_rpm;
use se_vehicle::sway::Sway;
use se_vehicle::{Ground, RealCarParams, ShownDrive, VehicleParams, VehicleState, WorldGround};

use super::pieces::Wheel;
use crate::view3d::Scene3d;

/// Roues posées sur le sol réel jusqu'à cette distance (m).
const GROUND_DISTANCE: f32 = 45.0;

/// Un déplacement plus grand entre deux images est une téléportation (m).
const JUMP: f32 = 6.0;

/// Roue de la scène : `hub` (caisse, siège et braquage), tour, puis siège.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Rolling {
    /// Rang dans `Scene3d::instances`.
    pub(crate) index: usize,
    /// Moyeu dans le repère de l'image.
    pub(crate) hub: Mat4,
    /// Angle de la roue (rad), sans limite de tours.
    pub(crate) turn: f64,
    /// Centre de la roue dans le modèle.
    pub(crate) seat: Vec3,
}

/// Angle d'une portière grande ouverte (rad).
const DOOR_SWING: f32 = 1.13;

impl Rolling {
    /// Placement du modèle de la roue.
    pub(crate) fn pose(hub: &Mat4, turn: f64, seat: Vec3) -> Mat4 {
        let turn = turn.rem_euclid(std::f64::consts::TAU) as f32;
        *hub * Mat4::from_rotation_x(turn) * Mat4::from_translation(-seat)
    }
}

/// Part du chemin faite en `dt` vers une valeur suivie à `rate` par seconde. Une image isolée
/// montre la valeur atteinte.
fn blend(dt: f32, rate: f32) -> f32 {
    if dt == 0.0 {
        1.0
    } else {
        1.0 - (-rate * dt.abs()).exp()
    }
}

/// Mouvement des roues et de la caisse, déduit de la place affichée : aucune donnée en plus
/// sur le réseau.
#[derive(Default)]
pub(super) struct Motion {
    last: Option<(DVec3, f32, f64)>,
    pub(super) turn: [f64; 4],
    pub(super) steer: f32,
    pub(super) sink: [f32; 4],
    /// Vitesse vers l'avant (m/s).
    pub(super) speed: f32,
    /// Vitesse (m/s) et régime (tr/min) montrés par les compteurs.
    pub(super) dial: f32,
    pub(super) rpm: f32,
    /// Ouverture des portières (rad).
    pub(super) doors: [f32; 4],
    sway: Sway,
}

impl Motion {
    /// Inclinaison de la caisse sur ses ressorts, en plus de celle du véhicule.
    pub(super) fn lean(&self) -> Mat4 {
        self.sway.matrix()
    }

    pub(super) fn advance(
        &mut self,
        scene: &Scene3d,
        world: &World,
        (entity, distance): (Entity, f32),
        params: &VehicleParams,
        base: &ModelInstance,
        wheels: &[Option<Wheel>; 4],
    ) {
        let m = &base.transform;
        let position = scene.origin + m.w_axis.truncate().as_dvec3();
        let ahead = -m.z_axis.truncate().normalize_or(Vec3::Z);
        let yaw = (-ahead.x).atan2(-ahead.z);
        let (last, last_yaw, then) = self.last.unwrap_or((position, yaw, scene.instant));
        self.last = Some((position, yaw, scene.instant));
        let moved = (position - last).as_vec3();
        let dt = (scene.instant - then) as f32;
        let open = world.get::<OpenDoors>(entity).map_or([0.0; 4], |d| d.0);
        for (door, wanted) in self.doors.iter_mut().zip(open) {
            let follow = if dt == 0.0 {
                1.0
            } else {
                1.0 - (-14.0 * dt.abs()).exp()
            };
            *door += (wanted * DOOR_SWING - *door) * follow;
        }
        // Ce programme simule la voiture, ou la conduit : ses roues sont connues.
        let driven = world
            .get_resource::<ShownDrive>()
            .and_then(|d| d.0)
            .filter(|(e, _)| *e == entity)
            .map(|(_, state)| state);
        let state = driven.or_else(|| world.get::<VehicleState>(entity).copied());
        // Une voiture réaliste simulée ici penche déjà : c'est sa physique.
        let leans = state.is_some() && matches!(params, VehicleParams::RealCar(_));
        if leans || moved.length() >= JUMP {
            self.sway = Sway::default();
        } else {
            self.sway.advance(params, moved, yaw, dt);
        }
        if moved.length() < JUMP {
            let along = moved.dot(ahead);
            // Rayon simulé : celui du modèle peut différer un peu, le pneu ne doit pas glisser.
            let real = match params {
                VehicleParams::RealCar(p) => Some(p.wheel_radius),
                _ => None,
            };
            for (i, wheel) in wheels.iter().enumerate() {
                let Some(wheel) = wheel else { continue };
                let rolled = match (&state, real) {
                    // Roue bloquée ou qui patine.
                    (Some(s), Some(radius)) => s.car.wheel_speed[i] * radius * dt.clamp(-0.2, 0.2),
                    _ => along,
                };
                let turn = rolled / wheel.radius;
                // Vers l'avant (−Z), le haut de la roue avance : tour négatif autour de X.
                self.turn[i] -= f64::from(turn);
            }
            if dt.abs() > 1e-4 {
                let blend = 1.0 - (-8.0 * dt.abs()).exp();
                self.speed += (along / dt - self.speed) * blend;
            }
            match &state {
                Some(s) => self.steer = s.steer,
                None if along.abs() > 0.01 => {
                    let base = match (wheels[0], wheels[2]) {
                        (Some(f), Some(r)) => (r.center.z - f.center.z).abs(),
                        _ => 2.6,
                    };
                    let turn = (yaw - last_yaw + std::f32::consts::PI)
                        .rem_euclid(std::f32::consts::TAU)
                        - std::f32::consts::PI;
                    let steer = (base * turn / along).atan().clamp(-0.6, 0.6);
                    self.steer += (steer - self.steer) * (1.0 - (-3.0 * along.abs()).exp());
                }
                None => {}
            }
        }
        // Compteurs : ce que mesure la voiture simulée ici, sinon son déplacement à l'écran.
        let speed = match &state {
            Some(s) => s.speed.abs(),
            None if moved.length() < JUMP && dt.abs() > 1e-4 => (moved.dot(ahead) / dt).abs(),
            None => self.dial,
        };
        let own = state.as_ref().map_or(0.0, |s| s.car.rpm);
        let rpm = match params.real_car() {
            Some(_) if own > 0.0 => own,
            Some(p) => likely_rpm(p, speed),
            None => likely_rpm(&RealCarParams::default(), speed),
        };
        let needle = blend(dt, 9.0);
        self.dial += (speed - self.dial) * needle;
        self.rpm += (rpm - self.rpm) * needle;
        if distance > GROUND_DISTANCE {
            self.sink = [0.0; 4];
            return;
        }
        let ground = WorldGround::around(world, Some(entity), position);
        let shift = (scene.origin - ground.origin()).as_vec3();
        let settled = blend(dt, 25.0);
        let travel = match params {
            VehicleParams::RealCar(p) => p.suspension_travel.max(0.12),
            _ => 0.12,
        } + 0.05;
        for (sink, wheel) in self.sink.iter_mut().zip(wheels) {
            let Some(wheel) = wheel else { continue };
            let p = m.transform_point3(wheel.center) + shift;
            let floor = ground.height_from(p.x, p.z, p.y);
            let wanted = (floor + wheel.radius - p.y).clamp(-travel, travel);
            *sink += (wanted - *sink) * settled;
        }
    }
}
