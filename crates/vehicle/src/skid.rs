//! Ce que chaque pneu fait au sol : où il touche, à quelle vitesse il glisse, sur quoi, sous
//! quelle charge.
//!
//! Le bruit des pneus et leur fumée lisent tous les deux [`Tyres`], recalculé une fois par image
//! là où l'on voit et entend le jeu : rien ne passe sur le réseau, et le serveur ne le calcule
//! jamais. Une voiture réaliste donne la vraie mesure de ses quatre roues ; les autres, et celles
//! des autres joueurs, celle qu'on déduit de leur mouvement.

use glam::{DVec3, Vec3};
use se_core::{GamePaused, Tick};
use se_ecs::Transform3d;
use se_ecs::component::Component;
use se_ecs::entity::Entity;
use se_ecs::resource::Resource;
use se_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::components::Vehicle;
use crate::ground::Ground;
use crate::params::{VehicleKind, VehicleParams};
use crate::real::RealCarParams;
use crate::real::state::WHEELS;
use crate::road::road_weather;
use crate::solid::WorldGround;
use crate::state::{FLAG_GROUNDED, VehicleState};
use crate::surface::Surface;
use crate::wheels::Wheels;

/// Vitesse de glissement (m/s) sous laquelle un pneu ne fait ni bruit ni fumée.
const QUIET: f32 = 0.35;
/// Vitesse (m/s) sous laquelle un véhicule est arrêté.
const STILL: f32 = 0.6;
/// Temps entre deux lectures du sol sous un pneu qui roule (s).
const LOOK: f32 = 0.2;
/// Accélération (m/s²) où un pneu dont on ne connaît pas la mesure commence à lâcher.
const HOLD: f32 = 8.0;
const GRAVITY: f32 = 9.81;

/// Un pneu et le sol qu'il touche.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct TyreContact {
    /// Le pneu touche le sol.
    pub touches: bool,
    /// Point de contact (monde).
    pub at: DVec3,
    /// Vitesse de ce point de la voiture (m/s).
    pub velocity: Vec3,
    /// Vitesse de la gomme par rapport au sol (m/s) : nulle quand la roue roule.
    pub slide: Vec3,
    /// Charge (N), et la même relative à celle de la voiture arrêtée.
    pub load: f32,
    pub share: f32,
    /// Part de la gomme qui a décroché (0 : elle tient, 1 : tout glisse).
    pub loose: f32,
    /// Sol, eau (0 à 1) et neige (0 à 1) dessus.
    pub surface: Surface,
    pub wet: f32,
    pub snow: f32,
    /// Profondeur d'eau où la roue est plongée (m).
    pub depth: f32,
}

impl TyreContact {
    /// Chaleur produite par le glissement (W).
    #[must_use]
    pub fn heat(&self) -> f32 {
        let grip = self.surface.grip(self.wet, self.snow, 0.0);
        self.loose * self.load * grip.grip * grip.slide * self.slide.length()
    }

    /// Sol que la gomme touche vraiment : une couche de neige cache le goudron.
    #[must_use]
    pub fn ground(&self) -> Surface {
        if self.snow > 0.3 && self.surface != Surface::Ice {
            Surface::Snow
        } else {
            self.surface
        }
    }
}

/// Pneus d'un véhicule, à l'image. Jamais enregistré.
#[derive(Component, Debug, Clone, PartialEq, Default)]
pub struct Tyres {
    /// Avant gauche, avant droite, arrière gauche, arrière droite ; deux pour une moto.
    pub wheels: [TyreContact; WHEELS],
    /// Largeur de la bande de roulement (m).
    pub width: f32,
    /// Rayon des roues (m).
    pub radius: f32,
    seen: Option<(DVec3, Vec3)>,
    look: f32,
}

impl Tyres {
    /// Plus grande part de gomme qui glisse.
    #[must_use]
    pub fn loosest(&self) -> f32 {
        self.wheels.iter().map(|w| w.loose).fold(0.0, f32::max)
    }
}

/// Effets des pneus d'un véhicule. Sans ce composant, tout vaut 1.
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TyreEffects {
    /// Volume du crissement, des graviers et de l'herbe (0 à 2).
    pub sound: f32,
    /// Fumée de gomme brûlée (0 à 3).
    pub smoke: f32,
    /// Poussière, cailloux, terre, herbe et eau arrachés (0 à 3).
    pub dust: f32,
    /// Traces laissées au sol (0 à 1).
    pub marks: f32,
}

impl Default for TyreEffects {
    fn default() -> Self {
        Self {
            sound: 1.0,
            smoke: 1.0,
            dust: 1.0,
            marks: 1.0,
        }
    }
}

impl TyreEffects {
    /// Les mêmes réglages, ramenés dans leurs bornes.
    #[must_use]
    pub fn safe(&self) -> Self {
        let within = |v: f32, most: f32| {
            if v.is_finite() {
                v.clamp(0.0, most)
            } else {
                1.0
            }
        };
        Self {
            sound: within(self.sound, 2.0),
            smoke: within(self.smoke, 3.0),
            dust: within(self.dust, 3.0),
            marks: within(self.marks, 1.0),
        }
    }
}

/// Tick de la dernière mesure.
#[derive(Resource, Debug, Clone, Copy)]
struct Measured(u64);

fn now(world: &World) -> u64 {
    world.get_resource::<Tick>().map_or(0, |t| t.0)
}

/// Mesure les pneus là où aucun son n'est joué (capture, éditeur) ; ne fait rien si c'est déjà
/// fait à ce tick.
pub fn refresh_tyres(world: &mut World) {
    let tick = now(world);
    let before = world.get_resource::<Measured>().map(|m| m.0);
    if before == Some(tick) {
        return;
    }
    let step = world
        .get_resource::<se_core::FixedStep>()
        .map_or(0.05, |s| s.0);
    let ticks = before.map_or(1, |b| tick.saturating_sub(b).max(1));
    let own = world.get_resource::<crate::ShownDrive>().and_then(|d| d.0);
    update_tyres(world, step * ticks.min(20) as f32, own.as_ref());
}

/// Mesure les pneus de chaque véhicule, `dt` secondes après la dernière fois ; `own` : véhicule
/// conduit par prédiction, en ligne.
pub fn update_tyres(world: &mut World, dt: f32, own: Option<&(Entity, VehicleState)>) {
    world.insert_resource(Measured(now(world)));
    if GamePaused::is_on(world) {
        return;
    }
    let dt = dt.max(1e-3);
    let vehicles: Vec<Entity> = world
        .query_filtered::<Entity, (
            se_ecs::query::With<Vehicle>,
            se_ecs::query::With<Transform3d>,
        )>()
        .iter(world)
        .collect();
    for entity in vehicles {
        let predicted = own.filter(|(e, _)| *e == entity).map(|(_, s)| *s);
        match measure(world, entity, dt, predicted) {
            Some(tyres) => {
                world.entity_mut(entity).insert(tyres);
            }
            None => {
                if world.get::<Tyres>(entity).is_some() {
                    world.entity_mut(entity).remove::<Tyres>();
                }
            }
        }
    }
}

/// Demi-empattement, demi-voie, largeur et rayon des pneus (m), nombre de roues.
fn layout(params: &VehicleParams) -> Option<(f32, f32, f32, f32, usize)> {
    if let Some(p) = params.real_car() {
        let width = (0.55 * p.wheel_radius).clamp(0.12, 0.5);
        return Some((0.5 * p.wheelbase, 0.5 * p.track, width, p.wheel_radius, 4));
    }
    let (length, across) = (params.length(), params.width());
    match params.kind() {
        VehicleKind::Car => Some((0.3 * length, 0.42 * across, 0.2, 0.33, 4)),
        VehicleKind::Moto => Some((0.34 * length, 0.0, 0.14, 0.3, 2)),
        _ => None,
    }
}

fn measure(
    world: &mut World,
    entity: Entity,
    dt: f32,
    predicted: Option<VehicleState>,
) -> Option<Tyres> {
    let vehicle = world.get::<Vehicle>(entity)?;
    let (half, side, width, radius, count) = layout(&vehicle.params)?;
    let mass = vehicle.params.mass();
    let real = vehicle.params.real_car().copied();
    let pose = *world.get::<Transform3d>(entity)?;
    let state = predicted.or_else(|| world.get::<VehicleState>(entity).copied());
    let position = state.map_or_else(|| pose.position(), |s| s.exact());
    let mut tyres = world.get::<Tyres>(entity).cloned().unwrap_or_default();
    (tyres.width, tyres.radius) = (width, radius);

    // Vitesse connue, sinon celle qu'on voit.
    let (velocity, pull) = match (state, tyres.seen) {
        (Some(s), before) => {
            let old = before.map_or(s.velocity, |b| b.1);
            (s.velocity, (s.velocity - old) / dt)
        }
        (None, Some((from, old))) => {
            let seen = (position - from).as_vec3() / dt;
            // Replacé ailleurs : ce n'est pas un dérapage.
            let seen = if seen.length() > 120.0 {
                Vec3::ZERO
            } else {
                seen
            };
            let v = old + (seen - old) * (1.0 - (-dt * 10.0).exp());
            (v, (v - old) / dt)
        }
        (None, None) => (Vec3::ZERO, Vec3::ZERO),
    };
    tyres.seen = Some((position, velocity));

    let rough = state.map_or(0.0, |s| {
        let fastest = s.car.wheel_speed.iter().fold(0.0f32, |m, w| m.max(w.abs()));
        if real.is_some() {
            fastest * radius
        } else {
            0.0
        }
    });
    let speed = velocity.length();
    if speed < STILL && rough < STILL && tyres.wheels[0].touches {
        // À l'arrêt : seuls la place et le sol restent connus.
        for w in &mut tyres.wheels {
            (w.loose, w.slide, w.velocity) = (0.0, Vec3::ZERO, Vec3::ZERO);
        }
        return Some(tyres);
    }

    let rotation = state.map_or_else(|| pose.quat(), |s| s.rotation());
    let yaw = state.map_or_else(
        || {
            let ahead = rotation * Vec3::NEG_Z;
            (-ahead.x).atan2(-ahead.z)
        },
        |s| s.yaw,
    );
    let turn = state.map_or(0.0, |s| s.yaw_rate);
    let grounded = state.is_none_or(|s| s.has(FLAG_GROUNDED));
    let weight = mass * GRAVITY / count as f32;
    let spots: [Vec3; WHEELS] = std::array::from_fn(|i| {
        let front = if count == 2 { i == 0 } else { i < 2 };
        let left = if i % 2 == 0 { -side } else { side };
        rotation * Vec3::new(left, 0.0, if front { -half } else { half })
    });
    let across = Vec3::new(yaw.cos(), 0.0, -yaw.sin());
    let ahead = Vec3::new(-yaw.sin(), 0.0, -yaw.cos());

    let mut sliding = false;
    if let (Some(p), Some(s)) = (real, state) {
        if slides(&p, &s, half, side) {
            sliding = read_real(world, entity, &s, &mut tyres);
        }
        if !sliding {
            for (i, w) in tyres.wheels.iter_mut().enumerate() {
                (w.touches, w.loose, w.slide) = (grounded && !s.car.is_lost(i), 0.0, Vec3::ZERO);
                (w.load, w.share) = (weight, 1.0);
                (w.at, w.velocity) = (position + spots[i].as_dvec3(), velocity);
            }
        }
    } else {
        // Virage pris à la limite, puis dérive ; freinage à fond.
        let bend = ((pull.dot(across).abs() - HOLD) / 5.0).clamp(0.0, 0.6);
        let brake = ((-pull.dot(ahead) - HOLD) / 4.0).clamp(0.0, 0.7);
        for (i, w) in tyres.wheels.iter_mut().enumerate() {
            let v = velocity + Vec3::Y.cross(spots[i]) * turn;
            let drift = across * v.dot(across);
            let gone = ((drift.length() - 1.4) / 3.0).clamp(0.0, 1.0);
            w.touches = i < count && grounded;
            w.loose = if w.touches {
                gone.max(bend).max(brake)
            } else {
                0.0
            };
            w.slide = drift * gone.max(0.15) + ahead * (v.dot(ahead) * 0.3 * brake);
            if w.loose <= 0.0 {
                w.slide = Vec3::ZERO;
            }
            sliding |= w.loose > 0.0;
            (w.load, w.share) = (weight, 1.0);
            (w.at, w.velocity) = (position + spots[i].as_dvec3(), v);
        }
    }

    tyres.look -= dt;
    if sliding || tyres.look <= 0.0 {
        tyres.look = LOOK;
        let before = state.map_or(tyres.wheels[0].wet, |s| s.car.wet);
        let (wet, snow) = road_weather(world, position.as_vec3(), before);
        let ground = WorldGround::around(world, Some(entity), position);
        let ground = match &state {
            Some(s) => ground.for_step(s, 2.0 * half + 1.0, 0.0),
            None => ground,
        };
        let origin = ground.origin();
        for w in tyres.wheels.iter_mut().filter(|w| w.touches) {
            let at = (w.at - origin).as_vec3();
            w.surface = ground.surface_from(at.x, at.z, at.y + 0.3);
            let height = ground.height_from(at.x, at.z, at.y + 0.3);
            w.at.y = f64::from(height) + origin.y;
            w.depth = ground
                .water_level(at.x, at.z)
                .map_or(0.0, |level| (level - height).clamp(0.0, 5.0));
            w.wet = if w.depth > 0.004 { 1.0 } else { wet };
            w.snow = snow;
        }
    }
    Some(tyres)
}

/// Premier tri, sans lire le sol : une roue au moins ne suit pas la route.
fn slides(p: &RealCarParams, s: &VehicleState, half: f32, side: f32) -> bool {
    let q = s.rotation();
    (0..WHEELS).any(|i| {
        let front = i < 2;
        let arm = q * Vec3::new(
            if i % 2 == 0 { -side } else { side },
            0.0,
            if front { -half } else { half },
        );
        let v = s.velocity + Vec3::Y.cross(arm) * s.yaw_rate;
        let heading = s.yaw + if front { s.steer } else { 0.0 };
        slip_of(v, heading, s.car.wheel_speed[i] * p.wheel_radius).length() > QUIET
    })
}

/// Vitesse de la gomme par rapport au sol : celle de la voiture, moins celle dont la roue roule.
fn slip_of(velocity: Vec3, heading: f32, rolled: f32) -> Vec3 {
    let ahead = Vec3::new(-heading.sin(), 0.0, -heading.cos());
    Vec3::new(velocity.x, 0.0, velocity.z) - ahead * rolled
}

/// Lit les vraies roues ; `true` si l'une glisse.
fn read_real(world: &World, entity: Entity, state: &VehicleState, tyres: &mut Tyres) -> bool {
    let Some(read) = Wheels::read_at(world, entity, state) else {
        return false;
    };
    let near = state.seen_from(read.origin);
    let mut any = false;
    for (i, (w, r)) in tyres.wheels.iter_mut().zip(&read.wheels).enumerate() {
        w.touches = r.load > 0.0 && !state.car.is_lost(i);
        w.at = read.origin + r.contact.as_dvec3();
        w.velocity = state.velocity + Vec3::Y.cross(r.contact - near.position) * state.yaw_rate;
        w.slide = slip_of(
            w.velocity,
            state.yaw + r.steer,
            r.spin * read.params.wheel_radius,
        );
        w.load = r.load;
        w.share = r.load / r.rest.max(1.0);
        // La gomme décroche d'abord à l'arrière du contact : un pneu commence à crier un peu
        // avant sa limite, et glisse en entier bien après.
        let limit = ((r.used - 0.8) / 0.9).clamp(0.0, 1.0);
        let pace = ((w.slide.length() - QUIET) / 1.2).clamp(0.0, 1.0);
        w.loose = if w.touches { limit * pace } else { 0.0 };
        any |= w.loose > 0.0;
    }
    any
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controls::{BUTTON_HANDBRAKE, drive_input};
    use crate::physics::{initial_state, step};
    use crate::{GroundResource, SimpleGround};

    /// Sol plat d'un seul revêtement.
    struct Flat(Surface);

    impl Ground for Flat {
        fn height(&self, _: f32, _: f32) -> f32 {
            0.0
        }

        fn water_level(&self, _: f32, _: f32) -> Option<f32> {
            None
        }

        fn surface(&self, _: f32, _: f32) -> Surface {
            self.0
        }
    }

    fn car(name: &str) -> Vehicle {
        Vehicle {
            cabin: Default::default(),
            type_name: name.to_owned(),
            params: VehicleParams::RealCar(RealCarParams::preset(name).unwrap()),
            seats: 0,
        }
    }

    /// Voiture lancée à 15 m/s, puis `ticks` pas avec ces commandes ; ses pneus à chaque pas.
    fn drive(surface: Surface, buttons: u8, ticks: usize) -> Vec<Tyres> {
        let vehicle = car("berline");
        let params = vehicle.params.clone();
        let mut world = World::new();
        world.insert_resource(GroundResource::new(Flat(surface)));
        let start = initial_state(&params, &SimpleGround::flat(), glam::Vec2::ZERO, None, 0.0);
        let pose = start.transform(&Transform3d::IDENTITY);
        let entity = world.spawn((vehicle, start, pose)).id();
        let mut state = start;
        state.velocity = Vec3::new(0.0, 0.0, -15.0);
        state.car.wheel_speed = [15.0 / params.real_car().unwrap().wheel_radius; WHEELS];
        (0..ticks)
            .map(|_| {
                state = step(
                    &params,
                    &state,
                    drive_input(0, 0, buttons),
                    &Flat(surface),
                    0.05,
                );
                let pose = state.transform(&Transform3d::IDENTITY);
                world.entity_mut(entity).insert((state, pose));
                update_tyres(&mut world, 0.05, None);
                world.get::<Tyres>(entity).unwrap().clone()
            })
            .collect()
    }

    #[test]
    fn a_rolling_car_is_quiet_and_locked_rear_wheels_burn_rubber() {
        let calm = drive(Surface::Asphalt, 0, 20);
        assert!(calm.iter().all(|t| t.loosest() == 0.0), "{:?}", calm.last());
        let locked = drive(Surface::Asphalt, BUTTON_HANDBRAKE, 12);
        let t = &locked[10];
        for (i, w) in t.wheels.iter().enumerate() {
            assert!(w.touches, "{i} {w:?}");
            if i >= 2 {
                // Roue bloquée : la gomme va à la vitesse de la voiture.
                assert!(w.loose > 0.9, "{i} {w:?}");
                assert!(
                    (w.slide.length() - w.velocity.length()).abs() < 0.5,
                    "{w:?}"
                );
                assert!(w.heat() > 15_000.0, "{} W", w.heat());
            } else {
                assert!(w.loose < 0.2, "{i} {w:?}");
            }
        }
    }

    #[test]
    fn each_wheel_knows_its_ground() {
        for surface in [Surface::Grass, Surface::Gravel, Surface::Concrete] {
            let t = drive(surface, BUTTON_HANDBRAKE, 6).pop().unwrap();
            assert!(t.wheels.iter().all(|w| w.surface == surface), "{t:?}");
        }
        // La gomme chauffe bien moins sur l'herbe.
        let heat = |s| drive(s, BUTTON_HANDBRAKE, 6)[5].wheels[2].heat();
        assert!(heat(Surface::Asphalt) > 1.6 * heat(Surface::Grass));
    }

    #[test]
    fn earth_and_lawn_are_not_a_road() {
        assert_eq!(Surface::of_material("earth"), Some(Surface::Dirt));
        assert_eq!(Surface::of_material("lawn_wet"), Some(Surface::Grass));
    }

    #[test]
    fn settings_stay_in_their_bounds() {
        let wild = TyreEffects {
            sound: f32::NAN,
            smoke: 90.0,
            dust: -1.0,
            marks: 4.0,
        };
        let safe = wild.safe();
        assert_eq!((safe.sound, safe.smoke), (1.0, 3.0));
        assert_eq!((safe.dust, safe.marks), (0.0, 1.0));
    }
}
