//! Plantes et animaux intégrés (phase 162), faits de formes simples : `@ble`, `@pommier`,
//! `@cerf`… Les matériaux « feuilles », « fleurs » et « fruits » des plantes sont reconnus par
//! le rendu massif, qui les fait pousser, jaunir et tomber avec la saison.

use std::f32::consts::{PI, TAU};

use glam::{Quat, Vec3};
use se_anim::beast::{BeastBones, BeastPart, BeastShape};

use super::maille::{TreeSettings, tree_mesh};
use super::simplify::LodLevel;
use super::{MaterialData, MeshData, ModelData, SkinVertex, Vertex3d};

/// Nom, libellé et rangement des plantes et des animaux.
pub const WILDLIFE: [(&str, &str, &str); 18] = [
    ("@bouleau", "Bouleau", "nature"),
    ("@pommier", "Pommier", "nature"),
    ("@palmier", "Palmier", "nature"),
    ("@buisson", "Buisson", "nature"),
    ("@ble", "Blé", "nature"),
    ("@mais", "Maïs", "nature"),
    ("@tournesol", "Tournesol", "nature"),
    ("@legume", "Plant potager", "nature"),
    ("@fleur", "Coquelicot", "nature"),
    ("@herbe", "Herbe haute", "nature"),
    ("@feuilles_mortes", "Feuilles mortes", "nature"),
    ("@cerf", "Cerf", "animaux"),
    ("@mouton", "Mouton", "animaux"),
    ("@vache", "Vache", "animaux"),
    ("@cheval", "Cheval", "animaux"),
    ("@lapin", "Lapin", "animaux"),
    ("@loup", "Loup", "animaux"),
    ("@oie", "Oie sauvage", "animaux"),
];

/// Modèle nommé `name`, s'il est ici.
pub(super) fn wildlife(name: &str) -> Option<ModelData> {
    Some(match name {
        "@bouleau" => birch(),
        "@pommier" => apple_tree(),
        "@palmier" => palm(),
        "@buisson" => bush(),
        "@ble" => wheat(),
        "@mais" => corn(),
        "@tournesol" => sunflower(),
        "@legume" => vegetable(),
        "@fleur" => poppy(),
        "@herbe" => tall_grass(),
        "@feuilles_mortes" => dead_leaves(),
        "@oie" => goose(),
        _ => return BeastShape::of(name).map(|shape| beast(name, shape)),
    })
}

/// Hasard reproductible.
struct Dice(u32);

impl Dice {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(747_796_405).wrapping_add(2_891_336_453);
        let x = ((self.0 >> ((self.0 >> 28) + 4)) ^ self.0).wrapping_mul(277_803_737);
        ((x >> 22) ^ x) as f32 / u32::MAX as f32
    }
    fn range(&mut self, low: f32, high: f32) -> f32 {
        low + (high - low) * self.next()
    }
}

/// Assemble des maillages et leurs matériaux (nom, couleur).
fn model(origin: &str, parts: Vec<(MeshData, &str, [f32; 3])>) -> ModelData {
    let parts: Vec<_> = parts
        .into_iter()
        .filter(|(m, ..)| !m.indices.is_empty())
        .collect();
    ModelData {
        notes: Vec::new(),
        lods: Vec::new(),
        origin: origin.to_owned(),
        materials: parts
            .iter()
            .map(|(_, name, c)| MaterialData {
                name: (*name).to_owned(),
                base_color: [c[0], c[1], c[2], 1.0],
                roughness: 0.85,
                ..MaterialData::default()
            })
            .collect(),
        meshes: parts
            .into_iter()
            .enumerate()
            .map(|(i, (mut mesh, ..))| {
                mesh.material = i;
                mesh
            })
            .collect(),
        images: Vec::new(),
        skeleton: super::Skeleton::default(),
    }
}

fn mesh(name: &str) -> MeshData {
    MeshData::empty(name, 0)
}

/// Lame visible des deux côtés : suite de points de l'axe et demi-largeurs.
fn blade(mesh: &mut MeshData, spine: &[(Vec3, f32)], side: Vec3) {
    for flip in [1.0f32, -1.0] {
        let start = mesh.vertices.len() as u32;
        for (i, (p, w)) in spine.iter().enumerate() {
            let ahead = spine[(i + 1).min(spine.len() - 1)].0 - spine[i.saturating_sub(1)].0;
            // Un peu vers le ciel : une feuille mince reçoit la lumière des deux côtés.
            let normal = (side.cross(ahead).normalize_or(Vec3::Y) * flip + Vec3::Y * 0.6)
                .normalize_or(Vec3::Y);
            for s in [-1.0f32, 1.0] {
                mesh.vertices.push(Vertex3d {
                    position: (*p + side * *w * s).to_array(),
                    normal: normal.to_array(),
                    uv: [s * 0.5 + 0.5, i as f32 / spine.len() as f32],
                });
            }
        }
        for i in 0..spine.len() as u32 - 1 {
            let a = start + i * 2;
            if flip > 0.0 {
                mesh.indices.extend([a, a + 1, a + 2, a + 2, a + 1, a + 3]);
            } else {
                mesh.indices.extend([a, a + 2, a + 1, a + 2, a + 3, a + 1]);
            }
        }
    }
}

/// Feuille arquée partant de `from` dans la direction `angle`.
fn leaf(m: &mut MeshData, from: Vec3, angle: f32, (length, width): (f32, f32), rise: f32) {
    let out = Vec3::new(angle.cos(), 0.0, angle.sin());
    let side = Vec3::new(-angle.sin(), 0.0, angle.cos());
    let spine: Vec<(Vec3, f32)> = [(0.0, 0.25), (0.35, 1.0), (0.7, 0.75), (1.0, 0.05)]
        .iter()
        .map(|&(t, w)| {
            let up = rise * t - (rise + 0.35) * t * t * 0.9;
            (
                from + out * length * t * 0.9 + Vec3::Y * length * up,
                width * w * 0.5,
            )
        })
        .collect();
    blade(m, &spine, side);
}

/// Tige droite, un peu penchée, à trois côtés.
pub(super) fn stem(m: &mut MeshData, from: Vec3, to: Vec3, r0: f32, r1: f32, sides: u32) {
    let axis = (to - from).normalize_or(Vec3::Y);
    let u = axis.any_orthonormal_vector();
    let start = m.vertices.len() as u32;
    for k in 0..sides {
        let dir = Quat::from_axis_angle(axis, k as f32 / sides as f32 * TAU) * u;
        for (p, r) in [(from, r0), (to, r1)] {
            m.vertices.push(Vertex3d {
                position: (p + dir * r).to_array(),
                normal: dir.to_array(),
                uv: [0.0, 0.0],
            });
        }
    }
    for k in 0..sides {
        let (a, b) = (start + k * 2, start + (k + 1) % sides * 2);
        m.indices.extend([a, b, a + 1, a + 1, b, b + 1]);
    }
}

fn wheat() -> ModelData {
    let (mut leaves, mut ears) = (mesh("tiges"), mesh("épis"));
    let mut dice = Dice(3);
    for i in 0..11 {
        let angle = i as f32 * 2.4;
        let foot = Vec3::new(angle.cos(), 0.0, angle.sin()) * dice.range(0.02, 0.15);
        let lean = Vec3::new(dice.range(-0.08, 0.08), 0.0, dice.range(-0.08, 0.08));
        let top = foot + lean + Vec3::Y * dice.range(0.68, 0.8);
        let side = Vec3::new(-angle.sin(), 0.0, angle.cos());
        blade(&mut leaves, &[(foot, 0.006), (top, 0.004)], side);
        leaf(
            &mut leaves,
            foot.lerp(top, 0.45),
            dice.range(0.0, TAU),
            (0.28, 0.02),
            0.9,
        );
        ears.add_blob(
            top + Vec3::Y * 0.045 + lean * 0.3,
            Vec3::new(0.014, 0.055, 0.014),
            0,
        );
    }
    model(
        "@ble",
        vec![
            (leaves, "feuilles", [0.13, 0.27, 0.05]),
            (ears, "grains", [0.66, 0.46, 0.14]),
        ],
    )
}

fn corn() -> ModelData {
    let (mut leaves, mut cobs, mut tassel) = (mesh("tige"), mesh("épis"), mesh("fleur mâle"));
    let mut dice = Dice(8);
    stem(&mut leaves, Vec3::ZERO, Vec3::Y * 2.0, 0.02, 0.01, 5);
    for i in 0..10 {
        let h = 0.25 + i as f32 * 0.17;
        leaf(
            &mut leaves,
            Vec3::Y * h,
            i as f32 * PI + dice.range(-0.4, 0.4),
            (0.75 - (h - 1.0).abs() * 0.25, 0.09),
            1.2,
        );
    }
    for (h, a) in [(0.95, 0.4f32), (1.15, 3.4)] {
        cobs.add_blob(
            Vec3::new(a.cos() * 0.06, h, a.sin() * 0.06),
            Vec3::new(0.035, 0.12, 0.035),
            1,
        );
    }
    for i in 0..6 {
        let a = i as f32 * 1.05;
        let tip = Vec3::new(a.cos() * 0.09, 2.2, a.sin() * 0.09);
        stem(&mut tassel, Vec3::Y * 2.0, tip, 0.006, 0.004, 3);
    }
    model(
        "@mais",
        vec![
            (leaves, "feuilles", [0.10, 0.27, 0.05]),
            (cobs, "grains", [0.80, 0.55, 0.08]),
            (tassel, "fleurs", [0.60, 0.50, 0.20]),
        ],
    )
}

fn sunflower() -> ModelData {
    let (mut leaves, mut petals, mut seeds) = (mesh("tige"), mesh("pétales"), mesh("cœur"));
    stem(&mut leaves, Vec3::ZERO, Vec3::Y * 1.62, 0.018, 0.012, 5);
    for i in 0..8 {
        leaf(
            &mut leaves,
            Vec3::Y * (0.4 + i as f32 * 0.14),
            i as f32 * 2.4,
            (0.34, 0.2),
            0.7,
        );
    }
    let (center, face) = (
        Vec3::new(0.0, 1.66, 0.04),
        Vec3::new(0.0, 0.35, 1.0).normalize(),
    );
    let (u, v) = (Vec3::X, face.cross(Vec3::X));
    for i in 0..18 {
        let a = i as f32 / 18.0 * TAU;
        let out = u * a.cos() + v * a.sin();
        let side = (v * a.cos() - u * a.sin()).normalize();
        blade(
            &mut petals,
            &[
                (center + out * 0.07, 0.015),
                (center + out * 0.13 + face * 0.01, 0.024),
                (center + out * 0.19, 0.003),
            ],
            side,
        );
    }
    seeds.add_blob(center, Vec3::new(0.085, 0.085, 0.03), 1);
    model(
        "@tournesol",
        vec![
            (leaves, "feuilles", [0.11, 0.27, 0.05]),
            (petals, "fleurs", [0.90, 0.52, 0.02]),
            (seeds, "fruits", [0.10, 0.055, 0.02]),
        ],
    )
}

fn vegetable() -> ModelData {
    let (mut leaves, mut flowers, mut fruit) = (mesh("feuillage"), mesh("fleurs"), mesh("fruits"));
    let mut dice = Dice(5);
    for i in 0..26 {
        let a = i as f32 * 2.4;
        let h = dice.range(0.04, 0.36);
        let from = Vec3::new(a.cos(), 0.0, a.sin()) * dice.range(0.0, 0.06) + Vec3::Y * h;
        leaf(&mut leaves, from, a, (dice.range(0.16, 0.26), 0.11), 0.9);
    }
    for i in 0..7 {
        let a = i as f32 * 2.1 + 0.5;
        let r = dice.range(0.05, 0.14);
        let at = Vec3::new(a.cos() * r, dice.range(0.40, 0.47), a.sin() * r);
        flowers.add_blob(at, Vec3::new(0.02, 0.012, 0.02), 0);
        let low = Vec3::new(
            a.cos() * (r + 0.08),
            dice.range(0.14, 0.32),
            a.sin() * (r + 0.08),
        );
        fruit.add_blob(low, Vec3::splat(0.032), 1);
    }
    model(
        "@legume",
        vec![
            (leaves, "feuilles", [0.08, 0.24, 0.05]),
            (flowers, "fleurs", [0.85, 0.80, 0.55]),
            (fruit, "fruits", [0.62, 0.05, 0.02]),
        ],
    )
}

fn poppy() -> ModelData {
    let (mut leaves, mut petals) = (mesh("feuillage"), mesh("pétales"));
    let mut dice = Dice(12);
    for i in 0..5 {
        let a = i as f32 * 2.4;
        let foot = Vec3::new(a.cos(), 0.0, a.sin()) * 0.07;
        let top = foot * 1.6 + Vec3::Y * dice.range(0.3, 0.42);
        stem(&mut leaves, foot, top, 0.004, 0.003, 3);
        for k in 0..3 {
            leaf(
                &mut leaves,
                foot + Vec3::Y * 0.03,
                a + k as f32 * 2.1,
                (0.14, 0.03),
                1.0,
            );
        }
        for k in 0..5 {
            let b = k as f32 / 5.0 * TAU + a;
            let out = Vec3::new(b.cos(), 0.0, b.sin());
            let side = Vec3::new(-b.sin(), 0.0, b.cos());
            blade(
                &mut petals,
                &[
                    (top, 0.006),
                    (top + out * 0.025 + Vec3::Y * 0.014, 0.024),
                    (top + out * 0.045 + Vec3::Y * 0.026, 0.018),
                ],
                side,
            );
        }
    }
    model(
        "@fleur",
        vec![
            (leaves, "feuilles", [0.12, 0.26, 0.07]),
            (petals, "fleurs", [0.72, 0.03, 0.015]),
        ],
    )
}

fn tall_grass() -> ModelData {
    let (mut leaves, mut seeds) = (mesh("brins"), mesh("graines"));
    let mut dice = Dice(21);
    for i in 0..26 {
        let a = i as f32 * 2.4;
        let foot = Vec3::new(a.cos(), 0.0, a.sin()) * dice.range(0.0, 0.16);
        let out = Vec3::new(a.cos(), 0.0, a.sin()) * dice.range(0.03, 0.2);
        let h = dice.range(0.28, 0.55);
        let side = Vec3::new(-a.sin(), 0.0, a.cos());
        blade(
            &mut leaves,
            &[
                (foot, 0.007),
                (foot + out * 0.35 + Vec3::Y * h * 0.6, 0.006),
                (foot + out + Vec3::Y * h, 0.001),
            ],
            side,
        );
        if i % 4 == 0 {
            seeds.add_blob(
                foot + out * 0.5 + Vec3::Y * 0.55,
                Vec3::new(0.008, 0.04, 0.008),
                0,
            );
        }
    }
    model(
        "@herbe",
        vec![
            (leaves, "feuilles", [0.14, 0.32, 0.06]),
            (seeds, "grains", [0.48, 0.38, 0.18]),
        ],
    )
}

fn dead_leaves() -> ModelData {
    let mut leaves = mesh("feuilles au sol");
    let mut dice = Dice(31);
    for _ in 0..46 {
        let a = dice.range(0.0, TAU);
        let r = dice.next().sqrt() * 0.95;
        let at = Vec3::new(a.cos() * r, dice.range(0.008, 0.03), a.sin() * r);
        let turn = dice.range(0.0, TAU);
        let dir = Vec3::new(turn.cos(), dice.range(-0.12, 0.12), turn.sin());
        let side = Vec3::new(-turn.sin(), dice.range(-0.15, 0.15), turn.cos());
        let size = dice.range(0.05, 0.09);
        blade(
            &mut leaves,
            &[
                (at - dir * size, 0.004),
                (at, size * 0.62),
                (at + dir * size, 0.004),
            ],
            side,
        );
    }
    model(
        "@feuilles_mortes",
        vec![(leaves, "feuilles", [0.42, 0.22, 0.06])],
    )
}

/// Arbre à vraies branches : bois et feuilles séparés, et les extrémités des branches.
fn branches(settings: &TreeSettings) -> (MeshData, MeshData, Vec<Vec3>) {
    let tree = tree_mesh(settings);
    let bark = tree.vertices.first().map(|v| v.color);
    let (mut wood, mut leaves) = (mesh("tronc"), mesh("feuilles"));
    let mut tips = Vec::new();
    for (i, tri) in tree.indices.as_chunks::<3>().0.iter().enumerate() {
        let first = &tree.vertices[tri[0] as usize];
        let target = if Some(first.color) == bark {
            &mut wood
        } else {
            if i % 97 == 0 {
                tips.push(Vec3::from(first.position));
            }
            &mut leaves
        };
        for &i in tri {
            let v = &tree.vertices[i as usize];
            target.indices.push(target.vertices.len() as u32);
            target.vertices.push(Vertex3d {
                position: v.position,
                normal: v.normal,
                uv: [0.0, 0.0],
            });
        }
    }
    (wood, leaves, tips)
}

fn birch() -> ModelData {
    let (wood, leaves, _) = branches(&TreeSettings {
        seed: 7,
        height: 7.5,
        depth: 3,
        leaves_per_tip: 60,
        leaf_size: 0.2,
    });
    model(
        "@bouleau",
        vec![
            (wood, "écorce", [0.62, 0.60, 0.55]),
            (leaves, "feuilles", [0.24, 0.44, 0.10]),
        ],
    )
}

fn apple_tree() -> ModelData {
    let (wood, leaves, tips) = branches(&TreeSettings {
        seed: 4,
        height: 3.4,
        depth: 2,
        leaves_per_tip: 170,
        leaf_size: 0.13,
    });
    let (mut flowers, mut apples) = (mesh("fleurs"), mesh("fruits"));
    let mut dice = Dice(9);
    for (i, tip) in tips.iter().enumerate() {
        for _ in 0..4 {
            let near = *tip
                + Vec3::new(
                    dice.range(-0.3, 0.3),
                    dice.range(-0.2, 0.25),
                    dice.range(-0.3, 0.3),
                );
            flowers.add_blob(near, Vec3::new(0.055, 0.035, 0.055), 0);
        }
        if i % 2 == 0 {
            apples.add_blob(*tip - Vec3::Y * 0.1, Vec3::splat(0.055), 1);
        }
    }
    model(
        "@pommier",
        vec![
            (wood, "écorce", [0.24, 0.17, 0.11]),
            (leaves, "feuilles", [0.14, 0.33, 0.07]),
            (flowers, "fleurs", [0.88, 0.66, 0.70]),
            (apples, "fruits", [0.62, 0.05, 0.03]),
        ],
    )
}

fn palm() -> ModelData {
    let (mut wood, mut leaves, mut nuts) = (mesh("stipe"), mesh("palmes"), mesh("noix"));
    let mut at = Vec3::ZERO;
    for i in 0..8 {
        let next = at + Vec3::new(0.02 * i as f32, 0.8, 0.0);
        stem(
            &mut wood,
            at,
            next,
            0.17 - i as f32 * 0.008,
            0.155 - i as f32 * 0.008,
            8,
        );
        at = next;
    }
    for i in 0..15 {
        let a = i as f32 * 2.4;
        let droop = 0.35 + (i % 3) as f32 * 0.35;
        let out = Vec3::new(a.cos(), 0.0, a.sin());
        let side = Vec3::new(-a.sin(), 0.0, a.cos());
        let spine: Vec<(Vec3, f32)> = (0..7)
            .map(|k| {
                let t = k as f32 / 6.0;
                (
                    at + out * 2.5 * t + Vec3::Y * (1.1 * t * (1.2 - droop) - 1.7 * droop * t * t),
                    0.02 + 0.26 * (t * PI).sin().max(0.05),
                )
            })
            .collect();
        blade(&mut leaves, &spine, side);
    }
    for i in 0..5 {
        let a = i as f32 * 1.3;
        nuts.add_blob(
            at + Vec3::new(a.cos() * 0.2, -0.16, a.sin() * 0.2),
            Vec3::splat(0.11),
            1,
        );
    }
    model(
        "@palmier",
        vec![
            (wood, "écorce", [0.33, 0.25, 0.17]),
            (leaves, "feuilles", [0.10, 0.30, 0.07]),
            (nuts, "fruits", [0.28, 0.16, 0.06]),
        ],
    )
}

fn bush() -> ModelData {
    let (mut wood, mut leaves, mut berries, mut flowers) = (
        mesh("bois"),
        mesh("feuillage"),
        mesh("baies"),
        mesh("fleurs"),
    );
    let mut dice = Dice(17);
    for i in 0..9 {
        let a = i as f32 * 2.4;
        let out = Vec3::new(a.cos(), 0.0, a.sin());
        let tip = out * dice.range(0.3, 0.55) + Vec3::Y * dice.range(0.6, 1.2);
        stem(&mut wood, out * 0.05, tip, 0.018, 0.007, 4);
        for _ in 0..26 {
            let at = (tip * dice.range(0.45, 1.05))
                + Vec3::new(
                    dice.range(-0.2, 0.2),
                    dice.range(-0.14, 0.16),
                    dice.range(-0.2, 0.2),
                );
            let b = dice.range(0.0, TAU);
            leaf(&mut leaves, at, b, (0.13, 0.085), 0.5);
        }
        for k in 0..4 {
            let at = tip * 0.9
                + Vec3::new(
                    dice.range(-0.2, 0.2),
                    dice.range(-0.12, 0.15),
                    dice.range(-0.2, 0.2),
                );
            if k % 2 == 0 {
                berries.add_blob(at, Vec3::splat(0.022), 0);
            }
            flowers.add_blob(at + Vec3::Y * 0.05, Vec3::new(0.03, 0.018, 0.03), 0);
        }
    }
    model(
        "@buisson",
        vec![
            (wood, "bois", [0.20, 0.13, 0.08]),
            (leaves, "feuilles", [0.11, 0.27, 0.06]),
            (berries, "fruits", [0.45, 0.02, 0.05]),
            (flowers, "fleurs", [0.85, 0.82, 0.72]),
        ],
    )
}

/// Volume lisse le long d'un chemin du plan YZ : à chaque point, demi-largeur (X) et
/// demi-hauteur (en travers du chemin).
fn loft(m: &mut MeshData, path: &[(Vec3, f32, f32)], sides: u32) {
    loft_with(m, path, sides, 4);
}

/// [`loft`], avec `steps` anneaux entre deux points de `path`.
fn loft_with(m: &mut MeshData, path: &[(Vec3, f32, f32)], sides: u32, steps: usize) {
    let point = |i: usize| path[i.min(path.len() - 1)];
    // Courbe passant par les points (Catmull-Rom).
    let mut rings = Vec::new();
    for i in 0..path.len() - 1 {
        let (a, b, c, d) = (
            point(i.saturating_sub(1)),
            point(i),
            point(i + 1),
            point(i + 2),
        );
        for k in 0..steps {
            let t = k as f32 / steps as f32;
            let (t2, t3) = (t * t, t * t * t);
            let w = [
                -0.5 * t3 + t2 - 0.5 * t,
                1.5 * t3 - 2.5 * t2 + 1.0,
                -1.5 * t3 + 2.0 * t2 + 0.5 * t,
                0.5 * t3 - 0.5 * t2,
            ];
            let mix = |f: fn(&(Vec3, f32, f32)) -> f32| {
                (w[0] * f(&a) + w[1] * f(&b) + w[2] * f(&c) + w[3] * f(&d)).max(0.001)
            };
            rings.push((
                a.0 * w[0] + b.0 * w[1] + c.0 * w[2] + d.0 * w[3],
                mix(|p| p.1),
                mix(|p| p.2),
            ));
        }
    }
    rings.push(point(path.len() - 1));
    let start = m.vertices.len() as u32;
    let last = rings.len() - 1;
    for (i, (p, rx, ry)) in rings.iter().enumerate() {
        let (before, after) = (rings[i.saturating_sub(1)], rings[(i + 1).min(last)]);
        let along = after.0 - before.0;
        let length = along.length().max(1e-5);
        let axis = along / length;
        let up = axis.cross(Vec3::X).normalize_or(Vec3::Y);
        // Pente du profil : la normale s'incline vers la pointe.
        let slope = (before.1 + before.2 - after.1 - after.2) * 0.5 / length;
        for k in 0..sides {
            let (sin, cos) = (k as f32 / sides as f32 * TAU).sin_cos();
            let out = (Vec3::X * cos / *rx + up * sin / *ry).normalize_or(up);
            m.vertices.push(Vertex3d {
                position: (*p + Vec3::X * cos * *rx + up * sin * *ry).to_array(),
                normal: (out + axis * slope).normalize_or(out).to_array(),
                uv: [k as f32 / sides as f32, i as f32 / last as f32],
            });
        }
    }
    for i in 0..last as u32 {
        for k in 0..sides {
            let (a, b) = (start + i * sides + k, start + i * sides + (k + 1) % sides);
            m.indices.extend([a, b, a + sides, a + sides, b, b + sides]);
        }
    }
    for (ring, flip) in [(0, true), (last as u32, false)] {
        let first = start + ring * sides;
        for k in 1..sides - 1 {
            let (b, c) = (first + k, first + k + 1);
            m.indices
                .extend(if flip { [first, c, b] } else { [first, b, c] });
        }
    }
}

/// Attache aux os les sommets ajoutés depuis le dernier appel.
fn attach(mesh: &mut MeshData, bones: &BeastBones, part: BeastPart) {
    for v in &mesh.vertices[mesh.skin.len()..] {
        let (joints, weights) = bones.weights(part, Vec3::from(v.position));
        mesh.skin.push(SkinVertex { joints, weights });
    }
}

/// Écart de chaque niveau simplifié d'un animal, en part de l'épaisseur de son corps (le test
/// `simpler_beasts_stay_within_their_error` le mesure).
const BEAST_LODS: [f32; 2] = [0.05, 0.13];

/// Un animal et ses niveaux simplifiés : au loin, des facettes plus petites qu'un pixel coûtent
/// cher sans rien montrer.
fn beast(name: &str, shape: BeastShape) -> ModelData {
    let mut made = beast_with(name, shape, 0);
    made.lods = (1..)
        .zip(BEAST_LODS)
        .map(|(level, gap)| LodLevel {
            meshes: beast_with(name, shape, level).meshes,
            error: gap * shape.girth,
        })
        .collect();
    made
}

/// L'animal au niveau `level` : 0 en entier, puis de moins en moins de facettes.
fn beast_with(name: &str, shape: BeastShape, level: u32) -> ModelData {
    let fewer = |sides: u32| (sides / (level + 1)).max(if level == 0 { 3 } else { 4 });
    // Un tour à peu de côtés garde la même section que le tour complet.
    let fuller = |sides: u32| {
        let turn = TAU / fewer(sides) as f32;
        if level == 0 {
            1.0
        } else {
            (turn / turn.sin()).sqrt()
        }
    };
    let loft = |m: &mut MeshData, path: &[(Vec3, f32, f32)], sides: u32| {
        let k = fuller(sides);
        let path: Vec<_> = path.iter().map(|p| (p.0, p.1 * k, p.2 * k)).collect();
        loft_with(m, &path, fewer(sides), 4 >> level);
    };
    let stem = |m: &mut MeshData, from: Vec3, to: Vec3, r0: f32, r1: f32, sides: u32| {
        let k = fuller(sides);
        stem(m, from, to, r0 * k, r1 * k, fewer(sides));
    };
    let bones = BeastBones::new(shape);
    let b = &shape;
    let (mut coat, mut belly, mut dark) = (mesh("robe"), mesh("dessous"), mesh("sabots"));
    let (half, r) = (b.length / 2.0, b.girth / 2.0);
    let back = b.shoulder - r;
    // Corps d'un seul tenant : poitrail, garrot, ventre, croupe.
    let body: Vec<(Vec3, f32, f32)> = [
        (-1.0, 0.30, 0.05),
        (-0.88, 0.70, 0.02),
        (-0.55, 0.96, 0.0),
        (-0.1, 1.0, -0.04),
        (0.35, 0.93, 0.0),
        (0.72, 0.92, 0.04),
        (0.94, 0.66, 0.06),
        (1.03, 0.25, 0.08),
    ]
    .iter()
    .map(|&(z, w, y)| (Vec3::new(0.0, back + y * r, z * half), r * w * 0.86, r * w))
    .collect();
    loft(&mut coat, &body, 16);
    let under: Vec<(Vec3, f32, f32)> = [
        (-0.7, 0.3),
        (-0.4, 0.8),
        (0.1, 0.84),
        (0.5, 0.66),
        (0.75, 0.3),
    ]
    .iter()
    .map(|&(z, w)| {
        let y = back - r * 0.27;
        (Vec3::new(0.0, y, z * half), r * w * 0.88, r * w * 0.93)
    })
    .collect();
    loft(&mut belly, &under, 14);
    attach(&mut coat, &bones, BeastPart::Body);
    attach(&mut belly, &bones, BeastPart::Body);
    // Cou et tête.
    let (from, dir, top) = b.neck_line();
    let throat = b.head * 0.24;
    loft(
        &mut coat,
        &[
            (from - dir * r * 0.4, r * 0.5, r * 0.8),
            (from + dir * b.neck.0 * 0.3, r * 0.42, r * 0.62),
            (
                from + dir * b.neck.0 * 0.7,
                (r * 0.32).max(throat * 0.8),
                (r * 0.42).max(throat),
            ),
            (top, throat * 0.8, throat),
        ],
        12,
    );
    attach(&mut coat, &bones, BeastPart::Neck);
    let snout = Vec3::new(0.0, -0.5, -1.0).normalize();
    let head = |t: f32| top + snout * b.head * t;
    loft(
        &mut coat,
        &[
            (head(-0.28), b.head * 0.08, b.head * 0.1),
            (head(-0.12), b.head * 0.19, b.head * 0.22),
            (head(0.12), b.head * 0.21, b.head * 0.25),
            (head(0.42), b.head * 0.16, b.head * 0.18),
            (head(0.7), b.head * 0.13, b.head * 0.14),
        ],
        12,
    );
    loft(
        &mut dark,
        &[
            (head(0.68), b.head * 0.12, b.head * 0.13),
            (head(0.77), b.head * 0.12, b.head * 0.13),
            (head(0.84), b.head * 0.05, b.head * 0.06),
        ],
        10,
    );
    attach(&mut coat, &bones, BeastPart::Head);
    for (side, s) in [-1.0f32, 1.0].into_iter().enumerate() {
        let root = top + Vec3::new(s * b.head * 0.13, b.head * 0.15, b.head * 0.08);
        dark.add_blob(
            head(0.14) + Vec3::new(s * b.head * 0.185, b.head * 0.09, 0.0),
            Vec3::splat(b.head * 0.045),
            u32::from(level == 0),
        );
        // Oreilles : dressées si le cou l'est, sur le côté sinon.
        let lean = 1.0 - b.neck.1;
        let ear = Vec3::new(s * (0.25 + lean * 0.9), 1.0 - lean * 0.7, 0.12).normalize();
        let wide = b.ears * 0.2;
        blade(
            &mut coat,
            &[
                (root, wide * 0.6),
                (root + ear * b.ears * 0.45, wide),
                (root + ear * b.ears * 0.8, wide * 0.7),
                (root + ear * b.ears, wide * 0.1),
            ],
            ear.cross(Vec3::Z).normalize_or(Vec3::X),
        );
        attach(&mut coat, &bones, BeastPart::Ear(side));
        if b.horns > 0.0 {
            // Un merrain courbe, et des andouillers pour les longs bois.
            let up = |t: f32| {
                root + Vec3::new(
                    s * b.horns * (0.42 * t + 0.1 * (t * PI).sin()),
                    b.horns * t,
                    b.horns * 0.3 * (t * PI).sin(),
                )
            };
            let thick = 0.012 + b.horns * 0.012;
            for k in 0..5 {
                let (t0, t1) = (k as f32 / 5.0, (k + 1) as f32 / 5.0);
                stem(
                    &mut belly,
                    up(t0),
                    up(t1),
                    thick * (1.1 - t0),
                    thick * (1.1 - t1),
                    6,
                );
            }
            if b.horns > 0.4 {
                for t in [0.12, 0.45, 0.75] {
                    let tine = up(t) + Vec3::new(s * 0.03, 0.12, -0.17) * (1.2 - t * 0.5);
                    stem(&mut belly, up(t), tine, thick * 0.7, thick * 0.2, 5);
                }
            }
        }
        attach(&mut dark, &bones, BeastPart::Head);
        attach(&mut belly, &bones, BeastPart::Head);
        // Pattes : épaule ou cuisse, genou ou jarret, canon, sabot.
        for (pair, (z, hind)) in b.pairs().enumerate() {
            let x = s * r * 0.5;
            let at = |y: f32, dz: f32| Vec3::new(x, y, z + dz * b.shoulder);
            let thin = r * 0.13;
            loft(
                &mut coat,
                &[
                    (
                        at(back + r * 0.1, -0.02 * hind),
                        r * 0.3,
                        r * (0.5 + 0.12 * hind),
                    ),
                    (
                        at(back - r * 0.55, -0.03 * hind),
                        r * 0.28,
                        r * (0.38 + 0.1 * hind),
                    ),
                    (at(b.shoulder * 0.34, 0.07 * hind), thin * 1.35, thin * 1.6),
                    (at(b.shoulder * 0.29, 0.07 * hind), thin * 1.15, thin * 1.3),
                    (at(b.shoulder * 0.12, 0.03 * hind), thin * 0.95, thin),
                    (at(b.shoulder * 0.04, 0.02 * hind), thin * 1.1, thin * 1.2),
                ],
                8,
            );
            stem(
                &mut dark,
                at(b.shoulder * 0.045, 0.02 * hind),
                at(0.0, 0.02 * hind - 0.01),
                thin * 1.15,
                thin * 1.5,
                8,
            );
            let part = BeastPart::Leg(2 * pair + side);
            attach(&mut coat, &bones, part);
            attach(&mut dark, &bones, part);
        }
    }
    let rump = Vec3::new(0.0, back + r * 0.62, half * 0.96);
    let fall = Vec3::new(0.0, -0.88, 0.32).normalize();
    let bushy = if b.tail > 0.3 { 0.2 } else { 0.24 };
    loft(
        &mut coat,
        &[
            (rump - fall * 0.02, r * 0.1, r * 0.1),
            (
                rump + fall * b.tail * 0.35,
                r * bushy * 0.6,
                r * bushy * 0.6,
            ),
            (rump + fall * b.tail * 0.8, r * bushy, r * bushy),
            (rump + fall * b.tail, r * 0.04, r * 0.04),
        ],
        8,
    );
    attach(&mut coat, &bones, BeastPart::Tail);
    let mut made = model(
        name,
        vec![
            (coat, "robe", b.coat),
            (belly, "ventre", b.belly),
            (dark, "corne", [0.03, 0.025, 0.02]),
        ],
    );
    made.skeleton = bones.skeleton();
    made
}

fn goose() -> ModelData {
    let (mut grey, mut white, mut orange) = (mesh("plumes"), mesh("ventre"), mesh("bec"));
    let at = |y: f32, z: f32| Vec3::new(0.0, y, z);
    loft(
        &mut grey,
        &[
            (at(0.33, -0.25), 0.03, 0.04),
            (at(0.33, -0.18), 0.09, 0.10),
            (at(0.32, -0.02), 0.13, 0.13),
            (at(0.34, 0.16), 0.10, 0.09),
            (at(0.37, 0.33), 0.03, 0.02),
        ],
        14,
    );
    loft(
        &mut white,
        &[
            (at(0.27, -0.14), 0.04, 0.05),
            (at(0.255, 0.0), 0.10, 0.09),
            (at(0.29, 0.2), 0.07, 0.06),
            (at(0.33, 0.30), 0.02, 0.02),
        ],
        12,
    );
    loft(
        &mut grey,
        &[
            (at(0.34, -0.17), 0.06, 0.08),
            (at(0.46, -0.25), 0.038, 0.045),
            (at(0.60, -0.26), 0.028, 0.03),
            (at(0.68, -0.28), 0.03, 0.035),
            (at(0.695, -0.33), 0.033, 0.036),
            (at(0.685, -0.37), 0.02, 0.022),
        ],
        12,
    );
    loft(
        &mut orange,
        &[
            (at(0.686, -0.36), 0.019, 0.021),
            (at(0.674, -0.41), 0.014, 0.011),
            (at(0.668, -0.43), 0.006, 0.004),
        ],
        8,
    );
    for s in [-1.0f32, 1.0] {
        let side = |y: f32, z: f32, x: f32| Vec3::new(s * x, y, z);
        loft(
            &mut grey,
            &[
                (side(0.35, -0.13, 0.095), 0.012, 0.03),
                (side(0.35, 0.0, 0.12), 0.022, 0.085),
                (side(0.36, 0.17, 0.085), 0.02, 0.06),
                (side(0.375, 0.36, 0.03), 0.006, 0.01),
            ],
            8,
        );
        let foot = Vec3::new(s * 0.05, 0.0, 0.0);
        stem(&mut orange, foot + Vec3::Y * 0.22, foot, 0.012, 0.01, 6);
        orange.add_blob(
            foot + Vec3::new(0.0, 0.008, -0.03),
            Vec3::new(0.03, 0.007, 0.05),
            1,
        );
    }
    model(
        "@oie",
        vec![
            (grey, "plumes", [0.24, 0.20, 0.16]),
            (white, "ventre", [0.60, 0.57, 0.52]),
            (orange, "bec", [0.72, 0.27, 0.05]),
        ],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Distance de `p` au triangle `t`.
    fn gap(p: Vec3, t: [Vec3; 3]) -> f32 {
        let normal = (t[1] - t[0]).cross(t[2] - t[0]).normalize_or_zero();
        let edge = |a: Vec3, b: Vec3| {
            let along = b - a;
            let at = (p - a).dot(along) / along.length_squared().max(1e-12);
            p.distance(a + along * at.clamp(0.0, 1.0))
        };
        let inside = (0..3).all(|i| {
            let (a, b) = (t[i], t[(i + 1) % 3]);
            (b - a).cross(p - a).dot(normal) >= 0.0
        });
        if inside && normal != Vec3::ZERO {
            (p - t[0]).dot(normal).abs()
        } else {
            (0..3)
                .map(|i| edge(t[i], t[(i + 1) % 3]))
                .fold(f32::INFINITY, f32::min)
        }
    }

    #[test]
    fn simpler_beasts_stay_within_their_error() {
        let mut worst = [0.0_f32; BEAST_LODS.len()];
        for name in ["@cerf", "@mouton", "@vache", "@cheval", "@lapin", "@loup"] {
            let model = wildlife(name).unwrap();
            let shape = BeastShape::of(name).unwrap();
            let mut triangles = model.triangle_count();
            for (lod, worst) in model.lods.iter().zip(&mut worst) {
                let count: usize = lod.meshes.iter().map(|m| m.indices.len() / 3).sum();
                assert!(
                    count * 5 < triangles * 3,
                    "{name} : {count} sur {triangles}"
                );
                triangles = count;
                for (full, less) in model.meshes.iter().zip(&lod.meshes) {
                    assert_eq!(full.material, less.material);
                    assert_eq!(less.skin.len(), less.vertices.len());
                    let at = |i: u32| Vec3::from(less.vertices[i as usize].position);
                    let tris: Vec<_> = (less.indices.as_chunks::<3>().0.iter())
                        .map(|t| t.map(at))
                        .collect();
                    for v in &full.vertices {
                        let near = (tris.iter())
                            .map(|t| gap(Vec3::from(v.position), *t))
                            .fold(f32::INFINITY, f32::min);
                        *worst = worst.max(near / shape.girth);
                    }
                }
            }
        }
        for (measured, said) in worst.iter().zip(BEAST_LODS) {
            assert!(*measured <= said && *measured > said * 0.6, "{worst:?}");
        }
    }
}
