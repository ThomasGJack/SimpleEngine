//! Banc de la phase 176 : coût de 200 000 grains par image sur la carte graphique, sous une roue
//! qui roule ; comme en jeu, puis avec tous les grains recalculés sans repos. `cargo run --release -p client --example banc_grains [-- images]`.

use std::time::Instant;

use anyhow::{Context, Result};
use client::grain_view::GRAINS;
use client::loose_view::gpu_matter;
use glam::{Quat, Vec3};
use se_grains::Matter;
use se_render::GpuContext;
use se_render::grains::{
    GrainFrame, GrainPool, GrainRoom, GrainShape, GrainSolid, MOST_BIRTHS, PER_CELL,
};

const CELL: f32 = 0.025;
const TILES: [u32; 3] = [128, 24, 128];
const FLOOR: f32 = 0.4;
const DT: f32 = 1.0 / 60.0;
/// Images laissées de côté au début, le temps que tout se pose.
const WARM: usize = 60;

fn main() -> Result<()> {
    let images = std::env::args().nth(1).map_or(Ok(600), |n| n.parse())?;
    let gpu = GpuContext::new_headless()?;
    println!("carte : {}", gpu.adapter.get_info().name);
    for (name, matter) in [
        ("sable", Matter::sand().with_sound(10.0)),
        ("neige", Matter::snow().with_sound(15.0)),
        ("boue", Matter::mud()),
    ] {
        for all in [false, true] {
            run(&gpu, name, matter, images, all)?;
        }
    }
    Ok(())
}

fn run(gpu: &GpuContext, name: &str, matter: Matter, images: usize, all: bool) -> Result<()> {
    let room = GrainRoom {
        cell: CELL,
        tiles: TILES,
        grains: GRAINS,
        floor: [128; 2],
        floor_step: 0.1,
        floor_friction: if name == "boue" { -1.0 } else { 0.6 },
    };
    let mut pool = GrainPool::new(gpu, gpu_matter(&matter), room)
        .context("cette carte graphique ne peut pas calculer les grains")?;
    // Tous les grains restent, sinon le temps mesuré baisserait avec leur nombre.
    pool.keep_for(f32::MAX);
    pool.compute_all(all);
    let floor = vec![FLOOR; 128 * 128];
    // Une bande de 12 cm d'épaisseur, large de 1,2 m.
    let gap = CELL / PER_CELL.cbrt();
    let (deep, wide) = ((0.12 / gap) as usize, (1.2 / gap) as usize);
    let mut left: Vec<[f32; 4]> = (0..GRAINS as usize)
        .map(|k| {
            let (x, y, z) = (k % wide, k / wide % deep, k / (wide * deep));
            let p = Vec3::new(x as f32, y as f32, z as f32) + 0.5;
            (p * gap + Vec3::new(5.8, FLOOR, 1.0))
                .extend(0.0)
                .to_array()
        })
        .collect();
    let mut costs = Vec::new();
    for image in 0..images + WARM {
        let births: Vec<[f32; 4]> = left.drain(..left.len().min(MOST_BIRTHS)).collect();
        // Une roue de 33 cm qui va et vient à 3 m/s dans la bande.
        let time = image as f32 * DT;
        let speed = 3.0 * (time * 2.0).cos();
        let wheel = GrainSolid {
            shape: GrainShape::Wheel(0.33, 0.11),
            at: Vec3::new(6.4, FLOOR + 0.35, 2.5 + 1.5 * (time * 2.0).sin()),
            turn: Quat::IDENTITY,
            velocity: Vec3::Z * speed,
            spin: Vec3::X * speed / 0.33,
            friction: 0.7,
        };
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        let frame = GrainFrame {
            dt: DT,
            shift: Vec3::ZERO,
            floor: &floor,
            births: &births,
            solids: &[wheel],
        };
        let begun = Instant::now();
        pool.advance(gpu, &mut encoder, &frame);
        gpu.queue.submit([encoder.finish()]);
        gpu.device.poll(wgpu::PollType::wait_indefinitely())?;
        if image >= WARM {
            costs.push(begun.elapsed().as_secs_f64() * 1e3);
        }
    }
    let grains = pool.read(gpu).map_err(anyhow::Error::msg)?.len();
    let [packs, stirred] = pool.stirred(gpu).map_err(anyhow::Error::msg)?;
    costs.sort_by(f64::total_cmp);
    let mean = costs.iter().sum::<f64>() / costs.len().max(1) as f64;
    let at = |share: f64| costs[((costs.len() - 1) as f64 * share) as usize];
    println!(
        "{name}, {} : {grains} grains, {stirred} paquets sur {packs} ; {mean:.2} ms par image, médiane {:.2}, 95 % sous {:.2}",
        if all { "tout calculé" } else { "comme en jeu" },
        at(0.5),
        at(0.95),
    );
    Ok(())
}
