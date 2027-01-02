//! IK analytique à deux os (cuisse + tibia, bras + avant-bras), en repère monde.
//!
//! Loi des cosinus : le genou (ou coude) est placé dans le plan qui contient la cible et le
//! point de direction (`pole`), puis les deux os sont tournés par l'arc le plus court.
//! L'extrémité garde sa rotation globale (le pied reste à plat).

use glam::{Mat4, Quat, Vec3};

use crate::pose::LocalPose;
use crate::skeleton::Skeleton;

fn rotation_of(m: &Mat4) -> Quat {
    m.to_scale_rotation_translation().1.normalize()
}

/// Résout la chaîne `[a, b, c]` (b enfant de a, c enfant de b) pour que `c` atteigne
/// `target` (repère monde). `root` : matrice monde du modèle. `pole` : point monde vers
/// lequel plier le genou / coude. `weight` 0..1 mélange la cible avec la position animée.
///
/// Renvoie la distance restante entre l'extrémité et la cible (0 si atteignable).
#[allow(clippy::too_many_arguments)]
pub fn two_bone_ik(
    skeleton: &Skeleton,
    pose: &mut LocalPose,
    root: Mat4,
    chain: [usize; 3],
    target: Vec3,
    pole: Vec3,
    weight: f32,
) -> f32 {
    let [ia, ib, ic] = chain;
    let parent_ok = skeleton.nodes.get(ib).and_then(|n| n.parent) == Some(ia)
        && skeleton.nodes.get(ic).and_then(|n| n.parent) == Some(ib);
    if !parent_ok || weight <= 0.0 {
        return 0.0;
    }
    let globals = pose.globals(skeleton, root);
    let parent_a = skeleton
        .nodes
        .get(ia)
        .and_then(|n| n.parent)
        .and_then(|p| globals.get(p))
        .copied()
        .unwrap_or(root);
    let (Some(ga), Some(gb), Some(gc)) = (globals.get(ia), globals.get(ib), globals.get(ic)) else {
        return 0.0;
    };
    let (a, b, c) = (
        ga.w_axis.truncate(),
        gb.w_axis.truncate(),
        gc.w_axis.truncate(),
    );
    let t = c.lerp(target, weight.clamp(0.0, 1.0));
    let l1 = (b - a).length();
    let l2 = (c - b).length();
    // Os trop court (ou abîmé) pour plier : la marge du `clamp` ci-dessous n'y tient pas.
    if !(l1 > 2e-4 && l2 > 2e-4 && (l1 + l2).is_finite()) {
        return (c - t).length();
    }
    let to_target = t - a;
    let dist = to_target.length();
    if dist < 1e-6 {
        return (c - t).length();
    }
    let dir = to_target / dist;
    let d = dist.min(l1 + l2 - 1e-4).max((l1 - l2).abs() + 1e-4);
    // Direction de pliage : vers le pôle, sinon la direction actuelle du genou.
    let mut bend = (pole - a) - dir * (pole - a).dot(dir);
    if bend.length_squared() < 1e-10 {
        bend = (b - a) - dir * (b - a).dot(dir);
    }
    if bend.length_squared() < 1e-10 {
        bend = dir.any_orthonormal_vector();
    }
    let bend = bend.normalize();
    let cos_a = ((l1 * l1 + d * d - l2 * l2) / (2.0 * l1 * d)).clamp(-1.0, 1.0);
    let sin_a = (1.0 - cos_a * cos_a).max(0.0).sqrt();
    let b_new = a + dir * (l1 * cos_a) + bend * (l1 * sin_a);
    let c_new = a + dir * d;

    let ra = rotation_of(ga);
    let rb = rotation_of(gb);
    let rc = rotation_of(gc);
    let qa = Quat::from_rotation_arc((b - a).normalize(), (b_new - a).normalize());
    let ra_new = (qa * ra).normalize();
    let c_after_a = b_new + qa * (c - b);
    let qb = Quat::from_rotation_arc((c_after_a - b_new).normalize(), (c_new - b_new).normalize());
    let rb_new = (qb * qa * rb).normalize();
    let rp = rotation_of(&parent_a);
    if let Some(n) = pose.nodes.get_mut(ia) {
        n.rotation = (rp.inverse() * ra_new).normalize();
    }
    if let Some(n) = pose.nodes.get_mut(ib) {
        n.rotation = (ra_new.inverse() * rb_new).normalize();
    }
    if let Some(n) = pose.nodes.get_mut(ic) {
        n.rotation = (rb_new.inverse() * rc).normalize();
    }
    (c_new - t).length()
}

/// Après [`two_bone_ik`] : fait tourner l'os du haut sur lui-même pour que le coude ou le genou
/// plie autour de son vrai axe (X au repos), comme une charnière. `flexion` : signe de cette
/// flexion autour de X (coude +1, genou −1). Presque tendu, le membre garde sa torsion.
/// L'extrémité garde sa rotation.
pub fn align_hinge(
    skeleton: &Skeleton,
    pose: &mut LocalPose,
    root: Mat4,
    rest: &[Mat4],
    chain: [usize; 3],
    flexion: f32,
) {
    let now = pose.globals(skeleton, root);
    let (Some([a, b, c]), Some([ra, rb, rc])) = (pick(&now, chain), pick(rest, chain)) else {
        return;
    };
    let at = |m: Mat4| m.w_axis.truncate();
    let (Some(upper), Some(lower), Some(upper0), Some(lower0)) = (
        (at(b) - at(a)).try_normalize(),
        (at(c) - at(b)).try_normalize(),
        (at(rb) - at(ra)).try_normalize(),
        (at(rc) - at(rb)).try_normalize(),
    ) else {
        return;
    };
    let turned = rotation_of(&a) * rotation_of(&ra).inverse();
    let bend = upper.cross(lower) * flexion;
    let sure = ((bend.length() - 0.05) / 0.2).clamp(0.0, 1.0);
    let across = |v: Vec3, along: Vec3| (v - along * v.dot(along)).try_normalize();
    let (Some(old), Some(side0)) = (across(turned * Vec3::X, upper), across(Vec3::X, upper0))
    else {
        return;
    };
    let side = bend.try_normalize().map_or(old, |bend| {
        across(old.lerp(bend, sure), upper).unwrap_or(bend)
    });
    let basis = |x: Vec3, along: Vec3| {
        Quat::from_mat3(&glam::Mat3::from_cols(x, along, x.cross(along))).normalize()
    };
    let high = basis(side, upper) * basis(side0, upper0).inverse();
    let low = Quat::from_rotation_arc((high * lower0).normalize(), lower) * high;
    let globals = [
        high * rotation_of(&ra),
        low * rotation_of(&rb),
        rotation_of(&c),
    ];
    let mut above = skeleton.nodes[chain[0]]
        .parent
        .and_then(|p| now.get(p))
        .map_or(rotation_of(&root), rotation_of);
    for (i, global) in chain.into_iter().zip(globals) {
        if let Some(n) = pose.nodes.get_mut(i) {
            n.rotation = (above.inverse() * global).normalize();
        }
        above = global;
    }
}

fn pick(globals: &[Mat4], chain: [usize; 3]) -> Option<[Mat4; 3]> {
    let [a, b, c] = chain.map(|i| globals.get(i).copied());
    Some([a?, b?, c?])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pose::tests::chain;

    #[test]
    fn end_reaches_reachable_target_and_keeps_rotation() {
        let s = chain();
        let root =
            Mat4::from_rotation_translation(Quat::from_rotation_y(0.7), Vec3::new(3.0, 0.5, -2.0));
        for target_local in [
            Vec3::new(0.5, 1.6, 0.3),
            Vec3::new(-1.0, 1.2, 0.0),
            Vec3::new(0.0, 2.9, 0.1),
        ] {
            let mut pose = crate::pose::LocalPose::rest(&s);
            let target = root.transform_point3(target_local);
            let pole = root.transform_point3(Vec3::new(0.0, 2.0, 1.0));
            let rest_c = rotation_of(&pose.globals(&s, root)[3]);
            let miss = two_bone_ik(&s, &mut pose, root, [1, 2, 3], target, pole, 1.0);
            assert!(miss < 1e-4, "{miss}");
            let g = pose.globals(&s, root);
            let end = g[3].w_axis.truncate();
            assert!((end - target).length() < 1e-3, "{end} {target}");
            // Longueurs conservées, extrémité orientée comme avant.
            assert!(((g[2].w_axis - g[1].w_axis).truncate().length() - 1.0).abs() < 1e-4);
            assert!(rotation_of(&g[3]).angle_between(rest_c) < 1e-3);
            // Genou du côté du pôle (+Z local).
            let knee = root.inverse().transform_point3(g[2].w_axis.truncate());
            assert!(knee.z > -1e-3, "{knee}");
        }
    }

    #[test]
    fn unreachable_target_stretches_toward_it() {
        let s = chain();
        let mut pose = crate::pose::LocalPose::rest(&s);
        let miss = two_bone_ik(
            &s,
            &mut pose,
            Mat4::IDENTITY,
            [1, 2, 3],
            Vec3::new(3.0, 1.0, 0.0),
            Vec3::Z,
            1.0,
        );
        assert!((miss - 1.0).abs() < 1e-2, "{miss}");
    }
}
