//! L'essai de référence : 60 personnes passent une porte, comme dans l'expérience de Seyfried et
//! al. (2007). Partagé par les tests et le tableau de fidélité.

use glam::{Vec2, Vec3};
use se_command::{EntityId, assign_ids};
use se_core::Engine;
use se_ecs::Transform3d;

use super::person::{NavAlarm, NavExit, NavPress};
use super::step::press_overlap;
use crate::{
    CrowdSettings, NavConfig, NavObstacle, ObstacleShape, Rng, build_nav_world, install_nav,
};

/// Longueur du passage, et place du groupe qui attend devant (m) : 3,3 personnes par m².
const LONG_M: f32 = 2.8;
const APART_M: f32 = 0.55;
/// Là où l'on compte les gens (m après l'entrée).
const LINE_M: f32 = 0.4;
/// Durée au plus : deux minutes.
const MAX_TICKS: u32 = 2400;

/// Ce que mesure un passage de porte.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PressDoor {
    /// Personnes par mètre de largeur et par seconde.
    pub flow: f32,
    /// Densité dans le mètre devant la porte et dans le passage, en régime établi (pers/m²).
    pub density: [f32; 2],
    /// Pire enfoncement entre deux corps, et dans un mur (m).
    pub overlap: (f32, f32),
    /// Chutes.
    pub falls: u32,
}

/// Fait passer `people` personnes calmes par une porte de `width` mètres. `None` : quelqu'un
/// n'est pas passé en deux minutes.
#[must_use]
pub fn press_door(width: f32, people: usize, seed: u64) -> Option<PressDoor> {
    let mut engine = Engine::new(20.0).ok()?;
    install_nav(&mut engine).ok()?;
    let config = NavConfig {
        min: [-12.0, -14.0],
        max: [12.0, 14.0],
        ..NavConfig::default()
    };
    build_nav_world(&mut engine.world, config, CrowdSettings::default()).ok()?;
    let half = width / 2.0;
    let place = |x: f32, z: f32| Transform3d {
        translation: Vec3::new(x, 0.0, z),
        ..Transform3d::default()
    };
    // La salle est du côté −Z, le passage va de z = 0 à `LONG_M`.
    for side in [-1.0_f32, 1.0] {
        let shape = ObstacleShape::Box {
            half_extents: [(10.0 - half) / 2.0, LONG_M / 2.0],
        };
        engine.world.spawn((
            place(side * (10.0 + half) / 2.0, LONG_M / 2.0),
            NavObstacle { shape, height: 0.0 },
        ));
    }
    let exit = NavExit {
        width: 6.0,
        main: true,
        ..NavExit::default()
    };
    engine.world.spawn((place(0.0, 7.0), exit));
    engine.world.spawn(NavAlarm {
        active: true,
        hurry: 0.0,
        reaction: 0.0,
        ..NavAlarm::default()
    });
    let mut rng = Rng::new(seed);
    for i in 0..people {
        let (x, z) = ((i % 8) as f32, (i / 8) as f32);
        let spot = Vec2::new(
            (x - 3.5) * APART_M + rng.range(-0.04, 0.04),
            -1.0 - z * APART_M + rng.range(-0.04, 0.04),
        );
        let press = NavPress {
            speed: (1.34 + 0.2 * (rng.range(-1.0, 1.0) + rng.range(-1.0, 1.0))).max(0.8),
            yaw: std::f32::consts::PI,
            ..NavPress::default()
        };
        engine.world.spawn((place(spot.x, spot.y), press));
    }
    assign_ids(&mut engine.world, &engine.registry);

    let (mut first, mut last, mut crossed) = (0.0, 0.0, 0);
    let (mut front, mut inside, mut ticks) = (0.0, 0.0, 0.0_f32);
    let mut overlap = (0.0_f32, 0.0_f32);
    let mut before: Vec<(u64, f32)> = Vec::new();
    for tick in 0..MAX_TICKS {
        engine.tick();
        let mut query = engine
            .world
            .query_filtered::<(&EntityId, &Transform3d), se_ecs::query::With<NavPress>>();
        let mut now: Vec<(u64, f32, f32)> = query
            .iter(&engine.world)
            .map(|(id, t)| (id.0, t.translation.x, t.translation.z))
            .collect();
        now.sort_by_key(|n| n.0);
        let time = tick as f32 * 0.05;
        for &(id, _, z) in &now {
            if let Ok(k) = before.binary_search_by_key(&id, |b| b.0)
                && before[k].1 < LINE_M
                && z >= LINE_M
            {
                if crossed == 0 {
                    first = time;
                }
                crossed += 1;
                last = time;
            }
        }
        // Régime établi : du dixième au quarantième passage sur soixante.
        if (people / 6..people * 2 / 3).contains(&crossed) {
            let count = |low: f32, high: f32, wide: f32| {
                now.iter()
                    .filter(|(_, x, z)| x.abs() < wide && *z > low && *z < high)
                    .count() as f32
            };
            inside += count(0.0, LONG_M, half) / (LONG_M * width);
            front += count(-1.0, 0.0, 0.5);
            ticks += 1.0;
        }
        before = now.into_iter().map(|(id, _, z)| (id, z)).collect();
        let (bodies, walls) = press_overlap(&mut engine.world);
        overlap = (overlap.0.max(bodies), overlap.1.max(walls));
        if crossed == people {
            break;
        }
    }
    if crossed < people || last <= first {
        return None;
    }
    let mut alarms = engine.world.query::<&NavAlarm>();
    let falls = alarms.iter(&engine.world).map(|a| a.falls).sum();
    Some(PressDoor {
        flow: (crossed - 1) as f32 / (last - first) / width,
        density: [front / ticks.max(1.0), inside / ticks.max(1.0)],
        overlap,
        falls,
    })
}
