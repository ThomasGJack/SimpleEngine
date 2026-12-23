//! Surface des cuves : ce qu'on y verse et ce qui y tombe y fait des ondes, qui rebondissent sur
//! les parois et s'éteignent selon la viscosité. Dans du miel, une bosse s'étale lentement.
//!
//! La surface est une somme d'ondes stationnaires (celles d'un bac rectangulaire), chacune
//! résolue exactement (Lamb, 1932). Elle n'est qu'affichée : le niveau de la cuve reste celui de
//! ses couches, et rien n'est enregistré.

use std::collections::HashMap;

use bevy_ecs::entity::Entity;
use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;
use glam::{Vec2, Vec3};
use se_ecs::{LiquidTank, Transform3d};
use se_physics::{BodyKind, Collider3d, RigidBody3d};

use crate::drops::{Droplet, LiquidDrops, MAX_DROPS};
use crate::{Cache, solid_of};

/// Ondes suivies dans chaque sens.
const MODES: usize = 14;
/// Points de la surface par côté.
pub const RIPPLE_SIDE: usize = 16;
/// Une surface dont les ondes sont toutes plus basses que cela est plate (m).
const FLAT: f32 = 2e-5;
/// Pas du calcul chez un client (s).
const TICK: f32 = 0.05;
/// Part de l'élan d'un jet ou d'un objet qui devient des ondes : le reste tourbillonne dessous.
const HEAVE: f32 = 0.35;
/// Pente au-delà de laquelle une onde déferle et perd son énergie.
const STEEPEST: f32 = 0.45;
/// Vitesse (m/s) à partir de laquelle un objet éclabousse en entrant.
const SPLASH: f32 = 1.0;

/// Liquide arrivé dans une cuve pendant le tick.
#[derive(Debug, Clone, Copy)]
struct Arrival {
    tank: Entity,
    at: Vec2,
    /// Volume ajouté sous la surface (m³), et vitesse verticale (m/s, vers le bas).
    volume: f32,
    speed: f32,
    radius: f32,
}

/// Ondes d'une cuve.
#[derive(Debug, Clone)]
struct Surface {
    height: Vec<f32>,
    speed: Vec<f32>,
    now: Vec<f32>,
    before: Vec<f32>,
}

/// Surface des cuves qui bougent.
#[derive(Resource, Default, Debug)]
pub struct TankRipples {
    surfaces: HashMap<Entity, Surface>,
    arrivals: Vec<Arrival>,
    /// Volume plongé de chaque corps au tick précédent.
    plunged: HashMap<(Entity, Entity), f32>,
    /// Chez un client : temps d'avance de l'image sur le calcul.
    ahead: Option<f32>,
}

impl TankRipples {
    /// Une goutte rejoint une cuve. `at` : depuis le centre de la cuve.
    pub(crate) fn pour(&mut self, tank: Entity, at: Vec3, (volume, speed): (f32, f32)) {
        self.arrivals.push(Arrival {
            tank,
            at: Vec2::new(at.x, at.z),
            volume,
            speed,
            radius: volume.cbrt(),
        });
    }

    /// Hauteurs de la surface d'une cuve autour de son niveau (m), par rangées de
    /// [`RIPPLE_SIDE`] points selon X, d'un bord à l'autre ; `None` si elle est plate. `alpha` :
    /// avancée de l'image entre les deux derniers ticks.
    #[must_use]
    pub fn heights(&self, tank: Entity, alpha: f32) -> Option<Vec<f32>> {
        let surface = self.surfaces.get(&tank)?;
        let t = self.ahead.map_or(alpha, |a| a / TICK).clamp(0.0, 1.0);
        let pairs = surface.before.iter().zip(&surface.now);
        Some(pairs.map(|(a, b)| a + (b - a) * t).collect())
    }
}

/// Cuve et son liquide du dessus, prêts pour le calcul.
struct Bath {
    entity: Entity,
    /// Milieu de la surface.
    center: Vec3,
    size: Vec3,
    level: f32,
    liquid: String,
    density: f32,
    viscosity: f32,
    tension: f32,
}

impl Bath {
    /// Amplitude que prend l'onde (m, n) pour un volume d'un mètre cube posé en `at`.
    fn share(&self, (m, n): (usize, usize), at: Vec2, radius: f32) -> f32 {
        let wave = self.wave(m, n);
        let turn = |i: usize, x: f32, side: f32| {
            let half = (x / side + 0.5).clamp(0.0, 1.0);
            (std::f32::consts::PI * i as f32 * half).cos() * if i > 0 { 2.0 } else { 1.0 }
        };
        turn(m, at.x, self.size.x) * turn(n, at.y, self.size.z) / (self.size.x * self.size.z)
            * (-(wave * radius).powi(2) / 4.0).exp()
    }

    /// Nombre d'onde (rad/m).
    fn wave(&self, m: usize, n: usize) -> f32 {
        std::f32::consts::PI * Vec2::new(m as f32 / self.size.x, n as f32 / self.size.z).length()
    }

    fn add(&self, surface: &mut Surface, arrival: &Arrival) {
        // Rien de plus fin que ce que la grille montre.
        let finest = 0.6 * self.size.x.max(self.size.z) / MODES as f32;
        let radius = arrival.radius.max(finest);
        for i in 1..MODES * MODES {
            let (m, n) = (i % MODES, i / MODES);
            let part = arrival.volume * self.share((m, n), arrival.at, radius);
            let wave = self.wave(m, n);
            surface.height[i] += part;
            // L'élan enfonce la surface.
            surface.speed[i] -= HEAVE * part * arrival.speed * wave * (wave * self.level).tanh();
        }
    }

    /// Avance chaque onde de `dt`, exactement.
    fn advance(&self, surface: &mut Surface, gravity: f32, dt: f32) {
        for i in 1..MODES * MODES {
            let wave = self.wave(i % MODES, i / MODES);
            let deep = (wave * self.level).tanh();
            let pull = (gravity * wave + self.tension * wave.powi(3) / self.density) * deep;
            let own = pull.max(1e-9).sqrt();
            let rub = self.viscosity * wave * wave;
            // Frottement dans le liquide (Lamb), au fond d'une couche mince, et contre les parois
            // (compté quatre fois : le bord mouillé qui monte et descend freine bien plus).
            let ease = rub * (1.0 + 1.0 / (1.0 + rub / own))
                + 1.5 * self.viscosity / self.level.powi(2)
                + (own * self.viscosity / 2.0).sqrt() * 8.0 / self.size.x.min(self.size.z);
            let (x, v) = (surface.height[i], surface.speed[i]);
            let (x, v) = if ease < own {
                let turn = (pull - ease * ease).sqrt();
                let (sin, cos) = (turn * dt).sin_cos();
                let fade = (-ease * dt).exp();
                let side = (v + ease * x) / turn;
                (
                    fade * (x * cos + side * sin),
                    fade * (v * cos - (ease * v + pull * x) / turn * sin),
                )
            } else {
                // `pull / fast` : la différence des deux vitesses serait perdue dans l'arrondi.
                let fast = ease + (ease * ease - pull).sqrt();
                let slow = pull / fast;
                let gap = (fast - slow).max(1e-6);
                let (a, b) = ((v + fast * x) / gap, -(v + slow * x) / gap);
                let (ea, eb) = ((-slow * dt).exp(), (-fast * dt).exp());
                (a * ea + b * eb, -a * slow * ea - b * fast * eb)
            };
            (surface.height[i], surface.speed[i]) = (x, v);
        }
    }

    /// Plus forte pente entre deux points voisins.
    fn steepest(&self, now: &[f32]) -> f32 {
        let step = Vec2::new(self.size.x, self.size.z) / (RIPPLE_SIDE - 1) as f32;
        let mut steep = 0.0_f32;
        for (i, h) in now.iter().enumerate() {
            if i % RIPPLE_SIDE + 1 < RIPPLE_SIDE {
                steep = steep.max((now[i + 1] - h).abs() / step.x);
            }
            if let Some(next) = now.get(i + RIPPLE_SIDE) {
                steep = steep.max((next - h).abs() / step.y);
            }
        }
        steep
    }

    /// Surface en chaque point, sans sortir de la cuve ni passer sous son fond.
    fn shape(&self, height: &[f32]) -> Vec<f32> {
        let turn = |i: usize, m: usize| {
            let place = i as f32 / (RIPPLE_SIDE - 1) as f32;
            (std::f32::consts::PI * m as f32 * place).cos()
        };
        let mut rows = [[0.0_f32; RIPPLE_SIDE]; MODES];
        for (n, row) in rows.iter_mut().enumerate() {
            for (x, out) in row.iter_mut().enumerate() {
                *out = (0..MODES).map(|m| height[n * MODES + m] * turn(x, m)).sum();
            }
        }
        let room = (self.size.y - self.level).max(0.0);
        (0..RIPPLE_SIDE * RIPPLE_SIDE)
            .map(|i| {
                let (x, z) = (i % RIPPLE_SIDE, i / RIPPLE_SIDE);
                let h: f32 = (0..MODES).map(|n| rows[n][x] * turn(z, n)).sum();
                h.clamp(-0.8 * self.level, room)
            })
            .collect()
    }
}

fn baths(world: &mut World, cache: &mut Cache) -> Vec<Bath> {
    let mut query = world.query::<(Entity, &LiquidTank, &Transform3d)>();
    query
        .iter(world)
        .filter_map(|(entity, tank, t)| {
            let level = *tank.tops().last()?;
            let liquid = tank.layers.last()?.liquid.clone();
            let fluid = cache.fluid(&liquid).ok()?;
            let size = Vec3::from(tank.size);
            (level > 1e-3 && size.min_element() > 1e-3).then(|| Bath {
                entity,
                center: t.translation + Vec3::Y * level,
                size,
                level,
                liquid,
                density: fluid.density as f32,
                viscosity: (fluid.viscosity.value / fluid.density) as f32,
                tension: fluid.surface_tension.unwrap_or(0.05) as f32,
            })
        })
        .collect()
}

/// Un tick. `throws` : les objets qui entrent vite projettent des gouttes.
pub(crate) fn step(world: &mut World, cache: &mut Cache, (dt, gravity): (f32, f32), throws: bool) {
    let mut ripples = world.remove_resource::<TankRipples>().unwrap_or_default();
    let baths = baths(world, cache);
    if baths.is_empty() {
        return;
    }
    plunge(world, cache, &baths, &mut ripples, throws);
    let arrivals = std::mem::take(&mut ripples.arrivals);
    ripples
        .surfaces
        .retain(|e, _| baths.iter().any(|b| b.entity == *e));
    for bath in &baths {
        let mut fresh = arrivals.iter().filter(|a| a.tank == bath.entity).peekable();
        if fresh.peek().is_some() {
            let surface = ripples.surfaces.entry(bath.entity).or_insert_with(|| {
                let flat = vec![0.0; RIPPLE_SIDE * RIPPLE_SIDE];
                Surface {
                    height: vec![0.0; MODES * MODES],
                    speed: vec![0.0; MODES * MODES],
                    now: flat.clone(),
                    before: flat,
                }
            });
            fresh.for_each(|a| bath.add(surface, a));
        }
        let Some(surface) = ripples.surfaces.get_mut(&bath.entity) else {
            continue;
        };
        bath.advance(surface, gravity, dt);
        let mut now = bath.shape(&surface.height);
        let steep = bath.steepest(&now);
        if steep > STEEPEST {
            let kept = STEEPEST / steep;
            let waves = surface.height.iter_mut().chain(&mut surface.speed);
            waves.chain(&mut now).for_each(|v| *v *= kept);
        }
        surface.before = std::mem::replace(&mut surface.now, now);
        let still = |list: &[f32]| list.iter().all(|h| h.abs() < FLAT);
        if still(&surface.now)
            && still(&surface.before)
            && surface.speed.iter().all(|v| v.abs() < FLAT)
        {
            ripples.surfaces.remove(&bath.entity);
        }
    }
    world.insert_resource(ripples);
}

/// Client : même calcul, à son propre rythme.
pub(crate) fn follow(world: &mut World, cache: &mut Cache, dt: f32, gravity: f32) {
    let mut ahead = world
        .get_resource::<TankRipples>()
        .and_then(|r| r.ahead)
        .unwrap_or(0.0)
        + dt.clamp(0.0, 0.25);
    while ahead >= TICK {
        ahead -= TICK;
        step(world, cache, (TICK, gravity), false);
    }
    if let Some(mut ripples) = world.get_resource_mut::<TankRipples>() {
        ripples.ahead = Some(ahead);
    }
}

/// Un corps qui entre dans une cuve ou en sort pousse le liquide autour de lui.
fn plunge(
    world: &mut World,
    cache: &mut Cache,
    baths: &[Bath],
    ripples: &mut TankRipples,
    throws: bool,
) {
    let over = |b: &Bath, p: Vec3| {
        let away = (p - b.center).abs();
        away.x < b.size.x / 2.0 && away.z < b.size.z / 2.0 && away.y < b.size.y + 1.0
    };
    let mut query = world.query::<(Entity, &RigidBody3d, &Collider3d, &Transform3d)>();
    let near: Vec<(usize, Entity, Collider3d, Transform3d, f32)> = query
        .iter(world)
        .filter(|(_, body, c, _)| body.kind != BodyKind::Fixed && !c.sensor)
        .filter_map(|(e, body, c, t)| {
            let bath = baths.iter().position(|b| over(b, t.translation))?;
            Some((bath, e, c.clone(), *t, body.velocity.y))
        })
        .collect();
    let mut plunged = HashMap::with_capacity(near.len());
    for (bath, entity, collider, t, rise) in near {
        let Some(solid) = solid_of(&mut cache.shapes, entity, &collider, &t) else {
            continue;
        };
        let bath = &baths[bath];
        let volume = solid.below(bath.center.y).volume;
        let key = (bath.entity, entity);
        plunged.insert(key, volume);
        // Une scène qui commence avec un objet déjà plongé reste calme.
        let Some(before) = ripples.plunged.get(&key) else {
            continue;
        };
        let change = volume - before;
        if change.abs() < 1e-9 {
            continue;
        }
        let at = t.translation - bath.center;
        let radius = 0.6 * solid.volume.cbrt();
        ripples.arrivals.push(Arrival {
            tank: bath.entity,
            at: Vec2::new(at.x, at.z),
            volume: change,
            speed: (-rise).max(0.0),
            radius,
        });
        if throws && *before <= 0.0 && -rise > SPLASH {
            splash(world, bath, at, (radius, -rise, solid.volume));
        }
    }
    ripples.plunged = plunged;
}

/// Couronne de gouttes levée par un objet qui entre vite. Un liquide épais n'en fait pas.
fn splash(world: &mut World, bath: &Bath, at: Vec3, (radius, speed, volume): (f32, f32, f32)) {
    const CROWN: usize = 24;
    let total: usize = (world.query::<&LiquidDrops>().iter(world))
        .map(|d| d.drops.len())
        .sum();
    // Reynolds : l'élan doit l'emporter largement sur la viscosité.
    if speed * radius / bath.viscosity < 500.0 || total + CROWN > MAX_DROPS / 2 {
        return;
    }
    let share = 0.02 * ((speed - SPLASH) / 3.0).clamp(0.1, 1.0);
    let one = volume * share / CROWN as f32;
    if one < 1e-9 {
        return;
    }
    let mut thrown = world
        .entity_mut(bath.entity)
        .take::<LiquidDrops>()
        .filter(|d| d.liquid == bath.liquid)
        .unwrap_or_else(|| LiquidDrops::new(&bath.liquid));
    thrown.spray |= thrown.drops.is_empty();
    let mut taken = 0.0;
    for k in 0..CROWN {
        let seed = k as u32 ^ at.x.to_bits() ^ at.z.to_bits();
        let own = crate::drops::chance(seed);
        let turn = (k as f32 + own) * std::f32::consts::TAU / CROWN as f32;
        let out = Vec3::new(turn.cos(), 0.0, turn.sin());
        let start = bath.center + Vec3::new(at.x, 0.0, at.z) + out * radius * 1.3 + Vec3::Y * 0.01;
        let size = one * (0.4 + 1.2 * crate::drops::chance(seed ^ 0x5A5A));
        taken += f64::from(size);
        thrown.drops.push(Droplet {
            at: start,
            velocity: out * speed * (0.1 + 0.15 * own) + Vec3::Y * speed * (0.35 + 0.35 * own),
            volume: size,
            ..Droplet::default()
        });
    }
    thrown.wake();
    if let Some(mut tank) = world.get_mut::<LiquidTank>(bath.entity)
        && let Some(layer) = tank.layers.last_mut()
    {
        layer.volume = (layer.volume - taken).max(0.0);
    }
    world.entity_mut(bath.entity).insert(thrown);
}
