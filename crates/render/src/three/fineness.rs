//! Finesse utile des textures d'un modèle.
//!
//! Une carte graphique ne lit une image qu'à la finesse de l'écran : à dix mètres, les détails d'un
//! millimètre d'un mur ne servent à rien, et occupent les trois quarts de sa mémoire. On mesure donc
//! sur la géométrie combien de pixels d'image couvrent un mètre ; avec la distance, cela donne le
//! niveau que l'écran peut montrer, image par image. Un bois répété cent fois et une enseigne
//! unique du même modèle n'ont ainsi pas le même besoin.

use glam::{Vec2, Vec3};

use super::maps::UvPlace;
use super::model::{MeshData, ModelData};

/// Triangles mesurés par maillage au plus.
const MOST: usize = 4096;
/// Part de la surface, la plus étirée, qui peut être un peu moins nette.
const STRETCHED: f32 = 0.02;
/// Niveaux d'écart au plus entre deux images d'un modèle.
const MOST_SHIFT: u8 = 8;

/// Besoin des images d'un modèle.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct Fineness {
    /// Pixels d'image par mètre du modèle, pour l'image la plus fine.
    pub(crate) density: f32,
    /// Niveaux de retard de chaque image sur la plus fine : elle se réduit plus tard.
    pub(crate) behind: Vec<u8>,
}

impl Fineness {
    pub(crate) fn of(model: &ModelData) -> Self {
        let radius = (model.bounds()).map_or(0.0, |(lo, hi)| (hi - lo).length() * 0.5);
        let mut found = vec![f32::INFINITY; model.images.len()];
        for mesh in &model.meshes {
            let Some(material) = model.materials.get(mesh.material) else {
                continue;
            };
            let maps = &material.maps;
            let color = material.base_color_texture.map(|i| (i, maps.color_place));
            let others = [maps.normal, maps.surface, maps.emissive];
            let others = others.into_iter().flatten().map(|m| (m.image, m.place));
            for (image, place) in color.into_iter().chain(others) {
                let (Some(density), Some(data)) = (found.get_mut(image), model.images.get(image))
                else {
                    continue;
                };
                let side = Vec2::new(data.width() as f32, data.height() as f32);
                let measured = density_of(mesh, &place, side);
                let measured = measured.unwrap_or(side.max_element() / (4.0 * radius).max(1e-3));
                *density = density.min(measured);
            }
        }
        // Une image que rien ne lit peut se réduire tout de suite.
        let used = || found.iter().copied().filter(|d| d.is_finite());
        let density = used().fold(0.0, f32::max);
        let behind = (found.iter())
            .map(|d| {
                (density / d.max(1e-6))
                    .log2()
                    .ceil()
                    .clamp(0.0, f32::from(MOST_SHIFT)) as u8
            })
            .collect();
        Self { density, behind }
    }

    /// Niveau de l'image `index` quand le modèle est au niveau `level`.
    pub(crate) fn level(&self, index: usize, level: u8) -> u8 {
        level.saturating_sub(self.behind.get(index).copied().unwrap_or(0))
    }
}

/// Pixels d'image par mètre de `mesh`, là où l'image est le plus étirée. `None` : non mesurable.
fn density_of(mesh: &MeshData, place: &UvPlace, side: Vec2) -> Option<f32> {
    let triangles = mesh.indices.as_chunks::<3>().0;
    let step = triangles.len().div_ceil(MOST).max(1);
    let mut found: Vec<(f32, f32)> = Vec::new();
    let mut surface = 0.0;
    for t in triangles.iter().step_by(step) {
        let corner = |i: u32| {
            let v = mesh.vertices.get(i as usize)?;
            let uv = match place.set {
                0 => v.uv,
                _ => mesh.detail.get(i as usize)?.uv,
            };
            Some((Vec3::from(v.position), Vec2::from(place.apply(uv)) * side))
        };
        let ((p0, u0), (p1, u1), (p2, u2)) = (corner(t[0])?, corner(t[1])?, corner(t[2])?);
        let (a, b) = (p1 - p0, p2 - p0);
        let length = a.length();
        let area = a.cross(b).length();
        if length <= 1e-6 || area <= 1e-12 {
            continue;
        }
        // Repère plat du triangle : combien de pixels d'image pour un mètre, dans chaque sens.
        let along = b.dot(a) / length;
        let height = area / length;
        let x = (u1 - u0) / length;
        let y = (u2 - u0 - x * along) / height;
        let (xx, yy, xy) = (x.length_squared(), y.length_squared(), x.dot(y));
        let spread = ((xx - yy).powi(2) + 4.0 * xy * xy).sqrt();
        let most = ((xx + yy + spread) * 0.5).max(0.0).sqrt();
        let least = ((xx + yy - spread) * 0.5).max(0.0).sqrt();
        // Une seule couleur sur tout le triangle.
        if most * area.sqrt() < 1.0 {
            continue;
        }
        // La carte suit un étirement jusqu'à huit fois.
        found.push((least.max(most / 8.0), area));
        surface += area;
    }
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut seen = 0.0;
    (found.iter())
        .find(|(_, area)| {
            seen += area;
            seen >= surface * STRETCHED
        })
        .map(|(density, _)| *density)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::three::maps::TextureMap;
    use crate::{ImageData, MaterialData};

    #[test]
    fn a_repeated_image_shrinks_before_a_unique_one() {
        let mut model = ModelData::cuboid([2.0, 2.0, 2.0], [1.0; 4]);
        model.images = (0..2)
            .map(|_| ImageData::from_rgba(256, 256, vec![200; 256 * 256 * 4]).unwrap())
            .collect();
        let material: &mut MaterialData = &mut model.materials[0];
        material.base_color_texture = Some(0);
        material.maps.color_place = UvPlace::new(0, [0.0; 2], 0.0, [8.0; 2]);
        material.maps.normal = Some(TextureMap {
            image: 1,
            place: UvPlace::default(),
        });
        let found = Fineness::of(&model);
        // 256 pixels répétés 8 fois sur une face.
        let face = (model.meshes[0].vertices.iter())
            .map(|v| v.position[0])
            .fold(0.0, f32::max)
            * 2.0;
        let expected = 256.0 * 8.0 / face;
        assert!(
            (found.density / expected - 1.0).abs() < 0.01,
            "{found:?} {expected}"
        );
        assert_eq!(found.behind, vec![0, 3]);
        assert_eq!((found.level(0, 4), found.level(1, 4)), (4, 1));
    }
}
