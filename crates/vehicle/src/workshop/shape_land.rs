//! Carrosseries des engins terrestres (phase 167) : deux-roues, quad, remorques, trains et
//! engins de chantier. Dessin seulement : la physique vient des pièces.

use glam::{Quat, Vec3};

use super::design::Design;
use super::part::{Part, PartKind};
use super::shape::{Color, DARK, GLASS, LIGHT, METAL, Pose, RUBBER, SEAT, Sketch, TAIL_LIGHT};
use crate::params::VehicleKind;

pub(super) const YELLOW: Color = [0.75, 0.38, 0.01, 1.0];
const WHITE: Color = [0.72, 0.72, 0.7, 1.0];
const GOODS: Color = [0.24, 0.09, 0.05, 1.0];

/// Genre d'engin, déduit des pièces du plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Look {
    /// Ni deux-roues, ni remorque, ni train, ni engin de chantier.
    Other,
    /// On l'enfourche : moto, scooter, quad.
    Straddle,
    Bicycle,
    Trailer,
    Locomotive,
    Wagon,
    Works,
}

pub(super) fn look(design: &Design) -> Look {
    let has = |kind: PartKind| design.parts.iter().any(|p| p.kind == kind);
    let powered = has(PartKind::Engine);
    match design.family {
        VehicleKind::Train if powered => Look::Locomotive,
        VehicleKind::Train => Look::Wagon,
        VehicleKind::Moto if has(PartKind::Tank) => Look::Straddle,
        VehicleKind::Moto if powered => Look::Bicycle,
        _ if has(PartKind::Track) || has(PartKind::Arm) => Look::Works,
        VehicleKind::Car if !powered && has(PartKind::Hitch) => Look::Trailer,
        VehicleKind::Car
            if design
                .parts
                .iter()
                .any(|p| p.kind == PartKind::Body && p.size[0] < 0.7) =>
        {
            Look::Straddle
        }
        _ => Look::Other,
    }
}

/// Dessine `part` si le genre d'engin lui donne une forme à part ; faux sinon.
pub(super) fn draw(
    k: &mut Sketch,
    look: Look,
    design: &Design,
    part: &Part,
    pose: Pose,
    color: Color,
) -> bool {
    let h = part.dims() * 0.5;
    match (look, part.kind) {
        (Look::Straddle, PartKind::Body) => fairing(k, pose, h, color),
        (Look::Bicycle, PartKind::Body) => {}
        (Look::Bicycle, PartKind::Chassis) => frame(k, pose, h, color),
        (Look::Bicycle, PartKind::Wheel) => spoked(k, pose, h),
        (Look::Bicycle, PartKind::Suspension) => {
            // Deux fourreaux fins, réunis en haut.
            let place = |x: f32, y: f32| pose.at + pose.turn * Vec3::new(x, y * h.y, 0.0);
            let wide = (h.x * 0.9).min(0.045);
            for side in [-wide, wide] {
                k.rod(place(side, -1.0), place(side, 0.7), 0.011, color);
            }
            k.rod(place(-wide, 0.7), place(wide, 0.7), 0.012, color);
            k.rod(place(0.0, 0.7), place(0.0, 1.05), 0.015, color);
        }
        // Frein à disque, à côté de la roue ; pédalier.
        (Look::Bicycle | Look::Straddle, PartKind::Brake) => {
            let turn = pose.turn * Quat::from_rotation_y(std::f32::consts::FRAC_PI_2);
            let at = pose.at + pose.turn * Vec3::X * (h.x + 0.025);
            let radius = h.y * if look == Look::Bicycle { 0.5 } else { 1.0 };
            k.drum(Pose { at, turn }, radius, 0.008, METAL);
        }
        (Look::Bicycle, PartKind::Engine) => {
            let turn = pose.turn * Quat::from_rotation_y(std::f32::consts::FRAC_PI_2);
            k.drum(Pose { turn, ..pose }, 0.09, 0.02, METAL);
            for side in [-1.0f32, 1.0] {
                let place = |v: Vec3| pose.at + pose.turn * v;
                let (hub, foot) = (
                    Vec3::X * side * 0.05,
                    Vec3::new(side * 0.09, side * 0.17, 0.0),
                );
                k.rod(place(hub), place(foot), 0.01, METAL);
                k.rod(
                    place(foot),
                    place(foot + Vec3::X * side * 0.09),
                    0.018,
                    RUBBER,
                );
            }
        }
        (Look::Straddle | Look::Bicycle, PartKind::Seat) => {
            saddle(k, pose, h, look == Look::Bicycle);
        }
        (Look::Straddle, PartKind::Tank) => {
            let ends = [
                (-h.z, h.x * 0.7, -h.y, h.y * 0.5),
                (-h.z * 0.4, h.x, -h.y, h.y),
                (h.z, h.x * 0.5, -h.y, h.y * 0.2),
            ];
            k.loft(pose, &ends, 0.6, color);
        }
        (Look::Trailer, PartKind::Body) => trailer(k, pose, h),
        (Look::Locomotive, PartKind::Body) => locomotive(k, pose, h, color),
        (Look::Wagon, PartKind::Body) => wagon(k, pose, h, color),
        // Le chargement et les moteurs sont à l'intérieur de la caisse.
        (Look::Wagon | Look::Locomotive, PartKind::Load | PartKind::Engine | PartKind::Seat) => {}
        (Look::Works, PartKind::Body) => works(k, pose, h),
        (Look::Works, PartKind::Seat)
            if design
                .parts
                .iter()
                .any(|p| matches!(p.kind, PartKind::Body | PartKind::Turret)) => {}
        _ => return false,
    }
    true
}

fn shift(pose: Pose, v: Vec3) -> Pose {
    Pose {
        at: pose.at + pose.turn * v,
        ..pose
    }
}

/// Réservoir, flancs et coque arrière d'une moto ou d'un quad.
fn fairing(k: &mut Sketch, pose: Pose, h: Vec3, color: Color) {
    let at = |t: f32, w: f32, low: f32, high: f32| (t * h.z, w * h.x, low * h.y, high * h.y);
    let skin = [
        at(-1.0, 0.3, 0.0, 0.5),
        at(-0.82, 0.62, -0.6, 0.8),
        at(-0.4, 0.8, -1.0, 0.95),
        at(0.0, 0.62, -0.75, 0.7),
        at(0.35, 0.5, -0.1, 0.45),
        at(1.0, 0.32, 0.25, 0.6),
    ];
    k.loft(pose, &skin, 0.55, color);
    if h.y > 0.25 {
        // Bulle.
        let screen = [
            at(-0.93, 0.36, 0.55, 0.65),
            at(-0.8, 0.5, 0.7, 1.15),
            at(-0.68, 0.48, 0.8, 1.35),
        ];
        k.loft(pose, &screen, 0.6, GLASS);
    }
    let lamp = Vec3::new(h.x * 0.5, 0.07, 0.04);
    k.block(shift(pose, Vec3::new(0.0, h.y * 0.25, -h.z)), lamp, LIGHT);
    k.block(
        shift(pose, Vec3::new(0.0, h.y * 0.42, h.z)),
        lamp,
        TAIL_LIGHT,
    );
}

/// Selle et guidon, à la place du siège d'une voiture.
fn saddle(k: &mut Sketch, pose: Pose, h: Vec3, bicycle: bool) {
    let y = -h.y * 0.8;
    let (wide, thick, back) = if bicycle {
        (0.08, 0.05, 0.14)
    } else {
        (0.14, 0.09, 0.42)
    };
    let seat = [
        (-0.16, wide * 0.4, y - thick, y),
        (0.02, wide, y - thick, y + 0.01),
        (back, wide * 0.9, y - thick * 0.6, y + 0.04),
    ];
    k.loft(pose, &seat, 0.5, SEAT);
    let place = |x: f32, y: f32, z: f32| pose.at + pose.turn * Vec3::new(x, y, z);
    let bar = -h.y * 0.32;
    let (reach, half) = if bicycle { (-0.52, 0.28) } else { (-0.5, 0.36) };
    k.rod(
        place(0.0, y, reach - 0.06),
        place(0.0, bar, reach),
        0.018,
        METAL,
    );
    k.rod(
        place(-half, bar, reach),
        place(half, bar, reach),
        0.013,
        METAL,
    );
    for side in [-1.0, 1.0] {
        k.rod(
            place(side * (half - 0.12), bar, reach),
            place(side * half, bar, reach + 0.03),
            0.019,
            RUBBER,
        );
    }
    if bicycle {
        k.rod(
            place(0.0, y - 0.22, 0.04),
            place(0.0, y, 0.06),
            0.014,
            METAL,
        );
    }
}

/// Cadre en tubes d'un vélo.
fn frame(k: &mut Sketch, pose: Pose, h: Vec3, color: Color) {
    let place = |x: f32, y: f32, z: f32| pose.at + pose.turn * Vec3::new(x, y, z);
    let head = place(0.0, h.y * 1.15, -h.z * 1.05);
    let seat = place(0.0, h.y * 1.1, h.z * 0.45);
    let pedals = place(0.0, -h.y * 0.9, h.z * 0.08);
    k.rod(head, seat, 0.016, color);
    k.rod(head, pedals, 0.02, color);
    k.rod(seat, pedals, 0.016, color);
    for side in [-0.05, 0.05] {
        // L'axe de la roue est à la hauteur de l'origine.
        let axle = place(side, -pose.at.y, h.z * 1.54);
        k.rod(pedals, axle, 0.01, color);
        k.rod(seat, axle, 0.009, color);
    }
}

/// Roue fine à rayons.
fn spoked(k: &mut Sketch, pose: Pose, h: Vec3) {
    const PIECES: usize = 28;
    let radius = h.max_element();
    let point = |i: usize, r: f32| {
        let a = i as f32 / PIECES as f32 * std::f32::consts::TAU;
        pose.at + pose.turn * Vec3::new(0.0, a.sin() * r, a.cos() * r)
    };
    for i in 0..PIECES {
        k.rod(
            point(i, radius - h.x),
            point(i + 1, radius - h.x),
            h.x,
            RUBBER,
        );
        k.rod(
            point(i, radius - h.x * 2.4),
            point(i + 1, radius - h.x * 2.4),
            h.x * 0.7,
            METAL,
        );
        if i % 2 == 0 {
            k.rod(point(i, 0.02), point(i, radius - h.x * 2.0), 0.0025, METAL);
        }
    }
    let across = pose.turn * Vec3::X * (h.x * 2.0);
    k.rod(pose.at - across, pose.at + across, 0.03, METAL);
}

/// Caisse d'une remorque : plateau à ridelles, caravane ou fourgon.
fn trailer(k: &mut Sketch, pose: Pose, h: Vec3) {
    let s = h * 2.0;
    if s.z > 8.0 {
        k.block(pose, s, WHITE);
        k.block(
            shift(pose, Vec3::new(0.0, -h.y * 0.97, 0.0)),
            Vec3::new(s.x * 1.01, 0.14, s.z * 1.002),
            DARK,
        );
    } else if s.y > 1.4 {
        let at = |t: f32, w: f32, low: f32, high: f32| (t * h.z, w * h.x, low * h.y, high * h.y);
        let shell = [
            at(-1.0, 0.9, -0.85, 0.45),
            at(-0.8, 1.0, -1.0, 0.95),
            at(-0.6, 1.0, -1.0, 1.0),
            at(0.9, 1.0, -1.0, 1.0),
            at(1.0, 0.96, -0.9, 0.9),
        ];
        k.loft(pose, &shell, 0.12, WHITE);
        let window = Vec3::new(s.x * 1.006, s.y * 0.26, s.z * 0.2);
        for z in [-0.35, 0.45] {
            k.block(
                shift(pose, Vec3::new(0.0, h.y * 0.3, z * h.z)),
                window,
                GLASS,
            );
        }
        k.block(
            shift(pose, Vec3::new(0.0, -h.y * 0.35, h.z * 0.1)),
            Vec3::new(s.x * 1.004, 0.08, s.z * 0.8),
            [0.05, 0.12, 0.3, 1.0],
        );
    } else {
        // Plateau à ridelles, ouvert : on voit le chargement.
        let wall = 0.04;
        for side in [-1.0, 1.0] {
            let long = Vec3::new(wall, s.y, s.z);
            k.block(shift(pose, Vec3::X * side * h.x), long, METAL);
            let wide = Vec3::new(s.x, s.y, wall);
            k.block(shift(pose, Vec3::Z * side * h.z), wide, METAL);
        }
        let floor = Vec3::new(s.x, wall, s.z);
        k.block(shift(pose, Vec3::NEG_Y * h.y), floor, DARK);
    }
    for side in [-1.0, 1.0] {
        let at = Vec3::new(side * h.x * 0.8, -h.y * 0.7, h.z + 0.03);
        k.block(shift(pose, at), Vec3::new(0.2, 0.1, 0.03), TAIL_LIGHT);
    }
}

/// Locomotive à deux cabines.
fn locomotive(k: &mut Sketch, pose: Pose, h: Vec3, color: Color) {
    let s = h * 2.0;
    let at = |t: f32, w: f32, low: f32, high: f32| (t * h.z, w * h.x, low * h.y, high * h.y);
    let shell = [
        at(-1.0, 0.86, -1.0, -0.05),
        at(-0.975, 0.95, -1.0, 0.1),
        at(-0.9, 1.0, -1.0, 0.9),
        at(-0.85, 1.0, -1.0, 1.0),
        at(0.85, 1.0, -1.0, 1.0),
        at(0.9, 1.0, -1.0, 0.9),
        at(0.975, 0.95, -1.0, 0.1),
        at(1.0, 0.86, -1.0, -0.05),
    ];
    k.loft(pose, &shell, 0.12, color);
    for end in [-1.0f32, 1.0] {
        let front = Pose {
            turn: pose.turn
                * Quat::from_rotation_y(if end > 0.0 { std::f32::consts::PI } else { 0.0 }),
            ..pose
        };
        // Pare-brise incliné comme la face avant, vitres de côté et feux.
        let (low, high) = (0.18f32, 0.82f32);
        let slope = |y: f32| -(0.975 - 0.075 * (y - 0.1) / 0.8) * h.z - 0.03;
        let glass = [
            (slope(low), h.x * 0.82, h.y * low, h.y * (low + 0.02)),
            (slope(high), h.x * 0.86, h.y * low, h.y * high),
        ];
        k.loft(front, &glass, 0.08, GLASS);
        k.block(
            shift(front, Vec3::new(0.0, h.y * 0.45, -h.z * 0.84)),
            Vec3::new(s.x * 1.008, h.y * 0.5, 0.9),
            GLASS,
        );
        for side in [-1.0, 1.0] {
            let lamp = Vec3::new(side * h.x * 0.62, -h.y * 0.3, -h.z - 0.01);
            k.block(shift(front, lamp), Vec3::new(0.36, 0.2, 0.06), LIGHT);
            let buffer = front.at + front.turn * Vec3::new(side * h.x * 0.6, -h.y * 0.92, -h.z);
            k.rod(buffer, buffer + front.turn * Vec3::Z * -0.35, 0.16, DARK);
        }
    }
    k.block(
        shift(pose, Vec3::NEG_Y * h.y * 0.42),
        Vec3::new(s.x * 1.004, h.y * 0.16, s.z * 0.93),
        WHITE,
    );
    for i in 0..5 {
        // Grilles des moteurs.
        let z = (i as f32 - 2.0) * h.z * 0.28;
        k.block(
            shift(pose, Vec3::new(0.0, h.y * 0.4, z)),
            Vec3::new(s.x * 1.006, h.y * 0.5, h.z * 0.18),
            DARK,
        );
    }
}

/// Voiture de voyageurs (longue, à fenêtres) ou wagon couvert.
fn wagon(k: &mut Sketch, pose: Pose, h: Vec3, color: Color) {
    let s = h * 2.0;
    let roof = |k: &mut Sketch| {
        let ends = [(-h.z, h.x, h.y * 0.8, h.y), (h.z, h.x, h.y * 0.8, h.y)];
        k.loft(pose, &ends, 0.7, METAL);
    };
    let body = Vec3::new(s.x, s.y * 0.94, s.z * 0.985);
    let low = shift(pose, Vec3::NEG_Y * h.y * 0.06);
    if s.z > 20.0 {
        k.block(low, body, color);
        let count = (s.z / 2.2) as i32;
        for i in 0..count {
            let z = (i as f32 + 0.5) / count as f32 * 2.0 - 1.0;
            k.block(
                shift(pose, Vec3::new(0.0, h.y * 0.28, z * h.z * 0.92)),
                Vec3::new(s.x * 1.006, h.y * 0.62, 1.45),
                GLASS,
            );
        }
        k.block(
            shift(pose, Vec3::NEG_Y * h.y * 0.42),
            Vec3::new(s.x * 1.004, h.y * 0.16, s.z * 0.985),
            WHITE,
        );
    } else {
        k.block(low, body, GOODS);
        let count = (s.z / 1.6) as i32;
        for i in 0..=count {
            let z = i as f32 / count as f32 * 2.0 - 1.0;
            k.block(
                shift(low, Vec3::Z * z * h.z * 0.97),
                Vec3::new(s.x * 1.03, s.y * 0.92, 0.09),
                DARK,
            );
        }
    }
    roof(k);
}

/// Cabine vitrée ou capot d'un engin de chantier.
fn works(k: &mut Sketch, pose: Pose, h: Vec3) {
    let s = h * 2.0;
    if s.y > s.z * 0.95 {
        let slab = |y: f32, tall: f32| {
            (
                shift(pose, Vec3::Y * y * h.y),
                Vec3::new(s.x, s.y * tall, s.z),
            )
        };
        let (at, size) = slab(-0.55, 0.45);
        k.block(at, size, YELLOW);
        let (at, size) = slab(0.38, 0.5);
        k.block(at, size * Vec3::new(0.94, 1.0, 0.94), GLASS);
        let (at, size) = slab(0.93, 0.08);
        k.block(at, size * Vec3::new(1.05, 1.0, 1.05), YELLOW);
        for (x, z) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
            let foot = Vec3::new(x * h.x * 0.95, -h.y * 0.12, z * h.z * 0.95);
            let from = pose.at + pose.turn * foot;
            k.rod(from, from + pose.turn * Vec3::Y * h.y, 0.045, YELLOW);
        }
    } else {
        let ends = [
            (-h.z, h.x * 0.92, -h.y, h.y * 0.75),
            (-h.z * 0.7, h.x, -h.y, h.y * 0.95),
            (h.z, h.x, -h.y, h.y),
        ];
        k.loft(pose, &ends, 0.12, YELLOW);
        for end in [-1.0, 1.0] {
            k.block(
                shift(pose, Vec3::new(0.0, -h.y * 0.12, end * h.z)),
                Vec3::new(s.x * 0.7, s.y * 0.6, 0.05),
                DARK,
            );
        }
    }
}
