//! Incendies de végétation (phases 154 et 162), sur le moteur sans fenêtre : le feu suit le vent,
//! va et vient entre les plantes et les objets, et cède à la pluie, à l'eau et au sol mouillé.
#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;

use bevy_ecs::entity::Entity;
use glam::Vec3;
use se_command::EntityId;
use se_core::Engine;
use se_ecs::{
    Climate, Environment, Heat, PlantLife, Planting, Sown, Transform3d, Weather, Wildfire,
    WildfireView, YearClock, find_entity,
};
use se_heat::light_plants;
use se_seasons::wildfire::Cells;
use serde_json::{Value, json};

struct Scene {
    engine: Engine,
    meadow: Entity,
}

/// Prairie de 240 × 240 m au mois d'août : `grass` g/m² d'herbe, sol plein à `wet` (0 à 1).
fn meadow(wind: [f32; 2], grass: f32, wet: f32) -> Scene {
    let mut engine = Engine::new(20.0).unwrap();
    se_physics::register_physics3d_components(&mut engine.registry).unwrap();
    se_liquid::install_liquids(&mut engine);
    se_heat::install_heat(&mut engine);
    se_physics::add_physics3d_systems(&mut engine, se_physics::Physics3dConfig::default());
    engine.world.spawn((
        Environment {
            year: Some(YearClock {
                place: None,
                day: 220.0,
                seconds_per_day: 86_400.0,
                latitude: 44.0,
            }),
            wind,
            time_of_day: 15.0,
            ..Environment::default()
        },
        Climate::preset("mediterranean").unwrap().0,
    ));
    let planting = Planting::new(
        [240.0, 240.0],
        vec![Sown {
            species: "poppy".to_owned(),
            density: 0.01,
        }],
    );
    let meadow = engine
        .world
        .spawn((EntityId(1), planting, Transform3d::from_xyz(0.0, 0.0, 0.0)))
        .id();
    se_seasons::seasons_system(&mut engine.world);
    let mut scene = Scene { engine, meadow };
    let ground = scene.capacity();
    let mut life = scene.engine.world.get_mut::<PlantLife>(meadow).unwrap();
    for z in &mut life.zones {
        (z.grass, z.litter, z.water) = (grass, 0.0, wet * ground);
    }
    scene
}

impl Scene {
    fn planting(&self) -> &Planting {
        self.engine.world.get::<Planting>(self.meadow).unwrap()
    }

    fn capacity(&self) -> f32 {
        se_seasons::Ground::new(self.planting(), 0.0)
            .unwrap()
            .capacity
    }

    fn light(&mut self, x: f32, z: f32) {
        light_plants(&mut self.engine.world, Vec3::new(x, 0.0, z), 1.0);
    }

    fn seconds(&mut self, s: u64) {
        self.engine.run_ticks(s * 20);
    }

    fn fire(&self) -> Option<&Wildfire> {
        self.engine.world.get::<Wildfire>(self.meadow)
    }

    /// Centres des cases atteintes.
    fn reached(&self) -> Vec<[f32; 2]> {
        let cells = Cells::new(self.planting());
        let runs = self.fire().map_or(&[][..], |f| &f.reached);
        runs.iter()
            .flat_map(|r| r[0]..r[0] + r[1])
            .map(|c| cells.center(c))
            .collect()
    }

    fn farthest(&self, way: [f32; 2]) -> f32 {
        self.reached()
            .iter()
            .map(|c| c[0] * way[0] + c[1] * way[1])
            .fold(f32::MIN, f32::max)
    }

    fn plank(&mut self, id: u64, x: f32, material: &str, thick: f32) -> Entity {
        let components: BTreeMap<String, Value> = [
            ("Transform3d", json!({ "translation": [x, 0.25, 0.0] })),
            ("RealMaterial", json!({ "material": material })),
            (
                "Collider3d",
                json!({ "shape": { "box": { "half_extents": [0.6, thick / 2.0, 0.4] } } }),
            ),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .collect();
        let command = se_command::Command::CreateEntity {
            id: Some(EntityId(id)),
            components,
            scene_order: None,
        };
        command
            .apply(&mut self.engine.world, &self.engine.registry)
            .unwrap();
        find_entity(&mut self.engine.world, EntityId(id)).unwrap()
    }
}

#[test]
fn a_grass_fire_runs_with_the_wind_at_a_measured_speed() {
    let wind = 4.0;
    let mut s = meadow([wind, 0.0], 400.0, 0.05);
    s.light(-100.0, 0.0);
    s.seconds(60);
    let start = s.farthest([1.0, 0.0]);
    s.seconds(60);
    let (head, side) = (s.farthest([1.0, 0.0]), s.farthest([0.0, 1.0]));
    let back = -s.farthest([-1.0, 0.0]);
    let speed = (head - start) / 60.0;
    println!(
        "tête {speed:.2} m/s, avance {:.0} m, côté {side:.0} m, recul {:.0} m",
        head + 100.0,
        -100.0 - back
    );
    // Prairies sèches mesurées : de 10 à 25 % du vent à 10 m (Cheney et al., 1998 ; Cruz et
    // al., 2022), dont il reste 60 % à hauteur de flamme.
    let open = wind / 0.6;
    assert!((0.1..0.25).contains(&(speed / open)), "{speed} m/s");
    assert!(side < 0.6 * (head + 100.0), "{side} / {head}");
    let view = s.engine.world.get::<WildfireView>(s.meadow).unwrap();
    assert!(!view.fires.is_empty() && view.fires.iter().all(|f| f.power > 0.0));
    // L'herbe a brûlé là où le feu est passé.
    let life = s.engine.world.get::<PlantLife>(s.meadow).unwrap();
    assert!(life.zones.iter().any(|z| z.grass < 250.0));
}

#[test]
fn green_grass_rain_and_snow_stop_it() {
    let mut green = meadow([4.0, 0.0], 400.0, 0.9);
    green.light(0.0, 0.0);
    green.seconds(60);
    assert!(green.fire().is_none(), "{:?}", green.fire());

    let mut s = meadow([4.0, 0.0], 400.0, 0.05);
    s.light(-100.0, 0.0);
    s.seconds(30);
    assert!(s.fire().is_some_and(|f| !f.burning.is_empty()));
    let world = &mut s.engine.world;
    for mut env in world.query::<&mut Environment>().iter_mut(world) {
        env.weather = Weather::Rain;
    }
    s.seconds(5);
    let wet = s.reached().len();
    s.seconds(60);
    assert!(s.reached().len() <= wet, "{} / {wet}", s.reached().len());
}

#[test]
fn it_goes_from_a_burning_table_to_the_grass_then_to_a_cloth() {
    let mut s = meadow([3.0, 0.0], 400.0, 0.05);
    let table = s.plank(10, -20.0, "wood_oak_white_white", 0.03);
    let far = s.plank(11, 20.0, "cotton_curtain", 0.004);
    let plan = se_heat::heat_command(
        &mut s.engine.world,
        &se_heat::HeatRequest {
            id: Some(EntityId(10)),
            ignite: true,
            ..se_heat::HeatRequest::default()
        },
    )
    .unwrap();
    plan.command
        .apply(&mut s.engine.world, &s.engine.registry)
        .unwrap();
    let lit = (0..40).any(|i| {
        s.seconds(5);
        let h = |e| s.engine.world.get::<Heat>(e).map(|h| (h.power, h.surface));
        println!(
            "{} s : {:?} {:?} herbe {}",
            i * 5,
            h(table),
            h(far),
            s.reached().len()
        );
        s.engine.world.get::<Heat>(far).is_some_and(Heat::burning)
    });
    assert!(lit, "{:?}", s.engine.world.get::<Heat>(far));
}

#[test]
fn a_gap_without_plants_stops_it_and_two_games_burn_the_same() {
    let run = || {
        let mut s = meadow([4.0, 0.0], 400.0, 0.05);
        // Autre prairie, de l'autre côté d'une route de 20 m.
        let other = Transform3d::from_xyz(260.0, 0.0, 0.0);
        let planting = s.planting().clone();
        let life = s.engine.world.get::<PlantLife>(s.meadow).unwrap().clone();
        let beyond = s
            .engine
            .world
            .spawn((EntityId(2), planting, life, other))
            .id();
        s.light(100.0, 0.0);
        s.seconds(120);
        assert!(s.engine.world.get::<Wildfire>(beyond).is_none());
        s.reached()
    };
    let first = run();
    assert!(first.len() > 20);
    assert_eq!(first, run());
}

/// Coût d'un grand feu : `cargo test --release -p se_heat --test incendie cost -- --ignored --nocapture`.
#[test]
#[ignore = "mesure de vitesse, à lancer en release"]
fn cost_of_a_large_fire() {
    let mut s = meadow([6.0, 0.0], 400.0, 0.05);
    let planting = Planting::new([2000.0, 2000.0], s.planting().plants.clone());
    let world = &mut s.engine.world;
    world
        .entity_mut(s.meadow)
        .remove::<PlantLife>()
        .insert(planting);
    se_seasons::seasons_system(world);
    for z in &mut world.get_mut::<PlantLife>(s.meadow).unwrap().zones {
        (z.grass, z.water) = (400.0, 5.0);
    }
    s.light(-900.0, 0.0);
    for minute in 1..=15 {
        let (mut worst, mut sum) = (0.0f64, 0.0);
        for _ in 0..1200 {
            let start = std::time::Instant::now();
            s.engine.run_ticks(1);
            let ms = start.elapsed().as_secs_f64() * 1000.0;
            (worst, sum) = (worst.max(ms), sum + ms);
        }
        let front = s.fire().map_or(0, |f| f.burning.len());
        let mean = sum / 1200.0;
        println!("{minute} min, {front} cases en feu : {mean:.3} ms par tick, le pire {worst:.1}");
    }
}
