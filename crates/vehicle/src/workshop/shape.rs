//! Modèle 3D d'un véhicule dessiné depuis ses pièces : la forme suit le plan, sans fichier
//! à fournir. Un vrai modèle `.glb` peut toujours le remplacer.

use glam::{Quat, Vec2, Vec3};

use super::design::Design;
use super::part::{Part, PartKind};
use super::shape_land::{self, Look, YELLOW};
use crate::models::{Mesh, Turning, write_glb, write_glb_with};
use crate::params::VehicleKind;

pub(super) type Color = [f32; 4];

pub(super) const RUBBER: Color = [0.02, 0.02, 0.022, 1.0];
pub(crate) const METAL: Color = [0.42, 0.43, 0.45, 1.0];
pub(super) const DARK: Color = [0.07, 0.07, 0.08, 1.0];
pub(super) const GLASS: Color = [0.03, 0.05, 0.08, 1.0];
pub(super) const SEAT: Color = [0.12, 0.08, 0.06, 1.0];
pub(super) const LIGHT: Color = [1.0, 0.95, 0.8, 1.0];
pub(super) const TAIL_LIGHT: Color = [0.55, 0.01, 0.01, 1.0];
pub(super) const CLOTH: Color = [0.85, 0.84, 0.8, 1.0];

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
        VehicleKind::Train => [0.32, 0.04, 0.03, 1.0],
        VehicleKind::Aerostat => [0.75, 0.12, 0.05, 1.0],
        VehicleKind::Horse => [0.32, 0.17, 0.07, 1.0],
    }
}

/// Position et orientation d'un exemplaire.
#[derive(Clone, Copy)]
pub(crate) struct Pose {
    pub at: Vec3,
    pub turn: Quat,
}

/// Maillages regroupés par couleur.
#[derive(Default)]
pub(crate) struct Sketch {
    pub groups: Vec<(Mesh, Color)>,
    /// Hélices et rotors, que l'image fait tourner.
    pub turning: Vec<Turning>,
}

impl Sketch {
    pub fn mesh(&mut self, color: Color) -> &mut Mesh {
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
    pub fn loft(
        &mut self,
        pose: Pose,
        sections: &[(f32, f32, f32, f32)],
        round: f32,
        color: Color,
    ) {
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
    pub fn block(&mut self, pose: Pose, size: Vec3, color: Color) {
        let h = size * 0.5;
        let ends = [(-h.z, h.x, -h.y, h.y), (h.z, h.x, -h.y, h.y)];
        self.loft(pose, &ends, 0.05, color);
    }

    /// Cylindre d'axe Z local.
    pub fn drum(&mut self, pose: Pose, radius: f32, length: f32, color: Color) {
        let ends = [
            (-length * 0.5, radius, -radius, radius),
            (length * 0.5, radius, -radius, radius),
        ];
        self.loft(pose, &ends, 1.0, color);
    }

    /// Tube entre deux points.
    pub fn rod(&mut self, from: Vec3, to: Vec3, radius: f32, color: Color) {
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

pub(crate) fn quad(mesh: &mut Mesh, c: [Vec3; 4]) {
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
    let look = shape_land::look(design);
    for part in super::land::drawn(design) {
        let at = Vec3::from_array(part.position);
        let q = part.quat();
        draw(&mut sketch, look, design, part, Pose { at, turn: q }, color);
        if part.mirror {
            let pose = Pose {
                at: Vec3::new(-at.x, at.y, at.z),
                turn: Quat::from_xyzw(q.x, -q.y, -q.z, q.w),
            };
            draw(&mut sketch, look, design, part, pose, color);
        }
    }
    write_glb_with(name, &sketch.groups, &sketch.turning)
}

/// Tôle pliée suivant `profile` (hauteur, longueur), large de `wide`.
fn sheet(k: &mut Sketch, pose: Pose, profile: &[(f32, f32)], wide: f32, thick: f32, color: Color) {
    for pair in profile.windows(2) {
        let [a, b] = [pair[0], pair[1]].map(|(y, z)| Vec3::new(0.0, y, z));
        let along = b - a;
        let bend = Quat::from_rotation_arc(Vec3::Z, along.normalize_or(Vec3::Z));
        let part = Pose {
            at: pose.at + pose.turn * ((a + b) * 0.5),
            turn: pose.turn * bend,
        };
        let size = Vec3::new(wide, thick, along.length() + thick);
        k.block(part, size, color);
    }
}

/// Godet : coque ouverte, joues et dents. Celui d'une pelle s'ouvre vers la cabine, celui
/// d'une chargeuse vers le haut et l'avant.
fn bucket(k: &mut Sketch, pose: Pose, h: Vec3) {
    const THICK: f32 = 0.05;
    let back = (pose.turn * Vec3::NEG_Z).z > 0.0;
    let y = |v: f32| v * h.y * 2.0;
    let profile: Vec<(f32, f32)> = if back {
        [
            (0.0, -1.0),
            (0.36, -0.72),
            (0.62, -0.25),
            (0.7, 0.25),
            (0.52, 0.72),
            (0.12, 1.0),
        ]
        .map(|(a, z)| (y(a), z * h.z))
        .to_vec()
    } else {
        [
            (0.0, -1.0),
            (-0.02, 0.35),
            (0.08, 0.75),
            (0.3, 0.98),
            (0.62, 1.0),
            (0.88, 0.8),
        ]
        .map(|(a, z)| (y(a), z * h.z))
        .to_vec()
    };
    sheet(k, pose, &profile, h.x * 2.0, THICK, YELLOW);
    let place = |x: f32, (y, z): (f32, f32)| pose.at + pose.turn * Vec3::new(x, y, z);
    let mesh = k.mesh(YELLOW);
    for side in [-1.0, 1.0] {
        for x in [side * h.x, side * (h.x - THICK)] {
            for pair in profile[1..].windows(2) {
                let c = [profile[0], pair[0], pair[1]].map(|p| place(x, p));
                triangle(mesh, c);
                triangle(mesh, [c[0], c[2], c[1]]);
            }
        }
    }
    let tooth = Vec3::new(0.09, 0.06, 0.24);
    let count = (h.x * 2.0 / 0.3).round().max(3.0);
    for i in 0..count as u32 {
        let x = (h.x - 0.06) * (2.0 * i as f32 / (count - 1.0) - 1.0);
        let at = pose.at + pose.turn * Vec3::new(x, 0.0, -h.z - 0.04);
        k.block(Pose { at, ..pose }, tooth, METAL);
    }
    let across = pose.turn * Quat::from_rotation_y(std::f32::consts::FRAC_PI_2);
    let pin = Pose {
        at: place(0.0, (0.0, h.z)),
        turn: across,
    };
    k.drum(pin, 0.09, h.x * 0.9, DARK);
}

/// Lame de bouteur : tôle creuse et bras de poussée le long des chenilles.
fn blade(k: &mut Sketch, pose: Pose, h: Vec3) {
    let profile: Vec<(f32, f32)> = (0..=6)
        .map(|i| {
            let t = i as f32 / 3.0 - 1.0;
            (t * h.y, -h.z + 0.28 * (1.0 - t * t))
        })
        .collect();
    sheet(k, pose, &profile, h.x * 2.0, 0.07, YELLOW);
    let edge = Pose {
        at: pose.at + pose.turn * Vec3::new(0.0, -h.y + 0.04, -h.z - 0.02),
        ..pose
    };
    k.block(edge, Vec3::new(h.x * 2.0, 0.2, 0.05), METAL);
    for x in [-0.93, 0.93] {
        let at = |y: f32, z: f32| pose.at + pose.turn * Vec3::new(x * h.x, y * h.y, z);
        k.rod(at(-0.35, -h.z + 0.25), at(0.0, h.z), 0.1, YELLOW);
        k.rod(at(0.55, -h.z + 0.2), at(0.05, h.z * 0.2), 0.05, METAL);
    }
}

/// Tas de terre d'un mètre de côté, centré, à étirer selon la charge.
pub(crate) fn heap_glb(name: &str) -> Vec<u8> {
    const ROUND: usize = 14;
    const RINGS: usize = 8;
    let mut k = Sketch::default();
    // Mottes : un relief fixe, le même pour tous.
    let point = |ring: usize, i: usize| {
        let i = i % ROUND;
        let (up, turn) = (
            std::f32::consts::PI * ring as f32 / RINGS as f32,
            std::f32::consts::TAU * i as f32 / ROUND as f32,
        );
        let lump = if ring == 0 || ring == RINGS {
            1.0
        } else {
            1.0 + 0.09 * (((ring * 37 + i * 61) % 17) as f32 / 8.0 - 1.0)
        };
        let r = 0.5 * lump;
        Vec3::new(
            r * up.sin() * turn.cos(),
            r * up.cos(),
            r * up.sin() * turn.sin(),
        )
    };
    let mesh = k.mesh([0.11, 0.065, 0.035, 1.0]);
    for ring in 0..RINGS {
        for i in 0..ROUND {
            quad(
                mesh,
                [
                    point(ring, i),
                    point(ring, i + 1),
                    point(ring + 1, i + 1),
                    point(ring + 1, i),
                ],
            );
        }
    }
    write_glb(name, &k.groups)
}

#[allow(clippy::too_many_lines)]
fn draw(k: &mut Sketch, look: Look, design: &Design, part: &Part, pose: Pose, color: Color) {
    if shape_land::draw(k, look, design, part, pose, color) {
        return;
    }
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
        PartKind::Hull => {
            // Le volume qui flotte est celui qu'on voit.
            let tube = design.family == VehicleKind::Submarine;
            let form = part.hull(tube, 1, Quat::IDENTITY);
            let mesh = k.mesh(color);
            for face in &form.faces {
                let corners = face.map(|i| pose.at + pose.turn * form.points[usize::from(i)]);
                triangle(mesh, corners);
            }
            if tube || !part.sections.is_empty() {
                return;
            }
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
            let mut blades = Sketch::default();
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
                let middle = arm * Vec3::X * (radius * 0.5);
                blades.block(
                    Pose {
                        at: middle,
                        turn: arm,
                    },
                    size,
                    DARK,
                );
            }
            k.turning.push(Turning {
                at: pose.at,
                axis: pose.turn * if flat { Vec3::Y } else { Vec3::Z },
                groups: blades.groups,
            });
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
        PartKind::Sail => {
            // Triangle le long du mât (à l'avant de la pièce), un peu creusé.
            let corner =
                |y: f32, z: f32, x: f32| pose.at + pose.turn * Vec3::new(x * h.z, y * h.y, z * h.z);
            let (tack, clew, head) = (
                corner(-1.0, -1.0, 0.0),
                corner(-1.0, 1.0, 0.0),
                corner(1.0, -1.0, 0.0),
            );
            let belly = corner(-0.35, -0.3, 0.12);
            let mesh = k.mesh(CLOTH);
            for (a, b) in [(tack, clew), (clew, head), (head, tack)] {
                triangle(mesh, [belly, a, b]);
                triangle(mesh, [belly, b, a]);
            }
            let foot = tack - pose.turn * Vec3::Y * (0.12 * s.y);
            k.rod(foot, head, (0.008 * s.y).max(0.02), METAL);
            k.rod(tack, clew, (0.006 * s.y).max(0.015), METAL);
        }
        PartKind::Sonar => k.drum(pose, h.x.max(h.y), s.z, DARK),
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
        PartKind::Hitch => {
            // Barre et boule.
            let back = pose.turn * Vec3::Z * h.z;
            k.rod(
                pose.at - back,
                pose.at + back,
                h.x.min(h.y).max(0.015),
                DARK,
            );
            k.drum(pose, h.x.min(h.y).max(0.02) * 1.6, 0.06, METAL);
        }
        PartKind::Track => track(k, pose, h),
        PartKind::Turret => {
            // Socle tournant, puis cabine vitrée à gauche et capot moteur.
            let ring = Pose {
                at: pose.at - pose.turn * Vec3::Y * (h.y * 0.97),
                turn: pose.turn * Quat::from_rotation_x(std::f32::consts::FRAC_PI_2),
            };
            k.drum(ring, h.x.min(h.z) * 0.8, h.y * 0.12, DARK);
            let at = |x: f32, y: f32, z: f32| Pose {
                at: pose.at + pose.turn * Vec3::new(x * h.x, y * h.y, z * h.z),
                ..pose
            };
            k.block(at(0.0, -0.45, 0.25), Vec3::new(s.x, h.y, h.z * 1.5), YELLOW);
            k.block(
                at(-0.5, 0.0, -0.55),
                Vec3::new(h.x, s.y, h.z * 0.88),
                YELLOW,
            );
            k.block(
                at(-0.5, 0.35, -0.56),
                Vec3::new(h.x * 1.02, h.y, h.z * 0.9),
                GLASS,
            );
            k.block(
                at(0.0, -0.3, 0.95),
                Vec3::new(s.x * 1.02, h.y * 1.2, h.z * 0.18),
                DARK,
            );
        }
        PartKind::Arm if part.get("tool").round() == 1.0 => bucket(k, pose, h),
        PartKind::Arm if part.get("tool").round() == 2.0 => blade(k, pose, h),
        PartKind::Arm => {
            // Poutre bombée, axes et vérin au-dessus.
            let spine = [
                (-h.z, h.x * 0.6, -h.y * 0.5, h.y * 0.2),
                (0.0, h.x, -h.y * 0.6, h.y),
                (h.z, h.x * 0.8, -h.y * 0.5, h.y * 0.3),
            ];
            k.loft(pose, &spine, 0.1, YELLOW);
            let across = Quat::from_rotation_y(std::f32::consts::FRAC_PI_2);
            for z in [-h.z, h.z] {
                let pin = Pose {
                    at: pose.at + pose.turn * Vec3::Z * z,
                    turn: pose.turn * across,
                };
                k.drum(pin, (h.y * 0.45).min(0.14), s.x * 1.08, DARK);
            }
            let place = |y: f32, z: f32| pose.at + pose.turn * Vec3::new(0.0, y * h.y, z * h.z);
            k.rod(
                place(1.25, -0.5),
                place(1.15, 0.2),
                (h.x * 0.35).min(0.07),
                METAL,
            );
            k.rod(
                place(1.15, 0.2),
                place(0.9, 0.8),
                (h.x * 0.5).min(0.1),
                DARK,
            );
        }
        PartKind::Bogie => {
            // Longerons et deux essieux à roues d'acier.
            let radius = h.y;
            let across = pose.turn * Quat::from_rotation_y(std::f32::consts::FRAC_PI_2);
            for z in [-1.0, 1.0] {
                let axle = pose.at + pose.turn * Vec3::Z * (z * (h.z - radius));
                let at = |x: f32| Pose {
                    at: axle + pose.turn * Vec3::X * x,
                    turn: across,
                };
                k.drum(at(0.0), 0.07, 1.5, METAL);
                for side in [-0.75, 0.75] {
                    k.drum(at(side), radius, 0.13, METAL);
                }
            }
            for side in [-1.0, 1.0] {
                let beam = Pose {
                    at: pose.at + pose.turn * Vec3::new(side * h.x * 0.9, radius * 0.35, 0.0),
                    ..pose
                };
                k.block(beam, Vec3::new(0.12, radius * 0.6, s.z), DARK);
            }
        }
    }
}

/// Chenille : bande, barbotins et galets.
fn track(k: &mut Sketch, pose: Pose, h: Vec3) {
    let r = h.y;
    let flat = (h.z - r).max(0.0);
    let across = pose.turn * Quat::from_rotation_y(std::f32::consts::FRAC_PI_2);
    let at = |y: f32, z: f32, turn: Quat| Pose {
        at: pose.at + pose.turn * Vec3::new(0.0, y, z),
        turn,
    };
    for z in [-flat, flat] {
        k.drum(at(0.0, z, across), r * 0.98, h.x * 2.0, DARK);
        k.drum(at(0.0, z, across), r * 0.55, h.x * 2.04, METAL);
    }
    let rollers = 5;
    for i in 0..rollers {
        let z = flat * (2.0 * (i as f32 + 0.5) / rollers as f32 - 1.0);
        k.drum(at(-r * 0.5, z, across), r * 0.38, h.x * 2.02, METAL);
    }
    // Patins : un pas régulier tout autour.
    let around = 4.0 * flat + std::f32::consts::TAU * r;
    let count = (around / 0.18).round().clamp(12.0, 160.0) as u32;
    let pad = Vec3::new(h.x * 2.06, 0.05, around / count as f32 * 0.82);
    for i in 0..count {
        let mut d = around * i as f32 / count as f32;
        let (y, z, a) = if d < 2.0 * flat {
            (-r, d - flat, 0.0)
        } else if d < 2.0 * flat + std::f32::consts::PI * r {
            d = (d - 2.0 * flat) / r;
            (-r * d.cos(), flat + r * d.sin(), -d)
        } else if d < 4.0 * flat + std::f32::consts::PI * r {
            d -= 2.0 * flat + std::f32::consts::PI * r;
            (r, flat - d, 0.0)
        } else {
            d = (d - 4.0 * flat - std::f32::consts::PI * r) / r;
            (r * d.cos(), -flat - r * d.sin(), -d)
        };
        k.block(at(y, z, pose.turn * Quat::from_rotation_x(a)), pad, RUBBER);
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
