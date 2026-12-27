//! Coût des collisions à la forme du modèle, avec beaucoup de voitures entre des murs :
//! `cargo run --release -p se_vehicle --example banc_collisions -- [voitures] [ticks] [écart]`.
//! Écart (m) entre deux files : 10 pour un trafic où l'on se touche, 3 pour un carambolage.

use std::error::Error;
use std::time::Instant;

use glam::{Vec2, Vec3};
use se_command::EntityId;
use se_core::Engine;
use se_ecs::Transform3d;
use se_physics::{Collider3d, ColliderShape3d};
use se_vehicle::hull::body_triangles;
use se_vehicle::real::RealCarParams;
use se_vehicle::{
    SimpleGround, Vehicle, VehicleControls, VehicleHull, VehicleParams, initial_state,
};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn run(
    hull: &VehicleHull,
    params: &VehicleParams,
    (cars, ticks, gap): (usize, usize, usize),
) -> Result<[f64; 2]> {
    let mut engine = Engine::new(20.0)?;
    se_vehicle::install(&mut engine)?;
    let ground = SimpleGround::flat();
    let side = (cars as f32).sqrt().ceil() as usize;
    for i in 0..cars {
        // Des caps qui se croisent, et un mur bas devant une voiture sur six.
        let at = Vec3::new((i % side * gap) as f32, 0.3, (i / side * gap.max(9)) as f32);
        let mut place = Transform3d::IDENTITY;
        place.translation = at;
        place.rotation.y = (i * 37 % 40) as f32 - 20.0;
        engine.world.spawn((
            EntityId(i as u64 + 1),
            Vehicle {
                type_name: String::new(),
                params: params.clone(),
                seats: 0,
                cabin: Default::default(),
            },
            hull.clone(),
            initial_state(
                params,
                &ground,
                Vec2::new(at.x, at.z),
                None,
                place.rotation.y.to_radians(),
            ),
            place,
            VehicleControls {
                horn: false,
                steer: (i % 3) as i8 - 1,
                throttle: 1,
                buttons: 0,
            },
        ));
        if i % 6 == 0 {
            place.translation = at + Vec3::new(1.5, 0.4, -20.0);
            let half_extents = Vec3::new(3.0, 0.4, 0.1);
            engine.world.spawn((
                EntityId((cars + i) as u64 + 1),
                place,
                Collider3d::new(ColliderShape3d::Box { half_extents }),
            ));
        }
    }
    for _ in 0..5 {
        engine.tick();
    }
    let mut times: Vec<f64> = (0..ticks)
        .map(|_| {
            let start = Instant::now();
            engine.tick();
            start.elapsed().as_secs_f64() * 1000.0
        })
        .collect();
    let hits = engine.world.get_resource::<se_vehicle::VehicleHits>();
    println!(
        "  chocs au dernier tick : {}",
        hits.map_or(0, |h| h.0.len())
    );

    let mut hulls = engine.world.query::<&VehicleHull>();
    let rings = hulls
        .iter(&engine.world)
        .next()
        .map_or(0, |h| h.rings().len());
    println!("  contours par voiture : {rings}");
    times.sort_by(f64::total_cmp);
    Ok([times[ticks / 2], times[ticks * 95 / 100]])
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let mut next = |default: usize| args.next().map_or(Ok(default), |a| a.parse());
    let (cars, ticks, gap) = (next(1000)?, next(100)?.max(1), next(10)?);
    let real = RealCarParams::preset("berline")?;
    let glb = se_vehicle::models::real_car_glb("berline", &real);
    let params = VehicleParams::RealCar(real);
    let boxed = VehicleHull::of_params(&params);
    let start = Instant::now();
    // Sans nom de modèle, elle est à nous : le moteur ne la remplace pas.
    let shaped = VehicleHull::of_triangles("", &body_triangles(&glb, false)?, boxed.span().0)
        .ok_or("modèle sans volume")?;
    println!(
        "forme tirée du modèle en {:.1} ms",
        start.elapsed().as_secs_f64() * 1000.0
    );
    for (name, hull) in [("boîte", &boxed), ("forme du modèle", &shaped)] {
        let [median, slow] = run(hull, &params, (cars, ticks, gap))?;
        println!("{cars} voitures, {name} : {median:.2} ms par tick (médiane), {slow:.2} (95 %)");
    }
    Ok(())
}
