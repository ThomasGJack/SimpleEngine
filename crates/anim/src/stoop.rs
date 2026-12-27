//! Se baisser (phase 201) : les genoux plient, le bassin recule et le buste se penche, juste
//! assez pour que la main atteigne ce qui est plus bas. Les pieds ne bougent pas.

use glam::{Mat4, Quat, Vec3};

use crate::body::{Rig, position, rotation, set_global_rotation};
use crate::foot_ik::legs;
use crate::ik::two_bone_ik;
use crate::pose::LocalPose;
use crate::skeleton::Skeleton;

/// Au plus bas : part de la jambe dont descend le bassin, recul (part de la jambe), inclinaison
/// du buste (radians). Accroupi, un adulte pose la main au sol devant ses pieds.
const DROP: f32 = 0.66;
const BACK: f32 = 0.16;
const BOW: f32 = 1.05;

/// Hauteur gardée entre l'épaule et ce que la main cherche (m).
const ABOVE: f32 = 0.18;

/// Rien ne se plie pour ce qui est moins bas que cela sous l'épaule (m) : le buste suffit.
const LOW: f32 = 0.45;

/// Ce qu'il faut savoir du corps pour choisir de combien se baisser (repère du personnage).
#[derive(Debug, Clone, Copy)]
pub(crate) struct Stoop {
    /// Longueur de la jambe.
    leg: f32,
    /// Bas du dos, pivot du buste.
    pivot: Vec3,
}

impl Stoop {
    pub(crate) fn of(
        skeleton: &Skeleton,
        rig: &Rig,
        globals: &[Mat4],
        root: &Mat4,
    ) -> Option<Self> {
        let legs = legs(skeleton, &[]);
        let at = |i: usize| globals.get(i).map(position);
        let leg = legs.first()?;
        let [hip, knee, ankle] = leg.chain.map(at);
        let (hip, knee, ankle) = (hip?, knee?, ankle?);
        Some(Self {
            leg: hip.distance(knee) + knee.distance(ankle),
            pivot: root.inverse().transform_point3(at(rig.torso?)?),
        })
    }

    /// Place d'un point du buste quand le corps se baisse de `part` (0 debout, 1 accroupi).
    pub(crate) fn moved(&self, point: Vec3, part: f32, scale: f32) -> Vec3 {
        let down = Vec3::new(0.0, -DROP, BACK) * (part * self.leg / scale);
        self.pivot + down + Quat::from_rotation_x(-BOW * part) * (point - self.pivot)
    }

    /// De combien se baisser pour que `shoulder` soit à moins de `reach` de `goal`.
    pub(crate) fn needed(&self, shoulder: Vec3, goal: Vec3, reach: f32, scale: f32) -> f32 {
        let far = |part: f32| self.moved(shoulder, part, scale).distance(goal);
        if goal.y > shoulder.y - LOW || far(0.0) <= reach {
            return 0.0;
        }
        // Se baisser sert à descendre, pas à avancer : l'épaule reste au-dessus du but.
        let above = |part: &f32| self.moved(shoulder, *part, scale).y >= goal.y + ABOVE * scale;
        let steps = (0..=20).map(|i| i as f32 / 20.0);
        let steps = steps.take_while(above);
        steps
            .clone()
            .find(|p| far(*p) <= reach)
            .or_else(|| steps.min_by(|a, b| far(*a).total_cmp(&far(*b))))
            .unwrap_or(0.0)
    }
}

/// Baisse la pose de `part`, pieds en place.
pub(crate) fn apply(skeleton: &Skeleton, pose: &mut LocalPose, root: Mat4, rig: &Rig, part: f32) {
    let legs = legs(skeleton, &[]);
    let globals = pose.globals(skeleton, root);
    let (Some(first), Some(torso)) = (legs.first(), rig.torso) else {
        return;
    };
    let Some(pelvis) = skeleton.nodes.get(first.chain[0]).and_then(|n| n.parent) else {
        return;
    };
    let Some(stoop) = Stoop::of(skeleton, rig, &globals, &root) else {
        return;
    };
    let facing = rotation(&root);
    let above = skeleton.nodes[pelvis]
        .parent
        .and_then(|p| globals.get(p))
        .copied()
        .unwrap_or(root);
    let down = facing * Vec3::new(0.0, -DROP, BACK) * (part * stoop.leg);
    if let Some(n) = pose.nodes.get_mut(pelvis) {
        n.translation += above.inverse().transform_vector3(down);
    }
    let bow = facing * Quat::from_rotation_x(-BOW * part) * facing.inverse();
    set_global_rotation(skeleton, pose, root, torso, bow * rotation(&globals[torso]));
    // Le regard reste devant : la tête garde la moitié de l'inclinaison.
    if let Some(head) = rig.head {
        let half = facing * Quat::from_rotation_x(-0.45 * BOW * part) * facing.inverse();
        set_global_rotation(skeleton, pose, root, head, half * rotation(&globals[head]));
    }
    for leg in &legs {
        let [_, knee, ankle] = leg.chain;
        let foot = position(&globals[ankle]);
        // Le genou part vers l'avant, un peu dehors.
        let out = facing.inverse() * (position(&globals[knee]) - position(&root));
        let pole = position(&globals[knee]) + facing * Vec3::new(0.25 * out.x.signum(), 0.0, -1.0);
        two_bone_ik(skeleton, pose, root, leg.chain, foot, pole, 1.0);
        set_global_rotation(skeleton, pose, root, ankle, rotation(&globals[ankle]));
    }
}
