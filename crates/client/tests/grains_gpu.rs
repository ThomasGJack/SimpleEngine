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
use se_render::grains::{GrainFrame, GrainPool, GrainRoom, GrainSample};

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

/// Phase 188 : un essai du banc de sol, calculé en direct jusqu'au bout. Les grains sont rendus
/// depuis le milieu du fond, dans le sens du bac.
fn live(test: SoilTest, guide: Option<Arc<Recording>>) -> Option<Vec<Vec3>> {
    let gpu = gpu()?;
    let turn = Quat::from_rotation_y(0.4);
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
    }
    let grains = pool.read(&gpu).unwrap();
    println!(
        "{:?} {:?} en direct : {} grains, {images} images, {:.1} s",
        test.trial,
        test.soil,
        grains.len(),
        start.elapsed().as_secs_f32()
    );
    assert_eq!(grains.len() as u32, room.grains, "aucun grain perdu");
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
    let grains = live(test, None)?;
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
fn a_live_step_leaves_the_measured_print() {
    let test = SoilTest::new(SoilTrial::Step, SoilKind::Sand, None, None).unwrap();
    let Asked::Ready(exact) = wait(test, Duration::from_secs(600)) else {
        panic!("le calcul exact n'a pas fini");
    };
    let Some(grains) = live(test, Some(exact.clone())) else {
        return;
    };
    let (now, then) = (
        surface(&grains),
        surface(&exact.places(exact.frames.last().unwrap())),
    );
    let mean = |v: &[f32]| 100.0 * v.iter().sum::<f32>() / v.len() as f32;
    let gaps: Vec<f32> = now.iter().zip(&then).map(|(a, b)| (a - b).abs()).collect();
    let low = |v: &[f32]| 100.0 * v.iter().copied().fold(f32::MAX, f32::min);
    println!(
        "écart moyen {:.2} cm, fond de l'empreinte {:.1} cm en direct, {:.1} cm exact",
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
