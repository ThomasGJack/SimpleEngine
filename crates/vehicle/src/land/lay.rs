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
    let rails = world.get_resource::<Rails>().cloned().unwrap_or_default();
    let mut flat: Vec<Vec3> = points.iter().map(|p| Vec3::new(p.x, 0.0, p.y)).collect();
    let ties = if closed {
        [None; 2]
    } else {
        tie(&rails, &mut flat, gauge)
    };
    let plan = Rail::new(&RailTrack::new(flat, closed, gauge)?);
    let most = (MAX_RAIL_POINTS - 1) as f32;
    // Une aiguille demande des points serrés, sinon la courbe quitte la voie d'un coup.
    let spacing = if ties.iter().any(Option::is_some) {
        SPACING / 4.0
    } else {
        SPACING
    };
    let count = (plan.length / spacing).ceil().clamp(3.0, most) as usize;
    let ground = crate::WorldGround::new(world, None);
    let last = if closed { count } else { count + 1 };
    let mut line: Vec<Vec3> = (0..last)
        .map(|i| {
            let p = plan.at(plan.length * i as f32 / count as f32);
            Vec3::new(p.x, ground.height(p.x, p.z) + BED, p.z)
        })
        .collect();
    // Une voie monte peu : moyennes glissantes sur une centaine de mètres.
    let passes = (12.0 * (SPACING / spacing).powi(2)) as usize;
    for _ in 0..passes {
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
    // Près d'une aiguille, elle est à la hauteur de l'autre voie.
    for (end, tied) in ties.iter().enumerate() {
        let Some((rail, at, way)) = tied.and_then(|(r, at, way)| Some((rails.0.get(r)?, at, way)))
        else {
            continue;
        };
        for (i, p) in line.iter_mut().enumerate() {
            let s = plan.length * i as f32 / count as f32;
            let d = if end == 0 { s } else { plan.length - s };
            let u = (d / BLEND).min(1.0);
            let level = rail.at(at + way * d.min(rail.length)).y;
            p.y = level + (p.y - level) * (u * u * (3.0 - 2.0 * u));
        }
    }
    RailTrack::new(line, closed, gauge)
}

/// Un bout tracé à cette distance d'une voie, au plus, s'y raccorde (m).
const TIE: f32 = 6.0;
/// Longueur où une voie déviée garde l'alignement de l'autre (m).
const LEAD: f32 = 12.0;
/// Longueur du raccord de hauteur (m).
const BLEND: f32 = 80.0;

/// Raccorde les bouts de `line` aux voies voisines par un aiguillage : voie, abscisse et sens
/// du départ de chaque bout raccordé.
fn tie(rails: &Rails, line: &mut Vec<Vec3>, gauge: f32) -> [Option<(usize, f32, f32)>; 2] {
    let mut out = [None; 2];
    for (end, tied) in out.iter_mut().enumerate() {
        if line.len() < 2 {
            break;
        }
        if end == 1 {
            line.reverse();
        }
        let (foot, next) = (line[0], line[1]);
        let flat = |p: Vec3| p.with_y(0.0);
        let near = rails
            .0
            .iter()
            .enumerate()
            .filter(|(_, r)| (r.gauge - gauge).abs() < 0.01)
            .filter_map(|(i, r)| {
                let (s, _) = r.nearest_flat(foot);
                let gap = flat(r.at(s)).distance(foot);
                (gap <= TIE).then_some((i, r, s, gap))
            })
            .min_by(|a, b| a.3.total_cmp(&b.3));
        if let Some((i, rail, s, _)) = near {
            let way = if flat(rail.tangent(s)).dot(next - foot) < 0.0 {
                -1.0
            } else {
                1.0
            };
            line[0] = flat(rail.at(s));
            let lead = flat(rail.at(s + way * LEAD));
            if lead.distance(next) > 1.0 {
                line.insert(1, lead);
            }
            *tied = Some((i, s, way));
        }
        if end == 1 {
            line.reverse();
        }
    }
    out
}

/// Écart entre une voie et sa voie d'évitement (m).
const SIDE_GAP: f32 = 5.0;
/// Longueur pour passer d'une voie à l'autre (m) : 270 m de rayon, 120 km/h sans danger.
const RAMP: f32 = 90.0;
/// Voie d'évitement la plus courte (m).
pub const SHORTEST_SIDING: f32 = 260.0;

/// Voie d'évitement de `rail`, longue de `length` mètres (bornée à la place qu'il y a),
/// à partir du point de la voie le plus proche de `from`, ou au milieu. `right` : du côté
/// droit dans le sens des abscisses croissantes.
///
/// # Errors
/// Voie trop courte.
pub fn siding(
    rail: &Rail,
    from: Option<Vec2>,
    length: f32,
    right: bool,
) -> Result<Vec<Vec2>, String> {
    let most = rail.length - 30.0;
    if most < SHORTEST_SIDING {
        return Err(format!(
            "voie de {:.0} m trop courte pour un évitement : il faut au moins {:.0} m",
            rail.length,
            SHORTEST_SIDING + 30.0
        ));
    }
    let length = length.clamp(SHORTEST_SIDING, most);
    let start = from.map_or(0.5 * (rail.length - length), |p| {
        rail.nearest_flat(Vec3::new(p.x, 0.0, p.y)).0
    });
    let start = if rail.closed {
        start
    } else {
        start.clamp(15.0, rail.length - length - 15.0)
    };
    let side = if right { -SIDE_GAP } else { SIDE_GAP };
    let count = (length / 15.0).round() as usize;
    Ok((0..=count)
        .map(|i| {
            let d = length * i as f32 / count as f32;
            // Les 12 premiers mètres suivent la voie : c'est l'aiguille.
            let u = ((d.min(length - d) - LEAD) / RAMP).clamp(0.0, 1.0);
            let ahead = rail.tangent(start + d).with_y(0.0).normalize_or_zero();
            let left = Vec3::new(ahead.z, 0.0, -ahead.x);
            let p = rail.at(start + d) + left * side * u * u * (3.0 - 2.0 * u);
            Vec2::new(p.x, p.z)
        })
        .collect())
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
