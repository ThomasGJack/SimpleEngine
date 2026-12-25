//! Averse ou orage complet demandé d'un mot : d'où il doit venir pour que la scène entière se
//! joue en un lieu, du premier bruit jusqu'au sol sec.

use glam::DVec2;
use se_ecs::{CloudCover, Environment, LivingSky, WeatherSystem, WeatherSystemKind};

use crate::soil::{Budget, GroundKind, Soil};
use crate::{SkyNow, evaporation};

/// Ce qu'on veut voir passer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Wanted {
    /// Lieu (X, Z) où cela se joue.
    pub at: DVec2,
    /// Avec du tonnerre.
    pub thunder: bool,
    /// Pluie moyenne (mm/h) pendant l'averse.
    pub rain: f32,
    /// Durée de la pluie (s).
    pub seconds: f32,
    /// Temps (s) avant la première pluie.
    pub wait: f32,
}

/// Déroulé prévu, en secondes du ciel depuis maintenant.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Plan {
    /// Premier coup de tonnerre entendu.
    pub first_thunder: Option<f64>,
    /// Le vent se lève : air froid qui précède la pluie.
    pub gust: Option<f64>,
    /// Vent le plus fort (m/s) que l'orage ajoute avant la pluie.
    pub wind: f32,
    pub rain_starts: f64,
    pub rain_ends: f64,
    /// Le bitume est sec, hors des flaques.
    pub dry: Option<f64>,
    /// Eau tombée (mm).
    pub total: f32,
    /// Éclairs à moins de 20 km.
    pub strikes: usize,
}

/// Vitesse (m/s) à laquelle le phénomène traverse la scène.
const MARCH: f64 = 12.0;
/// Pas (s) de la prévision.
const STEP: f32 = 5.0;
/// Séchage suivi au plus (s).
const LONGEST: f64 = 6.0 * 3600.0;
/// Pluie (mm/h) à partir de laquelle on dit qu'il pleut.
const RAINS: f32 = 0.5;

/// Fait venir sur `sky` ce que demande `wanted` et rend le déroulé prévu. Le ciel redevient
/// clair après son passage.
pub fn summon(sky: &mut LivingSky, env: &Environment, wanted: &Wanted) -> Plan {
    let cover = sky.now(env);
    // Une pluie générale déjà là cacherait l'arrivée, et ne sécherait jamais.
    sky.cover = Some(CloudCover {
        stratus: cover.stratus.min(0.2),
        rain: 0.0,
        ..cover
    });
    let (rain, seconds) = (wanted.rain.max(0.1), wanted.seconds.clamp(30.0, 7200.0));
    let mut radius = 0.5 * f64::from(seconds) * MARCH / 0.7;
    let mut start = radius + f64::from(wanted.wait) * MARCH;
    let mut core = rain * 1.5;
    let before = sky.clone();
    let mut plan = Plan::default();
    // La pluie n'atteint pas le bord d'un nuage et varie d'un cœur à l'autre : on corrige
    // d'après la prévision.
    for _ in 0..6 {
        *sky = before.clone();
        let kind = if wanted.thunder {
            WeatherSystemKind::Storm
        } else {
            WeatherSystemKind::Shower
        };
        let from = wanted.at - DVec2::X * start;
        let mut system = WeatherSystem {
            velocity: Some([MARCH as f32, 0.0]),
            radius: radius.clamp(200.0, 20_000.0) as f32,
            rain: core.clamp(0.1, 300.0),
            ..WeatherSystem::of_kind(kind, from.to_array())
        };
        if !wanted.thunder {
            system.lightning = 0.0;
        }
        // Il s'éteint une fois passé.
        let passing = ((start + 2.5 * radius) / MARCH) as f32;
        system.life = 600.0 + passing / 0.75;
        sky.add(system);
        if let Some(s) = sky.systems.last_mut() {
            // Déjà formé, et à sa place maintenant.
            s.born -= 600.0;
            s.position[0] -= MARCH * 600.0;
        }
        plan = forecast(sky, env, wanted.at, f64::from(passing));
        if plan.total <= 0.0 {
            radius *= 1.3;
            core *= 1.3;
            continue;
        }
        let lasted = (plan.rain_ends - plan.rain_starts).max(f64::from(STEP));
        let late = plan.rain_starts - f64::from(wanted.wait);
        let mean = f64::from(plan.total) * 3600.0 / lasted;
        let close = |got: f64, goal: f32| (got / f64::from(goal) - 1.0).abs() < 0.05;
        if late.abs() <= 8.0 && close(lasted, seconds) && close(mean, rain) {
            break;
        }
        let grown = radius * (f64::from(seconds) / lasted).clamp(0.5, 2.0);
        start += grown - radius - late * MARCH;
        radius = grown;
        core *= (rain / mean as f32).clamp(0.4, 2.5);
    }
    plan.dry = drying(sky, env, wanted.at, plan.rain_ends);
    plan
}

/// Suite du ciel en `at` pendant `span` secondes.
fn forecast(sky: &LivingSky, env: &Environment, at: DVec2, span: f64) -> Plan {
    let mut sky = sky.clone();
    sky.speed = 1.0;
    let zero = sky.clock;
    let ear = glam::Vec3::new(at.x as f32, 1.7, at.y as f32);
    let mut plan = Plan::default();
    let mut started = false;
    let mut blows = Vec::new();
    while sky.clock - zero < span {
        let then = sky.clock;
        let here = SkyNow::new(&sky, env).sample(at.x, at.y);
        let t = then - zero;
        if here.rain > RAINS {
            if !started {
                plan.rain_starts = t;
                started = true;
            }
            plan.rain_ends = t + f64::from(STEP);
        }
        if started {
            plan.total += here.rain * STEP / 3600.0;
        }
        if !started {
            blows.push((t, here.gust.length()));
        }
        sky.advance(STEP, env);
        for strike in SkyNow::new(&sky, env).strikes(then, sky.clock) {
            if strike.nearest_point(ear).distance(ear) > crate::thunder::HEARD_WITHIN {
                continue;
            }
            plan.strikes += 1;
            let heard = strike.at - zero + f64::from(strike.thunder_delay(ear, sky.temperature));
            plan.first_thunder = Some(plan.first_thunder.map_or(heard, |h| h.min(heard)));
        }
    }
    // Le vent se lève quand il dépasse la moitié de ce qu'il atteint avant la pluie.
    let most = blows.iter().fold(0.0f32, |m, b| m.max(b.1));
    if started && most > 1.0 {
        plan.gust = blows.iter().find(|b| b.1 >= 0.5 * most).map(|b| b.0);
    }
    plan.wind = most;
    plan
}

/// Quand le bitume est sec, hors des flaques, après une pluie finie à `ends`.
fn drying(sky: &LivingSky, env: &Environment, at: DVec2, ends: f64) -> Option<f64> {
    let mut sky = sky.clone();
    sky.speed = 1.0;
    let zero = sky.clock;
    let mut soil = Soil::new(GroundKind::Hard);
    let mut budget = Budget::default();
    while sky.clock - zero < ends + LONGEST {
        let here = SkyNow::new(&sky, env).sample(at.x, at.y);
        let t = sky.clock - zero;
        let step = if t < ends { STEP } else { 30.0 };
        soil.step(
            here.rain,
            evaporation(&sky, env, here.cover),
            step,
            &mut budget,
        );
        if t > ends && soil.film < 0.02 {
            return Some(t);
        }
        sky.advance(step, env);
    }
    None
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn a_whole_storm_plays_in_order() {
        let env = Environment {
            time_of_day: 14.0,
            wind: [3.0, 1.0],
            ..Environment::default()
        };
        for (rain, minutes, seed) in [(10.0, 10.0, 1), (40.0, 4.0, 7), (25.0, 5.0, 42)] {
            let mut sky = LivingSky {
                seed,
                ..LivingSky::default()
            };
            let wanted = Wanted {
                at: DVec2::new(1200.0, -300.0),
                thunder: true,
                rain,
                seconds: minutes * 60.0,
                wait: 90.0,
            };
            let plan = summon(&mut sky, &env, &wanted);
            println!("{rain} mm/h, {minutes} min : {plan:?}");
            assert!((plan.rain_starts - 90.0).abs() < 25.0, "{plan:?}");
            let total = rain * minutes / 60.0;
            assert!((plan.total / total - 1.0).abs() < 0.15, "{plan:?}");
            assert!(plan.gust.unwrap() < plan.rain_starts, "{plan:?}");
            assert!(plan.first_thunder.unwrap() < plan.rain_ends, "{plan:?}");
            assert!(plan.dry.unwrap() > plan.rain_ends, "{plan:?}");
        }
    }
}
