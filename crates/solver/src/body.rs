//! Les corps d'un groupe, en simple précision autour de leur place de début de tick.

use crate::lanes::{Lane, Lane3};
use glam::{DMat3, DQuat, DVec3, Quat, Vec3};

/// Ce que le solveur lit d'un corps au début du tick.
#[derive(Debug, Clone, Copy, Default)]
pub struct BodyInput {
    /// Vitesse du centre de masse.
    pub linear: Vec3,
    /// Vitesse de rotation.
    pub angular: Vec3,
    /// Vitesse gagnée à chaque sous-pas par les forces extérieures.
    pub linear_gain: Vec3,
    /// Rotation gagnée à chaque sous-pas par les couples extérieurs.
    pub angular_gain: Vec3,
    /// Inverse de la masse, par axe (zéro : axe bloqué, ou corps qui ne cède pas).
    pub inv_mass: Vec3,
    /// Inverse de l'inertie dans le monde : xx, xy, xz, yy, yz, zz.
    pub inv_inertia: [f32; 6],
    /// Toupie : axes principaux dans le monde et inerties, pour un corps qui tourne librement.
    pub spin: Option<Spin>,
    /// Centre de masse, depuis une origine commune au groupe (articulations).
    pub center: DVec3,
    /// Rotation au début du tick (articulations).
    pub rotation: DQuat,
    /// Le corps peut tourner plus vite que la limite d'un pas.
    pub fast_rotation: bool,
}

/// Inertie d'un corps qui garde son moment cinétique.
#[derive(Debug, Clone, Copy, Default)]
pub struct Spin {
    /// Axes principaux dans le monde au début du tick.
    pub axes: Quat,
    /// Inerties principales.
    pub inertia: Vec3,
    /// Leurs inverses.
    pub inv_inertia: Vec3,
}

/// Ce que le solveur rend d'un corps à la fin du tick.
#[derive(Debug, Clone, Copy, Default)]
pub struct BodyOutput {
    /// Vitesse du centre de masse.
    pub linear: Vec3,
    /// Vitesse de rotation.
    pub angular: Vec3,
    /// Déplacement du centre de masse depuis le début du tick.
    pub shift: Vec3,
    /// Rotation depuis le début du tick, dans le monde.
    pub turn: Quat,
}

/// Mouvement d'un corps, relu et réécrit par chaque appui : une ligne de cache.
#[derive(Debug, Clone, Copy)]
#[repr(C, align(64))]
pub(crate) struct Motion {
    pub linear: Lane,
    pub angular: Lane,
    pub shift: Lane,
    pub turn: Lane,
}

impl Motion {
    pub const REST: Self = Self {
        linear: Lane::ZERO,
        angular: Lane::ZERO,
        shift: Lane::ZERO,
        turn: Lane::from_array([0.0, 0.0, 0.0, 1.0]),
    };
}

/// Le reste d'un corps, relu une fois par sous-pas.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Ballast {
    pub linear_gain: Lane,
    pub angular_gain: Lane,
    /// Vitesse sans les appuis de ce sous-pas.
    pub free_linear: Lane,
    pub free_angular: Lane,
    /// Ce que les appuis ont donné au sous-pas précédent : point de départ du suivant.
    pub warm_linear: Lane,
    pub warm_angular: Lane,
    pub spin: Option<Spin>,
    pub fast_rotation: bool,
    /// Tenu par ses seules articulations : il avance comme un corps en vol.
    pub hangs: bool,
}

#[inline(always)]
pub(crate) fn row(v: Vec3) -> Lane {
    Lane::from_array([v.x, v.y, v.z, 0.0])
}

#[inline(always)]
pub(crate) fn vec(v: Lane) -> Vec3 {
    let [x, y, z, _] = v.to_array();
    Vec3::new(x, y, z)
}

#[inline(always)]
fn quat(v: Lane) -> Quat {
    Quat::from_array(v.to_array())
}

/// Vitesses de quatre corps, une voie par corps.
#[inline(always)]
pub(crate) fn velocities(bodies: &[Motion], ids: [u32; 4]) -> [Lane3; 2] {
    let b = ids.map(|i| &bodies[i as usize]);
    let [x, y, z, _] = Lane::transpose([b[0].linear, b[1].linear, b[2].linear, b[3].linear]);
    let [ax, ay, az, _] = Lane::transpose([b[0].angular, b[1].angular, b[2].angular, b[3].angular]);
    [
        Lane3 { x, y, z },
        Lane3 {
            x: ax,
            y: ay,
            z: az,
        },
    ]
}

/// Déplacements et rotations de quatre corps depuis le début du tick.
#[inline(always)]
pub(crate) fn moves(bodies: &[Motion], ids: [u32; 4]) -> (Lane3, Lane3, Lane) {
    let b = ids.map(|i| &bodies[i as usize]);
    let [x, y, z, _] = Lane::transpose([b[0].shift, b[1].shift, b[2].shift, b[3].shift]);
    let [qx, qy, qz, qw] = Lane::transpose([b[0].turn, b[1].turn, b[2].turn, b[3].turn]);
    (
        Lane3 { x, y, z },
        Lane3 {
            x: qx,
            y: qy,
            z: qz,
        },
        qw,
    )
}

#[inline(always)]
pub(crate) fn store(bodies: &mut [Motion], ids: [u32; 4], v: Lane3, w: Lane3) {
    let l = Lane::transpose([v.x, v.y, v.z, Lane::ZERO]);
    let a = Lane::transpose([w.x, w.y, w.z, Lane::ZERO]);
    for i in 0..4 {
        let b = &mut bodies[ids[i] as usize];
        b.linear = l[i];
        b.angular = a[i];
    }
}

/// Limites de vitesse d'un pas.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Limits {
    pub linear: f32,
    pub angular: f32,
}

/// Début d'un sous-pas : forces extérieures, puis ce que les appuis portaient déjà.
pub(crate) fn begin(bodies: &mut [Motion], ballast: &mut [Ballast]) {
    for (m, b) in bodies.iter_mut().zip(ballast) {
        m.linear += b.linear_gain;
        m.angular += b.angular_gain;
        b.free_linear = m.linear;
        b.free_angular = m.angular;
        m.linear += b.warm_linear;
        m.angular += b.warm_angular;
    }
}

/// Rotation d'une toupie sur un sous-pas : son moment cinétique garde sa valeur dans le monde
/// pendant que le corps tourne, et la rotation suit la vitesse du milieu du sous-pas.
fn precess(angular: Vec3, turn: Lane, spin: &Spin, h: f32) -> (Vec3, Lane) {
    let velocity =
        |axes: Quat, momentum: Vec3| axes * (spin.inv_inertia * (axes.inverse() * momentum));
    let axes = quat(turn) * spin.axes;
    let momentum = axes * (spin.inertia * (axes.inverse() * angular));
    let half = turned(turn, row(angular) * Lane::splat(0.25 * h));
    let middle = velocity(quat(half) * spin.axes, momentum);
    let turn = turned(turn, row(middle) * Lane::splat(0.5 * h));
    (velocity(quat(turn) * spin.axes, momentum), turn)
}

/// Inverse de l'inertie d'un corps dans le monde, là où il en est.
pub(crate) fn inertia(body: &BodyInput, motion: &Motion) -> DMat3 {
    if let Some(spin) = &body.spin {
        let axes = DMat3::from_quat((quat(motion.turn) * spin.axes).as_dquat().normalize());
        return axes * DMat3::from_diagonal(spin.inv_inertia.as_dvec3()) * axes.transpose();
    }
    let [xx, xy, xz, yy, yz, zz] = body.inv_inertia.map(f64::from);
    DMat3::from_cols(
        DVec3::new(xx, xy, xz),
        DVec3::new(xy, yy, yz),
        DVec3::new(xz, yz, zz),
    )
}

/// Où un corps arrive après un sous-pas.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Drift {
    pub shift: Lane,
    pub turn: Lane,
    pub angular: Lane,
}

/// Déplacement d'un corps à sa vitesse actuelle.
#[inline(always)]
pub(crate) fn drift(m: &Motion, b: &Ballast, h: f32) -> Drift {
    // Un corps en vol avance à sa vitesse moyenne du sous-pas : sa parabole est exacte.
    let mut linear = m.linear;
    if b.hangs || norm2(m.linear - b.free_linear) <= norm2(b.linear_gain) * IN_FLIGHT_SLACK {
        linear -= b.linear_gain * Lane::HALF;
    }
    let shift = m.shift + linear * Lane::splat(h);
    if let Some(spin) = &b.spin {
        let (angular, turn) = precess(vec(m.angular), m.turn, spin, h);
        return Drift {
            shift,
            turn,
            angular: row(angular),
        };
    }
    let turn = if norm2(m.angular) > 0.0 {
        turned(m.turn, m.angular * Lane::splat(0.5 * h))
    } else {
        m.turn
    };
    Drift {
        shift,
        turn,
        angular: m.angular,
    }
}

/// Avance les corps d'un sous-pas de `h` secondes.
pub(crate) fn advance(bodies: &mut [Motion], ballast: &mut [Ballast], h: f32, limits: Limits) {
    for (m, b) in bodies.iter_mut().zip(ballast) {
        let speed = norm2(m.linear);
        if speed > limits.linear * limits.linear {
            let kept = m.linear * Lane::splat(limits.linear / speed.sqrt());
            b.free_linear += kept - m.linear;
            m.linear = kept;
        }
        let turning = norm2(m.angular);
        if turning > limits.angular * limits.angular && !b.fast_rotation {
            let kept = m.angular * Lane::splat(limits.angular / turning.sqrt());
            b.free_angular += kept - m.angular;
            m.angular = kept;
        }
        let after = drift(m, b, h);
        b.free_angular += after.angular - m.angular;
        m.angular = after.angular;
        m.shift = after.shift;
        m.turn = after.turn;
    }
}

/// Part du gain de vitesse sous laquelle un corps est tenu pour libre (arrondis des appuis).
const IN_FLIGHT_SLACK: f32 = 1e-4;

#[inline(always)]
fn norm2(v: Lane) -> f32 {
    let [x, y, z, _] = (v * v).to_array();
    x + y + z
}

/// `(1 + demi) * q`, remis à la longueur 1.
#[inline(always)]
fn turned(q: Lane, half: Lane) -> Lane {
    let [x, y, z, _] = half.to_array();
    let [a, b, c, d] = q.to_array();
    let q = q
        + Lane::splat(x) * Lane::from_array([d, -c, b, -a])
        + Lane::splat(y) * Lane::from_array([c, d, -a, -b])
        + Lane::splat(z) * Lane::from_array([-b, a, d, -c]);
    let [x, y, z, w] = (q * q).to_array();
    q * Lane::splat(1.0 / (x + y + z + w).sqrt())
}

/// Fin d'un sous-pas : retient ce que les appuis ont donné.
pub(crate) fn finish(bodies: &[Motion], ballast: &mut [Ballast]) {
    for (m, b) in bodies.iter().zip(ballast) {
        b.warm_linear = m.linear - b.free_linear;
        b.warm_angular = m.angular - b.free_angular;
    }
}
