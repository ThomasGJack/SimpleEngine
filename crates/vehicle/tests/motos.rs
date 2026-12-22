//! Motos conduites au clavier : toutes les touches à la fois ne doivent pas coucher la machine.

#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use glam::Vec2;
use se_net::MoveInput;
use se_vehicle::workshop::describe;
use se_vehicle::{SimpleGround, VehicleParams, initial_state, step};

const DT: f32 = 0.05;

/// Un débutant freine et tourne en même temps. L'ABS de virage laisse au pneu de quoi tenir, et
/// le pilote se redresse avant l'arrêt.
#[test]
fn braking_and_turning_together_never_lays_a_bike_down() {
    let ground = SimpleGround::flat();
    for text in ["une moto", "une moto sport", "une moto-cross", "un scooter"] {
        let params =
            VehicleParams::Built(Arc::new(describe(text).unwrap().design.assemble().unwrap()));
        for start in [40, 80, 120, 160] {
            for (x, y) in [(1, 1), (1, 0), (1, -1), (-1, -1), (0, -1)] {
                let mut s = initial_state(&params, &ground, Vec2::ZERO, None, 0.0);
                for tick in 0..start + 440 {
                    let input = if tick < start {
                        MoveInput::new(0, 1)
                    } else {
                        MoveInput::new(x, y)
                    };
                    s = step(&params, &s, input, &ground, DT);
                    assert!(
                        !s.land.fallen,
                        "« {text} » lancée {start} ticks, touches {x} {y} : tombée au tick {tick}, {:.0} km/h",
                        s.speed * 3.6
                    );
                }
            }
        }
    }
}
