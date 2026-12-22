//! Modèle 3D d'un véhicule dessiné depuis ses pièces : la forme suit le plan, sans fichier
//! à fournir. Un vrai modèle `.glb` peut toujours le remplacer.

use glam::{Quat, Vec2, Vec3};

use super::design::Design;
use super::part::{Part, PartKind};
use crate::models::{Mesh, write_glb};
use crate::params::VehicleKind;

type Color = [f32; 4];

const RUBBER: Color = [0.02, 0.02, 0.022, 1.0];
const METAL: Color = [0.42, 0.43, 0.45, 1.0];
const DARK: Color = [0.07, 0.07, 0.08, 1.0];
const GLASS: Color = [0.03, 0.05, 0.08, 1.0];
const SEAT: Color = [0.12, 0.08, 0.06, 1.0];
const LIGHT: Color = [1.0, 0.95, 0.8, 1.0];
const TAIL_LIGHT: Color = [0.55, 0.01, 0.01, 1.0];

/// Couleur de la carrosserie selon la famille.
fn paint(family: VehicleKind) -> Color {
    match family {
        VehicleKind::Car => [0.05, 0.12, 0.3, 1.0],
        VehicleKind::Moto => [0.55, 0.03, 0.02, 1.0],
        VehicleKind::Boat => [0.75, 0.75, 0.72, 1.0],
        VehicleKind::Plane => [0.8, 0.8, 0.78, 1.0],
        VehicleKind::Helicopter => [0.6, 0.25, 0.02, 1.0],
        VehicleKind::Submarine => [0.7, 0.45, 0.02, 1.0],
        VehicleKind::Spaceship => [0.5, 0.52, 0.56, 1.0],
        VehicleKind::Aerostat => [0.75, 0.12, 0.05, 1.0],
        VehicleKind::Horse => [0.32, 0.17, 0.07, 1.0],
    }
}

/// Position et orientation d'un exemplaire.
#[derive(Clone, Copy)]
struct Pose {
    at: Vec3,
    turn: Quat,
}

/// Maillages regroupés par couleur.
#[derive(Default)]
struct Sketch {
    groups: Vec<(Mesh, Color)>,
}

impl Sketch {
    fn mesh(&mut self, color: Color) -> &mut Mesh {
        let i = self
            .groups
            .iter()
            .position(|(_, c)| *c == color)
            .unwrap_or_else(|| {
                self.groups.push((Mesh::default(), color));
                self.groups.len() - 1
            });
        &mut self.groups[i].0
    }

    /// Volume tendu entre des sections (z, demi-largeur, bas, haut), coins arrondis selon
    /// `round` (1 = ellipse, 0 = rectangle).
    fn loft(&mut self, pose: Pose, sections: &[(f32, f32, f32, f32)], round: f32, color: Color) {
        const SIDES: usize = 20;
        let power = 2.0 / (2.0 + 10.0 * (1.0 - round));
        let ring = |s: &(f32, f32, f32, f32)| -> Vec<Vec3> {
            (0..SIDES)
                .map(|i| {
                    let a = (i as f32 + 0.5) / SIDES as f32 * std::f32::consts::TAU;
                    let bend = |v: f32| v.abs().powf(power) * v.signum();
                    let (x, y) = (bend(a.cos()) * s.1, bend(a.sin()));
                    let y = (s.2 + s.3) * 0.5 + y * (s.3 - s.2) * 0.5;
                    pose.at + pose.turn * Vec3::new(x, y, s.0)
                })
                .collect()
        };
        let rings: Vec<Vec<Vec3>> = sections.iter().map(ring).collect();
        let mesh = self.mesh(color);
        for pair in rings.windows(2) {
            for i in 0..SIDES {
                let j = (i + 1) % SIDES;
                quad(mesh, [pair[1][i], pair[0][i], pair[0][j], pair[1][j]]);
            }
        }
        for (ring, out) in [(rings.first(), -1.0), (rings.last(), 1.0)] {
            let Some(ring) = ring else { continue };
            let middle = ring.iter().sum::<Vec3>() / SIDES as f32;
            for i in 0..SIDES {
                let j = (i + 1) % SIDES;
                let (a, b) = if out > 0.0 { (i, j) } else { (j, i) };
                triangle(mesh, [middle, ring[a], ring[b]]);
            }
        }
    }

    /// Boîte aux coins à peine arrondis.
    fn block(&mut self, pose: Pose, size: Vec3, color: Color) {
        let h = size * 0.5;
        let ends = [(-h.z, h.x, -h.y, h.y), (h.z, h.x, -h.y, h.y)];
        self.loft(pose, &ends, 0.05, color);
    }

    /// Cylindre d'axe Z local.
    fn drum(&mut self, pose: Pose, radius: f32, length: f32, color: Color) {
        let ends = [
            (-length * 0.5, radius, -radius, radius),
            (length * 0.5, radius, -radius, radius),
        ];
        self.loft(pose, &ends, 1.0, color);
    }

    /// Tube entre deux points.
    fn rod(&mut self, from: Vec3, to: Vec3, radius: f32, color: Color) {
        let along = to - from;
        if along.length() < 1e-3 {
            return;
        }
        let pose = Pose {
            at: (from + to) * 0.5,
            turn: Quat::from_rotation_arc(Vec3::Z, along.normalize()),
        };
        self.drum(pose, radius, along.length(), color);
    }
}

fn quad(mesh: &mut Mesh, c: [Vec3; 4]) {
    triangle(mesh, [c[0], c[1], c[2]]);
    triangle(mesh, [c[0], c[2], c[3]]);
}

fn triangle(mesh: &mut Mesh, c: [Vec3; 3]) {
    let normal = (c[1] - c[0]).cross(c[2] - c[0]).normalize_or_zero();
    if normal == Vec3::ZERO {
        return;
    }
    for p in c {
        mesh.indices.push(mesh.positions.len() as u32);
        mesh.positions.push(p.into());
        mesh.normals.push(normal.into());
    }
}

/// `.glb` du véhicule `name`, à l'origine de sa physique.
#[must_use]
pub fn glb(name: &str, design: &Design) -> Vec<u8> {
    let mut sketch = Sketch::default();
    let color = crate::paint::parse_color(&design.color).map_or_else(
        || paint(design.family),
        |[r, g, b]| {
            let c = crate::paint::linear;
            [c(r), c(g), c(b), 1.0]
        },
    );
    for part in &design.parts {
        let at = Vec3::from_array(part.position);
        let q = part.quat();
        draw(&mut sketch, design, part, Pose { at, turn: q }, color);
        if part.mirror {
            let pose = Pose {
                at: Vec3::new(-at.x, at.y, at.z),
                turn: Quat::from_xyzw(q.x, -q.y, -q.z, q.w),
            };
            draw(&mut sketch, design, part, pose, color);
        }
    }
    write_glb(name, &sketch.groups)
}

#[allow(clippy::too_many_lines)]
fn draw(k: &mut Sketch, design: &Design, part: &Part, pose: Pose, color: Color) {
    let s = part.dims();
    let h = s * 0.5;
    let radius = h.max_element();
    match part.kind {
        PartKind::Body if design.family == VehicleKind::Car && s.z > 1.5 => {
            car_body(k, pose, h, color);
        }
        PartKind::Body if design.family == VehicleKind::Aerostat => {
            k.block(pose, s, SEAT);
        }
        PartKind::Balloon | PartKind::Parachute => {
            // Sections empilées de haut en bas : l'axe long de la forme est vertical.
            let upright = Pose {
                turn: pose.turn * Quat::from_rotation_x(std::f32::consts::FRAC_PI_2),
                ..pose
            };
            let ring = |t: f32, r: f32| (t * h.y, r * h.x, -r * h.z, r * h.z);
            let balloon = part.kind == PartKind::Balloon;
            let sections: &[_] = if balloon {
                &[
                    ring(-1.0, 0.1),
                    ring(-0.93, 0.42),
                    ring(-0.75, 0.75),
                    ring(-0.45, 0.96),
                    ring(-0.1, 1.0),
                    ring(0.3, 0.86),
                    ring(0.7, 0.5),
                    ring(1.0, 0.18),
                ]
            } else {
                &[
                    ring(-1.0, 0.15),
                    ring(-0.8, 0.6),
                    ring(-0.3, 0.88),
                    ring(1.0, 1.0),
                ]
            };
            k.loft(upright, sections, 1.0, color);
            // Suspentes.
            for (x, z) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                let reach = if balloon { 0.12 } else { 0.7 };
                let edge = Vec3::new(x * reach * h.x, -h.y, z * reach * h.z);
                let foot = Vec3::new(x * 0.3, pose.at.y.min(0.0) + 0.5, z * 0.3);
                k.rod(foot, pose.at + pose.turn * edge, 0.015, DARK);
            }
        }
        PartKind::Body => {
            // Fuselage : nez rond, queue effilée et relevée.
            let tail = match design.family {
                VehicleKind::Plane => 0.18,
                VehicleKind::Helicopter => 0.45,
                VehicleKind::Spaceship => 0.8,
                _ => 0.6,
            };
            let long =
                |t: f32, w: f32, low: f32, high: f32| (t * h.z, w * h.x, low * h.y, high * h.y);
            let sections = [
                long(-1.0, 0.25, -0.45, 0.05),
                long(-0.85, 0.65, -0.8, 0.45),
                long(-0.6, 0.92, -0.98, 0.85),
                long(-0.3, 1.0, -1.0, 1.0),
                long(0.15, 1.0, -0.95, 0.98),
                long(1.0, tail, 0.5 - tail * 1.1, 0.5 + tail * 0.4),
            ];
            k.loft(pose, &sections, 0.8, color);
            if matches!(
                design.family,
                VehicleKind::Plane | VehicleKind::Helicopter | VehicleKind::Spaceship
            ) {
                let glass = [
                    long(-0.72, 0.6, 0.1, 0.78),
                    long(-0.5, 0.86, 0.1, 1.0),
                    long(-0.3, 0.92, 0.2, 1.06),
                    long(0.05, 0.6, 0.4, 1.02),
                ];
                k.loft(pose, &glass, 0.8, GLASS);
            }
        }
        PartKind::Hull if design.family == VehicleKind::Submarine => {
            let ring = |t: f32, r: f32| (t * h.z, r * h.x, -r * h.y, r * h.y);
            let sections = [
                ring(-1.0, 0.2),
                ring(-0.95, 0.52),
                ring(-0.8, 0.82),
                ring(-0.6, 0.98),
                ring(-0.4, 1.0),
                ring(0.4, 1.0),
                ring(0.7, 0.8),
                ring(1.0, 0.2),
            ];
            k.loft(pose, &sections, 1.0, color);
        }
        PartKind::Hull => {
            // Étrave relevée, fond en V adouci, tableau arrière droit.
            let sections = [
                (-h.z, h.x * 0.06, h.y * 0.55, h.y * 1.15),
                (-h.z * 0.8, h.x * 0.45, -h.y * 0.1, h.y * 1.1),
                (-h.z * 0.5, h.x * 0.82, -h.y * 0.75, h.y * 1.04),
                (-h.z * 0.1, h.x, -h.y, h.y),
                (h.z, h.x * 0.95, -h.y, h.y),
            ];
            k.loft(pose, &sections, 0.45, color);
            let deck = Pose {
                at: pose.at + pose.turn * Vec3::new(0.0, h.y * 0.97, h.z * 0.3),
                ..pose
            };
            k.block(deck, Vec3::new(s.x * 0.78, h.y * 0.16, h.z * 1.2), SEAT);
        }
        PartKind::Wheel => {
            let sideways = Pose {
                turn: pose.turn * Quat::from_rotation_y(std::f32::consts::FRAC_PI_2),
                ..pose
            };
            k.drum(sideways, radius, s.x, RUBBER);
            k.drum(sideways, radius * 0.6, s.x * 1.03, METAL);
        }
        PartKind::Wing => {
            // Profil simple : bord d'attaque rond, bord de fuite fin.
            let across = Pose {
                turn: pose.turn * Quat::from_rotation_y(std::f32::consts::FRAC_PI_2),
                ..pose
            };
            wing(k, across, s, color);
        }
        PartKind::Propeller | PartKind::Rotor => {
            let flat = part.kind == PartKind::Rotor;
            let blade = radius * 0.09;
            let count = if design.family == VehicleKind::Submarine {
                5
            } else {
                2
            };
            for i in 0..count {
                let a = i as f32 / count as f32 * std::f32::consts::TAU;
                let turn = if flat {
                    Quat::from_rotation_y(a)
                } else {
                    Quat::from_rotation_z(a)
                };
                let arm = pose.turn * turn;
                let size = if flat {
                    Vec3::new(radius, radius * 0.012 + 0.004, blade)
                } else {
                    Vec3::new(radius, blade * 1.3, s.min_element() * 0.4)
                };
                let middle = pose.at + arm * Vec3::X * (radius * 0.5);
                k.block(
                    Pose {
                        at: middle,
                        turn: arm,
                    },
                    size,
                    DARK,
                );
            }
            if flat {
                let foot = pose.at - pose.turn * Vec3::Y * (radius * 0.18);
                k.rod(
                    foot,
                    pose.at + pose.turn * Vec3::Y * 0.02,
                    radius * 0.025,
                    METAL,
                );
            } else {
                k.drum(pose, radius * 0.16, s.min_element() * 1.6, METAL);
            }
        }
        PartKind::Thruster => {
            let sections = [
                (-h.z, h.x * 0.6, -h.y * 0.6, h.y * 0.6),
                (0.0, h.x * 0.5, -h.y * 0.5, h.y * 0.5),
                (h.z, h.x, -h.y, h.y),
            ];
            k.loft(pose, &sections, 1.0, METAL);
            let mouth = Pose {
                at: pose.at + pose.turn * Vec3::Z * h.z,
                ..pose
            };
            k.drum(mouth, h.x * 0.85, 0.03, [0.2, 0.5, 1.0, 1.0]);
        }
        PartKind::Suspension => {
            let up = pose.turn * Vec3::Y * h.y;
            k.rod(pose.at - up, pose.at + up, h.x.min(0.06), METAL);
        }
        PartKind::Seat => {
            // Assise et dossier.
            let low = Pose {
                at: pose.at + pose.turn * Vec3::new(0.0, -h.y * 0.6, 0.0),
                ..pose
            };
            k.block(low, Vec3::new(s.x, s.y * 0.2, s.z), SEAT);
            let back = Pose {
                at: pose.at + pose.turn * Vec3::new(0.0, -h.y * 0.05, h.z * 0.8),
                ..pose
            };
            k.block(back, Vec3::new(s.x, s.y * 0.7, s.z * 0.2), SEAT);
        }
        PartKind::Chassis | PartKind::Engine | PartKind::Load => k.block(pose, s, DARK),
        PartKind::Tank | PartKind::Ballast | PartKind::Brake => k.block(pose, s, METAL),
    }
}

/// Aile : l'envergure suit Z local, l'avant est vers −X local.
fn wing(k: &mut Sketch, pose: Pose, s: Vec3, color: Color) {
    let (span, chord, thick) = (s.x, s.z, s.y.max(s.z * 0.06));
    const PROFILE: [(f32, f32); 8] = [
        (-0.5, 0.0),
        (-0.46, 0.32),
        (-0.3, 0.5),
        (0.0, 0.42),
        (0.5, 0.02),
        (0.0, -0.3),
        (-0.3, -0.36),
        (-0.46, -0.22),
    ];
    let rib = |z: f32| -> Vec<Vec3> {
        PROFILE
            .iter()
            .map(|(x, y)| {
                let p = Vec2::new(x * chord, y * thick);
                pose.at + pose.turn * Vec3::new(p.x, p.y, z)
            })
            .collect()
    };
    let (a, b) = (rib(-span * 0.5), rib(span * 0.5));
    let mesh = k.mesh(color);
    let n = PROFILE.len();
    for i in 0..n {
        let j = (i + 1) % n;
        quad(mesh, [a[i], b[i], b[j], a[j]]);
    }
    for i in 1..n - 1 {
        triangle(mesh, [a[0], a[i], a[i + 1]]);
        triangle(mesh, [b[0], b[i + 1], b[i]]);
    }
}

/// Voiture, camionnette ou camion selon les proportions.
fn car_body(k: &mut Sketch, pose: Pose, h: Vec3, color: Color) {
    let at = |t: f32, w: f32, low: f32, high: f32| (t * h.z, w * h.x, low * h.y, high * h.y);
    let tall = h.y / h.z;
    let place = |v: Vec3| Pose {
        at: pose.at + pose.turn * v,
        ..pose
    };
    if h.z > 3.2 || (tall > 0.35 && h.z > 2.5) {
        // Utilitaire : cabine courte, caisse haute.
        let cab = [
            at(-1.0, 0.94, -0.9, -0.1),
            at(-0.92, 1.0, -1.0, 0.1),
            at(-0.72, 0.98, -1.0, 0.8),
            at(-0.45, 1.0, -1.0, 0.85),
        ];
        k.loft(pose, &cab, 0.15, color);
        let glass = [at(-0.93, 0.9, 0.05, 0.12), at(-0.74, 0.92, 0.05, 0.74)];
        k.loft(place(Vec3::NEG_Z * 0.03), &glass, 0.1, GLASS);
        let load = [at(-0.42, 1.0, -0.72, 1.0), at(1.0, 1.0, -0.72, 1.0)];
        k.loft(pose, &load, 0.03, [0.7, 0.7, 0.68, 1.0]);
    } else {
        let low = [
            at(-1.0, 0.8, -0.75, -0.2),
            at(-0.94, 0.94, -0.95, -0.05),
            at(-0.45, 1.0, -1.0, 0.12),
            at(0.5, 1.0, -1.0, 0.18),
            at(0.93, 0.95, -0.92, 0.15),
            at(1.0, 0.84, -0.7, 0.05),
        ];
        k.loft(pose, &low, 0.3, color);
        let glass = [
            at(-0.5, 0.8, 0.05, 0.14),
            at(-0.18, 0.8, 0.05, 0.94),
            at(0.35, 0.79, 0.05, 0.96),
            at(0.8, 0.76, 0.1, 0.2),
        ];
        k.loft(pose, &glass, 0.25, GLASS);
        let roof = [at(-0.16, 0.72, 0.9, 0.99), at(0.34, 0.7, 0.9, 1.0)];
        k.loft(pose, &roof, 0.25, color);
    }
    for side in [-1.0, 1.0] {
        let lamp = Vec3::new(h.x * 0.34, h.y * 0.14, 0.05);
        let x = side * h.x * 0.6;
        k.block(place(Vec3::new(x, -h.y * 0.3, -h.z * 0.985)), lamp, LIGHT);
        k.block(
            place(Vec3::new(x, -h.y * 0.15, h.z * 0.99)),
            lamp,
            TAIL_LIGHT,
        );
    }
}
