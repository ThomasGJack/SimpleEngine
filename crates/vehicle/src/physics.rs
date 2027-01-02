//! Physique des véhicules : fonctions pures et déterministes, une par sorte.
//!
//! [`step`] est la **seule** règle d'évolution d'un véhicule : le serveur l'applique
//! (autorité) et le client du conducteur la rejoue pour prédire, avec les mêmes entrées, le
//! même pas fixe et le même sol, donc le même résultat au bit près. Pas de hasard, pas de
//! somme dépendante d'un ordre de parcours. Les chocs entre véhicules sont à part
//! ([`crate::collide`]) : ici, chacun ne dépend que de son état, de son entrée et du sol.
//!
//! Modèles « cinématiques » maison, choisis pour la stabilité réseau plutôt que le réalisme :
//! - voiture / moto : modèle bicyclette (lacet = v · tan(braquage) / empattement), dérive
//!   résorbée par l'adhérence (le frein à main la réduit : dérapage), sous-virage au-delà
//!   de l'accélération latérale maximale, suspension ressort-amortisseur vers le sol, assiette
//!   et roulis suivant la pente ; la moto s'incline (roulis = atan(v·ω/g)) ;
//! - bateau : poussée contre traînée quadratique, quille (amortissement latéral), gouvernail
//!   efficace avec la vitesse, flottaison sur la surface, échoué hors de l'eau ;
//! - avion : poussée, traînée, gravité sur la trajectoire, portance ∝ v², chute quand la
//!   portance manque, virage par inclinaison (ω = g·tan(roulis)/v), roulage, décollage,
//!   atterrissage (crash au-delà de `crash_speed`) ;
//! - cheval : allures, endurance, saut, nage.

use glam::{Vec2, Vec3};
use se_net::MoveInput;

use crate::controls::{
    BUTTON_HANDBRAKE, BUTTON_JUMP, BUTTON_SLOW, BUTTON_SPRINT, BUTTON_THROTTLE_DOWN,
    BUTTON_THROTTLE_UP, BUTTON_YAW_LEFT, BUTTON_YAW_RIGHT,
};
use crate::damage::crush::absorbed;
use crate::damage::{Crash, crushed};
use crate::ground::{AtLevel, Ground, Wall, water_depth};
use crate::hull::{Placed, VehicleHull};
use crate::impact::{Obstacle, approach as approach_of, hit_wall};
use crate::land::drive::{step_bike, step_train};
use crate::land::trailer::Trailer;
use crate::machine::Core;
use crate::params::{
    BoatParams, CarParams, HorseParams, MotoParams, PlaneParams, VehicleKind, VehicleParams,
};
use crate::real::RealCarParams;
use crate::state::{FLAG_CRASHED, FLAG_EXHAUSTED, FLAG_GROUNDED, FLAG_IN_WATER, VehicleState};

/// Gravité (m/s²).
pub const GRAVITY: f32 = 9.81;

/// Avance `state` d'un pas de `dt` secondes avec l'entrée `input`. Contre les murs, le véhicule
/// est une boîte de ses dimensions déclarées : [`step_hull`] suit son modèle.
#[must_use]
pub fn step(
    params: &VehicleParams,
    state: &VehicleState,
    input: MoveInput,
    ground: &dyn Ground,
    dt: f32,
) -> VehicleState {
    let hull = VehicleHull::of_params(params);
    step_hull(params, &hull, state, input, ground, dt)
}

/// Comme [`step`], avec l'enveloppe `hull` pour se heurter aux murs.
#[must_use]
pub fn step_hull(
    params: &VehicleParams,
    hull: &VehicleHull,
    state: &VehicleState,
    input: MoveInput,
    ground: &dyn Ground,
    dt: f32,
) -> VehicleState {
    // Phase 113 : le calcul se fait dans le repère du sol, puis revient dans celui du monde.
    let origin = ground.origin();
    let state = &state.seen_from(origin).tamed();
    let ground: &dyn Ground = &AtLevel {
        ground,
        level: state.position.y,
    };
    let mut next = match params {
        VehicleParams::Car(p) => step_wheeled(&Wheeled::car(p), state, input, ground, dt),
        VehicleParams::RealCar(p) => step_real(p, None, state, input, ground, dt),
        VehicleParams::Moto(p) => step_wheeled(&Wheeled::moto(p), state, input, ground, dt),
        VehicleParams::Boat(p) => step_boat(p, state, input, ground, dt),
        VehicleParams::Plane(p) => step_plane(p, state, input, ground, dt),
        VehicleParams::Horse(p) => step_horse(p, state, input, ground, dt),
        VehicleParams::Built(b) => {
            // Bridage : le moteur coupe, le véhicule continue sur sa lancée.
            let mut input = input;
            if b.land.limit > 0.0 && input.y > 0 && state.speed >= b.land.limit {
                input.y = 0;
            }
            match &b.core {
                Core::Car(p) => {
                    let worn = b.worn_car(p, &state.machine.health);
                    let tow = (!b.land.trailers.is_empty())
                        .then_some((b.land.trailers.as_slice(), b.land.hook));
                    let mut next = step_real(&worn, tow, state, input, ground, dt);
                    let load = next.car.gas.max(next.car.brake);
                    b.age(&mut next.machine, load, dt);
                    next
                }
                Core::Machine(m) => {
                    if let Some(p) = &b.land.bike {
                        step_bike(b, m, p, state, input, ground, dt)
                    } else if let Some(train) = &b.land.train {
                        // Les voies sont tracées dans le repère du monde.
                        let there = state.placed_from(origin);
                        step_train(b, m, train, &there, input, ground, dt).seen_from(origin)
                    } else {
                        crate::machine::step(b, m, state, input, ground, dt)
                    }
                }
            }
        }
    };
    let driven = input.x != 0 || input.y != 0;
    crate::wind::blow(params, &mut next, driven, ground, dt);
    next.last_buttons = input.buttons;
    if let VehicleParams::Plane(_) = params {
        crash_on_walls(params, state, &mut next, ground);
    } else if params.kind() != VehicleKind::Train {
        // Un train reste sur sa voie, tracée hors des murs.
        let met = stop_at_walls(params, hull, state, &mut next, ground)
            .map(|(share, wall)| ((1.0 - share) * dt, wall));
        hit_walls(params, hull, &mut next, met, dt, ground);
    }
    next.placed_from(origin)
}

/// Rattrape `dt` secondes d'une voiture restée immobile, sans la recalculer.
pub(crate) fn rest(params: &VehicleParams, state: &mut VehicleState, dt: f32) {
    match params {
        VehicleParams::RealCar(p) => crate::real::sim::idle(p, &mut state.car, dt),
        VehicleParams::Built(b) => {
            if let Core::Car(p) = &b.core {
                let load = state.car.gas.max(state.car.brake);
                crate::real::sim::idle(p, &mut state.car, dt);
                b.age(&mut state.machine, load, dt);
            }
        }
        _ => {}
    }
}

/// Voiture réaliste, mêlée au modèle « arcade » selon `RealCarParams::arcade`.
fn step_real(
    p: &RealCarParams,
    tow: Option<(&[Trailer], Vec3)>,
    state: &VehicleState,
    input: MoveInput,
    ground: &dyn Ground,
    dt: f32,
) -> VehicleState {
    let mut real = crate::real::sim::step_towing(p, tow, state, input, ground, dt);
    let mix = p.arcade.clamp(0.0, 1.0);
    if mix > 0.0 {
        let wheeled = Wheeled::car(&p.as_arcade(p.top_speed()));
        let easy = step_wheeled(&wheeled, state, input, ground, dt);
        real.position = real.position.lerp(easy.position, mix);
        real.velocity = real.velocity.lerp(easy.velocity, mix);
        let blend = |a: f32, b: f32| a + wrap_angle(b - a) * mix;
        real.yaw = wrap_angle(blend(real.yaw, easy.yaw));
        real.pitch = blend(real.pitch, easy.pitch);
        real.roll = blend(real.roll, easy.roll);
        real.yaw_rate += (easy.yaw_rate - real.yaw_rate) * mix;
        real.steer += (easy.steer - real.steer) * mix;
        real.car.pitch_rate *= 1.0 - mix;
        real.car.roll_rate *= 1.0 - mix;
        real.speed += (easy.speed - real.speed) * mix;
        // Les roues suivent la vitesse mêlée, sinon elles patineraient sans fin.
        for wheel in &mut real.car.wheel_speed {
            *wheel += (real.speed / p.wheel_radius - *wheel) * mix;
        }
    }
    real
}

/// Retire de la vitesse la part qui s'enfonce dans un mur de normale `normal` (à plat).
/// Renvoie la vitesse perdue (m/s).
fn lose_speed_into(state: &mut VehicleState, normal: Vec2) -> f32 {
    let into = state.velocity.x * normal.x + state.velocity.z * normal.y;
    if into < 0.0 {
        state.velocity.x -= normal.x * into;
        state.velocity.z -= normal.y * into;
        // Cheval et bateau : vitesse au sol tenue à part.
        let limit = state.ground_speed();
        state.speed = state.speed.clamp(-limit, limit);
    }
    (-into).max(0.0)
}

/// Un mur arrête le véhicule : vitesse perdue, dégâts, tôle à plier. La face touchée reste
/// contre le mur : la caisse avance de ce que la tôle vient de perdre. `late` : temps entre le
/// contact et la fin du pas (s).
fn meet_wall(
    params: &VehicleParams,
    hull: &VehicleHull,
    state: &mut VehicleState,
    wall: Wall,
    late: f32,
    ground: &dyn Ground,
) {
    let (at, normal) = (wall.at, wall.push.normalize_or_zero());
    let mut crash = if params.breaks() {
        // Appuyée contre le mur, la voiture n'en cherche pas les bords à chaque pas.
        let reach = if approach_of(params, state, at, normal) > NOTED_JOLT {
            obstacle(at, normal, ground)
        } else {
            (-2.0, 2.0)
        };
        let before = crushed(params, state);
        let wall = Obstacle {
            point: at,
            normal,
            reach,
        };
        let mut hit = hit_wall(params, state, hull.bounds(), wall);
        let after = crushed(params, state);
        let (ahead, _) = heading(state.yaw);
        let facing = -(ahead.x * normal.x + ahead.z * normal.y);
        let lost =
            (after.0 - before.0) * facing.max(0.0) + (after.1 - before.1) * (-facing).max(0.0);
        state.position.x -= normal.x * lost;
        state.position.z -= normal.y * lost;
        if let Some(told) = &mut hit.told {
            told.late = late;
        }
        Crash {
            energy: hit.energy,
            jolt: hit.jolt,
            reach,
            closing: hit.closing,
            told: hit.told,
            ..Crash::default()
        }
    } else {
        let lost = lose_speed_into(state, normal);
        Crash {
            energy: absorbed(lost, 1.0 / params.mass().max(1.0)),
            jolt: lost,
            closing: lost,
            ..Crash::default()
        }
    };
    let Some(log) = ground.crash_log().filter(|_| crash.jolt > NOTED_JOLT) else {
        return;
    };
    if crash.told.is_none() {
        crash.reach = obstacle(at, normal, ground);
    }
    let back = state.rotation().inverse();
    crash.at = back * (Vec3::new(at.x, state.position.y, at.y) - state.position);
    crash.push = back * Vec3::new(normal.x, 0.0, normal.y);
    log.push(crash);
}

/// Bouts d'un obstacle à gauche et à droite du contact (m), le long de la face touchée : dans
/// le même sens que les bandes de tôle ([`crate::damage::crush::Strips`]).
fn obstacle(at: Vec2, normal: Vec2, ground: &dyn Ground) -> (f32, f32) {
    /// Pas et portée de la recherche (m).
    const STEP: f32 = 0.12;
    const FAR: usize = 20;
    let side = Vec3::new(normal.x, 0.0, normal.y).cross(Vec3::Y);
    let side = Vec2::new(side.x, side.z);
    let solid = |s: f32| {
        [0.08, 0.3].into_iter().any(|deep| {
            let p = at + side * s - normal * deep;
            ground.push_out(p, 0.01).distance_squared(p) > 1e-8
        })
    };
    let edge = |way: f32| {
        let mut last = 0.0;
        for i in 1..=FAR {
            let s = i as f32 * STEP;
            // Un mur de blocs a des joints : un trou d'un pas ne l'arrête pas.
            if solid(way * s) {
                last = s;
            } else if s - last > 2.0 * STEP {
                break;
            }
        }
        // Le bord exact, au centimètre : un poteau est plus étroit qu'un pas.
        let mut out = last + STEP;
        for _ in 0..4 {
            let middle = 0.5 * (last + out);
            if solid(way * middle) {
                last = middle;
            } else {
                out = middle;
            }
        }
        way * out
    };
    (edge(-1.0), edge(1.0))
}

/// Changement de vitesse (m/s) sous lequel un frottement ne compte pas comme un choc.
const NOTED_JOLT: f32 = 1.0;

/// Caisse d'un véhicule à la place de `state`, une fois ses tôles écrasées.
fn placed<'a>(params: &VehicleParams, hull: &'a VehicleHull, state: &VehicleState) -> Placed<'a> {
    Placed {
        hull,
        lost: crushed(params, state),
        position: state.position,
        rotation: state.rotation(),
        yaw: state.yaw,
    }
}

/// Déplacement (m) par pas sous lequel un mur ne peut pas être traversé.
const SLOW: f32 = 0.25;
/// Enfoncement (m) laissé au premier contact, pour lire toute la surface touchée : au moins, au
/// plus, et par m/s. Une tôle se plie d'autant plus que le choc est fort, et s'appuie alors sur
/// tout le mur au lieu d'un point.
const BITE: (f32, f32, f32) = (0.02, 0.12, 0.008);
/// Chemin (m) d'un bout de la caisse en rotation, entre deux essais.
const TURN_STEP: f32 = 0.15;

/// Un véhicule rapide franchit plusieurs mètres par pas : sa caisse est balayée sur tout le
/// trajet pour qu'elle ne passe pas à travers un mur mince (phase 114). Renvoie la part du
/// trajet parcourue et le mur rencontré.
fn stop_at_walls(
    params: &VehicleParams,
    hull: &VehicleHull,
    before: &VehicleState,
    next: &mut VehicleState,
    ground: &dyn Ground,
) -> Option<(f32, Wall)> {
    let delta = next.position - before.position;
    let length = Vec2::new(delta.x, delta.z).length();
    let mut met = None;
    if length >= SLOW
        && let Some((fraction, wall)) = ground.sweep_body(&placed(params, hull, before), delta)
    {
        let speed = Vec2::new(before.velocity.x, before.velocity.z);
        let into = -speed.dot(wall.push.normalize_or_zero());
        let bite = (into * BITE.2).clamp(BITE.0, BITE.1);
        let share = (fraction + bite / length).min(1.0);
        next.position.x = before.position.x + delta.x * share;
        next.position.z = before.position.z + delta.z * share;
        met = Some((fraction, wall));
    }
    // Une voiture en toupie balaie large : ses bouts vont plus vite qu'elle.
    let turn = wrap_angle(next.yaw - before.yaw);
    let steps = (turn.abs() * hull.reach() / TURN_STEP).ceil().min(12.0);
    for k in 1..steps as u32 {
        let t = k as f32 / steps;
        let mut there = *next;
        there.position = before.position.lerp(next.position, t);
        there.yaw = wrap_angle(before.yaw + turn * t);
        if let Some(wall) = ground.touch(&placed(params, hull, &there)) {
            (next.position, next.yaw) = (there.position, there.yaw);
            return Some((t, wall));
        }
    }
    met
}

/// Un avion qui touche un mur en vol ou au roulage s'y écrase (phase 114).
fn crash_on_walls(
    params: &VehicleParams,
    before: &VehicleState,
    next: &mut VehicleState,
    ground: &dyn Ground,
) {
    let delta = next.position - before.position;
    let nose = plane_forward(before.yaw, before.pitch) * (params.length() * 0.5 - 0.7).max(0.0);
    let Some((fraction, _)) = ground.sweep(before.position + nose, delta, 0.7) else {
        return;
    };
    next.position = before.position + delta * fraction;
    next.velocity = Vec3::ZERO;
    next.speed = 0.0;
    next.throttle = 0.0;
    next.flags |= FLAG_CRASHED;
}

/// Murs (phase 65) : la caisse est repoussée hors des obstacles de [`Ground::touch`] et perd
/// la vitesse qui l'y enfonçait. `met` : mur rencontré pendant le trajet, et le temps qui
/// restait alors dans le pas `dt`.
fn hit_walls(
    params: &VehicleParams,
    hull: &VehicleHull,
    state: &mut VehicleState,
    met: Option<(f32, Wall)>,
    dt: f32,
    ground: &dyn Ground,
) {
    let late = met.map_or(0.5 * dt, |m| m.0);
    let mut met = met.map(|m| m.1);
    // Un coin entre deux murs demande quelques passes.
    for _ in 0..4 {
        let found = ground.touch(&placed(params, hull, state));
        // Un mur effleuré par le balayage compte même s'il n'est pas enfoncé.
        let Some(wall) = found.or_else(|| met.take()) else {
            break;
        };
        met = None;
        if found.is_some() {
            state.position.x += wall.push.x;
            state.position.z += wall.push.y;
        }
        meet_wall(params, hull, state, wall, late, ground);
        if found.is_none() {
            break;
        }
    }
}

/// Rapproche `current` de `target` d'au plus `max_delta`.
fn approach(current: f32, target: f32, max_delta: f32) -> f32 {
    if current < target {
        (current + max_delta).min(target)
    } else {
        (current - max_delta).max(target)
    }
}

/// Angle ramené dans [−π, π].
#[must_use]
pub fn wrap_angle(a: f32) -> f32 {
    let tau = std::f32::consts::TAU;
    let r = (a + std::f32::consts::PI).rem_euclid(tau) - std::f32::consts::PI;
    if r.is_finite() { r } else { 0.0 }
}

/// Avant à plat (lacet seul) et droite.
pub(crate) fn heading(yaw: f32) -> (Vec3, Vec3) {
    let (s, c) = yaw.sin_cos();
    (Vec3::new(-s, 0.0, -c), Vec3::new(c, 0.0, -s))
}

/// Tangage et roulis du sol sous un véhicule de `length` × `width` orienté `yaw`.
fn slope_angles(ground: &dyn Ground, pos: Vec3, yaw: f32, length: f32, width: f32) -> (f32, f32) {
    let (fwd, right) = heading(yaw);
    let half_l = length * 0.5;
    let half_w = width.max(0.2) * 0.5;
    let h = |p: Vec3| ground.height(p.x, p.z);
    let front = h(pos + fwd * half_l);
    let back = h(pos - fwd * half_l);
    let r = h(pos + right * half_w);
    let l = h(pos - right * half_w);
    (
        (front - back).atan2(length.max(0.1)),
        (r - l).atan2(width.max(0.2)),
    )
}

/// Paramètres communs voiture / moto.
struct Wheeled {
    max_speed: f32,
    reverse_speed: f32,
    acceleration: f32,
    brake: f32,
    rolling: f32,
    wheelbase: f32,
    track: f32,
    max_steer: f32,
    steer_rate: f32,
    steer_falloff_speed: f32,
    grip: f32,
    handbrake_grip: f32,
    max_lateral_accel: f32,
    ride_height: f32,
    stiffness: f32,
    damping: f32,
    length: f32,
    max_wade_depth: f32,
    /// 0 pour une voiture.
    max_lean: f32,
    lean_rate: f32,
}

impl Wheeled {
    fn car(p: &CarParams) -> Self {
        Self {
            max_speed: p.max_speed,
            reverse_speed: p.reverse_speed,
            acceleration: p.acceleration,
            brake: p.brake,
            rolling: p.rolling,
            wheelbase: p.wheelbase,
            track: p.track,
            max_steer: p.max_steer,
            steer_rate: p.steer_rate,
            steer_falloff_speed: p.steer_falloff_speed,
            grip: p.grip,
            handbrake_grip: p.handbrake_grip,
            max_lateral_accel: p.max_lateral_accel,
            ride_height: p.ride_height,
            stiffness: p.suspension_stiffness,
            damping: p.suspension_damping,
            length: p.length,
            max_wade_depth: p.max_wade_depth,
            max_lean: 0.0,
            lean_rate: 0.0,
        }
    }

    fn moto(p: &MotoParams) -> Self {
        Self {
            max_speed: p.max_speed,
            reverse_speed: p.reverse_speed,
            acceleration: p.acceleration,
            brake: p.brake,
            rolling: p.rolling,
            wheelbase: p.wheelbase,
            track: p.track,
            max_steer: p.max_steer,
            steer_rate: p.steer_rate,
            steer_falloff_speed: p.steer_falloff_speed,
            grip: p.grip,
            handbrake_grip: p.handbrake_grip,
            max_lateral_accel: p.max_lateral_accel,
            ride_height: p.ride_height,
            stiffness: p.suspension_stiffness,
            damping: p.suspension_damping,
            length: p.length,
            max_wade_depth: p.max_wade_depth,
            max_lean: p.max_lean,
            lean_rate: p.lean_rate,
        }
    }
}

/// Vitesse longitudinale après un pas : accélérer, freiner, reculer, roue libre.
fn longitudinal(
    p: &Wheeled,
    v: f32,
    throttle: f32,
    handbrake: bool,
    drowned: bool,
    dt: f32,
) -> f32 {
    // Freins et roue libre ne font jamais repartir dans l'autre sens.
    let toward_zero = |v: f32, decel: f32| {
        if v > 0.0 {
            (v - decel * dt).max(0.0)
        } else {
            (v + decel * dt).min(0.0)
        }
    };
    if handbrake {
        return toward_zero(v, p.brake * 0.8);
    }
    if drowned {
        return toward_zero(v, p.brake * 0.5);
    }
    if throttle > 0.0 {
        if v < -0.5 {
            toward_zero(v, p.brake)
        } else {
            let ratio = (v / p.max_speed).clamp(0.0, 1.0);
            v + p.acceleration * (1.0 - ratio) * dt
        }
    } else if throttle < 0.0 {
        if v > 0.5 {
            toward_zero(v, p.brake)
        } else {
            let ratio = (-v / p.reverse_speed.max(0.01)).clamp(0.0, 1.0);
            if p.reverse_speed <= 0.0 {
                toward_zero(v, p.brake)
            } else {
                v - p.acceleration * 0.6 * (1.0 - ratio) * dt
            }
        }
    } else {
        toward_zero(v, p.rolling)
    }
}

fn step_wheeled(
    p: &Wheeled,
    s: &VehicleState,
    input: MoveInput,
    ground: &dyn Ground,
    dt: f32,
) -> VehicleState {
    let mut n = *s;
    let (fwd, right) = heading(s.yaw);
    let pos = s.position;
    let floor = ground.height(pos.x, pos.z);
    let rest = floor + p.ride_height;
    let grounded = pos.y <= rest + 0.05;
    let depth = water_depth(ground, pos.x, pos.z);
    let drowned = depth > p.max_wade_depth;

    let horizontal = Vec3::new(s.velocity.x, 0.0, s.velocity.z);
    let mut v_long = horizontal.dot(fwd);
    let mut v_lat = horizontal.dot(right);

    // Braquage : moins d'amplitude à haute vitesse ; x = +1 tourne à droite (lacet négatif).
    let max_steer = p.max_steer / (1.0 + v_long.abs() / p.steer_falloff_speed);
    let target_steer = -f32::from(input.x) * max_steer;
    n.steer = approach(s.steer, target_steer, p.steer_rate * dt);

    let mut yaw_rate = s.yaw_rate;
    if grounded {
        let handbrake = input.pressed(BUTTON_HANDBRAKE);
        v_long = longitudinal(p, v_long, f32::from(input.y), handbrake, drowned, dt);
        if drowned {
            v_lat /= 1.0 + 2.0 * dt;
        }
        // Bicyclette, plafonnée par l'adhérence (sous-virage).
        yaw_rate = v_long * n.steer.tan() / p.wheelbase;
        let limit = p.max_lateral_accel / v_long.abs().max(1.0);
        yaw_rate = yaw_rate.clamp(-limit, limit);
        // L'adhérence ramène la vitesse dans l'axe (dérive résorbée, implicite donc stable).
        let grip = if handbrake { p.handbrake_grip } else { p.grip };
        v_lat /= 1.0 + grip * dt;
    } else {
        yaw_rate *= 1.0 / (1.0 + 0.5 * dt);
    }
    n.yaw = wrap_angle(s.yaw + yaw_rate * dt);
    n.yaw_rate = yaw_rate;

    // Vertical : la suspension porte le poids au repos, pousse si le sol monte.
    let contact = if pos.y < rest + 0.02 { 1.0 } else { 0.0 };
    let accel_y =
        -GRAVITY + contact * (GRAVITY + p.stiffness * (rest - pos.y) - p.damping * s.velocity.y);
    let mut vy = s.velocity.y + accel_y * dt;
    // La vitesse garde l'ancien cap : c'est l'adhérence du pas suivant qui la réaligne.
    let mut velocity = fwd * v_long + right * v_lat;
    velocity.y = 0.0;
    let mut position = pos + velocity * dt;
    position.y = pos.y + vy * dt;
    let new_floor = ground.height(position.x, position.z);
    let min_y = new_floor + p.ride_height * 0.4;
    if position.y < min_y {
        position.y = min_y;
        vy = vy.max(0.0);
    }
    // Collé au sol dans les descentes douces (pas de micro-sauts à chaque bosse).
    let new_rest = new_floor + p.ride_height;
    if grounded && vy <= 0.5 && position.y > new_rest && position.y < new_rest + 0.15 {
        position.y = new_rest;
        vy = vy.clamp(-1.0, 0.0);
    }
    velocity.y = vy;
    n.position = position;
    n.velocity = velocity;

    // Assiette : la pente au sol, l'inclinaison dans les virages pour une moto.
    let rate = 3.0 * dt;
    if grounded {
        let (pitch_t, roll_t) =
            slope_angles(ground, position, n.yaw, p.length.max(p.wheelbase), p.track);
        n.pitch = approach(s.pitch, pitch_t, rate);
        n.roll = if p.max_lean > 0.0 {
            let lean = (v_long * yaw_rate / GRAVITY)
                .atan()
                .clamp(-p.max_lean, p.max_lean);
            approach(s.roll, lean, p.lean_rate * dt)
        } else {
            approach(s.roll, roll_t, rate)
        };
    }
    let mut flags = s.flags & !(FLAG_GROUNDED | FLAG_IN_WATER);
    if position.y <= new_rest + 0.05 {
        flags |= FLAG_GROUNDED;
    }
    if depth > 0.05 {
        flags |= FLAG_IN_WATER;
    }
    n.flags = flags;
    n.speed = v_long;
    n
}

fn step_boat(
    p: &BoatParams,
    s: &VehicleState,
    input: MoveInput,
    ground: &dyn Ground,
    dt: f32,
) -> VehicleState {
    let mut n = *s;
    let (fwd, right) = heading(s.yaw);
    let pos = s.position;
    let depth = water_depth(ground, pos.x, pos.z);
    let floating = depth > p.draft * 0.5;
    let horizontal = Vec3::new(s.velocity.x, 0.0, s.velocity.z);
    let mut v_long = horizontal.dot(fwd);
    let mut v_lat = horizontal.dot(right);
    let mut vy = s.velocity.y;
    let yaw_rate;
    let mut flags = s.flags & !(FLAG_GROUNDED | FLAG_IN_WATER);
    if floating {
        flags |= FLAG_IN_WATER | FLAG_GROUNDED;
        let thrust = match input.y {
            1.. => p.thrust,
            ..=-1 => -p.thrust * p.reverse_ratio,
            0 => 0.0,
        };
        let drag = p.thrust / (p.max_speed * p.max_speed);
        v_long += (thrust - drag * v_long * v_long.abs()) * dt;
        v_lat /= 1.0 + p.lateral_damping * dt;
        // Le gouvernail a besoin d'eau qui coule : peu d'effet à l'arrêt, inversé en arrière.
        let flow = (v_long / p.rudder_speed).clamp(-1.0, 1.0);
        let effect = if flow.abs() < 0.15 {
            0.15 * if flow < 0.0 { -1.0 } else { 1.0 }
        } else {
            flow
        };
        yaw_rate = -f32::from(input.x) * p.turn_rate * effect;
        let level = ground
            .water_level(pos.x, pos.z)
            .unwrap_or_else(|| ground.height(pos.x, pos.z));
        // Flottaison : ressort vers la ligne de flottaison (le centre du modèle est à la
        // surface, la coque s'enfonce de `draft`).
        let target = level;
        vy += (p.buoyancy * (target - pos.y) - p.water_damping * vy) * dt;
        let speed_ratio = (v_long / p.max_speed).clamp(0.0, 1.0);
        n.pitch = approach(s.pitch, p.planing_pitch * speed_ratio, 0.5 * dt);
        let lean = (v_long * yaw_rate / GRAVITY).atan().clamp(-0.25, 0.25) * 0.5;
        n.roll = approach(s.roll, lean, 0.8 * dt);
    } else {
        // Échoué : la coque frotte, le moteur ne sert à rien… sauf pour se dégager en
        // marche arrière si l'eau est juste derrière (on pousse à la gaffe).
        let behind = pos - fwd * p.length;
        if input.y < 0 && water_depth(ground, behind.x, behind.z) > p.draft {
            v_long = -1.0;
        }
        v_long /= 1.0 + 4.0 * dt;
        v_lat /= 1.0 + 4.0 * dt;
        yaw_rate = 0.0;
        vy -= GRAVITY * dt;
        let (pitch_t, roll_t) = slope_angles(ground, pos, s.yaw, p.length, p.width);
        n.pitch = approach(s.pitch, pitch_t, dt);
        n.roll = approach(s.roll, roll_t, dt);
    }
    n.yaw = wrap_angle(s.yaw + yaw_rate * dt);
    n.yaw_rate = yaw_rate;
    let mut velocity = fwd * v_long + right * v_lat;
    let mut position = pos + velocity * dt;
    // La rive arrête un bateau à flot (il bute, il ne s'échoue pas tout seul).
    if floating && water_depth(ground, position.x, position.z) <= p.draft * 0.5 {
        position.x = pos.x;
        position.z = pos.z;
        velocity = Vec3::ZERO;
        v_long = 0.0;
    }
    position.y = pos.y + vy * dt;
    let floor = ground.height(position.x, position.z) + p.draft * 0.5;
    if position.y < floor {
        position.y = floor;
        vy = vy.max(0.0);
        if !floating {
            flags |= FLAG_GROUNDED;
        }
    }
    velocity.y = vy;
    n.position = position;
    n.velocity = velocity;
    n.flags = flags;
    n.speed = v_long;
    n
}

/// Avant 3D d'un avion (lacet + tangage).
fn plane_forward(yaw: f32, pitch: f32) -> Vec3 {
    let (sy, cy) = yaw.sin_cos();
    let (sp, cp) = pitch.sin_cos();
    Vec3::new(-sy * cp, sp, -cy * cp)
}

fn step_plane(
    p: &PlaneParams,
    s: &VehicleState,
    input: MoveInput,
    ground: &dyn Ground,
    dt: f32,
) -> VehicleState {
    let mut n = *s;
    let pos = s.position;
    let surface = |x: f32, z: f32| {
        let h = ground.height(x, z);
        ground.water_level(x, z).map_or(h, |w| w.max(h))
    };
    let floor = surface(pos.x, pos.z) + p.gear_height;
    let on_ground = s.has(FLAG_GROUNDED) && pos.y <= floor + 0.05;

    // Gaz. Un avion accidenté repart après un nouveau plein gaz.
    let mut flags = s.flags;
    if input.pressed(BUTTON_THROTTLE_UP) {
        n.throttle = (s.throttle + p.throttle_rate * dt).min(1.0);
        flags &= !FLAG_CRASHED;
    } else if input.pressed(BUTTON_THROTTLE_DOWN) {
        n.throttle = (s.throttle - p.throttle_rate * dt).max(0.0);
    }
    if flags & FLAG_CRASHED != 0 {
        n.throttle = 0.0;
    }
    let mut speed = s.speed;
    let authority = ((speed - 0.3 * p.lift_speed) / (0.7 * p.lift_speed)).clamp(0.0, 1.0);
    // Au-dessus du plafond, l'air raréfié : portance, poussée et cabré maximal baissent
    // jusqu'à s'annuler 20 m plus haut (l'avion ne peut plus monter).
    let thin_air = if pos.y > p.ceiling {
        (1.0 - (pos.y - p.ceiling) / 20.0).clamp(0.0, 1.0)
    } else {
        1.0
    };
    let lift = (speed / p.lift_speed).powi(2).min(1.6) * thin_air;
    let rudder = f32::from(i8::from(input.pressed(BUTTON_YAW_LEFT)))
        - f32::from(i8::from(input.pressed(BUTTON_YAW_RIGHT)));
    let drag = p.max_thrust / (p.max_speed * p.max_speed);
    let thrust = n.throttle * p.max_thrust * thin_air;
    let pitch_in = f32::from(input.y);
    let roll_in = -f32::from(input.x);

    let yaw_rate;
    if on_ground {
        // Roulage : roulette de direction, freins, nez qui se lève à la vitesse de rotation.
        n.roll = approach(s.roll, 0.0, 2.0 * dt);
        if pitch_in > 0.0 && speed > 0.85 * p.lift_speed {
            n.pitch = (s.pitch + p.pitch_rate * authority * dt).clamp(0.0, 0.3);
        } else {
            n.pitch = approach(s.pitch, 0.0, 0.5 * dt);
        }
        yaw_rate =
            roll_in * p.taxi_turn * (speed / 4.0).clamp(0.0, 1.0) + rudder * p.yaw_rate * authority;
        let brake = if pitch_in < 0.0 { p.wheel_brake } else { 0.0 };
        speed += (thrust - drag * speed * speed) * dt;
        speed = if speed > 0.0 {
            (speed - (p.rolling + brake) * dt).max(0.0)
        } else {
            0.0
        };
    } else {
        let mut pitch_rate = pitch_in * p.pitch_rate * authority;
        if authority < 0.3 {
            // Décrochage : le nez retombe.
            pitch_rate -= (0.3 - authority) * 1.5;
        }
        let roll_rate = if input.x == 0 {
            -s.roll * 0.4
        } else {
            roll_in * p.roll_rate * authority
        };
        n.pitch = (s.pitch + pitch_rate * dt).clamp(-p.max_pitch, p.max_pitch * thin_air);
        n.roll = (s.roll + roll_rate * dt).clamp(-p.max_roll, p.max_roll);
        // Virage coordonné : l'inclinaison oriente la portance.
        yaw_rate = GRAVITY * n.roll.tan() / speed.max(0.5 * p.lift_speed)
            + rudder * p.yaw_rate * authority;
        speed += (thrust - drag * speed * speed.abs() - GRAVITY * n.pitch.sin()) * dt;
        speed = speed.max(0.0);
    }
    n.yaw = wrap_angle(s.yaw + yaw_rate * dt);
    n.yaw_rate = yaw_rate;
    // Chute quand la portance (inclinée par le roulis) ne compense plus le poids.
    let mut sink = s.sink + (GRAVITY * (1.0 - lift * n.roll.cos()) - p.sink_damping * s.sink) * dt;
    if on_ground {
        sink = 0.0;
        if lift * n.pitch.cos() > 1.0 && n.pitch > 0.05 {
            sink = -0.5; // décollage
        }
    }
    let mut velocity = plane_forward(n.yaw, n.pitch) * speed;
    velocity.y -= sink;
    let mut position = pos + velocity * dt;
    let new_floor = surface(position.x, position.z) + p.gear_height;
    flags &= !(FLAG_GROUNDED | FLAG_IN_WATER);
    if position.y <= new_floor {
        let vertical = -velocity.y;
        let hard =
            !on_ground && (vertical > p.crash_speed || n.roll.abs() > 0.5 || n.pitch < -0.25);
        position.y = new_floor;
        velocity.y = 0.0;
        sink = 0.0;
        n.pitch = n.pitch.max(0.0);
        flags |= FLAG_GROUNDED;
        if hard {
            flags |= FLAG_CRASHED;
            speed = 0.0;
            velocity = Vec3::ZERO;
            n.throttle = 0.0;
        }
        if water_depth(ground, position.x, position.z) > 0.0 {
            flags |= FLAG_IN_WATER;
        }
    }
    n.speed = speed;
    n.sink = sink;
    n.position = position;
    n.velocity = velocity;
    n.flags = flags;
    n
}

fn step_horse(
    p: &HorseParams,
    s: &VehicleState,
    input: MoveInput,
    ground: &dyn Ground,
    dt: f32,
) -> VehicleState {
    let mut n = *s;
    let pos = s.position;
    let depth = water_depth(ground, pos.x, pos.z);
    let swimming = depth > p.swim_depth;
    let mut flags = s.flags;
    // Épuisement : galop interdit jusqu'à récupération.
    if s.stamina <= 0.0 {
        flags |= FLAG_EXHAUSTED;
    } else if s.stamina >= p.stamina_recover {
        flags &= !FLAG_EXHAUSTED;
    }
    let exhausted = flags & FLAG_EXHAUSTED != 0;
    let gait: u8 = match input.y {
        1.. if input.pressed(BUTTON_SLOW) => 1,
        1.. if input.pressed(BUTTON_SPRINT) && !exhausted => 3,
        1.. => 2,
        ..=-1 => 4,
        0 => 0,
    };
    let mut target = match gait {
        1 => p.walk_speed,
        2 => p.trot_speed,
        3 => p.gallop_speed,
        4 => -p.back_speed,
        _ => 0.0,
    };
    if swimming {
        target = target.clamp(-p.swim_speed, p.swim_speed);
    }
    let accel = if target.abs() > s.speed.abs() {
        p.acceleration
    } else {
        2.0 * p.acceleration
    };
    let grounded = s.has(FLAG_GROUNDED) || swimming;
    let speed = if grounded {
        approach(s.speed, target, accel * dt)
    } else {
        s.speed
    };
    let galloping = speed > p.trot_speed + 0.5;
    let regen = if speed.abs() < 0.1 { 2.0 } else { 1.0 };
    n.stamina = if galloping {
        s.stamina - p.stamina_drain * dt
    } else {
        s.stamina + p.stamina_regen * regen * dt
    }
    .clamp(0.0, 1.0);
    // Rotation, plus vive au pas qu'au galop ; possible sur place.
    let t = (speed.abs() / p.gallop_speed).clamp(0.0, 1.0);
    let turn = p.turn_rate + (p.gallop_turn_rate - p.turn_rate) * t;
    let yaw_rate = -f32::from(input.x) * turn;
    n.yaw = wrap_angle(s.yaw + yaw_rate * dt);
    n.yaw_rate = yaw_rate;
    let (fwd, _) = heading(n.yaw);
    let mut vy = s.velocity.y;
    let jump_edge = input.pressed(BUTTON_JUMP) && s.last_buttons & BUTTON_JUMP == 0;
    if jump_edge
        && s.has(FLAG_GROUNDED)
        && !swimming
        && !exhausted
        && speed >= p.walk_speed * 0.9
        && n.stamina >= p.jump_cost
    {
        vy = p.jump_speed;
        n.stamina -= p.jump_cost;
    }
    vy -= GRAVITY * dt;
    let mut position = pos + fwd * speed * dt;
    position.y = pos.y + vy * dt;
    let floor_at = |x: f32, z: f32| {
        let h = ground.height(x, z);
        if water_depth(ground, x, z) > p.swim_depth {
            ground.water_level(x, z).map_or(h, |w| w - p.swim_depth)
        } else {
            h
        }
    };
    let floor = floor_at(position.x, position.z);
    flags &= !(FLAG_GROUNDED | FLAG_IN_WATER);
    let rising = vy > 0.0;
    if position.y <= floor || (!rising && s.has(FLAG_GROUNDED) && position.y < floor + 0.3) {
        position.y = floor;
        vy = 0.0;
        flags |= FLAG_GROUNDED;
    }
    if water_depth(ground, position.x, position.z) > 0.05 {
        flags |= FLAG_IN_WATER;
    }
    let (pitch_t, _) = slope_angles(ground, position, n.yaw, p.length, 0.6);
    n.pitch = approach(s.pitch, if swimming { 0.0 } else { pitch_t }, 2.0 * dt);
    n.roll = approach(s.roll, 0.0, 2.0 * dt);
    n.speed = speed;
    n.gait = gait;
    n.position = position;
    n.velocity = fwd * speed + Vec3::Y * vy;
    n.flags = flags;
    n
}

/// Position au sol (x, z) → hauteur de repos du véhicule, pour le faire apparaître posé.
#[must_use]
pub fn resting_height(params: &VehicleParams, ground: &dyn Ground, at: Vec2) -> f32 {
    let h = ground.height(at.x, at.y);
    match params {
        VehicleParams::Car(p) => h + p.ride_height,
        VehicleParams::RealCar(p) => h + p.ride_height,
        VehicleParams::Moto(p) => h + p.ride_height,
        VehicleParams::Boat(p) => ground
            .water_level(at.x, at.y)
            .map_or(h + p.draft * 0.5, |w| w.max(h + p.draft * 0.5)),
        VehicleParams::Plane(p) => {
            ground.water_level(at.x, at.y).map_or(h, |w| w.max(h)) + p.gear_height
        }
        VehicleParams::Horse(_) => h,
        VehicleParams::Built(b) => {
            let water = ground.water_level(at.x, at.y).filter(|w| *w > h);
            match (b.afloat(), water) {
                (Some(above), Some(water)) => (water + above).max(h + b.rest()),
                _ => water.map_or(h, |w| w.max(h)) + b.rest(),
            }
        }
    }
}

/// État initial posé au sol en (x, z), mesurés depuis [`Ground::origin`], orienté `yaw`. Un avion placé à plus de 10 m du sol
/// (`altitude`) apparaît en vol, gaz à 70 %, à 1,3 × la vitesse de portance.
#[must_use]
pub fn initial_state(
    params: &VehicleParams,
    ground: &dyn Ground,
    at: Vec2,
    altitude: Option<f32>,
    yaw: f32,
) -> VehicleState {
    let rest = resting_height(params, ground, at);
    let mut state = VehicleState::at(Vec3::new(at.x, rest, at.y), yaw);
    state.flags = FLAG_GROUNDED;
    if let Some(p) = params.real_car() {
        // Posée à plat sur une pente, ses suspensions la feraient bondir.
        let on = AtLevel {
            ground,
            level: rest,
        };
        (state.pitch, state.roll) = slope_angles(&on, state.position, yaw, p.wheelbase, p.track);
    }
    if let (VehicleParams::Plane(p), Some(alt)) = (params, altitude)
        && alt > rest + 10.0
    {
        state.position.y = alt;
        state.speed = p.lift_speed * 1.3;
        state.throttle = 0.7;
        state.flags = 0;
        state.velocity = plane_forward(yaw, 0.0) * state.speed;
    }
    if let (Some(b), Some(alt)) = (params.built().filter(|b| b.flies()), altitude)
        && let Core::Machine(m) = &b.core
        && alt > rest + 10.0
    {
        state.position.y = alt;
        state.flags = 0;
        if b.family == VehicleKind::Plane {
            state.throttle = 0.7;
            state.machine.gas = 0.7;
            // Train rentré s'il rentre : il vole déjà.
            state.machine.flight.gear = 0.0;
            state.speed = m.stall_speed().unwrap_or(20.0) * 1.5;
            // Il vole depuis un moment : la masse d'air l'emporte déjà.
            state.velocity = plane_forward(yaw, 0.0) * state.speed + ground.wind(state.position);
        } else {
            state.throttle = (1.0 / (1.0 + m.hover_margin())).clamp(0.0, 1.0);
        }
    }
    if water_depth(ground, at.x, at.y) > 0.05 {
        state.flags |= FLAG_IN_WATER;
    }
    state.placed_from(ground.origin())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controls::drive_input;
    use crate::ground::{Lake, SimpleGround};
    use crate::params::VehicleKind;

    const DT: f32 = 0.05;

    fn run(
        kind: VehicleKind,
        ground: &dyn Ground,
        start: VehicleState,
        input: MoveInput,
        ticks: usize,
    ) -> VehicleState {
        let params = VehicleParams::default_for(kind);
        let mut s = start;
        for _ in 0..ticks {
            s = step(&params, &s, input, ground, DT);
            assert!(s.position.is_finite(), "{kind:?} : {s:?}");
        }
        s
    }

    fn start(kind: VehicleKind, ground: &dyn Ground, at: Vec2) -> VehicleState {
        initial_state(&VehicleParams::default_for(kind), ground, at, None, 0.0)
    }

    /// Sol plat (et lac profond) sous un vent d'ouest.
    struct Windy(f32, bool);
    impl Ground for Windy {
        fn height(&self, _x: f32, _z: f32) -> f32 {
            if self.1 { -5.0 } else { 0.0 }
        }
        fn water_level(&self, _x: f32, _z: f32) -> Option<f32> {
            self.1.then_some(0.0)
        }
        fn wind(&self, _p: Vec3) -> Vec3 {
            Vec3::X * self.0
        }
    }

    #[test]
    fn wind_drifts_boats_and_planes_but_not_a_parked_car() {
        let still = MoveInput::default();
        let moved = |kind, wind, lake, at: VehicleState, input| {
            let ground = Windy(wind, lake);
            run(kind, &ground, at, input, 200).position.x - at.position.x
        };
        let car = start(VehicleKind::Car, &Windy(0.0, false), Vec2::ZERO);
        assert!(moved(VehicleKind::Car, 30.0, false, car, still).abs() < 0.05);
        // Un ouragan de 90 m/s emporte une voiture.
        assert!(moved(VehicleKind::Car, 90.0, false, car, still) > 5.0);
        let boat = start(VehicleKind::Boat, &Windy(0.0, true), Vec2::ZERO);
        let drift = moved(VehicleKind::Boat, 15.0, true, boat, still);
        assert!((0.3..20.0).contains(&drift), "bateau : {drift} m en 10 s");
        // Cap au nord par vent d'ouest : l'avion dérive de tout le chemin fait par l'air.
        let mut plane = start(VehicleKind::Plane, &Windy(0.0, false), Vec2::ZERO);
        plane.position.y = 150.0;
        plane.speed = 60.0;
        plane.throttle = 0.7;
        plane.velocity = Vec3::NEG_Z * 60.0;
        plane.flags = 0;
        let calm = moved(VehicleKind::Plane, 0.0, false, plane, still);
        let drift = moved(VehicleKind::Plane, 10.0, false, plane, still) - calm;
        assert!((drift - 100.0).abs() < 2.0, "avion : {drift} m en 10 s");
    }

    #[test]
    fn a_realistic_car_feels_the_wind() {
        let mut real = RealCarParams::preset("berline").unwrap();
        // Vent de travers (X), voiture cap au nord, ou de face quand elle va vers l'ouest.
        let after = |p: &RealCarParams, wind: f32, yaw: f32, throttle: i8, seconds: f32| {
            let params = VehicleParams::RealCar(*p);
            let ground = Windy(wind, false);
            let mut s = initial_state(&params, &ground, Vec2::ZERO, None, yaw);
            for _ in 0..(seconds * 20.0) as u32 {
                s = step(&params, &s, drive_input(throttle, 0, 0), &ground, 0.05);
            }
            s
        };
        let west = std::f32::consts::FRAC_PI_2;
        for arcade in [0.0, 1.0] {
            real.arcade = arcade;
            let calm = after(&real, 0.0, 0.0, 0, 5.0).position.x;
            let parked = after(&real, 25.0, 0.0, 0, 5.0).position.x;
            assert!((parked - calm).abs() < 0.1, "garée : {parked} m");
            let calm = after(&real, 0.0, west, 1, 20.0);
            let head = after(&real, 15.0, west, 1, 20.0);
            assert!(calm.position.x < -100.0, "{:?}", calm.position);
            let lost = calm.ground_speed() - head.ground_speed();
            assert!((1.0..15.0).contains(&lost), "vent de face : {lost} m/s");
        }
        // De travers, les pneus réalistes cèdent un peu ; ceux du modèle arcade tiennent.
        real.arcade = 0.0;
        let swept = after(&real, 20.0, 0.0, 1, 10.0).position.x;
        assert!((0.05..20.0).contains(&swept), "vent de travers : {swept} m");
    }

    /// Mur plein au nord de z = −20.
    struct Wall;
    impl Ground for Wall {
        fn height(&self, _x: f32, _z: f32) -> f32 {
            0.0
        }
        fn water_level(&self, _x: f32, _z: f32) -> Option<f32> {
            None
        }
        fn push_out(&self, center: Vec2, radius: f32) -> Vec2 {
            Vec2::new(center.x, center.y.max(-20.0 + radius))
        }
    }

    #[test]
    fn a_wall_stops_a_car_at_full_throttle() {
        let s0 = start(VehicleKind::Car, &Wall, Vec2::ZERO);
        let s = run(VehicleKind::Car, &Wall, s0, drive_input(1, 0, 0), 200);
        let half = VehicleParams::default_for(VehicleKind::Car).length() * 0.5;
        assert!(
            s.position.z >= -20.0 + half - 0.05,
            "traverse le mur : {s:?}"
        );
        assert!(s.position.z < -10.0, "n'a pas atteint le mur : {s:?}");
        assert!(s.ground_speed() < 1.0, "{s:?}");
    }

    #[test]
    fn car_accelerates_brakes_turns_and_drifts() {
        let g = SimpleGround::flat();
        let s0 = start(VehicleKind::Car, &g, Vec2::ZERO);
        assert!((s0.position.y - 0.5).abs() < 1e-6);
        // Au repos, la suspension tient : pas de dérive verticale.
        let idle = run(VehicleKind::Car, &g, s0, MoveInput::default(), 100);
        assert!((idle.position - s0.position).length() < 1e-3, "{idle:?}");
        let fast = run(VehicleKind::Car, &g, s0, drive_input(1, 0, 0), 200);
        assert!(fast.ground_speed() > 30.0, "{}", fast.ground_speed());
        assert!(
            fast.position.z < -150.0,
            "avance vers −Z : {}",
            fast.position
        );
        assert!(fast.ground_speed() <= 45.0 + 1e-3);
        // Frein jusqu'à l'arrêt (≈ 4 s depuis 45 m/s), puis la même commande recule.
        let car = VehicleParams::default_for(VehicleKind::Car);
        let mut stopped = fast;
        let mut brake_ticks = 0;
        while stopped.speed > 0.05 && brake_ticks < 120 {
            stopped = step(&car, &stopped, drive_input(-1, 0, 0), &g, DT);
            brake_ticks += 1;
        }
        assert!(
            brake_ticks < 120 && stopped.ground_speed() < 0.6,
            "{stopped:?}"
        );
        // Marche arrière puis virage à droite : le lacet diminue.
        let back = run(VehicleKind::Car, &g, stopped, drive_input(-1, 0, 0), 60);
        assert!(back.speed < -4.0);
        let mut s = run(VehicleKind::Car, &g, s0, drive_input(1, 0, 0), 60);
        let yaw0 = s.yaw;
        s = run(VehicleKind::Car, &g, s, drive_input(1, 1, 0), 20);
        assert!(s.yaw < yaw0 - 0.3, "virage à droite : {} → {}", yaw0, s.yaw);
        // Frein à main en virage : la dérive (vitesse latérale) dure plus longtemps.
        let drift = |buttons| {
            let s = run(VehicleKind::Car, &g, s0, drive_input(1, 0, 0), 80);
            let s = run(VehicleKind::Car, &g, s, drive_input(0, -1, buttons), 10);
            let (_, right) = heading(s.yaw);
            Vec3::new(s.velocity.x, 0.0, s.velocity.z).dot(right).abs()
        };
        assert!(drift(BUTTON_HANDBRAKE) > drift(0) * 2.0);
    }

    #[test]
    fn car_follows_hills_and_drowns_in_lake() {
        let g = SimpleGround::flat().with_hills(3.0, 120.0);
        let s0 = start(VehicleKind::Car, &g, Vec2::new(0.0, 0.0));
        let mut s = s0;
        let params = VehicleParams::default_for(VehicleKind::Car);
        let mut max_gap: f32 = 0.0;
        for _ in 0..300 {
            s = step(&params, &s, drive_input(1, 1, 0), &g, DT);
            let gap = s.position.y - g.height(s.position.x, s.position.z);
            max_gap = max_gap.max(gap);
            assert!(gap > 0.15, "sous le sol : {gap}");
        }
        assert!(max_gap < 2.5, "décollage excessif : {max_gap}");
        let lake = SimpleGround::flat().with_lake(Lake {
            min: Vec2::new(-50.0, -200.0),
            max: Vec2::new(50.0, -40.0),
            level: 0.0,
            depth: 2.0,
        });
        let s = run(
            VehicleKind::Car,
            &lake,
            start(VehicleKind::Car, &lake, Vec2::ZERO),
            drive_input(1, 0, 0),
            200,
        );
        assert!(s.has(FLAG_IN_WATER));
        assert!(s.ground_speed() < 1.0, "noyée : {}", s.ground_speed());
    }

    #[test]
    fn moto_leans_into_turns() {
        let g = SimpleGround::flat();
        let s = run(
            VehicleKind::Moto,
            &g,
            start(VehicleKind::Moto, &g, Vec2::ZERO),
            drive_input(1, 0, 0),
            60,
        );
        let s = run(VehicleKind::Moto, &g, s, drive_input(1, -1, 0), 20);
        assert!(
            s.yaw_rate > 0.1 && s.roll > 0.2,
            "virage à gauche penché : {s:?}"
        );
        let s = run(VehicleKind::Moto, &g, s, drive_input(1, 1, 0), 30);
        assert!(s.roll < -0.2, "penche à droite : {}", s.roll);
    }

    #[test]
    fn boat_floats_only_on_water() {
        let lake = Lake {
            min: Vec2::new(-100.0, -400.0),
            max: Vec2::new(100.0, 50.0),
            level: 0.0,
            depth: 3.0,
        };
        let g = SimpleGround::flat().with_lake(lake);
        let s0 = start(VehicleKind::Boat, &g, Vec2::ZERO);
        let idle = run(VehicleKind::Boat, &g, s0, MoveInput::default(), 100);
        assert!(idle.position.y.abs() < 0.05, "flotte : {}", idle.position.y);
        let s = run(VehicleKind::Boat, &g, s0, drive_input(1, 0, 0), 200);
        assert!(
            s.ground_speed() > 15.0 && s.ground_speed() <= 18.01,
            "{}",
            s.ground_speed()
        );
        assert!(s.pitch > 0.05, "déjauge");
        let turned = run(VehicleKind::Boat, &g, s, drive_input(1, 1, 0), 40);
        assert!(turned.yaw < s.yaw - 0.5);
        // Hors de l'eau : immobile, même plein gaz.
        let dry = SimpleGround::flat();
        let s = run(
            VehicleKind::Boat,
            &dry,
            start(VehicleKind::Boat, &dry, Vec2::ZERO),
            drive_input(1, 0, 0),
            100,
        );
        assert!(s.ground_speed() < 0.01 && !s.has(FLAG_IN_WATER));
        // Il s'échoue en arrivant sur la rive.
        let mut s = s0;
        s.yaw = 0.0;
        let s = run(VehicleKind::Boat, &g, s, drive_input(1, 0, 0), 1200);
        assert!(
            s.position.z > -400.0 - 10.0 && s.ground_speed() < 1.0,
            "{s:?}"
        );
    }

    #[test]
    fn plane_takes_off_flies_turns_and_lands() {
        let g = SimpleGround::flat();
        let p = VehicleParams::default_for(VehicleKind::Plane);
        let mut s = start(VehicleKind::Plane, &g, Vec2::ZERO);
        assert!((s.position.y - 1.2).abs() < 1e-6);
        // Plein gaz au sol : roule puis décolle en tirant le manche.
        let mut took_off = None;
        for t in 0..1200 {
            let pull = if s.speed > 30.0 { 1 } else { 0 };
            s = step(&p, &s, drive_input(pull, 0, BUTTON_THROTTLE_UP), &g, DT);
            if s.position.y > 20.0 && took_off.is_none() {
                took_off = Some(t);
            }
            if s.position.y > 100.0 {
                break;
            }
        }
        assert!(took_off.is_some(), "n'a pas décollé : {s:?}");
        assert!(s.position.y > 100.0 && !s.has(FLAG_GROUNDED), "{s:?}");
        // Palier puis virage à gauche incliné.
        for _ in 0..40 {
            let y = if s.pitch > 0.02 {
                -1
            } else if s.pitch < -0.02 {
                1
            } else {
                0
            };
            s = step(&p, &s, drive_input(y, 0, 0), &g, DT);
        }
        let yaw0 = s.yaw;
        for _ in 0..15 {
            s = step(&p, &s, drive_input(0, -1, 0), &g, DT);
        }
        assert!(s.roll > 0.3, "inclinaison : {}", s.roll);
        for _ in 0..30 {
            let y = if s.pitch < 0.05 { 1 } else { 0 };
            s = step(&p, &s, drive_input(y, 0, 0), &g, DT);
        }
        assert!(
            wrap_angle(s.yaw - yaw0) > 0.3,
            "vire à gauche : {} → {}",
            yaw0,
            s.yaw
        );
        // Ne dépasse jamais le plafond de beaucoup.
        let mut high = s;
        for _ in 0..2000 {
            high = step(&p, &high, drive_input(1, 0, BUTTON_THROTTLE_UP), &g, DT);
        }
        assert!(high.position.y < 300.0, "plafond : {}", high.position.y);
        // Atterrissage : gaz réduits, descente douce, roulage jusqu'à l'arrêt.
        let mut s = initial_state(&p, &g, Vec2::ZERO, Some(30.0), 0.0);
        s.throttle = 0.3;
        let mut landed = false;
        for _ in 0..3000 {
            let target_pitch = if s.position.y > 6.0 { -0.06 } else { 0.04 };
            let y = if s.pitch < target_pitch { 1 } else { -1 };
            let buttons = if s.speed > 34.0 {
                BUTTON_THROTTLE_DOWN
            } else {
                0
            };
            let y = if s.has(FLAG_GROUNDED) { -1 } else { y };
            s = step(&p, &s, drive_input(y, 0, buttons), &g, DT);
            if s.has(FLAG_GROUNDED) && s.speed < 0.1 {
                landed = true;
                break;
            }
        }
        assert!(landed, "{s:?}");
        assert!(!s.has(FLAG_CRASHED), "atterrissage doux : {s:?}");
        // Piqué à pleine vitesse vers le sol : crash.
        let mut s = initial_state(&p, &g, Vec2::ZERO, Some(60.0), 0.0);
        s.pitch = -0.6;
        for _ in 0..400 {
            s = step(&p, &s, drive_input(0, 0, 0), &g, DT);
            if s.has(FLAG_GROUNDED) {
                break;
            }
        }
        assert!(s.has(FLAG_CRASHED), "{s:?}");
    }

    #[test]
    fn horse_gaits_stamina_jump_and_swim() {
        let g = SimpleGround::flat();
        let p = VehicleParams::default_for(VehicleKind::Horse);
        let s0 = start(VehicleKind::Horse, &g, Vec2::ZERO);
        let trot = run(VehicleKind::Horse, &g, s0, drive_input(1, 0, 0), 40);
        assert!((trot.speed - 4.5).abs() < 1e-3 && trot.gait == 2);
        let walk = run(
            VehicleKind::Horse,
            &g,
            s0,
            drive_input(1, 0, BUTTON_SLOW),
            40,
        );
        assert!((walk.speed - 1.7).abs() < 1e-3);
        // Galop jusqu'à épuisement, puis retour au trot forcé.
        let mut s = s0;
        let mut exhausted_at = None;
        for t in 0..600 {
            s = step(&p, &s, drive_input(1, 0, BUTTON_SPRINT), &g, DT);
            if s.has(FLAG_EXHAUSTED) && exhausted_at.is_none() {
                exhausted_at = Some(t);
            }
        }
        let t = exhausted_at.expect("épuisé");
        assert!((200..400).contains(&t), "≈ 14 s de galop : {t} ticks");
        assert!(s.speed <= 4.5 + 1e-3, "trot forcé : {}", s.speed);
        // Saut : front montant seulement, ≈ 1 m de haut, retombe au sol.
        let mut s = trot;
        let mut top: f32 = 0.0;
        for t in 0..30 {
            let b = if t < 10 { BUTTON_JUMP } else { 0 };
            s = step(&p, &s, drive_input(1, 0, b), &g, DT);
            top = top.max(s.position.y);
        }
        assert!((0.8..1.3).contains(&top), "hauteur du saut : {top}");
        assert!(s.has(FLAG_GROUNDED) && s.position.y.abs() < 1e-6);
        // Nage lentement en eau profonde.
        let lake = g.clone().with_lake(Lake {
            min: Vec2::new(-20.0, -20.0),
            max: Vec2::new(20.0, 20.0),
            level: 0.0,
            depth: 3.0,
        });
        let s = run(
            VehicleKind::Horse,
            &lake,
            start(VehicleKind::Horse, &lake, Vec2::ZERO),
            drive_input(1, 0, BUTTON_SPRINT),
            20,
        );
        assert!(s.speed <= 1.2 + 1e-3 && s.has(FLAG_IN_WATER), "{s:?}");
    }

    #[test]
    fn simulation_is_bit_exact() {
        let g = SimpleGround::flat().with_hills(2.0, 60.0);
        for kind in VehicleKind::ALL {
            let p = VehicleParams::default_for(kind);
            let s0 = initial_state(&p, &g, Vec2::new(3.0, 4.0), Some(80.0), 0.3);
            let inputs: Vec<MoveInput> = (0..300)
                .map(|i: i32| {
                    drive_input(
                        ((i / 37) % 3 - 1) as i8,
                        ((i / 23) % 3 - 1) as i8,
                        (i % 64) as u8,
                    )
                })
                .collect();
            let a = inputs.iter().fold(s0, |s, i| step(&p, &s, *i, &g, DT));
            let b = inputs.iter().fold(s0, |s, i| step(&p, &s, *i, &g, DT));
            assert_eq!(a.encode(), b.encode(), "{kind:?}");
        }
    }
}
