//! Phase 197 : une rivière née du relief coule, déborde, déplace ses bancs, puis se tait.
#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use glam::{Vec2, Vec3};
use se_core::Engine;
use se_ecs::entity::Entity;
use se_ecs::{FlowEdge, LiquidFlow, LiquidSource, LiquidSurge, Transform3d};
use se_liquid::{FlowField, install_liquids};
use se_physics::Physics3dConfig;
use se_terrain::{Terrain, TerrainComponent, TerrainWear, install_terrain_solids};

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("se_riviere_{name}_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn world(dir: &Folder, terrain: &Terrain) -> (Engine, Entity) {
    terrain.save(&dir.0.join("t.seterrain")).unwrap();
    let mut engine = Engine::new(20.0).unwrap();
    se_physics::register_physics3d_components(&mut engine.registry).unwrap();
    install_terrain_solids(&mut engine, dir.0.clone()).unwrap();
    install_liquids(&mut engine);
    se_physics::add_physics3d_systems(&mut engine, Physics3dConfig::default());
    let land = TerrainComponent {
        path: "t.seterrain".to_owned(),
        chunk_size: 64.0,
        lod: 0,
    };
    let entity = engine.world.spawn(land).id();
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
}

/// Premier point de la rivière calculé en jeu.
fn head(terrain: &Terrain) -> usize {
    let beds = terrain.splines.iter().filter_map(|s| s.bed.as_ref());
    beds.filter(|b| b.role == se_terrain::river::net::Role::Main)
        .find_map(|b| b.live_from)
        .unwrap() as usize
        + 1
}

/// Pays d'une phrase, sa rivière calculée en jeu, avec sa source.
fn country(dir: &Folder) -> (Engine, Entity, Entity, Entity, Terrain) {
    let mut recipe =
        se_terrain::recipe_from_text("une rivière qui descend de la montagne à la mer").recipe;
    recipe.seed = 3;
    let mut terrain = recipe.generate().unwrap();
    let (live, _) = terrain.make_live(2.0).unwrap();
    let (min, max) = (Vec2::from(live.min), Vec2::from(live.max));
    let (mut engine, land) = world(dir, &terrain);
    let mut flow = LiquidFlow::new((max - min).to_array(), 2.0);
    flow.river = true;
    flow.roughness = 0.04;
    flow.erosion = 1.0;
    flow.edges = [FlowEdge::Level(0.0); 4];
    let middle = (min + max) * 0.5;
    let flow = engine
        .world
        .spawn((
            flow,
            Transform3d::at(Vec3::new(middle.x, 0.0, middle.y).into()),
        ))
        .id();
    let main = terrain.rivers().unwrap().main().clone();
    let head = main.line[head(&terrain)];
    let mut source = LiquidSource::new(main.flow * 0.2);
    source.radius = 3.0;
    let source = engine
        .world
        .spawn((
            source,
            Transform3d::at(Vec3::new(head.x, 0.0, head.y).into()),
        ))
        .id();
    (engine, land, flow, source, terrain)
}

#[test]
fn a_river_settles_then_floods_then_settles_again() {
    let dir = Folder::new("crue");
    let (mut engine, land, flow, source, terrain) = country(&dir);
    let main = terrain.rivers().unwrap().main().clone();
    let from = head(&terrain);
    let wet = |engine: &Engine| {
        let field = engine.world.get::<FlowField>(flow).unwrap();
        let all = &main.line[from..];
        let wet = all.iter().filter(|p| {
            field
                .sample(Vec3::new(p.x, 0.0, p.y))
                .is_some_and(|s| s.depth() > 0.1)
        });
        (
            wet.count() as f32 / all.len() as f32,
            field.grid().volume(),
            field.is_steady(),
        )
    };
    let mut steady_at = None;
    for minute in 0..20 {
        let start = std::time::Instant::now();
        run(&mut engine, 20.0);
        let (share, volume, steady) = wet(&engine);
        println!(
            "{} s : {:.0} % du lit en eau, {volume:.0} m³, figée {steady}, {:?}/tick",
            (minute + 1) * 20,
            share * 100.0,
            start.elapsed() / 400
        );
        if steady {
            steady_at = Some(volume);
            break;
        }
    }
    let (share, ..) = wet(&engine);
    assert!(share > 0.95, "{share}");
    assert!(steady_at.is_some(), "la rivière ne se calme pas");
    let near = main.line[from + 12];
    let depth = |engine: &Engine| {
        let field = engine.world.get::<FlowField>(flow).unwrap();
        field
            .sample(Vec3::new(near.x, 0.0, near.y))
            .unwrap()
            .depth()
    };
    let quiet = depth(&engine);
    let start = std::time::Instant::now();
    run(&mut engine, 10.0);
    println!("figée : {:?} par tick", start.elapsed() / 200);
    let field = engine.world.get::<FlowField>(flow).unwrap();
    assert_eq!(field.grid().substeps(), 0);

    let mut surge = LiquidSurge::new(main.flow * 2.0);
    (surge.rise, surge.hold, surge.fall) = (10.0, 80.0, 20.0);
    engine.world.entity_mut(source).insert(surge);
    engine.world.get_mut::<LiquidFlow>(flow).unwrap().erosion = 60.0;
    let start = std::time::Instant::now();
    run(&mut engine, 80.0);
    println!("crue : {:?} par tick", start.elapsed() / 1600);
    let high = depth(&engine);
    println!(
        "profondeur {quiet} puis {high}, {:?} {:?} lit {}",
        engine.world.get::<LiquidSurge>(source),
        engine.world.get::<LiquidSource>(source),
        engine.world.get::<FlowField>(flow).unwrap().is_steady()
    );
    for k in from..from + 40 {
        let p = main.line[k];
        print!(
            "{:.2} ",
            engine
                .world
                .get::<FlowField>(flow)
                .unwrap()
                .sample(Vec3::new(p.x, 0.0, p.y))
                .unwrap()
                .depth()
        );
    }
    assert!(
        high > quiet * 1.5 && !wet(&engine).2,
        "{high} contre {quiet}"
    );
    let wear = engine
        .world
        .get::<TerrainWear>(land)
        .expect("berges intactes");
    let silt = engine.world.get::<FlowField>(flow).unwrap().silt();
    let lost = (wear.balance() + silt.afloat + silt.settling + silt.gone) / wear.dug();
    println!(
        "creusé {:.0} m³, extrêmes {:?}, {silt:?}, perdu {lost:.5}",
        wear.dug(),
        wear.extremes()
    );
    assert!(wear.dug() > 20.0 && lost.abs() < 0.01, "{lost}");
    run(&mut engine, 30.0);
    assert!(
        engine.world.get::<LiquidSurge>(source).is_none(),
        "crue finie"
    );
}

#[test]
#[ignore = "diagnostic"]
fn diag() {
    let dir = Folder::new("diag");
    let (mut engine, _, flow, source, terrain) = country(&dir);
    if std::env::var("SEC").is_ok() {
        engine.world.get_mut::<LiquidFlow>(flow).unwrap().erosion = 0.0;
    }
    let main = terrain.rivers().unwrap().main().clone();
    let at = engine.world.get::<Transform3d>(source).unwrap().translation;
    println!("source {at:?} débit {} live {:?}", main.flow, terrain.live);
    run(&mut engine, 60.0);
    let mut old = engine.world.get::<FlowField>(flow).unwrap().grid().clone();
    for _ in 0..5 {
        run(&mut engine, 20.0);
        let field = engine.world.get::<FlowField>(flow).unwrap();
        let g = field.grid();
        let [w, h] = g.size();
        let mut worst = Vec::new();
        for z in 0..h {
            for x in 0..w {
                let d = g.depth(x, z) - old.depth(x, z);
                worst.push((d.abs(), x, z, d, g.depth(x, z), g.bed(x, z)));
            }
        }
        worst.sort_by(|a, b| b.0.total_cmp(&a.0));
        let count = |m: f32| worst.iter().filter(|w| w.0 > m).count();
        println!(
            "{w}x{h} vol {} >1mm {} >4mm {} >2cm {} {:?}",
            g.volume(),
            count(0.001),
            count(0.004),
            count(0.02),
            &worst[..6]
        );
        println!("silt {:?}", field.silt());
        old = g.clone();
    }
    let field = engine.world.get::<FlowField>(flow).unwrap();
    for (k, p) in main.line.iter().enumerate() {
        let s = field.sample(Vec3::new(p.x, 0.0, p.y));
        let d = s.map(|s| s.depth());
        if main.levels[k] < 14.0 && d.is_none_or(|d| d <= 0.1) {
            println!(
                "sec {k}/{} {p:?} niveau {} {d:?}",
                main.line.len(),
                main.levels[k]
            );
        }
    }
}

/// Dans un virage, l'eau creuse l'extérieur et bâtit un banc à l'intérieur : on part d'un fond
/// plat, et la pente en travers se fait toute seule.
#[test]
fn a_bend_digs_outside_and_builds_a_bar_inside() {
    use std::f32::consts::TAU;
    let dir = Folder::new("virage");
    let (long, swing) = (120.0, 16.0);
    let middle = move |x: f32| swing * (TAU * x / long).cos();
    // Distance au milieu du lit, en travers.
    let aside = move |p: Vec2| {
        let lean = -swing * TAU / long * (TAU * p.x / long).sin();
        (p.y - middle(p.x)) / lean.hypot(1.0)
    };
    let mut terrain = Terrain::flat("virage", Vec2::new(260.0, 90.0), 1.0, 0.0).unwrap();
    for j in 0..terrain.heights.rows() {
        for i in 0..terrain.heights.cols() {
            let at = terrain.heights.sample_pos(i, j);
            let bank = ((aside(at).abs() - 6.0) * 0.5).clamp(0.0, 2.5);
            terrain.heights.set(i, j, -0.0015 * at.x + bank);
        }
    }
    let (mut engine, land) = world(&dir, &terrain);
    let mut flow = LiquidFlow::new([240.0, 80.0], 1.0);
    flow.soil = Some("sand".to_owned());
    flow.erosion = 20.0;
    // La source est tout près du bord d'amont : l'eau ne doit pas repartir par là.
    flow.edges = [
        FlowEdge::Wall,
        FlowEdge::Open,
        FlowEdge::Wall,
        FlowEdge::Wall,
    ];
    flow.river = true;
    let flow = engine.world.spawn((flow, Transform3d::default())).id();
    let mut source = LiquidSource::new(14.0);
    source.radius = 5.0;
    let at = Vec3::new(-112.0, 0.0, middle(-112.0));
    engine.world.spawn((source, Transform3d::at(at.into())));
    run(&mut engine, 420.0);
    let wear = engine.world.get::<TerrainWear>(land).unwrap();
    // Aux deux virages du milieu, de part et d'autre du sommet et un peu en aval.
    let (mut inside, mut outside, mut count) = (0.0, 0.0, 0.0);
    for (top, side) in [(-60.0, -1.0), (0.0, 1.0), (60.0, -1.0)] {
        for dx in -15..=25 {
            let x = top + dx as f32;
            for off in 2..=5 {
                let shift = side * off as f32;
                outside += wear.at(x, middle(x) + shift);
                inside += wear.at(x, middle(x) - shift);
                count += 1.0;
            }
        }
    }
    let field = engine.world.get::<FlowField>(flow).unwrap();
    let here = field.sample(Vec3::new(0.0, 0.0, middle(0.0))).unwrap();
    println!(
        "extérieur {:.3} m, intérieur {:.3} m, eau {:.2} m, {:?} m/s",
        outside / count,
        inside / count,
        here.depth(),
        here.velocity
    );
    for z in -8..=8 {
        print!("{:.2} ", wear.at(5.0, middle(5.0) + z as f32));
    }
    println!();
    assert!(outside < inside - 0.1 * count, "{outside} {inside}");
    let silt = field.silt();
    let lost = (wear.balance() + silt.afloat + silt.settling + silt.gone) / wear.dug();
    assert!(lost.abs() < 0.01, "{lost}");
}
