//! Essai du circuit sans affichage : l'IA le conduit pour vérifier qu'il se termine, dire où
//! il coince, et régler la force des adversaires.

use glam::Vec2;
use se_vehicle::machine::Built;
use se_vehicle::{
    CarParams, FLAG_IN_WATER, Surface, VehicleKind, VehicleParams, VehicleState, initial_state,
    step,
};
use serde::Serialize;

use crate::driver::{Craft, Driver, GRAVITY, Steering, drive};
use crate::ground::RaceGround;
use crate::settings::Difficulty;
use crate::track::Track;

/// Pas de simulation de l'essai (celui du serveur).
const DT: f32 = 0.05;
/// Temps à partir duquel l'essai est abandonné : vitesse moyenne de 4 m/s.
const SLOWEST: f32 = 4.0;

/// Passage remarquable du circuit.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SlowSpot {
    /// Distance depuis le départ (m).
    pub at_m: f32,
    /// Vitesse au plus bas (km/h).
    pub speed_kmh: f32,
    /// Rayon du virage (m).
    pub radius_m: f32,
}

/// Compte rendu d'un essai.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TestDrive {
    /// La voiture est allée au bout.
    pub finished: bool,
    /// Temps de chaque tour (s).
    pub laps: Vec<f32>,
    /// Vitesse moyenne (km/h).
    pub average_kmh: f32,
    /// Vitesse maximale atteinte (km/h).
    pub top_kmh: f32,
    /// Temps passé hors de la chaussée (s).
    pub off_road_s: f32,
    /// Endroit de l'arrêt si la voiture n'a pas fini (m depuis le départ).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stuck_at_m: Option<f32>,
    /// Virages les plus lents, du plus lent au moins lent.
    pub slowest: Vec<SlowSpot>,
}

impl TestDrive {
    /// Meilleur tour lancé (le premier, départ arrêté, ne compte que s'il est seul).
    #[must_use]
    pub fn best_lap(&self) -> Option<f32> {
        let from = usize::from(self.laps.len() > 1);
        self.laps[from.min(self.laps.len())..]
            .iter()
            .copied()
            .min_by(f32::total_cmp)
    }
}

/// Ce qu'un pilote doit savoir de son véhicule, s'il peut courir avec. D'un véhicule réaliste,
/// il garde une marge sur ce que les pneus ou la coque tiennent au mieux.
#[must_use]
pub fn craft_of(params: &VehicleParams) -> Option<Craft> {
    let wheels = |body: CarParams| Craft {
        body,
        steering: Steering::Wheel,
    };
    match params {
        VehicleParams::Car(car) => Some(wheels(*car)),
        VehicleParams::RealCar(p) => {
            let car = p.as_arcade(p.top_speed());
            Some(wheels(CarParams {
                brake: car.brake * 0.85,
                max_lateral_accel: car.max_lateral_accel * 0.85,
                ..car
            }))
        }
        VehicleParams::Moto(p) => Some(wheels(CarParams {
            max_speed: p.max_speed,
            acceleration: p.acceleration,
            brake: p.brake,
            wheelbase: p.wheelbase,
            max_steer: p.max_steer,
            steer_rate: p.steer_rate,
            steer_falloff_speed: p.steer_falloff_speed,
            max_lateral_accel: p.max_lateral_accel,
            ride_height: p.ride_height,
            length: p.length,
            width: p.width,
            ..CarParams::default()
        })),
        VehicleParams::Boat(p) => Some(Craft {
            body: CarParams {
                max_speed: p.max_speed,
                // Pas de frein : marche arrière et traînée de l'eau.
                brake: p.thrust * (p.reverse_ratio + 0.2),
                max_lateral_accel: 11.0,
                ride_height: p.draft,
                length: p.length,
                width: p.width,
                ..CarParams::default()
            },
            steering: Steering::Rudder(p.turn_rate, p.rudder_speed),
        }),
        VehicleParams::Built(b) => built_craft(params, b),
        _ => None,
    }
}

/// Moto ou bateau fait de pièces.
fn built_craft(params: &VehicleParams, b: &Built) -> Option<Craft> {
    let body = CarParams {
        max_speed: params.top_speed(),
        length: b.size.z,
        width: b.body_width(),
        ..CarParams::default()
    };
    if let Some(p) = &b.land.bike {
        // Le pneu, l'angle et la roue arrière qui se lève bornent chacun la moto.
        let most = p.max_lean.min((0.8 * p.grip).atan());
        return Some(Craft {
            body: CarParams {
                brake: (p.grip * GRAVITY).min(p.stoppie_deceleration()) * 0.32,
                max_lateral_accel: GRAVITY * most.tan() * 0.62,
                wheelbase: p.wheelbase,
                ..body
            },
            steering: Steering::Lean(most),
        });
    }
    (b.family == VehicleKind::Boat).then_some(Craft {
        body: CarParams {
            // L'eau seule freine une coque.
            brake: 2.0,
            max_lateral_accel: 5.0,
            ..body
        },
        steering: Steering::Helm,
    })
}

/// Comme [`craft_of`], sur la route du moment : un pilote ralentit sous la pluie et la neige.
#[must_use]
pub fn craft_on_road(params: &VehicleParams, state: &VehicleState) -> Option<Craft> {
    let mut craft = craft_of(params)?;
    let road = match params {
        VehicleParams::RealCar(p) => {
            Surface::Asphalt.grip(state.car.wet, state.car.snow, p.tyre_winter)
        }
        VehicleParams::Built(b) => {
            let Some(p) = &b.land.bike else {
                return Some(craft);
            };
            let [wet, snow] = state.land.road;
            Surface::Asphalt.grip(wet, snow, p.winter)
        }
        _ => return Some(craft),
    };
    craft.body.brake *= road.grip;
    craft.body.max_lateral_accel *= road.grip;
    Some(craft)
}

/// Place de départ `slot` : deux files derrière la ligne.
#[must_use]
pub fn grid_place(track: &Track, slot: usize) -> (f32, f32) {
    let row = (slot / 2) as f32;
    let side = if slot.is_multiple_of(2) { -1.0 } else { 1.0 };
    let behind = 7.0 + row * 9.0 + if side > 0.0 { 4.0 } else { 0.0 };
    let s = if track.closed {
        track.wrap(-behind)
    } else {
        (start_line(track) - behind).max(4.0)
    };
    let half = track.sample(s).half;
    (s, side * (half * 0.42))
}

/// Distance de la ligne de départ (m) : 0 sur un circuit, assez loin pour la grille sinon.
#[must_use]
pub fn start_line(track: &Track) -> f32 {
    if track.closed {
        0.0
    } else {
        (track.length * 0.2).min(60.0)
    }
}

/// Distance de la ligne d'arrivée (m).
#[must_use]
pub fn finish_line(track: &Track) -> f32 {
    if track.closed {
        0.0
    } else {
        track.length - (track.length * 0.15).min(45.0)
    }
}

/// Longueur d'un tour (m), ou du départ à l'arrivée d'une route ouverte.
#[must_use]
pub fn lap_length(track: &Track) -> f32 {
    if track.closed {
        track.length
    } else {
        finish_line(track) - start_line(track)
    }
}

/// État de départ d'une voiture posée à `s`, `lateral` m à droite du milieu.
#[must_use]
pub fn state_at(ground: &RaceGround, params: &VehicleParams, s: f32, lateral: f32) -> VehicleState {
    let sample = ground.track.sample(s);
    let p = sample.at(lateral);
    initial_state(params, ground, Vec2::new(p.x, p.z), None, sample.yaw())
}

/// Conduit `laps` tours avec une voiture et un pilote de force `skill`.
#[must_use]
pub fn test_drive(ground: &RaceGround, params: &VehicleParams, skill: f32, laps: u32) -> TestDrive {
    let track = &ground.track;
    let mut report = TestDrive {
        finished: false,
        laps: Vec::new(),
        average_kmh: 0.0,
        top_kmh: 0.0,
        off_road_s: 0.0,
        stuck_at_m: None,
        slowest: Vec::new(),
    };
    let Some(car) = craft_of(params) else {
        return report;
    };
    let laps = if track.closed { laps.max(1) } else { 1 };
    let driver = Driver::new(skill);
    let (s, lateral) = grid_place(track, 0);
    let mut state = state_at(ground, params, s, lateral);
    let mut last = track.locate(state.exact());
    let mut travelled = track.advance(start_line(track), last.s);
    let start = travelled;
    let lap = lap_length(track);
    let limit = (lap * laps as f32 / SLOWEST / DT) as u32 + 400;
    let mut lap_start = 0.0;
    let mut speeds: Vec<(f32, f32)> = Vec::new();
    let mut stuck = 0;
    let mut time = 0.0;
    let mut debt = 0.0;
    for tick in 1..=limit {
        let input = drive(track, &last, &car, &state, &driver, &[], &mut debt, DT);
        state = step(params, &state, input, ground, DT);
        let now = track.locate(state.exact());
        travelled += track.advance(last.s, now.s);
        last = now;
        time = tick as f32 * DT;
        report.top_kmh = report.top_kmh.max(state.speed * 3.6);
        if now.distance > now.sample.half + 0.5 {
            report.off_road_s += DT;
        }
        if travelled > lap.min(60.0) {
            speeds.push((now.s, state.speed));
        }
        stuck = if state.ground_speed() < 1.0 || (state.has(FLAG_IN_WATER) && !ground.water) {
            stuck + 1
        } else {
            0
        };
        if stuck > 100 {
            break;
        }
        if travelled >= lap * (report.laps.len() + 1) as f32 {
            report.laps.push(time - lap_start);
            lap_start = time;
            if report.laps.len() as u32 == laps {
                report.finished = true;
                break;
            }
        }
    }
    if !report.finished {
        report.stuck_at_m = Some(last.s);
    }
    report.average_kmh = (travelled - start) / time.max(DT) * 3.6;
    report.slowest = slowest(track, &speeds);
    report
}

/// Les cinq minimums de vitesse les plus bas, à 40 m au moins les uns des autres.
fn slowest(track: &Track, speeds: &[(f32, f32)]) -> Vec<SlowSpot> {
    let mut sorted = speeds.to_vec();
    sorted.sort_by(|a, b| a.1.total_cmp(&b.1));
    let mut out: Vec<SlowSpot> = Vec::new();
    for (s, v) in sorted {
        if out.len() == 5 {
            break;
        }
        if out.iter().all(|o| track.gap(o.at_m, s) > 40.0) {
            out.push(SlowSpot {
                at_m: s.round(),
                speed_kmh: (v * 3.6).round(),
                radius_m: (1.0 / track.sample(s).curvature.abs().max(1e-3)).round(),
            });
        }
    }
    out
}

/// Écart au meilleur tour de l'IA visé pour les adversaires.
fn target_ratio(difficulty: Difficulty) -> f32 {
    match difficulty {
        Difficulty::Easy => 1.15,
        Difficulty::Normal => 1.08,
        Difficulty::Hard => 1.02,
    }
}

/// Force des adversaires qui donne, sur ce circuit et avec cette voiture, l'écart voulu au
/// meilleur tour possible de l'IA. Rend la force, le tour de référence et le tour obtenu.
#[must_use]
pub fn tune(
    ground: &RaceGround,
    params: &VehicleParams,
    difficulty: Difficulty,
) -> Option<(f32, f32, f32)> {
    let lap = |skill: f32| test_drive(ground, params, skill, 2).best_lap();
    let reference = lap(1.0)?;
    let goal = reference * target_ratio(difficulty);
    let (mut slow, mut fast) = (0.4f32, 1.0f32);
    let mut best = (1.0, reference);
    for _ in 0..7 {
        let middle = (slow + fast) * 0.5;
        let time = lap(middle)?;
        if (time - goal).abs() < (best.1 - goal).abs() {
            best = (middle, time);
        }
        if time > goal {
            slow = middle;
        } else {
            fast = middle;
        }
    }
    Some(((best.0 * 1000.0).round() / 1000.0, reference, best.1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::{TrackRequest, generate_nodes};
    use crate::scene::ground_of;
    use crate::settings::{
        CarSpec, CarStyle, Family, Handling, Landscape, RaceGame, WATER_WIDTH, default_grid,
    };

    pub(crate) fn ground(
        seed: u64,
        landscape: Landscape,
        barriers: bool,
        closed: bool,
    ) -> RaceGround {
        let game = RaceGame {
            seed,
            landscape,
            closed,
            ..RaceGame::default()
        };
        let request = TrackRequest {
            seed,
            twisty: (seed % 10) as f32 / 9.0,
            ..TrackRequest::default()
        };
        let nodes = generate_nodes(&request, &game).unwrap();
        let track = Track::build(&nodes, closed, game.banking.to_radians()).unwrap();
        RaceGround::new(track, landscape, seed, barriers)
    }

    /// Circuit sur l'eau, dessiné comme le fait `race_create`.
    fn lake(seed: u64, landscape: Landscape, closed: bool) -> RaceGround {
        let game = RaceGame {
            seed,
            landscape,
            closed,
            width: WATER_WIDTH,
            cars: default_grid(4, Family::Boat),
            ..RaceGame::default()
        };
        let request = TrackRequest {
            seed,
            twisty: (seed % 10) as f32 / 9.0,
            ..TrackRequest::default()
        };
        let nodes = generate_nodes(&request, &game).unwrap();
        ground_of(&game, &nodes).unwrap()
    }

    #[test]
    fn the_ai_finishes_generated_tracks_and_stays_on_the_road() {
        for seed in 0..10 {
            for closed in [true, false] {
                let landscape = Landscape::ALL[seed as usize % 5];
                let g = ground(seed, landscape, seed % 2 == 0, closed);
                let spec = CarSpec::default();
                let r = test_drive(&g, &spec.params(), 1.0, 2);
                assert!(r.finished, "graine {seed} {closed} : {r:?}");
                assert!(r.off_road_s < 2.0, "graine {seed} {closed} : {r:?}");
                assert!(r.average_kmh > 45.0, "graine {seed} {closed} : {r:?}");
            }
        }
    }

    #[test]
    fn every_car_can_be_driven() {
        let road = ground(4, Landscape::Island, true, true);
        let lake = lake(4, Landscape::Island, true);
        for style in CarStyle::ALL {
            let g = if style.family() == Family::Boat {
                &lake
            } else {
                &road
            };
            for handling in Handling::ALL {
                let spec = CarSpec {
                    style: *style,
                    handling: *handling,
                    ..CarSpec::default()
                };
                let r = test_drive(g, &spec.params(), 0.9, 1);
                assert!(r.finished, "{style:?} {handling:?} : {r:?}");
                if style.family() != Family::Car {
                    let VehicleParams::Built(b) = spec.params() else {
                        panic!("{style:?} : véhicule de secours");
                    };
                    assert_eq!(b.land.bike.is_some(), style.family() == Family::Bike);
                    // Un long hors-bord qui dérape frotte les bouées de toute sa coque.
                    assert!(r.off_road_s < 7.0, "{style:?} {handling:?} : {r:?}");
                }
            }
        }
    }

    #[test]
    fn boats_keep_to_the_circuit_with_every_handling() {
        let mut outside = 0.0;
        for seed in 1..7 {
            let g = lake(seed, Landscape::Island, true);
            for handling in Handling::ALL {
                let spec = CarSpec {
                    style: CarStyle::Speedboat,
                    handling: *handling,
                    ..CarSpec::default()
                };
                for skill in [0.5, 0.75, 1.0] {
                    let r = test_drive(&g, &spec.params(), skill, 1);
                    // Une coque longue peut glisser contre la bordure d'une ligne droite, sans
                    // ralentir : sa poupe l'empêche de pivoter. Rare, voir la somme.
                    assert!(
                        r.finished && r.off_road_s < 10.0,
                        "circuit {seed}, {handling:?}, {skill} : {r:?}"
                    );
                    outside += r.off_road_s;
                }
            }
        }
        // 72 essais : la bordure ne sert pas de rail.
        assert!(outside < 30.0, "{outside} s hors du circuit");
    }

    #[test]
    fn bikes_and_boats_race_at_every_level_on_every_circuit() {
        for seed in 1..7 {
            for (style, g) in [
                (
                    CarStyle::MotoSport,
                    ground(seed, Landscape::Forest, true, true),
                ),
                (CarStyle::Speedboat, lake(seed, Landscape::Island, true)),
            ] {
                let params = CarSpec {
                    style,
                    ..CarSpec::default()
                }
                .params();
                let lap = |skill| {
                    let r = test_drive(&g, &params, skill, 2);
                    r.best_lap()
                        .unwrap_or_else(|| panic!("{style:?}, circuit {seed}, {skill} : {r:?}"))
                };
                let (weak, strong) = (lap(0.5), lap(1.0));
                assert!(strong < weak, "{style:?} {seed} : {strong} {weak}");
            }
        }
    }

    #[test]
    fn stronger_drivers_are_faster_and_tuning_hits_its_target() {
        let g = ground(3, Landscape::Forest, true, true);
        let p = CarSpec::default().params();
        let lap = |s| test_drive(&g, &p, s, 2).best_lap().unwrap();
        assert!(lap(0.5) > lap(0.75) && lap(0.75) > lap(1.0));
        let (easy, reference, time) = tune(&g, &p, Difficulty::Easy).unwrap();
        let (hard, ..) = tune(&g, &p, Difficulty::Hard).unwrap();
        assert!(easy < hard, "{easy} {hard}");
        assert!((time / reference - 1.15).abs() < 0.03, "{time} {reference}");
    }
}
