//! Maillages : morceaux (chunks) du terrain avec niveaux de détail et jupes anti-fissures,
//! surface de l'eau (lacs, mer, rivières).

use glam::{Vec2, Vec3};

use crate::Terrain;
use crate::spline::{SplineKind, cumulative_lengths};
use crate::terrain::ChunkCoord;

/// Géométrie indexée (triangles).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TerrainMesh {
    /// Positions (m).
    pub positions: Vec<[f32; 3]>,
    /// Normales unitaires.
    pub normals: Vec<[f32; 3]>,
    /// Coordonnées de texture.
    pub uvs: Vec<[f32; 2]>,
    /// Indices, trois par triangle.
    pub indices: Vec<u32>,
}

impl TerrainMesh {
    /// Nombre de triangles.
    #[must_use]
    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }

    fn push(&mut self, p: Vec3, n: Vec3, uv: [f32; 2]) -> u32 {
        self.positions.push(p.to_array());
        self.normals.push(n.to_array());
        self.uvs.push(uv);
        (self.positions.len() - 1) as u32
    }
}

/// Indices d'échantillons couverts par un morceau, avec un pas de `stride`.
fn sample_steps(start: usize, end: usize, stride: usize) -> Vec<usize> {
    let mut v: Vec<usize> = (start..=end).step_by(stride.max(1)).collect();
    if v.last() != Some(&end) {
        v.push(end);
    }
    v
}

/// Maillage d'un morceau, en coordonnées locales (origine = coin minimal du morceau, y
/// absolu). `lod` 0 = pleine résolution, chaque niveau divise par deux. Les triangles
/// touchant un trou (entrée de grotte) sont omis. Deux morceaux voisins de même niveau
/// partagent exactement leurs sommets de bord (aucune fissure une fois en coordonnées
/// monde) ; pour mélanger des niveaux différents, voir [`chunk_mesh_skirted`].
#[must_use]
pub fn chunk_mesh(terrain: &Terrain, coord: ChunkCoord, chunk_size: f32, lod: u32) -> TerrainMesh {
    let h = &terrain.heights;
    let (min, max) = terrain.chunk_rect(coord, chunk_size);
    let g0 = h.grid_coords(min.x, min.y);
    let g1 = h.grid_coords(max.x, max.y);
    let i0 = g0.x.round().max(0.0) as usize;
    let j0 = g0.y.round().max(0.0) as usize;
    let i1 = (g1.x.round() as usize).min(h.cols() - 1);
    let j1 = (g1.y.round() as usize).min(h.rows() - 1);
    let mut mesh = TerrainMesh::default();
    if i1 <= i0 || j1 <= j0 {
        return mesh;
    }
    let stride = 1usize << lod.min(6);
    let is = sample_steps(i0, i1, stride);
    let js = sample_steps(j0, j1, stride);
    let extent = (max - min).max(Vec2::splat(1e-3));
    let vertex = |i: usize, j: usize| {
        let p = h.sample_pos(i, j);
        let local = Vec3::new(p.x - min.x, h.get(i as isize, j as isize), p.y - min.y);
        let uv = [(p.x - min.x) / extent.x, (p.y - min.y) / extent.y];
        (local, h.normal_at_sample(i, j), uv)
    };
    let w = is.len();
    for &j in &js {
        for &i in &is {
            let (p, n, uv) = vertex(i, j);
            mesh.push(p, n, uv);
        }
    }
    let cols = h.cols();
    let hole_in = |ia: usize, ib: usize, ja: usize, jb: usize| {
        // Quad omis seulement s'il est entièrement dans le trou : le bord du terrain
        // recouvre la paroi du tube et l'on ne voit pas le vide sous le terrain.
        [(ia, ja), (ib, ja), (ia, jb), (ib, jb)]
            .iter()
            .all(|(i, j)| terrain.holes[j * cols + i])
    };
    for b in 0..js.len() - 1 {
        for a in 0..w - 1 {
            if hole_in(is[a], is[a + 1], js[b], js[b + 1]) {
                continue;
            }
            let v00 = (b * w + a) as u32;
            let v10 = v00 + 1;
            let v01 = v00 + w as u32;
            let v11 = v01 + 1;
            mesh.indices
                .extend_from_slice(&[v00, v01, v10, v10, v01, v11]);
        }
    }
    mesh
}

/// Comme [`chunk_mesh`], plus des jupes (bandes verticales sous chaque bord, deux faces)
/// qui cachent les fissures entre morceaux voisins de niveaux de détail différents
/// (streaming, phase 27). Vu de loin, une jupe peut se battre en profondeur avec le sol
/// sur la couture : ne l'utiliser que si des niveaux différents se touchent.
#[must_use]
pub fn chunk_mesh_skirted(
    terrain: &Terrain,
    coord: ChunkCoord,
    chunk_size: f32,
    lod: u32,
) -> TerrainMesh {
    let mut mesh = chunk_mesh(terrain, coord, chunk_size, lod);
    if mesh.indices.is_empty() {
        return mesh;
    }
    let h = &terrain.heights;
    let (min, max) = terrain.chunk_rect(coord, chunk_size);
    let g0 = h.grid_coords(min.x, min.y);
    let g1 = h.grid_coords(max.x, max.y);
    let stride = 1usize << lod.min(6);
    let w = sample_steps(
        g0.x.round().max(0.0) as usize,
        (g1.x.round() as usize).min(h.cols() - 1),
        stride,
    )
    .len();
    let rows = sample_steps(
        g0.y.round().max(0.0) as usize,
        (g1.y.round() as usize).min(h.rows() - 1),
        stride,
    )
    .len();
    let js_len = rows;
    let skirt = h.spacing() * stride as f32 * 2.0 + 1.0;
    let edges: [Vec<u32>; 4] = [
        (0..w).map(|a| a as u32).collect(),
        (0..w).map(|a| ((js_len - 1) * w + a) as u32).collect(),
        (0..js_len).map(|b| (b * w) as u32).collect(),
        (0..js_len).map(|b| (b * w + w - 1) as u32).collect(),
    ];
    for edge in edges {
        let mut prev: Option<(u32, u32)> = None;
        for v in edge {
            let p = Vec3::from(mesh.positions[v as usize]);
            let n = Vec3::from(mesh.normals[v as usize]);
            let uv = mesh.uvs[v as usize];
            let s = mesh.push(p - Vec3::Y * skirt, n, uv);
            if let Some((pv, ps)) = prev {
                // Deux faces : la jupe bouche les fissures d'un pixel entre morceaux
                // voisins, quel que soit le côté d'où on la voit.
                mesh.indices
                    .extend_from_slice(&[pv, ps, v, v, ps, s, pv, v, ps, v, s, ps]);
            }
            prev = Some((v, s));
        }
    }
    mesh
}

/// Surface de l'eau en coordonnées monde : dalles au niveau de l'eau là où le sol est plus
/// bas (lacs, mer), et rubans qui suivent le niveau de chaque rivière.
#[must_use]
pub fn water_mesh(terrain: &Terrain) -> TerrainMesh {
    let mut mesh = still_water(terrain);
    river_ribbons(terrain, &mut mesh);
    mesh
}

/// Rivières seules, pour un terrain qu'une vraie mer recouvre : une dalle plate au même niveau
/// cacherait le creux de ses vagues.
#[must_use]
pub fn river_mesh(terrain: &Terrain) -> TerrainMesh {
    let mut mesh = TerrainMesh::default();
    river_ribbons(terrain, &mut mesh);
    mesh
}

fn still_water(terrain: &Terrain) -> TerrainMesh {
    let h = &terrain.heights;
    let mut mesh = TerrainMesh::default();
    let cell = 64.0f32;
    let size = h.size();
    let o = h.origin();
    let (nx, nz) = (
        (size.x / cell).ceil() as usize,
        (size.y / cell).ceil() as usize,
    );
    let wl = terrain.water_level;
    for cz in 0..nz {
        for cx in 0..nx {
            let lo = o + Vec2::new(cx as f32, cz as f32) * cell;
            let hi = (lo + Vec2::splat(cell)).min(o + size);
            let Some((i0, j0, i1, j1)) = h.sample_rect(
                (lo.x + hi.x) * 0.5,
                (lo.y + hi.y) * 0.5,
                cell * 0.5 + h.spacing(),
            ) else {
                continue;
            };
            let wet = (j0..=j1).any(|j| (i0..=i1).any(|i| h.get(i as isize, j as isize) < wl));
            if !wet {
                continue;
            }
            let base = mesh.push(
                Vec3::new(lo.x, wl, lo.y),
                Vec3::Y,
                [lo.x / 32.0, lo.y / 32.0],
            );
            mesh.push(
                Vec3::new(hi.x, wl, lo.y),
                Vec3::Y,
                [hi.x / 32.0, lo.y / 32.0],
            );
            mesh.push(
                Vec3::new(lo.x, wl, hi.y),
                Vec3::Y,
                [lo.x / 32.0, hi.y / 32.0],
            );
            mesh.push(
                Vec3::new(hi.x, wl, hi.y),
                Vec3::Y,
                [hi.x / 32.0, hi.y / 32.0],
            );
            mesh.indices.extend_from_slice(&[
                base,
                base + 2,
                base + 1,
                base + 1,
                base + 2,
                base + 3,
            ]);
        }
    }
    mesh
}

fn river_ribbons(terrain: &Terrain, mesh: &mut TerrainMesh) {
    let wl = terrain.water_level;
    for river in terrain
        .splines
        .iter()
        .filter(|s| s.kind == SplineKind::River)
    {
        let line = river.curve(4.0);
        if line.len() < 2 {
            continue;
        }
        let lengths = cumulative_lengths(&line);
        let half = river.width * 0.5 + 1.5;
        let mut prev: Option<u32> = None;
        for (k, p) in line.iter().enumerate() {
            let t = if k + 1 < line.len() {
                line[k + 1] - *p
            } else {
                *p - line[k - 1]
            };
            let side = Vec2::new(-t.y, t.x).normalize_or(Vec2::X) * half;
            let y = river.water_level_at(lengths[k]).unwrap_or(wl) + 0.05;
            let a = mesh.push(
                Vec3::new(p.x - side.x, y, p.y - side.y),
                Vec3::Y,
                [0.0, lengths[k] / 16.0],
            );
            mesh.push(
                Vec3::new(p.x + side.x, y, p.y + side.y),
                Vec3::Y,
                [1.0, lengths[k] / 16.0],
            );
            if let Some(pa) = prev {
                // Face vers le haut (+y) : sinon le ruban est vu de dos (blanc) ou éliminé.
                mesh.indices
                    .extend_from_slice(&[pa, pa + 1, a, pa + 1, a + 1, a]);
            }
            prev = Some(a);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunk_lods_and_holes() {
        let mut t = Terrain::flat("t", Vec2::splat(512.0), 2.0, 5.0).unwrap();
        let c = ChunkCoord { x: 1, z: 0 };
        let full = chunk_mesh(&t, c, 256.0, 0);
        let half = chunk_mesh(&t, c, 256.0, 1);
        // 128 × 128 quads (2 triangles).
        assert_eq!(full.triangle_count(), 128 * 128 * 2);
        assert_eq!(half.triangle_count(), 64 * 64 * 2);
        // Jupes (deux faces) sur les 4 bords.
        assert_eq!(
            chunk_mesh_skirted(&t, c, 256.0, 1).triangle_count(),
            64 * 64 * 2 + 4 * 64 * 4
        );
        let (lo, hi) = full
            .positions
            .iter()
            .fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p[0]), b.max(p[0])));
        assert!(
            lo.abs() < 1e-4 && (hi - 256.0).abs() < 1e-3,
            "coordonnées locales"
        );
        let cols = t.heights.cols();
        t.holes[10 * cols + 140] = true;
        assert_eq!(
            chunk_mesh(&t, c, 256.0, 0).triangle_count(),
            full.triangle_count(),
            "un seul échantillon : aucun quad entier"
        );
        for (i, j) in [(141, 10), (140, 11), (141, 11)] {
            t.holes[j * cols + i] = true;
        }
        let holed = chunk_mesh(&t, c, 256.0, 0);
        assert_eq!(
            holed.triangle_count(),
            full.triangle_count() - 2,
            "1 quad entièrement dans le trou"
        );
    }

    #[test]
    fn water_only_where_low() {
        let mut t = Terrain::flat("t", Vec2::splat(256.0), 2.0, 5.0).unwrap();
        assert_eq!(water_mesh(&t).triangle_count(), 0);
        t.heights.set(10, 10, -3.0);
        assert_eq!(water_mesh(&t).triangle_count(), 2);
        assert_eq!(
            river_mesh(&t).triangle_count(),
            0,
            "la mer est dessinée à part"
        );
    }
}
