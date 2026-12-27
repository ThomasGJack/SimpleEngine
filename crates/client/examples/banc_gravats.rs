//! Banc de la phase 174 : 50 000 débris tombent et s'empilent sur la carte graphique.
//! `cargo run --release -p client --example banc_gravats [-- images [débris]]`.
//!
//! Critère : moins de 6 ms par image, recherche des contacts comprise, pendant la chute, le choc
//! et le tas qui se pose.

use std::time::Instant;

use anyhow::{Context, Result};
use glam::{EulerRot, Quat, Vec3};
use se_render::GpuContext;
use se_render::rubble::{Piece, RubbleFrame, RubblePool, RubbleRoom};

const DT: f32 = 1.0 / 60.0;
const SIDE: f32 = 40.0;
const FLOOR: u32 = 65;

/// Nombre de 0 à 1 qui ne dépend que de `i`.
fn luck(i: u32) -> f32 {
    let mut x = i.wrapping_mul(0x9e37_79b9) ^ 0x85eb_ca6b;
    for _ in 0..2 {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
    }
    (x >> 8) as f32 / (1u32 << 24) as f32
}

fn main() -> Result<()> {
    let number = |n: usize, usual: usize| std::env::args().nth(n).map_or(Ok(usual), |a| a.parse());
    let images = number(1, 900)?.max(10);
    let count = number(2, 50_000)? as u32;
    let gpu = GpuContext::new_headless()?;
    println!("carte : {}", gpu.adapter.get_info().name);
    let room = RubbleRoom {
        pieces: count,
        reach: 0.2 * 3f32.sqrt() / 2.0,
        floor: [FLOOR; 2],
        floor_corner: Vec3::ZERO,
        floor_step: SIDE / (FLOOR - 1) as f32,
        friction: 0.6,
        gravity: 9.81,
    };
    let mut pool = RubblePool::new(&gpu, room)
        .context("cette carte graphique ne peut pas calculer les gravats")?;
    // Une colonne de 10 m de côté lâchée d'un mètre : elle s'effondre en tas.
    let gap = 0.36;
    let row = (10.0 / gap) as u32;
    let births: Vec<Piece> = (0..count)
        .map(|i| {
            let (x, y, z) = (i % row, i / (row * row), i / row % row);
            let part = |k: u32| luck(i * 6 + k);
            Piece {
                at: Vec3::new(x as f32, y as f32, z as f32) * gap + Vec3::new(15.0, 1.0, 15.0),
                turn: Quat::from_euler(EulerRot::YXZ, part(0) * 6.0, part(1) * 6.0, part(2) * 6.0),
                half: 0.1 * Vec3::new(part(3), part(4), part(5)).map(|p| 0.4 + 0.6 * p),
                velocity: Vec3::ZERO,
                spin: Vec3::ZERO,
                density: 2300.0,
            }
        })
        .collect();
    let floor = vec![0.0; (FLOOR * FLOOR) as usize];
    let mut costs = Vec::with_capacity(images);
    for image in 0..=images {
        let first = image == 0;
        let frame = RubbleFrame {
            dt: if first { 0.0 } else { DT },
            floor: if first { &floor } else { &[] },
            solids: None,
            births: if first { &births } else { &[] },
        };
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        let begun = Instant::now();
        pool.advance(&gpu, &mut encoder, &frame);
        gpu.queue.submit([encoder.finish()]);
        gpu.device.poll(wgpu::PollType::wait_indefinitely())?;
        if !first {
            costs.push(begun.elapsed().as_secs_f64() * 1e3);
        }
    }
    // Par seconde simulée : la chute, le choc puis le tas ne coûtent pas la même chose.
    for (second, part) in costs.chunks(60).enumerate() {
        let mean = part.iter().sum::<f64>() / part.len() as f64;
        let most = part.iter().copied().fold(0.0, f64::max);
        println!("{second:3} s : {mean:6.2} ms par image, au plus {most:.2}");
    }
    costs.sort_by(f64::total_cmp);
    let at = |share: f64| costs[((costs.len() - 1) as f64 * share) as usize];
    println!(
        "{count} débris : médiane {:.2} ms, 95 % sous {:.2}, au plus {:.2}",
        at(0.5),
        at(0.95),
        at(1.0)
    );
    let end = pool.read(&gpu).map_err(anyhow::Error::msg)?;
    let mut speeds: Vec<f32> = end.iter().map(|p| p.velocity.length()).collect();
    speeds.sort_by(f32::total_cmp);
    let lost = end
        .iter()
        .filter(|p| p.at.y < -0.05 || !p.at.is_finite())
        .count();
    let top = end.iter().map(|p| p.at.y).fold(0.0, f32::max);
    println!(
        "à la fin : {} débris, {lost} perdus, sommet à {top:.2} m, vitesse médiane {:.3} m/s",
        end.len(),
        speeds.get(speeds.len() / 2).copied().unwrap_or(0.0)
    );
    Ok(())
}
