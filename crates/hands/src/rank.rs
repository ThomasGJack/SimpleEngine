//! Parmi les prises d'un objet, celle qui convient ici : poignet à l'aise, main au-dessus de la
//! table, loin des doigts de celui qui donne.

use glam::{Affine3A, Quat, Vec3};
use se_anim::fingers::{Bead, HandShape, Posture};

use crate::live::Side;
use crate::plan::Plan;

/// Ce que l'on sait de la situation, dans le repère du personnage (m).
#[derive(Debug, Clone, Copy)]
pub(crate) struct Scene<'a> {
    pub(crate) side: Side,
    pub(crate) shoulder: Vec3,
    /// Place de l'objet, sans échelle.
    pub(crate) item: Affine3A,
    /// Taille du personnage : les prises sont calculées pour une main de taille 1.
    pub(crate) scale: f32,
    /// Hauteur de ce qui porte l'objet.
    pub(crate) floor: Option<f32>,
    /// Main de celui qui donne, dans le repère de l'objet.
    pub(crate) avoid: &'a [Bead],
}

/// Repère neutre d'une main au bout d'un avant-bras qui va vers `along`, le pouce en haut.
pub(crate) fn neutral(along: Vec3) -> Quat {
    let z = -along.normalize_or(Vec3::NEG_Z);
    // Bras pendant, le pouce est devant.
    let up = if z.y > 0.7 { Vec3::NEG_Z } else { Vec3::Y };
    let x = up.cross(z).normalize_or(Vec3::X);
    Quat::from_mat3(&glam::Mat3::from_cols(x, z.cross(x), z))
}

/// Effort du poignet et de l'avant-bras pour l'orientation `turn` : 0 au repos, 1 à la limite
/// confortable.
pub(crate) fn effort(turn: Quat, along: Vec3) -> f32 {
    let own = (neutral(along).inverse() * turn).normalize();
    let tip = own * Vec3::NEG_Z;
    let flex = tip.x.atan2(-tip.z).to_degrees();
    let side = tip.y.clamp(-1.0, 1.0).asin().to_degrees();
    let roll = 2.0 * own.z.atan2(own.w).to_degrees();
    let roll = (roll + 540.0).rem_euclid(360.0) - 180.0;
    (flex / 55.0).powi(2) + (side / 28.0).powi(2) + (roll / 80.0).powi(2)
}

/// Direction de l'avant-bras quand la paume est en `palm`.
pub(crate) fn forearm(shoulder: Vec3, palm: Vec3, side: Side, scale: f32) -> Vec3 {
    let out = if side == Side::Right { 0.06 } else { -0.06 };
    let low = (shoulder.y - palm.y).clamp(0.0, 0.27 * scale);
    let elbow = shoulder + Vec3::new(out * scale, -low, 0.0);
    (palm - elbow).normalize_or(Vec3::NEG_Z)
}

/// Billes d'une main dans la posture donnée, paume comprise.
pub(crate) fn beads(shape: &HandShape, posture: &Posture) -> Vec<Bead> {
    (0..5)
        .flat_map(|f| shape.beads(f, &posture[f]).map(|(_, b)| b))
        .chain(shape.palm.iter().copied())
        .collect()
}

/// Coût d'une prise dans cette situation. Au-delà de `most`, le calcul s'arrête là.
pub(crate) fn cost(scene: &Scene<'_>, shape: &HandShape, plan: &Plan, most: f32) -> f32 {
    let palm = scene.item.transform_point3(plan.at * scene.scale);
    let turn = Quat::from_mat3a(&scene.item.matrix3) * plan.turn;
    let along = forearm(scene.shoulder, palm, scene.side, scene.scale);
    let mut cost = plan.cost + 1.2 * effort(turn, along);
    if cost >= most {
        return cost;
    }
    if let Some(floor) = scene.floor {
        let sunk = [&plan.closed, &plan.open]
            .into_iter()
            .flat_map(|posture| beads(shape, posture))
            .map(|b| floor - ((turn * b.at * scene.scale + palm).y - b.radius * scene.scale))
            .fold(0.0, f32::max);
        cost += 200.0 * (sunk - 0.004).max(0.0);
    }
    if !scene.avoid.is_empty() {
        let mine = beads(shape, &plan.closed);
        let deepest = mine
            .iter()
            .map(|b| {
                let at = plan.at + plan.turn * b.at;
                scene
                    .avoid
                    .iter()
                    .map(|o| o.radius + b.radius - at.distance(o.at))
                    .fold(0.0, f32::max)
            })
            .fold(0.0, f32::max);
        cost += 300.0 * deepest;
    }
    cost
}

/// Meilleure orientation d'une main qui porte un objet, l'avant-bras vers `along`. `up` : dessus
/// de l'objet dans le repère de la main, s'il doit rester droit.
pub(crate) fn carried(up: Option<Vec3>, along: Vec3) -> Quat {
    let rest = neutral(along);
    let Some(up) = up else {
        return rest;
    };
    let level = Quat::from_rotation_arc(up.normalize_or(Vec3::Y), Vec3::Y);
    (0..72)
        .map(|i| Quat::from_rotation_y(i as f32 * 5.0f32.to_radians()) * level)
        .min_by(|a, b| effort(*a, along).total_cmp(&effort(*b, along)))
        .unwrap_or(rest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_handshake_costs_nothing() {
        assert!(effort(Quat::IDENTITY, Vec3::NEG_Z) < 1e-6);
        assert!(effort(neutral(Vec3::NEG_Y), Vec3::NEG_Y) < 1e-6);
        assert!(effort(Quat::from_rotation_z(1.4), Vec3::NEG_Z) > 0.9);
        assert!(effort(Quat::from_rotation_y(3.1), Vec3::NEG_Z) > 5.0);
        // Bras pendant : doigts vers le sol, pouce devant.
        assert!((neutral(Vec3::NEG_Y) * Vec3::Y).distance(Vec3::NEG_Z) < 1e-5);
    }

    #[test]
    fn a_full_glass_stays_upright() {
        for up in [Vec3::Y, Vec3::X, Vec3::new(0.3, 0.8, -0.4)] {
            let turn = carried(Some(up), Vec3::NEG_Z);
            assert!((turn * up.normalize()).distance(Vec3::Y) < 1e-4);
        }
    }
}
