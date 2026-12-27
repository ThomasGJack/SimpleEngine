//! Verre que l'on porte (phase 201) : le liquide penche quand le récipient penche ou accélère,
//! se balance à sa vraie période, et ce qui dépasse le bord tombe.
//!
//! La surface est le plan perpendiculaire à la pesanteur ressentie. Elle rejoint ce plan comme un
//! pendule : premier mode d'un récipient rond, ω² = g·k·tanh(k·h), k = 1,841/R (Ibrahim, *Liquid
//! Sloshing Dynamics*, 2005) ; c'est lui qui fait déborder le café de qui marche (Mayer et
//! Krechetnikov, *Physical Review E* 85, 2012).

use glam::{DVec3, Vec2, Vec3};
use se_command::EntityId;
use se_ecs::component::Component;
use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_ecs::{LiquidFlow, LiquidTank, Name, Transform3d};
use serde::{Deserialize, Serialize};

use crate::LiquidDrops;

/// Première racine de J₁′ : balancement d'un côté à l'autre.
const FIRST_MODE: f32 = 1.841;
/// Amortissement d'une petite tasse d'eau (part de l'amortissement critique).
const DAMPING: f32 = 0.05;
/// Pente au-delà de laquelle la surface n'est plus un plan (tangente).
const STEEPEST: f32 = 6.0;
/// Un liquide renversé ne forme des gouttes qu'à partir de ce volume (m³) : un millilitre.
const DROP: f64 = 1e-6;
/// Distance où deux liquides renversés rejoignent la même flaque (m), et largeur de la flaque.
const PUDDLE: f32 = 1.5;

/// Récipient ouvert : posé à côté d'un [`LiquidTank`], il laisse sortir ce qui déborde.
#[derive(Component, Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct OpenVessel {
    /// Pente de la surface dans le repère du récipient (X, Z). Écrite par la simulation.
    pub slope: Vec2,
    /// Vitesse de cette pente (1/s).
    pub rate: Vec2,
    /// Volume renversé depuis le début (m³).
    pub spilled: f64,
    /// Volume renversé qui n'est pas encore tombé (m³).
    #[serde(skip)]
    pub waiting: f64,
    /// Place et vitesse au tick précédent.
    #[serde(skip)]
    last: Option<(DVec3, Option<Vec3>)>,
}

impl OpenVessel {
    /// Avance la surface de `dt` vers la pente `goal`, exactement, sous la pesanteur `gravity`.
    fn swing(&mut self, goal: Vec2, gravity: f32, radius: f32, depth: f32, dt: f32) {
        let k = FIRST_MODE / radius.max(1e-3);
        let pace = (gravity * k * (k * depth.max(1e-4)).tanh()).sqrt();
        let fade = DAMPING * pace;
        let turn = pace * (1.0 - DAMPING * DAMPING).sqrt();
        let (sin, cos) = (turn * dt).sin_cos();
        let off = self.slope - goal;
        let pull = (self.rate + off * fade) / turn;
        let left = (-fade * dt).exp();
        self.slope = goal + (off * cos + pull * sin) * left;
        self.rate = ((pull * turn - off * fade) * cos - (off * turn + pull * fade) * sin) * left;
        self.slope = self.slope.clamp_length_max(STEEPEST);
    }
}

/// Part du volume d'un récipient de demi-largeurs `half` (en multiples de sa hauteur) qui reste
/// sous une surface de pente `slope` arrêtée au bord.
fn kept(half: Vec2, slope: Vec2) -> f32 {
    let rise = slope.abs().dot(half);
    if rise <= 0.5 {
        // Le fond est partout couvert : la surface moyenne passe au milieu.
        return 1.0 - rise;
    }
    const N: usize = 24;
    let middle = |i: usize| (i as f32 + 0.5) / N as f32 * 2.0 - 1.0;
    let mut sum = 0.0;
    for i in 0..N {
        for j in 0..N {
            let at = half * Vec2::new(middle(i), middle(j));
            sum += (1.0 - rise + slope.dot(at)).clamp(0.0, 1.0);
        }
    }
    sum / (N * N) as f32
}

/// Un pas de tous les récipients ouverts.
pub(crate) fn step(world: &mut World, dt: f32, gravity: Vec3) {
    let mut query = world.query::<(Entity, &OpenVessel, &LiquidTank, &Transform3d)>();
    let mut all: Vec<(Entity, OpenVessel, LiquidTank, Transform3d)> = query
        .iter(world)
        .map(|(e, v, tank, t)| (e, *v, tank.clone(), *t))
        .collect();
    all.sort_unstable_by_key(|(e, ..)| *e);
    for (entity, old, mut tank, t) in all {
        let mut vessel = old;
        let size = Vec3::from(tank.size);
        let turn = t.quat();
        let up = turn * Vec3::Y;
        // Accélération du milieu du récipient.
        let at = t.position() + (up * 0.5 * size.y).as_dvec3();
        let velocity = vessel.last.map(|(p, _)| (at - p).as_vec3() / dt);
        let push = match (velocity, vessel.last.and_then(|l| l.1)) {
            // Une téléportation n'est pas un élan.
            (Some(now), Some(before)) if now.distance(before) < 10.0 => (now - before) / dt,
            _ => Vec3::ZERO,
        };
        vessel.last = Some((at, velocity));
        let felt = turn.inverse() * (gravity - push);
        let volume = tank.volume();
        let area = tank.base_area();
        let half = Vec2::new(size.x, size.z) * 0.5;
        if volume > 0.0 && area > 0.0 && size.y > 0.0 {
            let depth = (volume / area) as f32;
            let whole = area * f64::from(size.y);
            let keeps = if felt.y < -0.05 * gravity.length() {
                // Le plan perpendiculaire à la pesanteur ressentie.
                let goal = -Vec2::new(felt.x, felt.z) / felt.y;
                let goal = goal.clamp_length_max(STEEPEST);
                vessel.swing(goal, -felt.y, half.min_element(), depth, dt);
                f64::from(kept(half / size.y, vessel.slope))
            } else {
                // Tête en bas ou en chute libre.
                vessel.slope = Vec2::ZERO;
                vessel.rate = Vec2::ZERO;
                if felt.y > 0.0 { 0.0 } else { 1.0 }
            };
            // Il ne sort pas plus vite qu'il ne tombe.
            let fastest = area * f64::from((2.0 * felt.length() * depth).sqrt() * dt);
            let mut out = (volume - keeps * whole).clamp(0.0, fastest.max(0.0));
            if out > 1e-9 {
                vessel.spilled += out;
                vessel.waiting += out;
                let liquid = tank.layers.last().map(|l| l.liquid.clone());
                for layer in tank.layers.iter_mut().rev() {
                    let part = layer.volume.min(out);
                    layer.volume -= part;
                    out -= part;
                }
                tank.levels.clear();
                if let Some(liquid) = liquid.filter(|_| vessel.waiting >= DROP) {
                    let side = vessel.slope * half;
                    let lip = Vec3::new(
                        half.x * side.x.signum() * f32::from(side.x.abs() >= side.y.abs()),
                        size.y,
                        half.y * side.y.signum() * f32::from(side.x.abs() < side.y.abs()),
                    );
                    let from = t.translation + turn * lip;
                    fall(
                        world,
                        &liquid,
                        from,
                        vessel.waiting,
                        velocity.unwrap_or_default(),
                    );
                    vessel.waiting = 0.0;
                }
                if let Some(mut slot) = world.get_mut::<LiquidTank>(entity) {
                    *slot = tank;
                }
            }
        }
        if vessel != old
            && let Some(mut slot) = world.get_mut::<OpenVessel>(entity)
        {
            *slot = vessel;
        }
    }
}

/// Ce qui déborde devient des gouttes, dans la flaque la plus proche ou une nouvelle.
fn fall(world: &mut World, liquid: &str, at: Vec3, volume: f64, velocity: Vec3) {
    let mut query = world.query::<(Entity, &mut LiquidDrops, &Transform3d)>();
    let near = query
        .iter_mut(world)
        .filter(|(_, d, t)| {
            let off = t.translation - at;
            d.liquid == liquid && Vec2::new(off.x, off.z).length() < 0.5 * PUDDLE
        })
        .min_by_key(|(e, ..)| *e);
    if let Some((_, mut drops, _)) = near {
        drops.spill(at, volume, velocity);
        return;
    }
    let ground = world
        .get_resource::<se_physics::Physics3d>()
        .and_then(|p| {
            let ray = se_physics::RayQuery3d {
                origin: at,
                dir: Vec3::NEG_Y,
                max_distance: 50.0,
            };
            let filter = se_physics::QueryFilter3d {
                fixed_only: true,
                ..Default::default()
            };
            p.cast_ray(&ray, &filter)
        })
        .map_or(at.y, |hit| at.y - hit.distance);
    let mut drops = LiquidDrops::new(liquid);
    drops.spill(at, volume, velocity);
    let mut flow = LiquidFlow::new([PUDDLE; 2], 0.1);
    liquid.clone_into(&mut flow.liquid);
    let id: EntityId = crate::authoring::allocate(world);
    world.spawn((
        id,
        Name::new("Liquide renversé"),
        Transform3d::from_xyz(at.x, ground, at.z),
        flow,
        drops,
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tilted_box_keeps_what_geometry_says() {
        let half = Vec2::splat(0.5);
        assert!((kept(half, Vec2::ZERO) - 1.0).abs() < 1e-6);
        // Penché à 45° selon un bord : la moitié d'un cube.
        assert!((kept(half, Vec2::X) - 0.5).abs() < 1e-3);
        // Pente 2 : un prisme de base ½ et de hauteur 1.
        assert!((kept(half, Vec2::X * 2.0) - 0.25).abs() < 5e-3);
        assert!((kept(half, Vec2::X * 0.4) - 0.8).abs() < 1e-6);
    }

    #[test]
    fn the_surface_swings_at_its_own_period() {
        // Tasse de 7 cm, 8 cm de café : environ 3,6 Hz.
        let mut v = OpenVessel {
            slope: Vec2::X * 0.1,
            ..OpenVessel::default()
        };
        let dt = 0.001;
        let mut crossings = Vec::new();
        let mut before = v.slope.x;
        for i in 0..2000 {
            v.swing(Vec2::ZERO, 9.81, 0.035, 0.08, dt);
            if before > 0.0 && v.slope.x <= 0.0 {
                crossings.push(i as f32 * dt);
            }
            before = v.slope.x;
        }
        let period = (crossings[4] - crossings[0]) / 4.0;
        let k = 1.841 / 0.035_f32;
        let expected = std::f32::consts::TAU / (9.81 * k * (k * 0.08).tanh()).sqrt();
        assert!(
            (period / expected - 1.0).abs() < 0.01,
            "{period} {expected}"
        );
        // Un grand pas donne la même chose que beaucoup de petits.
        let (mut one, mut many) = (OpenVessel::default(), OpenVessel::default());
        one.swing(Vec2::X, 9.81, 0.035, 0.08, 0.05);
        for _ in 0..50 {
            many.swing(Vec2::X, 9.81, 0.035, 0.08, 0.001);
        }
        assert!(one.slope.distance(many.slope) < 1e-3);
    }
}
