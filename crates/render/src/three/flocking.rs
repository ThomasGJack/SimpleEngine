//! Oiseaux en vol et poissons des nuées et des bancs (phase 199) : peu de triangles, et une pose
//! par numéro (`@etourneau0` à `@etourneau7`). Battre des ailes, c'est changer de numéro : aucun
//! os à calculer pour cinq mille oiseaux.

use std::f32::consts::TAU;

use glam::Vec3;

use super::{MaterialData, MeshData, ModelData, Vertex3d};

/// Poses d'un battement complet.
pub const FLOCK_POSES: usize = 8;

/// Mesures d'un oiseau (m) : envergure, longueur, épaisseur, largeur d'aile, cou.
struct Bird {
    span: f32,
    length: f32,
    girth: f32,
    chord: f32,
    neck: f32,
    /// Débattement de l'aile (rad).
    beat: f32,
    back: [f32; 3],
    belly: [f32; 3],
}

const STARLING: Bird = Bird {
    span: 0.38,
    length: 0.21,
    girth: 0.065,
    chord: 0.075,
    neck: 0.02,
    beat: 0.95,
    back: [0.022, 0.024, 0.030],
    belly: [0.045, 0.045, 0.05],
};
const GULL: Bird = Bird {
    span: 1.05,
    length: 0.40,
    girth: 0.12,
    chord: 0.14,
    neck: 0.05,
    beat: 0.6,
    back: [0.42, 0.45, 0.48],
    belly: [0.86, 0.86, 0.84],
};
const GOOSE: Bird = Bird {
    span: 1.6,
    length: 0.82,
    girth: 0.24,
    chord: 0.30,
    neck: 0.24,
    beat: 0.65,
    back: [0.24, 0.20, 0.16],
    belly: [0.55, 0.52, 0.47],
};
const FALCON: Bird = Bird {
    span: 1.05,
    length: 0.45,
    girth: 0.14,
    chord: 0.19,
    neck: 0.03,
    beat: 0.45,
    back: [0.10, 0.11, 0.14],
    belly: [0.60, 0.52, 0.42],
};

/// `true` si le modèle `name` est celui d'une nuée ou d'un banc.
pub(super) fn is_swarm(name: &str) -> bool {
    let kind = name.trim_end_matches(|c: char| c.is_ascii_digit());
    [
        "@etourneau",
        "@mouette",
        "@oie_vol",
        "@faucon",
        "@sardine",
        "@thon",
    ]
    .contains(&kind)
}

/// Modèle nommé `name`, s'il est ici.
pub(super) fn flocking(name: &str) -> Option<ModelData> {
    let pose = name.chars().last()?.to_digit(10)? as usize;
    let kind = &name[..name.len() - 1];
    if pose >= FLOCK_POSES {
        return None;
    }
    let phase = pose as f32 / FLOCK_POSES as f32 * TAU;
    Some(match kind {
        "@etourneau" => bird(name, &STARLING, phase),
        "@mouette" => bird(name, &GULL, phase),
        "@oie_vol" => bird(name, &GOOSE, phase),
        "@faucon" => bird(name, &FALCON, phase),
        "@sardine" => fish(name, 0.18, [0.10, 0.16, 0.22], phase),
        "@thon" => fish(name, 1.5, [0.05, 0.08, 0.14], phase),
        _ => return None,
    })
}

/// Volume autour d'une suite d'anneaux : centre, demi-largeur, demi-hauteur.
fn body(rings: &[(Vec3, f32, f32)], sides: u32) -> MeshData {
    let mut m = MeshData::empty("corps", 0);
    for (i, (at, rx, ry)) in rings.iter().enumerate() {
        let before = rings[i.saturating_sub(1)];
        let after = rings[(i + 1).min(rings.len() - 1)];
        let along = (after.0 - before.0).normalize_or(Vec3::Z);
        let slope = (before.1 - after.1) / (after.0 - before.0).length().max(1e-4);
        for k in 0..sides {
            let (sin, cos) = (k as f32 / sides as f32 * TAU).sin_cos();
            m.vertices.push(Vertex3d {
                position: (*at + Vec3::new(cos * rx, sin * ry, 0.0)).to_array(),
                normal: (Vec3::new(cos, sin, 0.0) + along * slope)
                    .normalize_or(Vec3::Y)
                    .to_array(),
                uv: [k as f32 / sides as f32, i as f32 / rings.len() as f32],
            });
        }
    }
    for i in 0..rings.len() as u32 - 1 {
        for k in 0..sides {
            let (a, b) = (i * sides + k, i * sides + (k + 1) % sides);
            m.indices.extend([a, b, a + sides, a + sides, b, b + sides]);
        }
    }
    m
}

/// Surface mince vue des deux côtés : suite de paires (bord d'attaque, bord de fuite).
fn sheet(m: &mut MeshData, pairs: &[(Vec3, Vec3)]) {
    for flip in [false, true] {
        let start = m.vertices.len() as u32;
        for (i, (a, b)) in pairs.iter().enumerate() {
            let next = pairs[(i + 1).min(pairs.len() - 1)];
            let last = pairs[i.saturating_sub(1)];
            let normal = (next.0 - last.0).cross(*b - *a).normalize_or(Vec3::Y);
            let normal = if flip { -normal } else { normal };
            for (p, u) in [(a, 0.0), (b, 1.0)] {
                m.vertices.push(Vertex3d {
                    position: p.to_array(),
                    normal: normal.to_array(),
                    uv: [u, i as f32 / pairs.len() as f32],
                });
            }
        }
        for i in 0..pairs.len() as u32 - 1 {
            let a = start + 2 * i;
            m.indices.extend(if flip {
                [a, a + 1, a + 2, a + 2, a + 1, a + 3]
            } else {
                [a, a + 2, a + 1, a + 2, a + 3, a + 1]
            });
        }
    }
}

fn finish(name: &str, parts: Vec<(MeshData, &str, [f32; 3], f32)>) -> ModelData {
    ModelData {
        notes: Vec::new(),
        origin: name.to_owned(),
        materials: (parts.iter())
            .map(|(_, label, [r, g, b], roughness)| MaterialData {
                name: (*label).to_owned(),
                base_color: [*r, *g, *b, 1.0],
                roughness: *roughness,
                ..MaterialData::default()
            })
            .collect(),
        meshes: (parts.into_iter().enumerate())
            .map(|(i, (mut mesh, ..))| {
                mesh.material = i;
                mesh
            })
            .collect(),
        lods: Vec::new(),
        images: Vec::new(),
        skeleton: super::Skeleton::default(),
    }
}

fn bird(name: &str, b: &Bird, phase: f32) -> ModelData {
    let (l, r) = (b.length, b.girth / 2.0);
    let at = |z: f32, y: f32| Vec3::new(0.0, y, z);
    // Le corps monte quand les ailes poussent.
    let lift = -0.10 * b.girth * phase.sin();
    let head = -0.42 * l - b.neck;
    let trunk = body(
        &[
            (at(head - 0.10 * l, lift), r * 0.10, r * 0.10),
            (at(head, lift + r * 0.1), r * 0.55, r * 0.55),
            (at(-0.36 * l, lift), r * 0.55, r * 0.58),
            (at(-0.16 * l, lift), r, r),
            (at(0.14 * l, lift), r * 0.85, r * 0.8),
            (at(0.42 * l, lift + r * 0.2), r * 0.25, r * 0.2),
        ],
        6,
    );
    let mut wings = MeshData::empty("ailes", 0);
    let half = b.span / 2.0;
    // Le bout de l'aile suit l'épaule avec un quart de temps de retard, et se replie en montant.
    let (inner, outer) = (b.beat * phase.sin(), b.beat * (phase - 0.9).sin() * 1.15);
    let fold = 1.0 - 0.22 * (phase - 0.3).cos().max(0.0);
    for s in [-1.0f32, 1.0] {
        let root = Vec3::new(s * r * 0.7, lift + r * 0.45, -0.20 * l);
        let step = |angle: f32, far: f32| Vec3::new(s * angle.cos(), angle.sin(), 0.0) * far;
        let wrist = root + step(inner, half * 0.45 * fold) + Vec3::Z * (-0.12 * b.chord);
        let tip = wrist + step(outer, half * 0.55 * fold) + Vec3::Z * (0.75 * b.chord);
        let back = Vec3::Z * b.chord;
        let pairs = [
            (root, root + back * 1.05),
            (wrist, wrist + back * 1.0),
            (wrist.lerp(tip, 0.55), wrist.lerp(tip, 0.55) + back * 0.62),
            (tip, tip + back * 0.10),
        ];
        sheet(&mut wings, &pairs);
    }
    let tail = |x: f32, z: f32| Vec3::new(x, lift + r * 0.2, z);
    sheet(
        &mut wings,
        &[
            (tail(-0.10 * l, 0.62 * l), tail(-r * 0.4, 0.34 * l)),
            (tail(0.10 * l, 0.62 * l), tail(r * 0.4, 0.34 * l)),
        ],
    );
    finish(
        name,
        vec![
            (trunk, "corps", b.belly, 0.7),
            (wings, "ailes", b.back, 0.6),
        ],
    )
}

fn fish(name: &str, long: f32, back: [f32; 3], phase: f32) -> ModelData {
    // Une onde part de la tête et grandit jusqu'à la queue.
    let bend = |z: f32| {
        let t = z / long + 0.5;
        0.09 * long * t * t * (phase - 2.6 * t).sin()
    };
    let at = |t: f32| {
        let z = (t - 0.5) * long;
        Vec3::new(bend(z), 0.0, z)
    };
    let ring = |t: f32, w: f32| (at(t), 0.055 * long * w, 0.11 * long * w);
    let trunk = body(
        &[
            ring(0.0, 0.15),
            ring(0.14, 0.75),
            ring(0.38, 1.0),
            ring(0.62, 0.72),
            ring(0.86, 0.2),
        ],
        6,
    );
    let mut fins = MeshData::empty("nageoires", 0);
    let up = Vec3::Y * long;
    sheet(
        &mut fins,
        &[
            (at(0.96) + up * 0.11, at(1.02) + up * 0.12),
            (at(0.84), at(0.93)),
            (at(0.96) - up * 0.11, at(1.02) - up * 0.12),
        ],
    );
    sheet(
        &mut fins,
        &[
            (at(0.40) + up * 0.09, at(0.58) + up * 0.07),
            (at(0.47) + up * 0.16, at(0.60) + up * 0.11),
        ],
    );
    let mut made = finish(
        name,
        vec![
            (trunk, "écailles", [0.52, 0.56, 0.60], 0.28),
            (fins, "nageoires", back, 0.5),
        ],
    );
    made.materials[0].metallic = 0.55;
    made
}
