//! Critères de la phase 169, en vol : mêmes entrées et même pas que le serveur. Le décrochage,
//! le plané et l'autorotation sont au banc d'essai (`atelier.rs`).

#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use glam::{Vec2, Vec3};
use se_vehicle::controls::{
    BUTTON_CONFIG, BUTTON_ENGINE, BUTTON_THROTTLE_DOWN, BUTTON_THROTTLE_UP, BUTTON_YAW_LEFT,
    BUTTON_YAW_RIGHT, drive_input,
};
use se_vehicle::machine::{Core, Machine};
use se_vehicle::state::{FLAG_ENGINE_OFF, FLAG_STALL};
use se_vehicle::workshop::example;
use se_vehicle::{Ground, SimpleGround, VehicleParams, VehicleState, initial_state, step};

const TICK: f32 = 0.05;

/// Terrain plat, avec du vent et le temps qu'il fait.
#[derive(Default)]
struct Sky {
    wind: Vec3,
    warmth: f32,
    icing: f32,
}

impl Ground for Sky {
    fn height(&self, _: f32, _: f32) -> f32 {
        0.0
    }
    fn water_level(&self, _: f32, _: f32) -> Option<f32> {
        None
    }
    fn wind(&self, _: Vec3) -> Vec3 {
        self.wind
    }
    fn warmth(&self, _: Vec3) -> f32 {
        self.warmth
    }
    fn icing(&self, _: Vec3) -> f32 {
        self.icing
    }
}

fn build(name: &str, assist: f32) -> VehicleParams {
    let mut design = example(name).unwrap();
    design.assist = assist;
    VehicleParams::Built(Arc::new(design.assemble().unwrap()))
}

fn machine(params: &VehicleParams) -> &Machine {
    let VehicleParams::Built(built) = params else {
        panic!("pas assemblé");
    };
    let Core::Machine(machine) = &built.core else {
        panic!("voiture");
    };
    machine
}

fn aloft(params: &VehicleParams, altitude: f32) -> VehicleState {
    initial_state(
        params,
        &SimpleGround::flat(),
        Vec2::ZERO,
        Some(altitude),
        0.0,
    )
}

fn fly(
    params: &VehicleParams,
    mut s: VehicleState,
    sky: &Sky,
    seconds: f32,
    keys: (i8, i8, u8),
) -> VehicleState {
    for _ in 0..(seconds / TICK) as u32 {
        s = step(params, &s, drive_input(keys.0, keys.1, keys.2), sky, TICK);
    }
    s
}

#[test]
fn a_side_wind_carries_the_plane_with_it() {
    let sky = Sky {
        wind: Vec3::X * 10.0,
        ..Sky::default()
    };
    for name in ["avion", "avion-de-ligne", "planeur"] {
        let p = build(name, 1.0);
        let start = fly(&p, aloft(&p, 800.0), &sky, 3.0, (0, 0, BUTTON_THROTTLE_UP));
        let calm = fly(&p, start, &sky, 60.0, (0, 0, 0));
        // Le nez s'est mis dans l'axe de l'air : par rapport à lui, l'avion va droit devant, et
        // tout l'écart de route sur le côté vient du vent. Le cap change encore un peu : les
        // deux dérives se comptent instant par instant.
        let (mut end, mut gone, mut expected, mut ahead) = (calm, 0.0, 0.0, 0.0);
        for _ in 0..600 {
            let before = end.position;
            end = fly(&p, end, &sky, TICK, (0, 0, 0));
            let forward = Vec3::new(-end.yaw.sin(), 0.0, -end.yaw.cos());
            let right = Vec3::new(end.yaw.cos(), 0.0, -end.yaw.sin());
            gone += (end.position - before).dot(right);
            expected += sky.wind.dot(right) * TICK;
            ahead += (end.position - before).dot(forward) - sky.wind.dot(forward) * TICK;
        }
        assert!(expected > 250.0, "{name} : {expected}");
        assert!(
            (gone / expected - 1.0).abs() < 0.05,
            "{name} : dérive {gone} m, {expected} attendus"
        );
        let air = ahead / 30.0;
        let still = fly(&p, start, &Sky::default(), 60.0, (0, 0, 0)).speed;
        assert!((air / still - 1.0).abs() < 0.1, "{name} : {air} {still}");
    }
}

#[test]
fn a_balloon_goes_where_the_wind_goes_and_a_helicopter_holds() {
    let sky = Sky {
        wind: Vec3::new(4.0, 0.0, 3.0),
        ..Sky::default()
    };
    let p = build("montgolfiere", 1.0);
    let end = fly(&p, aloft(&p, 200.0), &sky, 300.0, (0, 0, 0));
    // Quatre tonnes d'air à entraîner : l'écart décroît comme 1 / t.
    assert!(
        (end.velocity - sky.wind).length() < 0.35,
        "{}",
        end.velocity
    );
    let p = build("helicoptere", 1.0);
    let end = fly(&p, aloft(&p, 60.0), &sky, 60.0, (0, 0, 0));
    assert!(end.ground_speed() < 1.5, "{}", end.velocity);
    assert!((end.position.y - 60.0).abs() < 5.0, "{}", end.position);
}

#[test]
fn pulling_too_hard_with_rudder_spins_and_the_pilot_can_recover() {
    let p = build("avion", 0.0);
    let sky = Sky::default();
    let mut s = aloft(&p, 2_000.0);
    s.flags |= FLAG_ENGINE_OFF;
    s = fly(&p, s, &sky, 20.0, (1, 0, BUTTON_YAW_LEFT));
    // En vrille : décroché, il tourne vite autour de la verticale et tombe.
    let mut turned = 0.0;
    for _ in 0..60 {
        s = fly(&p, s, &sky, TICK, (1, 0, BUTTON_YAW_LEFT));
        turned += s.yaw_rate * TICK;
        assert!(s.has(FLAG_STALL), "{s:?}");
    }
    assert!(turned > std::f32::consts::PI, "{turned} rad en 3 s");
    assert!(s.velocity.y < -25.0, "{}", s.velocity);
    // Sortie : manche en avant et palonnier contraire, puis tout au neutre.
    s = fly(&p, s, &sky, 8.0, (-1, 0, BUTTON_YAW_RIGHT));
    s = fly(&p, s, &sky, 2.0, (0, 0, 0));
    assert!(!s.has(FLAG_STALL) && s.yaw_rate.abs() < 0.5, "{s:?}");
}

#[test]
fn the_aid_never_stalls_even_pulling_all_the_way() {
    let p = build("avion", 1.0);
    let mut s = aloft(&p, 500.0);
    for i in 0..1200 {
        s = fly(&p, s, &Sky::default(), TICK, (1, i8::from(i > 600), 0));
        assert!(!s.has(FLAG_STALL), "à {i} : {s:?}");
    }
}

/// Gaz réduits puis virage à fond : l'aide desserre le virage au lieu de laisser partir une aile.
#[test]
fn the_aid_holds_a_tight_turn_at_reduced_throttle() {
    let sky = Sky::default();
    for name in ["avion", "avion-de-ligne", "planeur"] {
        let p = build(name, 1.0);
        for cut in [0.0, 1.0, 1.4, 1.8, 2.5] {
            let cruise = fly(&p, aloft(&p, 60.0), &sky, 2.0, (0, 0, BUTTON_THROTTLE_UP));
            let slow = fly(&p, cruise, &sky, cut, (0, 0, BUTTON_THROTTLE_DOWN));
            for pull in [-1, 0, 1] {
                for rudder in [0, BUTTON_YAW_LEFT, BUTTON_YAW_RIGHT] {
                    let mut s = slow;
                    for i in 0..600 {
                        s = fly(&p, s, &sky, TICK, (pull, 1, rudder));
                        if s.position.y < 5.0 {
                            break;
                        }
                        assert!(
                            !s.has(FLAG_STALL) && s.roll.abs() < 1.2,
                            "{name}, gaz {}, manche {pull}, palonnier {rudder}, à {i} : {s:?}",
                            s.throttle
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn ice_makes_a_wing_stall_sooner_and_melts_lower_down() {
    let p = build("avion", 1.0);
    let cold = Sky {
        warmth: -18.0,
        icing: 1.0,
        ..Sky::default()
    };
    let iced = fly(&p, aloft(&p, 500.0), &cold, 180.0, (0, 0, 0));
    let ice = iced.machine.flight.ice;
    assert!((0.6..=1.0).contains(&ice), "{ice}");
    let m = machine(&p);
    let clean = m.stall_speed().unwrap();
    assert!(m.stall_speed_with(0.0, ice).unwrap() > 1.1 * clean);
    assert!(m.stall_speed_with(1.0, 0.0).unwrap() < 0.95 * clean);
    let dry = Sky {
        warmth: 6.0,
        ..Sky::default()
    };
    let after = fly(&p, iced, &dry, 60.0, (0, 0, 0));
    assert!(
        after.machine.flight.ice < 0.1,
        "{}",
        after.machine.flight.ice
    );
}

#[test]
fn an_airliner_tidies_its_gear_and_flaps_by_itself() {
    let p = build("avion-de-ligne", 1.0);
    let ground = Sky::default();
    let mut s = initial_state(&p, &SimpleGround::flat(), Vec2::ZERO, None, 0.0);
    let rotate = machine(&p).stall_speed().unwrap() * 1.1;
    for _ in 0..2400 {
        let pull = i8::from(s.speed > rotate);
        s = fly(&p, s, &ground, TICK, (pull, 0, BUTTON_THROTTLE_UP));
        if s.position.y > 150.0 {
            break;
        }
    }
    assert!(s.position.y > 150.0, "il ne décolle pas : {s:?}");
    let s = fly(&p, s, &ground, 10.0, (1, 0, 0));
    assert_eq!((s.machine.flight.gear, s.machine.flight.flaps), (0.0, 0.0));
}

#[test]
fn the_engine_stops_at_the_button_and_the_canopy_opens() {
    let p = build("avion", 1.0);
    let sky = Sky::default();
    let s = fly(&p, aloft(&p, 500.0), &sky, 1.0, (0, 0, BUTTON_ENGINE));
    assert!(
        s.has(FLAG_ENGINE_OFF),
        "un appui long ne compte qu'une fois"
    );
    let s = fly(&p, s, &sky, TICK, (0, 0, 0));
    let s = fly(&p, s, &sky, TICK, (0, 0, BUTTON_ENGINE));
    assert!(!s.has(FLAG_ENGINE_OFF));

    let p = build("parachute", 1.0);
    let mut s = aloft(&p, 1_000.0);
    s.velocity = Vec3::ZERO;
    let fallen = fly(&p, s, &sky, 8.0, (0, 0, 0));
    assert!(fallen.sink > 35.0, "{}", fallen.sink);
    let open = fly(&p, fallen, &sky, 15.0, (0, 0, BUTTON_CONFIG));
    assert!(open.sink < 4.0, "{}", open.sink);
    // Oublié : le déclencheur de sécurité ouvre à temps.
    let saved = fly(&p, fallen, &sky, 60.0, (0, 0, 0));
    assert!(saved.sink < 4.0 && saved.position.y > 0.0, "{saved:?}");
}

/// Le conducteur rejoue ses entrées depuis l'état reçu : au bit près, sinon l'image tremble.
#[test]
fn prediction_is_bit_exact_for_every_aircraft() {
    let sky = Sky {
        wind: Vec3::new(3.0, 0.5, -2.0),
        warmth: -18.0,
        icing: 1.0,
    };
    for name in [
        "avion",
        "planeur",
        "avion-de-ligne",
        "helicoptere",
        "drone",
        "montgolfiere",
        "parachute",
    ] {
        let p = build(name, 0.7);
        let mut server = aloft(&p, 300.0);
        for i in 0..200u32 {
            let keys = (
                (i / 7 % 3) as i8 - 1,
                (i / 11 % 3) as i8 - 1,
                (i * 37) as u8,
            );
            let sent = VehicleState::decode(&server.encode());
            assert_eq!(sent, Some(server), "{name} à {i}");
            server = fly(&p, server, &sky, TICK, keys);
            let client = fly(&p, sent.unwrap(), &sky, TICK, keys);
            assert_eq!(client, server, "{name} à {i}");
            assert!(server.position.is_finite() && server.encode().len() <= 255);
        }
    }
}

/// Du biplace au transport : un véhicule décrit d'une phrase passe son banc, quelle que soit sa
/// masse.
#[test]
fn aircraft_of_every_size_pass_their_bench() {
    for text in [
        "un hélicoptère de 800 kg",
        "un hélicoptère de 1,5 tonne",
        "un hélicoptère de 4 tonnes",
        "un hélicoptère de 6 tonnes",
        "un avion de 600 kg",
        "un avion de 3 tonnes",
        "un planeur de 25 m",
        "un avion de ligne de 40 tonnes",
        "une montgolfière de 500 kg",
        "un parachutiste de 120 kg",
        "un drone de 20 kg",
    ] {
        let design = se_vehicle::workshop::describe(text).unwrap().design;
        let trial = se_vehicle::machine::bench::trial(&design.assemble().unwrap(), 0.0);
        assert!(trial.passed(), "{text}\n{}", trial.lines().join("\n"));
    }
}

/// Phase 179 : l'avion posé sans réglage, comme celui de l'atelier, quitte la piste vers 30 m/s,
/// ainsi que dans l'essai de référence 09.
#[test]
fn a_default_plane_leaves_the_runway_near_thirty_metres_per_second() {
    let ground = Sky::default();
    for p in [
        VehicleParams::Plane(Default::default()),
        build("avion", 1.0),
    ] {
        let mut s = initial_state(&p, &SimpleGround::flat(), Vec2::ZERO, None, 0.0);
        let start = s.position.y;
        let mut seconds = 0.0;
        while s.position.y < start + 0.1 && seconds < 60.0 {
            let pull = i8::from(s.speed > 26.0);
            s = fly(&p, s, &ground, TICK, (pull, 0, BUTTON_THROTTLE_UP));
            seconds += TICK;
        }
        println!("décollage : {} m/s en {seconds} s", s.speed);
        assert!((27.0..36.5).contains(&s.speed), "{s:?}");
    }
}
