//! Phase 176 : les grains de la carte graphique suivent la référence sur processeur.
//! Demande un GPU ; sans GPU : ignoré, sauf si `SE_REQUIRE_GPU=1`.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use std::time::Duration;

use client::loose_view::gpu_matter;
use client::soil_live::SoilLive;
use glam::{Quat, Vec3};
use se_ecs::{SoilKind, SoilTrial};
use se_grains::bench::{Asked, Recording, SoilTest, wait};
use se_grains::{Heap, Matter};
use se_render::GpuContext;
use se_render::grains::{
    GrainFrame, GrainPool, GrainRoom, GrainSample, GrainShape, GrainSolid, MOST_BIRTHS,
};

fn gpu() -> Option<GpuContext> {
    match GpuContext::new_headless() {
        Ok(gpu) => Some(gpu),
        Err(e) => {
            let need = std::env::var("SE_REQUIRE_GPU").is_ok_and(|v| v == "1");
            assert!(!need, "GPU requis : {e}");
            eprintln!("ignoré : {e}");
            None
        }
    }
}

const CELL: f32 = 0.04;
const TILES: [u32; 3] = [24, 8, 24];
const FLOOR: f32 = 0.2;

/// Fait s'effondrer la même colonne des deux façons ; renvoie les grains de chacune.
fn collapse(gpu: &GpuContext, matter: Matter, seconds: f32) -> (Vec<Vec3>, Vec<GrainSample>) {
    let mut heap = Heap::new(matter, CELL);
    heap.fill(
        Vec3::new(1.6, FLOOR, 1.76),
        Vec3::new(2.24, FLOOR + 0.48, 2.16),
        |_| true,
    );
    let room = GrainRoom {
        cell: CELL,
        tiles: TILES,
        grains: 20_000,
        floor: [40, 40],
        floor_step: 0.1,
        floor_friction: heap.ground_friction.unwrap_or(-1.0),
    };
    let mut pool = GrainPool::new(gpu, gpu_matter(&matter), room).unwrap();
    let mut births: Vec<[f32; 4]> = (heap.grains.iter())
        .map(|g| g.at.extend(0.0).to_array())
        .collect();
    let floor = vec![FLOOR; 40 * 40];
    let dt = 1.0 / 60.0;
    for _ in 0..(seconds / dt) as u32 {
        heap.advance(dt, &|p| p.y - FLOOR, &mut []);
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        let frame = GrainFrame {
            dt,
            shift: Vec3::ZERO,
            floor: &floor,
            births: &births,
            solids: &[],
        };
        pool.advance(gpu, &mut encoder, &frame);
        gpu.queue.submit([encoder.finish()]);
        births.clear();
    }
    let cpu = heap.grains.iter().map(|g| g.at).collect();
    (cpu, pool.read(gpu).unwrap())
}

/// Hauteur moyenne, étalement et point le plus haut (m).
fn shape(grains: impl Iterator<Item = Vec3> + Clone) -> [f32; 3] {
    let n = grains.clone().count() as f32;
    let middle = grains.clone().sum::<Vec3>() / n;
    let wide = grains
        .clone()
        .map(|p| (p - middle).with_y(0.0).length_squared())
        .sum::<f32>()
        / n;
    [
        middle.y - FLOOR,
        wide.sqrt(),
        grains.map(|p| p.y).fold(0.0, f32::max) - FLOOR,
    ]
}

fn compare(name: &str, matter: Matter) {
    let Some(gpu) = gpu() else { return };
    let (cpu, card) = collapse(&gpu, matter, 0.6);
    assert_eq!(cpu.len(), card.len(), "{name} : aucun grain perdu");
    let a = shape(cpu.iter().copied());
    let b = shape(card.iter().map(|g| g.at));
    println!("{name} : processeur {a:.4?}, carte graphique {b:.4?}");
    for (a, b) in a.iter().zip(b) {
        assert!(
            (a - b).abs() < 0.04 * a.abs() + 0.004,
            "{name} : {a} et {b}"
        );
    }
    assert!(
        card.iter()
            .all(|g| g.at.is_finite() && g.velocity.is_finite())
    );
}

#[test]
fn a_column_of_sand_falls_the_same_way() {
    compare("sable", Matter::sand().with_sound(10.0));
}

#[test]
fn a_column_of_snow_falls_the_same_way() {
    compare("neige", Matter::snow());
}

#[test]
fn a_column_of_mud_falls_the_same_way() {
    compare("boue", Matter::mud());
}

/// Une boule roule dans une bande de matière ; renvoie les grains et la part de paquets éveillés.
fn furrow(gpu: &GpuContext, matter: Matter, all: bool) -> (Vec<Vec3>, f32) {
    let room = GrainRoom {
        cell: CELL,
        tiles: [32, 8, 16],
        grains: 60_000,
        floor: [53, 40],
        floor_step: 0.1,
        floor_friction: 0.6,
    };
    let mut pool = GrainPool::new(gpu, gpu_matter(&matter), room).unwrap();
    pool.compute_all(all);
    let gap = CELL * 0.5;
    let mut births: Vec<[f32; 4]> = (0..180 * 40 * 6)
        .map(|k| {
            let p = Vec3::new((k % 180) as f32, (k / 7200) as f32, (k / 180 % 40) as f32) + 0.5;
            (p * gap + Vec3::new(0.7, FLOOR, 0.9))
                .extend(0.0)
                .to_array()
        })
        .collect();
    let (floor, dt) = (vec![FLOOR; 53 * 40], 1.0 / 60.0);
    let mut share = 0.0;
    for image in 0..90 {
        let born: Vec<_> = births.drain(..births.len().min(MOST_BIRTHS)).collect();
        // Posée d'abord, elle part au bout d'une demi-seconde.
        let speed = if image < 30 { 0.0 } else { 1.5 };
        let ball = GrainSolid {
            shape: GrainShape::Ball(0.15),
            at: Vec3::new(1.0 + speed * dt * (image - 30) as f32, FLOOR + 0.2, 1.3),
            turn: Quat::IDENTITY,
            velocity: Vec3::X * speed,
            spin: Vec3::Z * (-speed / 0.15),
            friction: 0.5,
        };
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        let frame = GrainFrame {
            dt,
            shift: Vec3::ZERO,
            floor: &floor,
            births: &born,
            solids: &[ball],
        };
        pool.advance(gpu, &mut encoder, &frame);
        gpu.queue.submit([encoder.finish()]);
        if image % 10 == 9 && image > 40 {
            let [packs, stirred] = pool.stirred(gpu).unwrap();
            share += stirred as f32 / packs as f32 / 5.0;
        }
    }
    let grains = pool.read(gpu).unwrap();
    (grains.iter().map(|g| g.at).collect(), share)
}

/// Les grains posés loin de la boule dorment, et le sillon reste le même que s'ils étaient tous
/// calculés.
#[test]
fn sleeping_grains_leave_the_same_furrow() {
    let Some(gpu) = gpu() else { return };
    for (name, matter) in [
        ("sable", Matter::sand().with_sound(10.0)),
        ("neige", Matter::snow().with_sound(15.0)),
    ] {
        let (full, whole) = furrow(&gpu, matter, true);
        let (eased, share) = furrow(&gpu, matter, false);
        assert_eq!(full.len(), eased.len(), "{name} : aucun grain perdu");
        let relief = |grains: &[Vec3]| {
            let mut tops = vec![0.0_f32; 90 * 20];
            for p in grains {
                let (x, z) = (((p.x - 0.7) / CELL) as usize, ((p.z - 0.9) / CELL) as usize);
                if x < 90 && z < 20 {
                    tops[x + 90 * z] = tops[x + 90 * z].max(p.y - FLOOR);
                }
            }
            tops
        };
        let gaps: Vec<f32> = (relief(&full).iter().zip(relief(&eased)))
            .map(|(a, b)| (a - b).abs())
            .collect();
        let mean = gaps.iter().sum::<f32>() / gaps.len() as f32;
        println!(
            "{name} : {:.0} % des paquets éveillés ({:.0} % sans repos), écart moyen {:.2} mm",
            share * 100.0,
            whole * 100.0,
            mean * 1000.0
        );
        assert!(
            share < 0.7 && mean < 0.1 * CELL,
            "{name} : {share}, {mean} m"
        );
    }
}

/// Phase 188 : un essai du banc de sol, calculé en direct jusqu'au bout. Les grains sont rendus
/// depuis le milieu du fond, dans le sens du bac.
fn live(test: SoilTest, turn: Quat, guide: Option<Arc<Recording>>) -> Option<Vec<Vec3>> {
    let gpu = gpu()?;
    let mut live = SoilLive::new(test, turn, guide);
    let (matter, room) = live.setup();
    let mut pool = GrainPool::new(&gpu, matter, room).unwrap();
    let middle = live.middle();
    let start = std::time::Instant::now();
    let mut images = 0;
    while live.time() < test.seconds() - 1e-4 {
        let frame = live.advance(test.seconds());
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        pool.advance(&gpu, &mut encoder, &frame);
        gpu.queue.submit([encoder.finish()]);
        images += 1;
        if live.loaded() {
            pool.remember(&gpu);
        }
    }
    let grains = pool.read(&gpu).unwrap();
    println!(
        "{:?} {:?} en direct : {} grains, {images} images, {:.1} s",
        test.trial,
        test.soil,
        grains.len(),
        start.elapsed().as_secs_f32()
    );
    // Une goutte lancée par la roue peut sortir par le haut.
    let gone = if test.trial == SoilTrial::Wheel {
        10
    } else {
        0
    };
    let lost = room.grains - grains.len() as u32;
    assert!(lost <= gone, "{lost} grains perdus");
    Some(
        grains
            .iter()
            .map(|g| turn.inverse() * (g.at - middle))
            .collect(),
    )
}

/// Rayon du tas et hauteur au milieu (cm).
fn live_cylinder(soil: SoilKind) -> Option<[f32; 2]> {
    let test = SoilTest::new(SoilTrial::Cylinder, soil, None, None).unwrap();
    let grains = live(test, Quat::from_rotation_y(0.4), None)?;
    let flat = |p: &Vec3| p.with_y(0.0).length();
    let mut far: Vec<f32> = grains.iter().map(flat).collect();
    far.sort_by(f32::total_cmp);
    let mut tops: Vec<f32> = (grains.iter())
        .filter(|p| flat(p) < 0.025)
        .map(|p| p.y)
        .collect();
    tops.sort_by(f32::total_cmp);
    let rank = |v: &[f32], part: f32| 100.0 * v[((v.len() - 1) as f32 * part) as usize];
    let out = [rank(&far, 0.995), rank(&tops, 0.98)];
    println!(
        "{soil:?} : rayon {:.1} cm, hauteur {:.1} cm",
        out[0], out[1]
    );
    Some(out)
}

/// Hauteur de la surface (m) par carré de 2,5 cm, dans un bac de 50 cm sur 30.
fn surface(grains: &[Vec3]) -> [f32; 240] {
    let mut tops = [0.0_f32; 240];
    for p in grains {
        let (x, z) = (((p.x + 0.25) * 40.0) as i32, ((p.z + 0.15) * 40.0) as i32);
        let at = (x.clamp(0, 19) + 20 * z.clamp(0, 11)) as usize;
        tops[at] = tops[at].max(p.y);
    }
    tops
}

/// L'empreinte laissée en direct a la forme de celle du calcul exact, à moins d'une cellule.
#[test]
fn a_live_step_leaves_the_measured_print_in_sand() {
    live_step(SoilKind::Sand, Quat::from_rotation_y(0.4));
}

#[test]
fn a_live_step_leaves_the_measured_print_in_snow() {
    live_step(SoilKind::Snow, Quat::from_rotation_y(0.4));
}

/// Dans un bac droit, dont les bords tombent juste sur les carreaux du calcul.
#[test]
fn a_live_step_leaves_the_measured_print_in_mud() {
    live_step(SoilKind::Mud, Quat::IDENTITY);
}

/// Une roue chargée n'en fait pas jaillir plus que dans le calcul exact.
#[test]
fn a_live_wheel_does_not_splash_mud() {
    let test = SoilTest::new(SoilTrial::Wheel, SoilKind::Mud, None, None).unwrap();
    let Asked::Ready(exact) = wait(test, Duration::from_secs(600)) else {
        panic!("le calcul exact n'a pas fini");
    };
    let Some(grains) = live(test, Quat::IDENTITY, Some(exact.clone())) else {
        return;
    };
    // La roue emporte un peu de boue jusqu'à son sommet, des deux façons.
    let high = |grains: &[Vec3]| grains.iter().filter(|p| p.y > 0.4).count();
    let (now, then) = (
        high(&grains),
        high(&exact.places(exact.frames.last().unwrap())),
    );
    println!("Mud : {now} grains au-dessus de 40 cm en direct, {then} au calcul exact");
    assert!(now < 2 * then, "{now} grains pour {then}");
}

fn live_step(soil: SoilKind, turn: Quat) {
    let test = SoilTest::new(SoilTrial::Step, soil, None, None).unwrap();
    let Asked::Ready(exact) = wait(test, Duration::from_secs(600)) else {
        panic!("le calcul exact n'a pas fini");
    };
    let Some(grains) = live(test, turn, Some(exact.clone())) else {
        return;
    };
    let high = grains.iter().map(|p| p.y).fold(0.0, f32::max);
    assert!(high < 0.2, "{soil:?} : gerbe à {high} m");
    let exact = surface(&exact.places(exact.frames.last().unwrap()));
    // La pointe qui sort soulève de la boue. Vu de dessus, ce qui est en l'air cache le sol : ces
    // colonnes ne se comparent pas.
    let (now, then): (Vec<f32>, Vec<f32>) = (surface(&grains).iter().zip(&exact))
        .filter(|(_, then)| **then < 0.12)
        .unzip();
    let seen = now.len();
    assert!(seen > 200, "{soil:?} : {seen} colonnes comparées sur 240");
    let mean = |v: &[f32]| 100.0 * v.iter().sum::<f32>() / v.len() as f32;
    let gaps: Vec<f32> = now.iter().zip(&then).map(|(a, b)| (a - b).abs()).collect();
    let low = |v: &[f32]| 100.0 * v.iter().copied().fold(f32::MAX, f32::min);
    println!(
        "{soil:?} : {seen} colonnes, écart moyen {:.2} cm, fond de l'empreinte {:.1} cm en direct, {:.1} cm exact",
        mean(&gaps),
        low(&now),
        low(&then)
    );
    assert!(mean(&gaps) < 1.25, "{}", mean(&gaps));
    assert!((low(&now) - low(&then)).abs() < 1.25);
}

#[test]
fn a_live_sand_cylinder_ends_like_the_measured_one() {
    let Some([radius, height]) = live_cylinder(SoilKind::Sand) else {
        return;
    };
    assert!((radius - 29.3).abs() < 0.15 * 29.3, "{radius}");
    assert!((height - 8.5).abs() < 0.25 * 8.5, "{height}");
}

#[test]
fn a_live_snow_cylinder_keeps_standing() {
    let Some([_, height]) = live_cylinder(SoilKind::Snow) else {
        return;
    };
    assert!((height - 20.0).abs() < 1.0, "{height}");
}

/// Au tour suivant, les grains reviennent exactement à leur départ.
#[test]
fn a_rewound_trial_starts_again_from_the_same_grains() {
    let Some(gpu) = gpu() else { return };
    let test = SoilTest::new(SoilTrial::Cylinder, SoilKind::Mud, None, None).unwrap();
    let mut live = SoilLive::new(test, Quat::IDENTITY, None);
    let (matter, room) = live.setup();
    let mut pool = GrainPool::new(&gpu, matter, room).unwrap();
    assert!(!pool.rewind(&gpu), "rien n'est encore gardé");
    let run = |live: &mut SoilLive, pool: &mut GrainPool| {
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        pool.advance(&gpu, &mut encoder, &live.advance(1.0));
        gpu.queue.submit([encoder.finish()]);
    };
    while !live.loaded() {
        run(&mut live, &mut pool);
    }
    pool.remember(&gpu);
    let places =
        |pool: &GrainPool| -> Vec<Vec3> { pool.read(&gpu).unwrap().iter().map(|g| g.at).collect() };
    let start = places(&pool);
    for _ in 0..5 {
        run(&mut live, &mut pool);
    }
    assert_ne!(start, places(&pool), "la boue a commencé à couler");
    assert!(pool.rewind(&gpu));
    live.rewind(None);
    assert_eq!(start, places(&pool));
    run(&mut live, &mut pool);
    assert_eq!(places(&pool).len(), start.len(), "aucun grain perdu");
}
