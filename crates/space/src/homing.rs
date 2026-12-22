//! Revenir se poser à un endroit choisi : l'ordinateur de bord essaie d'avance la descente, avec
//! les mêmes lois que le vol, et corrige le moment puis la direction du freinage.

use glam::{DQuat, DVec3};

use crate::kepler::{Motion, Orbit, propagate};
use crate::pilot::{Goal, Phase, Pilot, View};
use crate::ship::step;
use crate::sky::{Body, Sky};

/// Écart (m) au sol dont on se contente ; le freinage final rattrape le reste.
const GOOD: f64 = 25.0;

/// Direction du sol qui tourne avec l'astre, telle qu'elle est à l'instant 0.
#[must_use]
pub fn on_ground(body: &Body, position: DVec3, time: f64) -> DVec3 {
    (DQuat::from_rotation_y(-body.spin() * time) * position).normalize_or(DVec3::X)
}

/// Où se trouve à l'instant `time` le lieu `site` donné par [`on_ground`] (direction unitaire).
#[must_use]
pub fn overhead(body: &Body, site: DVec3, time: f64) -> DVec3 {
    DQuat::from_rotation_y(body.spin() * time) * site
}

/// Mouvement après un freinage bref qui fait descendre le point le plus bas à `low` du centre.
fn slowed(mu: f64, from: Motion, low: f64) -> Motion {
    let with = |share: f64| Motion {
        velocity: from.velocity * share,
        ..from
    };
    let (mut slow, mut fast) = (0.0, 1.0);
    for _ in 0..50 {
        let mid = 0.5 * (slow + fast);
        if Orbit::of(mu, &with(mid), 0.0).lowest() > low {
            fast = mid;
        } else {
            slow = mid;
        }
    }
    with(slow)
}

/// Lieu (voir [`on_ground`]) où le vaisseau se poserait en suivant `motion` à partir de
/// `start`, moteur coupé jusqu'au freinage final. `None` s'il ne se pose pas.
fn landing(sky: &Sky, view: &View<'_>, motion: Motion, start: f64) -> Option<DVec3> {
    let (mu, body) = (view.mu(), view.body);
    let top = body.air.map_or(0.0, |a| a.top);
    let mut state = view.state.clone();
    state.separating = false;
    state.landed = false;
    state.spin = DVec3::ZERO;
    let (mut m, mut now) = (motion, start);
    let limit = Orbit::of(mu, &m, 0.0).period(mu).unwrap_or(86_400.0) * 1.2;
    // Hors de l'air, la trajectoire exacte.
    loop {
        let height = m.position.length() - body.radius;
        let sinking = m.velocity - body.surface_velocity(m.position);
        let brake = View {
            mass: view.plan.mass(&state),
            state: &state,
            ..*view
        }
        .braking_height(sinking);
        let left = height - top.max(brake * 1.1);
        let fall = -m.velocity.dot(m.position.normalize_or(DVec3::Y));
        if left < 200.0 && fall > 0.0 {
            break;
        }
        if now - start > limit {
            return None;
        }
        let h = (left.max(0.0) / m.velocity.length().max(1.0) * 0.8).clamp(0.1, 60.0);
        m = propagate(mu, m, h);
        now += h;
    }
    state.motion = m;
    let sinking = m.velocity - body.surface_velocity(m.position);
    state.attitude = DQuat::from_rotation_arc(DVec3::Y, -sinking.normalize_or(DVec3::Y));
    let mut pilot = Pilot {
        phase: Phase::Entry,
        ..Pilot::new(Goal::Land)
    };
    for _ in 0..30_000 {
        let dt = if pilot.phase == Phase::Brake {
            0.05
        } else {
            0.1
        };
        let controls = pilot.fly(sky, view.plan, &state, None, 0.0, (now, dt));
        step(sky, view.plan, &mut state, &controls, 0.0, (now, dt));
        now += dt;
        if state.landed {
            return Some(on_ground(body, state.motion.position, now));
        }
        if state.destroyed.is_some() || pilot.is_idle() {
            return None;
        }
    }
    None
}

/// Écart (m) entre le lieu voulu et le lieu atteint : le long du vol, puis de côté.
fn miss(body: &Body, m: &Motion, now: f64, reached: DVec3, site: DVec3) -> (f64, f64) {
    let side = on_ground(body, m.position.cross(m.velocity), now);
    let along = side.cross(reached);
    (
        site.dot(along).atan2(site.dot(reached)) * body.radius,
        (site.dot(side) - reached.dot(side)) * body.radius,
    )
}

/// Un essai de plus pour trouver l'instant du freinage. Rend le nouvel instant et s'il convient.
pub(crate) fn aim(
    sky: &Sky,
    view: &View<'_>,
    site: DVec3,
    low: f64,
    burn: f64,
    first: bool,
) -> Option<(f64, bool)> {
    let mu = view.mu();
    let start = propagate(mu, view.state.motion, burn - view.now);
    let reached = landing(sky, view, slowed(mu, start, low), burn)?;
    let (mut along, _) = miss(view.body, &start, burn, reached, site);
    let around = std::f64::consts::TAU * view.body.radius;
    if first && along < 0.0 {
        along += around;
    }
    let turn = view.orbit().period(mu)?;
    let axis = start.position.cross(start.velocity).normalize_or(DVec3::Y);
    let pace = around / turn - view.body.spin() * axis.y * view.body.radius;
    let mut next = burn + along / pace;
    while next < view.now + 20.0 {
        next += around / pace;
    }
    Some((next, along.abs() < GOOD * 8.0))
}

/// Mouvement à rejoindre pour tomber sur `site` ; `None` s'il n'y a rien à corriger, ou rien à
/// faire.
pub(crate) fn trim(sky: &Sky, view: &View<'_>, site: DVec3) -> Option<Motion> {
    let m = view.state.motion;
    let forward = m.velocity.normalize_or(DVec3::X);
    let side = m.position.cross(m.velocity).normalize_or(DVec3::Y);
    let pushed = |dv: DVec3| Motion {
        velocity: m.velocity + dv,
        ..m
    };
    let error = |dv: DVec3| {
        landing(sky, view, pushed(dv), view.now)
            .map(|reached| miss(view.body, &m, view.now, reached, site))
    };
    let (e0, s0) = error(DVec3::ZERO)?;
    if e0.hypot(s0) < GOOD {
        return None;
    }
    // Effet de 1 m/s dans chaque sens, puis le système de deux équations.
    let (e1, s1) = error(forward)?;
    let (e2, s2) = error(side)?;
    let (a, b, c, d) = (e1 - e0, e2 - e0, s1 - s0, s2 - s0);
    let det = a * d - b * c;
    if det.abs() < 1e-6 {
        return None;
    }
    let dv = forward * ((-e0 * d + s0 * b) / det) + side * ((-s0 * a + e0 * c) / det);
    // Trop loin pour être rattrapé : autant garder le carburant pour se poser.
    let budget = view.plan.delta_v(view.state) * 0.15;
    Some(pushed(dv.clamp_length_max(budget.min(120.0))))
}
