//! Phase 73 — Maille Sylve : arbres en vraie géométrie (tronc, branches, feuilles une à une)
//! générés de façon déterministe, pour les forêts denses dessinées par Maille.

use glam::{Quat, Vec3};

use super::super::massive::{LodMesh, LodVertex};

/// Générateur pseudo-aléatoire déterministe (xorshift).
struct Rng(u32);

impl Rng {
    fn next(&mut self) -> f32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        (x >> 8) as f32 / (1u32 << 24) as f32
    }

    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.next()
    }
}

/// Réglages d'un arbre généré.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TreeSettings {
    /// Graine : même graine, même arbre.
    pub seed: u32,
    /// Hauteur du tronc (mètres).
    pub height: f32,
    /// Niveaux de ramification (1 à 4).
    pub depth: u32,
    /// Feuilles par extrémité de branche.
    pub leaves_per_tip: u32,
    /// Taille d'une feuille (mètres).
    pub leaf_size: f32,
}

impl Default for TreeSettings {
    fn default() -> Self {
        Self {
            seed: 1,
            height: 6.0,
            depth: 3,
            leaves_per_tip: 250,
            leaf_size: 0.22,
        }
    }
}

const BARK: [u8; 4] = [92, 64, 42, 255];

fn push_vertex(mesh: &mut LodMesh, p: Vec3, n: Vec3, color: [u8; 4]) -> u32 {
    mesh.vertices.push(LodVertex {
        position: p.to_array(),
        normal: n.normalize_or(Vec3::Y).to_array(),
        color,
    });
    (mesh.vertices.len() - 1) as u32
}

/// Cylindre effilé de `a` (rayon `ra`) à `b` (rayon `rb`).
fn branch(mesh: &mut LodMesh, (a, ra): (Vec3, f32), (b, rb): (Vec3, f32), sides: u32) {
    let axis = (b - a).normalize_or(Vec3::Y);
    let side = axis.any_orthonormal_vector();
    let base = mesh.vertices.len() as u32;
    for k in 0..sides {
        let angle = k as f32 / sides as f32 * std::f32::consts::TAU;
        let dir = Quat::from_axis_angle(axis, angle) * side;
        push_vertex(mesh, a + dir * ra, dir, BARK);
        push_vertex(mesh, b + dir * rb, dir, BARK);
    }
    for k in 0..sides {
        let next = (k + 1) % sides;
        let (a0, b0, a1, b1) = (
            base + k * 2,
            base + k * 2 + 1,
            base + next * 2,
            base + next * 2 + 1,
        );
        mesh.indices.extend([a0, a1, b0, b0, a1, b1]);
    }
}

fn leaves(mesh: &mut LodMesh, tip: Vec3, radius: f32, s: &TreeSettings, rng: &mut Rng) {
    for _ in 0..s.leaves_per_tip {
        let offset = Vec3::new(
            rng.range(-1.0, 1.0),
            rng.range(-0.6, 1.0),
            rng.range(-1.0, 1.0),
        ) * radius;
        let center = tip + offset;
        // Feuille : losange (2 triangles) d'orientation aléatoire, normale vers l'extérieur.
        let normal = (offset + Vec3::Y * radius * 0.5).normalize_or(Vec3::Y);
        let u = normal.any_orthonormal_vector();
        let u = Quat::from_axis_angle(normal, rng.range(0.0, std::f32::consts::TAU)) * u;
        let v = normal.cross(u);
        let size = s.leaf_size * rng.range(0.7, 1.3);
        let g = rng.range(0.0, 1.0);
        let color = [
            (40.0 + 40.0 * g) as u8,
            (95.0 + 60.0 * g) as u8,
            (30.0 + 25.0 * g) as u8,
            255,
        ];
        let i0 = push_vertex(mesh, center - u * size, normal, color);
        let i1 = push_vertex(mesh, center - v * size * 0.45, normal, color);
        let i2 = push_vertex(mesh, center + u * size, normal, color);
        let i3 = push_vertex(mesh, center + v * size * 0.45, normal, color);
        mesh.indices.extend([i0, i1, i2, i0, i2, i3]);
    }
}

#[allow(clippy::too_many_arguments)]
fn grow(
    mesh: &mut LodMesh,
    start: Vec3,
    dir: Vec3,
    (length, radius): (f32, f32),
    level: u32,
    s: &TreeSettings,
    rng: &mut Rng,
) {
    let end = start + dir * length;
    let sides = if level == 0 { 10 } else { 6 };
    branch(mesh, (start, radius), (end, radius * 0.65), sides);
    if level >= s.depth {
        leaves(mesh, end, length * 0.9, s, rng);
        return;
    }
    let children = if level == 0 { 5 } else { 3 };
    for k in 0..children {
        // Départ le long de la branche, plus haut pour le tronc.
        let t = if level == 0 {
            rng.range(0.45, 1.0)
        } else {
            rng.range(0.5, 1.0)
        };
        let from = start + dir * length * t;
        let around = Quat::from_axis_angle(
            dir,
            k as f32 / children as f32 * std::f32::consts::TAU + rng.range(-0.4, 0.4),
        );
        let tilt = rng.range(0.5, 0.95);
        let side = dir.any_orthonormal_vector();
        let new_dir =
            (dir * (1.0 - tilt) + around * side * tilt + Vec3::Y * 0.25).normalize_or(Vec3::Y);
        grow(
            mesh,
            from,
            new_dir,
            (length * rng.range(0.5, 0.7), radius * 0.55),
            level + 1,
            s,
            rng,
        );
    }
}

/// Arbre feuillu complet (tronc, branches, feuilles individuelles), pied en (0, 0, 0).
#[must_use]
pub fn tree_mesh(settings: &TreeSettings) -> LodMesh {
    let mut rng = Rng(settings.seed.wrapping_mul(2_654_435_761).max(1));
    let mut mesh = LodMesh::default();
    let depth = settings.depth.clamp(1, 4);
    let s = TreeSettings { depth, ..*settings };
    grow(
        &mut mesh,
        Vec3::ZERO,
        Vec3::Y,
        (s.height * 0.55, s.height * 0.035),
        0,
        &s,
        &mut rng,
    );
    mesh
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::three::maille::MailleMesh;

    #[test]
    fn tree_is_deterministic_and_detailed() {
        let a = tree_mesh(&TreeSettings::default());
        let b = tree_mesh(&TreeSettings::default());
        assert_eq!(a, b);
        assert!(a.triangle_count() > 10_000, "{}", a.triangle_count());
        let other = tree_mesh(&TreeSettings {
            seed: 2,
            ..TreeSettings::default()
        });
        assert_ne!(a, other);
        let (lo, hi) = a.bounds().unwrap();
        assert!(lo.y > -0.1 && hi.y > 4.0, "{lo} {hi}");
    }

    #[test]
    fn tree_gets_a_volume_level_on_top() {
        let tree = tree_mesh(&TreeSettings::default());
        let m = MailleMesh::from_lod_mesh_with_volume(&tree, "arbre").unwrap();
        let top = m.levels.last().unwrap();
        assert_eq!(top.triangles, 8);
        assert_eq!(m.roots, 1);
        assert!(top.error > m.levels[m.levels.len() - 2].error);
        // Très loin (erreur stricte), un arbre ne coûte plus que son volume ; sur le GPU, le
        // volume est pris dès que l'arbre fait moins de `MailleSettings::volume_radius` pixels.
        let far = m.select(
            (Vec3::ZERO, 1.0),
            Vec3::new(0.0, 0.0, 20_000.0),
            1000.0,
            1.0,
            0,
        );
        let tris: u32 = far.iter().map(|&c| m.clusters[c as usize].triangles).sum();
        assert_eq!(tris, 8);
    }
}
