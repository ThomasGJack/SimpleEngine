//! Coût des chocs (phase 187) : une voiture lancée contre un mur, un carambolage de vingt
//! voitures, vingt voitures intactes puis cabossées à l'arrêt.
//! `cargo run --release -p se_vehicle --example banc_choc`. Un seul fil de calcul :
//! `RAYON_NUM_THREADS=1`.

use std::error::Error;
use std::time::Instant;

use glam::{Vec2, Vec3};
use se_command::EntityId;
use se_core::Engine;
use se_ecs::Transform3d;
use se_ecs::entity::Entity;
use se_ecs::prelude::With;
use se_physics::{BodyKind, Collider3d, ColliderShape3d, RigidBody3d};
use se_vehicle::damage::tools::try_out;
use se_vehicle::damage::trials::Trial;
use se_vehicle::{
    BlackBox, GroundResource, RealCarParams, SimpleGround, Vehicle, VehicleParams, VehicleShell,
    initial_state,
};

/// Voitures d'un carambolage.
const PILE: u64 = 20;

struct Scene {
    engine: Engine,
    params: VehicleParams,
}

impl Scene {
    fn new() -> Result<Self, Box<dyn Error>> {
        let mut engine = Engine::new(20.0)?;
        se_vehicle::install(&mut engine)?;
        let ground = GroundResource::new(SimpleGround::flat());
        engine.world.insert_resource(ground);
        let params = VehicleParams::RealCar(RealCarParams::preset("berline")?);
        Ok(Self { engine, params })
    }

    /// Voiture en (0, `z`) qui avance vers −z à `kmh`.
    fn car(&mut self, id: u64, x: f32, z: f32, kmh: f32) {
        let mut vehicle = Vehicle::new(self.params.kind());
        vehicle.params = self.params.clone();
        let ground = SimpleGround::flat();
        let mut state = initial_state(&self.params, &ground, Vec2::new(x, z), None, 0.0);
        state.velocity = Vec3::NEG_Z * kmh / 3.6;
        state.speed = kmh / 3.6;
        let place = state.transform(&Transform3d::IDENTITY);
        self.engine
            .world
            .spawn((EntityId(id), vehicle, state, place));
    }

    fn wall(&mut self) {
        self.engine.world.spawn((
            EntityId(1000),
            RigidBody3d::new(BodyKind::Fixed),
            Collider3d::new(ColliderShape3d::Box {
                half_extents: Vec3::new(20.0, 2.0, 0.5),
            }),
            Transform3d::from_xyz(0.0, 2.0, 0.0),
        ));
    }

    /// Durée de chaque tick (ms) et nombre de chocs notés jusque-là.
    fn play(&mut self, ticks: u32) -> Vec<(f64, usize)> {
        (0..ticks)
            .map(|_| {
                let start = Instant::now();
                self.engine.tick();
                let ms = start.elapsed().as_secs_f64() * 1e3;
                let world = &mut self.engine.world;
                let mut boxes = world.query::<&BlackBox>();
                (ms, boxes.iter(world).map(|b| b.shocks.len()).sum())
            })
            .collect()
    }
}

fn middle(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    v.get(v.len() / 2).copied().unwrap_or_default()
}

/// Médiane, sur plusieurs parties, du tick le plus long où un choc arrive, et du tick ordinaire.
fn crash(name: &str, build: impl Fn(&mut Scene)) -> Result<(), Box<dyn Error>> {
    let (mut worst, mut usual, mut hits) = (Vec::new(), Vec::new(), 0);
    for _ in 0..9 {
        let mut scene = Scene::new()?;
        build(&mut scene);
        let ticks = scene.play(60);
        let mut before = 0;
        let mut peak = 0.0f64;
        for (i, (ms, count)) in ticks.iter().enumerate() {
            if *count > before {
                peak = peak.max(*ms);
            } else if i > 2 && *count == 0 {
                usual.push(*ms);
            }
            before = *count;
        }
        worst.push(peak);
        hits = before;
    }
    println!(
        "{name} : tick du choc {:.3} ms, tick avant le choc {:.3} ms ({hits} chocs)",
        middle(worst),
        middle(usual)
    );
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    let params = VehicleParams::RealCar(RealCarParams::preset("berline")?);
    for trial in Trial::ALL {
        let mut times = Vec::new();
        for _ in 0..200 {
            let start = Instant::now();
            try_out(&params, trial)?;
            times.push(start.elapsed().as_secs_f64() * 1e3);
        }
        println!("calcul seul, {} : {:.3} ms", trial.name(), middle(times));
    }
    crash("une voiture contre un mur", |s| {
        s.wall();
        s.car(1, 0.0, 10.0, 56.0);
    })?;
    crash("carambolage de vingt voitures", |s| {
        s.wall();
        for i in 0..PILE {
            let lane = (i % 4) as f32 * 2.4 - 3.6;
            s.car(i + 1, lane, 8.0 + (i / 4) as f32 * 6.0, 70.0);
        }
    })?;
    // La casse activée ne doit rien coûter à une voiture intacte.
    for (name, enabled) in [("incassables", false), ("intactes", true)] {
        let mut scene = Scene::new()?;
        for i in 0..PILE {
            scene.car(i + 1, i as f32 * 6.0, 0.0, 50.0);
        }
        let world = &mut scene.engine.world;
        let mut cars = world.query_filtered::<Entity, With<Vehicle>>();
        let cars: Vec<_> = cars.iter(world).collect();
        for car in cars {
            world.entity_mut(car).insert(VehicleShell {
                enabled,
                ..VehicleShell::default()
            });
        }
        let ticks = scene.play(600).split_off(20);
        println!(
            "vingt voitures {name} qui roulent : {:.3} ms par tick",
            middle(ticks.into_iter().map(|t| t.0).collect())
        );
    }
    Ok(())
}
