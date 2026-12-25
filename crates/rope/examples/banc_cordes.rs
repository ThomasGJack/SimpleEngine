//! Banc des cordes : durée d'un tick de 100 cordes actives, puis de 1 000 cordes au repos.
//!
//! `cargo run --release -p se_rope --example banc_cordes [fils]`

use std::time::Instant;

use glam::Vec3;
use se_core::Engine;
use se_ecs::{EntityId, Rope, RopeKind, Transform3d};
use se_physics::{BodyKind, Collider3d, ColliderShape3d, Physics3dConfig, RigidBody3d};
use se_rope::{Ropes, install_ropes};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    if let Some(n) = std::env::args().nth(1) {
        se_core::set_worker_threads(n.parse()?);
    }
    for (count, name) in [(0, "sans corde"), (100, "actives"), (1000, "au repos")] {
        let mut e = Engine::new(20.0)?;
        se_physics::install_physics3d(&mut e, Physics3dConfig::default())?;
        install_ropes(&mut e);
        let active = count == 100;
        for i in 0..count {
            let place = Vec3::new((i % 40) as f32 * 4.0, 10.0, (i / 40) as f32 * 8.0);
            let id = 10 + 2 * i as u64;
            let mut rope = Rope {
                kind: RopeKind::ALL[i % 3 + 1],
                length: Some(5.0),
                to_anchor: Vec3::new(3.0, 0.0, 0.0),
                ..Rope::default()
            };
            if active {
                // Une caisse qui se balance au bout : jamais au repos.
                let half = Vec3::splat(0.2);
                let mut collider = Collider3d::new(ColliderShape3d::Box { half_extents: half });
                collider.density = 600.0;
                e.world.spawn((
                    EntityId(id + 1),
                    Transform3d::at((place + Vec3::new(0.0, -2.8, 3.5)).as_dvec3()),
                    collider,
                    RigidBody3d::new(BodyKind::Dynamic),
                ));
                rope.to = Some(EntityId(id + 1));
                rope.to_anchor = Vec3::Y * 0.2;
            }
            e.world
                .spawn((EntityId(id), Transform3d::at(place.as_dvec3()), rope));
        }
        for t in 0..1000 {
            e.tick();
            if t >= 60 && (active || e.world.resource::<Ropes>().effort().2 == 0) {
                break;
            }
        }
        let mut times: Vec<f64> = Vec::new();
        for _ in 0..200 {
            let start = Instant::now();
            e.tick();
            times.push(start.elapsed().as_secs_f64() * 1000.0);
        }
        times.sort_by(f64::total_cmp);
        let ropes = e.world.resource::<Ropes>();
        println!(
            "{count} {name} : tick {:.3} ms (médiane), {:.3} ms (99 %) ; autour {:.3} ms, calcul {:.3?} ms ; {:?}",
            times[100],
            times[198],
            ropes.around_ms,
            ropes.spent_ms(),
            ropes.effort()
        );
    }
    Ok(())
}
