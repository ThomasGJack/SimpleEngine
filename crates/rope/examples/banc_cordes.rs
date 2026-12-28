//! Banc des cordes : durée d'un tick de 100 cordes actives, de 1 000 cordes au repos, puis d'un pont
//! suspendu de 200 m où roulent dix voitures.
//!
//! `cargo run --release -p se_rope --example banc_cordes [fils] [actives]`

use std::time::Instant;

use glam::Vec3;
use se_core::Engine;
use se_ecs::{EntityId, Rope, RopeKind, SuspensionBridge, Transform3d};
use se_physics::{
    BodyKind, Collider3d, ColliderShape3d, KinematicMass, Physics3dConfig, RigidBody3d,
};
use se_rope::{Bridges, Ropes, install_ropes};

/// Dit si la durée médiane d'un tick (ms) tient dans l'objectif de la phase 205.
fn verdict(what: &str, median: f64, goal: f64) {
    let held = if median < goal { "TENU" } else { "MANQUÉ" };
    println!("  => {what} : {median:.3} ms pour {goal} ms, objectif {held}");
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    if let Some(n) = std::env::args().nth(1) {
        se_core::set_worker_threads(n.parse()?);
    }
    // « actives » : ce cas seulement, pour un profileur.
    let only = std::env::args().nth(2);
    for (count, name) in [(0, "sans corde"), (100, "actives"), (1000, "au repos")] {
        if only.as_ref().is_some_and(|o| o != name) {
            continue;
        }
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
        let (mut spent, mut work) = ([0.0_f32; 4], [0_u64; 2]);
        for _ in 0..200 {
            let start = Instant::now();
            e.tick();
            times.push(start.elapsed().as_secs_f64() * 1000.0);
            let ropes = e.world.resource::<Ropes>();
            let [ready, solve, back] = ropes.spent_ms();
            for (sum, part) in spent.iter_mut().zip([ropes.around_ms, ready, solve, back]) {
                *sum += part / 200.0;
            }
            let (points, steps, _) = ropes.effort();
            work = [work[0] + points, work[1] + u64::from(steps)];
        }
        times.sort_by(f64::total_cmp);
        println!(
            "{count} {name} : tick {:.3} ms (médiane), {:.3} ms (99 %) ; en moyenne autour, \
             préparation, calcul, retour : {spent:.3?} ms ; points x passages, pas : {:?}",
            times[100],
            times[198],
            work.map(|w| w / 200),
        );
        match count {
            100 => verdict("100 cordes actives", times[100], 1.0),
            1000 => verdict("1000 cordes au repos", times[100], 0.05),
            _ => {}
        }
        // Où en sont trois caisses : deux versions du calcul se comparent à ces chiffres.
        for id in [11_u64, 111, 209].into_iter().filter(|_| active) {
            let mut all = e.world.query::<(&EntityId, &Transform3d)>();
            if let Some((_, at)) = all.iter(&e.world).find(|(x, _)| x.0 == id) {
                println!("    caisse {id} : {:.9}", at.translation);
            }
        }
    }
    if only.is_some() {
        return Ok(());
    }
    bridge()
}

fn bridge() -> Result<(), Box<dyn std::error::Error>> {
    let mut e = Engine::new(20.0)?;
    se_physics::install_physics3d(&mut e, Physics3dConfig::default())?;
    install_ropes(&mut e);
    let mut b = SuspensionBridge {
        span: 200.0,
        ..SuspensionBridge::default()
    };
    let p = se_rope::bridge::plan(&b)?;
    let half = Vec3::new(p.bay as f32, p.thickness as f32, p.width as f32) * 0.5;
    for i in 0..p.bays {
        let id = EntityId(100 + i as u64);
        let x = (i as f32 + 0.5) * p.bay as f32 - 100.0;
        e.world.spawn((
            id,
            Transform3d::from_xyz(x, 20.0, 0.0),
            Collider3d::new(ColliderShape3d::Box { half_extents: half }),
            RigidBody3d::new(BodyKind::Kinematic),
        ));
        b.panels.push(id);
    }
    let bridge = (EntityId(99), Transform3d::from_xyz(0.0, 20.0, 0.0), b);
    let bridge = e.world.spawn(bridge).id();
    let size = Vec3::new(2.2, 0.7, 0.9);
    let cars: Vec<_> = (0..10)
        .map(|i| {
            let side = if i % 2 == 0 { 1.7 } else { -1.7 };
            let at = Vec3::new(i as f32 * 18.0 - 90.0, 20.7 + half.y, side);
            e.world
                .spawn((
                    Transform3d::at(at.as_dvec3()),
                    Collider3d::new(ColliderShape3d::Box { half_extents: size }),
                    RigidBody3d::new(BodyKind::Kinematic),
                    KinematicMass(1500.0),
                ))
                .id()
        })
        .collect();
    let (mut times, mut own) = (Vec::new(), Vec::new());
    for t in 0..260 {
        for car in &cars {
            if let Some(mut at) = e.world.get_mut::<Transform3d>(*car) {
                let step = at.translation.z.signum() * 0.8;
                at.translation.x = (at.translation.x + step + 300.0) % 200.0 - 100.0;
            }
        }
        let start = Instant::now();
        e.tick();
        if t >= 60 {
            times.push(start.elapsed().as_secs_f64() * 1000.0);
            own.push(f64::from(e.world.resource::<Bridges>().last_ms));
        }
    }
    times.sort_by(f64::total_cmp);
    own.sort_by(f64::total_cmp);
    let report = e.world.resource::<Bridges>().report(bridge);
    println!(
        "pont de 200 m, dix voitures : tick {:.3} ms (médiane), {:.3} ms (99 %) ; pont seul {:.3} ms ; {:?} kg, {:?} m",
        times[100],
        times[198],
        own[100],
        report.as_ref().map(|r| r.carried_kg),
        report.as_ref().map(|r| r.dip)
    );
    verdict("pont de 200 m et dix voitures", times[100], 1.0);
    Ok(())
}
