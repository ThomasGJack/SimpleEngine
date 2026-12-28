//! Bruit des véhicules : à chaque image, donne au son ce que fait le moteur (régime, charge,
//! rapport) et ce que font les pneus (glissement, revêtement, eau).
//!
//! Une voiture réaliste le sait par sa physique ; les autres, et celles des autres joueurs, par
//! une boîte de vitesses déduite de leur vitesse. Le son lui-même est calculé par
//! [`se_audio::motor`].

use std::sync::Arc;

use glam::{DVec3, Vec3};
use se_audio::{EarGearbox, EngineDrive, EngineLayout, EngineSound, TyreGround, TyreNoise};
use se_core::GamePaused;
use se_ecs::Transform3d;
use se_ecs::change_detection::{DetectChanges, Tick};
use se_ecs::component::Component;
use se_ecs::entity::Entity;
use se_ecs::resource::Resource;
use se_ecs::world::{Ref, World};

use crate::VehicleMechanics;
use crate::components::{Seats, Vehicle, VehicleAi, VehicleControls};
use crate::machine::Core;
use crate::mechanics::{STOPPED, VehicleGears, heard_faults};
use crate::params::{VehicleKind, VehicleParams};
use crate::real::RealCarParams;
use crate::skid::{TyreEffects, Tyres, update_tyres};
use crate::state::{FLAG_ENGINE_OFF, FLAG_GROUNDED, VehicleState};
use crate::surface::Surface;

/// Temps qu'un moteur sans conducteur tourne encore après avoir roulé (s).
const LINGER: f32 = 6.0;

/// Ce que le jeu sait de plus sur un moteur. Sans lui, tout est déduit du véhicule.
#[derive(Component, Debug, Clone, Copy, PartialEq, Default)]
pub struct EngineHint {
    /// Le moteur tourne ou non (`None` : dès qu'il y a un conducteur ou du mouvement).
    pub running: Option<bool>,
    /// Pédale d'accélérateur (0 à 1).
    pub throttle: Option<f32>,
    /// Voiture retenue sur la grille : l'accélérateur fait monter le régime, embrayage ouvert.
    pub held: bool,
}

/// Tous les moteurs se taisent (pause d'une course, menu).
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct VehicleHush(pub bool);

/// Mémoire du son d'un véhicule, d'une image à l'autre.
#[derive(Component, Debug, Clone)]
struct EngineMemory {
    sound: Arc<EngineSound>,
    seen: [Option<Tick>; 3],
    gearbox: EarGearbox,
    position: DVec3,
    speed: f32,
    awake: f32,
}

/// Bruit du moteur de `vehicle`, `None` s'il n'a pas de moteur à faire entendre.
#[must_use]
pub fn engine_sound_of(vehicle: &Vehicle) -> Option<EngineSound> {
    let params = &vehicle.params;
    if let Some(p) = params.real_car() {
        return Some(real_sound(p, &vehicle.type_name));
    }
    let named = EngineSound::preset(&vehicle.type_name).ok();
    let preset = |name: &str| EngineSound::preset(name).unwrap_or_default();
    match params {
        VehicleParams::Car(p) => Some(named.unwrap_or_else(|| {
            preset(if p.max_speed > 62.0 {
                "sportive"
            } else {
                "berline"
            })
        })),
        VehicleParams::Moto(_) => Some(named.unwrap_or_else(|| preset("moto"))),
        VehicleParams::Boat(_) => Some(direct(preset("tout_terrain"))),
        VehicleParams::Plane(_) => Some(aero()),
        VehicleParams::Built(built) => {
            let Core::Machine(machine) = &built.core else {
                return None;
            };
            let kw = machine.power / 1000.0;
            if kw <= 0.0 {
                return None;
            }
            let electric = built
                .design
                .parts
                .iter()
                .any(|p| p.kind == crate::PartKind::Engine && p.get("electric") > 0.5);
            let road = |redline, idle| {
                named.clone().unwrap_or_else(|| {
                    EngineSound::guess(kw, redline, idle, machine.mass, electric)
                })
            };
            match built.family {
                VehicleKind::Car | VehicleKind::Moto if machine.mass > 5000.0 => {
                    Some(road(2300.0, 600.0))
                }
                VehicleKind::Car => Some(road(6000.0, 800.0)),
                // Scooter, petite cylindrée : un seul cylindre.
                VehicleKind::Moto if kw < 20.0 && !electric => Some(EngineSound {
                    cylinders: 1,
                    layout: EngineLayout::EnLigne,
                    displacement: 0.15,
                    crackle: 0.0,
                    ..road(8500.0, 1500.0)
                }),
                VehicleKind::Moto => Some(road(11_000.0, 1200.0)),
                VehicleKind::Train => Some(direct(road(1500.0, 450.0))),
                VehicleKind::Boat => Some(direct(if electric {
                    preset("electrique")
                } else if machine.mass > 5000.0 {
                    preset("camion")
                } else {
                    preset("tout_terrain")
                })),
                VehicleKind::Plane if electric => Some(preset("electrique")),
                VehicleKind::Plane => Some(aero()),
                _ => None,
            }
        }
        VehicleParams::RealCar(_) | VehicleParams::Horse(_) => None,
    }
}

fn real_sound(p: &RealCarParams, type_name: &str) -> EngineSound {
    let guessed = EngineSound::guess(
        p.power_kw,
        p.redline_rpm,
        p.idle_rpm,
        p.mass,
        p.electric > 0.5,
    );
    let named = EngineSound::preset(type_name)
        .ok()
        .filter(|s| s.electric() == (p.electric > 0.5));
    EngineSound {
        idle_rpm: guessed.idle_rpm,
        redline_rpm: guessed.redline_rpm,
        gears: u32::try_from(crate::real::engine::gear_count(p)).unwrap_or(1),
        ..named.unwrap_or(guessed)
    }
}

/// Sans boîte de vitesses : l'arbre suit la manette.
fn direct(sound: EngineSound) -> EngineSound {
    EngineSound { gears: 1, ..sound }
}

/// Quatre cylindres à plat d'avion léger, presque sans silencieux.
fn aero() -> EngineSound {
    EngineSound {
        cylinders: 4,
        layout: EngineLayout::APlat,
        displacement: 5.9,
        idle_rpm: 700.0,
        redline_rpm: 2700.0,
        muffler: 0.15,
        gears: 1,
        ..EngineSound::default()
    }
}

/// Sol tel que le pneu le fait entendre.
fn heard_ground(surface: Surface) -> TyreGround {
    match surface {
        Surface::Asphalt => TyreGround::Asphalt,
        Surface::Concrete => TyreGround::Concrete,
        Surface::Rock => TyreGround::Cobbles,
        Surface::Gravel => TyreGround::Gravel,
        Surface::Dirt => TyreGround::Dirt,
        Surface::Grass => TyreGround::Grass,
        Surface::Sand => TyreGround::Sand,
        Surface::Snow => TyreGround::Snow,
        Surface::Ice => TyreGround::Ice,
        Surface::Wood => TyreGround::Wood,
        Surface::Metal => TyreGround::Metal,
    }
}

/// Habitacle (demi-largeur, demi-hauteur, demi-longueur) : aucun sur une moto ou un bateau
/// ouvert.
fn cabin(params: &VehicleParams) -> Vec3 {
    match params.kind() {
        VehicleKind::Car | VehicleKind::Train | VehicleKind::Plane => Vec3::new(
            (params.width() * 0.45).min(1.4),
            0.9,
            (params.length() * 0.3).min(3.0),
        ),
        _ => Vec3::splat(-10.0),
    }
}

/// Met à jour le bruit de chaque véhicule, `dt` secondes après la dernière fois. À appeler une
/// fois par image, là où le son est joué ; `own` : véhicule conduit par prédiction, en ligne.
pub fn update_vehicle_sounds(world: &mut World, dt: f32, own: Option<(Entity, VehicleState)>) {
    let dt = dt.clamp(1e-3, 0.25);
    update_tyres(world, dt, own.as_ref());
    let hush = GamePaused::is_on(world) || world.get_resource::<VehicleHush>().is_some_and(|h| h.0);
    crate::horn::update_horns(world, hush);
    let vehicles: Vec<Entity> = world
        .query_filtered::<Entity, (
            se_ecs::query::With<Vehicle>,
            se_ecs::query::With<Transform3d>,
        )>()
        .iter(world)
        .collect();
    // Véhicule descendu de sa sorte (composant retiré) : plus de moteur.
    let orphans: Vec<Entity> = world
        .query_filtered::<Entity, (
            se_ecs::query::With<EngineMemory>,
            se_ecs::query::Without<Vehicle>,
        )>()
        .iter(world)
        .collect();
    for entity in orphans {
        world
            .entity_mut(entity)
            .remove::<(EngineMemory, EngineDrive)>();
    }
    for entity in vehicles {
        let predicted = own.as_ref().filter(|(e, _)| *e == entity).map(|(_, s)| s);
        match drive_of(world, entity, dt, predicted).filter(|_| !hush) {
            Some(drive) => {
                world.entity_mut(entity).insert(drive);
            }
            None => {
                if world.get::<EngineDrive>(entity).is_some() {
                    world.entity_mut(entity).remove::<EngineDrive>();
                }
            }
        }
    }
}

fn drive_of(
    world: &mut World,
    entity: Entity,
    dt: f32,
    predicted: Option<&VehicleState>,
) -> Option<EngineDrive> {
    let vehicle = world.entity(entity).get_ref::<Vehicle>()?;
    let explicit: Option<Ref<EngineSound>> = world.entity(entity).get_ref();
    let mechanics: Option<Ref<VehicleMechanics>> = world.entity(entity).get_ref();
    let seen = [
        Some(vehicle.last_changed()),
        explicit.as_ref().map(DetectChanges::last_changed),
        mechanics.as_ref().map(DetectChanges::last_changed),
    ];
    let position = world.get::<Transform3d>(entity)?.position();
    let mut memory = match world.get::<EngineMemory>(entity) {
        Some(m) if m.seen == seen => m.clone(),
        old => {
            let sound = match explicit {
                Some(s) => Some(s.safe()),
                None => engine_sound_of(&vehicle),
            };
            // Le moteur choisi pour l'image est aussi celui qu'on entend.
            let sound = match &mechanics {
                Some(m) => sound.map(|s| m.sound(s)),
                None => sound,
            };
            match (sound, old) {
                (Some(sound), Some(old)) => EngineMemory {
                    sound: Arc::new(sound),
                    seen,
                    ..old.clone()
                },
                (Some(sound), None) => EngineMemory {
                    sound: Arc::new(sound),
                    seen,
                    gearbox: EarGearbox::default(),
                    position,
                    speed: 0.0,
                    awake: 0.0,
                },
                (None, _) => return None,
            }
        }
    };
    let vehicle = &*vehicle;
    let hint = world.get::<EngineHint>(entity).copied().unwrap_or_default();
    let top = vehicle.params.top_speed().max(5.0);
    let state = predicted.or_else(|| world.get::<VehicleState>(entity));

    // Vitesse : celle de la physique, sinon celle qu'on voit.
    let moved = (position - memory.position).length() as f32 / dt;
    memory.position = position;
    let now = state.map_or(moved, |s| s.velocity.length());
    // Replacé ailleurs : ce n'est pas une accélération.
    if now < top * 2.0 + 10.0 {
        memory.speed += (now - memory.speed) * (1.0 - (-dt * 10.0).exp());
    }
    let speed = memory.speed;

    let controls = world.get::<VehicleControls>(entity).copied();
    let pressed = controls.is_some_and(|c| c.throttle != 0);
    let driven = predicted.is_some()
        || world.get::<VehicleAi>(entity).is_some()
        || world
            .get::<Seats>(entity)
            .is_some_and(|s| s.driver().is_some());
    memory.awake = if driven || pressed || speed > 0.6 {
        LINGER
    } else {
        (memory.awake - dt).max(0.0)
    };
    let cut = world
        .get::<crate::VehicleEquipment>(entity)
        .is_some_and(|e| !e.engine);
    let stopped = cut
        || crate::mechanics::health_of(world, entity).has(STOPPED)
        || state.is_some_and(|s| s.has(FLAG_ENGINE_OFF));
    let running = hint.running.unwrap_or(memory.awake > 0.0) && !stopped;

    let real = state.filter(|_| vehicle.params.real_car().is_some());
    let wheels = matches!(
        vehicle.kind(),
        VehicleKind::Car | VehicleKind::Moto | VehicleKind::Train
    );
    let sound = memory.sound.clone();
    let (rpm, load, gear) = if let Some(s) = real.filter(|_| !hint.held) {
        let car = &s.car;
        memory.gearbox.rpm = car.rpm;
        let load = if car.shift > 0.0 { 0.0 } else { car.gas };
        // Sous le ralenti, le démarreur l'entraîne ; à zéro, l'état ne sait encore rien.
        let rpm = if car.rpm > 1.0 {
            car.rpm
        } else {
            sound.idle_rpm
        };
        (rpm, load, car.gear)
    } else if let (None, false, Some(sent), Some(p)) = (
        state,
        hint.held,
        world.get::<VehicleGears>(entity),
        vehicle.params.real_car(),
    ) {
        // Voiture d'un autre, dont le serveur dit le rapport : le régime de l'image.
        let own = crate::real::engine::total_ratio(p, sent.gear).abs() * speed / p.wheel_radius;
        let rpm = if sent.gear == 0 {
            sent.rpm()
        } else {
            own * 60.0 / std::f32::consts::TAU
        };
        memory.gearbox.rpm = rpm.max(sound.idle_rpm);
        (memory.gearbox.rpm, sent.gas(), sent.gear)
    } else {
        let throttle = hint.throttle.or_else(|| match (state, &vehicle.params) {
            (Some(s), VehicleParams::Plane(_)) => Some(s.throttle),
            (Some(s), VehicleParams::Built(_)) => Some(s.machine.gas.abs()),
            // La pédale de recul fait aussi tourner le moteur, à l'arrêt ou en marche arrière.
            (Some(s), _) => controls.map(|c| {
                let (sin, cos) = s.yaw.sin_cos();
                let along = s.velocity.dot(Vec3::new(-sin, 0.0, -cos));
                f32::from(c.throttle > 0 || (c.throttle < 0 && along < 0.5))
            }),
            (None, _) if !wheels => Some((speed / top).min(1.0)),
            (None, _) => None,
        });
        let open = hint.held || !wheels;
        memory.gearbox.step(&sound, speed, top, throttle, open, dt);
        let g = &memory.gearbox;
        (g.rpm, g.load, i8::try_from(g.gear).unwrap_or(1))
    };

    let faults = world
        .get::<VehicleMechanics>(entity)
        .filter(|m| m.touches())
        .map(|m| heard_faults(m, &sound, vehicle.params.real_car(), (rpm, gear)))
        .unwrap_or_default();
    let felt = world.get::<Tyres>(entity).filter(|_| wheels);
    let tyres = felt.map_or_else(Default::default, |t| {
        t.wheels.map(|w| TyreNoise {
            slide: w.slide.length(),
            load: w.share,
            loose: w.loose,
            ground: heard_ground(w.ground()),
        })
    });
    // La caisse roule sur le sol de la roue la plus chargée.
    let under = felt.and_then(|t| {
        let on = t.wheels.iter().filter(|w| w.touches);
        on.max_by(|a, b| a.load.total_cmp(&b.load))
    });
    let ground = under.map_or(TyreGround::Asphalt, |w| heard_ground(w.ground()));
    let wet = under.map_or(0.0, |w| w.wet);
    let tyre_volume = world
        .get::<TyreEffects>(entity)
        .map_or(1.0, |e| e.safe().sound);
    let slip = felt.map_or(0.0, Tyres::loosest);
    let contact = match state {
        Some(s) => f32::from(s.has(FLAG_GROUNDED)),
        None => 1.0,
    };
    let contact = if wheels || vehicle.kind() == VehicleKind::Plane && state.is_some() {
        contact
    } else {
        0.0
    };

    // Froid, le calculateur tient le ralenti plus haut.
    let warmth = (world.get::<crate::EngineHeat>(entity)).map_or(1.0, |h| h.warmth());
    let rpm = rpm.max(sound.idle_rpm * (1.0 + 0.45 * (1.0 - warmth)));

    let drive = EngineDrive {
        running,
        rpm,
        load,
        gear,
        speed,
        slip,
        tyres,
        tyre_volume,
        ground,
        wet,
        contact,
        faults,
        cabin: cabin(&vehicle.params),
        warmth,
        ..EngineDrive::idle(sound)
    };
    world.entity_mut(entity).insert(memory);
    // Garé, moteur coupé : rien à entendre.
    (running || speed > 0.6).then_some(drive)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::physics::{initial_state, step};
    use crate::{SimpleGround, controls::drive_input};

    fn world_with(vehicle: Vehicle) -> (World, Entity, VehicleState) {
        let mut world = World::new();
        let state = initial_state(
            &vehicle.params,
            &SimpleGround::flat(),
            glam::Vec2::ZERO,
            None,
            0.0,
        );
        let pose = state.transform(&Transform3d::IDENTITY);
        let entity = world.spawn((vehicle, state, pose)).id();
        (world, entity, state)
    }

    fn real(name: &str) -> Vehicle {
        Vehicle {
            cabin: Default::default(),
            type_name: name.to_owned(),
            params: VehicleParams::RealCar(RealCarParams::preset(name).unwrap()),
            seats: 0,
        }
    }

    #[test]
    fn a_parked_car_is_silent_and_a_driven_one_idles() {
        let (mut world, car, _) = world_with(real("berline"));
        update_vehicle_sounds(&mut world, 0.05, None);
        assert!(world.get::<EngineDrive>(car).is_none());
        world.entity_mut(car).insert(Seats {
            occupants: vec![Some(se_command::EntityId(7))],
        });
        update_vehicle_sounds(&mut world, 0.05, None);
        let drive = world.get::<EngineDrive>(car).unwrap();
        assert!(
            drive.running && drive.rpm == drive.design.idle_rpm,
            "{drive:?}"
        );
        // Descendu : le moteur se coupe quelques secondes plus tard.
        world.entity_mut(car).insert(Seats::empty(4));
        for _ in 0..200 {
            update_vehicle_sounds(&mut world, 0.05, None);
        }
        assert!(world.get::<EngineDrive>(car).is_none());
        world.insert_resource(VehicleHush(true));
        world.entity_mut(car).insert(EngineHint {
            running: Some(true),
            ..EngineHint::default()
        });
        update_vehicle_sounds(&mut world, 0.05, None);
        assert!(world.get::<EngineDrive>(car).is_none());
        world.insert_resource(VehicleHush(false));
        update_vehicle_sounds(&mut world, 0.05, None);
        assert!(world.get::<EngineDrive>(car).is_some());
    }

    #[test]
    fn a_real_car_is_heard_at_the_speed_of_its_engine() {
        let (mut world, car, mut state) = world_with(real("muscle"));
        let params = world.get::<Vehicle>(car).unwrap().params.clone();
        world.entity_mut(car).insert(EngineHint {
            running: Some(true),
            ..EngineHint::default()
        });
        let (mut slip, mut gears) = (0.0_f32, 1);
        for _ in 0..200 {
            state = step(
                &params,
                &state,
                drive_input(1, 0, 0),
                &SimpleGround::flat(),
                0.05,
            );
            let pose = state.transform(&Transform3d::IDENTITY);
            world.entity_mut(car).insert((state, pose));
            update_vehicle_sounds(&mut world, 0.05, None);
            let drive = world.get::<EngineDrive>(car).unwrap();
            assert_eq!(drive.rpm, state.car.rpm.max(drive.design.idle_rpm));
            assert_eq!(drive.gear, state.car.gear);
            assert!(state.car.shift <= 0.0 || drive.load == 0.0);
            slip = slip.max(drive.slip);
            gears = gears.max(drive.gear);
        }
        assert!(gears >= 3, "{gears}");
        // En ligne droite avec l'antipatinage, les pneus ne hurlent pas longtemps.
        let drive = world.get::<EngineDrive>(car).unwrap();
        assert!(drive.slip < 0.15, "{drive:?} {slip}");
        assert_eq!(drive.design.cylinders, 8);
        assert!((drive.speed - state.velocity.length()).abs() < 2.0);
    }

    #[test]
    fn a_drift_makes_the_tyres_cry() {
        let (mut world, car, mut state) = world_with(Vehicle::new(VehicleKind::Car));
        state.velocity = Vec3::new(9.0, 0.0, -14.0);
        world.entity_mut(car).insert(state);
        for _ in 0..20 {
            update_vehicle_sounds(&mut world, 0.05, None);
        }
        let drive = world.get::<EngineDrive>(car).unwrap();
        assert!(drive.slip > 0.7, "{drive:?}");
    }

    #[test]
    fn every_kind_of_vehicle_has_the_engine_it_should() {
        let of = |kind| engine_sound_of(&Vehicle::new(kind));
        assert_eq!(of(VehicleKind::Moto).unwrap().cylinders, 2);
        assert_eq!(of(VehicleKind::Plane).unwrap().redline_rpm, 2700.0);
        assert!(of(VehicleKind::Boat).is_some());
        assert!(of(VehicleKind::Horse).is_none());
        for (name, _) in crate::PRESETS {
            let p = RealCarParams::preset(name).unwrap();
            let sound = engine_sound_of(&real(name)).unwrap();
            assert_eq!(sound.electric(), p.electric > 0.5, "{name}");
            assert_eq!(sound.redline_rpm, p.redline_rpm, "{name}");
        }
    }

    #[test]
    fn a_car_seen_from_afar_changes_gears_with_its_speed() {
        let (mut world, car, _) = world_with(Vehicle::new(VehicleKind::Car));
        // Voiture d'un autre joueur : on ne connaît que sa position.
        world.entity_mut(car).remove::<VehicleState>();
        let (mut z, mut top_gear) = (0.0, 0);
        for i in 0..200 {
            z -= (i as f32 * 0.2).min(35.0) * 0.05;
            world
                .entity_mut(car)
                .insert(Transform3d::at(DVec3::new(0.0, 0.0, f64::from(z))));
            update_vehicle_sounds(&mut world, 0.05, None);
            if let Some(d) = world.get::<EngineDrive>(car) {
                top_gear = top_gear.max(d.gear);
            }
        }
        let d = world.get::<EngineDrive>(car).unwrap();
        assert!(top_gear >= 3 && (d.speed - 35.0).abs() < 1.0, "{d:?}");
    }
}
