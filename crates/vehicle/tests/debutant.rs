//! Ce que réussit un débutant (phase 208) : au clavier et avec l'aide de base, l'avion du
//! catalogue décolle, vire et se pose ; les bateaux du catalogue tiennent la mer d'un vrai vent,
//! sans toucher à leur lest.

#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use glam::{DVec2, EulerRot, Quat, Vec2, Vec3};
use se_sea::{Limits, Patch, SeaNow, Spread, WindSea};
use se_vehicle::controls::{BUTTON_THROTTLE_DOWN, BUTTON_THROTTLE_UP, drive_input};
use se_vehicle::state::{FLAG_CRASHED, FLAG_GROUNDED};
use se_vehicle::workshop::example;
use se_vehicle::{Ground, SimpleGround, VehicleParams, VehicleState, initial_state, step};

const TICK: f32 = 0.05;
/// Deux minutes en mer.
const TICKS: u32 = 2400;

fn built(name: &str) -> VehicleParams {
    let mut design = example(name).unwrap();
    design.assist = 1.0;
    VehicleParams::Built(Arc::new(design.assemble().unwrap()))
}

#[test]
fn a_beginner_takes_off_turns_and_lands_with_the_keyboard() {
    let plane = built("avion-ecole");
    let runway = SimpleGround::flat();
    let mut s = initial_state(&plane, &runway, Vec2::ZERO, None, 0.0);
    let rest = s.position.y;
    let mut seconds = 0.0;
    let mut drive = |s: &VehicleState, keys: (i8, i8, u8)| {
        seconds += TICK;
        assert!(seconds < 400.0, "trop long : {s:?}");
        let s = step(
            &plane,
            s,
            drive_input(keys.0, keys.1, keys.2),
            &runway,
            TICK,
        );
        assert!(!s.has(FLAG_CRASHED), "cassé à {seconds} s : {s:?}");
        s
    };
    // Plein gaz, puis tirer.
    while s.position.y < rest + 120.0 {
        let pull = i8::from(s.speed > 27.0);
        s = drive(&s, (pull, 0, BUTTON_THROTTLE_UP));
    }
    // Demi-tour, flèche maintenue.
    let from = s.yaw;
    while se_vehicle::physics::wrap_angle(s.yaw - from).abs() < 3.0 {
        s = drive(&s, (0, 1, 0));
    }
    let turned = s;
    // Gaz coupés : l'aide tient la vitesse du plané. Près du sol, tirer.
    while !s.has(FLAG_GROUNDED) {
        let pull = i8::from(s.position.y < rest + 4.0);
        s = drive(&s, (pull, 0, BUTTON_THROTTLE_DOWN));
        if s.has(FLAG_GROUNDED) {
            break;
        }
    }
    println!(
        "viré à {:.0} m, posé à {:.1} m/s",
        turned.position.y, s.speed
    );
    while s.speed > 0.5 {
        s = drive(&s, (-1, 0, BUTTON_THROTTLE_DOWN));
    }
    let up = Quat::from_euler(EulerRot::YXZ, s.yaw, s.pitch, s.roll) * Vec3::Y;
    assert!(up.y > 0.98 && (s.position.y - rest).abs() < 0.3, "{s:?}");
}

/// La mer de la phase 196 à un instant.
struct Swell {
    now: SeaNow,
    wind: Vec3,
}

impl Ground for Swell {
    fn height(&self, _: f32, _: f32) -> f32 {
        -200.0
    }
    fn normal(&self, _: f32, _: f32) -> Vec3 {
        Vec3::Y
    }
    fn water_level(&self, x: f32, z: f32) -> Option<f32> {
        Some(self.now.at(DVec2::new(x.into(), z.into())).rise)
    }
    fn water_levels(&self, centre: Vec2, points: &[Vec2], out: &mut [Option<f32>]) {
        let patch: Patch = self.now.around(centre.as_dvec2());
        for (p, out) in points.iter().zip(out) {
            *out = Some(patch.height(*p - centre));
        }
    }
    fn wind(&self, _: Vec3) -> Vec3 {
        self.wind
    }
}

#[test]
fn catalogue_boats_hold_the_sea_untouched() {
    // Vent frais, 10 m/s : 2,2 m de hauteur significative.
    let wind = Vec2::new(10.0, 0.0);
    let sea = Spread::of_wind(&WindSea::settled(wind, Limits::default()));
    for name in ["bateau", "voilier", "cargo", "petrolier"] {
        let boat = built(name);
        let at = |tick: u32| Swell {
            now: SeaNow::new(&sea, wind, f64::from(tick) * f64::from(TICK), None),
            wind: Vec3::new(wind.x, 0.0, wind.y),
        };
        let mut s = initial_state(&boat, &at(0), Vec2::ZERO, None, 0.0);
        let afloat = s.position.y;
        let (mut heel, mut squares, mut low) = (0.0f32, 0.0f32, f32::MAX);
        for tick in 0..TICKS {
            s = step(&boat, &s, drive_input(0, 0, 0), &at(tick), TICK);
            let up = Quat::from_euler(EulerRot::YXZ, s.yaw, s.pitch, s.roll) * Vec3::Y;
            let angle = up.y.clamp(-1.0, 1.0).acos().to_degrees();
            heel = heel.max(angle);
            squares += angle * angle / TICKS as f32;
            low = low.min(s.position.y - afloat);
        }
        println!(
            "{name} : penché de {heel:.1}° au plus, {:.1}° en moyenne, au plus bas {low:.1} m sous son départ (y {afloat:.1})",
            squares.sqrt()
        );
        assert!(heel < 50.0 && low > -4.0, "{name}");
    }
}
