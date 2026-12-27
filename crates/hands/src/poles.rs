//! Ce que la main présente à l'objet : deux pôles qui s'opposent (le pouce et l'index, la paume
//! et les doigts…), et la posture qui les écarte d'une largeur donnée.

use glam::Vec3;
use se_anim::fingers::{HandShape, Posture};
use se_ecs::Grip;

/// Deux pôles qui serrent l'objet, dans le repère de la main.
#[derive(Debug, Clone, Copy)]
pub struct Poles {
    /// Premier pôle (le pouce, ou la paume) et direction qu'il regarde.
    pub near: (Vec3, Vec3),
    /// Pôle d'en face.
    pub far: (Vec3, Vec3),
    /// Direction où l'objet s'allonge naturellement.
    pub bar: Vec3,
}

/// Doigts qui doivent toucher l'objet, du pouce à l'auriculaire.
#[must_use]
pub const fn needed(grip: Grip) -> [bool; 5] {
    match grip {
        Grip::LargeWrap
        | Grip::MediumWrap
        | Grip::SmallWrap
        | Grip::PowerSphere
        | Grip::PowerDisk
        | Grip::Hammer
        | Grip::Fingertips
        | Grip::IndexAlong
        | Grip::Flat => [true, true, true, true, true],
        Grip::Hook => [false, true, true, true, true],
        Grip::Tray => [false, false, true, true, false],
        Grip::Ring | Grip::Pinch | Grip::Key => [true, true, false, false, false],
        Grip::ThreeFingerSphere | Grip::Tripod | Grip::Pen | Grip::Chopsticks => {
            [true, true, true, false, false]
        }
        Grip::LateralTripod => [true, true, false, false, false],
        // Un bol ou un gros couvercle est trop large pour l'auriculaire.
        Grip::FourFingerSphere | Grip::PlateEdge | Grip::Quadpod | Grip::PrecisionDisk => {
            [true, true, true, true, false]
        }
        Grip::Scissors => [true, false, true, false, false],
        Grip::BetweenFingers => [false, true, true, false, false],
    }
}

/// La paume porte l'objet : la main avance jusqu'à le toucher.
#[must_use]
pub const fn palmar(grip: Grip) -> bool {
    matches!(
        grip,
        Grip::LargeWrap
            | Grip::MediumWrap
            | Grip::SmallWrap
            | Grip::PowerSphere
            | Grip::PowerDisk
            | Grip::Hammer
            | Grip::Hook
            | Grip::Tray
            | Grip::IndexAlong
            | Grip::Ring
    )
}

fn degrees(a: [[f32; 4]; 5]) -> Posture {
    a.map(|f| f.map(f32::to_radians))
}

/// Posture de départ, naturelle, que la recherche déforme le moins possible.
fn neutral(grip: Grip) -> Posture {
    let rest = [0.0, 25.0, 30.0, 20.0];
    match grip {
        Grip::Key | Grip::LateralTripod => degrees([
            [15.0, 5.0, 0.0, 10.0],
            [0.0, 30.0, 60.0, 20.0],
            [0.0, 40.0, 65.0, 30.0],
            [0.0, 45.0, 65.0, 30.0],
            [0.0, 45.0, 65.0, 30.0],
        ]),
        Grip::BetweenFingers => degrees([
            [10.0, 0.0, 0.0, 0.0],
            [0.0, 5.0, 10.0, 0.0],
            [0.0, 5.0, 10.0, 0.0],
            [0.0, 20.0, 30.0, 10.0],
            [0.0, 25.0, 30.0, 10.0],
        ]),
        Grip::PlateEdge | Grip::Flat => degrees([
            [45.0, 10.0, 0.0, 0.0],
            [0.0, 45.0, 0.0, 0.0],
            [0.0, 45.0, 0.0, 0.0],
            [0.0, 45.0, 0.0, 0.0],
            [0.0, 45.0, 0.0, 0.0],
        ]),
        Grip::Pen | Grip::Chopsticks => degrees([
            [40.0, 10.0, 10.0, 10.0],
            [0.0, 45.0, 35.0, 5.0],
            [0.0, 50.0, 45.0, 15.0],
            [0.0, 55.0, 60.0, 20.0],
            [0.0, 55.0, 60.0, 20.0],
        ]),
        Grip::Scissors => degrees([[35.0, 5.0, 5.0, 5.0], rest, rest, rest, rest]),
        _ => {
            let used = [0.0, 40.0, 30.0, 10.0];
            degrees([[45.0, 5.0, 5.0, 10.0], used, used, used, used])
        }
    }
}

/// Main ouverte d'une prise à pleine paume.
fn palm_open(grip: Grip) -> Posture {
    let finger = [0.0, -12.0, -6.0, -5.0];
    let thumb = match grip {
        Grip::Hammer | Grip::IndexAlong => [15.0, -10.0, -10.0, -15.0],
        Grip::Hook | Grip::Tray => [-10.0, -10.0, -5.0, -10.0],
        _ => [45.0, -15.0, -10.0, -20.0],
    };
    let fan = |a: f32| match grip {
        Grip::PowerSphere | Grip::PowerDisk => [a, finger[1], finger[2], finger[3]],
        _ => finger,
    };
    degrees([thumb, fan(-10.0), fan(-3.0), fan(5.0), fan(12.0)])
}

/// Côté d'une phalange, vers le pouce (`radial`) ou à l'opposé.
fn flank(shape: &HandShape, posture: &Posture, f: usize, k: usize, radial: bool) -> (Vec3, Vec3) {
    let digit = &shape.digits[f];
    let place = shape.place(f, &posture[f])[k];
    let sign = if digit.flex.y > 0.0 { 1.0 } else { -1.0 };
    let side = digit.flex * if radial { sign } else { -sign };
    let beads = &digit.beads[k];
    let bead = beads[beads.len().min(5) / 2];
    (
        place.transform_point3(bead.at + side * bead.radius),
        place.transform_vector3(side),
    )
}

fn mean(points: impl IntoIterator<Item = (Vec3, Vec3)>) -> (Vec3, Vec3) {
    let (mut at, mut dir, mut count) = (Vec3::ZERO, Vec3::ZERO, 0.0f32);
    for (p, n) in points {
        at += p;
        dir += n;
        count += 1.0;
    }
    (at / count.max(1.0), dir.normalize_or(Vec3::X))
}

/// Peau de la paume la plus en avant, là où se loge un objet.
#[must_use]
pub fn palm_face(shape: &HandShape) -> f32 {
    shape
        .palm
        .iter()
        .filter(|b| b.at.z < 0.005 && b.at.y.abs() < 0.035)
        .map(|b| b.at.dot(shape.palm_normal) + b.radius)
        .fold(0.02, f32::max)
}

/// Pôles d'une prise dans une posture. `width` ne sert qu'aux prises à pleine paume.
#[must_use]
pub fn poles(grip: Grip, shape: &HandShape, posture: &Posture, width: f32) -> Poles {
    let n = shape.palm_normal;
    let pad = |f: usize| shape.pad(f, &posture[f]);
    let used = needed(grip);
    match grip {
        _ if palmar(grip) => {
            let z = match grip {
                Grip::Hook => -0.072,
                Grip::PowerSphere | Grip::PowerDisk => -0.035,
                Grip::Tray => -0.03,
                Grip::Ring => -0.05,
                _ if width < 0.03 => -0.045,
                _ => -0.032,
            };
            let y = if grip == Grip::Ring { 0.03 } else { 0.0 };
            let at = Vec3::new(0.0, y, z) + n * palm_face(shape);
            let bar = match grip {
                Grip::Hammer | Grip::IndexAlong => Vec3::new(0.0, 0.94, -0.34),
                Grip::LargeWrap | Grip::MediumWrap => Vec3::new(0.0, 0.985, -0.17),
                _ => Vec3::Y,
            };
            Poles {
                near: (at, n),
                far: (at + n * width, -n),
                bar,
            }
        }
        Grip::Key | Grip::LateralTripod => {
            let far = mean([
                flank(shape, posture, 1, 1, true),
                flank(shape, posture, 1, 2, true),
            ]);
            Poles {
                near: pad(0),
                far,
                bar: Vec3::NEG_Z,
            }
        }
        Grip::BetweenFingers => {
            let near = flank(shape, posture, 2, 1, true);
            let far = flank(shape, posture, 1, 1, false);
            Poles { near, far, bar: n }
        }
        Grip::Pen | Grip::Chopsticks => {
            let far = mean([pad(1), flank(shape, posture, 2, 2, true)]);
            let web = shape.digits[1].joints[0] + Vec3::Y * 0.014;
            let at = pad(0).0.midpoint(far.0);
            Poles {
                near: pad(0),
                far,
                bar: (at - web).normalize_or(Vec3::NEG_Z),
            }
        }
        Grip::Scissors => {
            let middle = |f: usize| {
                let bead = shape.digits[f].beads[2][2].at;
                let place = shape.place(f, &posture[f])[2];
                let axis = shape.digits[f].joints[3] - shape.digits[f].joints[2];
                (place.transform_point3(bead), place.transform_vector3(axis))
            };
            let (a, b) = (middle(0), middle(2));
            let x = (b.0 - a.0).normalize_or(n);
            Poles {
                near: (a.0, x),
                far: (b.0, -x),
                bar: (a.1.normalize_or_zero() + b.1.normalize_or_zero()).normalize_or(Vec3::NEG_Z),
            }
        }
        _ => {
            let fingers = (1..5).filter(|f| used[*f]);
            let far = mean(fingers.clone().map(pad));
            let first = pad(1).0;
            let last = fingers.map(|f| pad(f).0).next_back().unwrap_or(first);
            let bar = if last.distance(first) > 0.01 {
                first - last
            } else {
                shape.digits[1].flex
            };
            Poles {
                near: pad(0),
                far,
                bar: bar.normalize_or(Vec3::Y),
            }
        }
    }
}

/// Posture naturelle dont les pôles sont écartés de `width` et se font face.
#[must_use]
pub fn opposing(grip: Grip, shape: &HandShape, width: f32) -> Posture {
    if palmar(grip) {
        return shape.clamp(&palm_open(grip));
    }
    let start = shape.clamp(&neutral(grip));
    let palm = palm_face(shape);
    let cost = |posture: &Posture| {
        let p = poles(grip, shape, posture, width);
        let gap = p.far.0 - p.near.0;
        let x = gap.normalize_or_zero();
        let far = (gap.length() - width) / 0.004;
        let facing = (1.0 - p.near.1.dot(x)) + (1.0 + p.far.1.dot(x));
        // Une prise fine se fait face à moitié ; l'écart reste exact.
        let strain: f32 = posture
            .as_flattened()
            .iter()
            .zip(start.as_flattened())
            .map(|(a, b)| (a - b).powi(2))
            .sum();
        // Les deux pôles restent devant la paume, avec la place de l'objet entre eux et elle.
        let front = palm + 0.012 + 0.4 * width.min(0.08);
        let buried = [p.near.0, p.far.0]
            .map(|q| ((front - q.dot(shape.palm_normal)) / 0.01).max(0.0))
            .into_iter()
            .sum::<f32>();
        far * far + 2.5 * facing + 0.3 * strain + buried * buried
    };
    // Le pouce bouge librement ; les doigts utiles se plient ensemble.
    let used = needed(grip);
    // Deux départs : la main à demi fermée, et grande ouverte ; le meilleur l'emporte.
    let mut wide = start;
    if used[1] {
        wide[0] = [0.45, -0.15, -0.15, -0.15];
        for f in (1..5).filter(|f| used[*f]) {
            wide[f] = [0.0, 0.2, 0.3, 0.05];
        }
    }
    let mut winner: Option<(f32, Posture)> = None;
    for first in [start, shape.clamp(&wide)] {
        let mut posture = first;
        let mut best = cost(&posture);
        let mut step = 0.35f32;
        for _ in 0..34 {
            let mut better = false;
            for axis in 0..8 {
                for sign in [1.0, -1.0] {
                    let mut tried = posture;
                    match axis {
                        0..4 => tried[0][axis] += sign * step,
                        4..7 => {
                            for f in (1..5).filter(|f| used[*f]) {
                                tried[f][axis - 3] += sign * step;
                            }
                        }
                        _ if grip == Grip::BetweenFingers => {
                            tried[1][0] += sign * step;
                            tried[2][0] -= sign * step;
                        }
                        _ => continue,
                    }
                    let tried = shape.clamp(&tried);
                    let c = cost(&tried);
                    if c < best - 1e-6 {
                        (best, posture, better) = (c, tried, true);
                    }
                }
            }
            if !better {
                step *= 0.6;
                if step < 0.004 {
                    break;
                }
            }
        }
        if winner.is_none_or(|w| best < w.0) {
            winner = Some((best, posture));
        }
    }
    winner.map_or(start, |w| w.1)
}
