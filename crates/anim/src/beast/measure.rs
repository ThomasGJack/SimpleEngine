//! Essai d'une bête, sans monde ni image : elle accélère de l'arrêt au galop, on relève ses
//! changements d'allure et le glissement de ses pieds.

use std::sync::Arc;

use glam::{DVec3, Vec3};

use super::{BeastBones, BeastShape, BeastState, Doing, Pace, Shown, gait};

/// Ce que l'essai a mesuré.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct BeastMeasure {
    /// Hauteur de la hanche (m).
    pub hip: f32,
    /// Froude du passage du pas au trot, et sa vitesse (m/s).
    pub trot: Option<(f32, f32)>,
    /// Froude du passage du trot au galop, et sa vitesse (m/s).
    pub gallop: Option<(f32, f32)>,
    /// Plus grand glissement d'un pied posé (m), mesuré sur la pose montrée.
    pub slip: f32,
    /// Appuis comptés.
    pub stances: u32,
}

/// Fait accélérer `shape` pendant vingt secondes, jusqu'à un Froude de 6, sur un sol plat.
#[must_use]
pub fn measure(shape: BeastShape) -> BeastMeasure {
    let bones = Arc::new(BeastBones::new(shape));
    let mut out = BeastMeasure {
        hip: shape.leg_length(),
        ..BeastMeasure::default()
    };
    let mut at = Shown {
        at: DVec3::ZERO,
        yaw: 0.0,
        scale: 1.0,
    };
    let top = gait::speed_at(6.0, out.hip);
    let mut state = BeastState::standing(Arc::clone(&bones), at, 3);
    let mut held: Vec<Option<Vec3>> = vec![None; bones.legs.len()];
    let (dt, steps) = (1.0 / 60.0, 1200);
    for i in 0..steps {
        at.at.z -= f64::from(top * i as f32 / steps as f32 * dt);
        state.step(at, dt, Doing::Calm, Some(&|_| Some(0.0)));
        if let Some((from, to, froude)) = state.take_change() {
            let change = Some((froude, gait::speed_at(froude, out.hip)));
            match (from, to) {
                (Pace::Walk, Pace::Trot) => out.trot = out.trot.or(change),
                (Pace::Trot, Pace::Gallop) => out.gallop = out.gallop.or(change),
                _ => {}
            }
        }
        let pose = state.pose(DVec3::ZERO);
        for (k, leg) in bones.legs.iter().enumerate() {
            let bone = leg.first + 2;
            let shown = pose[bone].transform_point3(leg.joints[3] - bones.at[bone]);
            held[k] = state.planted(k).then(|| {
                let first = held[k].unwrap_or_else(|| {
                    out.stances += 1;
                    shown
                });
                out.slip = out.slip.max(first.distance(shown));
                first
            });
        }
    }
    out
}
