//! Poser une voie ferrée : hauteurs prises sur le terrain, ovale de départ pour un train
//! sans voie.

use bevy_ecs::world::World;
use glam::{Vec2, Vec3};

use super::rail::{MAX_RAIL_POINTS, Rail, RailTrack, Rails};
use super::train::Train;
use crate::ground::Ground;

/// Écartement standard (m).
pub const STANDARD_GAUGE: f32 = 1.435;
/// Dessus du rail au-dessus du sol : ballast, traverse et rail (m).
pub const BED: f32 = 0.7;
/// Distance entre deux points mesurés sur le terrain (m).
const SPACING: f32 = 20.0;
/// Un train se pose sur la voie la plus proche, à cette distance au plus (m).
pub const SNAP: f32 = 30.0;

/// Voie passant par `points` (x, z), posée sur le terrain ; les bosses sont adoucies.
///
/// # Errors
/// Points trop peu nombreux ou trop proches, écartement impossible.
pub fn on_ground(
    world: &World,
    points: &[Vec2],
    closed: bool,
    gauge: f32,
) -> Result<RailTrack, String> {
    let flat = points.iter().map(|p| Vec3::new(p.x, 0.0, p.y)).collect();
    let plan = Rail::new(&RailTrack::new(flat, closed, gauge)?);
    let most = (MAX_RAIL_POINTS - 1) as f32;
    let count = (plan.length / SPACING).ceil().clamp(3.0, most) as usize;
    let ground = crate::WorldGround::new(world, None);
    let last = if closed { count } else { count + 1 };
    let mut line: Vec<Vec3> = (0..last)
        .map(|i| {
            let p = plan.at(plan.length * i as f32 / count as f32);
            Vec3::new(p.x, ground.height(p.x, p.z) + BED, p.z)
        })
        .collect();
    // Une voie monte peu : moyennes glissantes sur une centaine de mètres.
    for _ in 0..12 {
        let old = line.clone();
        for (i, p) in line.iter_mut().enumerate() {
            let near = |step: isize| {
                let j = i as isize + step;
                if closed {
                    old[j.rem_euclid(last as isize) as usize].y
                } else {
                    old[j.clamp(0, last as isize - 1) as usize].y
                }
            };
            p.y = 0.25 * near(-1) + 0.5 * near(0) + 0.25 * near(1);
        }
    }
    RailTrack::new(line, closed, gauge)
}

/// Ovale qui passe par `at` dans la direction `yaw`, assez long pour `train` mètres.
#[must_use]
pub fn oval(at: Vec2, yaw: f32, train: f32) -> Vec<Vec2> {
    const RADIUS: f32 = 150.0;
    let half = (train * 0.6 + 40.0).max(120.0);
    let ahead = Vec2::new(-yaw.sin(), -yaw.cos());
    let left = Vec2::new(ahead.y, -ahead.x);
    let place = |along: f32, aside: f32| at + ahead * along + left * aside;
    // Tour à gauche : ligne droite, demi-tour, ligne droite, demi-tour.
    let mut out: Vec<Vec2> = [-1.0, -0.5, 0.0, 0.5]
        .iter()
        .map(|k| place(k * half, 0.0))
        .collect();
    let bend = |out: &mut Vec<Vec2>, start: f32, end: f32| {
        for i in 0..=8 {
            let a = std::f32::consts::PI * i as f32 / 8.0;
            let (sin, cos) = a.sin_cos();
            let way = end.signum();
            out.push(place(
                start + way * RADIUS * sin,
                RADIUS - way * RADIUS * cos,
            ));
        }
    };
    bend(&mut out, half, 1.0);
    out.extend([0.5, 0.0, -0.5].map(|k| place(k * half, 2.0 * RADIUS)));
    bend(&mut out, -half, -1.0);
    // Le dernier point est aussi le premier.
    out.pop();
    out
}

/// Position et cap du train posé au plus près de `at`, s'il y a une voie à portée.
#[must_use]
pub fn snap(rails: &Rails, at: Vec3, yaw: f32) -> Option<(Vec3, f32)> {
    let (rail, (s, _)) = rails
        .0
        .iter()
        .map(|r| {
            let (s, _) = r.nearest(at);
            let p = r.at(s);
            // La hauteur demandée ne compte pas : seule la carte vue de dessus.
            (r, (s, Vec2::new(p.x - at.x, p.z - at.z).length()))
        })
        .filter(|(_, (_, gap))| *gap <= SNAP)
        .min_by(|a, b| a.1.1.total_cmp(&b.1.1))?;
    let mut along = rail.tangent(s);
    if along.dot(Vec3::new(-yaw.sin(), 0.0, -yaw.cos())) < 0.0 {
        along = -along;
    }
    Some((rail.at(s), (-along.x).atan2(-along.z)))
}

/// Hauteur de l'origine de la locomotive au-dessus du rail.
#[must_use]
pub fn rise(train: &Train) -> f32 {
    train.cars.first().map_or(0.0, |c| -c.ground)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ground::{GroundResource, SimpleGround};

    #[test]
    fn the_default_loop_closes_smoothly() {
        let mut world = World::new();
        world.insert_resource(GroundResource::new(SimpleGround {
            base: 3.0,
            ..SimpleGround::flat()
        }));
        let at = Vec2::new(50.0, -20.0);
        for yaw in [0.0f32, 1.0, -2.5] {
            let track = on_ground(&world, &oval(at, yaw, 200.0), true, STANDARD_GAUGE).unwrap();
            let rail = Rail::new(&track);
            let (s, gap) = rail.nearest(Vec3::new(at.x, 3.0 + BED, at.y));
            assert!(gap < 0.1, "{gap}");
            assert!(rail.tangent(s).dot(Vec3::new(-yaw.sin(), 0.0, -yaw.cos())) > 0.99);
            let tight = (0..200)
                .map(|i| rail.curvature(rail.length * i as f32 / 200.0).abs())
                .fold(0.0, f32::max);
            assert!(tight < 1.0 / 100.0, "rayon minimal {}", 1.0 / tight);
            let (p, heading) =
                snap(&Rails(vec![rail.into()]), Vec3::new(at.x, 0.0, at.y), yaw).unwrap();
            assert!((p.y - 3.0 - BED).abs() < 0.01);
            assert!(crate::physics::wrap_angle(heading - yaw).abs() < 0.1);
        }
    }
}
