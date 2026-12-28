//! Coût d'un tick de cent voitures réalistes, dont vingt proches d'un joueur (phase 182) :
//! `cargo run --release -p se_vehicle --example banc_cent_voitures`. À lancer aussi sur la version
//! à comparer, dans la même séance.
//!
//! Les cas « au large » (phase 207) comparent deux pneus et rien d'autre : sur les cercles serrés,
//! des pneus différents font tourner plus ou moins large, et le coût des chocs change avec eux.

use std::error::Error;
use std::time::Instant;

use glam::Vec3;
use se_command::EntityId;
use se_core::{Engine, SimLod, SimLodConfig, SimViewer};
use se_ecs::Transform3d;
use se_vehicle::{
    GroundResource, RealCarParams, SimpleGround, Vehicle, VehicleControls, VehicleHits,
    VehicleHull, VehicleParams, VehicleState, initial_state,
};

const CARS: u64 = 100;
const NEAR: u64 = 20;

/// Cas « au large » : mêmes cercles et mêmes distances de calcul, mais cinq fois plus grands.
const APART: f32 = 5.0;

/// Millisecondes par tick, et empreinte de l'état final : elle ne doit pas changer avec le nombre
/// de fils de calcul.
fn run(
    name: &str,
    [hills, parked, shaped, measured, apart]: [bool; 5],
) -> Result<(), Box<dyn Error>> {
    let mut engine = Engine::new(20.0)?;
    se_vehicle::install(&mut engine)?;
    let ground = if hills {
        SimpleGround::flat().with_hills(3.0, 120.0)
    } else {
        SimpleGround::flat()
    };
    let params = VehicleParams::RealCar(RealCarParams {
        tyre_measured: f32::from(measured),
        ..RealCarParams::preset("berline")?
    });
    let spread = if apart { APART } else { 1.0 };
    let lod = SimLodConfig::default();
    engine.world.insert_resource(SimLodConfig {
        near: lod.near * spread,
        mid: lod.mid * spread,
        far: lod.far * spread,
        freeze: lod.freeze * spread,
        ..lod
    });
    engine.world.spawn((SimViewer {}, Transform3d::IDENTITY));
    let mut cars = Vec::new();
    for i in 0..CARS {
        // Vingt voitures à moins de 60 m, les autres entre 100 et 250 m, chacune sur son cercle.
        let (far, turn) = match i {
            0..4 => (14.0, i as f32 / 4.0),
            4..12 => (34.0, i as f32 / 8.0),
            12..NEAR => (54.0, i as f32 / 8.0),
            _ => (100.0 + (i / 16) as f32 * 25.0, i as f32 / 16.0),
        };
        let turn = turn * std::f32::consts::TAU;
        let at = glam::Vec2::new(turn.sin(), turn.cos()) * far * spread;
        let state = initial_state(&params, &ground, at, None, turn);
        let mut place = Transform3d::IDENTITY;
        place.translation = Vec3::new(at.x, state.position.y, at.y);
        let mut vehicle = Vehicle::new(params.kind());
        vehicle.params = params.clone();
        let car = (
            EntityId(i + 1),
            vehicle,
            state,
            place,
            SimLod::with_phase(i),
        );
        let car = engine.world.spawn(car).id();
        if shaped {
            // Forme déjà prête, comme celle d'une voiture qui a son modèle.
            engine
                .world
                .entity_mut(car)
                .insert(VehicleHull::of_params(&params));
        }
        cars.push(car);
    }
    engine.world.insert_resource(GroundResource::new(ground));
    let (mut times, warm, ticks) = (Vec::new(), 100, 600u64);
    let mut hits = 0;
    for tick in 0..ticks {
        for (i, car) in cars.iter().enumerate().filter(|_| !parked) {
            let speed = engine
                .world
                .get::<VehicleState>(*car)
                .map_or(0.0, |s| s.speed);
            let k = (tick + i as u64 * 7) % 160;
            // Un tour serré à 30 km/h, avec un coup de frein : elles restent dans leur zone.
            let throttle = if k > 150 { -1 } else { i8::from(speed < 8.0) };
            let controls = VehicleControls {
                throttle,
                steer: i8::from(k > 20),
                ..VehicleControls::default()
            };
            engine.world.entity_mut(*car).insert(controls);
        }
        let start = Instant::now();
        engine.tick();
        hits += (engine.world.get_resource::<VehicleHits>()).map_or(0, |h| h.0.len());
        if tick >= warm {
            times.push(start.elapsed().as_secs_f64() * 1e3);
        }
    }
    let mut digest = 0xcbf2_9ce4_8422_2325_u64;
    for car in &cars {
        let state = engine
            .world
            .get::<VehicleState>(*car)
            .ok_or("voiture perdue")?;
        for v in state
            .position
            .to_array()
            .into_iter()
            .chain(state.velocity.to_array())
        {
            digest = (digest ^ u64::from(v.to_bits())).wrapping_mul(0x0100_0000_01b3);
        }
    }
    times.sort_by(f64::total_cmp);
    let mean = times.iter().sum::<f64>() / times.len() as f64;
    let median = times[times.len() / 2];
    println!(
        "{name:<28} médiane {median:.3} ms, moyenne {mean:.3} ms, dixième {:.3} ms, {hits} chocs, empreinte {digest:016x}",
        times[times.len() / 10]
    );
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    // Un numéro n'en lance qu'un, pour un profil.
    let only: Option<usize> = std::env::args().nth(1).map(|a| a.parse()).transpose()?;
    let cases = [
        ("roulent, sol plat", [false, false, true, false, false]),
        ("roulent, collines", [true, false, true, false, false]),
        ("garées", [false, true, true, false, false]),
        ("roulent, sans modèle", [false, false, false, false, false]),
        ("sol plat, pneus mesurés", [false, false, true, true, false]),
        ("collines, pneus mesurés", [true, false, true, true, false]),
        ("garées, pneus mesurés", [false, true, true, true, false]),
        ("au large, sol plat", [false, false, true, false, true]),
        ("au large, plat, mesurés", [false, false, true, true, true]),
        ("au large, collines", [true, false, true, false, true]),
        (
            "au large, collines, mesurés",
            [true, false, true, true, true],
        ),
    ];
    for (i, (name, case)) in cases.into_iter().enumerate() {
        if only.is_none_or(|o| o == i) {
            run(name, case)?;
        }
    }
    Ok(())
}
