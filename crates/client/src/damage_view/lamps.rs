//! Tableau de bord et feux à l'écran : volant, aiguilles, surfaces lumineuses, et vraies
//! lumières devant et derrière chaque voiture.

use glam::{Mat4, Vec3};
use se_command::EntityId;
use se_ecs::Environment;
use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_render::{
    LampShape, LightProfile, LightProfileId, MaterialOverride, PROFILE_ROWS, PROFILE_STEPS,
    PointLight, ShadingModel,
};
use se_vehicle::damage::details::{DIAL_SWEEP, SMALL_SWEEP, STEERING_RATIO};
use se_vehicle::damage::{Axle, Detail, Gauge, Lamp, Side};
use se_vehicle::lights::has_lights;
use se_vehicle::{Beam, ShownDrive, Turn, Vehicle, VehicleLights, VehicleParams, VehicleState};

use super::wheels::Motion;
use crate::view3d::Scene3d;

/// Clignotements par seconde (la loi en demande 1 à 2).
const BLINKS: f64 = 1.5;
/// Voitures aux deux projecteurs séparés, au plus ; les suivantes n'en ont qu'un pour deux.
const TWO_BEAMS: usize = 3;
/// Voitures dont les phares éclairent la route, au plus.
const BEAMS: usize = 12;
/// Distance (m) jusqu'à laquelle des phares éclairent la route.
const BEAM_DISTANCE: f32 = 180.0;
/// Voitures dont les feux arrière éclairent autour, au plus, et jusqu'à quelle distance (m).
const GLOWS: usize = 6;
const GLOW_DISTANCE: f32 = 40.0;
/// Hauteur du soleil sous laquelle les phares automatiques s'allument.
const DUSK: f32 = 0.1;

/// Répartition de lumière d'une optique de voiture. Croisement : large, coupée au-dessus de
/// l'horizon, faible près de la voiture pour éclairer la route également. Route : étroite, loin.
pub(super) fn beam_profile(high: bool) -> LightProfile {
    let towards = |right: f32, down: f32| {
        let (wide, above) = if high { (9.0, 5.0) } else { (17.0, 1.1) };
        let below = 1.0 / (1.0 + (down.max(0.0) / 4.0).powi(2));
        let cut = (-(down.min(0.0) / above).powi(2)).exp();
        (-(right / wide).powi(2)).exp() * below * cut
    };
    let mut table = Vec::with_capacity(PROFILE_ROWS * PROFILE_STEPS);
    let ring = 180.0 / (PROFILE_STEPS - 1) as f32;
    let mut flux = 0.0;
    for row in 0..PROFILE_ROWS {
        // Un quart de tour : de la droite vers le bas.
        let (down, right) = (std::f32::consts::TAU * row as f32 / PROFILE_ROWS as f32).sin_cos();
        for step in 0..PROFILE_STEPS {
            let away = ring * step as f32;
            let part = towards(away * right, away * down);
            table.push(part);
            let solid = std::f32::consts::TAU * away.to_radians().sin() * ring.to_radians();
            flux += part * solid / PROFILE_ROWS as f32;
        }
    }
    let candela = if high { HIGH_BEAM } else { LOW_BEAM } * se_render::CANDELA_PER_UNIT;
    LightProfile {
        table,
        candela,
        lumens: flux * candela,
    }
}

/// Intensité la plus forte d'un croisement et d'un plein phare (unités du moteur : 100 candelas).
const LOW_BEAM: f32 = 240.0;
const HIGH_BEAM: f32 = 500.0;

/// Points d'où part la lumière, dans le repère du modèle. Gauche puis droite ; `None` : feu
/// cassé ou tombé.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Sockets {
    pub(super) front: [Option<Vec3>; 2],
    pub(super) rear: [Option<Vec3>; 2],
}

/// Ce que montrent les feux d'une voiture en ce moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) struct Shine {
    running: bool,
    low: bool,
    high: bool,
    day: bool,
    tail: bool,
    left: bool,
    right: bool,
    brake: bool,
    reverse: bool,
    dark: bool,
}

/// Il fait assez sombre pour les phares automatiques.
pub(super) fn is_dark(world: &mut World, scene: &Scene3d) -> bool {
    match world.query::<&Environment>().iter(world).next() {
        Some(sky) => sky.sun_height() < DUSK,
        // Sans ciel, la lumière principale de la scène dit s'il fait jour.
        None => scene.light.intensity * -scene.light.direction.y < 0.35,
    }
}

impl Shine {
    /// Feux de `car` à l'instant affiché.
    pub(super) fn of(
        world: &World,
        car: Entity,
        params: &VehicleParams,
        dark: bool,
        now: f64,
    ) -> Self {
        let lights = world.get::<VehicleLights>(car).copied().unwrap_or_default();
        // Conduite ici : la pédale répond tout de suite, sans attendre le serveur.
        let driven = world
            .get_resource::<ShownDrive>()
            .and_then(|d| d.0)
            .filter(|(e, _)| *e == car)
            .map(|(_, state)| state);
        Self::shown(lights, driven.as_ref(), params, dark, {
            // Deux voitures arrêtées au même feu ne clignotent pas ensemble.
            let own = world.get::<EntityId>(car).map_or(0, |id| id.0);
            now * BLINKS + own as f64 * 0.618_034
        })
    }

    fn shown(
        lights: VehicleLights,
        driven: Option<&VehicleState>,
        params: &VehicleParams,
        dark: bool,
        blinks: f64,
    ) -> Self {
        let on = blinks.rem_euclid(1.0) < 0.5;
        let auto = lights.beam == Beam::Auto && lights.running && dark;
        let low = auto || matches!(lights.beam, Beam::Low | Beam::High);
        let pedal = driven
            .filter(|_| params.real_car().is_some())
            .is_some_and(|s| s.car.brake > 0.05 && s.speed > 0.4);
        Self {
            running: lights.running,
            low,
            high: lights.beam == Beam::High,
            day: lights.running && !low && lights.beam != Beam::Off,
            tail: low,
            left: on && matches!(lights.turn, Turn::Left | Turn::Hazard),
            right: on && matches!(lights.turn, Turn::Right | Turn::Hazard),
            brake: lights.brake || pedal,
            reverse: lights.reverse,
            dark,
        }
    }

    /// Force de la lumière d'une surface du modèle : 0 éteinte, 1 comme dans le fichier. Un feu
    /// se voit en plein soleil : il est bien plus lumineux que la tôle.
    pub(super) fn glow(&self, detail: Detail) -> f32 {
        let (on, strength) = match detail {
            Detail::Dial => (self.running, if self.dark { 0.7 } else { 1.1 }),
            Detail::Lamp(lamp) => match lamp {
                Lamp::Low => (self.low, 14.0),
                Lamp::High => (self.high, 24.0),
                Lamp::Day => (self.day, 7.0),
                Lamp::Indicator(Side::Left) => (self.left, 7.0),
                Lamp::Indicator(Side::Right) => (self.right, 7.0),
                Lamp::Tail => (self.tail || self.brake, if self.brake { 6.0 } else { 1.4 }),
                Lamp::Brake => (self.brake, 7.0),
                Lamp::Reverse => (self.reverse, 7.0),
            },
            Detail::SteeringWheel | Detail::Needle(_) => (true, 1.0),
        };
        if on { strength } else { 0.0 }
    }

    /// Matériau d'une surface lumineuse : celui du modèle, plus ou moins allumé, et plus ou moins
    /// sale (`clear`, voir [`halos`]).
    pub(super) fn material(&self, detail: Detail, clear: [f32; 2]) -> MaterialOverride {
        let through = match detail {
            Detail::Lamp(Lamp::Tail | Lamp::Brake | Lamp::Reverse) => clear[1],
            Detail::Lamp(Lamp::Indicator(_)) => 0.5 * (clear[0] + clear[1]),
            Detail::Lamp(_) => clear[0],
            _ => 1.0,
        };
        lit(self.glow(detail) * through)
    }
}

/// Le modèle tel quel, sa lumière multipliée par `glow`.
pub(super) fn lit(glow: f32) -> MaterialOverride {
    MaterialOverride {
        keep_model_color: true,
        base_color: [1.0; 4],
        glow,
        ..MaterialOverride::default()
    }
}

/// Pose, dans le repère du modèle, d'un détail qui tourne.
pub(super) fn turned(
    detail: Detail,
    axle: &Axle,
    motion: &Motion,
    params: &VehicleParams,
    state: Option<&VehicleState>,
    running: bool,
) -> Mat4 {
    let on = f32::from(u8::from(running));
    let share = |value: f32, most: f32| (value / most).clamp(0.0, 1.05) * DIAL_SWEEP;
    let angle = match detail {
        // Le braquage est positif à gauche.
        Detail::SteeringWheel => -motion.steer * STEERING_RATIO,
        Detail::Needle(Gauge::Speed(most)) => share(motion.dial * 3.6, f32::from(most)),
        Detail::Needle(Gauge::Rpm(most)) => share(motion.rpm * on, f32::from(most)),
        Detail::Needle(Gauge::Fuel) => {
            let used = state
                .zip(params.real_car())
                .map_or(0.25, |(s, p)| s.car.fuel_used / p.fuel_capacity.max(1.0));
            (1.0 - used).clamp(0.0, 1.0) * SMALL_SWEEP * on
        }
        Detail::Needle(Gauge::Temp) => 0.5 * SMALL_SWEEP * on,
        Detail::Dial | Detail::Lamp(_) => 0.0,
    };
    axle.clockwise(angle)
}

/// Point lumineux à poser sur l'image : un phare lointain éblouit bien plus que sa taille.
pub(super) struct Halo {
    pub(super) at: Vec3,
    pub(super) radius: f32,
    pub(super) material: MaterialOverride,
}

/// Halos de la voiture posée en `at`, vue depuis `eye`.
///
/// `clear` : lumière que la saleté laisse passer à l'avant et à l'arrière (phase 206).
pub(super) fn halos(
    at: &Mat4,
    sockets: &Sockets,
    shine: Shine,
    eye: Vec3,
    clear: [f32; 2],
) -> Vec<Halo> {
    let ahead = -at.z_axis.truncate().normalize_or(Vec3::Z);
    let glare = |color: [f32; 3], strength: f32| MaterialOverride {
        shading: ShadingModel::Unlit,
        base_color: [0.0, 0.0, 0.0, 1.0],
        emissive: color.map(|c| c * strength),
        ..MaterialOverride::default()
    };
    let white = shine.glow(Detail::Lamp(if shine.high {
        Lamp::High
    } else {
        Lamp::Low
    }));
    let red = shine.glow(Detail::Lamp(Lamp::Tail));
    let mut out = Vec::new();
    if !shine.dark && !shine.low {
        return out;
    }
    for (points, axis, color, glow, size) in [
        (
            sockets.front,
            ahead,
            [1.0, 0.94, 0.84],
            white * clear[0],
            0.0016,
        ),
        (
            sockets.rear,
            -ahead,
            [1.0, 0.03, 0.02],
            red * clear[1],
            0.0011,
        ),
    ] {
        for point in points.into_iter().flatten() {
            let at = at.transform_point3(point);
            let to = eye - at;
            let facing = to.normalize_or_zero().dot(axis);
            // De près, la surface du feu suffit.
            let radius = (to.length() * size * facing.max(0.0).sqrt()).min(0.6);
            let seen = glow > 0.0 && facing > 0.1 && radius > 0.045;
            // Un halo invisible reste dans la liste, minuscule : l'image suivante s'enchaîne
            // sans à-coup quand les objets sont les mêmes.
            out.push(Halo {
                at: at - axis * if seen { 0.05 } else { 0.3 },
                radius: if seen { radius } else { 1e-3 },
                material: glare(color, if seen { glow * facing } else { 0.0 }),
            });
        }
    }
    out
}

/// Lampes de la voiture en cours, avec leur rang sur elle.
struct Torch<'a> {
    scene: &'a mut Scene3d,
    car: Entity,
    at: Mat4,
}

impl Torch<'_> {
    fn add(&mut self, rank: u8, at: Vec3, axis: Vec3, light: PointLight) {
        self.scene
            .car_lamps
            .push((self.scene.point_lights.len(), self.car, rank));
        self.scene.point_lights.push(PointLight {
            position: self.at.transform_point3(at),
            shape: LampShape {
                axis: self.at.transform_vector3(axis).normalize_or(Vec3::NEG_Z),
                side: self.at.x_axis.truncate().normalize_or(Vec3::X),
                ..light.shape
            },
            ..light
        });
    }
}

/// Vraies lumières des voitures, de la plus proche à la plus lointaine.
#[derive(Default)]
pub(super) struct Torches {
    /// Répartition du croisement et du plein phare, si le moteur de rendu a pu les charger.
    pub(super) profiles: [Option<LightProfileId>; 2],
    pub(super) beams: usize,
    pub(super) glows: usize,
}

impl Torches {
    /// Lumières de `car`, posée en `at`.
    pub(super) fn add(
        &mut self,
        scene: &mut Scene3d,
        (car, distance): (Entity, f32),
        at: Mat4,
        sockets: &Sockets,
        shine: Shine,
    ) {
        // En plein jour, ces lumières ne se voient pas : seules les surfaces brillent.
        if !shine.dark {
            return;
        }
        let mut torch = Torch { scene, car, at };
        if shine.low && self.beams < BEAMS && distance < BEAM_DISTANCE {
            let nearest = self.beams == 0;
            let split = self.beams < TWO_BEAMS;
            self.beams += 1;
            let profile = self.profiles[usize::from(shine.high)];
            let (mut strength, range) = if shine.high {
                (HIGH_BEAM, 220.0)
            } else {
                (LOW_BEAM, 120.0)
            };
            // Sans la répartition mesurée, un cône plus faible, baissé vers la route.
            let (down, shape) = if profile.is_some() {
                (0.012, LampShape::spot(90.0, 120.0))
            } else {
                strength *= 0.4;
                (0.06, LampShape::spot(12.0, 60.0))
            };
            let axis = Vec3::new(0.0, -down, -1.0);
            let shape = LampShape { profile, ..shape };
            let light = PointLight {
                color: Vec3::new(1.0, 0.94, 0.84),
                intensity: strength,
                range,
                shadows: nearest,
                shape,
                ..PointLight::default()
            };
            match sockets.front {
                [Some(l), Some(r)] if !split => {
                    let both = PointLight {
                        intensity: 2.0 * strength,
                        ..light
                    };
                    torch.add(0, (l + r) * 0.5, axis, both);
                }
                points => {
                    for (rank, point) in (0..).zip(points) {
                        if let Some(point) = point {
                            torch.add(rank, point, axis, light);
                        }
                    }
                }
            }
        }
        if self.glows >= GLOWS || distance > GLOW_DISTANCE {
            return;
        }
        self.glows += 1;
        // Vers l'arrière seulement : un feu n'éclaire pas son propre pare-chocs.
        let bulb = |color: [f32; 3], intensity: f32, range: f32| PointLight {
            shape: LampShape::spot(100.0, 170.0),
            color: Vec3::from(color),
            intensity,
            range,
            shadows: false,
            ..PointLight::default()
        };
        let red = if shine.brake {
            1.1
        } else if shine.tail {
            0.22
        } else {
            0.0
        };
        let behind = Vec3::new(0.0, -0.6, 1.0);
        let [l, r] = sockets.rear;
        let middle = match (l, r) {
            (Some(l), Some(r)) => Some((l + r) * 0.5),
            (one, other) => one.or(other),
        };
        if let Some(middle) = middle {
            if red > 0.0 {
                torch.add(2, middle, behind, bulb([1.0, 0.04, 0.02], red, 7.0));
            }
            if shine.reverse {
                torch.add(3, middle, behind, bulb([1.0, 0.97, 0.9], 1.6, 9.0));
            }
        }
        let [fl, fr] = sockets.front;
        for (on, rank, back, front) in [(shine.left, 4, l, fl), (shine.right, 6, r, fr)] {
            if on {
                let amber = bulb([1.0, 0.38, 0.03], 0.9, 5.0);
                let ahead = behind * Vec3::new(1.0, 1.0, -1.0);
                for (rank, point, axis) in [(rank, back, behind), (rank + 1, front, ahead)] {
                    if let Some(point) = point {
                        torch.add(rank, point, axis, amber);
                    }
                }
            }
        }
    }
}

/// Feux de cette voiture, si elle en a.
pub(super) fn shine_of(
    world: &World,
    car: Entity,
    vehicle: &Vehicle,
    dark: bool,
    now: f64,
) -> Option<Shine> {
    has_lights(&vehicle.params).then(|| Shine::of(world, car, &vehicle.params, dark, now))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use se_vehicle::VehicleKind;

    use super::*;

    fn shine(lights: VehicleLights, dark: bool, blinks: f64) -> Shine {
        let params = VehicleParams::default_for(VehicleKind::Car);
        Shine::shown(lights, None, &params, dark, blinks)
    }

    #[test]
    fn automatic_lamps_wait_for_the_night_and_a_driver() {
        let low = Detail::Lamp(Lamp::Low);
        let parked = VehicleLights::default();
        let driven = VehicleLights {
            running: true,
            ..parked
        };
        assert_eq!(shine(parked, true, 0.0).glow(low), 0.0);
        assert_eq!(shine(driven, false, 0.0).glow(low), 0.0);
        assert!(shine(driven, false, 0.0).glow(Detail::Lamp(Lamp::Day)) > 0.0);
        assert!(shine(driven, true, 0.0).glow(low) > 0.0);
        assert!(shine(driven, true, 0.0).glow(Detail::Lamp(Lamp::Tail)) > 0.0);
        let off = VehicleLights {
            beam: Beam::Off,
            ..driven
        };
        assert_eq!(shine(off, true, 0.0).glow(low), 0.0);
    }

    #[test]
    fn a_low_beam_lights_the_road_and_not_the_sky() {
        let at = |p: &LightProfile, row: usize, step: usize| p.table[row * PROFILE_STEPS + step];
        let (low, high) = (beam_profile(false), beam_profile(true));
        // Rangs 4 et 12 : vers le bas et vers le haut.
        assert!(at(&low, 4, 1) > 0.4 && at(&low, 12, 1) < 0.01);
        assert!(at(&high, 12, 1) > 0.4);
        // Une vraie ampoule donne de 700 à 3 000 lumens.
        for p in [&low, &high] {
            assert!((300.0..3000.0).contains(&p.lumens), "{}", p.lumens);
        }
    }

    #[test]
    fn hazard_lights_blink_on_both_sides() {
        let lights = VehicleLights {
            turn: Turn::Hazard,
            ..VehicleLights::default()
        };
        for side in [Side::Left, Side::Right] {
            let lamp = Detail::Lamp(Lamp::Indicator(side));
            assert!(shine(lights, false, 3.2).glow(lamp) > 0.0);
            assert_eq!(shine(lights, false, 3.7).glow(lamp), 0.0);
        }
        let left = VehicleLights {
            turn: Turn::Left,
            ..lights
        };
        let right = Detail::Lamp(Lamp::Indicator(Side::Right));
        assert_eq!(shine(left, false, 3.2).glow(right), 0.0);
    }

    #[test]
    #[allow(clippy::field_reassign_with_default)]
    fn needles_and_wheel_follow_the_car() {
        let axle = Axle {
            pivot: Vec3::ZERO,
            axis: Vec3::Z,
        };
        let params = VehicleParams::default_for(VehicleKind::Car);
        let mut motion = Motion::default();
        motion.dial = 50.0;
        motion.steer = 0.1;
        let tip =
            |detail| turned(detail, &axle, &motion, &params, None, true).transform_vector3(Vec3::Y);
        // 180 km/h sur un cadran de 360 : la moitié de 240°, vers la droite.
        let needle = tip(Detail::Needle(Gauge::Speed(360)));
        assert!(needle.angle_between(Vec3::Y).to_degrees() - 120.0 < 0.1 && needle.x > 0.0);
        // Roues à gauche : le haut du volant part à gauche.
        assert!(tip(Detail::SteeringWheel).x < 0.0);
        let still = turned(
            Detail::Needle(Gauge::Rpm(7000)),
            &axle,
            &motion,
            &params,
            None,
            false,
        );
        assert!(still.abs_diff_eq(Mat4::IDENTITY, 1e-5));
    }
}
