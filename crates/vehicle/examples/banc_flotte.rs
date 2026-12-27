//! Coût d'un tick de cent avions et cinquante bateaux, dont vingt et dix proches d'un joueur
//! (phase 208) : `cargo run --release -p se_vehicle --example banc_flotte`. À lancer aussi sur la
//! version à comparer, dans la même séance.

use std::error::Error;
use std::sync::Arc;
use std::time::Instant;

use glam::{Vec2, Vec3};
use se_command::EntityId;
use se_core::{Engine, SimLod, SimLodConfig, SimViewer};
use se_ecs::Transform3d;
use se_vehicle::workshop::example;
use se_vehicle::{
    GroundResource, Lake, SimpleGround, Vehicle, VehicleControls, VehicleParams, VehicleState,
    initial_state,
};

const PLANES: u64 = 100;
const BOATS: u64 = 50;

/// Médiane d'un tick en millisecondes.
fn run(name: &str, planes: u64, boats: u64) -> Result<(), Box<dyn Error>> {
    let mut engine = Engine::new(20.0)?;
    se_vehicle::install(&mut engine)?;
    let sea = SimpleGround::flat().with_lake(Lake {
        min: Vec2::splat(-20_000.0),
        max: Vec2::splat(20_000.0),
        level: 0.0,
        depth: 50.0,
    });
    engine.world.insert_resource(SimLodConfig::default());
    engine.world.spawn((SimViewer {}, Transform3d::IDENTITY));
    let built = |name: &str| -> Result<VehicleParams, Box<dyn Error>> {
        Ok(VehicleParams::Built(Arc::new(example(name)?.assemble()?)))
    };
    let flyers = [built("avion")?, built("avion-de-ligne")?, built("planeur")?];
    let floaters = [built("bateau")?, built("voilier")?];
    let mut fleet = Vec::new();
    for i in 0..planes + boats {
        let flies = i < planes;
        let rank = if flies { i } else { i - planes };
        let params = if flies {
            &flyers[rank as usize % flyers.len()]
        } else {
            &floaters[rank as usize % floaters.len()]
        };
        // Un cinquième près du joueur, le reste entre 150 et 400 m.
        let far = if rank % 5 == 0 {
            20.0 + rank as f32 * 0.3
        } else {
            150.0 + rank as f32 * 2.5
        };
        let turn = rank as f32 * 2.399_963;
        let at = Vec2::new(turn.sin(), turn.cos()) * far;
        let mut state = initial_state(params, &sea, at, None, turn);
        if flies {
            let ahead = Vec3::new(-turn.sin(), 0.0, -turn.cos());
            state.position.y = 300.0 + rank as f32 * 25.0;
            state.speed = if rank % 3 == 1 { 130.0 } else { 45.0 };
            state.velocity = ahead * state.speed;
        }
        let mut place = Transform3d::IDENTITY;
        place.translation = state.position;
        let mut vehicle = Vehicle::new(params.kind());
        vehicle.params = params.clone();
        let id = engine
            .world
            .spawn((
                EntityId(i + 1),
                vehicle,
                state,
                place,
                SimLod::with_phase(i),
            ))
            .id();
        engine.world.entity_mut(id).insert(VehicleControls {
            throttle: 1,
            steer: i8::from(!flies && rank % 2 == 0),
            ..VehicleControls::default()
        });
        fleet.push(id);
    }
    engine.world.insert_resource(GroundResource::new(sea));
    let mut times = Vec::new();
    for tick in 0..500 {
        let start = Instant::now();
        engine.tick();
        if tick >= 100 {
            times.push(start.elapsed().as_secs_f64() * 1e3);
        }
    }
    times.sort_by(f64::total_cmp);
    let still = fleet.iter().filter(|id| {
        let speed = engine.world.get::<VehicleState>(**id).map(|s| s.speed);
        speed.is_none_or(|s| s.abs() < 0.5)
    });
    println!(
        "{name:<26} médiane {:.3} ms, dixième {:.3} ms, pire {:.3} ms, à l'arrêt {}",
        times[times.len() / 2],
        times[times.len() / 10],
        times[times.len() - 1],
        still.count()
    );
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    run("100 avions, 50 bateaux", PLANES, BOATS)?;
    run("100 avions", PLANES, 0)?;
    run("50 bateaux", 0, BOATS)
}
