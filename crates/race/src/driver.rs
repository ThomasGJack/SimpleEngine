//! Pilote automatique : le même pour les adversaires, la circulation, la police et l'IA qui
//! essaie le circuit.
//!
//! Il ne triche pas : il rend les mêmes entrées qu'un joueur (gauche, droite, gaz, frein) et
//! la physique est la même. Sa force règle sa vitesse en virage et sa vitesse de pointe.

use se_net::MoveInput;
use se_vehicle::{CarParams, VehicleKind, VehicleState};

use crate::track::{Projection, SHOULDER, Track};

/// Accélération de la pesanteur (m/s²).
pub(crate) const GRAVITY: f32 = 9.81;

/// Façon de tourner d'un véhicule de course.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Steering {
    /// Roues avant braquées : voiture, moto « arcade ».
    Wheel,
    /// Moto en équilibre : penche jusqu'à cet angle (radians).
    Lean(f32),
    /// Gouvernail : vitesse de rotation (rad/s), pleine à partir d'une vitesse (m/s).
    Rudder(f32, f32),
    /// Bateau fait de pièces : son pilote limite lui-même le virage.
    Helm,
}

/// Ce qu'un pilote sait de son véhicule.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Craft {
    /// Dimensions et limites, avec les mots d'une voiture.
    pub body: CarParams,
    /// Façon de tourner.
    pub steering: Steering,
}

impl Craft {
    /// Effet d'une touche tenue à la vitesse `v` : braquage, inclinaison ou rotation.
    fn full(&self, v: f32) -> f32 {
        match self.steering {
            Steering::Wheel => self.body.max_steer / (1.0 + v / self.body.steer_falloff_speed),
            Steering::Lean(most) => most,
            Steering::Rudder(rate, speed) => rate * (v / speed).clamp(0.15, 1.0),
            // Même loi que le poste de barre de `se_vehicle::machine::pilot`.
            Steering::Helm => (0.15 + 0.06 * v).min(0.7).min(8.0 / v.max(1.0)),
        }
    }

    /// Vitesse à laquelle l'effet suit la touche (par seconde).
    fn rate(&self, full: f32) -> f32 {
        match self.steering {
            Steering::Wheel => self.body.steer_rate,
            Steering::Lean(_) => full * 3.0,
            Steering::Rudder(..) => f32::INFINITY,
            Steering::Helm => full * 2.0,
        }
    }

    /// Effet en cours, positif vers la gauche.
    fn now(&self, state: &VehicleState) -> f32 {
        match self.steering {
            Steering::Wheel => state.steer,
            // Une moto bascule sur son élan : l'angle où elle va, pas celui où elle est.
            Steering::Lean(_) => state.roll + state.machine.spin.z * 0.22,
            Steering::Rudder(..) | Steering::Helm => state.yaw_rate,
        }
    }

    /// Temps d'avance (s) du point visé : une moto met plus longtemps à changer de cap, et une
    /// coque glisse encore après le coup de barre.
    fn foresight(&self) -> f32 {
        match self.steering {
            Steering::Wheel | Steering::Rudder(..) => 0.55,
            Steering::Lean(_) => 1.25,
            Steering::Helm => 1.4,
        }
    }

    /// Effet qui donne la courbure `k` à la vitesse `v`.
    fn wanted(&self, k: f32, v: f32) -> f32 {
        match self.steering {
            Steering::Wheel => (k * self.body.wheelbase).atan(),
            Steering::Lean(_) => (k * v * v / GRAVITY).atan(),
            Steering::Rudder(..) | Steering::Helm => k * v,
        }
    }
}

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

/// Couloir préféré (m, positif à droite) du véhicule placé en `slot` sur la grille, pour une
/// route de demi-largeur `half`. Une moto ou un bateau touché tombe ou se retourne : chacun
/// reste de son côté au départ. Les voitures se suivent d'assez près.
#[must_use]
pub fn lane(kind: VehicleKind, slot: u32, half: f32) -> f32 {
    let share = (slot as f32 * 0.382).fract();
    let widest = match kind {
        VehicleKind::Boat => half * 0.5,
        VehicleKind::Moto => 2.5,
        _ => return (share - 0.5) * 1.6,
    };
    let side = if slot.is_multiple_of(2) { -1.0 } else { 1.0 };
    side * widest * (0.3 + 0.7 * share)
}

/// Allure pour contourner une voiture arrêtée (m/s).
const CREEP: f32 = 3.0;

/// Autre voiture vue par un pilote.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Traffic {
    /// Avance par rapport à lui le long de la route (m).
    pub ahead: f32,
    /// Écart au milieu de la route (m).
    pub lateral: f32,
    /// Vitesse le long de la route (m/s).
    pub speed: f32,
    /// Encore arrêtée après le départ : elle ne repartira pas, il faut la contourner.
    pub parked: bool,
}

/// Vitesse que le véhicule peut tenir dans une courbure `k`.
fn corner_speed(craft: &Craft, k: f32, skill: f32) -> f32 {
    let car = &craft.body;
    // Une moto poussée au bout de son adhérence ne glisse pas, elle tombe.
    let best = if matches!(craft.steering, Steering::Lean(_)) {
        0.9
    } else {
        1.0
    };
    let lateral = car.max_lateral_accel * (0.2 + 0.68 * skill.min(best));
    // Le braquage baisse avec la vitesse : plus vite, la voiture ne peut plus prendre le virage.
    let grip = (lateral / k.abs().max(1e-5)).sqrt();
    match craft.steering {
        Steering::Wheel => {}
        Steering::Rudder(rate, _) => return grip.min(rate * 0.8 / k.abs().max(1e-5)),
        Steering::Lean(_) | Steering::Helm => return grip,
    }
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
    craft: &Craft,
    state: &VehicleState,
    driver: &Driver,
    others: &[Traffic],
    debt: &mut f32,
    dt: f32,
) -> MoveInput {
    if state.land.fallen {
        // Moto par terre : attendre l'arrêt, puis se relever d'un coup de gaz.
        *debt = 0.0;
        return MoveInput::new(0, 1);
    }
    let car = &craft.body;
    let v = state.speed.max(0.0);
    let half = at.sample.half;
    let room = (half + SHOULDER - car.width * 0.5 - 1.0).max(0.5);

    // Trajectoire : à l'intérieur du virage qui vient.
    let mut look = 7.0 + v * craft.foresight();
    let bend = track.sample(at.s + look * 1.3).curvature;
    let mut lateral = (bend * 60.0).clamp(-1.0, 1.0) * room * 0.55 + driver.offset;

    // Vitesse permise par les virages devant, frein compris.
    let brake = car.brake * 0.8;
    let mut allowed = (car.max_speed * (0.45 + 0.55 * driver.skill)).min(driver.limit);
    let reach = v * v / (2.0 * brake) + 25.0;
    let mut d = 0.0;
    while d < reach {
        let corner = corner_speed(craft, track.sample(at.s + d).curvature, driver.skill);
        allowed = allowed.min((corner * corner + 2.0 * brake * (d - v * dt).max(0.0)).sqrt());
        d += 4.0;
    }
    if !track.closed {
        // Bout de la route : s'arrêter avant le mur.
        let left = (track.length - at.s - 8.0).max(0.0);
        allowed = allowed.min((2.0 * brake * left).sqrt());
    }

    // Un bateau glisse sur l'eau et réagit tard ; une moto touchée tombe : plus d'espace.
    let (margin, beside, ahead) = match craft.steering {
        Steering::Helm => (3.0, car.length + 6.0, 9.0 + v),
        Steering::Lean(_) => (1.5, car.length + 3.0, 9.0 + v * 0.5),
        Steering::Wheel | Steering::Rudder(..) => (0.9, car.length + 1.0, 9.0),
    };

    // Voiture lente devant : passer du côté le plus large, sinon suivre.
    let gap = car.width + margin;
    let blocker = others
        .iter()
        .filter(|o| {
            o.ahead > 0.0
                && o.ahead < ahead + (v - o.speed).max(0.0) * 2.2
                && o.speed < v + 1.5
                && (o.lateral - lateral).abs() < gap
        })
        .min_by(|a, b| a.ahead.total_cmp(&b.ahead));
    let mut backing = false;
    if let Some(o) = blocker {
        let sides = [o.lateral - gap, o.lateral + gap];
        // Derrière un arrêté, une voiture arrêtée plus loin en arrière ne gêne pas : sinon
        // tout le peloton attend celui qui ne démarre pas.
        let halted = v < 3.0 && o.parked;
        let clear_behind = |x: &Traffic| halted && x.parked && x.ahead < -car.length - 0.5;
        let free = |side: f32| {
            side.abs() <= room
                && !others.iter().any(|x| {
                    x.ahead.abs() < 10.0
                        && x != o
                        && (x.lateral - side).abs() < car.width
                        && !clear_behind(x)
                })
        };
        let best = sides.into_iter().filter(|s| free(*s)).min_by(|a, b| {
            // Pour contourner un arrêté, toujours le même côté : le plus large.
            let from = if halted { 0.0 } else { at.lateral };
            (a - from).abs().total_cmp(&(b - from).abs())
        });
        match best {
            Some(side) => lateral = side,
            None if o.ahead < car.length + 5.0 + v * 0.35 => allowed = allowed.min(o.speed - 0.5),
            None => {}
        }
        if o.ahead < car.length + 1.5 && (o.lateral - at.lateral).abs() < car.width {
            allowed = allowed.min(o.speed - 1.0);
        }
        // Arrêté en travers du chemin : freiner à temps et le contourner au pas ; nez contre
        // son pare-chocs, reculer d'abord de quoi tourner, sauf si quelqu'un est collé derrière.
        if o.parked
            && craft.steering == Steering::Wheel
            && (o.lateral - at.lateral).abs() < car.width + 0.3
        {
            // Viser près pour braquer franchement.
            look = look.min(2.2 + v * 0.2);
            let left = (o.ahead - car.length - 2.5 - v * dt).max(0.0);
            allowed = allowed.min((CREEP * CREEP + 2.0 * brake * left).sqrt());
            let room_to_turn = if state.speed < -0.2 { 4.0 } else { 0.8 };
            let followed = others.iter().any(|x| {
                x.ahead < 0.0
                    && x.ahead > -car.length - 2.0
                    && (x.lateral - at.lateral).abs() < car.width
            });
            backing = halted && best.is_some() && !followed && o.ahead < car.length + room_to_turn;
        }
    }

    // Voitures à sa hauteur : garder sa file au lieu de se rabattre dessus.
    let (mut left, mut right) = (-room, room);
    for o in others {
        if o.ahead.abs() < beside {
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
    let mut steer = steer_toward(craft, state, to, debt, dt);

    // Très mal orienté (tête-à-queue, mur) : marche arrière en braquant à l'envers.
    let forward = glam::Vec2::new(-state.yaw.sin(), -state.yaw.cos());
    let facing = forward.dot(to.normalize_or(forward));
    let throttle = if backing || facing < 0.1 && v < 6.0 {
        steer = -steer;
        -1
    } else if v < allowed {
        1
    } else if v > allowed + 0.8 {
        -1
    } else {
        0
    };
    MoveInput::new(steer, feather(craft, state, steer, throttle, allowed))
}

/// Dosage d'un motard : pas de gaz quand la roue arrière patine ou que la moto est couchée
/// dans un virage. Le pneu qui tient le virage n'a plus de quoi faire autre chose.
///
/// Un hors-bord ne tourne que par la poussée de son hélice : il garde les gaz en virage.
fn feather(craft: &Craft, state: &VehicleState, steer: i8, throttle: i8, allowed: f32) -> i8 {
    if craft.steering == Steering::Helm && steer != 0 && throttle <= 0 && state.speed > 0.0 {
        return i8::from(state.speed < allowed * 1.25);
    }
    let Steering::Lean(most) = craft.steering else {
        return throttle;
    };
    let lean = state.roll.abs() / most;
    let [front, rear] = state.land.wheels;
    let spins = state.speed > 2.0 && rear > front * 1.08 + 3.0;
    if throttle > 0 && (spins || lean > 0.85) {
        0
    } else {
        throttle
    }
}

/// Touche (gauche −1, droite +1) qui amène la voiture vers `to` (vecteur horizontal).
///
/// Une touche est tout ou rien : `debt` retient l'écart entre l'angle voulu et l'angle obtenu
/// aux ticks d'avant (radians), pour que la moyenne tombe juste, comme un joueur qui tapote.
#[must_use]
pub fn steer_toward(
    craft: &Craft,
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
    let max = craft.full(state.speed.abs());
    let useful = match craft.steering {
        Steering::Lean(most) => most * 0.85,
        Steering::Wheel => craft.wanted(craft.body.max_lateral_accel / (v * v), v),
        _ => max,
    };
    let wanted = craft.wanted(k, v).clamp(-useful, useful);
    if let Steering::Lean(_) = craft.steering {
        // Le pilote bascule avec retard et sans à-coups : la moyenne des touches donne l'angle
        // voulu. Jamais la touche opposée, qui ferait guidonner.
        let goal = wanted + *debt;
        let x = if goal.abs() > max * 0.5 {
            -goal.signum() as i8
        } else {
            0
        };
        *debt = (goal + f32::from(x) * max).clamp(-max * 0.5, max * 0.5);
        return x;
    }
    let step = craft.rate(max) * dt;
    let now = craft.now(state);
    // Direction après ce tick pour chaque touche : garder la plus proche de l'angle voulu.
    let after = |x: i8| {
        let goal = -f32::from(x) * max;
        (now + (goal - now).clamp(-step, step)).clamp(-useful, useful)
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
    // Un bateau répond avec retard : trop de mémoire le ferait zigzaguer.
    let memory = if craft.steering == Steering::Helm {
        0.3
    } else {
        1.0
    };
    *debt = (goal - after(x)).clamp(-useful * memory, useful * memory);
    x
}
