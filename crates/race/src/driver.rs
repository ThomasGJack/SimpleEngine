//! Pilote automatique : le même pour les adversaires, la circulation, la police et l'IA qui
//! essaie le circuit.
//!
//! Il ne triche pas : il rend les mêmes entrées qu'un joueur (gauche, droite, gaz, frein) et
//! la physique est la même. Sa force règle sa vitesse en virage et sa vitesse de pointe.

use se_net::MoveInput;
use se_vehicle::{CarParams, VehicleState};

use crate::track::{Projection, SHOULDER, Track};

/// Caractère d'un pilote.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Driver {
    /// Force, de 0,4 à 1.
    pub skill: f32,
    /// Écart préféré à la trajectoire idéale (m).
    pub offset: f32,
    /// Vitesse à ne pas dépasser (m/s) : circulation, poursuite.
    pub limit: f32,
}

impl Driver {
    /// Pilote de force `skill`, sans autre limite que la voiture.
    #[must_use]
    pub fn new(skill: f32) -> Self {
        Self {
            skill,
            offset: 0.0,
            limit: f32::INFINITY,
        }
    }
}

/// Autre voiture vue par un pilote.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Traffic {
    /// Avance par rapport à lui le long de la route (m).
    pub ahead: f32,
    /// Écart au milieu de la route (m).
    pub lateral: f32,
    /// Vitesse le long de la route (m/s).
    pub speed: f32,
}

/// Vitesse que la voiture peut tenir dans une courbure `k`.
fn corner_speed(car: &CarParams, k: f32, skill: f32) -> f32 {
    let lateral = car.max_lateral_accel * (0.2 + 0.68 * skill);
    // Le braquage baisse avec la vitesse : plus vite, la voiture ne peut plus prendre le virage.
    let grip = (lateral / k.abs().max(1e-5)).sqrt();
    let bend = (k.abs() * car.wheelbase).atan();
    let steer = car.steer_falloff_speed * (car.max_steer * 0.85 / bend.max(1e-4) - 1.0);
    grip.min(steer.max(4.0))
}

/// Entrées de ce tick. `debt` est la mémoire du volant, voir [`steer_toward`].
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn drive(
    track: &Track,
    at: &Projection,
    car: &CarParams,
    state: &VehicleState,
    driver: &Driver,
    others: &[Traffic],
    debt: &mut f32,
    dt: f32,
) -> MoveInput {
    let v = state.speed.max(0.0);
    let half = at.sample.half;
    let room = (half + SHOULDER - car.width * 0.5 - 1.0).max(0.5);

    // Trajectoire : à l'intérieur du virage qui vient.
    let look = 7.0 + v * 0.55;
    let bend = track.sample(at.s + look * 1.3).curvature;
    let mut lateral = (bend * 60.0).clamp(-1.0, 1.0) * room * 0.55 + driver.offset;

    // Vitesse permise par les virages devant, frein compris.
    let brake = car.brake * 0.8;
    let mut allowed = (car.max_speed * (0.45 + 0.55 * driver.skill)).min(driver.limit);
    let reach = v * v / (2.0 * brake) + 25.0;
    let mut d = 0.0;
    while d < reach {
        let corner = corner_speed(car, track.sample(at.s + d).curvature, driver.skill);
        allowed = allowed.min((corner * corner + 2.0 * brake * (d - v * dt).max(0.0)).sqrt());
        d += 4.0;
    }
    if !track.closed {
        // Bout de la route : s'arrêter avant le mur.
        let left = (track.length - at.s - 8.0).max(0.0);
        allowed = allowed.min((2.0 * brake * left).sqrt());
    }

    // Voiture lente devant : passer du côté le plus large, sinon suivre.
    let gap = car.width + 0.9;
    let blocker = others
        .iter()
        .filter(|o| {
            o.ahead > 0.0
                && o.ahead < 9.0 + (v - o.speed).max(0.0) * 2.2
                && o.speed < v + 1.5
                && (o.lateral - lateral).abs() < gap
        })
        .min_by(|a, b| a.ahead.total_cmp(&b.ahead));
    if let Some(o) = blocker {
        let sides = [o.lateral - gap, o.lateral + gap];
        let free = |side: f32| {
            side.abs() <= room
                && !others
                    .iter()
                    .any(|x| x.ahead.abs() < 10.0 && x != o && (x.lateral - side).abs() < car.width)
        };
        let best = sides
            .into_iter()
            .filter(|s| free(*s))
            .min_by(|a, b| (a - at.lateral).abs().total_cmp(&(b - at.lateral).abs()));
        match best {
            Some(side) => lateral = side,
            None if o.ahead < car.length + 5.0 + v * 0.35 => allowed = allowed.min(o.speed - 0.5),
            None => {}
        }
        if o.ahead < car.length + 1.5 && (o.lateral - at.lateral).abs() < car.width {
            allowed = allowed.min(o.speed - 1.0);
        }
    }

    // Voitures à sa hauteur : garder sa file au lieu de se rabattre dessus.
    let (mut left, mut right) = (-room, room);
    for o in others {
        if o.ahead.abs() < car.length + 1.0 {
            if o.lateral > at.lateral {
                right = right.min(o.lateral - gap);
            } else {
                left = left.max(o.lateral + gap);
            }
        }
    }
    lateral = if left <= right {
        lateral.clamp(left, right)
    } else {
        // Trop serré des deux côtés : rester au milieu.
        ((left + right) * 0.5).clamp(-room, room)
    };

    let target = track.sample(at.s + look).at(lateral);
    let to = {
        let here = (state.exact() - track.origin).as_vec3();
        glam::Vec2::new(target.x - here.x, target.z - here.z)
    };
    let mut steer = steer_toward(car, state, to, debt, dt);

    // Très mal orienté (tête-à-queue, mur) : marche arrière en braquant à l'envers.
    let forward = glam::Vec2::new(-state.yaw.sin(), -state.yaw.cos());
    let facing = forward.dot(to.normalize_or(forward));
    let throttle = if facing < 0.1 && v < 6.0 {
        steer = -steer;
        -1
    } else if v < allowed {
        1
    } else if v > allowed + 0.8 {
        -1
    } else {
        0
    };
    MoveInput::new(steer, throttle)
}

/// Touche (gauche −1, droite +1) qui amène la voiture vers `to` (vecteur horizontal).
///
/// Une touche est tout ou rien : `debt` retient l'écart entre l'angle voulu et l'angle obtenu
/// aux ticks d'avant (radians), pour que la moyenne tombe juste, comme un joueur qui tapote.
#[must_use]
pub fn steer_toward(
    car: &CarParams,
    state: &VehicleState,
    to: glam::Vec2,
    debt: &mut f32,
    dt: f32,
) -> i8 {
    let distance = to.length().max(1.0);
    let wanted_yaw = crate::track::yaw_of(to);
    let tau = std::f32::consts::TAU;
    // Cap réel : dans un virage la voiture glisse un peu vers l'extérieur de son nez.
    let velocity = glam::Vec2::new(state.velocity.x, state.velocity.z);
    let course = if state.speed > 3.0 {
        crate::track::yaw_of(velocity)
    } else {
        state.yaw
    };
    let error = (wanted_yaw - course + tau * 0.5).rem_euclid(tau) - tau * 0.5;
    // Poursuite pure : arc de cercle qui passe par la cible.
    let k = 2.0 * error.clamp(-1.5, 1.5).sin() / distance;
    // À haute vitesse l'adhérence plafonne le virage : au-delà de cet angle, tourner le volant
    // davantage ne change rien.
    let v = state.speed.abs().max(1.0);
    let useful = (car.max_lateral_accel * car.wheelbase / (v * v)).atan();
    let wanted = (k * car.wheelbase).atan().clamp(-useful, useful);
    let max = car.max_steer / (1.0 + state.speed.abs() / car.steer_falloff_speed);
    let step = car.steer_rate * dt;
    // Direction après ce tick pour chaque touche : garder la plus proche de l'angle voulu.
    let after = |x: i8| {
        let goal = -f32::from(x) * max;
        (state.steer + (goal - state.steer).clamp(-step, step)).clamp(-useful, useful)
    };
    let goal = wanted + *debt;
    let x = [0i8, -1, 1]
        .into_iter()
        .min_by(|a, b| {
            (after(*a) - goal)
                .abs()
                .total_cmp(&(after(*b) - goal).abs())
        })
        .unwrap_or(0);
    *debt = (goal - after(x)).clamp(-useful, useful);
    x
}
