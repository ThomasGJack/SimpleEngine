//! Petits volumes : des gouttes qui se repoussent pour garder leur volume (fluides par positions,
//! Macklin et Müller, 2013). Chaque paroi compte comme du liquide dans le noyau : une goutte s'y
//! appuie à la bonne distance, sans couche tassée contre les bords.

use std::collections::HashMap;
use std::f32::consts::PI;

use glam::{IVec3, Vec3};
use se_physics::{NearPoint, NearSolid};

use super::Droplet;

/// Pas de calcul par tick.
const SUBSTEPS: u32 = 5;
const ITERATIONS: usize = 4;
/// Assouplissement de la contrainte, rapporté à son échelle.
const SOFT: f32 = 0.02;
/// Densité de l'air (kg/m³) et traînée d'une sphère.
const AIR: f32 = 1.2;
const SPHERE_DRAG: f32 = 0.47;
/// Frottement turbulent d'un film sur une paroi.
const SKIN: f32 = 0.01;
/// Plus grande vitesse calculée (m/s).
const FASTEST: f32 = 60.0;
/// Gouttes par lot de calcul.
const CHUNK: usize = 64;

/// Liquide d'une goutte.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Matter {
    /// Densité (kg/m³).
    pub density: f32,
    /// Viscosité cinématique (m²/s).
    pub viscosity: f32,
}

/// Goutte en cours de calcul.
#[derive(Debug, Clone, Copy)]
pub(super) struct Moving {
    pub drop: Droplet,
    pub matter: Matter,
    /// Groupe d'où elle vient.
    pub owner: usize,
    /// Position au début du sous-pas, et vitesse avant les contacts.
    from: Vec3,
    impact: Vec3,
    /// Côté du cube de même volume.
    side: f32,
}

impl Moving {
    pub fn new(drop: Droplet, matter: Matter, owner: usize) -> Self {
        Self {
            drop,
            matter,
            owner,
            from: drop.at,
            impact: drop.velocity,
            side: drop.volume.cbrt(),
        }
    }

    fn mass(&self) -> f32 {
        self.matter.density * self.drop.volume
    }
}

/// Paroi proche d'une goutte, prise pour un plan le temps d'un sous-pas.
#[derive(Clone, Copy)]
struct Plane {
    solid: u32,
    point: Vec3,
    normal: Vec3,
}

/// Poussée reçue par un solide.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Shove {
    pub solid: usize,
    pub impulse: Vec3,
    pub at: Vec3,
}

/// Part du noyau de rayon `h` qui dépasse un plan situé à la distance `d`, et sa dérivée.
fn beyond(d: f32, h: f32) -> (f32, f32) {
    let q = (d / h).clamp(-1.0, 1.0);
    // 315/256 ∫ (1 − z²)⁴ dz, de q à 1.
    let q2 = q * q;
    let primitive = q * (1.0 + q2 * (-4.0 / 3.0 + q2 * (6.0 / 5.0 + q2 * (-4.0 / 7.0 + q2 / 9.0))));
    let w = 1.0 - q2;
    let scale = 315.0 / 256.0;
    (0.5 - scale * primitive, -scale * w * w * w * w / h)
}

fn kernel(r2: f32, h: f32) -> f32 {
    let w = (h * h - r2).max(0.0);
    315.0 / (64.0 * PI * h.powi(9)) * w * w * w
}

/// Dérivée du noyau par rapport à la distance (forme pointue : deux gouttes se repoussent même
/// très proches).
fn steepness(r: f32, h: f32) -> f32 {
    let w = (h - r).max(0.0);
    -45.0 / (PI * h.powi(6)) * w * w
}

/// Paroi devant une goutte. Déjà un peu entrée dans le solide, elle garde la paroi par où elle est
/// arrivée : la plus proche pourrait être celle de l'autre côté.
fn facing(solid: &NearSolid, m: &Moving, back: f32) -> Option<NearPoint> {
    let here = solid.nearest(m.drop.at, back);
    if here.is_some_and(|n| n.distance > 0.0) {
        return here;
    }
    let before = solid.nearest(m.from, back);
    if before.is_some_and(|n| n.distance > 0.0) {
        before
    } else {
        here.or(before)
    }
}

/// Voisines de chaque goutte, à la suite.
#[derive(Default)]
struct Neighbours(Vec<Vec<u32>>);

fn neighbours(cloud: &[Moving]) -> Neighbours {
    let widest = cloud.iter().map(|m| m.side).fold(1e-4, f32::max);
    let cell = 2.0 * widest;
    let key = |p: Vec3| (p / cell).floor().as_ivec3();
    let mut grid: HashMap<IVec3, Vec<u32>> = HashMap::new();
    for (i, m) in cloud.iter().enumerate() {
        grid.entry(key(m.drop.at)).or_default().push(i as u32);
    }
    let lists = se_core::par_map(cloud, CHUNK, |i, m| {
        let home = key(m.drop.at);
        let mut out = Vec::with_capacity(32);
        for z in -1..=1 {
            for y in -1..=1 {
                for x in -1..=1 {
                    for j in grid
                        .get(&(home + IVec3::new(x, y, z)))
                        .into_iter()
                        .flatten()
                    {
                        let other = &cloud[*j as usize];
                        // Un peu plus loin que le noyau : elles bougent pendant le sous-pas.
                        let reach = (m.side + other.side) * 1.1;
                        if *j as usize != i
                            && m.drop.at.distance_squared(other.drop.at) < reach * reach
                        {
                            out.push(*j);
                        }
                    }
                }
            }
        }
        out
    });
    Neighbours(lists)
}

/// Avance les gouttes de `dt` secondes. `sink` dit si une goutte rejoint une eau plus grande :
/// elle est alors retirée et rendue, avec sa vitesse d'arrivée.
pub(super) fn step(
    cloud: &mut Vec<Moving>,
    solids: &[NearSolid],
    gravity: Vec3,
    dt: f32,
    sink: &(dyn Fn(&Moving) -> bool + Sync),
) -> (Vec<Moving>, Vec<Shove>) {
    let mut sunk = Vec::new();
    let mut shoves: Vec<Shove> = Vec::new();
    let h = dt / SUBSTEPS as f32;
    for n in 0..SUBSTEPS {
        let back = h * (SUBSTEPS - 1 - n) as f32;
        substep(cloud, solids, (gravity, h, back), &mut shoves);
        cloud.retain(|m| {
            let gone = sink(m);
            if gone {
                let mut m = *m;
                m.drop.velocity = m.impact;
                sunk.push(m);
            }
            !gone
        });
    }
    (sunk, shoves)
}

fn substep(
    cloud: &mut [Moving],
    solids: &[NearSolid],
    (gravity, h, back): (Vec3, f32, f32),
    shoves: &mut Vec<Shove>,
) {
    se_core::par_for_each_mut(cloud, CHUNK, |_, m| {
        let drag = 0.5 * AIR * SPHERE_DRAG * m.side * m.side * m.drop.velocity.length() / m.mass();
        let v = (m.drop.velocity + gravity * h) / (1.0 + drag * h);
        m.impact = v.clamp_length_max(FASTEST);
        m.from = m.drop.at;
        m.drop.at += m.impact * h;
        // Une goutte rapide ne traverse pas une paroi fine.
        if m.impact.length() * h > 0.25 * m.side {
            let mut first = 1.0;
            let mut stop = m.drop.at;
            for solid in solids
                .iter()
                .filter(|s| s.within(m.from, m.side + m.impact.length() * h))
            {
                if let Some((t, normal)) = solid.crossing(m.from, m.drop.at, back)
                    && t < first
                {
                    first = t;
                    stop = m.from.lerp(m.drop.at, t) + normal * 0.25 * m.side;
                }
            }
            m.drop.at = stop;
        }
    });
    let near = neighbours(cloud);
    let planes = se_core::par_map(cloud, CHUNK, |_, m| {
        let reach = 2.0 * m.side;
        let mut out: Vec<Plane> = Vec::new();
        for (i, solid) in solids.iter().enumerate() {
            if solid.within(m.drop.at, reach)
                && let Some(near) = facing(solid, m, back)
                && near.distance < reach
            {
                out.push(Plane {
                    solid: i as u32,
                    point: near.point,
                    normal: near.normal,
                });
            }
        }
        out
    });
    for _ in 0..ITERATIONS {
        let pressures = se_core::par_map(cloud, CHUNK, |i, m| {
            pressure(cloud, m, &near.0[i], &planes[i])
        });
        let moves = se_core::par_map(cloud, CHUNK, |i, m| {
            let mut push = Vec3::ZERO;
            for j in &near.0[i] {
                let other = &cloud[*j as usize];
                let away = m.drop.at - other.drop.at;
                let r = away.length();
                let reach = m.side + other.side;
                if r >= reach {
                    continue;
                }
                let dir = if r > 1e-6 {
                    away / r
                } else {
                    // Deux gouttes au même endroit se séparent, l'une en haut, l'autre en bas.
                    Vec3::Y * if (i as u32) < *j { 1.0 } else { -1.0 }
                };
                let share =
                    pressures[i] * other.drop.volume + pressures[*j as usize] * m.drop.volume;
                push += dir * share * steepness(r, reach);
            }
            for plane in &planes[i] {
                let d = (m.drop.at - plane.point).dot(plane.normal);
                push += plane.normal * pressures[i] * beyond(d, 2.0 * m.side).1;
            }
            push / m.mass()
        });
        se_core::par_for_each_mut(cloud, CHUNK, |i, m| {
            m.drop.at += moves[i].clamp_length_max(0.5 * m.side);
            for plane in &planes[i] {
                let d = (m.drop.at - plane.point).dot(plane.normal);
                let least = 0.25 * m.side;
                if d < least {
                    m.drop.at += plane.normal * (least - d);
                }
            }
        });
    }
    // Vitesses : ce qui a vraiment été parcouru, puis frottements.
    se_core::par_for_each_mut(cloud, CHUNK, |_, m| {
        m.drop.velocity = ((m.drop.at - m.from) / h).clamp_length_max(FASTEST);
    });
    let dragged = se_core::par_map(cloud, CHUNK, |i, m| {
        let mut change = Vec3::ZERO;
        for j in &near.0[i] {
            let other = &cloud[*j as usize];
            let away = m.drop.at - other.drop.at;
            let r = away.length();
            let reach = m.side + other.side;
            if r < reach {
                // Diffusion de la vitesse (Morris et al., 1997).
                let rate = 2.0 * m.matter.viscosity * other.drop.volume * -steepness(r, reach)
                    / (r + 0.01 * reach);
                change += (other.drop.velocity - m.drop.velocity) * (rate * h).min(0.05);
            }
        }
        let mut v = m.drop.velocity + change;
        for plane in &planes[i] {
            let d = (m.drop.at - plane.point).dot(plane.normal);
            if d < 0.8 * m.side {
                let wall = solids[plane.solid as usize].velocity_at(plane.point);
                let slip = (v - wall).reject_from_normalized(plane.normal);
                // Film mince : 3ν/e², plus un frottement turbulent.
                let grip =
                    3.0 * m.matter.viscosity / (m.side * m.side) + SKIN * slip.length() / m.side;
                v -= slip * (1.0 - 1.0 / (1.0 + grip * h));
            }
        }
        v
    });
    for (i, (m, v)) in cloud.iter_mut().zip(dragged).enumerate() {
        m.drop.velocity = v;
        // Ce que la goutte a perdu contre une paroi, le solide le reçoit.
        if let Some(plane) = planes[i].iter().find(|p| solids[p.solid as usize].dynamic) {
            let d = (m.drop.at - plane.point).dot(plane.normal);
            if d < 0.8 * m.side {
                shoves.push(Shove {
                    solid: plane.solid as usize,
                    impulse: plane.normal * (m.impact - v).dot(plane.normal).min(0.0) * m.mass(),
                    at: plane.point,
                });
            }
        }
    }
}

/// Ce qui repousse une goutte trop serrée (multiplicateur de sa contrainte de volume).
fn pressure(cloud: &[Moving], m: &Moving, near: &[u32], planes: &[Plane]) -> f32 {
    let mut filled = m.drop.volume * kernel(0.0, 2.0 * m.side);
    let mut own = Vec3::ZERO;
    let mut others = 0.0;
    for j in near {
        let other = &cloud[*j as usize];
        let away = m.drop.at - other.drop.at;
        let r2 = away.length_squared();
        let reach = m.side + other.side;
        if r2 >= reach * reach {
            continue;
        }
        let r = r2.sqrt();
        filled += other.drop.volume * kernel(r2, reach);
        let slope = other.drop.volume * steepness(r, reach);
        own += away / r.max(1e-6) * slope;
        others += slope * slope / other.mass();
    }
    for plane in planes {
        let d = (m.drop.at - plane.point).dot(plane.normal);
        let (part, slope) = beyond(d, 2.0 * m.side);
        filled += part;
        own += plane.normal * slope;
    }
    let excess = filled - 1.0;
    if excess <= 0.0 {
        return 0.0;
    }
    let soft = SOFT / (m.mass() * m.side * m.side);
    -excess / (own.length_squared() / m.mass() + others + soft)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_of_the_kernel_is_behind_a_touching_plane() {
        assert!((beyond(0.0, 1.0).0 - 0.5).abs() < 1e-4);
        assert!(beyond(1.0, 1.0).0.abs() < 1e-4);
        assert!((beyond(-1.0, 1.0).0 - 1.0).abs() < 1e-4);
        let e = 1e-3;
        let measured = (beyond(0.3 + e, 1.0).0 - beyond(0.3 - e, 1.0).0) / (2.0 * e);
        assert!((measured - beyond(0.3, 1.0).1).abs() < 1e-2);
    }

    /// Un cube de gouttes bien rangées remplit exactement son volume : rien ne le pousse.
    #[test]
    fn a_lattice_is_at_rest() {
        let side = 0.02;
        let matter = Matter {
            density: 1000.0,
            viscosity: 1e-6,
        };
        let mut cloud = Vec::new();
        for i in 0..343 {
            let at = Vec3::new((i % 7) as f32, (i / 7 % 7) as f32, (i / 49) as f32) * side;
            let drop = Droplet {
                at,
                velocity: Vec3::ZERO,
                volume: side * side * side,
            };
            cloud.push(Moving::new(drop, matter, 0));
        }
        let near = neighbours(&cloud);
        let middle = 3 + 7 * 3 + 49 * 3;
        let filled: f32 = near.0[middle]
            .iter()
            .map(|j| {
                let d = cloud[middle]
                    .drop
                    .at
                    .distance_squared(cloud[*j as usize].drop.at);
                side.powi(3) * kernel(d, 2.0 * side)
            })
            .sum::<f32>()
            + side.powi(3) * kernel(0.0, 2.0 * side);
        assert!((filled - 1.0).abs() < 0.03, "{filled}");
    }
}
