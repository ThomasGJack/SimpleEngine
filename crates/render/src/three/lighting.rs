//! Éclairage de la phase 20, côté CPU : lumières ponctuelles, cascades d'ombre du soleil,
//! faces des ombres ponctuelles, grille de sondes de GI, et modèle jour / nuit.

use super::lamp::LampShape;
use glam::{DVec3, Mat4, Vec3};

use super::Camera3d;
use super::shadow_pages::{PAGE, PageWindow};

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
    /// Projection × vue de la lumière, pour toute la carte.
    pub view_proj: Mat4,
    /// Fin de la cascade, en mètres devant la caméra.
    pub far: f32,
    /// Taille d'un texel de la carte, en mètres (biais).
    pub texel: f32,
    /// Place de la carte sur la grille du monde vue du soleil.
    pub window: PageWindow,
}

/// Ce que les cascades suivent en plus de la caméra.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CascadeAnchors {
    /// Phase 113 : origine de l'image. Les cartes restent calées sur la même grille du monde
    /// quand elle se déplace.
    pub origin: DVec3,
    /// Phase 193 : distance (m) du visage le plus proche devant la caméra. La première carte
    /// s'arrête juste derrière lui, d'où l'ombre d'un nez ou d'une paupière.
    pub face: Option<f32>,
}

/// Texels du côté d'une carte pour une résolution demandée : la fenêtre avance par carrés
/// entiers, il lui en faut un de plus que la vue (voir [`super::shadow_pages`]).
#[must_use]
pub fn cascade_side(resolution: u32) -> u32 {
    (resolution.max(1).div_ceil(PAGE) + 1) * PAGE
}

/// Direction de la lumière pour la cascade `index`, par petits pas : un soleil qui tourne avec
/// l'heure ne fait pas refaire toutes les cartes à chaque image. L'ombre d'un objet de 20 m de haut
/// avance d'un centimètre par pas dans la première cascade, et d'un texel au plus dans les
/// suivantes. Leurs pas n'ont pas de multiple commun : elles ne se refont pas ensemble.
fn light_step(dir: Vec3, index: usize) -> Vec3 {
    let dir = dir.normalize_or(Vec3::NEG_Y);
    let step = 5e-4 * 1.7f32.powi(index as i32);
    ((dir / step).round() * step).normalize_or(dir)
}

/// Découpe `[near, distance]` en `count` cascades (répartition logarithmique / linéaire
/// mélangée). Chaque carte contient la sphère du morceau de vue, calée sur une grille du monde :
/// les ombres ne « scintillent » pas quand la caméra bouge, et ce qui est déjà dessiné sert
/// encore. Le résultat ne dépend pas des images précédentes.
///
/// `resolution` : texels du diamètre de cette sphère. `scene_radius` : les objets hors champ,
/// jusqu'à cette distance vers le soleil, projettent quand même leur ombre.
#[must_use]
pub fn cascades(
    camera: &Camera3d,
    aspect: f32,
    light_dir: Vec3,
    (distance, count, resolution): (f32, usize, u32),
    scene_radius: f32,
    anchors: &CascadeAnchors,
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
    let sun = |i: usize| {
        let dir = light_step(light_dir, i);
        let up = if dir.cross(Vec3::Y).length_squared() < 1e-6 {
            Vec3::Z
        } else {
            Vec3::Y
        };
        glam::camera::rh::view::look_at_mat4(Vec3::ZERO, dir, up)
    };
    let forward = (camera.target - camera.position).normalize_or(Vec3::NEG_Z);
    let tan_v = (camera.fov_y * 0.5).tan();
    // Écart à l'axe d'un coin de l'image, à un mètre, au carré.
    let wide = tan_v * tan_v * (1.0 + aspect.max(1e-4).powi(2));
    (0..count)
        .map(|i| {
            let (n, f) = (split(i), split(i + 1));
            // Plus petite sphère qui contient le morceau de pyramide. Son rayon ne dépend pas
            // de l'orientation, au bit près : tourner la tête ne refait pas les cartes.
            let middle = ((n + f) * 0.5 * (1.0 + wide)).min(f);
            let radius = ((f - middle).powi(2) + f * f * wide).sqrt().max(0.5);
            let center = camera.position + forward * middle;
            let (window, view_proj) = PageWindow::around(
                (center, radius),
                sun(i),
                resolution,
                scene_radius,
                anchors.origin,
            );
            Cascade {
                view_proj,
                far: f,
                texel: radius * 2.0 / resolution.max(1) as f32,
                window,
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
    fn a_turning_sun_changes_few_maps_at_once() {
        let camera = Camera3d::look_at(Vec3::new(0.0, 2.0, 5.0), Vec3::ZERO);
        // Une journée de 20 minutes, à 60 images par seconde.
        let sun = |image: usize| {
            let turn = image as f32 / (20.0 * 60.0 * 60.0) * std::f32::consts::TAU + 0.9;
            Vec3::new(turn.cos(), -turn.sin(), 0.3).normalize()
        };
        let maps = |image| {
            let split = (150.0, 4, 2048);
            cascades(
                &camera,
                1.6,
                sun(image),
                split,
                50.0,
                &CascadeAnchors::default(),
            )
        };
        let (images, mut changed) = (600, 0);
        let mut before = maps(0);
        for image in 1..images {
            let now = maps(image);
            changed += (now.iter().zip(&before))
                .filter(|(a, b)| a.view_proj != b.view_proj)
                .count();
            before = now;
            for i in 0..4 {
                let off = light_step(sun(image), i).angle_between(sun(image));
                assert!(off < 5e-4 * 1.7f32.powi(i as i32), "{off}");
            }
        }
        assert!(
            changed > 0 && changed * 4 < images * 4,
            "{changed} cartes refaites"
        );
    }

    #[test]
    fn cascades_cover_increasing_distances_and_contain_camera_slice() {
        let cam = Camera3d::look_at(Vec3::new(0.0, 5.0, 10.0), Vec3::ZERO);
        let list = cascades(
            &cam,
            16.0 / 9.0,
            Vec3::new(-0.4, -1.0, -0.3),
            (60.0, 4, 2048),
            30.0,
            &CascadeAnchors::default(),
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
    fn a_cascade_contains_its_part_of_the_view_whatever_the_way_it_looks() {
        let (aspect, sun) = (16.0 / 9.0, Vec3::new(-0.4, -1.0, -0.3));
        let eye = Vec3::new(3.0, 5.0, 10.0);
        let mut first: Option<Vec<Cascade>> = None;
        for turn in 0..16 {
            let a = turn as f32 * 0.41;
            let ahead = Vec3::new(a.cos(), (a * 1.7).sin() * 0.8, a.sin()).normalize();
            let cam = Camera3d::look_at(eye, eye + ahead);
            let list = cascades(
                &cam,
                aspect,
                sun,
                (60.0, 3, 2048),
                30.0,
                &CascadeAnchors::default(),
            );
            let unseen = (cam.projection(aspect) * cam.view()).inverse();
            let mut from = cam.near;
            for c in &list {
                for d in [from, c.far] {
                    for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                        let way = unseen.project_point3(Vec3::new(x, y, 0.5)) - eye;
                        let p = eye + way * (d / way.dot(ahead));
                        let q = c.view_proj.project_point3(p);
                        assert!(q.truncate().abs().max_element() <= 1.001, "{q}");
                        assert!((0.0..=1.0).contains(&q.z), "{q}");
                    }
                }
                from = c.far;
            }
            // Même finesse au bit près, condition pour garder une carte.
            let known = first.get_or_insert_with(|| list.clone());
            assert!(known.iter().zip(&list).all(|(a, b)| a.texel == b.texel));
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
