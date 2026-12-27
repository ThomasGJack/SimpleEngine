//! Éclairage de la phase 20, côté CPU : lumières ponctuelles, cascades d'ombre du soleil,
//! faces des ombres ponctuelles, grille de sondes de GI, et modèle jour / nuit.

use super::lamp::LampShape;
use glam::{DVec3, Mat4, Vec3};

use super::Camera3d;

/// Nombre maximal de lumières ponctuelles du chemin de la phase 20 (sans Myriade, et
/// captures des sondes). Avec Myriade (phase 71), toutes passent.
pub const MAX_POINT_LIGHTS: usize = 16;
/// Nombre maximal de lumières ponctuelles ombrées par cubemap (réglage
/// `myriade.shadow_maps` ; 4 sans Myriade).
pub const MAX_SHADOWED_POINT_LIGHTS: usize = 16;
/// Nombre maximal de cascades du soleil.
pub const MAX_CASCADES: usize = 4;
/// Nombre maximal de sondes de GI.
pub const MAX_GI_PROBES: u32 = 256;

/// Lampe : ampoule qui rayonne partout, ou projecteur, panneau, tube et profil mesuré selon
/// `shape` (phase 121).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PointLight {
    /// Position dans le monde.
    pub position: Vec3,
    /// Couleur RGB linéaire.
    pub color: Vec3,
    /// Intensité (multiplie `color`).
    pub intensity: f32,
    /// Portée en mètres (la lumière s'éteint doucement à cette distance).
    pub range: f32,
    /// Ombres portées (cubemap d'ombre).
    pub shadows: bool,
    /// Forme et orientation.
    pub shape: LampShape,
    /// Un objet lumineux montre déjà cette lampe dans la scène (panneau, tube) : l'image de
    /// référence et « ultra » prennent sa lumière au lieu de celle-ci.
    pub modelled: bool,
}

impl Default for PointLight {
    fn default() -> Self {
        Self {
            position: Vec3::new(0.0, 2.0, 0.0),
            color: Vec3::new(1.0, 0.8, 0.55),
            intensity: 8.0,
            range: 8.0,
            shadows: true,
            shape: LampShape::default(),
            modelled: false,
        }
    }
}

/// Sonde de réflexion : point d'où la scène est vue pour les reflets.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ReflectionProbe {
    /// Position dans le monde.
    pub position: Vec3,
}

/// Une cascade : matrice lumière et distance de fin (le long de l'axe de la caméra).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cascade {
    /// Projection × vue de la lumière.
    pub view_proj: Mat4,
    /// Fin de la cascade, en mètres devant la caméra.
    pub far: f32,
    /// Taille d'un texel de la carte, en mètres (biais).
    pub texel: f32,
    /// Centre de la carte (aligné sur les texels), en mètres.
    pub center: Vec3,
    /// Demi-côté de la carte, en mètres.
    pub radius: f32,
}

/// Phase 95 — Tamis : stabilité des cascades lointaines. À partir de la cascade `from`,
/// la carte est agrandie de `margin` (1,25 = 25 %) et garde son centre (`anchors`) tant
/// que le morceau de vue y tient : sa matrice ne change pas quand la caméra bouge un peu,
/// et l'ombre en cache peut être réutilisée.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CascadeAnchors {
    /// Derniers centres retenus, par cascade (information ; le calcul ne dépend pas de
    /// l'historique, pour qu'une même caméra donne toujours la même matrice).
    pub centers: [Option<Vec3>; MAX_CASCADES],
    /// Première cascade stabilisée.
    pub from: usize,
    /// Agrandissement des cartes stabilisées (1 = aucun).
    pub margin: f32,
    /// Phase 113 : origine de l'image. Les cartes restent calées sur la même grille du monde
    /// quand elle se déplace.
    pub origin: DVec3,
    /// Phase 193 : distance (m) du visage le plus proche devant la caméra. La première carte
    /// s'arrête juste derrière lui, d'où l'ombre d'un nez ou d'une paupière.
    pub face: Option<f32>,
}

impl Default for CascadeAnchors {
    fn default() -> Self {
        Self {
            centers: [None; MAX_CASCADES],
            from: MAX_CASCADES,
            margin: 1.0,
            origin: DVec3::ZERO,
            face: None,
        }
    }
}

/// Découpe `[near, distance]` en `count` cascades (répartition logarithmique / linéaire
/// mélangée) et ajuste chaque carte au morceau de vue, avec alignement sur les texels
/// (les ombres ne « scintillent » pas quand la caméra bouge).
///
/// `scene_radius` agrandit le volume vers le soleil : les objets hors champ projettent
/// quand même leur ombre.
#[must_use]
#[cfg(test)]
pub fn cascades(
    camera: &Camera3d,
    aspect: f32,
    light_dir: Vec3,
    (distance, count, resolution): (f32, usize, u32),
    scene_radius: f32,
) -> Vec<Cascade> {
    cascades_anchored(
        camera,
        aspect,
        light_dir,
        (distance, count, resolution),
        scene_radius,
        &mut CascadeAnchors::default(),
    )
}

/// Comme [`cascades`], avec les cascades lointaines stabilisées par `anchors` (mis à jour).
/// Le centre est aussi aligné en profondeur et le recul vers le soleil arrondi : deux
/// images de même situation donnent exactement la même matrice.
#[must_use]
pub fn cascades_anchored(
    camera: &Camera3d,
    aspect: f32,
    light_dir: Vec3,
    (distance, count, resolution): (f32, usize, u32),
    scene_radius: f32,
    anchors: &mut CascadeAnchors,
) -> Vec<Cascade> {
    let count = count.clamp(1, MAX_CASCADES);
    let near = camera.near.max(0.01);
    let far = distance.min(camera.far).max(near * 2.0);
    let lambda = 0.7;
    let regular = |i: usize, near: f32, count: usize| -> f32 {
        let t = i as f32 / count as f32;
        let log = near * (far / near).powf(t);
        let lin = near + (far - near) * t;
        lambda * log + (1.0 - lambda) * lin
    };
    // Par paliers de 15 % : la carte ne change pas à chaque pas de la caméra.
    let face = (anchors.face.filter(|_| count > 1))
        .map(|d| 1.15f32.powf(((d.max(0.1) + 0.25).ln() / 1.15f32.ln()).ceil()))
        .filter(|end| *end < regular(1, near, count));
    let split = |i: usize| match face {
        Some(_) if i == 0 => near,
        Some(end) => regular(i - 1, end, count - 1),
        None => regular(i, near, count),
    };
    let dir = light_dir.normalize_or(Vec3::NEG_Y);
    let up = if dir.cross(Vec3::Y).length_squared() < 1e-6 {
        Vec3::Z
    } else {
        Vec3::Y
    };
    let forward = (camera.target - camera.position).normalize_or(Vec3::NEG_Z);
    let cam_up = if forward.cross(camera.up).length_squared() < 1e-8 {
        Vec3::Z
    } else {
        camera.up
    };
    let right = forward.cross(cam_up).normalize();
    let true_up = right.cross(forward);
    let tan_v = (camera.fov_y * 0.5).tan();
    let tan_h = tan_v * aspect.max(1e-4);
    (0..count)
        .map(|i| {
            let (n, f) = (split(i), split(i + 1));
            // Sphère englobant le morceau de pyramide : taille constante quand la caméra tourne.
            let mut corners = Vec::with_capacity(8);
            for d in [n, f] {
                let c = camera.position + forward * d;
                for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                    corners.push(c + right * (sx * tan_h * d) + true_up * (sy * tan_v * d));
                }
            }
            let center = corners.iter().copied().sum::<Vec3>() / 8.0;
            let needed = corners
                .iter()
                .map(|p| p.distance(center))
                .fold(0.0f32, f32::max)
                .max(0.5);
            let stable = i >= anchors.from && anchors.margin > 1.0;
            let radius = if stable {
                needed * anchors.margin
            } else {
                needed
            };
            let res = resolution.max(1) as f32;
            let texel = radius * 2.0 / res;
            // Cascades stabilisées : le centre est aligné sur une grille grossière (pas = marge
            // libre, multiple d'un texel) au lieu de dépendre de l'historique. La matrice ne
            // change que quand la caméra franchit une case, et une même position de caméra
            // redonne toujours exactement la même matrice (retour arrière, undo, capture).
            let step = if stable {
                (((radius - needed) / texel).floor() * texel).max(texel)
            } else {
                texel
            };
            // Alignement du centre sur la grille, dans le repère de la lumière (profondeur
            // comprise : la matrice ne bouge que par pas entiers).
            let light_view = glam::camera::rh::view::look_at_mat4(Vec3::ZERO, dir, up);
            let mut ls = light_view.transform_point3(center);
            // Place de l'origine de l'image dans une case de la grille du monde.
            let far = light_view
                .as_dmat4()
                .transform_vector3(anchors.origin)
                .rem_euclid(DVec3::splat(f64::from(step)))
                .as_vec3();
            ls += far;
            if stable {
                ls.x = (ls.x / step).round() * step;
                ls.y = (ls.y / step).round() * step;
                ls.z = (ls.z / step).round() * step;
            } else {
                ls.x = (ls.x / texel).floor() * texel;
                ls.y = (ls.y / texel).floor() * texel;
                ls.z = (ls.z / texel).floor() * texel;
            }
            ls -= far;
            let center = light_view.inverse().transform_point3(ls);
            anchors.centers[i] = stable.then_some(center);
            // Recul vers le soleil arrondi au rayon : un objet qui bouge au bord de la scène
            // ne change pas la matrice à chaque image.
            let back = ((radius + scene_radius.max(radius)) / radius).ceil() * radius;
            let eye = center - dir * back;
            let view = glam::camera::rh::view::look_at_mat4(eye, center, up);
            let proj = glam::camera::rh::proj::directx::orthographic(
                -radius,
                radius,
                -radius,
                radius,
                0.0,
                back + radius,
            );
            Cascade {
                view_proj: proj * view,
                far: f,
                texel,
                center,
                radius,
            }
        })
        .collect()
}

/// Faces d'une cubemap dans l'ordre +X, −X, +Y, −Y, +Z, −Z : (avant, droite, haut) de
/// l'image, selon la convention des cubemaps Vulkan / WebGPU (ligne 0 en haut).
pub const CUBE_FACES: [(Vec3, Vec3, Vec3); 6] = [
    (Vec3::X, Vec3::NEG_Z, Vec3::Y),
    (Vec3::NEG_X, Vec3::Z, Vec3::Y),
    (Vec3::Y, Vec3::X, Vec3::NEG_Z),
    (Vec3::NEG_Y, Vec3::X, Vec3::Z),
    (Vec3::Z, Vec3::X, Vec3::Y),
    (Vec3::NEG_Z, Vec3::NEG_X, Vec3::Y),
];

/// Vue d'une face de cubemap (repère miroir, comme l'exigent les cubemaps).
fn cube_view(position: Vec3, (forward, right, up): (Vec3, Vec3, Vec3)) -> Mat4 {
    Mat4::from_cols(
        glam::Vec4::new(right.x, up.x, -forward.x, 0.0),
        glam::Vec4::new(right.y, up.y, -forward.y, 0.0),
        glam::Vec4::new(right.z, up.z, -forward.z, 0.0),
        glam::Vec4::new(
            -right.dot(position),
            -up.dot(position),
            forward.dot(position),
            1.0,
        ),
    )
}

/// Matrices des 6 faces d'une cubemap vue de `position` (90°), dans l'ordre de
/// [`CUBE_FACES`]. Sert aux ombres ponctuelles et aux sondes (GI, réflexion).
#[must_use]
pub fn cube_faces(position: Vec3, near: f32, far: f32) -> [Mat4; 6] {
    let near = near.max(1e-3);
    let proj = glam::camera::rh::proj::directx::perspective(
        std::f32::consts::FRAC_PI_2,
        1.0,
        near,
        far.max(near * 2.0),
    );
    CUBE_FACES.map(|face| proj * cube_view(position, face))
}

/// Matrices des 6 faces d'une ombre ponctuelle de portée `range`.
#[must_use]
pub fn point_faces(position: Vec3, range: f32) -> [Mat4; 6] {
    cube_faces(position, 0.05, range.max(0.1))
}

/// Grille régulière de sondes de GI couvrant une boîte.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProbeGrid {
    /// Position de la sonde (0, 0, 0).
    pub origin: Vec3,
    /// Écart entre sondes sur chaque axe.
    pub spacing: Vec3,
    /// Nombre de sondes par axe.
    pub counts: [u32; 3],
}

impl ProbeGrid {
    /// Grille couvrant `(min, max)` avec un écart proche de `spacing`, au plus
    /// [`MAX_GI_PROBES`] sondes.
    #[must_use]
    pub fn fit(min: Vec3, max: Vec3, spacing: f32) -> Self {
        // Les sondes restent un peu au-dessus du sol (pas enterrées).
        let min = min + Vec3::new(0.0, 0.5, 0.0);
        let max = max.max(min + Vec3::splat(0.1)) + Vec3::new(0.0, 1.0, 0.0);
        let extent = max - min;
        let mut spacing = spacing.max(0.5);
        loop {
            let counts =
                [extent.x, extent.y, extent.z].map(|e| ((e / spacing).ceil() as u32).clamp(2, 16));
            if counts.iter().product::<u32>() <= MAX_GI_PROBES {
                let step = extent / Vec3::from(counts.map(|c| c as f32));
                // Au centre des cellules : posées sur les bords, les sondes d'une pièce fermée
                // seraient toutes dans ses murs ou dehors.
                return Self {
                    origin: min + step * 0.5,
                    spacing: step,
                    counts,
                };
            }
            spacing *= 1.25;
        }
    }

    /// Nombre total de sondes.
    #[must_use]
    pub fn len(&self) -> u32 {
        self.counts.iter().product()
    }

    /// `true` si la grille est vide (n'arrive pas avec [`Self::fit`]).
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Position de la sonde `index` (x varie le plus vite, puis z, puis y).
    #[must_use]
    pub fn position(&self, index: u32) -> Vec3 {
        let [cx, _, cz] = self.counts;
        let x = index % cx;
        let z = (index / cx) % cz;
        let y = index / (cx * cz);
        self.origin + self.spacing * Vec3::new(x as f32, y as f32, z as f32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cascades_cover_increasing_distances_and_contain_camera_slice() {
        let cam = Camera3d::look_at(Vec3::new(0.0, 5.0, 10.0), Vec3::ZERO);
        let list = cascades(
            &cam,
            16.0 / 9.0,
            Vec3::new(-0.4, -1.0, -0.3),
            (60.0, 4, 2048),
            30.0,
        );
        assert_eq!(list.len(), 4);
        assert!(list.windows(2).all(|w| w[0].far < w[1].far));
        // Le point visé (à ~11 m) tombe dans une cascade.
        let p = Vec3::ZERO;
        let inside = list.iter().any(|c| {
            let v = c.view_proj * p.extend(1.0);
            v.x.abs() <= 1.0 && v.y.abs() <= 1.0 && (0.0..=1.0).contains(&v.z)
        });
        assert!(inside);
    }

    #[test]
    fn anchored_far_cascades_keep_their_matrix_while_the_camera_moves_a_little() {
        let dir = Vec3::new(-0.4, -1.0, -0.3);
        let mut anchors = CascadeAnchors {
            from: 2,
            margin: 1.2,
            ..CascadeAnchors::default()
        };
        let at = |x: f32| Camera3d::look_at(Vec3::new(x, 5.0, 10.0), Vec3::new(x, 0.0, 0.0));
        let params = (60.0, 3, 2048);
        let a = cascades_anchored(&at(0.0), 16.0 / 9.0, dir, params, 30.0, &mut anchors);
        let b = cascades_anchored(&at(0.5), 16.0 / 9.0, dir, params, 30.0, &mut anchors);
        // La cascade lointaine ne bouge pas, la proche suit la caméra.
        assert_eq!(a[2].view_proj, b[2].view_proj);
        assert_ne!(a[0].view_proj, b[0].view_proj);
        // Même situation : exactement la même matrice (cache possible).
        let c = cascades_anchored(&at(0.5), 16.0 / 9.0, dir, params, 30.0, &mut anchors);
        assert_eq!(b[0].view_proj, c[0].view_proj);
        // Grand déplacement : la cascade lointaine suit.
        let d = cascades_anchored(&at(40.0), 16.0 / 9.0, dir, params, 30.0, &mut anchors);
        assert_ne!(c[2].view_proj, d[2].view_proj);
        // Retour à la position de départ après un détour : mêmes matrices qu'au début.
        let e = cascades_anchored(&at(0.0), 16.0 / 9.0, dir, params, 30.0, &mut anchors);
        for (x, y) in a.iter().zip(&e) {
            assert_eq!(x.view_proj, y.view_proj);
        }
    }

    #[test]
    fn cube_faces_follow_cubemap_convention() {
        let faces = cube_faces(Vec3::ZERO, 0.1, 10.0);
        for (i, (fwd, right, up)) in CUBE_FACES.iter().enumerate() {
            let p = faces[i] * (*fwd * 3.0 + *right * 1.0 + *up * 0.5).extend(1.0);
            let ndc = p.truncate() / p.w;
            assert!(
                ndc.x > 0.2 && ndc.y > 0.1 && (0.0..=1.0).contains(&ndc.z),
                "face {i} : {ndc}"
            );
        }
        // +X : la droite de l'image est −Z (sc = −rz).
        assert_eq!(CUBE_FACES[0].1, Vec3::NEG_Z);
    }

    #[test]
    fn point_faces_see_their_axis() {
        let faces = point_faces(Vec3::ZERO, 10.0);
        for (i, dir) in [
            Vec3::X,
            Vec3::NEG_X,
            Vec3::Y,
            Vec3::NEG_Y,
            Vec3::Z,
            Vec3::NEG_Z,
        ]
        .iter()
        .enumerate()
        {
            let c = faces[i] * (*dir * 3.0).extend(1.0);
            let ndc = c.truncate() / c.w;
            assert!(ndc.x.abs() < 1e-4 && ndc.y.abs() < 1e-4, "face {i} : {ndc}");
        }
    }

    #[test]
    fn probe_grid_is_bounded() {
        let g = ProbeGrid::fit(Vec3::splat(-100.0), Vec3::splat(100.0), 1.0);
        assert!(g.len() <= MAX_GI_PROBES && g.len() >= 8);
        let last = g.position(g.len() - 1);
        let edge = last + g.spacing * 0.5;
        assert!(
            (edge - Vec3::new(100.0, 101.0, 100.0)).length() < 1e-3,
            "{last}"
        );
    }
}
