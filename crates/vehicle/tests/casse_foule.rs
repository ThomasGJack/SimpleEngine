//! 200 voitures dont une centaine se percutent : temps du tick et de la casse, même résultat
//! à chaque exécution, pièces tombées plafonnées.
//!
//! `cargo test --release -p se_vehicle --test casse_foule -- --nocapture`
#![allow(clippy::unwrap_used)]

use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Instant;

use glam::Vec3;
use se_command::EntityId;
use se_core::Engine;
use se_ecs::entity::Entity;
use se_ecs::{Model3d, Transform3d};
use se_gas::{BlastHit, BlastReport, GasReport};
use se_physics::{BodyKind, Collider3d, ColliderShape3d, CollisionLayer, RigidBody3d};
use se_vehicle::damage::parts::usual_place;
use se_vehicle::damage::step::{MAX_DEBRIS, body_box, damage_system};
use se_vehicle::damage::{Crash, Role};
use se_vehicle::{
    Crashes, RealCarParams, Vehicle, VehicleDamage, VehicleDebris, VehicleKind, VehicleParams,
    VehicleState,
};

const CARS: u64 = 200;

/// Deux mesures en même temps se voleraient le processeur.
fn alone() -> MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    ONE.lock().unwrap_or_else(PoisonError::into_inner)
}

fn berline() -> VehicleParams {
    VehicleParams::RealCar(RealCarParams::preset("berline").unwrap())
}

/// Berline dont chaque pièce porte son nom (en-tête `.glb` seul).
fn named_car() -> &'static str {
    static MADE: OnceLock<()> = OnceLock::new();
    MADE.get_or_init(|| {
        let (low, high) = body_box(&berline());
        let (mut nodes, mut meshes, mut accessors) = (Vec::new(), Vec::new(), Vec::new());
        for role in Role::ALL {
            let place = usual_place(role, low, high);
            let half = (place.high - place.low) * 0.5;
            nodes.push(serde_json::json!({
                "name": role.name(), "mesh": meshes.len(),
                "translation": place.center().to_array()
            }));
            meshes.push(serde_json::json!({
                "primitives": [{ "attributes": { "POSITION": accessors.len() } }]
            }));
            accessors
                .push(serde_json::json!({ "min": (-half).to_array(), "max": half.to_array() }));
        }
        let list: Vec<usize> = (0..nodes.len()).collect();
        let text = serde_json::json!({
            "scene": 0, "scenes": [{ "nodes": list }],
            "nodes": nodes, "meshes": meshes, "accessors": accessors
        })
        .to_string()
        .into_bytes();
        let mut glb = b"glTF".to_vec();
        for n in [2, 20 + text.len() as u32, text.len() as u32, 0x4E4F_534A] {
            glb.extend(n.to_le_bytes());
        }
        glb.extend(text);
        let dir = std::env::temp_dir().join(format!("se_foule_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("foule.glb"), glb).unwrap();
        se_core::register_asset_root(dir);
    });
    "foule.glb"
}

/// 50 paires lancées l'une contre l'autre, les 100 autres garées sur le bord.
fn crowd() -> Engine {
    let mut e = Engine::new(20.0).unwrap();
    se_vehicle::install(&mut e).unwrap();
    e.world.spawn((
        Transform3d::from_xyz(0.0, -0.5, 0.0),
        Collider3d::new(ColliderShape3d::Box {
            half_extents: Vec3::new(300.0, 0.5, 300.0),
        })
        .in_layer(CollisionLayer::Building),
        RigidBody3d::new(BodyKind::Fixed),
    ));
    let model = named_car();
    for i in 0..CARS {
        let (x, z, yaw, kmh) = if i < CARS / 2 {
            let pair = i / 2;
            let x = (pair % 10) as f32 * 12.0 - 60.0 + (i % 2) as f32 * 0.4;
            let row = (pair / 10) as f32 * 45.0 - 90.0;
            let v = 50.0 + (pair % 7) as f32 * 12.0;
            if i % 2 == 0 {
                (x, row + 9.0, 0.0, v)
            } else {
                (x, row - 9.0, std::f32::consts::PI, v)
            }
        } else {
            let k = i - CARS / 2;
            let (x, z) = ((k % 10) as f32 * 7.0, (k / 10) as f32 * 9.0);
            (x + 100.0, z - 45.0, 0.0, 0.0)
        };
        let v = kmh / 3.6;
        let state = VehicleState {
            position: Vec3::new(x, 0.5, z),
            yaw,
            velocity: Vec3::new(-yaw.sin(), 0.0, -yaw.cos()) * v,
            speed: v,
            ..VehicleState::default()
        };
        e.world.spawn((
            EntityId(i + 1),
            Vehicle {
                params: berline(),
                ..Vehicle::new(VehicleKind::Car)
            },
            Model3d::new(model),
            state.transform(&Transform3d::IDENTITY),
            state,
        ));
    }
    e
}

fn debris(e: &mut Engine) -> usize {
    e.world.query::<&VehicleDebris>().iter(&e.world).count()
}

/// Tout ce que la casse a laissé, en texte.
fn state(e: &mut Engine) -> String {
    let mut cars: Vec<(EntityId, String)> = e
        .world
        .query::<(&EntityId, &VehicleState, Option<&VehicleDamage>)>()
        .iter(&e.world)
        .map(|(id, s, d)| (*id, serde_json::to_string(&(s, d)).unwrap()))
        .collect();
    cars.sort();
    let mut pieces: Vec<(Entity, String)> = e
        .world
        .query::<(Entity, &VehicleDebris, &Transform3d)>()
        .iter(&e.world)
        .map(|(e, d, t)| (e, serde_json::to_string(&(d, t)).unwrap()))
        .collect();
    pieces.sort();
    format!("{cars:?} {pieces:?}")
}

fn report(what: &str, times: &mut [f32]) -> f32 {
    times.sort_unstable_by(f32::total_cmp);
    let mean = times.iter().sum::<f32>() / times.len() as f32;
    let (median, worst) = (times[times.len() / 2], times[times.len() - 1]);
    println!("{what} : moyenne {mean:.2} ms, médiane {median:.2} ms, au pire {worst:.2} ms");
    median
}

#[test]
fn a_hundred_cars_crash_the_same_way_every_time() {
    let _alone = alone();
    let run = || {
        let mut e = crowd();
        let (mut times, mut most) = (Vec::new(), 0);
        for _ in 0..80 {
            let start = Instant::now();
            e.tick();
            times.push(start.elapsed().as_secs_f32() * 1000.0);
            let now = debris(&mut e);
            assert!(now <= MAX_DEBRIS, "{now} pièces");
            most = most.max(now);
        }
        (state(&mut e), times, most, e)
    };
    let (first, mut times, most, mut e) = run();
    let hurt = e.world.query::<&VehicleDamage>().iter(&e.world).count();
    println!("{hurt} voitures cassées, {most} pièces au plus");
    let median = report("tick, 200 voitures", &mut times);
    assert!(hurt >= 95, "{hurt} voitures cassées");
    assert_eq!(most, MAX_DEBRIS);
    let (second, ..) = run();
    assert!(first == second, "deux exécutions diffèrent");
    assert!(median < 50.0, "{median} ms");
}

/// La casse seule : 100 chocs forts à chaque tick, puis un souffle qui atteint tout le monde,
/// puis 200 épaves garées.
#[test]
fn the_damage_alone_stays_cheap() {
    let _alone = alone();
    let mut e = crowd();
    e.tick();
    let mut cars: Vec<(EntityId, Entity)> = e
        .world
        .query::<(Entity, &EntityId, &Vehicle)>()
        .iter(&e.world)
        .map(|(e, id, _)| (*id, e))
        .collect();
    cars.sort();
    let time = |e: &mut Engine| {
        let start = Instant::now();
        damage_system(&mut e.world);
        start.elapsed().as_secs_f32() * 1000.0
    };
    let mut times = Vec::new();
    for round in 0..40u32 {
        let list = cars.iter().skip(round as usize % 2).step_by(2);
        let crashes = list.map(|(_, car)| {
            let a = round as f32 * 1.9;
            let way = Vec3::new(a.cos(), 0.0, a.sin());
            let crash = Crash {
                at: Vec3::new(a.cos() * 0.9, 0.2, a.sin() * 2.2),
                push: -way,
                energy: 30_000.0,
                jolt: 6.0,
                reach: (-0.6, 0.6),
                ..Crash::default()
            };
            (*car, crash)
        });
        let crashes = crashes.collect();
        e.world.insert_resource(Crashes(crashes));
        times.push(time(&mut e));
    }
    let hits = report("casse, 100 chocs par tick", &mut times);
    let mut times = Vec::new();
    for round in 0..20u32 {
        let hits = cars.iter().map(|(id, _)| BlastHit {
            id: *id,
            distance: 20.0,
            pressure: 50_000.0,
            speed: 0.0,
            sheltered: false,
        });
        let blast = BlastReport {
            id: EntityId(9999),
            kind: "explosion",
            position: [0.0; 3],
            energy: 1e8 + f64::from(round),
            pressure: 0.0,
            hits: hits.collect(),
        };
        e.world.insert_resource(GasReport {
            blasts: vec![blast],
            ..GasReport::default()
        });
        times.push(time(&mut e));
    }
    e.world.insert_resource(GasReport::default());
    let blasts = report("casse, un souffle sur 200 voitures", &mut times);
    let mut times: Vec<f32> = (0..100).map(|_| time(&mut e)).collect();
    let calm = report("casse, 200 épaves garées", &mut times);
    // Version de débogage sur une machine partagée : larges marges.
    assert!(hits < 25.0 && blasts < 25.0 && calm < 5.0);
}
