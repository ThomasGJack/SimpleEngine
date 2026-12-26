//! La peau d'une créature : un seul maillage souple autour des os, écrit en `.glb` avec son
//! squelette. Les nœuds portent les noms de [`bone_names`], dans l'ordre des corps rigides.

use glam::{Quat, Vec2, Vec3};
use se_gen::{Bone, Material, Mesh, Model, Part, Rng, Skeleton, shapes};

use crate::plan::{CreaturePlan, TOES};
use crate::rig::Limb;

/// Cases au plus de la grille où la peau est taillée.
const CELLS: f32 = 1_600_000.0;

/// Morceau de chair : un cône arrondi, éventuellement aplati, tenu par un os.
struct Lump {
    bone: u16,
    from: Vec3,
    to: Vec3,
    radius: [f32; 2],
    /// Aplatit ou élargit selon chaque axe.
    stretch: Vec3,
}

impl Lump {
    fn new(bone: usize, from: Vec3, to: Vec3, radius: [f32; 2]) -> Self {
        Self {
            bone: bone as u16,
            from,
            to,
            radius,
            stretch: Vec3::ONE,
        }
    }

    /// Distance signée approchée (m).
    fn distance(&self, p: Vec3) -> f32 {
        let (a, b) = (self.from, self.to);
        let line = b - a;
        let q = (p - a) / self.stretch;
        let axis = line / self.stretch;
        let t = (q.dot(axis) / axis.length_squared().max(1e-9)).clamp(0.0, 1.0);
        let least = self.stretch.min_element();
        (q.distance(axis * t) - self.radius[0] - (self.radius[1] - self.radius[0]) * t) * least
    }

    fn bounds(&self) -> (Vec3, Vec3) {
        let r = self.radius[0].max(self.radius[1]) * self.stretch;
        (self.from.min(self.to) - r, self.from.max(self.to) + r)
    }
}

/// Noms des os, dans l'ordre des corps rigides de [`crate::Rig::bodies`].
#[must_use]
pub fn bone_names(plan: &CreaturePlan) -> Vec<String> {
    let mut out = vec!["tronc".to_owned()];
    for (i, leg) in plan.legs.iter().enumerate() {
        let n = i + 1;
        out.push(format!("cuisse{n}"));
        out.push(format!("jambe{n}"));
        if leg.sole > 0.0 {
            out.push(format!("pied{n}"));
        }
    }
    out
}

/// Articulations au repos (repère du corps), parent de chaque os.
fn bones(plan: &CreaturePlan) -> Vec<(Vec3, Option<usize>)> {
    let mut out = vec![(Vec3::ZERO, None)];
    for leg in &plan.legs {
        let [thigh, _] = Limb::new(*leg).bones();
        out.push((leg.hip, Some(0)));
        let hip = out.len() - 1;
        out.push((leg.hip + thigh, Some(hip)));
        if leg.sole > 0.0 {
            out.push((leg.foot, Some(hip + 1)));
        }
    }
    out
}

fn flesh(plan: &CreaturePlan) -> Vec<Lump> {
    let half = plan.body * 0.5;
    let mut out = Vec::new();
    // Tronc : poitrail et croupe, dans la boîte du corps.
    let round = half.x.min(half.y);
    let run = (half.z - round).max(0.0);
    let swell = |w: f32| 1.0 + 0.12 * w * plan.front_weight;
    let mut trunk = Lump::new(
        0,
        Vec3::NEG_Z * run,
        Vec3::Z * run,
        [round * swell(1.0), round * 0.94 * swell(-1.0)],
    );
    trunk.stretch = Vec3::new(half.x / round, half.y / round, 1.0);
    if run == 0.0 {
        trunk.stretch.z = half.z / round;
    }
    out.push(trunk);
    if plan.head > 0.0 {
        let r = 0.5 * plan.head;
        let head = plan.head_place();
        let neck = Vec3::new(0.0, 0.1 * half.y, -half.z + 0.6 * round.min(half.z));
        out.push(Lump::new(
            0,
            neck,
            head,
            [0.62 * round.min(1.6 * r), 0.72 * r],
        ));
        let mut skull = Lump::new(0, head, head + Vec3::Z * 0.2 * r, [r, 0.9 * r]);
        skull.stretch = Vec3::new(0.88, 0.92, 1.0);
        out.push(skull);
        let snout = head + Vec3::new(0.0, -0.28 * r, -1.25 * r);
        out.push(Lump::new(
            0,
            head + Vec3::Y * -0.15 * r,
            snout,
            [0.7 * r, 0.42 * r],
        ));
    }
    if plan.tail > 0.0 {
        let base = Vec3::new(0.0, 0.35 * half.y, half.z - 0.3 * round.min(half.z));
        let r = 0.34 * round.min(0.5 * plan.tail);
        let mid = base + Vec3::new(0.0, -0.10, 0.52) * plan.tail;
        let tip = base + Vec3::new(0.0, -0.32, 0.94) * plan.tail;
        out.push(Lump::new(0, base, mid, [r, 0.62 * r]));
        out.push(Lump::new(0, mid, tip, [0.62 * r, 0.22 * r]));
    }
    let joints = bones(plan);
    let mut bone = 1;
    for leg in &plan.legs {
        let (hip, knee, foot) = (joints[bone].0, joints[bone + 1].0, leg.foot);
        let r = leg.radius;
        out.push(Lump::new(bone, hip, knee, [1.55 * r, 1.0 * r]));
        out.push(Lump::new(bone + 1, knee, foot, [1.05 * r, 0.85 * r]));
        if leg.sole > 0.0 {
            let heel = foot + Vec3::new(0.0, -0.35 * r, (0.8 - TOES) * leg.sole);
            let toes = foot + Vec3::new(0.0, -0.45 * r, -(TOES - 0.08) * leg.sole);
            let mut sole = Lump::new(bone + 2, heel, toes, [0.65 * r, 0.55 * r]);
            sole.stretch = Vec3::new(1.5, 1.0, 1.0);
            out.push(sole);
            bone += 3;
        } else {
            bone += 2;
        }
    }
    out
}

/// Union adoucie : la patte se fond dans le tronc.
fn blend(a: f32, b: f32, k: f32) -> f32 {
    let h = (k - (a - b).abs()).max(0.0) / k;
    a.min(b) - h * h * k * 0.25
}

fn field(lumps: &[Lump], p: Vec3, k: f32) -> f32 {
    lumps
        .iter()
        .map(|l| l.distance(p))
        .fold(f32::MAX, |a, b| blend(a, b, k))
}

/// Taille la surface `field = 0` dans une grille (un sommet par case traversée).
fn carve(lumps: &[Lump], thin: f32) -> Mesh {
    let (low, high) = lumps
        .iter()
        .map(Lump::bounds)
        .reduce(|(a, b), (c, d)| (a.min(c), b.max(d)))
        .unwrap_or_default();
    let size = high - low;
    let cell = (thin * 0.62).max((size.x * size.y * size.z / CELLS).cbrt());
    let low = low - Vec3::splat(2.0 * cell);
    let n = ((size + Vec3::splat(4.0 * cell)) / cell).ceil().as_uvec3() + 1;
    let [nx, ny, nz] = n.to_array().map(|v| v as usize);
    let at = |i: usize, j: usize, k: usize| low + Vec3::new(i as f32, j as f32, k as f32) * cell;
    let index = |i: usize, j: usize, k: usize| i + nx * (j + ny * k);
    let k_soft = 1.6 * thin;
    let mut values = vec![0.0f32; nx * ny * nz];
    se_core::par_fill(
        &(0..nx * ny * nz).collect::<Vec<_>>(),
        &mut values,
        4096,
        |_, c| {
            let (i, rest) = (c % nx, c / nx);
            field(lumps, at(i, rest % ny, rest / ny), k_soft)
        },
    );
    let mut mesh = Mesh::default();
    let mut vertex = vec![u32::MAX; nx * ny * nz];
    let corner = |c: usize| [c & 1, c >> 1 & 1, c >> 2 & 1];
    for k in 0..nz - 1 {
        for j in 0..ny - 1 {
            for i in 0..nx - 1 {
                let v: [f32; 8] = std::array::from_fn(|c| {
                    let [a, b, d] = corner(c);
                    values[index(i + a, j + b, k + d)]
                });
                let inside = v.iter().filter(|x| **x < 0.0).count();
                if inside == 0 || inside == 8 {
                    continue;
                }
                let (mut sum, mut cuts) = (Vec3::ZERO, 0.0);
                for a in 0..8 {
                    for bit in [1, 2, 4] {
                        let b = a | bit;
                        if b == a || (v[a] < 0.0) == (v[b] < 0.0) {
                            continue;
                        }
                        let place = |c: usize| {
                            let [x, y, z] = corner(c);
                            at(i + x, j + y, k + z)
                        };
                        sum += place(a).lerp(place(b), v[a] / (v[a] - v[b]));
                        cuts += 1.0;
                    }
                }
                let mut p = sum / cuts;
                // Ramené sur la surface exacte.
                let e = 0.25 * cell;
                let slope = Vec3::new(
                    field(lumps, p + Vec3::X * e, k_soft) - field(lumps, p - Vec3::X * e, k_soft),
                    field(lumps, p + Vec3::Y * e, k_soft) - field(lumps, p - Vec3::Y * e, k_soft),
                    field(lumps, p + Vec3::Z * e, k_soft) - field(lumps, p - Vec3::Z * e, k_soft),
                );
                let normal = slope.normalize_or(Vec3::Y);
                p -= normal * field(lumps, p, k_soft).clamp(-0.5 * cell, 0.5 * cell);
                vertex[index(i, j, k)] = mesh.positions.len() as u32;
                mesh.positions.push(p.to_array());
                mesh.normals.push(normal.to_array());
            }
        }
    }
    // Une face par arête de la grille qui traverse la surface.
    for k in 1..nz - 1 {
        for j in 1..ny - 1 {
            for i in 1..nx - 1 {
                let here = values[index(i, j, k)] < 0.0;
                let quads = [
                    (
                        index(i + 1, j, k),
                        [[i, j, k], [i, j - 1, k], [i, j - 1, k - 1], [i, j, k - 1]],
                    ),
                    (
                        index(i, j + 1, k),
                        [[i, j, k], [i, j, k - 1], [i - 1, j, k - 1], [i - 1, j, k]],
                    ),
                    (
                        index(i, j, k + 1),
                        [[i, j, k], [i - 1, j, k], [i - 1, j - 1, k], [i, j - 1, k]],
                    ),
                ];
                for (next, around) in quads {
                    if here == (values[next] < 0.0) {
                        continue;
                    }
                    let [a, b, c, d] = around.map(|[x, y, z]| vertex[index(x, y, z)]);
                    if [a, b, c, d].contains(&u32::MAX) {
                        continue;
                    }
                    let faces = if here {
                        [a, b, c, a, c, d]
                    } else {
                        [a, d, c, a, c, b]
                    };
                    mesh.indices.extend(faces);
                }
            }
        }
    }
    mesh
}

/// Os et poids d'un point de la peau : les chairs les plus proches se partagent.
fn weights(lumps: &[Lump], p: Vec3, soft: f32) -> ([u16; 4], [f32; 4]) {
    let mut near: Vec<(u16, f32)> = Vec::new();
    for l in lumps {
        let w = (-l.distance(p).max(0.0) / soft).exp();
        match near.iter_mut().find(|(b, _)| *b == l.bone) {
            Some((_, best)) => *best = best.max(w),
            None => near.push((l.bone, w)),
        }
    }
    near.sort_by(|a, b| b.1.total_cmp(&a.1));
    let (mut joints, mut parts) = ([0; 4], [0.0; 4]);
    for (i, (bone, w)) in near.into_iter().take(4).enumerate() {
        joints[i] = bone;
        // Un os lointain ne tire pas la peau.
        parts[i] = (w - 0.05).max(0.0);
    }
    let sum: f32 = parts.iter().sum();
    if sum <= 0.0 {
        return (joints, [1.0, 0.0, 0.0, 0.0]);
    }
    (joints, parts.map(|w| w / sum))
}

/// Robe : dos foncé, ventre clair, fines mouchetures.
fn coat(plan: &CreaturePlan) -> Option<Vec<u8>> {
    const SIDE: u32 = 128;
    let seed = |a: u64, b| a.wrapping_mul(31).wrapping_add(u64::from(b));
    let mut rng = Rng::new(plan.name.bytes().fold(7, seed));
    let mut grain = || rng.unit();
    let image = image::RgbImage::from_fn(SIDE, SIDE, |_, y| {
        let belly = (y as f32 / (SIDE - 1) as f32 - 0.55).max(0.0) / 0.45;
        let shade = (0.86 + 0.28 * grain()) * (1.0 + 0.9 * belly * belly);
        let out = |c: f32| (se_gen::linear_to_srgb((c * shade).min(1.0)) * 255.0) as u8;
        image::Rgb(plan.color.map(out))
    });
    let mut png = std::io::Cursor::new(Vec::new());
    image.write_to(&mut png, image::ImageFormat::Png).ok()?;
    Some(png.into_inner())
}

/// Modèle de la créature debout, les pieds à la hauteur 0, tourné vers −Z.
#[must_use]
pub fn model(plan: &CreaturePlan) -> Model {
    let lumps = flesh(plan);
    let lift = Vec3::Y * plan.stand_height();
    let thin = plan.legs.iter().map(|l| l.radius).fold(f32::MAX, f32::min);
    let mut skin = carve(&lumps, thin);
    let length = plan.body.z.max(0.1);
    skin.uvs = skin
        .positions
        .iter()
        .zip(&skin.normals)
        .map(|(p, n)| {
            let around = Vec2::new(p[2] / length + 0.37 * p[0] / length, 0.5 - 0.5 * n[1]);
            [around.x * 2.0, around.y.clamp(0.01, 0.99)]
        })
        .collect();
    let blend = skin
        .positions
        .iter()
        .map(|p| weights(&lumps, Vec3::from(*p), 0.8 * thin))
        .collect();
    let mut parts = vec![(skin, blend, material("peau", coat(plan), plan.color, 0.72))];
    if plan.head > 0.0 {
        let r = 0.5 * plan.head;
        let mut eyes = Mesh::default();
        for side in [-1.0, 1.0] {
            let look =
                Quat::from_rotation_y(-side * 0.85) * Quat::from_rotation_x(0.35) * Vec3::NEG_Z;
            let at = plan.head_place() + look * r * Vec3::new(0.86, 0.9, 0.98);
            eyes.append(&shapes::sphere(0.15 * r, 10, 14).placed(at.to_array(), [1.0; 3], 0.0));
        }
        eyes.uvs.clear();
        let hold = vec![([0; 4], [1.0, 0.0, 0.0, 0.0]); eyes.positions.len()];
        parts.push((
            eyes,
            hold,
            material("yeux", None, [0.012, 0.010, 0.010], 0.08),
        ));
    }
    let names = bone_names(plan);
    let joints = bones(plan);
    let place = |p: Vec3| (p + lift).to_array();
    let mut model = Model {
        name: plan.name.clone(),
        ..Model::default()
    };
    let mut skeleton = Skeleton {
        bones: names
            .into_iter()
            .zip(&joints)
            .map(|(name, (at, parent))| Bone {
                name,
                parent: *parent,
                head: place(*at),
                tail: place(*at),
            })
            .collect(),
        ..Skeleton::default()
    };
    for (mut mesh, blend, material) in parts {
        for p in &mut mesh.positions {
            *p = place(Vec3::from(*p));
        }
        skeleton.blends.push(blend);
        model.parts.push(Part {
            name: material.name.clone(),
            mesh,
            material,
        });
    }
    model.skeleton = Some(skeleton);
    model
}

fn material(name: &str, texture: Option<Vec<u8>>, color: [f32; 3], roughness: f32) -> Material {
    let [r, g, b] = if texture.is_some() { [1.0; 3] } else { color };
    Material {
        name: name.to_owned(),
        base_color: [r, g, b, 1.0],
        roughness,
        metallic: 0.0,
        emissive: [0.0; 3],
        texture,
    }
}

/// La créature en `.glb`, prête pour `Model3d`.
#[must_use]
pub fn glb(plan: &CreaturePlan) -> Vec<u8> {
    se_gen::write_glb(&model(plan))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::describe::describe;

    #[test]
    fn a_body_gets_a_closed_skin() {
        for text in [
            "un chien",
            "une araignée à six pattes, lourde devant",
            "un dinosaure",
        ] {
            let plan = describe(text).unwrap().plan;
            let model = model(&plan);
            let skin = &model.parts[0].mesh;
            // Fermée et bien orientée : son volume est positif, chaque arête sert deux fois.
            let p = |i: u32| Vec3::from(skin.positions[i as usize]);
            let mut volume = 0.0;
            let mut edges = std::collections::HashMap::new();
            for t in skin.indices.chunks_exact(3) {
                volume += p(t[0]).dot(p(t[1]).cross(p(t[2]))) / 6.0;
                for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                    *edges.entry((a.min(b), a.max(b))).or_insert(0) += 1;
                }
            }
            assert!(
                volume > 0.2 * plan.body.element_product(),
                "{text} : {volume} m³"
            );
            assert!(edges.values().all(|n| n % 2 == 0), "{text} : peau trouée");
            // Le bout des pattes est au sol.
            let low = model.bounds().unwrap().0[1];
            assert!(low.abs() < 0.12 * plan.leg_length(), "{text} : {low} m");
        }
    }

    #[test]
    fn the_file_is_read_by_the_engine() {
        let plan = describe("un chien").unwrap().plan;
        let bytes = glb(&plan);
        let back = se_gen::read_glb(&bytes).unwrap();
        assert_eq!(back.parts.len(), 2);
    }
}
