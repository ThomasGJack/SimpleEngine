//! Essai de pluie mesuré (phase 194) : on arrose un morceau du décor, on le laisse sécher, et on
//! relève minute par minute l'eau au sol et ce que les pneus en gardent d'adhérence. Rien ne
//! change dans la scène.

use glam::{DVec2, DVec3, Vec3};
use se_ecs::world::World;
use se_ecs::{Environment, LivingSky};
use se_sky::{Budget, FILM, GroundKind, Puddle, evaporation};

use crate::puddles::{TILE, kind_of, patch};
use crate::real::RealCarParams;
use crate::real::tyre::{Tyre, UnderWheel, floating_speed, hot_pressure, tread_depth};
use crate::solid::WorldGround;
use crate::surface::Surface;

/// Ce qu'on essaie.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RainTrial {
    /// Lieu (X, Z).
    pub at: DVec2,
    /// Pluie (mm/h) et sa durée (min).
    pub rain: f32,
    pub minutes: f32,
    /// Séchage suivi ensuite (min).
    pub dry_minutes: f32,
    /// Vitesse (km/h) des mesures d'adhérence.
    pub kmh: f32,
    /// Couverture du ciel (0 à 1) pendant le séchage.
    pub cover: f32,
}

/// Une ligne du tableau.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RainMoment {
    /// Minutes depuis la première goutte.
    pub minute: f32,
    pub rain: f32,
    /// Film (mm) au lieu demandé, et profondeur de la flaque qui le couvre (mm).
    pub film: f32,
    pub depth: f32,
    /// Part (0 à 1) des 16 m autour du lieu sous une flaque.
    pub flooded: f32,
    /// Adhérence des pneus à la vitesse demandée, au lieu demandé.
    pub grip: f32,
    /// Freinage (m) depuis cette vitesse, sur cette eau.
    pub stop: f32,
    /// Vitesse (km/h) à laquelle les pneus flottent, s'il y a de l'eau.
    pub floats: Option<f32>,
}

/// Résultat d'un essai.
#[derive(Debug, Clone, PartialEq)]
pub struct RainReport {
    pub surface: Surface,
    pub moments: Vec<RainMoment>,
    /// Où est passée l'eau (L), et ce qui reste au sol.
    pub budget: Budget,
    pub held: f64,
    /// Ce que l'air reprend (mm/h) pendant le séchage.
    pub drying: f32,
    /// Minutes après la pluie pour que le sol soit sec, hors des flaques.
    pub dry_after: Option<f32>,
}

impl RainReport {
    /// Écart relatif entre l'eau tombée et la somme de ce qu'elle est devenue.
    #[must_use]
    pub fn gap(&self) -> f64 {
        let b = self.budget;
        let found = b.run_off + b.soaked + b.evaporated + self.held;
        (found - b.fallen).abs() / b.fallen.max(1e-9)
    }
}

const GRAVITY: f32 = 9.81;
/// Pas (s) de l'essai.
const STEP: f32 = 5.0;
/// Lignes du tableau au plus.
const ROWS: f32 = 40.0;

fn tyre(car: &RealCarParams, on: Surface, water: Puddle, speed: f32) -> Tyre {
    let mm = water.film + water.depth;
    let under = UnderWheel {
        wet: (mm / FILM).clamp(0.0, 1.0),
        depth: Some(mm),
    };
    let load = car.mass * GRAVITY * 0.25;
    let grip = on.grip(under.wet, 0.0, car.tyre_winter);
    let warm = car.tyre_best_temp;
    Tyre::new(car, grip, under, speed, warm, 0.0, (1.0, 0.0), load)
}

/// Distance (m) d'un arrêt au plus fort depuis `speed` m/s sur cette eau.
fn stop(car: &RealCarParams, on: Surface, water: Puddle, speed: f32) -> f32 {
    let (mut v, mut run) = (speed, 0.0);
    let dt = 0.02;
    while v > 0.0 && run < 2000.0 {
        run += v * dt;
        v -= tyre(car, on, water, v).mu * GRAVITY * dt;
    }
    run
}

/// Fait l'essai `trial` sur le décor de `world`, avec les pneus de `car`.
#[must_use]
pub fn rain_trial(
    world: &World,
    (sky, env): (&LivingSky, &Environment),
    car: &RealCarParams,
    trial: &RainTrial,
) -> RainReport {
    let mut ground = patch(world, trial.at);
    let here = DVec3::new(trial.at.x, 0.0, trial.at.y);
    let solid = WorldGround::around(world, None, here);
    let local = (here - solid.start()).as_vec3();
    let (_, surface) = solid.top(local.x, local.z);
    let drying = evaporation(sky, env, trial.cover);
    let speed = trial.kmh / 3.6;
    let pressure = hot_pressure(car.tyre_pressure, 1.0, car.tyre_best_temp);
    let read = |ground: &se_sky::Ground, minute: f32, rain: f32| {
        let water = ground.at(trial.at);
        let mut under = 0u32;
        for i in 0..256 {
            let off = Vec3::new((i % 16) as f32 - 7.5, 0.0, (i / 16) as f32 - 7.5);
            let at = trial.at + DVec2::new(off.x.into(), off.z.into());
            under += u32::from(ground.at(at).depth > 0.0);
        }
        let mm = water.film + water.depth;
        RainMoment {
            minute,
            rain,
            film: water.film,
            depth: water.depth,
            flooded: under as f32 / 256.0,
            grip: tyre(car, surface, water, speed).mu,
            stop: stop(car, surface, water, speed),
            floats: (mm > 0.05).then(|| 3.6 * floating_speed(pressure, mm, tread_depth(0.0))),
        }
    };
    let total = trial.minutes + trial.dry_minutes;
    let every = (total / ROWS).ceil().max(1.0);
    let mut moments = vec![read(&ground, 0.0, 0.0)];
    let (mut dry_after, mut next) = (None, every);
    let steps = (total * 60.0 / STEP).round() as u32;
    for k in 0..steps {
        let minute = (k + 1) as f32 * STEP / 60.0;
        let rain = if minute <= trial.minutes + 1e-3 {
            trial.rain
        } else {
            0.0
        };
        ground.step(rain, drying, STEP);
        if rain == 0.0 && dry_after.is_none() && ground.film(kind_of(surface)) < 0.02 {
            dry_after = Some(minute - trial.minutes);
        }
        if minute + 1e-3 >= next || k + 1 == steps {
            moments.push(read(&ground, minute, rain));
            next += every;
        }
    }
    RainReport {
        surface,
        moments,
        budget: ground.budget,
        held: ground.held(),
        drying,
        dry_after,
    }
}

/// Côté (m) du morceau de décor arrosé : le carré du lieu et la moitié de ses voisins.
pub const WATERED: f64 = 2.0 * TILE;

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn ten_minutes_of_rain_lose_nothing_and_cost_grip() {
        let env = Environment {
            time_of_day: 13.0,
            wind: [3.0, 0.0],
            ..Environment::default()
        };
        let trial = RainTrial {
            at: DVec2::new(20.0, 5.0),
            rain: 10.0,
            minutes: 10.0,
            dry_minutes: 90.0,
            kmh: 100.0,
            cover: 0.1,
        };
        let car = RealCarParams::default();
        let sky = LivingSky::default();
        let report = rain_trial(&World::new(), (&sky, &env), &car, &trial);
        assert!(report.gap() < 0.01, "{}", report.gap());
        let first = report.moments[0];
        let wet = report.moments.iter().find(|m| m.minute >= 9.0).unwrap();
        let last = report.moments.last().unwrap();
        assert!(wet.grip < 0.85 * first.grip, "{first:?} {wet:?}");
        assert!(wet.stop > 1.2 * first.stop, "{first:?} {wet:?}");
        assert!(last.film < wet.film && last.grip > wet.grip, "{last:?}");
        assert!((20.0..90.0).contains(&report.dry_after.unwrap()));
    }
}
