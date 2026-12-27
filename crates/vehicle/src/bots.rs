//! Bots conducteurs (côté serveur) : vont de point en point au hasard dans leur zone, de
//! façon déterministe. Une seule fonction, [`ai_input`], produit l'entrée du tick : la même
//! que celle d'un joueur, donc la même physique.

use glam::{DVec2, Vec2, Vec3};
use se_net::MoveInput;

use crate::components::VehicleAi;
use crate::controls::{
    BUTTON_JUMP, BUTTON_SPRINT, BUTTON_THROTTLE_DOWN, BUTTON_THROTTLE_UP, drive_input,
};
use crate::ground::{Ground, water_depth};
use crate::machine::{Built, Core};
use crate::params::{VehicleKind, VehicleParams};
use crate::physics::wrap_angle;
use crate::state::{FLAG_GROUNDED, VehicleState};

/// Distance (m) à laquelle un point visé est atteint.
const REACHED: f32 = 12.0;
/// Freinage (m/s²) sur lequel compte un bot terrestre pour ne pas sortir de sa zone.
const ZONE_BRAKING: f32 = 3.0;
/// Débord toléré autour de la zone (m), et allure (m/s) pour tourner court ou y revenir.
const ZONE_MARGIN: f32 = 6.0;
const TURNING_SPEED: f32 = 5.0;
/// Ticks avant d'abandonner un point visé (bloqué contre une rive…).
const GIVE_UP_TICKS: u32 = 900;

fn next_u32(rng: &mut u64) -> u32 {
    // xorshift64* : déterministe et suffisant pour des bots.
    let mut x = *rng;
    x ^= x >> 12;
    x ^= x << 25;
    x ^= x >> 27;
    *rng = x;
    (x.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 32) as u32
}

fn unit(rng: &mut u64) -> f32 {
    next_u32(rng) as f32 / u32::MAX as f32
}

impl VehicleAi {
    /// Bot n° `index` dans la zone [`min`, `max`] (x, z).
    #[must_use]
    pub fn new(index: u64, min: Vec2, max: Vec2) -> Self {
        let mut rng = index
            .wrapping_mul(0x9E37_79B9_7F4A_7C15)
            .wrapping_add(0xD1B5_4A32_D192_ED03);
        if rng == 0 {
            rng = 1;
        }
        let mut ai = Self {
            rng,
            area_min: min.min(max),
            area_max: max.max(min),
            ..Self::default()
        };
        ai.cruise_altitude = 90.0 + unit(&mut ai.rng) * 100.0;
        ai
    }

    /// Le même bot, ses places mesurées depuis `origin` (x, z).
    fn seen_from(&self, origin: DVec2) -> Self {
        let near = |p: Vec2| (p.as_dvec2() - origin).as_vec2();
        Self {
            area_min: near(self.area_min),
            area_max: near(self.area_max),
            target: near(self.target),
            ..*self
        }
    }

    /// Point au hasard dans la zone.
    pub fn random_point(&mut self) -> Vec2 {
        let t = Vec2::new(unit(&mut self.rng), unit(&mut self.rng));
        self.area_min + (self.area_max - self.area_min) * t
    }

    /// Un point est atteint à cette distance (m), réduite dans une petite zone.
    fn reach(&self) -> f32 {
        let size = self.area_max - self.area_min;
        (size.min_element() * 0.25).clamp(5.0, REACHED)
    }

    /// Vitesse (m/s) qu'un bot terrestre peut tenir sans sortir de sa zone, au cap `yaw`.
    fn safe_speed(&self, here: Vec2, yaw: f32, error: f32) -> f32 {
        let forward = Vec2::new(-yaw.sin(), -yaw.cos());
        let (min, max) = (self.area_min - ZONE_MARGIN, self.area_max + ZONE_MARGIN);
        let mut room = f32::INFINITY;
        for (p, f, lo, hi) in [
            (here.x, forward.x, min.x, max.x),
            (here.y, forward.y, min.y, max.y),
        ] {
            if f.abs() > 1e-3 {
                let left = if f > 0.0 { hi - p } else { p - lo };
                room = room.min((left / f.abs()).max(0.0));
            }
        }
        let mut speed = (2.0 * ZONE_BRAKING * room).sqrt();
        if error.abs() > 0.9 {
            // Point visé sur le côté ou derrière : plus il est près, plus il faut tourner court.
            speed = speed.min(self.target.distance(here) * 0.3);
        }
        speed.max(TURNING_SPEED)
    }

    fn pick_target(&mut self, params: &VehicleParams, ground: &dyn Ground) {
        self.ticks = 0;
        // Un bateau ne vise que de l'eau (16 essais, sinon il reste où il est).
        for _ in 0..16 {
            let p = self.random_point();
            let ok = match params {
                VehicleParams::Boat(b) => water_depth(ground, p.x, p.y) > b.draft * 2.0,
                VehicleParams::Built(b) if b.afloat().is_some() => {
                    water_depth(ground, p.x, p.y) > b.size.y
                }
                _ => true,
            };
            if ok {
                self.target = p;
                return;
            }
        }
    }
}

/// Signe de la commande qui ramène `value` vers `target` (zone morte ± `dead`).
fn toward(value: f32, target: f32, dead: f32) -> i8 {
    if value < target - dead {
        1
    } else if value > target + dead {
        -1
    } else {
        0
    }
}

/// Entretien d'un véhicule de bot, que personne ne vient ravitailler ni dépanner : réservoir
/// presque vide ou pneus usés, il repart à neuf ; retourné et bloqué, il est remis sur ses roues.
pub(crate) fn look_after(
    ai: &VehicleAi,
    params: &VehicleParams,
    state: &mut VehicleState,
    ground: &dyn Ground,
) {
    /// Part du réservoir ou des pneus consommée avant l'entretien.
    const WORN: f32 = 0.9;
    let car = match params {
        VehicleParams::RealCar(p) => Some(p),
        VehicleParams::Built(b) => match &b.core {
            Core::Car(p) => Some(&**p),
            Core::Machine(_) => None,
        },
        _ => None,
    };
    if let Some(p) = car {
        if state.car.fuel_used > p.fuel_capacity * WORN {
            state.car.fuel_used = 0.0;
        }
        if state.car.tyre_wear.iter().any(|w| *w > WORN) {
            state.car.tyre_wear = Default::default();
            (0..4).for_each(|i| state.car.rubber.renew(i));
        }
    }
    if state.machine.used > WORN {
        state.machine.used = 0.0;
    }
    let up = state.pitch.cos() * state.roll.cos();
    if ai.ticks >= GIVE_UP_TICKS && up < 0.3 && state.velocity.length() < 5.0 {
        let origin = ground.origin();
        let near = state.seen_from(origin).position;
        let y = crate::physics::resting_height(params, ground, Vec2::new(near.x, near.z));
        *state = VehicleState::at(near.with_y(y), state.yaw).placed_from(origin);
    }
}

/// Entrée du tick pour un bot (met à jour son point visé).
pub fn ai_input(
    ai: &mut VehicleAi,
    params: &VehicleParams,
    state: &VehicleState,
    ground: &dyn Ground,
) -> MoveInput {
    // Tout se mesure dans le repère du sol, comme la physique (phase 113) : à 100 km du centre, une
    // place du monde est arrondie à 8 mm, assez pour voir la rive un tick trop tôt.
    let origin = DVec2::new(ground.origin().x, ground.origin().z);
    let state = &state.seen_from(ground.origin());
    let here = Vec2::new(state.position.x, state.position.z);
    let mut near = ai.seen_from(origin);
    near.ticks += 1;
    let aimless = ai.target == Vec2::ZERO;
    if aimless || here.distance(near.target) < near.reach() || near.ticks > GIVE_UP_TICKS {
        let before = near.target;
        near.pick_target(params, ground);
        if near.target != before {
            ai.target = (near.target.as_dvec2() + origin).as_vec2();
        }
    }
    (ai.rng, ai.ticks) = (near.rng, near.ticks);
    let ai = &near;
    let to = ai.target - here;
    // Cap voulu : avant = (−sin lacet, −cos lacet) dans le plan (x, z).
    let desired = (-to.x).atan2(-to.y);
    let error = wrap_angle(desired - state.yaw);
    // x = +1 tourne à droite (lacet qui diminue).
    let steer = toward(error, 0.0, 0.08);
    match params {
        VehicleParams::Car(_) | VehicleParams::RealCar(_) | VehicleParams::Moto(_) => {
            roll_on(ai, state, here, error, steer)
        }
        VehicleParams::Boat(b) => sail(state, ground, here, steer, b.draft * 2.0),
        VehicleParams::Built(b) => built_input(ai, b, state, ground, error, steer),
        VehicleParams::Horse(h) => {
            let mut buttons = 0;
            let safe = ai.safe_speed(here, state.yaw, error);
            if state.stamina > 0.6 && safe > h.gallop_speed {
                buttons |= BUTTON_SPRINT;
            }
            // Petit saut de temps en temps (front montant : un tick sur 2).
            if ai.ticks % 160 < 2 && ai.ticks.is_multiple_of(2) && state.speed > h.walk_speed {
                buttons |= BUTTON_JUMP;
            }
            drive_input(1, steer, buttons)
        }
        VehicleParams::Plane(p) => fly(ai, state, ground, error, p.lift_speed),
    }
}

/// Véhicule à roues : gaz jusqu'à l'allure qui le garde dans sa zone.
fn roll_on(ai: &VehicleAi, state: &VehicleState, here: Vec2, error: f32, steer: i8) -> MoveInput {
    let sharp = error.abs() > 0.9 && state.ground_speed() > 12.0;
    let spare = ai.safe_speed(here, state.yaw, error) - state.ground_speed();
    let throttle = if spare < -1.0 {
        -1
    } else {
        i8::from(spare > 0.0 && !sharp)
    };
    drive_input(throttle, steer, 0)
}

/// Bateau : regard 3 s devant ; rive proche, il coupe les gaz (marche arrière) et vire.
fn sail(state: &VehicleState, ground: &dyn Ground, here: Vec2, steer: i8, deep: f32) -> MoveInput {
    let ahead = state.ground_speed().max(4.0) * 3.0;
    let fwd = Vec2::new(-state.yaw.sin(), -state.yaw.cos());
    let probe = here + fwd * ahead;
    if water_depth(ground, probe.x, probe.y) <= deep {
        // Marche arrière (gouvernail inversé) jusqu'à retrouver de l'eau devant.
        let turn = if steer == 0 { 1 } else { steer };
        return drive_input(-1, -turn, 0);
    }
    drive_input(1, steer, 0)
}

/// Avion : décolle, rejoint l'altitude de croisière, vire vers son but.
fn fly(
    ai: &VehicleAi,
    state: &VehicleState,
    ground: &dyn Ground,
    error: f32,
    lift_speed: f32,
) -> MoveInput {
    /// Hauteur (m) à partir de laquelle un avion vire sans retenue.
    const FREE_TURN: f32 = 50.0;
    /// Temps (s) de virage qui reste pendant que les ailes reviennent à plat.
    const LEVEL_OFF: f32 = 0.8;
    if state.flags & FLAG_GROUNDED != 0 && state.position.y < ai.cruise_altitude - 20.0 {
        // Décollage dans l'axe : plein gaz, manche tiré à la vitesse de rotation.
        let pull = i8::from(state.speed > lift_speed * 0.9);
        return drive_input(pull, 0, BUTTON_THROTTLE_UP);
    }
    let altitude = state.position.y;
    let climb = ((ai.cruise_altitude - altitude) * 0.01).clamp(-0.15, 0.2);
    // Une impulsion d'un tick bouge le nez d'environ 0,045 rad : une zone morte plus étroite le
    // ferait trembler sans fin de part et d'autre de sa cible.
    let pitch_cmd = toward(state.pitch, climb, 0.04);
    // Près du sol, une aile penchée le toucherait : l'avion monte d'abord, puis vire.
    let room = altitude - ground.height(state.position.x, state.position.z);
    let steep = (room / FREE_TURN).clamp(0.05, 1.0) * 0.6;
    let bank = (error * 1.2).clamp(-steep, steep);
    // Roulis positif = virage à gauche ; x = +1 incline à droite.
    // Une aile qu'on lâche revient à plat : corriger l'inclinaison à chaque tick ferait trembler
    // l'avion pendant tout le virage. Haut dans le ciel, il s'incline donc franchement, tient son
    // virage, puis remet les ailes à plat juste avant son cap.
    let turning = state.roll * error > 0.0 && state.roll.abs() > 0.1;
    let roll_cmd = if room >= FREE_TURN {
        let level_off = state.yaw_rate.abs() * LEVEL_OFF + 0.03;
        let start = if turning {
            level_off
        } else {
            0.2_f32.max(level_off)
        };
        -toward(0.0, error, start)
    } else {
        -toward(state.roll, bank, 0.05)
    };
    let buttons = if state.throttle < 0.75 {
        BUTTON_THROTTLE_UP
    } else if state.throttle > 0.85 {
        BUTTON_THROTTLE_DOWN
    } else {
        0
    };
    drive_input(pitch_cmd, roll_cmd, buttons)
}

/// Véhicule assemblé : même conduite que les autres de sa famille.
fn built_input(
    ai: &VehicleAi,
    b: &Built,
    state: &VehicleState,
    ground: &dyn Ground,
    error: f32,
    steer: i8,
) -> MoveInput {
    match b.family {
        // Un train suit sa voie : il avance.
        VehicleKind::Train => drive_input(1, 0, 0),
        VehicleKind::Car | VehicleKind::Moto | VehicleKind::Horse => {
            let here = Vec2::new(state.position.x, state.position.z);
            let input = roll_on(ai, state, here, error, steer);
            // Une moto freine court toute droite, long quand elle penche.
            if b.land.bike.is_some() && input.y < 0 {
                return drive_input(-1, 0, 0);
            }
            input
        }
        VehicleKind::Boat | VehicleKind::Submarine => {
            let here = Vec2::new(state.position.x, state.position.z);
            sail(state, ground, here, steer, b.size.y)
        }
        VehicleKind::Plane => {
            let stall = match &b.core {
                Core::Machine(m) => m.stall_speed().unwrap_or(20.0),
                Core::Car(_) => 20.0,
            };
            fly(ai, state, ground, error, stall * 1.2)
        }
        VehicleKind::Helicopter | VehicleKind::Spaceship | VehicleKind::Aerostat => {
            let missing = ai.cruise_altitude - state.position.y;
            let buttons = if missing > 3.0 {
                BUTTON_THROTTLE_UP
            } else if missing < -3.0 {
                BUTTON_THROTTLE_DOWN
            } else {
                0
            };
            let clear = i8::from(missing < 0.8 * ai.cruise_altitude && error.abs() < 1.0);
            drive_input(clear, steer, buttons)
        }
    }
}

/// Position et cap de départ du bot n° `index` (graine) : point de sa zone, posé au sol
/// (sur l'eau pour un bateau, en vol pour un avion).
#[must_use]
pub fn bot_start(ai: &mut VehicleAi, params: &VehicleParams, ground: &dyn Ground) -> (Vec3, f32) {
    let mut at = ai.random_point();
    let deep = match params {
        VehicleParams::Boat(b) => Some(b.draft * 2.0),
        VehicleParams::Built(b) if b.afloat().is_some() => Some(b.size.y),
        _ => None,
    };
    if let Some(deep) = deep {
        for _ in 0..32 {
            if water_depth(ground, at.x, at.y) > deep {
                break;
            }
            at = ai.random_point();
        }
    }
    let yaw = (unit(&mut ai.rng) - 0.5) * std::f32::consts::TAU;
    let y = match params {
        VehicleParams::Plane(_) => ai.cruise_altitude,
        VehicleParams::Built(b) if b.flies() => ai.cruise_altitude,
        _ => crate::physics::resting_height(params, ground, at),
    };
    (Vec3::new(at.x, y, at.y), yaw)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ground::{Lake, SimpleGround};
    use crate::params::VehicleKind;
    use crate::physics::{initial_state, step};

    #[test]
    fn ground_bots_stay_in_their_zone() {
        let g = SimpleGround::flat();
        let mut kinds: Vec<(String, VehicleParams)> =
            [VehicleKind::Car, VehicleKind::Moto, VehicleKind::Horse]
                .map(|k| (format!("{k:?}"), VehicleParams::default_for(k)))
                .to_vec();
        for name in ["citadine", "sportive", "camion"] {
            let p = crate::real::RealCarParams::preset(name).unwrap();
            kinds.push((name.to_owned(), VehicleParams::RealCar(p)));
        }
        for name in ["berline", "moto"] {
            let built = crate::workshop::example(name).unwrap().assemble().unwrap();
            kinds.push((
                format!("{name} en pièces"),
                VehicleParams::Built(std::sync::Arc::new(built)),
            ));
        }
        let mut failed = Vec::new();
        for (name, params) in &kinds {
            for half in [12.0, 40.0, 140.0] {
                for index in 0..6 {
                    let mut ai = VehicleAi::new(index, Vec2::splat(-half), Vec2::splat(half));
                    let (start, yaw) = bot_start(&mut ai, params, &g);
                    let at = Vec2::new(start.x, start.z);
                    let mut s = initial_state(params, &g, at, Some(start.y), yaw);
                    let (mut far, mut travelled) = (0.0f32, 0.0);
                    // Une minute.
                    for _ in 0..1200 {
                        let input = ai_input(&mut ai, params, &s, &g);
                        s = step(params, &s, input, &g, 0.05);
                        far = far.max(s.position.x.abs().max(s.position.z.abs()) - half);
                        travelled += s.ground_speed() * 0.05;
                    }
                    if far > 14.0 || travelled < 150.0 {
                        failed.push(format!(
                            "{name}, zone ±{half} m, bot {index} : sort de {far:.0} m, roule {travelled:.0} m"
                        ));
                    }
                }
            }
        }
        assert!(failed.is_empty(), "{}", failed.join("\n"));
    }

    #[test]
    fn bots_reach_targets_and_planes_stay_airborne() {
        let lake = SimpleGround::flat().with_lake(Lake {
            min: Vec2::new(-150.0, -150.0),
            max: Vec2::new(150.0, 150.0),
            level: 0.0,
            depth: 3.0,
        });
        let land = SimpleGround::flat().with_hills(2.0, 90.0);
        let mut deep = lake.clone();
        deep.lakes[0].depth = 12.0;
        for kind in VehicleKind::ALL {
            let g = if kind == VehicleKind::Boat {
                &lake
            } else if kind == VehicleKind::Submarine {
                &deep
            } else {
                &land
            };
            let params = VehicleParams::default_for(kind);
            let (min, max) = (Vec2::splat(-140.0), Vec2::splat(140.0));
            let mut ai = VehicleAi::new(7, min, max);
            let (start, yaw) = bot_start(&mut ai, &params, g);
            let mut s = initial_state(&params, g, Vec2::new(start.x, start.z), Some(start.y), yaw);
            let mut reached = 0;
            let mut last_target = ai.target;
            let mut min_alt = f32::MAX;
            for _ in 0..2400 {
                let input = ai_input(&mut ai, &params, &s, g);
                if ai.target != last_target {
                    reached += 1;
                    last_target = ai.target;
                }
                s = step(&params, &s, input, g, 0.05);
                min_alt = min_alt.min(s.position.y);
            }
            assert!(reached >= 2, "{kind:?} : {reached} points atteints, {s:?}");
            if kind == VehicleKind::Plane {
                assert!(min_alt > 40.0, "l'avion bot vole : altitude min {min_alt}");
            }
            if kind == VehicleKind::Boat {
                assert!(
                    water_depth(g, s.position.x, s.position.z) > 0.0,
                    "{s:?} {ai:?}"
                );
            }
        }
    }

    /// Un avion bot corrige sa route par grands gestes : son nez et ses ailes ne tremblent pas.
    #[test]
    fn bot_planes_fly_smoothly() {
        let g = SimpleGround::flat();
        let mut kinds = vec![(
            "avion simple",
            VehicleParams::default_for(VehicleKind::Plane),
        )];
        for name in ["avion", "avion-de-ligne"] {
            let built = crate::workshop::example(name).unwrap().assemble().unwrap();
            kinds.push((name, VehicleParams::Built(std::sync::Arc::new(built))));
        }
        for (name, params) in &kinds {
            let mut ai = VehicleAi::new(7, Vec2::splat(-600.0), Vec2::splat(600.0));
            let (start, yaw) = bot_start(&mut ai, params, &g);
            let at = Vec2::new(start.x, start.z);
            let mut s = initial_state(params, &g, at, Some(start.y), yaw);
            let mut last = MoveInput::default();
            let (mut pitch, mut roll) = (0, 0);
            // Une minute pour s'établir, puis deux minutes de vol.
            for tick in 0..3600 {
                let input = ai_input(&mut ai, params, &s, &g);
                s = step(params, &s, input, &g, 0.05);
                if tick >= 1200 {
                    pitch += i32::from(input.y != last.y);
                    roll += i32::from(input.x != last.x);
                    let off = (s.position.y - ai.cruise_altitude).abs();
                    assert!(off < 12.0, "{name} : à {off} m de son altitude");
                }
                last = input;
            }
            // Au plus un geste par seconde sur chaque commande.
            assert!(
                pitch < 120 && roll < 120,
                "{name} : {pitch} gestes en tangage, {roll} en roulis"
            );
        }
    }
}
