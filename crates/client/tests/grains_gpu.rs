//! Phase 176 : les grains de la carte graphique suivent la référence sur processeur.
//! Demande un GPU ; sans GPU : ignoré, sauf si `SE_REQUIRE_GPU=1`.
#![allow(clippy::unwrap_used)]

use client::loose_view::gpu_matter;
use glam::Vec3;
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
