//! Cuisson : couleur des couches en textures, morceaux `.glb` par niveau de détail, eau et
//! grottes. Le rendu existant (`Model3d` + `se_render::ModelData`) les affiche tels quels.

use std::io::Cursor;

use glam::{Vec2, Vec3};
use image::{DynamicImage, ImageBuffer, ImageFormat, Rgba};
use serde::Serialize;

use crate::glb::{GlbMaterial, GlbPart, write_glb};
use crate::mesh::{chunk_mesh_without, river_mesh, water_mesh};
use crate::noise::Fbm;
use crate::rock::{blocks, columns, skin};
use crate::terrain::ChunkCoord;
use crate::{Terrain, TerrainError};

/// Réglages de cuisson.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BakeOptions {
    /// Taille d'un morceau en mètres.
    pub chunk_size: f32,
    /// Pixels de texture par côté de morceau au niveau 0 (divisé par deux par niveau).
    pub texture_size: u32,
    /// Nombre de niveaux de détail (1 à 4).
    pub lods: u32,
    /// Une vraie mer recouvre le terrain : seules ses rivières sont dessinées.
    pub sea: bool,
}

impl Default for BakeOptions {
    fn default() -> Self {
        Self {
            chunk_size: 256.0,
            texture_size: 256,
            lods: 3,
            sea: false,
        }
    }
}

/// Un morceau cuit.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BakedChunk {
    /// Coordonnées du morceau.
    pub coord: ChunkCoord,
    /// Translation à mettre dans `Transform3d` : toujours zéro, les sommets sont en
    /// coordonnées monde pour que les coutures entre morceaux soient étanches (mêmes
    /// flottants des deux côtés, pas de pixels de ciel entre deux morceaux).
    pub origin: [f32; 3],
    /// Rectangle (x, z) couvert : coin minimal (nord-ouest).
    pub min: [f32; 2],
    /// Rectangle (x, z) couvert : coin maximal (sud-est).
    pub max: [f32; 2],
    /// Chemins des `.glb`, du plus détaillé au moins détaillé.
    pub lods: Vec<String>,
    /// Triangles du niveau 0.
    pub triangles: usize,
}

/// Résultat d'une cuisson : fichiers à écrire et description des morceaux.
#[derive(Debug, Clone, Default)]
pub struct BakeOutput {
    /// (chemin relatif, contenu).
    pub files: Vec<(String, Vec<u8>)>,
    /// Morceaux.
    pub chunks: Vec<BakedChunk>,
    /// Maillage de l'eau (coordonnées monde), s'il y a de l'eau.
    pub water: Option<String>,
    /// Maillages des grottes (coordonnées monde).
    pub caves: Vec<String>,
    /// Parois, colonnes et blocs (coordonnées monde), par grand carré.
    pub rocks: Vec<String>,
    /// Triangles de ces roches.
    pub rock_triangles: usize,
    /// Vue d'ensemble des couleurs cuites (PNG).
    pub overview: String,
}

fn to_png(img: ImageBuffer<Rgba<u8>, Vec<u8>>) -> Result<Vec<u8>, TerrainError> {
    let mut out = Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(img)
        .write_to(&mut out, ImageFormat::Png)
        .map_err(|e| TerrainError::Invalid(format!("encodage PNG : {e}")))?;
    Ok(out.into_inner())
}

fn detail_noise(terrain: &Terrain) -> Fbm {
    Fbm {
        seed: terrain.recipe.as_ref().map_or(1, |r| r.seed) ^ 0xC0C0,
        octaves: 4,
        frequency: 1.0 / 60.0,
        lacunarity: 2.0,
        gain: 0.5,
    }
}

/// Couleur cuite d'un rectangle (x, z) en une image `w × h` (RGBA sRGB).
#[must_use]
pub fn bake_color(
    terrain: &Terrain,
    min: Vec2,
    max: Vec2,
    w: u32,
    h: u32,
) -> ImageBuffer<Rgba<u8>, Vec<u8>> {
    let detail = detail_noise(terrain);
    let rock = (terrain.rock_paint()).zip(terrain.layers.index("rock").ok());
    let (w, h) = (w.max(1), h.max(1));
    let lines: Vec<u32> = (0..h).collect();
    let lines = se_core::par_map(&lines, 64, |_, &py| {
        let mut line = Vec::with_capacity(w as usize * 4);
        for px in 0..w {
            // Centre des texels du bord exactement sur le bord : pas de couture entre morceaux.
            let u = if w > 1 {
                px as f32 / (w - 1) as f32
            } else {
                0.5
            };
            let v = if h > 1 {
                py as f32 / (h - 1) as f32
            } else {
                0.5
            };
            let p = min + (max - min) * Vec2::new(u, v);
            let mut c = terrain.layers.color_at(&terrain.heights, p.x, p.y, &detail);
            let ground = terrain.height_at(p.x, p.y);
            if let Some((paint, slot)) = &rock {
                // La roche nue montre ses couches, sa mousse et ses coulures.
                let share = terrain.layers.weights_at(&terrain.heights, p.x, p.y)[*slot];
                if share > 0.02 {
                    let at = Vec3::new(p.x, ground, p.y);
                    let real = paint.color(at, terrain.normal_at(p.x, p.y));
                    c += (real - Vec3::from(terrain.layers.defs()[*slot].color)) * share;
                }
            }
            if ground < terrain.water_level {
                // Fond de l'eau : plus sombre avec la profondeur.
                let depth = (terrain.water_level - ground).min(20.0) / 20.0;
                c *= 1.0 - depth * 0.55;
            }
            let to8 = |x: f32| (x.clamp(0.0, 1.0) * 255.0).round() as u8;
            line.extend([to8(c.x), to8(c.y), to8(c.z), 255]);
        }
        line
    });
    ImageBuffer::from_raw(w, h, lines.concat()).unwrap_or_else(|| ImageBuffer::new(w, h))
}

/// Cuisson complète dans le dossier relatif `dir` (ex. `terrains/vallee_baked`).
///
/// # Errors
/// Réglages invalides, encodage impossible.
pub fn bake(
    terrain: &Terrain,
    dir: &str,
    options: &BakeOptions,
) -> Result<BakeOutput, TerrainError> {
    let size = terrain.heights.size();
    if !(options.chunk_size >= terrain.heights.spacing() * 4.0
        && options.chunk_size <= size.max_element().max(4.0))
    {
        return Err(TerrainError::Invalid(format!(
            "taille de morceau {} m invalide (de {} à {} m)",
            options.chunk_size,
            terrain.heights.spacing() * 4.0,
            size.max_element()
        )));
    }
    if !(16..=2048).contains(&options.texture_size) || !(1..=4).contains(&options.lods) {
        return Err(TerrainError::Invalid(format!(
            "texture {} px (16 à 2048) et {} niveaux de détail (1 à 4) attendus",
            options.texture_size, options.lods
        )));
    }
    let dir = dir.trim_end_matches('/');
    let mut out = BakeOutput::default();
    let terrain_mat = |png: Vec<u8>| GlbMaterial {
        name: "terrain".into(),
        base_color: [1.0, 1.0, 1.0, 1.0],
        metallic: 0.0,
        roughness: 0.95,
        texture_png: Some(png),
    };
    let (nx, nz) = terrain.chunk_grid(options.chunk_size);
    let coords: Vec<ChunkCoord> = (0..nz)
        .flat_map(|z| (0..nx).map(move |x| ChunkCoord { x, z }))
        .collect();
    let hidden = (terrain.rock_paint())
        .map(|paint| skin::hidden_ground(&terrain.heights, &paint, &terrain.holes))
        .unwrap_or_default();
    // Un morceau ne dépend d'aucun autre : tous les fils s'y mettent, et l'ordre reste le même.
    let pieces = se_core::par_map(&coords, 1, |_, &coord| -> Result<_, TerrainError> {
        let ChunkCoord { x: cx, z: cz } = coord;
        let (min, max) = terrain.chunk_rect(coord, options.chunk_size);
        let mut files = Vec::new();
        let mut triangles = 0;
        for lod in 0..options.lods {
            let mut mesh = chunk_mesh_without(terrain, (coord, options.chunk_size, lod), &hidden);
            for p in &mut mesh.positions {
                p[0] += min.x;
                p[2] += min.y;
            }
            if lod == 0 {
                triangles = mesh.triangle_count();
            }
            if mesh.indices.is_empty() {
                continue;
            }
            let px = (options.texture_size >> lod).max(16);
            let png = to_png(bake_color(terrain, min, max, px, px))?;
            let glb = write_glb(
                &[GlbPart {
                    name: format!("chunk_{cx}_{cz}"),
                    mesh: &mesh,
                    material: 0,
                }],
                &[terrain_mat(png)],
            )?;
            files.push((format!("{dir}/chunk_{cx}_{cz}_lod{lod}.glb"), glb));
        }
        let chunk = BakedChunk {
            coord,
            origin: [0.0; 3],
            min: min.to_array(),
            max: max.to_array(),
            lods: files.iter().map(|(path, _)| path.clone()).collect(),
            triangles,
        };
        Ok((chunk, files))
    });
    for piece in pieces {
        let (chunk, files) = piece?;
        if !files.is_empty() {
            out.chunks.push(chunk);
            out.files.extend(files);
        }
    }
    let water = if options.sea {
        river_mesh(terrain)
    } else {
        water_mesh(terrain)
    };
    if !water.indices.is_empty() {
        let mat = GlbMaterial {
            name: "eau".into(),
            base_color: [0.05, 0.22, 0.36, 1.0],
            metallic: 0.0,
            roughness: 0.12,
            texture_png: None,
        };
        let path = format!("{dir}/water.glb");
        out.files.push((
            path.clone(),
            write_glb(
                &[GlbPart {
                    name: "eau".into(),
                    mesh: &water,
                    material: 0,
                }],
                &[mat],
            )?,
        ));
        out.water = Some(path);
    }
    for (k, cave) in terrain.caves.iter().enumerate() {
        let mut tube = cave.tube_mesh(18);
        // On la voit de dedans : ses faces aussi regardent vers l'intérieur, sinon la lumière
        // tracée la prend pour du plein.
        for t in tube.indices.as_chunks_mut::<3>().0 {
            t.swap(1, 2);
        }
        if terrain.rock_paint().is_some() {
            // Dans une paroi, le bord du tube dépasserait comme un tuyau : on le coupe au ras.
            let out: Vec<bool> = (tube.positions.iter())
                .map(|p| p[1] > terrain.height_at(p[0], p[2]) + 0.3)
                .collect();
            tube.indices = (tube.indices.as_chunks::<3>().0.iter())
                .filter(|t| !t.iter().all(|k| out[*k as usize]))
                .flatten()
                .copied()
                .collect();
        }
        // Une grotte montre la roche du pays, avec son grain.
        let own = terrain
            .rock_paint()
            .zip(cave.points.first())
            .map(|(paint, p)| {
                let c = crate::rock::linear(paint.subsoil.rock_at(Vec3::from(*p)).color().into());
                [c[0] * 0.8, c[1] * 0.8, c[2] * 0.8, 1.0]
            });
        let mat = GlbMaterial {
            name: if own.is_some() { "terrain" } else { "roche" }.into(),
            base_color: own.unwrap_or([0.32, 0.28, 0.24, 1.0]),
            metallic: 0.0,
            roughness: 1.0,
            texture_png: None,
        };
        let path = format!("{dir}/cave_{k}.glb");
        out.files.push((
            path.clone(),
            write_glb(
                &[GlbPart {
                    name: format!("grotte {k}"),
                    mesh: &tube,
                    material: 0,
                }],
                &[mat],
            )?,
        ));
        out.caves.push(path);
    }
    bake_rocks(terrain, dir, &mut out)?;
    let o = terrain.heights.origin();
    let side = 1024u32;
    let aspect = size.y / size.x.max(1.0);
    let overview = bake_color(
        terrain,
        o,
        o + size,
        side,
        ((side as f32 * aspect) as u32).max(1),
    );
    out.overview = format!("{dir}/overview.png");
    out.files.push((out.overview.clone(), to_png(overview)?));
    Ok(out)
}

/// Côté (m) d'un carré de roches.
const ROCK_SQUARE: f32 = 512.0;
/// Triangles de paroi au plus sur tout le terrain : au-delà, la découpe s'élargit.
const WALL_TRIANGLES: usize = 1_600_000;

/// Parois redécoupées, orgues et blocs.
fn bake_rocks(terrain: &Terrain, dir: &str, out: &mut BakeOutput) -> Result<(), TerrainError> {
    let Some(paint) = terrain.rock_paint() else {
        return Ok(());
    };
    let map = &terrain.heights;
    let step = skin::step_within(map, &paint, WALL_TRIANGLES);
    let cells = ((ROCK_SQUARE / map.spacing()) as usize).max(8);
    let squares: Vec<_> = (0..map.rows() - 1)
        .step_by(cells)
        .enumerate()
        .flat_map(|z| {
            (0..map.cols() - 1)
                .step_by(cells)
                .enumerate()
                .map(move |x| (x, z))
        })
        .collect();
    let baked = se_core::par_map(
        &squares,
        1,
        |_, &((cx, i), (cz, j))| -> Result<_, TerrainError> {
            let zone = ([i, j], [i + cells, j + cells]);
            let min = map.sample_pos(i, j);
            let max = min + Vec2::splat(cells as f32 * map.spacing());
            let inside: Vec<_> = (terrain.rocks.iter())
                .filter(|b| b.at.x >= min.x && b.at.x < max.x && b.at.z >= min.y && b.at.z < max.y)
                .copied()
                .collect();
            let meshes = [
                (
                    "paroi",
                    skin::mesh(map, &paint, zone, (step, &terrain.holes)),
                ),
                ("orgues", columns::mesh(map, &paint, min, max)),
                ("blocs", blocks::mesh(&inside, &paint)),
            ];
            let parts: Vec<_> = (meshes.iter())
                .filter(|(_, m)| !m.indices.is_empty())
                .map(|(name, mesh)| GlbPart {
                    name: (*name).to_owned(),
                    mesh,
                    material: 0,
                })
                .collect();
            if parts.is_empty() {
                return Ok(None);
            }
            let triangles = parts.iter().map(|p| p.mesh.triangle_count()).sum::<usize>();
            // Le nom demande au rendu les cassures, les lits et le grain de la roche nue.
            let stone = GlbMaterial {
                name: "roche_nue".into(),
                base_color: [1.0; 4],
                metallic: 0.0,
                roughness: 0.92,
                texture_png: None,
            };
            let path = format!("{dir}/rocks_{cx}_{cz}.glb");
            Ok(Some((path, write_glb(&parts, &[stone])?, triangles)))
        },
    );
    for square in baked {
        let Some((path, glb, triangles)) = square? else {
            continue;
        };
        out.rock_triangles += triangles;
        out.files.push((path.clone(), glb));
        out.rocks.push(path);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Cave, Feature, TerrainRecipe};

    #[test]
    fn bake_writes_chunks_water_caves() {
        let recipe = TerrainRecipe {
            size: [512.0, 512.0],
            resolution: 4.0,
            features: vec![
                Feature::Lake {
                    center: [0.0, 0.0],
                    radius: 80.0,
                    depth: 6.0,
                },
                Feature::Cave {
                    points: vec![[100.0, 15.0, 100.0], [150.0, 10.0, 120.0]],
                    near: None,
                    radius: 5.0,
                    length: 50.0,
                },
            ],
            ..TerrainRecipe::default()
        };
        let t = recipe.generate().unwrap();
        let _ = Cave::validate(&t.caves[0]);
        let out = bake(
            &t,
            "baked/",
            &BakeOptions {
                chunk_size: 256.0,
                texture_size: 64,
                lods: 2,
                sea: false,
            },
        )
        .unwrap();
        assert_eq!(out.chunks.len(), 4);
        assert_eq!(
            out.chunks[0].lods,
            ["baked/chunk_0_0_lod0.glb", "baked/chunk_0_0_lod1.glb"]
        );
        assert_eq!(out.chunks[3].origin, [0.0, 0.0, 0.0]);
        assert_eq!(out.chunks[3].min, [0.0, 0.0]);
        assert!(out.water.is_some());
        assert_eq!(out.caves.len(), 1);
        assert_eq!(out.files.len(), 4 * 2 + 1 + 1 + 1);
        assert!(
            bake(
                &t,
                "x",
                &BakeOptions {
                    chunk_size: 1.0,
                    ..BakeOptions::default()
                }
            )
            .is_err()
        );
    }
}
