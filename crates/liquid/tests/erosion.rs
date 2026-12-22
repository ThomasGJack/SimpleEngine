//! Phase 161 : l'eau creuse et dépose le terrain (phases 26 et 83).
#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use bevy_ecs::entity::Entity;
use glam::{Vec2, Vec3};
use se_core::Engine;
use se_ecs::{FlowEdge, FlowPool, LiquidFlow, LiquidSource, Transform3d};
use se_liquid::{FlowField, Flowing, SOILS, Soil, carrying, install_liquids};
use se_physics::Physics3dConfig;
use se_terrain::{
    Relief, Terrain, TerrainComponent, TerrainSolids, TerrainWear, install_terrain_solids,
};

fn soil(name: &str) -> Soil {
    *SOILS.iter().find(|s| s.name == name).unwrap()
}

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("se_erosion_{name}_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Monde avec un terrain de `size` mètres, un point par mètre, de hauteur `shape`.
fn land(dir: &Folder, size: Vec2, shape: impl Fn(Vec2) -> f32) -> (Engine, Entity) {
    let mut terrain = Terrain::flat("terre", size, 1.0, 0.0).unwrap();
    for j in 0..terrain.heights.rows() {
        for i in 0..terrain.heights.cols() {
            let at = terrain.heights.sample_pos(i, j);
            terrain.heights.set(i, j, shape(at));
        }
    }
    terrain.save(&dir.0.join("terre.seterrain")).unwrap();
    world(dir, "terre.seterrain")
}

fn world(dir: &Folder, path: &str) -> (Engine, Entity) {
    let mut engine = Engine::new(20.0).unwrap();
    se_physics::register_physics3d_components(&mut engine.registry).unwrap();
    install_terrain_solids(&mut engine, dir.0.clone()).unwrap();
    install_liquids(&mut engine);
    se_physics::add_physics3d_systems(&mut engine, Physics3dConfig::default());
    let terrain = TerrainComponent {
        path: path.to_owned(),
        chunk_size: 64.0,
        lod: 0,
    };
    let entity = engine.world.spawn(terrain).id();
    (engine, entity)
}

fn run(engine: &mut Engine, seconds: f32) {
    for _ in 0..(seconds * 20.0) as u32 {
        engine.tick();
    }
    let faults = engine.take_new_faults();
    assert!(faults.is_empty(), "{faults:?}");
    let report = engine.world.resource::<se_liquid::LiquidReport>();
    assert!(report.problems.is_empty(), "{:?}", report.problems);
    assert!(engine.world.resource::<TerrainSolids>().errors().is_empty());
}

fn wear(engine: &Engine, land: Entity) -> TerrainWear {
    (engine.world.get::<TerrainWear>(land).cloned()).unwrap_or_default()
}

/// Ce que l'eau porte ou a emporté, plus ce qui a changé au sol : zéro, rapporté au creusé.
fn lost(engine: &Engine, land: Entity, flow: Entity) -> f64 {
    let wear = wear(engine, land);
    let silt = engine.world.get::<FlowField>(flow).unwrap().silt();
    let (afloat, gone) = (silt.afloat + silt.settling, silt.gone);
    println!(
        "creusé {:.3} m³, posé {:.3}, dans l'eau {afloat:.4}, sorti {gone:.3}, extrêmes {:?}",
        wear.dug(),
        wear.balance() + wear.dug(),
        wear.extremes()
    );
    (wear.balance() + afloat + gone) / wear.dug().max(1e-9)
}

/// Torrent sur une pente, bordé de talus.
fn torrent(size: [f32; 2]) -> LiquidFlow {
    let mut flow = LiquidFlow::new(size, 1.0);
    flow.erosion = 1.0;
    flow.edges = [
        FlowEdge::Wall,
        FlowEdge::Open,
        FlowEdge::Wall,
        FlowEdge::Wall,
    ];
    flow
}

#[test]
fn grains_move_and_fall_like_the_measured_ones() {
    let flat = Flowing {
        roughness: 0.018,
        ..Flowing::WATER
    };
    let grain = |size: f32| Soil {
        grain: size,
        ..soil("sand")
    };
    // Vitesses de chute du quartz dans l'eau à 20 °C (Ferguson et Church).
    for (size, low, high) in [(1e-4, 0.006, 0.010), (3e-4, 0.03, 0.05), (1e-3, 0.10, 0.17)] {
        let fall = carrying(&flat, &grain(size), 1.0, 0.1).fall;
        println!("grain {} mm : {fall:.4} m/s", size * 1e3);
        assert!((low..high).contains(&fall), "{size} : {fall}");
    }
    // Vitesses où les grains partent sous un mètre d'eau (diagramme de Hjulström).
    let starts = |size: f32, roughness: f32| {
        let bed = Flowing { roughness, ..flat };
        (1..600)
            .map(|i| i as f32 / 100.0)
            .find(|v| carrying(&bed, &grain(size), 1.0, *v).share > 0.0)
            .unwrap()
    };
    let (sand, gravel) = (starts(3e-4, 0.018), starts(0.02, 0.025));
    println!("sable fin {sand} m/s, gravier de 2 cm {gravel} m/s");
    assert!((0.2..0.45).contains(&sand), "{sand}");
    assert!((1.2..2.5).contains(&gravel), "{gravel}");
    // Rivière de sable de 3 m à 1,5 m/s : quelques centaines de grammes par mètre cube.
    let river = Flowing {
        roughness: 0.025,
        ..flat
    };
    let grams = carrying(&river, &grain(3e-4), 3.0, 1.5).share * 2650.0 * 1000.0;
    println!("rivière : {grams:.0} g/m³");
    assert!((150.0..2000.0).contains(&grams), "{grams}");
}

/// Un torrent creuse le sable, presque pas l'argile, pas du tout la roche. Rien ne se perd.
#[test]
fn a_torrent_digs_sand_and_spares_rock() {
    let mut dug = Vec::new();
    for name in ["sand", "clay", "rock"] {
        let dir = Folder::new(name);
        let shape = |p: Vec2| -0.03 * p.x + if p.y.abs() > 4.0 { 2.0 } else { 0.0 };
        let (mut engine, land) = land(&dir, Vec2::new(80.0, 24.0), shape);
        let mut flow = torrent([78.0, 22.0]);
        flow.soil = Some(name.to_owned());
        let flow = (engine.world)
            .spawn((flow, Transform3d::from_xyz(0.0, -2.0, 0.0)))
            .id();
        let source = LiquidSource {
            radius: 3.0,
            ..LiquidSource::new(4.0)
        };
        engine
            .world
            .spawn((source, Transform3d::from_xyz(-34.0, 1.0, 0.0)));
        run(&mut engine, 120.0);
        let lost = lost(&engine, land, flow);
        let field = engine.world.get::<FlowField>(flow).unwrap();
        let sample = field.sample(Vec3::new(0.0, 0.0, 0.0)).unwrap();
        println!(
            "{name} : {:.2} m d'eau à {:.2} m/s, perte {lost:.2e}",
            sample.depth(),
            sample.velocity.length()
        );
        assert!(field.grid().drift().abs() < 1e-9);
        if name == "rock" {
            assert!(wear(&engine, land).is_empty());
        } else {
            assert!(lost.abs() < 1e-3, "{name} : {lost}");
        }
        dug.push(wear(&engine, land).dug());
        // Le sol solide suit : un rayon tombe sur le lit creusé.
        let solids = engine.world.resource::<TerrainSolids>();
        let bed = solids.ground_below(0.0, 10.0, 0.0).unwrap();
        assert!((bed - sample.bed).abs() < 0.05, "{bed} {}", sample.bed);
    }
    assert!(dug[0] > 5.0 && dug[0] > 5.0 * dug[1], "{dug:?}");
}

/// Un lac passe par-dessus une digue de sable : la brèche se creuse et le lac se vide. En roche,
/// la digue tient.
#[test]
fn an_overtopped_sand_dam_breaches() {
    let mut left = Vec::new();
    for name in ["sand", "rock"] {
        let dir = Folder::new(&format!("digue_{name}"));
        // Digue de 3 m à pentes douces, une encoche de 40 cm au milieu.
        let shape = |p: Vec2| {
            let notch = if p.y.abs() < 2.0 { 0.4 } else { 0.0 };
            (3.0 - notch - ((p.x.abs() - 1.5).max(0.0)) * 0.4).max(0.0)
        };
        let (mut engine, land) = land(&dir, Vec2::new(90.0, 40.0), shape);
        let mut flow = torrent([88.0, 38.0]);
        flow.soil = Some(name.to_owned());
        flow.pools = vec![FlowPool {
            level: 2.85,
            min: [-44.0, -19.0],
            max: [0.0, 19.0],
        }];
        let flow = engine.world.spawn((flow, Transform3d::default())).id();
        run(&mut engine, 1.0);
        let volume = |e: &Engine| {
            let field = e.world.get::<FlowField>(flow).unwrap();
            let grid = field.grid();
            (0..38)
                .flat_map(|z| (0..36).map(move |x| (x, z)))
                .map(|(x, z)| f64::from(grid.depth(x, z)))
                .sum::<f64>()
        };
        let start = volume(&engine);
        let mut half = None;
        for i in 1..=24 {
            run(&mut engine, 30.0);
            if half.is_none() && volume(&engine) < start / 2.0 {
                half = Some(i as f32 * 30.0);
            }
            println!("{name} : lac {:.0} m³ sur {start:.0}", volume(&engine));
        }
        if name == "sand" {
            // Durée de formation d'une brèche, tirée de vraies ruptures (Froehlich, 2008).
            let measured = 63.2 * (start as f32 / (9.81 * 2.85 * 2.85)).sqrt();
            let half = half.unwrap();
            println!("à moitié vide en {half} s, brèche mesurée : {measured:.0} s");
            assert!((0.4..2.5).contains(&(half / measured)), "{half} {measured}");
            let lost = lost(&engine, land, flow);
            assert!(lost.abs() < 1e-3, "{lost}");
        }
        left.push(volume(&engine) / start);
    }
    println!("reste {left:?}");
    assert!(left[0] < 0.6 && left[1] > 0.85, "{left:?}");
}

/// Relief volumique (phase 83), sauvegarde, puis calme : les grains retombent, l'eau s'éclaircit.
#[test]
fn a_relief_wears_and_the_water_clears_again() {
    let dir = Folder::new("relief");
    let relief = Relief::flat(
        "terre",
        Vec3::new(-24.0, -8.0, -24.0),
        Vec3::new(24.0, 8.0, 24.0),
        1.0,
        16,
        0.0,
    )
    .unwrap();
    relief.save(&dir.0.join("terre.serelief")).unwrap();
    let (mut engine, land) = world(&dir, "terre.serelief");
    let mut flow = LiquidFlow::new([40.0, 40.0], 1.0);
    flow.edges = [FlowEdge::Wall; 4];
    flow.erosion = 1.0;
    // Herbes et cailloux : le va-et-vient s'éteint plus vite.
    flow.roughness = 0.1;
    flow.soil = Some("sand".to_owned());
    flow.pools = vec![FlowPool {
        level: 3.0,
        min: [-20.0, -20.0],
        max: [-10.0, 20.0],
    }];
    let flow = engine.world.spawn((flow, Transform3d::default())).id();
    run(&mut engine, 5.0);
    assert!(lost(&engine, land, flow).abs() < 1e-3);
    // La partie est enregistrée en pleine crue, puis reprise.
    let field = engine.world.get::<FlowField>(flow).unwrap();
    let text = serde_json::to_string(field).unwrap();
    let field: FlowField = serde_json::from_str(&text).unwrap();
    engine.world.entity_mut(flow).insert(field);
    run(&mut engine, 600.0);
    let lost = lost(&engine, land, flow);
    assert!(lost.abs() < 1e-3, "{lost}");
    let field = engine.world.get::<FlowField>(flow).unwrap();
    assert!(field.silt().afloat < 1e-6, "les grains sont retombés");
    assert_eq!(
        field.silt().settling,
        0.0,
        "tout est reporté sur le terrain"
    );
    let solids = engine.world.resource::<TerrainSolids>();
    let wear = wear(&engine, land);
    let ground = solids.ground_below(-9.0, 5.0, 0.0).unwrap();
    assert!((ground - wear.at(-9.0, 0.0)).abs() < 0.05, "{ground}");
}
