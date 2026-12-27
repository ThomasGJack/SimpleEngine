//! Avion des essais « 09 » et « 10 » : l'aile du moteur ([`Wing`]), avec la courbe de portance,
//! la traînée, la traction et l'assiette imposées par l'essai.

use glam::Vec3;
use se_vehicle::flight::{FoilCoefficients, FoilSetting, Wing, WingAir};

/// Masse volumique de l'air de l'essai (kg/m³).
const AIR: f32 = 1.225;
/// Surface de l'aile (m²).
const AREA: f32 = 16.2;
/// Portance mesurée après la partie droite : incidence (°) et Cz, tirés des CSV.
const PAST_LINEAR: [(f32, f32); 30] = [
    (13.0, 1.546),
    (13.107, 1.548_01),
    (13.507, 1.553_06),
    (13.773, 1.554_29),
    (14.038, 1.553_83),
    (14.304, 1.551_67),
    (14.568, 1.547_86),
    (14.840, 1.542_18),
    (15.105, 1.534_92),
    (15.383, 1.525_51),
    (15.660, 1.514_31),
    (15.940, 1.501_09),
    (16.223, 1.496_28),
    (16.502, 1.489_53),
    (16.797, 1.477_22),
    (17.312, 1.444_25),
    (17.641, 1.416_53),
    (17.901, 1.391_37),
    (18.337, 1.343_8),
    (18.675, 1.303_05),
    (18.946, 1.268_34),
    (19.391, 1.208_7),
    (19.772, 1.155_88),
    (20.170, 1.100_18),
    (21.010, 0.985_39),
    (21.842, 0.883_89),
    (22.646, 0.807_02),
    (23.413, 0.761_51),
    (23.778, 0.751_7),
    (24.0, 0.75),
];

/// Cz de l'essai à une incidence (°) : `0,35 + 0,092 × incidence` jusqu'à 13°, maximum vers 14°,
/// 0,75 au-delà de 24°.
pub(crate) fn lift(degrees: f32) -> f32 {
    if degrees <= 13.0 {
        return 0.35 + 0.092 * degrees;
    }
    PAST_LINEAR
        .windows(2)
        .find(|w| degrees <= w[1].0)
        .map_or(0.75, |w| {
            let ((a, low), (b, high)) = (w[0], w[1]);
            low + (high - low) * (degrees - a) / (b - a)
        })
}

/// Coefficients de l'essai à un angle d'attaque (rad) : traînée induite par la portance, puis
/// celle du décrochage à partir de 14°.
fn polar(angle: f32, _: &FoilSetting) -> FoilCoefficients {
    let degrees = angle.to_degrees();
    let lift = lift(degrees);
    FoilCoefficients {
        lift,
        drag: 0.032 + 0.055_15 * lift * lift + (0.022 * (degrees - 14.0)).max(0.0),
        ..FoilCoefficients::default()
    }
}

/// Aile entière, en un seul morceau : l'essai est une masse ponctuelle.
fn wing() -> Wing {
    Wing {
        area: AREA,
        aspect: 7.0,
        pair: 1.0,
        along: Vec3::X,
        normal: Vec3::Y,
        incidence: 0.0,
        camber: 0.35,
        control: 0.0,
        flap: 0.0,
        stall: 14f32.to_radians(),
        section: se_vehicle::flight::Section::Thin,
        travel: 0.0,
        strips: 1,
    }
}

/// Traction (N) à l'arrêt.
pub(crate) fn thrust(trial: &str) -> f32 {
    if trial == "09" { 4200.0 } else { 2600.0 }
}

/// Force (N) de l'air et de l'hélice, avion pointé `pitch` radians au-dessus de l'horizon.
pub(crate) fn force(velocity: Vec3, pitch: f32, thrust: f32) -> Vec3 {
    let turn = glam::Quat::from_rotation_z(pitch);
    let air = WingAir {
        velocity: turn.inverse() * velocity,
        density: AIR,
        ..WingAir::default()
    };
    let load = wing().load_of(Vec3::ZERO, &air, polar);
    let pull = thrust * (1.0 - velocity.length() / 80.0);
    turn * (load.force + Vec3::X * pull)
}

/// Incidence (°) : assiette moins pente de la trajectoire.
pub(crate) fn incidence(velocity: Vec3, pitch: f32) -> f32 {
    (pitch - velocity.y.atan2(velocity.x)).to_degrees()
}
