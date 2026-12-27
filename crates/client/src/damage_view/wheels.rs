//! Roues, hélices et ressorts à l'écran : tour, braquage, chaque roue posée sur le sol, et la caisse
//! qui penche. Tout se
//! déduit de la place affichée de la voiture : aucune donnée en plus sur le réseau.

use glam::{DVec3, Mat4, Vec3};
use se_core::blades::{BladeSpin, Blades};
use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_render::ModelInstance;
use se_vehicle::hull::settle;
use se_vehicle::occupants::OpenDoors;
use se_vehicle::real::engine::likely_rpm;
use se_vehicle::state::{FLAG_CRASHED, FLAG_ENGINE_OFF, FLAG_GROUNDED};
use se_vehicle::sway::Sway;
use se_vehicle::{
    Ground, RealCarParams, ShownDrive, VehicleKind, VehicleParams, VehicleState, Wheels,
    WorldGround,
};

use super::pieces::{CarModel, Wheel};
use super::squash::Shape;
use crate::view3d::Scene3d;

/// Roues posées sur le sol réel jusqu'à cette distance (m).
const GROUND_DISTANCE: f32 = 45.0;

/// Un déplacement plus grand entre deux images est une téléportation (m).
const JUMP: f32 = 6.0;

/// Roue, hélice ou rotor de la scène : `hub` (caisse, siège et braquage), tour, puis siège.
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
    /// Axe du tour, dans le repère du modèle.
    pub(crate) axis: Vec3,
}

/// Angle d'une portière grande ouverte (rad).
const DOOR_SWING: f32 = 1.13;

impl Rolling {
    /// Placement du modèle de la roue.
    pub(crate) fn pose(hub: &Mat4, turn: f64, seat: Vec3, axis: Vec3) -> Mat4 {
        let turn = turn.rem_euclid(std::f64::consts::TAU) as f32;
        *hub * Mat4::from_axis_angle(axis, turn) * Mat4::from_translation(-seat)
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
    /// Tour de chaque roue depuis l'image d'avant (rad, positif en marche avant).
    pub(super) rolled: [f32; 4],
    pub(super) steer: f32,
    pub(super) sink: [f32; 4],
    /// Forme des pneus mesurés ; au repos pour les autres.
    pub(super) tyres: [Shape; 4],
    /// Hauteur (m) dont un méplat ou une hernie secoue la caisse, au passage de la roue.
    pub(super) jolt: f32,
    /// Vitesse vers l'avant (m/s).
    pub(super) speed: f32,
    /// Vitesse (m/s) et régime (tr/min) montrés par les compteurs.
    pub(super) dial: f32,
    pub(super) rpm: f32,
    /// Ouverture des portières (rad).
    pub(super) doors: [f32; 4],
    /// Hélices et rotors.
    pub(super) blades: BladeSpin,
    /// Durée depuis l'image d'avant (s).
    pub(super) dt: f32,
    sway: Sway,
    rest: f32,
}

/// Régime demandé, d'après l'état s'il est connu ici, sinon d'après ce qui se voit : un pilote à
/// bord ou un engin qui bouge.
fn wanted_regime(
    params: &VehicleParams,
    state: Option<&VehicleState>,
    piloted: bool,
    speed: f32,
) -> f32 {
    let flies = match params.kind() {
        VehicleKind::Plane | VehicleKind::Helicopter | VehicleKind::Aerostat => true,
        VehicleKind::Boat | VehicleKind::Submarine => false,
        _ => return 0.0,
    };
    let Some(s) = state else {
        return BladeSpin::seen_regime(flies, piloted, speed);
    };
    if s.flags & FLAG_CRASHED != 0 {
        return 0.0;
    }
    let running = s.flags & FLAG_ENGINE_OFF == 0 && s.machine.used < 1.0;
    let gas = if s.machine.gas == 0.0 {
        s.throttle
    } else {
        s.machine.gas
    };
    if !flies {
        return if running { gas } else { 0.0 };
    }
    let used = piloted || gas != 0.0 || s.flags & FLAG_GROUNDED == 0;
    match (params.kind(), used) {
        (_, false) => 0.0,
        // Moteur coupé en vol, l'air fait encore tourner le rotor : l'état le dit.
        (VehicleKind::Helicopter, _) => s.machine.flight.rotor,
        (_, true) if running => 0.3 + 0.7 * gas.abs(),
        _ => 0.0,
    }
}

impl Motion {
    /// Inclinaison de la caisse sur ses ressorts, en plus de celle du véhicule.
    pub(super) fn lean(&self) -> Mat4 {
        Mat4::from_translation(Vec3::Y * self.jolt) * self.sway.matrix()
    }

    /// Depuis combien de temps (s) la caisse et les roues sont à moins de `gap` (m) de leur place
    /// dans le modèle.
    pub(super) fn rested(&mut self, params: &VehicleParams, car: &CarModel, gap: f32) -> f32 {
        let wheels = || car.wheels.iter().flatten();
        let sunk = settle(params, wheels().map(|w| (w.center.y, w.radius)));
        let lean = self.lean();
        let leans = [car.low, car.high]
            .iter()
            .any(|p| lean.transform_point3(*p).distance(*p) + sunk.abs() > gap);
        let turns = |w: &Wheel| self.steer.abs() * w.radius > gap;
        let moved = leans || wheels().take(2).any(turns) || self.sink.iter().any(|s| s.abs() > gap);
        self.rest = if moved {
            0.0
        } else {
            self.rest + self.dt.abs()
        };
        self.rest
    }

    /// Forme des pneus mesurés de la voiture `entity`.
    pub(super) fn press(
        &mut self,
        world: &World,
        entity: Entity,
        p: &RealCarParams,
        rims: [f32; 4],
    ) {
        // En ligne, sa propre voiture est celle que ce programme prédit.
        let driven = world.get_resource::<ShownDrive>().and_then(|d| d.0);
        let state = driven
            .filter(|(e, _)| *e == entity)
            .map(|(_, state)| state)
            .or_else(|| world.get::<VehicleState>(entity).copied());
        let read = state.and_then(|s| Wheels::read_at(world, entity, &s));
        let part = blend(self.dt, 30.0);
        for (i, tyre) in self.tyres.iter_mut().enumerate() {
            let wheel = read.as_ref().map(|r| &r.wheels[i]);
            tyre.follow(Shape::of(p, state.as_ref(), wheel, (i, rims[i])), part);
        }
        let turns = self
            .turn
            .map(|t| t.rem_euclid(std::f64::consts::TAU) as f32);
        // Chaque roue porte un quart de la caisse, et son ressort en avale une partie.
        self.jolt = 0.15
            * self
                .tyres
                .iter()
                .zip(turns)
                .map(|(t, a)| t.lift(a))
                .sum::<f32>();
    }

    /// Voiture au banc : les roues suivent `rolled` (rad), au ralenti `pace` de la mécanique.
    pub(super) fn bench(&mut self, rolled: [f32; 4], pace: f32) {
        if rolled == self.rolled {
            return;
        }
        for (turn, (new, old)) in self.turn.iter_mut().zip(rolled.iter().zip(self.rolled)) {
            *turn -= f64::from(new * pace - old);
        }
    }

    pub(super) fn advance(
        &mut self,
        scene: &Scene3d,
        world: &World,
        (entity, distance): (Entity, f32),
        params: &VehicleParams,
        base: &ModelInstance,
        (wheels, blades, piloted): (&[Option<Wheel>; 4], &[Blades], bool),
    ) {
        let m = &base.transform;
        let position = scene.origin + m.w_axis.truncate().as_dvec3();
        let ahead = -m.z_axis.truncate().normalize_or(Vec3::Z);
        let yaw = (-ahead.x).atan2(-ahead.z);
        let (last, last_yaw, then) = self.last.unwrap_or((position, yaw, scene.instant));
        self.last = Some((position, yaw, scene.instant));
        let moved = (position - last).as_vec3();
        let dt = (scene.instant - then) as f32;
        self.dt = dt;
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
        if !blades.is_empty() {
            let speed = if dt.abs() > 1e-4 && moved.length() < JUMP {
                moved.length() / dt.abs()
            } else {
                0.0
            };
            let wanted = wanted_regime(params, state.as_ref(), piloted, speed);
            self.blades.advance(blades, wanted, dt);
        }
        // Une voiture réaliste simulée ici penche déjà : c'est sa physique.
        let leans = state.is_some() && matches!(params, VehicleParams::RealCar(_));
        if leans || moved.length() >= JUMP {
            self.sway = Sway::default();
        } else {
            self.sway.advance(params, moved, yaw, dt);
        }
        self.rolled = [0.0; 4];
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
                self.rolled[i] = turn;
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
        // Un autre joueur au point mort : ses coups de gaz arrivent du serveur.
        let own = state.as_ref().map_or_else(
            || {
                let sent = world.get::<se_vehicle::VehicleGears>(entity);
                sent.map_or(0.0, se_vehicle::VehicleGears::rpm)
            },
            |s| s.car.rpm,
        );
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
        for ((sink, wheel), tyre) in self.sink.iter_mut().zip(wheels).zip(&self.tyres) {
            let Some(wheel) = wheel else { continue };
            let p = m.transform_point3(wheel.center) + shift;
            let floor = ground.height_from(p.x, p.z, p.y);
            let wanted = (floor + wheel.radius - tyre.squash - p.y).clamp(-travel, travel);
            *sink += (wanted - *sink) * settled;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blades_follow_the_engine() {
        let helicopter = VehicleParams::default_for(VehicleKind::Helicopter);
        let plane = VehicleParams::default_for(VehicleKind::Plane);
        let boat = VehicleParams::default_for(VehicleKind::Boat);
        let parked = VehicleState {
            flags: FLAG_GROUNDED,
            ..VehicleState::default()
        };
        for p in [&helicopter, &plane, &boat] {
            assert_eq!(wanted_regime(p, Some(&parked), false, 0.0), 0.0);
            assert_eq!(wanted_regime(p, None, false, 0.0), 0.0);
        }
        // Un autre joueur : son pilote à bord suffit, sans rien de plus sur le réseau.
        assert!(wanted_regime(&helicopter, None, true, 0.0) > 0.5);
        assert_eq!(wanted_regime(&helicopter, Some(&parked), true, 0.0), 1.0);
        let full = VehicleState {
            throttle: 1.0,
            ..parked
        };
        let (idle, fast) = (
            wanted_regime(&plane, Some(&parked), true, 0.0),
            wanted_regime(&plane, Some(&full), true, 0.0),
        );
        assert!(0.0 < idle && idle < fast);
        let off = VehicleState {
            flags: FLAG_ENGINE_OFF,
            ..full
        };
        assert_eq!(wanted_regime(&plane, Some(&off), true, 0.0), 0.0);
        let crashed = VehicleState {
            flags: FLAG_CRASHED,
            ..full
        };
        assert_eq!(wanted_regime(&helicopter, Some(&crashed), true, 0.0), 0.0);
    }
}
