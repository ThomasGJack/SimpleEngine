//! Garder l'équilibre, tomber, se relever.
//!
//! Une bousculade fait avancer le corps avant les pieds ; les pieds rattrapent, à leur vitesse.
//! Si le corps prend trop d'avance et que personne devant ne le retient, il tombe. Au sol, il
//! prend la place d'un corps allongé, à mesure que les autres la lui laissent ; il se relève
//! quand on cesse d'appuyer sur lui.

use glam::Vec2;

use super::body::{Body, HALF, LYING_HALF, LYING_RADIUS, RADIUS, yaw_of};
use super::person::{NavPress, PressStance};

/// Temps de réaction des pieds (s).
const REACT_S: f32 = 0.15;
/// Rattrapage des pieds : gain sur l'avance du corps (1/s) et accélération la plus forte (m/s²).
const CATCH: (f32, f32) = (11.0, 3.0);
/// Avance (m) au-delà de laquelle on tombe : le poids est passé devant les orteils.
const TIP_M: f32 = 0.35;
/// Durée d'une chute, temps minimal au sol, temps pour se relever (s).
pub(super) const FALL_S: f32 = 0.8;
const DOWN_S: f32 = 1.2;
pub(super) const RISE_S: f32 = 1.6;
/// Appuis (N) sous lesquels on arrive à se relever.
const FREE_N: f32 = 150.0;
/// Pression (N par mètre de tour de taille) au-delà de laquelle une personne est blessée (Helbing, Farkas et Vicsek,
/// 2000), si elle dure une seconde.
pub(super) const HARM_N_M: f32 = 1600.0;
/// Vitesse à laquelle un corps change de place au sol (m/s).
const SPREAD: (f32, f32) = (0.2, 0.1);
/// Enfoncement (m) au-delà duquel il attend qu'on lui laisse la place.
const ROOM_M: f32 = 0.006;
/// Frottement d'un corps au sol (N).
const FLOOR_N: f32 = 370.0;

/// Ce qui est arrivé pendant le tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Event {
    None,
    Fell,
    Hurt,
}

/// Prépare le corps d'après l'état de la personne.
pub(super) fn body(p: &NavPress, pos: Vec2, y: f32) -> Body {
    let lying = p.stance != PressStance::Standing;
    Body {
        velocity: p.velocity,
        yaw: p.yaw,
        spin: p.spin,
        half: p.shape[0],
        radius: p.shape[1],
        lying,
        grip: if lying {
            FLOOR_N
        } else {
            300.0 * (1.0 + p.hurry)
        },
        ..Body::standing(pos, y)
    }
}

fn toward(from: f32, to: f32, step: f32) -> f32 {
    from + (to - from).clamp(-step, step)
}

/// Reporte le résultat du contact sur la personne. `helped` : quelqu'un l'aide ; `deep` :
/// enfoncement restant.
pub(super) fn settle(p: &mut NavPress, b: &mut Body, helped: bool, deep: f32, dt: f32) -> Event {
    // Ce que ses jambes ont changé à sa vitesse : résister à une poussée sans bouger ne compte
    // pas.
    let change = b.velocity - p.velocity;
    // Un corps au sol arrête d'abord les pieds, comme un pas retenu.
    let legs = change - b.shoved + b.tripped;
    let own = legs.try_normalize().map_or(Vec2::ZERO, |dir| {
        dir * change.dot(dir).clamp(0.0, legs.length())
    });
    p.spin = b.spin;
    p.yaw = b.yaw;
    p.velocity = b.velocity;
    let smooth = (dt / 0.5).min(1.0);
    p.force += (b.force - p.force) * smooth;
    p.squeeze = p.force / b.outline();
    p.since += dt;
    let mut event = Event::None;
    if p.squeeze > HARM_N_M {
        let before = p.harm;
        p.harm += dt * p.squeeze / HARM_N_M;
        if before < 1.0 && p.harm >= 1.0 {
            event = Event::Hurt;
        }
    } else if p.harm < 1.0 {
        p.harm = (p.harm - dt * 0.05).max(0.0);
    }
    match p.stance {
        PressStance::Standing => {
            // Un pas voulu part des pieds ; une poussée les laisse derrière.
            p.feet += own;
            let late = b.velocity - p.feet;
            let step = (late / REACT_S + p.lean * CATCH.0).clamp_length_max(CATCH.1);
            p.feet += step * dt;
            p.lean += (b.velocity - p.feet) * dt;
            // Quelqu'un, ou un mur, du côté où il penche : il est retenu.
            let held = -b.held_up.dot(p.lean.normalize_or_zero());
            if held > 0.3 {
                p.lean = p.lean.clamp_length_max(TIP_M * 0.8);
            }
            p.shape = [toward(p.shape[0], HALF, 0.3 * dt), RADIUS];
            if p.lean.length() > TIP_M || p.harm >= 1.0 {
                p.falls += 1;
                p.stance = PressStance::Falling;
                p.since = 0.0;
                p.yaw = yaw_of(p.lean.normalize_or(super::body::front(p.yaw)));
                p.spin = 0.0;
                p.shape[0] = 0.0;
                p.lean = Vec2::ZERO;
                if event == Event::None {
                    event = Event::Fell;
                }
            }
            return event;
        }
        PressStance::Falling | PressStance::Down => {
            if deep < ROOM_M {
                p.shape[0] = toward(p.shape[0], LYING_HALF, SPREAD.0 * dt);
                p.shape[1] = toward(p.shape[1], LYING_RADIUS, SPREAD.1 * dt);
            }
            if p.stance == PressStance::Falling && p.since > FALL_S {
                p.stance = PressStance::Down;
                p.since = 0.0;
            } else if p.stance == PressStance::Down
                && p.since > DOWN_S
                && p.force < FREE_N
                && (p.harm < 1.0 || helped)
            {
                p.stance = PressStance::Rising;
                p.since = 0.0;
            }
        }
        PressStance::Rising => {
            // Aidé, il se relève deux fois plus vite.
            if helped {
                p.since += dt;
            }
            let speed = LYING_HALF / (RISE_S * 0.6) * dt * if helped { 2.0 } else { 1.0 };
            p.shape[0] = toward(p.shape[0], 0.0, speed);
            p.shape[1] = toward(p.shape[1], RADIUS, SPREAD.1 * dt);
            if p.force > FREE_N * 4.0 {
                p.stance = PressStance::Down;
                p.since = 0.0;
            } else if p.since >= RISE_S && p.shape[0] <= 0.0 && p.shape[1] <= RADIUS {
                p.stance = PressStance::Standing;
                p.since = 0.0;
                p.harm = p.harm.min(0.9);
            }
        }
    }
    p.feet = b.velocity;
    p.lean = Vec2::ZERO;
    event
}

#[cfg(test)]
mod tests {
    use super::super::body::Solver;
    use super::super::grid::Grid;
    use super::super::walls::Walls;
    use super::*;

    /// Une bousculade seule : tient-il debout ?
    fn shoved(speed: f32) -> NavPress {
        let mut p = NavPress::default();
        let (mut solver, mut grid) = (Solver::default(), Grid::default());
        let mut pos = Vec2::ZERO;
        // Bousculé : le corps part, les pieds restent.
        p.velocity = Vec2::new(speed, 0.0);
        for _ in 0..60 {
            let mut bodies = [body(&p, pos, 0.0)];
            grid.rebuild(1.0, bodies.iter().map(|b| b.pos));
            solver.step(&mut bodies, &grid, &Walls::default(), 0.05);
            settle(&mut p, &mut bodies[0], false, 0.0, 0.05);
            pos = bodies[0].pos;
        }
        p
    }

    #[test]
    fn a_strong_shove_makes_one_fall() {
        assert_eq!(shoved(0.6).falls, 0);
        assert_eq!(shoved(0.9).falls, 0);
        assert_eq!(shoved(1.8).falls, 1);
        assert!(shoved(0.6).lean.length() < 0.02);
    }
}
