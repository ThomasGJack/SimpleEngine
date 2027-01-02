//! Phase 185 : la finesse d'un liquide versé suit ce qu'on en voit, et un liquide posé ne coûte rien.
#![allow(clippy::unwrap_used)]

use glam::Vec3;
use se_core::Engine;
use se_detail::Eye;
use se_ecs::entity::Entity;

use se_ecs::{EntityId, FlowEdge, FlowPool, LiquidFlow, LiquidSource, Transform3d};
use se_liquid::{FlowField, LiquidDetail, LiquidDrops, LiquidEye, install_liquids};
use se_physics::{
    BodyKind, Collider3d, ColliderShape3d, Physics3dConfig, RigidBody3d, ShapePart3d,
    add_physics3d_systems, register_physics3d_components,
};

fn engine(cells: usize) -> Engine {
    engine_at(20.0, cells)
}

fn engine_at(rate: f64, cells: usize) -> Engine {
    let mut engine = Engine::new(rate).unwrap();
    register_physics3d_components(&mut engine.registry).unwrap();
    install_liquids(&mut engine);
    add_physics3d_systems(&mut engine, Physics3dConfig::default());
    engine
        .world
        .insert_resource(LiquidDetail::Full { cells, live: false });
    engine
}

fn at(place: Vec3) -> Transform3d {
    Transform3d {
        translation: place,
        ..Transform3d::default()
    }
}

/// Un bac carré de 8 cm, et `volume` m³ de liquide lâchés juste au-dessus du fond.
fn poured(engine: &mut Engine, id: u64, liquid: &str, place: Vec3, volume: f64) -> Entity {
    let side = |x: f32, z: f32| ShapePart3d {
        shape: ColliderShape3d::Box {
            half_extents: if x == 0.0 {
                Vec3::new(0.06, 0.02, 0.01)
            } else {
                Vec3::new(0.01, 0.02, 0.06)
            },
        },
        offset: Vec3::new(x, 0.02, z),
        rotation: Vec3::ZERO,
    };
    let bottom = ShapePart3d {
        shape: ColliderShape3d::Box {
            half_extents: Vec3::new(0.06, 0.01, 0.06),
        },
        offset: Vec3::new(0.0, -0.01, 0.0),
        rotation: Vec3::ZERO,
    };
    let parts = [
        bottom,
        side(0.05, 0.0),
        side(-0.05, 0.0),
        side(0.0, 0.05),
        side(0.0, -0.05),
    ];
    let tray = Collider3d::new(ColliderShape3d::Compound {
        parts: parts.into_iter().collect(),
    });
    let fixed = RigidBody3d::new(BodyKind::Fixed);
    engine.world.spawn((at(place), tray, fixed));
    let mut drops = LiquidDrops::new(liquid);
    let above = place + Vec3::Y * 0.025;
    drops.spill(above, volume, Vec3::ZERO);
    engine.world.spawn((at(above), drops, EntityId(id))).id()
}

fn look_from(engine: &mut Engine, place: Vec3) {
    let eye = Eye::new(place.as_dvec3(), -place, 1.0, 1920.0, 1080.0);
    engine.world.insert_resource(LiquidEye(Some(eye)));
}

fn cell(engine: &Engine, entity: Entity) -> f32 {
    let drops = engine.world.get::<LiquidDrops>(entity).unwrap();
    drops.cell().unwrap()
}

fn volume(engine: &Engine, entity: Entity) -> f64 {
    engine.world.get::<LiquidDrops>(entity).unwrap().volume()
}

/// De loin les cellules grossissent, de près elles redeviennent fines, sans perdre une goutte.
#[test]
fn a_liquid_is_as_fine_as_it_looks() {
    let mut engine = engine(40_000);
    let puddle = poured(&mut engine, 1, "honey", Vec3::ZERO, 3e-5);
    look_from(&mut engine, Vec3::new(0.0, 0.2, 0.3));
    for _ in 0..5 {
        engine.tick();
    }
    let (near, before) = (cell(&engine, puddle), volume(&engine, puddle));
    look_from(&mut engine, Vec3::new(0.0, 8.0, 12.0));
    for _ in 0..5 {
        engine.tick();
    }
    let far = cell(&engine, puddle);
    println!("cellules de {near} m de près, {far} m de loin");
    assert!(far > 1.9 * near, "{near} puis {far}");
    look_from(&mut engine, Vec3::new(0.0, 0.2, 0.3));
    for _ in 0..12 {
        engine.tick();
    }
    let again = cell(&engine, puddle);
    assert!((again / near - 1.0).abs() < 0.01, "{near} puis {again}");
    let after = volume(&engine, puddle);
    assert!((after / before - 1.0).abs() < 1e-3, "{before} puis {after}");
}

/// Trop de liquides pour la machine : ceux du fond grossissent, celui sous les yeux reste fin.
#[test]
fn a_full_scene_eases_what_shows_least() {
    let mut engine = engine(12_000);
    look_from(&mut engine, Vec3::new(0.0, 0.2, 0.3));
    let pours: Vec<Entity> = (0..4)
        .map(|n| {
            let place = Vec3::new(0.0, 0.0, n as f32 * -0.6);
            poured(&mut engine, 1 + n, "honey", place, 3e-5)
        })
        .collect();
    for _ in 0..8 {
        engine.tick();
    }
    let cells: Vec<f32> = pours.iter().map(|p| cell(&engine, *p)).collect();
    println!("cellules, du plus proche au plus lointain : {cells:?}");
    assert!(cells.is_sorted());
    assert!(cells[3] > 1.2 * cells[0]);
}

/// Vingt liquides posés : moins de 0,3 ms par image, soit 0,9 ms par tick à 60 images et 20 ticks.
#[test]
fn twenty_settled_liquids_cost_nothing() {
    let run = |count: u32| {
        let mut engine = engine(6_000);
        let pours: Vec<Entity> = (0..count)
            .map(|n| {
                let place = Vec3::new((n % 5) as f32 * 0.3, 0.0, (n / 5) as f32 * 0.3);
                poured(&mut engine, 1 + u64::from(n), "water", place, 2e-6)
            })
            .collect();
        for n in 0..200 {
            engine.tick();
            if pours.iter().all(|p| {
                let drops = engine.world.get::<LiquidDrops>(*p).unwrap();
                drops.is_asleep()
            }) {
                println!("tick : tous posés après {n} ticks");
                break;
            }
        }
        for p in &pours {
            let drops = engine.world.get::<LiquidDrops>(*p).unwrap();
            assert!(drops.is_asleep(), "un liquide posé bouge encore");
        }
        let mut times: Vec<f64> = (0..60)
            .map(|_| {
                let clock = std::time::Instant::now();
                engine.tick();
                clock.elapsed().as_secs_f64() * 1e3
            })
            .collect();
        times.sort_by(f64::total_cmp);
        times[30]
    };
    let (empty, full) = (run(0), run(20));
    println!("tick : {empty:.3} ms à vide, {full:.3} ms avec vingt liquides posés");
    if !cfg!(debug_assertions) {
        assert!(full - empty < 0.9, "{empty} puis {full}");
    }
}

fn block(engine: &mut Engine, center: Vec3, half_extents: Vec3) {
    let shape = Collider3d::new(ColliderShape3d::Box { half_extents });
    let fixed = RigidBody3d::new(BodyKind::Fixed);
    engine.world.spawn((at(center), shape, fixed));
}

/// Une nappe retenue en haut d'une marche d'un mètre se vide : elle tombe en volume, la nappe d'en
/// bas la reprend, et le compte y est à chaque instant.
#[test]
fn a_sheet_falls_as_a_volume_and_becomes_a_sheet_again() {
    let mut engine = engine(10_000);
    block(
        &mut engine,
        Vec3::new(-2.0, 0.0, 0.0),
        Vec3::new(2.0, 1.0, 1.0),
    );
    block(
        &mut engine,
        Vec3::new(2.0, -0.5, 0.0),
        Vec3::new(2.0, 0.5, 1.0),
    );
    for side in [-1.0, 1.0] {
        block(
            &mut engine,
            Vec3::new(0.0, 1.0, side * 0.6),
            Vec3::new(3.2, 1.5, 0.1),
        );
        block(
            &mut engine,
            Vec3::new(side * 3.1, 1.0, 0.0),
            Vec3::new(0.1, 1.5, 0.7),
        );
    }
    let flow = LiquidFlow {
        edges: [FlowEdge::Wall; 4],
        pools: vec![FlowPool {
            level: 1.12,
            min: [-3.0, -0.5],
            max: [-0.3, 0.5],
        }],
        ..LiquidFlow::new([6.0, 1.0], 0.1)
    };
    let water = engine.world.spawn((flow, at(Vec3::ZERO))).id();
    let eye = Eye::new(
        glam::DVec3::new(3.0, 1.5, 3.0),
        Vec3::new(-3.0, -1.0, -3.0),
        1.0,
        1920.0,
        1080.0,
    );
    engine.world.insert_resource(LiquidEye(Some(eye)));
    let mut first = None;
    let (mut most, mut longest, mut worst) = (0.0_f64, 0.0_f32, 0.0_f64);
    let mut low = f32::MAX;
    let mut ticks = 0.0_f64;
    for n in 0..160 {
        let clock = std::time::Instant::now();
        engine.tick();
        ticks += clock.elapsed().as_secs_f64();
        let sheet = engine
            .world
            .get::<FlowField>(water)
            .map_or(0.0, |f| f.grid().volume());
        let mut falling = 0.0;
        let mut query = engine.world.query::<&LiquidDrops>();
        for drops in query.iter(&engine.world) {
            falling += drops.volume();
            longest = longest.max(drops.flowing_cost().map_or(0.0, |c| c.0));
            if let Some((_, shown, _)) = drops.flowing_skin(0.0) {
                low = (shown.skin.points.iter()).fold(low, |l, p| l.min(p.at.y));
            }
        }
        most = most.max(falling);
        let whole = sheet + falling;
        if n % 40 == 0 {
            println!("tick {n} : nappe {sheet:.4}, chute {falling:.4}, somme {whole:.5} m³");
        }
        if whole > 0.0 {
            let start = *first.get_or_insert(whole);
            worst = worst.max((whole / start - 1.0_f64).abs());
        }
    }
    println!(
        "tick : au plus {most:.4} m³ en chute, {longest:.3} s de calcul ({ticks:.1} s en tout), écart {worst:.5}, bas {low:.2} m"
    );
    assert!(most > 0.002, "rien n'est tombé : {most}");
    assert!(low < 0.2, "la chute s'arrête à {low} m");
    assert!(worst < 1e-3, "écart de {worst}");
    let mut left = engine.world.query::<&LiquidDrops>();
    let still: f64 = left.iter(&engine.world).map(LiquidDrops::volume).sum();
    assert!(still < 0.1 * most, "la nappe n'a pas tout repris : {still}");
}

/// Un ruisseau de 8 l/s, mince au bord de sa marche, tombe lui aussi en volume, même vu sur un
/// petit écran.
#[test]
fn a_shallow_stream_falls_too() {
    let mut engine = engine(16_000);
    let stones = [
        ([0.0, -0.51, 0.0], [10.0, 0.5, 10.0]),
        ([-0.75, 0.25, 0.0], [0.75, 0.25, 0.25]),
        ([0.75, 0.0, 0.0], [0.75, 0.01, 0.25]),
        ([-1.525, 0.33, 0.0], [0.025, 0.33, 0.3]),
        ([0.0, 0.33, 0.275], [1.5, 0.33, 0.025]),
        ([0.0, 0.33, -0.275], [1.5, 0.33, 0.025]),
    ];
    for (place, half) in stones {
        block(&mut engine, Vec3::from(place), Vec3::from(half));
    }
    let flow = LiquidFlow {
        edges: [FlowEdge::Wall; 4],
        ..LiquidFlow::new([3.0, 0.5], 0.05)
    };
    engine.world.spawn((flow, at(Vec3::ZERO)));
    let source = LiquidSource {
        radius: 0.15,
        ..LiquidSource::new(0.008)
    };
    engine.world.spawn((source, at(Vec3::new(-0.6, 0.55, 0.0))));
    engine.world.insert_resource(LiquidEye(Some(Eye::new(
        glam::DVec3::new(1.2, 1.15, -1.05),
        Vec3::new(-1.0, -0.7, 0.8),
        1.0,
        640.0,
        360.0,
    ))));
    for _ in 0..80 {
        engine.tick();
    }
    let mut query = engine.world.query::<&LiquidDrops>();
    let falling: f64 = query.iter(&engine.world).map(LiquidDrops::volume).sum();
    // Le débit pendant les 0,32 s d'une chute de 50 cm ; à 4 s, le haut se remplit encore.
    println!("{falling:.5} m³ en l'air");
    assert!(falling > 0.3 * 0.008 * 0.32, "{falling}");
    assert!(falling < 2.0 * 0.008 * 0.32, "{falling}");
}

/// Un ruisseau fermé de 8 l/s qui tombe d'une marche de 50 cm, vu de près. Rend l'étendue et la
/// pompe qui remonte l'eau.
fn closed_loop(engine: &mut Engine) -> (Entity, Entity) {
    // Les parois descendent sous la dalle : l'eau n'a aucune fente où se glisser.
    let stones = [
        ([0.0, -0.51, 0.0], [10.0, 0.5, 10.0]),
        ([-0.75, 0.25, 0.0], [0.75, 0.25, 0.25]),
        ([0.75, 0.0, 0.0], [0.75, 0.01, 0.25]),
        ([-1.525, 0.5, 0.0], [0.025, 0.5, 0.3]),
        ([1.525, 0.45, 0.0], [0.025, 0.55, 0.3]),
        ([0.0, 0.45, 0.275], [1.55, 0.55, 0.025]),
        ([0.0, 0.45, -0.275], [1.55, 0.55, 0.025]),
    ];
    for (place, half) in stones {
        block(engine, Vec3::from(place), Vec3::from(half));
    }
    let flow = LiquidFlow {
        edges: [FlowEdge::Wall; 4],
        pools: vec![FlowPool {
            level: 0.13,
            min: [0.0, -0.25],
            max: [1.5, 0.25],
        }],
        ..LiquidFlow::new([3.0, 0.5], 0.05)
    };
    let water = engine.world.spawn((flow, at(Vec3::ZERO))).id();
    // La pompe rend en haut ce qu'elle prend en bas.
    engine
        .world
        .spawn((EntityId(900), at(Vec3::new(-0.6, 0.55, 0.0))));
    let pump = LiquidSource {
        radius: 0.15,
        into: Some(EntityId(900)),
        ..LiquidSource::new(-0.008)
    };
    let pump = engine
        .world
        .spawn((pump, at(Vec3::new(1.2, 0.05, 0.0))))
        .id();
    engine.world.insert_resource(LiquidEye(Some(Eye::new(
        glam::DVec3::new(1.2, 1.15, -1.05),
        Vec3::new(-1.0, -0.7, 0.8),
        1.0,
        1920.0,
        1080.0,
    ))));
    (water, pump)
}

/// Une heure de jeu : une pompe remonte l'eau d'une cascade, ouverte 10 s toutes les 40 s, si
/// bien que nappe et volume se relaient sans arrêt. Rien ne se perd, à 0,1 % près.
#[test]
#[ignore = "une heure de jeu : environ quinze minutes de calcul, à lancer à part"]
fn an_hour_of_falls_that_open_and_close_loses_nothing() {
    let hours = std::env::var("SE_HOURS").map_or(1.0, |h| h.parse::<f64>().unwrap());
    let mut engine = engine(4_000);
    let (water, pump) = closed_loop(&mut engine);
    let (mut start, mut worst, mut turns, mut open) = (None, 0.0_f64, 0, false);
    let clock = std::time::Instant::now();
    for n in 0..(hours * 72_000.0) as u32 {
        if n % 200 == 0 {
            engine.world.get_mut::<LiquidSource>(pump).unwrap().open = n % 800 == 0;
        }
        engine.tick();
        let mut query = engine.world.query::<&LiquidDrops>();
        let falling: f64 = query.iter(&engine.world).map(LiquidDrops::volume).sum();
        // Quelques gouttes endormies sur la pierre ne sont pas une chute.
        if (falling > 1e-4) != open {
            (open, turns) = (!open, turns + 1);
        }
        if n < 2 {
            continue;
        }
        let sheet = engine.world.get::<FlowField>(water).unwrap().grid();
        let whole = sheet.volume() + falling;
        let first = *start.get_or_insert(whole);
        worst = worst.max((whole / first - 1.0).abs());
        if n % 1_200 == 0 {
            println!(
                "{} min de jeu en {:.0} s : {turns} passages, écart {:.5} %",
                n / 1_200,
                clock.elapsed().as_secs_f64(),
                worst * 100.0
            );
        }
    }
    println!(
        "{turns} passages, écart le plus grand {:.5} %",
        worst * 100.0
    );
    assert!(turns > (hours * 150.0) as i32, "{turns} passages");
    assert!(worst < 1e-3, "{worst}");
}

/// Boîte ouverte vers le haut : `inner` de côté et `tall` de haut, origine au fond.
fn pail(inner: f32, tall: f32) -> Collider3d {
    let (half, wall) = (inner / 2.0, 0.01);
    let part = |offset: [f32; 3], half: [f32; 3]| ShapePart3d {
        shape: ColliderShape3d::Box {
            half_extents: Vec3::from(half),
        },
        offset: Vec3::from(offset),
        rotation: Vec3::ZERO,
    };
    let (out, up) = (half + wall, tall / 2.0);
    Collider3d::new(ColliderShape3d::Compound {
        parts: vec![
            part(
                [0.0, -wall, 0.0],
                [half + 2.0 * wall, wall, half + 2.0 * wall],
            ),
            part([out, up, 0.0], [wall, up, half + 2.0 * wall]),
            part([-out, up, 0.0], [wall, up, half + 2.0 * wall]),
            part([0.0, up, out], [half, up, wall]),
            part([0.0, up, -out], [half, up, wall]),
        ]
        .into(),
    })
}

/// Un barrage cède, l'eau tombe en cascade, coule au pied et remplit un seau, que l'on vide dans un
/// verre : nappe, volume, nappe, et tout est compté.
#[test]
fn water_goes_from_the_dam_to_the_glass() {
    let mut engine = engine(12_000);
    let stones = [
        ([0.0, -0.51, 0.0], [10.0, 0.5, 10.0]),
        ([-0.75, 0.25, 0.0], [0.75, 0.25, 0.25]),
        ([0.75, 0.0, 0.0], [0.75, 0.01, 0.25]),
        ([-1.525, 0.5, 0.0], [0.025, 0.5, 0.3]),
        ([1.525, 0.5, 0.0], [0.025, 0.5, 0.3]),
        ([0.0, 0.5, 0.275], [1.55, 0.5, 0.025]),
        ([0.0, 0.5, -0.275], [1.55, 0.5, 0.025]),
    ];
    for (place, half) in stones {
        block(&mut engine, Vec3::from(place), Vec3::from(half));
    }
    let flow = LiquidFlow {
        edges: [FlowEdge::Wall; 4],
        pools: vec![FlowPool {
            level: 0.56,
            min: [-1.5, -0.25],
            max: [-0.5, 0.25],
        }],
        ..LiquidFlow::new([3.0, 0.5], 0.05)
    };
    let water = engine.world.spawn((flow, at(Vec3::ZERO))).id();
    let kinematic = RigidBody3d::new(BodyKind::Kinematic);
    let bucket = engine
        .world
        .spawn((at(Vec3::new(0.13, 0.04, 0.0)), pail(0.16, 0.16), kinematic))
        .id();
    let glass = Vec3::new(0.7, 0.04, 0.0);
    let fixed = RigidBody3d::new(BodyKind::Fixed);
    engine.world.spawn((at(glass), pail(0.2, 0.14), fixed));
    engine.world.insert_resource(LiquidEye(Some(Eye::new(
        glam::DVec3::new(1.2, 1.15, -1.05),
        Vec3::new(-1.0, -0.7, 0.8),
        1.0,
        1920.0,
        1080.0,
    ))));
    let within = |engine: &mut Engine, place: Vec3, half: f32| {
        let mut query = engine.world.query::<&LiquidDrops>();
        let points = (query.iter(&engine.world))
            .filter_map(|d| d.flowing_skin(0.0))
            .flat_map(|(_, shown, _)| shown.skin.points.iter().map(|p| p.at - place))
            .filter(|p| p.x.abs() < half && p.z.abs() < half)
            .map(|p| p.y)
            .collect::<Vec<_>>();
        points
            .into_iter()
            .filter(|y| *y > 0.0 && *y < 0.3)
            .fold(0.0, f32::max)
    };
    let whole = |engine: &mut Engine| {
        let mut query = engine.world.query::<&LiquidDrops>();
        let falling: f64 = query.iter(&engine.world).map(LiquidDrops::volume).sum();
        let sheet = engine.world.get::<FlowField>(water).unwrap().grid();
        (sheet.volume() + falling, falling)
    };
    engine.tick();
    engine.tick();
    let (start, _) = whole(&mut engine);
    let mut worst = 0.0_f64;
    let mut go = |engine: &mut Engine, ticks: u32, pose: &dyn Fn(f32) -> (Vec3, f32)| {
        for n in 1..=ticks {
            let (place, tilt) = pose(n as f32 / ticks as f32);
            let mut held = engine.world.get_mut::<Transform3d>(bucket).unwrap();
            (held.translation, held.rotation.z) = (place, tilt);
            engine.tick();
            worst = worst.max((whole(engine).0 / start - 1.0).abs());
        }
    };
    let foot = Vec3::new(0.13, 0.04, 0.0);
    let above = Vec3::new(0.5, 0.36, 0.0);
    go(&mut engine, 120, &|_| (foot, 0.0));
    let filled = within(&mut engine, foot, 0.08);
    let (_, falling) = whole(&mut engine);
    println!(
        "seau : {filled:.3} m d'eau, {:.2} l en volume",
        falling * 1e3
    );
    go(&mut engine, 30, &|t| (foot + (above - foot) * t, 0.0));
    let carried = within(&mut engine, above, 0.08);
    go(&mut engine, 40, &|t| (above, -110.0 * t));
    go(&mut engine, 30, &|_| (above, -110.0));
    let drunk = within(&mut engine, glass, 0.1);
    let (_, left) = whole(&mut engine);
    println!(
        "porté : {carried:.3} m ; verre : {drunk:.3} m, {:.2} l en volume ; écart {:.5} %",
        left * 1e3,
        worst * 100.0
    );
    assert!(filled > 0.05, "le seau n'a que {filled} m d'eau");
    assert!(carried > 0.05, "le seau s'est vidé en route : {carried} m");
    assert!(drunk > 0.02, "le verre n'a que {drunk} m d'eau");
    assert!(worst < 1e-3, "{worst}");
}

/// Au rythme réel, le jeu n'attend jamais l'eau, même quand elle demande bien plus d'un tick ; et
/// elle ne perd rien.
#[test]
fn a_slow_liquid_never_holds_the_game() {
    let mut engine = engine(40_000);
    engine.world.insert_resource(LiquidDetail::Full {
        cells: 40_000,
        live: true,
    });
    let puddle = poured(&mut engine, 1, "water", Vec3::ZERO, 6e-5);
    let before = volume(&engine, puddle);
    engine.tick();
    let (mut worst, mut heavy) = (0.0_f32, 0.0_f32);
    // Sans pause entre les ticks, comme une partie en retard qui se rattrape.
    let start = std::time::Instant::now();
    while start.elapsed().as_secs_f32() < 1.0 {
        let tick = std::time::Instant::now();
        engine.tick();
        worst = worst.max(tick.elapsed().as_secs_f32());
        let drops = engine.world.get::<LiquidDrops>(puddle).unwrap();
        heavy = heavy.max(drops.flowing_cost().map_or(0.0, |c| c.0));
    }
    let drops = engine.world.get::<LiquidDrops>(puddle).unwrap();
    println!(
        "tick {worst} s au pire, calcul {heavy} s, eau ralentie de {} s",
        drops.slowed()
    );
    // Bien plus de ticks ont passé que ce calcul n'en couvre : aucun ne l'a attendu.
    assert!(drops.slowed() > heavy);
    assert!(heavy > 0.0);
    let after = volume(&engine, puddle);
    assert!((after / before - 1.0).abs() < 1e-3, "{before} puis {after}");
}

/// Sur une machine trop lente, une chute coule au ralenti : l'eau qu'elle ne peut pas montrer
/// passe directement en bas, au lieu de s'entasser en l'air, et rien ne se perd.
#[test]
fn a_fall_in_slow_motion_does_not_pile_up() {
    let mut engine = engine(16_000);
    engine.world.insert_resource(LiquidDetail::Full {
        cells: 16_000,
        live: true,
    });
    let (water, pump) = closed_loop(&mut engine);
    engine.world.get_mut::<LiquidSource>(pump).unwrap().open = true;
    let (mut start, mut worst, mut most, mut slowed) = (None, 0.0_f64, 0.0_f64, 0.0_f32);
    // Sans pause entre les ticks : le calcul de l'eau est toujours en retard.
    for n in 0..1_200 {
        engine.tick();
        // Le temps qu'un calcul avance un peu, sans jamais l'attendre.
        std::thread::sleep(std::time::Duration::from_millis(2));
        let mut query = engine.world.query::<&LiquidDrops>();
        let falling: f64 = query.iter(&engine.world).map(LiquidDrops::volume).sum();
        slowed = (query.iter(&engine.world)).fold(slowed, |s, d| s.max(d.slowed()));
        most = most.max(falling);
        if n < 2 {
            continue;
        }
        let sheet = engine.world.get::<FlowField>(water).unwrap().grid();
        let whole = sheet.volume() + falling;
        let first = *start.get_or_insert(whole);
        worst = worst.max((whole / first - 1.0).abs());
    }
    println!("ralentie de {slowed} s, {most} m³ au plus dans la chute, écart {worst}");
    assert!(worst < 1e-3);
    // Moins d'une demi-seconde du ruisseau : une chute de 50 cm en dure un tiers.
    assert!(most > 1e-4 && most < 0.008, "{most} m³ dans la chute");
}

/// Vingt petites flaques côte à côte finissent toutes par dormir.
#[test]
fn twenty_small_puddles_all_fall_asleep() {
    let mut engine = engine_at(60.0, 6_000);
    block(
        &mut engine,
        Vec3::new(0.0, -0.495, 0.0),
        Vec3::new(10.0, 0.5, 10.0),
    );
    let mut puddles = Vec::new();
    for i in 0..20_u8 {
        let (column, row) = (f32::from(i % 5), f32::from(i / 5));
        let place = Vec3::new((column - 2.0) * 0.094, 0.005, (row - 1.5) * 0.094);
        for s in [-0.04, 0.04] {
            let middle = place + Vec3::Y * 0.007;
            block(
                &mut engine,
                middle + Vec3::X * s,
                Vec3::new(0.001, 0.007, 0.04),
            );
            block(
                &mut engine,
                middle + Vec3::Z * s,
                Vec3::new(0.04, 0.007, 0.001),
            );
        }
        let mut drops = LiquidDrops::new(["honey", "water"][usize::from(i % 2)]);
        drops.spill(place.with_y(0.03), 4e-6, Vec3::ZERO);
        puddles.push(engine.world.spawn((at(place), drops)).id());
    }
    look_from(&mut engine, Vec3::new(0.0, 0.32, -0.42));
    // À ce budget, toutes sont plus minces que leurs cellules : elles tremblent sans aller nulle part.
    let mut waited = 0;
    while waited < 60 * 20
        && (puddles.iter()).any(|e| !engine.world.get::<LiquidDrops>(*e).unwrap().is_asleep())
    {
        engine.tick();
        waited += 1;
    }
    println!("endormies en {:.1} s", f64::from(waited) / 60.0);
    let awake: Vec<_> = (puddles.iter().enumerate())
        .filter(|(_, e)| !engine.world.get::<LiquidDrops>(**e).unwrap().is_asleep())
        .map(|(i, _)| i)
        .collect();
    assert!(awake.is_empty(), "encore éveillées : {awake:?}");
    // L'eau couvre le fond de son bac d'un film de 0,6 mm : il se voit, même bien plus mince qu'une
    // cellule.
    for e in puddles.iter().skip(1).step_by(2) {
        let drops = engine.world.get::<LiquidDrops>(*e).unwrap();
        let skin = &drops.flowing_skin(0.0).unwrap().1.skin;
        let area: f32 = (skin.triangles.as_chunks::<3>().0.iter())
            .map(|t| {
                let [a, b, c] = t.map(|i| skin.points[i as usize].at);
                let above = (a.y + b.y + c.y) / 3.0 > 0.005;
                let up = (b - a).cross(c - a).y;
                if above { 0.5 * up.max(0.0) } else { 0.0 }
            })
            .sum();
        let share = area / (0.078 * 0.078);
        println!("cellule {:?}, {share:.2} du fond couvert", drops.cell());
        assert!(share > 0.35, "l'eau est cachée sous le fond : {share:.2}");
    }
}
