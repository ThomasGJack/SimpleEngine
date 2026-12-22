//! Critère de la phase 154, sur le moteur sans fenêtre : équation de la chaleur, litre d'eau,
//! propagation du feu et extinction.
#![allow(clippy::unwrap_used)]

use glam::Vec3;
use se_command::{EntityId, Signal, Signals};
use se_core::Engine;
use se_ecs::{Heat, HeatState, find_entity};
use se_heat::{HeatRequest, SprayRequest, describe_heat, heat_command, spray_command};
use serde_json::{Value, json};

struct Scene(Engine);

impl Scene {
    fn new() -> Self {
        let mut engine = Engine::new(20.0).unwrap();
        se_physics::register_physics3d_components(&mut engine.registry).unwrap();
        se_liquid::install_liquids(&mut engine);
        se_heat::install_heat(&mut engine);
        se_physics::add_physics3d_systems(&mut engine, se_physics::Physics3dConfig::default());
        Self(engine)
    }

    fn run(&mut self, command: se_command::Command) {
        command.apply(&mut self.0.world, &self.0.registry).unwrap();
    }

    fn block(&mut self, id: u64, material: &str, at: [f32; 3], size: [f32; 3]) -> EntityId {
        let components: std::collections::BTreeMap<String, Value> = [
            ("Transform3d", json!({ "translation": at })),
            ("RealMaterial", json!({ "material": material })),
            (
                "Collider3d",
                json!({ "shape": { "box": { "half_extents": size.map(|s| s / 2.0) } } }),
            ),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .collect();
        self.run(se_command::Command::CreateEntity {
            id: Some(EntityId(id)),
            components,
            scene_order: None,
        });
        EntityId(id)
    }

    fn heat(&mut self, request: HeatRequest) {
        let plan = heat_command(&mut self.0.world, &request).unwrap();
        self.run(plan.command);
    }

    fn seconds(&mut self, s: f64) {
        self.0.run_ticks((s * 20.0).round() as u64);
    }

    fn get(&mut self, id: EntityId) -> Option<Heat> {
        let e = find_entity(&mut self.0.world, id)?;
        self.0.world.get::<Heat>(e).cloned()
    }

    fn fires(&self) -> Vec<(u64, bool)> {
        let Some(signals) = self.0.world.get_resource::<Signals>() else {
            return Vec::new();
        };
        signals
            .since(0)
            .0
            .filter_map(|s| match s {
                Signal::Fire {
                    entity, burning, ..
                } => Some((entity.0, *burning)),
                _ => None,
            })
            .collect()
    }
}

/// Solution exacte d'une barre isolée de longueur `l`, un bout tenu à `hot`, l'autre isolé.
fn bar(x: f64, t: f64, l: f64, alpha: f64, cold: f64, hot: f64) -> f64 {
    let pi = std::f64::consts::PI;
    let sum: f64 = (0..200)
        .map(|n| {
            let k = (f64::from(n) + 0.5) * pi / l;
            2.0 / (k * l) * (k * x).sin() * (-alpha * k * k * t).exp()
        })
        .sum();
    hot + (cold - hot) * sum
}

#[test]
fn a_steel_bar_follows_the_heat_equation() {
    let mut scene = Scene::new();
    let bar_id = scene.block(1, "steel", [0.0, 5.0, 0.0], [1.0, 0.02, 0.02]);
    scene.heat(HeatRequest {
        id: Some(bar_id),
        celsius: Some(500.0),
        face: Some(se_ecs::Face::Left),
        insulated: true,
        ..HeatRequest::default()
    });
    let library = se_matter::Library::builtin().unwrap();
    let alpha = library.thermal("steel").unwrap().diffusivity();
    let mut passed = 0.0;
    for until in [120.0, 600.0, 2400.0] {
        scene.seconds(until - passed);
        passed = until;
        let state = describe_heat(&mut scene.0.world, Some(bar_id));
        let along = &state["objects"][0]["along"];
        let step = along["step_m"].as_f64().unwrap();
        for (i, t) in along["celsius"].as_array().unwrap().iter().enumerate() {
            let x = (i as f64 + 0.5) * step;
            let exact = bar(x, until, 1.0, alpha, 20.0, 500.0);
            let found = t.as_f64().unwrap();
            // 5 % de l'écart appliqué, et 5 % de la valeur là où la barre a vraiment chauffé.
            assert!(
                (found - exact).abs() < 0.05 * 480.0,
                "{x} m, {until} s : {found} / {exact}"
            );
            if exact > 60.0 {
                assert!(
                    (found / exact - 1.0).abs() < 0.05,
                    "{x} m, {until} s : {found} / {exact}"
                );
            }
        }
    }
}

#[test]
fn a_liter_of_water_boils_on_time_then_turns_to_steam() {
    let mut scene = Scene::new();
    let tank =
        json!({ "size": [0.1, 0.12, 0.1], "layers": [ { "liquid": "water", "volume": 0.001 } ] });
    scene.run(se_command::Command::CreateEntity {
        id: Some(EntityId(1)),
        components: [
            (
                "Transform3d".to_owned(),
                json!({ "translation": [0, 0, 0] }),
            ),
            ("LiquidTank".to_owned(), tank),
        ]
        .into_iter()
        .collect(),
        scene_order: None,
    });
    scene.heat(HeatRequest {
        id: Some(EntityId(1)),
        watts: Some(1000.0),
        insulated: true,
        ..HeatRequest::default()
    });
    // m c ΔT / P : 0,998 kg × 4184 × 80 / 1000.
    let expected = 0.998 * 4184.0 * 80.0 / 1000.0;
    let mut seconds = 0.0_f64;
    while scene.get(EntityId(1)).unwrap().temperature < 372.9 {
        scene.seconds(1.0);
        seconds += 1.0;
        assert!(seconds < 600.0);
    }
    println!("{seconds} s, calcul {expected:.0} s");
    assert!(
        (seconds / expected - 1.0).abs() < 0.05,
        "{seconds} / {expected}"
    );
    // Puis 1 kW évapore 0,44 g/s, sans dépasser 100 °C.
    scene.seconds(300.0);
    let heat = scene.get(EntityId(1)).unwrap();
    assert!((heat.temperature - 373.1).abs() < 0.5, "{heat:?}");
    assert!((heat.steam * 1000.0 - 0.443).abs() < 0.03, "{heat:?}");
}

/// Table en chêne, rideau en coton à 10 cm, mur en béton à 10 cm de l'autre côté.
fn room(scene: &mut Scene) -> [EntityId; 3] {
    [
        scene.block(
            1,
            "wood_oak_white_white",
            [0.0, 0.75, 0.0],
            [1.2, 0.03, 0.8],
        ),
        scene.block(2, "cotton_curtain", [0.7, 1.3, 0.0], [0.002, 2.2, 1.4]),
        scene.block(3, "concrete", [-0.8, 1.25, 0.0], [0.2, 2.5, 3.0]),
    ]
}

#[test]
fn fire_goes_from_the_table_to_the_curtain_but_not_to_concrete() {
    let mut scene = Scene::new();
    let [table, curtain, wall] = room(&mut scene);
    scene.heat(HeatRequest {
        id: Some(table),
        ignite: true,
        ..HeatRequest::default()
    });
    let mut log = Vec::new();
    for i in 0..120 {
        scene.seconds(10.0);
        let mut h = |id| {
            scene
                .get(id)
                .map(|h: Heat| (h.power / 1000.0, h.surface - 273.0, h.remaining))
        };
        log.push(format!(
            "{} s table {:?} rideau {:?} mur {:?}",
            (i + 1) * 10,
            h(table),
            h(curtain),
            h(wall)
        ));
    }
    println!("{}\n{:?}", log.join("\n"), scene.fires());
    let fires = scene.fires();
    assert!(
        fires.contains(&(1, true)) && fires.contains(&(2, true)),
        "{fires:?}"
    );
    assert!(!fires.iter().any(|f| f.0 == 3), "{fires:?}");
}

#[test]
fn water_puts_the_fire_out() {
    let mut scene = Scene::new();
    let [table, ..] = room(&mut scene);
    scene.heat(HeatRequest {
        id: Some(table),
        ignite: true,
        ..HeatRequest::default()
    });
    while scene.get(table).unwrap().power < 50_000.0 {
        scene.seconds(1.0);
        assert!(scene.0.tick_count() < 40_000);
    }
    let plan = spray_command(
        &mut scene.0.world,
        &SprayRequest {
            target: Some(table),
            liters_per_minute: Some(60.0),
            liters: Some(30.0),
            ..SprayRequest::default()
        },
    )
    .unwrap();
    scene.run(plan.command);
    scene.seconds(60.0);
    let heat = scene.get(table).unwrap();
    assert!(!heat.burning() && heat.remaining > 0.5, "{heat:?}");
    assert_eq!(scene.fires().iter().filter(|f| f.0 == 1).count(), 2);
}

#[test]
fn nothing_is_computed_once_everything_is_cold() {
    let mut scene = Scene::new();
    let id = scene.block(1, "copper", [0.0, 5.0, 0.0], [0.02, 0.02, 0.02]);
    scene.heat(HeatRequest {
        id: Some(id),
        start_celsius: Some(60.0),
        ..HeatRequest::default()
    });
    scene.seconds(2.0);
    assert!(scene.get(id).is_some());
    scene.seconds(7200.0);
    let e = find_entity(&mut scene.0.world, id).unwrap();
    assert!(scene.get(id).is_none() && scene.0.world.get::<HeatState>(e).is_none());
}

/// Coût d'un incendie entre de grands murs, découpés en centaines de faces.
#[test]
#[ignore = "mesure de vitesse, à lancer en release"]
fn cost_of_fires_between_walls() {
    let mut scene = Scene::new();
    for i in 0..12_u64 {
        let x = i as f32 * 8.0;
        for (k, z) in [-2.0, 2.0].into_iter().enumerate() {
            let id = 100 + i * 2 + k as u64;
            scene.block(id, "brick", [x, 1.3, z], [5.6, 2.6, 0.2]);
        }
        let id = scene.block(
            i + 1,
            "wood_oak_white_white",
            [x, 0.5, 0.0],
            [1.2, 0.6, 0.8],
        );
        scene.heat(HeatRequest {
            id: Some(id),
            ignite: true,
            ..HeatRequest::default()
        });
    }
    scene.seconds(120.0);
    let (mut total, mut worst) = (0.0, 0.0_f64);
    for _ in 0..200 {
        let start = std::time::Instant::now();
        scene.0.run_ticks(1);
        let ms = start.elapsed().as_secs_f64() * 1000.0;
        total += ms;
        worst = worst.max(ms);
    }
    println!(
        "12 feux entre 24 murs : {:.2} ms par tick, pire {worst:.2}",
        total / 200.0
    );
}

/// Coût d'un grand incendie : `cargo test --release -p se_heat --test criterion cost -- --ignored --nocapture`.
#[test]
#[ignore = "mesure de vitesse, à lancer en release"]
fn cost_of_a_large_fire() {
    for (total, lit) in [(1000, 0), (1000, 50), (1000, 1000)] {
        let mut scene = Scene::new();
        for i in 0..total {
            let at = [(i % 32) as f32 * 3.0, 0.5, (i / 32) as f32 * 3.0];
            let id = scene.block(i + 1, "wood_oak_white_white", at, [1.2, 0.03, 0.8]);
            if i < lit {
                scene.heat(HeatRequest {
                    id: Some(id),
                    ignite: true,
                    ..HeatRequest::default()
                });
            }
        }
        scene.seconds(60.0);
        let start = std::time::Instant::now();
        scene.seconds(20.0);
        let ms = start.elapsed().as_secs_f64() * 1000.0 / 400.0;
        let burning = scene.fires().iter().filter(|f| f.1).count();
        println!("{total} tables, {burning} en flammes : {ms:.2} ms par tick");
    }
}

#[test]
fn every_collision_shape_heats_with_its_own_mass_and_surface() {
    use se_heat::{Block, long_axis};
    use se_physics::{Collider3d, ColliderShape3d};
    let shape = |v: Value| -> Collider3d {
        Collider3d::new(serde_json::from_value::<ColliderShape3d>(v).unwrap())
    };
    let corners: Vec<[f32; 3]> = (0..8)
        .map(|i| [i & 1, i >> 1 & 1, i >> 2 & 1].map(|b| if b == 0 { -1.0 } else { 1.0 }))
        .map(|[x, y, z]: [f32; 3]| [x * 0.1, y * 0.5, z * 0.2])
        .collect();
    let bar = json!({ "box": { "half_extents": [0.1, 0.5, 0.2] } });
    let t = se_ecs::Transform3d::default();
    let of = |v: Value| Block::new(bevy_ecs::entity::Entity::PLACEHOLDER, &t, Some(&shape(v)));
    let expected = of(bar.clone());
    for same in [
        json!({ "convex": { "points": corners } }),
        json!({ "compound": { "parts": [{ "shape": bar }] } }),
    ] {
        let block = of(same.clone());
        assert!((block.half - expected.half).length() < 1e-3, "{block:?}");
        assert!((block.area_ratio - 1.0).abs() < 1e-3, "{block:?}");
        assert_eq!(long_axis(&t, Some(&shape(same))), 1);
    }
    // Tonneau : même volume et même surface que le vrai cylindre.
    let barrel = of(json!({ "cylinder": { "half_height": 0.4, "radius": 0.3 } }));
    let volume = 8.0 * barrel.half.element_product();
    assert!((volume - std::f32::consts::PI * 0.09 * 0.8).abs() < 1e-3);
    let [x, y, z] = barrel.half.to_array().map(f64::from);
    let area = 8.0 * (x * y + y * z + z * x) * barrel.area_ratio;
    assert!((area - std::f64::consts::TAU * 0.3 * 1.1).abs() < 1e-3);
}

#[test]
fn a_wall_shelters_a_fire_from_the_wind() {
    let mut s = Scene::new();
    se_wind::install_wind(&mut s.0);
    let world = &mut s.0.world;
    world.spawn(se_ecs::Environment {
        wind: [8.0, 0.0],
        ..se_ecs::Environment::default()
    });
    // Sol, puis un mur de 4 m de haut face au vent.
    s.block(1, "concrete", [0.0, -0.5, 0.0], [80.0, 1.0, 80.0]);
    s.block(2, "concrete", [0.0, 2.0, 0.0], [1.0, 4.0, 20.0]);
    s.seconds(3.0);
    let world = &mut s.0.world;
    let behind = se_heat::wind_at(world, Vec3::new(3.0, 0.3, 0.0))[0];
    let open = se_heat::wind_at(world, Vec3::new(3.0, 0.3, 30.0))[0];
    println!("derrière le mur {behind:.2} m/s, à découvert {open:.2} m/s");
    assert!(open > 3.0 && behind.abs() < open / 3.0);
}

fn pool(s: &mut Scene, liquid: &str, level: f32) -> EntityId {
    s.block(900, "concrete", [0.0, -0.5, 0.0], [20.0, 1.0, 20.0]);
    let components: std::collections::BTreeMap<String, Value> = [
        ("Transform3d", json!({ "translation": [0, 0, 0] })),
        (
            "LiquidFlow",
            json!({ "size": [8, 8], "cell": 0.25, "liquid": liquid,
                "edges": ["wall", "wall", "wall", "wall"],
                "pools": [{ "level": level, "min": [-4, -4], "max": [4, 4] }] }),
        ),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v))
    .collect();
    s.run(se_command::Command::CreateEntity {
        id: Some(EntityId(901)),
        components,
        scene_order: None,
    });
    EntityId(901)
}

/// Phase 161 : une coulée de lave enflamme le bois qu'elle touche et celui qu'elle éclaire, sans
/// que personne n'ait mis le feu ; derrière un mur ou au loin, rien ne brûle.
#[test]
fn lava_burns_what_it_reaches() {
    let mut s = Scene::new();
    pool(&mut s, "lava", 0.3);
    let dipped = s.block(1, "wood_oak_white_white", [0.0, 0.5, 0.0], [0.4, 1.0, 0.4]);
    let beside = s.block(2, "wood_oak_white_white", [4.6, 0.7, 0.0], [0.2, 1.0, 0.6]);
    s.block(3, "concrete", [0.0, 1.0, 4.3], [8.0, 2.0, 0.2]);
    let hidden = s.block(4, "wood_oak_white_white", [0.0, 0.5, 5.0], [0.4, 0.8, 0.2]);
    let away = s.block(5, "wood_oak_white_white", [9.5, 0.5, 0.0], [0.4, 0.8, 0.4]);
    let steel = s.block(6, "steel", [-2.0, 0.1, 0.0], [0.1, 0.1, 0.1]);
    // Une bûche contre une braise prend en quelques minutes, pas d'un coup.
    s.seconds(300.0);
    let fires: Vec<u64> = s.fires().iter().filter(|f| f.1).map(|f| f.0).collect();
    println!(
        "en feu : {fires:?} ; acier {:?}",
        s.get(steel).map(|h| h.temperature)
    );
    println!(
        "à côté {:?} ; au loin {:?}",
        s.get(beside).map(|h| h.surface),
        s.get(away).map(|h| h.surface)
    );
    assert!(fires.contains(&dipped.0), "le poteau dans la lave brûle");
    assert!(
        !fires.contains(&hidden.0) && !fires.contains(&away.0),
        "{fires:?}"
    );
    assert!(
        s.get(beside).unwrap().surface > 100.0,
        "la lave rayonne à côté"
    );
    s.seconds(300.0);
    let hot = s.get(steel).unwrap().temperature;
    assert!(hot > 900.0, "l'acier prend la chaleur de la lave : {hot} K");
}

/// Phase 161 : une crue éteint un décor en feu, et la glace qui fond la grossit.
#[test]
fn a_flood_puts_fires_out_and_takes_melted_ice() {
    let mut s = Scene::new();
    let flood = pool(&mut s, "water", 1.0);
    let volume = |s: &mut Scene| {
        let e = find_entity(&mut s.0.world, flood).unwrap();
        s.0.world
            .get::<se_liquid::FlowField>(e)
            .unwrap()
            .grid()
            .volume()
    };
    let beam = s.block(1, "wood_oak_white_white", [0.0, 0.3, 0.0], [0.5, 0.2, 0.2]);
    let dry = s.block(2, "wood_oak_white_white", [6.0, 0.3, 0.0], [0.5, 0.2, 0.2]);
    s.seconds(1.0);
    let before = volume(&mut s);
    for id in [beam, dry] {
        s.heat(HeatRequest {
            id: Some(id),
            ignite: true,
            ..HeatRequest::default()
        });
    }
    s.seconds(100.0);
    assert!(s.get(dry).unwrap().burning());
    assert!(
        !s.get(beam).is_some_and(|h| h.burning()),
        "sous l'eau, rien ne brûle"
    );
    let ice = s.block(3, "ice", [2.0, 1.0, 0.0], [0.1, 0.1, 0.1]);
    s.heat(HeatRequest {
        id: Some(ice),
        watts: Some(20_000.0),
        ..HeatRequest::default()
    });
    s.seconds(60.0);
    let gained = volume(&mut s) - before;
    assert!(
        (gained - 0.000_917).abs() < 0.000_05,
        "0,92 litre attendu : {gained}"
    );
}

#[test]
fn a_shower_only_puts_out_the_fires_under_it() {
    use se_ecs::{CloudCover, Environment, LivingSky, WeatherSystem, WeatherSystemKind};
    let mut s = Scene::new();
    let mut sky = LivingSky {
        cover: Some(CloudCover {
            cumulus: 0.0,
            stratus: 0.0,
            cirrus: 0.0,
            rain: 0.0,
        }),
        ..LivingSky::default()
    };
    sky.add(WeatherSystem {
        velocity: Some([0.0, 0.0]),
        life: 0.0,
        rain: 0.0,
        ..WeatherSystem::of_kind(WeatherSystemKind::Shower, [0.0, 0.0])
    });
    sky.clock += 1200.0;
    s.0.world.spawn((Environment::default(), sky));
    // Même planche en feu sous l'averse et dix kilomètres plus loin, au sec.
    for (id, x) in [(1, 0.0), (2, 10_000.0)] {
        let plank = s.block(id, "oak", [x, 0.0, 0.0], [1.0, 0.03, 1.0]);
        s.heat(HeatRequest {
            id: Some(plank),
            ignite: true,
            ..HeatRequest::default()
        });
    }
    // Rien ne tombe encore : les deux brûlent.
    s.seconds(480.0);
    for id in [1, 2] {
        assert!(s.get(EntityId(id)).unwrap().power > 1.0e5);
    }
    let mut skies = s.0.world.query::<&mut LivingSky>();
    for mut sky in skies.iter_mut(&mut s.0.world) {
        sky.systems[0].rain = 100.0;
    }
    let out = |s: &Scene, id: u64| s.fires().contains(&(id, false));
    let mut waited = 0;
    while !out(&s, 1) && waited < 400 {
        s.seconds(5.0);
        waited += 5;
    }
    let dry = s.get(EntityId(2)).unwrap();
    println!(
        "averse : éteint en {waited} s ; au sec : {:.0} W",
        dry.power
    );
    assert!(out(&s, 1), "l'averse n'éteint pas le feu");
    assert!(dry.burning() && !out(&s, 2), "{dry:?}");
}

#[test]
fn a_reloaded_fire_stays_behind_its_wall_and_foam_stays_on() {
    let mut s = Scene::new();
    // Un feu, un mur de béton, une planche à l'abri derrière lui.
    let fire = s.block(1, "oak", [0.0, 0.0, 0.0], [1.0, 0.03, 1.0]);
    s.block(2, "concrete", [1.5, 2.0, 0.0], [0.3, 8.0, 12.0]);
    let hidden = s.block(3, "oak", [2.2, 0.5, 0.0], [0.05, 1.0, 1.0]);
    // Une autre, devant, couverte de mousse.
    let foamed = s.block(4, "oak", [-1.5, 0.5, 0.0], [0.05, 1.0, 1.0]);
    s.heat(HeatRequest {
        id: Some(fire),
        ignite: true,
        ..HeatRequest::default()
    });
    while s.get(fire).unwrap().power < 1.0e5 {
        s.seconds(1.0);
        assert!(s.0.tick_count() < 40_000);
    }
    assert!(s.get(hidden).is_none(), "le mur ne protège pas");
    let plan = spray_command(
        &mut s.0.world,
        &SprayRequest {
            target: Some(foamed),
            agent: Some(se_ecs::SprayAgent::Foam),
            liters_per_minute: Some(200.0),
            liters: Some(5.0),
            ..SprayRequest::default()
        },
    )
    .unwrap();
    s.run(plan.command);
    s.seconds(3.0);
    let foam = |s: &mut Scene| {
        let e = find_entity(&mut s.0.world, foamed).unwrap();
        let state = s.0.world.get::<HeatState>(e);
        state.map_or(0.0, |h| h.foam.iter().copied().fold(0.0, f64::max))
    };
    assert!(foam(&mut s) > 60.0);

    let mut copy = Scene::new();
    for id in 1..=4 {
        let e = find_entity(&mut s.0.world, EntityId(id)).unwrap();
        let components = s.0.registry.serialize_entity(&s.0.world, e).unwrap();
        copy.run(se_command::Command::CreateEntity {
            id: Some(EntityId(id)),
            components,
            scene_order: None,
        });
    }
    for _ in 0..20 {
        copy.0.tick();
        assert!(copy.get(hidden).is_none(), "chauffé à travers le mur");
    }
    assert!(copy.get(fire).unwrap().burning());
    assert!(foam(&mut copy) > 50.0, "la mousse a disparu");
}

/// Changer la matière d'un objet chaud garde sa température ; la lui retirer éteint son feu.
#[test]
fn a_warm_object_keeps_its_temperature_when_its_matter_changes() {
    let mut scene = Scene::new();
    let id = scene.block(1, "wood_oak_white_white", [0.0, 1.0, 0.0], [0.2; 3]);
    scene.heat(HeatRequest {
        id: Some(id),
        start_celsius: Some(80.0),
        ..HeatRequest::default()
    });
    scene.seconds(1.0);
    let warm = scene.get(id).unwrap().temperature;
    let set = |scene: &mut Scene, material: Option<&str>| {
        let e = find_entity(&mut scene.0.world, id).unwrap();
        let mut entity = scene.0.world.entity_mut(e);
        match material {
            Some(m) => entity.insert(se_ecs::RealMaterial {
                material: m.to_owned(),
                ..entity.get::<se_ecs::RealMaterial>().unwrap().clone()
            }),
            None => entity.remove::<se_ecs::RealMaterial>(),
        };
    };
    set(&mut scene, Some("steel"));
    scene.seconds(1.0);
    let after = scene.get(id).unwrap();
    assert!(
        (after.temperature - warm).abs() < 5.0,
        "{warm} → {}",
        after.temperature
    );
    set(&mut scene, Some("wood_oak_white_white"));
    scene.heat(HeatRequest {
        id: Some(id),
        ignite: true,
        ..HeatRequest::default()
    });
    scene.seconds(60.0);
    assert!(scene.get(id).unwrap().burning());
    set(&mut scene, None);
    scene.seconds(0.1);
    assert!(scene.get(id).is_none(), "le feu brûle sans matière");
}

/// Une source s'éteint seule au bout de `seconds` : un script qui l'arrête ensuite continue.
#[test]
fn stopping_a_source_that_is_already_out_is_not_an_error() {
    let mut scene = Scene::new();
    let id = scene.block(1, "acier", [0.0, 1.0, 0.0], [0.2; 3]);
    let stop = HeatRequest {
        id: Some(id),
        stop: true,
        ..HeatRequest::default()
    };
    scene.heat(HeatRequest {
        id: Some(id),
        watts: Some(100.0),
        ..HeatRequest::default()
    });
    scene.heat(stop.clone());
    scene.heat(stop.clone());
    let plan = heat_command(&mut scene.0.world, &stop).unwrap();
    assert!(
        plan.summary.contains("déjà sans source"),
        "{}",
        plan.summary
    );
}
