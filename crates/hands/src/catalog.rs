//! Trente objets courants qui demandent, ensemble, les 17 familles de prise : le banc de la
//! phase 201. Leurs formes sont construites ici, en dimensions réelles.

use std::f32::consts::{PI, TAU};

use glam::{Quat, Vec3};
use se_ecs::Grip;

/// Un objet du banc. Posé, son dessous est à la hauteur 0.
#[derive(Debug, Clone)]
pub struct Thing {
    /// Nom, tel qu'un joueur l'écrirait.
    pub name: &'static str,
    /// Prise attendue.
    pub expected: Grip,
    /// Masse (kg).
    pub mass: f32,
    /// Matière ([`se_ecs::RealMaterial`]).
    pub material: &'static str,
    /// Couleur d'affichage.
    pub color: [f32; 3],
    /// Triangles.
    pub triangles: Vec<[Vec3; 3]>,
}

type Shape = Vec<[Vec3; 3]>;

/// Surface de révolution autour de Y : `profile` = (rayon, hauteur), du bas vers le haut.
fn lathe(profile: &[(f32, f32)], sides: usize) -> Shape {
    let at = |i: usize, s: usize| {
        let (r, y) = profile[i];
        let a = TAU * (s % sides) as f32 / sides as f32;
        Vec3::new(r * a.cos(), y, r * a.sin())
    };
    let mut out = Shape::new();
    for i in 0..profile.len() - 1 {
        for s in 0..sides {
            let quad = [at(i, s), at(i + 1, s), at(i + 1, s + 1), at(i, s + 1)];
            out.push([quad[0], quad[1], quad[2]]);
            out.push([quad[0], quad[2], quad[3]]);
        }
    }
    out.retain(|t| (t[1] - t[0]).cross(t[2] - t[0]).length() > 1e-10);
    out
}

fn cylinder(radius: f32, height: f32) -> Shape {
    lathe(
        &[(0.0, 0.0), (radius, 0.0), (radius, height), (0.0, height)],
        32,
    )
}

fn ball(radius: f32) -> Shape {
    let rings = 20;
    let profile: Vec<(f32, f32)> = (0..=rings)
        .map(|i| {
            let a = PI * i as f32 / rings as f32;
            (radius * a.sin(), radius - radius * a.cos())
        })
        .collect();
    lathe(&profile, 32)
}

/// Récipient ouvert : parois de `wall` d'épaisseur.
fn cup(bottom: f32, top: f32, height: f32, wall: f32) -> Shape {
    lathe(
        &[
            (0.0, 0.0),
            (bottom, 0.0),
            (top, height),
            (top - wall, height),
            (bottom - wall, wall * 1.5),
            (0.0, wall * 1.5),
        ],
        36,
    )
}

/// Boîte de coins `low` et `high`.
fn cuboid(low: Vec3, high: Vec3) -> Shape {
    let mid = (low + high) * 0.5;
    let half = (high - low) * 0.5;
    let mut out = Shape::new();
    for axis in 0..3 {
        for sign in [1.0f32, -1.0] {
            let mut n = Vec3::ZERO;
            n[axis] = sign;
            let mut u = Vec3::ZERO;
            u[(axis + 1) % 3] = 1.0;
            let v = n.cross(u);
            let corner = |a: f32, b: f32| mid + (n + u * a + v * b) * half;
            let q = [
                corner(-1.0, -1.0),
                corner(1.0, -1.0),
                corner(1.0, 1.0),
                corner(-1.0, 1.0),
            ];
            out.push([q[0], q[1], q[2]]);
            out.push([q[0], q[2], q[3]]);
        }
    }
    out
}

/// Boîte centrée sur l'axe vertical, posée au sol.
fn slab(x: f32, y: f32, z: f32) -> Shape {
    cuboid(
        Vec3::new(-x / 2.0, 0.0, -z / 2.0),
        Vec3::new(x / 2.0, y, z / 2.0),
    )
}

/// Tube plein le long de `path`, section elliptique `a` (dans le plan de la courbe, vers `up`)
/// et `b`.
fn sweep(path: &[Vec3], up: Vec3, a: f32, b: f32, closed: bool) -> Shape {
    let sides = 14;
    let count = path.len();
    let ring = |i: usize| -> Vec<Vec3> {
        let (before, after) = if closed {
            (path[(i + count - 1) % count], path[(i + 1) % count])
        } else {
            (path[i.saturating_sub(1)], path[(i + 1).min(count - 1)])
        };
        let along = (after - before).normalize_or(Vec3::X);
        let v = along.cross(up).normalize_or(Vec3::Z);
        let u = v.cross(along);
        (0..sides)
            .map(|s| {
                let t = TAU * s as f32 / sides as f32;
                path[i] + u * (a * t.cos()) + v * (b * t.sin())
            })
            .collect()
    };
    let rings: Vec<Vec<Vec3>> = (0..count).map(ring).collect();
    let mut out = Shape::new();
    let last = if closed { count } else { count - 1 };
    for i in 0..last {
        let (p, q) = (&rings[i], &rings[(i + 1) % count]);
        for s in 0..sides {
            let t = (s + 1) % sides;
            out.push([p[s], q[s], q[t]]);
            out.push([p[s], q[t], p[t]]);
        }
    }
    if !closed {
        for (ring, center, flip) in [
            (&rings[0], path[0], true),
            (&rings[count - 1], path[count - 1], false),
        ] {
            for s in 0..sides {
                let t = (s + 1) % sides;
                out.push(if flip {
                    [center, ring[s], ring[t]]
                } else {
                    [center, ring[t], ring[s]]
                });
            }
        }
    }
    out
}

/// Arc dans le plan X–Y, de l'angle `from` à `to` (radians).
fn arc(center: Vec3, rx: f32, ry: f32, from: f32, to: f32, steps: usize) -> Vec<Vec3> {
    (0..=steps)
        .map(|i| {
            let a = from + (to - from) * i as f32 / steps as f32;
            center + Vec3::new(rx * a.cos(), ry * a.sin(), 0.0)
        })
        .collect()
}

fn ring(center: Vec3, radius: f32, thick: f32) -> Shape {
    let mut path = arc(center, radius, radius, 0.0, TAU, 28);
    path.pop();
    sweep(&path, Vec3::Z, thick, thick, true)
}

fn moved(shape: Shape, by: Vec3) -> Shape {
    shape.into_iter().map(|t| t.map(|p| p + by)).collect()
}

fn turned(shape: Shape, by: Quat) -> Shape {
    shape.into_iter().map(|t| t.map(|p| by * p)).collect()
}

/// Couché : un objet long le long de X.
fn lying(shape: Shape) -> Shape {
    let shape = turned(shape, Quat::from_rotation_z(-PI / 2.0));
    grounded(shape)
}

fn grounded(shape: Shape) -> Shape {
    let low = shape.iter().flatten().map(|p| p.y).fold(f32::MAX, f32::min);
    moved(shape, Vec3::new(0.0, -low, 0.0))
}

fn join(parts: impl IntoIterator<Item = Shape>) -> Shape {
    parts.into_iter().flatten().collect()
}

/// Les trente objets du banc.
#[must_use]
pub fn things() -> Vec<Thing> {
    let mut out = Vec::with_capacity(30);
    let mut add = |name, expected, mass, material, color, triangles: Shape| {
        out.push(Thing {
            name,
            expected,
            mass,
            material,
            color,
            triangles: grounded(triangles),
        });
    };
    let steel = [0.62, 0.64, 0.67];
    let wood = [0.55, 0.36, 0.2];
    add(
        "bouteille d'eau",
        Grip::LargeWrap,
        1.05,
        "hdpe",
        [0.35, 0.6, 0.75],
        lathe(
            &[
                (0.0, 0.0),
                (0.036, 0.0),
                (0.036, 0.19),
                (0.014, 0.235),
                (0.014, 0.26),
                (0.0, 0.26),
            ],
            32,
        ),
    );
    add(
        "verre",
        Grip::LargeWrap,
        0.45,
        "glass",
        [0.7, 0.8, 0.82],
        cup(0.030, 0.036, 0.13, 0.003),
    );
    add(
        "poignée",
        Grip::MediumWrap,
        0.6,
        "aluminium_alloy",
        steel,
        lying(cylinder(0.018, 0.30)),
    );
    add(
        "tournevis",
        Grip::SmallWrap,
        0.12,
        "hdpe",
        [0.75, 0.2, 0.12],
        lying(lathe(
            &[
                (0.0, 0.0),
                (0.0125, 0.0),
                (0.0125, 0.10),
                (0.003, 0.105),
                (0.003, 0.2),
                (0.0, 0.2),
            ],
            20,
        )),
    );
    add(
        "balle de tennis",
        Grip::PowerSphere,
        0.058,
        "rubber",
        [0.75, 0.85, 0.2],
        ball(0.0335),
    );
    add(
        "couvercle de bocal",
        Grip::PowerDisk,
        0.06,
        "steel",
        [0.8, 0.65, 0.2],
        cylinder(0.043, 0.02),
    );
    add(
        "marteau",
        Grip::Hammer,
        0.55,
        "wood_oak_white_white",
        wood,
        join([
            lying(moved(cylinder(0.014, 0.30), Vec3::ZERO)),
            moved(slab(0.028, 0.028, 0.11), Vec3::new(0.30, 0.0, 0.0)),
        ]),
    );
    add(
        "valise",
        Grip::Hook,
        9.0,
        "hdpe",
        [0.2, 0.25, 0.35],
        join([
            slab(0.45, 0.34, 0.16),
            sweep(
                &[
                    Vec3::new(-0.075, 0.33, 0.0),
                    Vec3::new(-0.07, 0.375, 0.0),
                    Vec3::new(-0.05, 0.39, 0.0),
                    Vec3::new(0.05, 0.39, 0.0),
                    Vec3::new(0.07, 0.375, 0.0),
                    Vec3::new(0.075, 0.33, 0.0),
                ],
                Vec3::Z,
                0.012,
                0.009,
                false,
            ),
        ]),
    );
    add(
        "plateau",
        Grip::Tray,
        0.7,
        "wood_oak_white_white",
        wood,
        slab(0.40, 0.014, 0.28),
    );
    add(
        "couteau de cuisine",
        Grip::IndexAlong,
        0.16,
        "steel",
        steel,
        join([
            slab(0.12, 0.024, 0.017),
            cuboid(Vec3::new(0.059, 0.0, -0.001), Vec3::new(0.24, 0.026, 0.001)),
        ]),
    );
    add(
        "tube court",
        Grip::Ring,
        0.05,
        "hdpe",
        [0.9, 0.5, 0.2],
        cylinder(0.023, 0.028),
    );
    add(
        "balle de ping-pong",
        Grip::ThreeFingerSphere,
        0.0027,
        "hdpe",
        [0.95, 0.95, 0.9],
        ball(0.020),
    );
    add(
        "abricot",
        Grip::FourFingerSphere,
        0.05,
        "rubber",
        [0.95, 0.6, 0.2],
        ball(0.0265),
    );
    add(
        "assiette",
        Grip::PlateEdge,
        0.55,
        "glass",
        [0.92, 0.92, 0.9],
        lathe(
            &[
                (0.0, 0.0),
                (0.075, 0.0),
                (0.13, 0.02),
                (0.129, 0.025),
                (0.073, 0.006),
                (0.0, 0.006),
            ],
            40,
        ),
    );
    add(
        "ciseaux",
        Grip::Scissors,
        0.09,
        "steel",
        steel,
        turned(
            join([
                ring(Vec3::new(0.0, 0.028, 0.0), 0.0185, 0.004),
                ring(Vec3::new(0.0, -0.028, 0.0), 0.0185, 0.004),
                sweep(
                    &[
                        Vec3::new(0.015, 0.018, 0.0),
                        Vec3::new(0.06, 0.0, 0.0),
                        Vec3::new(0.16, -0.004, 0.0),
                    ],
                    Vec3::Z,
                    0.0015,
                    0.005,
                    false,
                ),
                sweep(
                    &[
                        Vec3::new(0.015, -0.018, 0.0),
                        Vec3::new(0.06, 0.0, 0.0),
                        Vec3::new(0.16, 0.004, 0.0),
                    ],
                    Vec3::Z,
                    0.0015,
                    0.005,
                    false,
                ),
            ]),
            Quat::from_rotation_x(PI / 2.0),
        ),
    );
    add(
        "cigarette",
        Grip::BetweenFingers,
        0.001,
        "paper",
        [0.95, 0.93, 0.88],
        lying(cylinder(0.004, 0.084)),
    );
    add(
        "clé",
        Grip::Key,
        0.012,
        "steel",
        [0.8, 0.68, 0.3],
        join([
            lathe(
                &[(0.0, 0.0), (0.012, 0.0), (0.012, 0.0022), (0.0, 0.0022)],
                24,
            ),
            cuboid(
                Vec3::new(0.010, 0.0, -0.0035),
                Vec3::new(0.042, 0.0022, 0.0035),
            ),
        ]),
    );
    add(
        "carte bancaire",
        Grip::Key,
        0.005,
        "hdpe",
        [0.15, 0.3, 0.6],
        slab(0.0856, 0.0008, 0.054),
    );
    add(
        "baguettes",
        Grip::Chopsticks,
        0.02,
        "wood_oak_white_white",
        wood,
        lying(lathe(
            &[(0.0, 0.0), (0.0025, 0.0), (0.005, 0.23), (0.0, 0.23)],
            12,
        )),
    );
    let handled = |body: Shape, at: Vec3, rx: f32, ry: f32, a: f32, b: f32| {
        join([
            body,
            sweep(
                &arc(at, rx, ry, -PI / 2.0 - 0.25, PI / 2.0 + 0.25, 16),
                Vec3::Z,
                b,
                a,
                false,
            ),
        ])
    };
    add(
        "tasse à thé",
        Grip::LateralTripod,
        0.28,
        "glass",
        [0.9, 0.88, 0.95],
        handled(
            cup(0.024, 0.042, 0.058, 0.003),
            Vec3::new(0.036, 0.033, 0.0),
            0.026,
            0.018,
            0.0025,
            0.004,
        ),
    );
    add(
        "mug",
        Grip::SmallWrap,
        0.6,
        "glass",
        [0.75, 0.3, 0.25],
        handled(
            cup(0.040, 0.041, 0.098, 0.004),
            Vec3::new(0.039, 0.05, 0.0),
            0.040,
            0.038,
            0.005,
            0.0075,
        ),
    );
    add(
        "perle",
        Grip::Pinch,
        0.0006,
        "glass",
        [0.9, 0.3, 0.5],
        ball(0.004),
    );
    add(
        "dé à jouer",
        Grip::Tripod,
        0.005,
        "hdpe",
        [0.93, 0.9, 0.85],
        slab(0.018, 0.018, 0.018),
    );
    add(
        "gros dé",
        Grip::Quadpod,
        0.03,
        "wood_oak_white_white",
        wood,
        slab(0.032, 0.032, 0.032),
    );
    add(
        "flûte",
        Grip::Fingertips,
        0.12,
        "wood_oak_white_white",
        wood,
        lying(cylinder(0.0095, 0.33)),
    );
    add(
        "bol",
        Grip::PrecisionDisk,
        0.2,
        "wood_oak_white_white",
        wood,
        cup(0.030, 0.048, 0.045, 0.003),
    );
    add(
        "stylo",
        Grip::Pen,
        0.011,
        "hdpe",
        [0.1, 0.2, 0.6],
        lying(lathe(
            &[
                (0.0, 0.0),
                (0.001, 0.0),
                (0.0045, 0.018),
                (0.0045, 0.14),
                (0.0, 0.14),
            ],
            16,
        )),
    );
    add(
        "livre",
        Grip::Flat,
        0.35,
        "paper",
        [0.5, 0.15, 0.15],
        slab(0.13, 0.022, 0.20),
    );
    add(
        "feuille",
        Grip::Flat,
        0.005,
        "paper",
        [0.97, 0.97, 0.95],
        slab(0.21, 0.0002, 0.297),
    );
    add(
        "seau",
        Grip::Hook,
        6.0,
        "steel",
        steel,
        join([
            cup(0.09, 0.13, 0.22, 0.003),
            sweep(
                &arc(Vec3::new(0.0, 0.21, 0.0), 0.128, 0.13, 0.0, PI, 24),
                Vec3::Z,
                0.005,
                0.005,
                false,
            ),
        ]),
    );
    out
}
