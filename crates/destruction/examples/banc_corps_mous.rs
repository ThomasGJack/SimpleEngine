//! Banc des corps mous (phase 184) : coût par tick, volume et place finale de chaque corps,
//! en calcul complet et en détail variable.
//!
//! `cargo run --release -p se_destruction --example banc_corps_mous [-- --seconds 20 --scene tas]`
//! `--only-variable` ne joue que le détail variable (profileur). `--double 16 --ms 3` lance 16 corps, puis 16 de plus une seconde après, sous une limite de 3 ms par tick.
//! `--falls 12` rejoue la scène douze fois, lâchée chaque fois un peu plus haut, et donne l'écart moyen.
//! `FILS=1` borne la physique à un fil, `--trace` donne le coût de chaque seconde.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

use std::time::Instant;

use glam::Vec3;
use se_command::EntityId;
use se_core::Engine;
use se_destruction::{SoftBody, SoftShape, Softs, install_physics_with_destruction};
use se_ecs::Transform3d;
use se_physics::{BodyKind, Collider3d, ColliderShape3d, Physics3dConfig, RigidBody3d};

fn engine() -> Engine {
    let mut e = Engine::new(20.0).unwrap();
    se_physics::register_physics3d_components(&mut e.registry).unwrap();
    se_destruction::register_destruction_components(&mut e.registry).unwrap();
    se_liquid::install_liquids(&mut e);
    let threads = std::env::var("FILS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let config = Physics3dConfig {
        threads,
        ..Physics3dConfig::default()
    };
    install_physics_with_destruction(&mut e, config);
    e.world.spawn((
        EntityId(1),
        Transform3d::from_xyz(0.0, -0.5, 0.0),
        Collider3d::new(cuboid(50.0, 0.5, 50.0)),
    ));
    e
}

fn cuboid(x: f32, y: f32, z: f32) -> ColliderShape3d {
    ColliderShape3d::Box {
        half_extents: Vec3::new(x, y, z),
    }
}

fn ball(radius: f32) -> ColliderShape3d {
    ColliderShape3d::Sphere { radius }
}

/// Scènes : (forme, place, vitesse, cellules).
type Item = (ColliderShape3d, Vec3, Vec3, u8);

fn scene(name: &str) -> Vec<Item> {
    match name {
        // Une balle lancée : vol, rebonds, roulement, repos.
        "balle" => vec![(ball(0.3), Vec3::new(0.0, 2.0, 0.0), Vec3::X, 4)],
        "balle_fine" => vec![(ball(0.3), Vec3::new(0.0, 2.0, 0.0), Vec3::X, 8)],
        "bloc" => vec![(
            cuboid(0.3, 0.2, 0.3),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::ZERO,
            6,
        )],
        // Seize corps loin les uns des autres.
        "semis" => (0..16)
            .map(|i| {
                let at = Vec3::new(
                    (i % 4) as f32 * 3.0,
                    1.0 + i as f32 * 0.1,
                    (i / 4) as f32 * 3.0,
                );
                let shape = if i % 2 == 0 {
                    ball(0.3)
                } else {
                    cuboid(0.3, 0.2, 0.25)
                };
                (shape, at, Vec3::new(0.5, 0.0, 0.2), 4)
            })
            .collect(),
        // Douze corps qui tombent les uns sur les autres.
        "tas" => (0..12)
            .map(|i| {
                let at = Vec3::new(
                    (i % 2) as f32 * 0.35,
                    0.5 + i as f32 * 0.6,
                    (i % 3) as f32 * 0.2,
                );
                let shape = if i % 2 == 0 {
                    ball(0.25)
                } else {
                    cuboid(0.25, 0.2, 0.25)
                };
                (shape, at, Vec3::ZERO, 4)
            })
            .collect(),
        _ => panic!("scène inconnue : balle, balle_fine, bloc, semis, tas"),
    }
}

struct Result {
    total: f64,
    worst: f64,
    volumes: Vec<f32>,
    places: Vec<Vec3>,
    asleep: usize,
}

fn play(name: &str, seconds: f32, everything: bool, lift: f32, trace: bool) -> Result {
    let mut e = engine();
    e.world.spawn(se_detail::DetailSettings {
        everything,
        ..se_detail::DetailSettings::default()
    });
    let mut all = Vec::new();
    for (i, (shape, at, speed, cells)) in scene(name).into_iter().enumerate() {
        let id = e
            .world
            .spawn((
                EntityId(10 + i as u64),
                Transform3d::from_xyz(at.x, at.y + lift, at.z),
                SoftBody {
                    young: Some(0.1),
                    density: Some(100.0),
                    damping: 0.3,
                    cells,
                    ..SoftBody::new(shape)
                },
            ))
            .id();
        all.push((id, speed));
    }
    if name == "bloc" {
        e.world.spawn((
            EntityId(3),
            Transform3d::from_xyz(0.0, 2.0, 0.0),
            RigidBody3d::new(BodyKind::Dynamic),
            Collider3d::new(cuboid(0.2, 0.1, 0.2)),
        ));
    }
    e.run_ticks(1);
    for (id, speed) in &all {
        for v in &mut e.world.get_mut::<SoftShape>(*id).unwrap().velocities {
            *v += *speed;
        }
    }
    let (mut total, mut worst) = (0.0, 0.0_f64);
    let ticks = (seconds * 20.0) as usize;
    let mut second = 0.0;
    for tick in 0..ticks {
        let start = Instant::now();
        e.run_ticks(1);
        let ms = start.elapsed().as_secs_f64() * 1e3;
        total += ms;
        second += ms;
        worst = worst.max(ms);
        if trace && tick % 20 == 19 {
            let q = e.world.get::<SoftShape>(all[0].0).unwrap();
            let fast = q.velocities.iter().map(|v| v.length()).fold(0.0, f32::max);
            println!(
                "    {:4.0} s {:7.3} ms/tick, vitesse {fast:.4}, repos {}",
                tick as f32 / 20.0,
                second / 20.0,
                q.resting
            );
            second = 0.0;
        }
    }
    let shape = |id| e.world.get::<SoftShape>(id).unwrap();
    Result {
        total,
        worst,
        volumes: all
            .iter()
            .map(|(id, _)| {
                let mesh = e.world.resource::<Softs>().mesh(*id).unwrap();
                mesh.volume(&shape(*id).points)
            })
            .collect(),
        places: all
            .iter()
            .map(|(id, _)| e.world.get::<Transform3d>(*id).unwrap().translation)
            .collect(),
        asleep: all.iter().filter(|(id, _)| shape(*id).resting).count(),
    }
}

/// La charge double d'un coup sous une limite de temps : ce que chaque tick a vraiment coûté.
fn double(bodies: u8, limit: f32) {
    let mut e = engine();
    e.world.spawn(se_detail::DetailSettings {
        game_ms: Some(limit),
        ..se_detail::DetailSettings::default()
    });
    let wave = |e: &mut Engine, first: u64| {
        for i in 0..bodies {
            let at = Vec3::new(
                f32::from(i % 8) * 1.5,
                1.5,
                f32::from(i / 8) * 1.5 + if first == 0 { 0.0 } else { 20.0 },
            );
            e.world.spawn((
                EntityId(10 + first + u64::from(i)),
                Transform3d::from_xyz(at.x, at.y, at.z),
                SoftBody {
                    young: Some(0.1),
                    density: Some(100.0),
                    damping: 0.3,
                    ..SoftBody::new(ball(0.3))
                },
            ));
        }
    };
    wave(&mut e, 0);
    let mut spent = Vec::new();
    for tick in 0..60 {
        if tick == 20 {
            wave(&mut e, u64::from(bodies));
        }
        let start = Instant::now();
        e.run_ticks(1);
        spent.push(start.elapsed().as_secs_f32() * 1e3);
        let detail = e.world.resource::<se_detail::Detail>();
        let report = detail.report();
        let planned: f32 = report.systems.iter().map(|s| s.planned_ms).sum();
        let tolerance = report
            .systems
            .iter()
            .map(|s| s.tolerance)
            .fold(0.0, f32::max);
        println!(
            "tick {tick:2} : {:6.2} ms, prévu {planned:5.2} ms, erreur tolérée ×{tolerance:.2}",
            spent[tick]
        );
    }
    // Le tick où les corps naissent construit aussi leurs mailles : il est donné à part.
    let after = &spent[21..];
    let over = after.iter().filter(|ms| **ms > limit).count();
    println!(
        "limite {limit} ms : naissance {:.2} ms, pire tick ensuite {:.2} ms, {over} ticks au-dessus sur {}",
        spent[20],
        after.iter().copied().fold(0.0, f32::max),
        after.len()
    );
}

/// L'écart moyen des places finales sur plusieurs lâchers : une chute seule tient à un arrondi.
fn falls(name: &str, seconds: f32, count: u8) {
    let (mut eased, mut nudged, mut shift) = (Vec::new(), Vec::new(), Vec3::ZERO);
    let mut volume = 0.0_f32;
    for i in 0..count {
        let lift = f32::from(i) * 2e-3;
        let full = play(name, seconds, true, lift, false);
        let near = play(name, seconds, true, lift + 1e-5, false);
        let variable = play(name, seconds, false, lift, false);
        for (k, place) in full.places.iter().enumerate() {
            nudged.push(place.distance(near.places[k]) * 1e3);
            eased.push(place.distance(variable.places[k]) * 1e3);
            shift += (variable.places[k] - *place) * 1e3;
            volume = volume.max((variable.volumes[k] - full.volumes[k]).abs() / full.volumes[k]);
        }
    }
    let mean = |list: &[f32]| list.iter().sum::<f32>() / list.len() as f32;
    let shift = shift / eased.len() as f32;
    println!(
        "{name:<11} {} chutes : écart moyen au complet {:.1} mm (dérive {:.1} {:.1} {:.1}), volume {:.4} % au pire ; le complet lâché 0,01 mm plus haut s'écarte de {:.1} mm",
        eased.len(),
        mean(&eased),
        shift.x,
        shift.y,
        shift.z,
        volume * 100.0,
        mean(&nudged),
    );
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let value = |name: &str| {
        let at = args.iter().position(|a| a == name)?;
        args.get(at + 1).cloned()
    };
    if let Some(bodies) = value("--double") {
        let limit = value("--ms").map_or(4.0, |s| s.parse().expect("nombre"));
        double(bodies.parse().expect("nombre"), limit);
        return;
    }
    let seconds: f32 = value("--seconds").map_or(20.0, |s| s.parse().expect("nombre"));
    let trace = args.iter().any(|a| a == "--trace");
    let names = value("--scene").map_or_else(
        || {
            ["balle", "balle_fine", "bloc", "semis", "tas"]
                .map(str::to_owned)
                .to_vec()
        },
        |s| vec![s],
    );
    for name in names {
        if let Some(count) = value("--falls") {
            falls(&name, seconds, count.parse().expect("nombre"));
            continue;
        }
        if args.iter().any(|a| a == "--only-variable") {
            let eased = play(&name, seconds, false, 0.0, trace);
            println!("{name:<11} variable : {:8.1} ms en tout", eased.total);
            continue;
        }
        let full = play(&name, seconds, true, 0.0, trace);
        // Le même calcul lâché un dixième de millimètre plus haut : ce que vaut sa propre place finale.
        let nudged = play(&name, seconds, true, 1e-4, false);
        let eased = play(&name, seconds, false, 0.0, trace);
        for (mode, r) in [("complet", &full), ("variable", &eased)] {
            println!(
                "{name:<11} {mode:<8} : {:8.1} ms en tout, pire tick {:6.2} ms, {} au repos sur {}",
                r.total,
                r.worst,
                r.asleep,
                r.places.len()
            );
        }
        for (what, r) in [
            ("détail variable", &eased),
            ("complet, lâché 0,1 mm plus haut", &nudged),
        ] {
            let volume = (full.volumes.iter().zip(&r.volumes))
                .map(|(a, b)| (a - b).abs() / a)
                .fold(0.0, f32::max);
            let mut places: Vec<f32> = (full.places.iter().zip(&r.places))
                .map(|(a, b)| a.distance(*b) * 1e3)
                .collect();
            places.sort_by(f32::total_cmp);
            println!(
                "    écart au complet, {what} : volume {:.4} %, place {:.1} mm au milieu, {:.1} au pire",
                volume * 100.0,
                places[places.len() / 2],
                places[places.len() - 1]
            );
        }
    }
}
