//! Morceaux de corde, de câble et de chaîne (phase 205), mis bout à bout par le client.
//!
//! Tous vont le long de X, centrés, pour un diamètre d'un mètre : l'échelle est le vrai diamètre.
//! Un morceau toronné fait exactement un tour, si bien que le suivant prolonge ses torons.

use std::f32::consts::TAU;

use glam::Vec3;

use super::{MeshData, ModelData, Vertex3d};

/// Longueur d'un tour des trois torons d'une corde, en diamètres.
pub const ROPE_LAY: f32 = 3.2;
/// Longueur d'un tour des six torons d'un câble d'acier, en diamètres.
pub const CABLE_LAY: f32 = 6.5;
/// Pas d'une chaîne, en diamètres de fil.
pub const LINK_PITCH: f32 = 3.0;

/// Corde à trois torons : un tour.
pub(super) const ROPE: &str = "@corde";
/// Câble à six torons : un tour.
pub(super) const CABLE: &str = "@cable";
/// Cordon lisse, d'un mètre de long.
pub(super) const CORD: &str = "@cordon";
/// Maillon de chaîne, à plat dans le plan XY.
pub(super) const LINK: &str = "@maillon";

pub(super) fn cordage(name: &str) -> Option<ModelData> {
    let mesh = match name {
        ROPE => twisted(3, ROPE_LAY, 20, 12),
        CABLE => twisted(6, CABLE_LAY, 20, 18),
        CORD => tube(12, 1, 1.0, |_| 0.5),
        LINK => link(),
        _ => return None,
    };
    Some(ModelData::single(
        name,
        mesh.vertices,
        mesh.indices,
        [0.8, 0.8, 0.8, 1.0],
    ))
}

/// Tube le long de X dont le rayon change avec l'angle. Avec plusieurs anneaux, il est tordu d'un
/// tour complet : ses arêtes suivent les creux entre les torons au lieu de les couper.
fn tube(around: u32, rings: u32, length: f32, radius: impl Fn(f32) -> f32) -> MeshData {
    let mut mesh = MeshData::empty("cordage", 0);
    let turn = if rings > 1 { TAU } else { 0.0 };
    let at = |i: f32, k: f32| {
        let angle = k / around as f32 * TAU;
        let r = radius(angle);
        let (s, c) = (angle + turn * i / rings as f32).sin_cos();
        Vec3::new((i / rings as f32 - 0.5) * length, r * c, r * s)
    };
    for i in 0..=rings {
        for k in 0..=around {
            let (i, k) = (i as f32, k as f32);
            let along = at(i + 0.1, k) - at(i - 0.1, k);
            let across = at(i, k + 0.1) - at(i, k - 0.1);
            mesh.vertices.push(Vertex3d {
                position: at(i, k).to_array(),
                normal: across.cross(along).normalize_or(Vec3::Y).to_array(),
                uv: [i / rings as f32, k / around as f32],
            });
        }
    }
    let row = around + 1;
    for i in 0..rings {
        for k in 0..around {
            let a = i * row + k;
            mesh.indices
                .extend([a, a + 1, a + row, a + 1, a + row + 1, a + row]);
        }
    }
    mesh
}

/// Un tour de `strands` torons serrés les uns contre les autres.
fn twisted(strands: u32, lay: f32, rings: u32, around: u32) -> MeshData {
    let half = std::f32::consts::PI / strands as f32;
    // Torons tangents entre eux, dans un cercle d'un demi-mètre.
    let center = 0.5 / (1.0 + half.sin());
    let round = center * half.sin();
    tube(around * 2, rings, lay, |angle| {
        let off = (angle + half).rem_euclid(2.0 * half) - half;
        let side = (round * round - (center * off.sin()).powi(2)).max(0.0);
        center * off.cos() + side.sqrt()
    })
}

/// Maillon : un fil d'un mètre de diamètre en forme de piste de stade.
fn link() -> MeshData {
    const AROUND: u32 = 8;
    const CURVE: u32 = 6;
    let (bend, half) = (1.2, 0.5 * LINK_PITCH + 0.5 - 1.2);
    let mut path = Vec::new();
    for side in [1.0_f32, -1.0] {
        for i in 0..=CURVE {
            let a = (i as f32 / CURVE as f32 - 0.5) * std::f32::consts::PI;
            let out = Vec3::new(a.cos(), a.sin(), 0.0) * side;
            path.push((Vec3::X * half * side + out * bend, out));
        }
    }
    let mut mesh = MeshData::empty("maillon", 0);
    for (i, (middle, out)) in path.iter().chain(path.first()).enumerate() {
        for k in 0..=AROUND {
            let (s, c) = (k as f32 / AROUND as f32 * TAU).sin_cos();
            let normal = *out * c + Vec3::Z * s;
            mesh.vertices.push(Vertex3d {
                position: (*middle + normal * 0.5).to_array(),
                normal: normal.to_array(),
                uv: [i as f32, k as f32 / AROUND as f32],
            });
        }
    }
    let row = AROUND + 1;
    for i in 0..path.len() as u32 {
        for k in 0..AROUND {
            let a = i * row + k;
            mesh.indices
                .extend([a, a + row, a + 1, a + 1, a + row, a + row + 1]);
        }
    }
    mesh
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn pieces_face_outward_and_fit_end_to_end() {
        for (name, length) in [(ROPE, ROPE_LAY), (CABLE, CABLE_LAY), (CORD, 1.0)] {
            let model = cordage(name).unwrap();
            let mesh = &model.meshes[0];
            let (low, high) = model.bounds().unwrap();
            assert!((high.x - low.x - length).abs() < 1e-4, "{name}");
            assert!(high.y <= 0.501 && high.y > 0.4, "{name} {high}");
            // Le dernier anneau est la copie du premier, un tour plus loin.
            let row = mesh
                .vertices
                .iter()
                .filter(|v| v.position[0] <= low.x + 1e-5);
            let last = mesh
                .vertices
                .iter()
                .filter(|v| v.position[0] >= high.x - 1e-5);
            for (a, b) in row.zip(last) {
                let gap = Vec3::from(b.position) - Vec3::from(a.position) - Vec3::X * length;
                assert!(gap.length() < 1e-3, "{name} {gap}");
            }
        }
        for name in [ROPE, CABLE, CORD, LINK] {
            let model = cordage(name).unwrap();
            let mesh = &model.meshes[0];
            for t in mesh.indices.chunks(3) {
                let [a, b, c] = [t[0], t[1], t[2]].map(|i| &mesh.vertices[i as usize]);
                let p = |v: &Vertex3d| Vec3::from(v.position);
                let face = (p(b) - p(a)).cross(p(c) - p(a));
                let normal: Vec3 = [a, b, c].iter().map(|v| Vec3::from(v.normal)).sum();
                assert!(face.dot(normal) > 0.0, "{name}");
            }
        }
    }
}
