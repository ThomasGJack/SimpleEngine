//! Voilier face au certificat de jauge d'un vrai bateau (phase 208) : vitesse à chaque allure
//! sous grand-voile et foc, un barreur au cap.

use glam::{Quat, Vec3};

use super::Built;
use super::bench::Rig;
use crate::physics::wrap_angle;
use crate::workshop::{Design, example};

/// Un nœud (m/s).
pub const KNOT: f32 = 1852.0 / 3600.0;

/// Polaire publiée d'un voilier.
pub struct Polar {
    /// Vent vrai (nœuds).
    pub winds: [f32; 3],
    /// Angles au vent vrai (degrés).
    pub angles: [f32; 4],
    /// Vitesses (nœuds), une ligne par angle.
    pub speeds: [[f32; 3]; 4],
}

/// Finngulf 28, certificat ORC NOR 10861 (<https://data.orc.org>). Allures sans spinnaker : au-delà
/// du travers, la polaire suppose une voile que le bateau essayé ne porte pas.
pub const FINNGULF_28: Polar = Polar {
    winds: [8.0, 12.0, 16.0],
    angles: [52.0, 60.0, 75.0, 90.0],
    speeds: [
        [5.39, 6.27, 6.47],
        [5.68, 6.42, 6.66],
        [5.89, 6.56, 6.91],
        [6.15, 6.78, 7.03],
    ],
};

/// Le voilier du catalogue, aux mesures du certificat : 9,18 m de long, 2,91 m de large, 1,67 m de
/// tirant d'eau, 3 093 kg et l'équipage, 23 m² de grand-voile et 17,8 m² de foc.
///
/// # Errors
/// Exemple absent ou plan refusé.
pub fn finngulf() -> Result<Design, String> {
    let mut design = example("voilier")?;
    for part in &mut design.parts {
        match part.name.as_str() {
            "coque" => {
                part.size = [2.906, 1.4, 9.18];
                part.mass = Some(1_650.0);
            }
            "quille" => part.position[1] = -1.05,
            "lest" => {
                part.position[1] = -1.45;
                part.mass = Some(1_213.0);
            }
            "safran" => part.position[2] = 4.2,
            "grand-voile" => part.size = [0.05, 9.0, 2.56],
            "foc" => part.size = [0.05, 8.2, 2.17],
            // Cinq équipiers assis au vent.
            "équipage" => part.mass = Some(190.0),
            _ => {}
        }
    }
    Ok(design)
}

/// Vitesse tenue (m/s) et gîte (degrés) à `angle` degrés d'un vent de `wind` m/s.
pub(super) fn reach(built: &Built, wind: f32, angle: f32) -> (f32, f32) {
    let rig = Rig::new(built).windy(Vec3::Z * wind);
    let course = angle.to_radians();
    let mut now = rig.start(None);
    now.yaw = course;
    let (mut speed, mut heel) = (0.0, 0.0);
    const LAST: u32 = 1600;
    const COUNTED: u32 = 400;
    for i in 0..LAST {
        let error = wrap_angle(now.yaw - course);
        let helm = i8::from(error > 0.02) - i8::from(error < -0.02);
        now = rig.drive(&now, 1, helm, 0);
        if i >= LAST - COUNTED {
            speed += now.velocity.with_y(0.0).length() / COUNTED as f32;
            let up = Quat::from_euler(glam::EulerRot::YXZ, now.yaw, now.pitch, now.roll) * Vec3::Y;
            heel += up.y.clamp(-1.0, 1.0).acos().to_degrees() / COUNTED as f32;
        }
    }
    (speed, heel)
}

/// Polaire du voilier essayé : vitesse et gîte aux vents et aux angles du certificat.
#[must_use]
pub fn sail(built: &Built) -> [[(f32, f32); 3]; 4] {
    let p = &FINNGULF_28;
    p.angles
        .map(|angle| p.winds.map(|wind| reach(built, wind * KNOT, angle)))
}
