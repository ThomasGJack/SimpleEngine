//! Mode 2.5D : sprites dans un monde 3D éclairé par le soleil.
//!
//! Un sprite devient un modèle 3D dont la géométrie suit **exactement la silhouette** de ses
//! pixels opaques (une bande de quads par suite de pixels d'une ligne). Le moteur 3D
//! l'éclaire et lui fait projeter une ombre découpée comme l'image, sans test alpha.

use glam::{Mat4, Quat, Vec3};
use se_render::{ImageData, MaterialData, MeshData, ModelData, RenderError, Vertex3d};

/// Seuil d'opacité : un pixel plus transparent ne fait pas partie de la silhouette.
pub const ALPHA_CUTOFF: u8 = 128;

/// Orientation d'un sprite 2.5D face à la caméra.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Facing {
    /// Tourne autour de Y seulement (reste debout).
    Cylindrical,
    /// Fait toujours face à la caméra.
    Spherical,
    /// Garde la rotation donnée.
    Fixed,
}

/// Remplace la couleur des pixels transparents par celle d'un voisin opaque (évite un liseré
/// sombre quand le filtrage linéaire mélange un bord avec du transparent).
fn dilate(image: &ImageData) -> Result<ImageData, RenderError> {
    let (w, h) = (image.width(), image.height());
    let mut rgba = image.rgba().to_vec();
    for y in 0..h {
        for x in 0..w {
            let i = ((y * w + x) * 4) as usize;
            if rgba[i + 3] >= ALPHA_CUTOFF {
                continue;
            }
            let neighbor = [(1i64, 0i64), (-1, 0), (0, 1), (0, -1)]
                .iter()
                .filter_map(|(dx, dy)| {
                    let (nx, ny) = (i64::from(x) + dx, i64::from(y) + dy);
                    if nx < 0 || ny < 0 || nx >= i64::from(w) || ny >= i64::from(h) {
                        return None;
                    }
                    image.pixel(nx as u32, ny as u32)
                })
                .find(|p| p[3] >= ALPHA_CUTOFF);
            if let Some(p) = neighbor {
                rgba[i..i + 3].copy_from_slice(&p[..3]);
            }
        }
    }
    ImageData::from_rgba(w, h, rgba)
}

/// Modèle 3D d'un sprite 2.5D : silhouette de 1 m × 1 m, bas centré sur l'origine, face
/// vers +Z (à mettre à l'échelle avec la taille voulue). `None` si l'image est entièrement
/// transparente.
///
/// # Errors
/// Image invalide (ne devrait pas arriver).
pub fn billboard_model(image: &ImageData, name: &str) -> Result<Option<ModelData>, RenderError> {
    let (w, h) = (image.width(), image.height());
    let (fw, fh) = (w as f32, h as f32);
    // Normale penchée vers le haut : le sprite reçoit le soleil comme un objet debout, et
    // reste lisible quand le soleil est derrière la caméra.
    let normal = Vec3::new(0.0, 0.5, 0.866).normalize().to_array();
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    for y in 0..h {
        let mut x = 0;
        while x < w {
            let opaque = |x: u32| image.pixel(x, y).is_some_and(|p| p[3] >= ALPHA_CUTOFF);
            if !opaque(x) {
                x += 1;
                continue;
            }
            let start = x;
            while x < w && opaque(x) {
                x += 1;
            }
            let (u0, u1) = (start as f32 / fw, x as f32 / fw);
            let (v0, v1) = (y as f32 / fh, (y + 1) as f32 / fh);
            let (x0, x1) = (u0 - 0.5, u1 - 0.5);
            let (y_top, y_bottom) = (1.0 - v0, 1.0 - v1);
            let base = u32::try_from(vertices.len()).unwrap_or(u32::MAX);
            for (px, py, u, v) in [
                (x0, y_bottom, u0, v1),
                (x1, y_bottom, u1, v1),
                (x1, y_top, u1, v0),
                (x0, y_top, u0, v0),
            ] {
                vertices.push(Vertex3d {
                    position: [px, py, 0.0],
                    normal,
                    uv: [u, v],
                });
            }
            indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
        }
    }
    if vertices.is_empty() {
        return Ok(None);
    }
    Ok(Some(ModelData {
        notes: Vec::new(),
        lods: Vec::new(),
        origin: format!("sprite 2.5D « {name} »"),
        meshes: vec![MeshData {
            name: name.to_owned(),
            vertices,
            indices,
            material: 0,
            skin: Vec::new(),
            morph_targets: Vec::new(),
            detail: Vec::new(),
        }],
        materials: vec![MaterialData {
            name: name.to_owned(),
            base_color: [1.0; 4],
            base_color_texture: Some(0),
            metallic: 0.0,
            roughness: 0.9,
            emissive: [0.0; 3],
            maps: se_render::MaterialMaps::default(),
        }],
        images: vec![dilate(image)?],
        skeleton: se_render::Skeleton::default(),
    }))
}

/// Matrice d'un sprite 2.5D posé en `position` (bas du sprite), de taille `size` (mètres),
/// tourné selon `facing` vers `camera` (`rotation` = quaternion utilisé en mode `Fixed`).
#[must_use]
pub fn billboard_matrix(
    position: Vec3,
    size: [f32; 2],
    facing: Facing,
    rotation: Quat,
    camera: Vec3,
) -> Mat4 {
    let to_camera = camera - position;
    let rotation = match facing {
        Facing::Fixed => rotation,
        Facing::Cylindrical => Quat::from_rotation_y(to_camera.x.atan2(to_camera.z)),
        Facing::Spherical => {
            let yaw = to_camera.x.atan2(to_camera.z);
            let horizontal = (to_camera.x * to_camera.x + to_camera.z * to_camera.z).sqrt();
            let pitch = -to_camera.y.atan2(horizontal);
            Quat::from_rotation_y(yaw) * Quat::from_rotation_x(pitch)
        }
    };
    Mat4::from_scale_rotation_translation(Vec3::new(size[0], size[1], 1.0), rotation, position)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silhouette_merges_runs_and_skips_transparent() {
        // 3×2 : ligne du haut [opaque, opaque, vide], ligne du bas [vide, opaque, vide].
        let o = [200, 50, 50, 255];
        let t = [0, 0, 0, 0];
        let rgba = [o, o, t, t, o, t].concat();
        let img = ImageData::from_rgba(3, 2, rgba).unwrap();
        let model = billboard_model(&img, "test").unwrap().unwrap();
        let mesh = &model.meshes[0];
        assert_eq!(mesh.vertices.len(), 8, "deux suites → deux quads");
        let (min, max) = model.bounds().unwrap();
        assert!((min.x + 0.5).abs() < 1e-6 && (max.x - (2.0 / 3.0 - 0.5)).abs() < 1e-6);
        assert!(min.y.abs() < 1e-6 && (max.y - 1.0).abs() < 1e-6);
        // Pixel transparent voisin d'un opaque : couleur recopiée, alpha gardé.
        assert_eq!(model.images[0].pixel(2, 0), Some([200, 50, 50, 0]));
        let empty = ImageData::from_rgba(2, 2, vec![0; 16]).unwrap();
        assert!(billboard_model(&empty, "vide").unwrap().is_none());
    }

    #[test]
    fn cylindrical_faces_camera_and_stays_upright() {
        let m = billboard_matrix(
            Vec3::ZERO,
            [2.0, 3.0],
            Facing::Cylindrical,
            Quat::IDENTITY,
            Vec3::new(10.0, 5.0, 0.0),
        );
        let facing = m.transform_vector3(Vec3::Z).normalize();
        assert!((facing - Vec3::X).length() < 1e-5, "{facing}");
        let up = m.transform_vector3(Vec3::Y);
        assert!((up - Vec3::new(0.0, 3.0, 0.0)).length() < 1e-5);
        let s = billboard_matrix(
            Vec3::ZERO,
            [1.0, 1.0],
            Facing::Spherical,
            Quat::IDENTITY,
            Vec3::new(0.0, 5.0, 5.0),
        );
        let f = s.transform_vector3(Vec3::Z).normalize();
        assert!(
            (f - Vec3::new(0.0, 1.0, 1.0).normalize()).length() < 1e-5,
            "{f}"
        );
    }
}
