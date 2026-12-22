//! Poses suivies (casque, mains) et rendu stéréo : une vue et une projection par œil.
//!
//! Conventions du moteur : Y vers le haut, 1 unité = 1 m, regard vers −Z. Projections
//! asymétriques à la manière d'OpenXR (quatre demi-angles par œil), profondeur 0..1 (wgpu).

use glam::{Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};

/// Position et orientation d'un objet suivi.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct XrPose {
    /// Position (m).
    pub position: Vec3,
    /// Orientation.
    pub orientation: Quat,
}

impl Default for XrPose {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl XrPose {
    /// À l'origine, regard vers −Z.
    pub const IDENTITY: Self = Self {
        position: Vec3::ZERO,
        orientation: Quat::IDENTITY,
    };

    /// Pose à `position`, tournée de `yaw` radians autour de Y.
    #[must_use]
    pub fn at(position: Vec3, yaw: f32) -> Self {
        Self {
            position,
            orientation: Quat::from_rotation_y(yaw),
        }
    }

    /// Direction du regard (−Z local).
    #[must_use]
    pub fn forward(&self) -> Vec3 {
        self.orientation * Vec3::NEG_Z
    }

    /// Direction de droite (+X local).
    #[must_use]
    pub fn right(&self) -> Vec3 {
        self.orientation * Vec3::X
    }

    /// Cap (rad, 0 = vers −Z, positif vers la gauche comme `Transform3d`).
    #[must_use]
    pub fn yaw(&self) -> f32 {
        let f = self.forward();
        (-f.x).atan2(-f.z)
    }

    /// Cette pose (exprimée dans `parent`) ramenée dans le repère du monde.
    #[must_use]
    pub fn in_space(&self, parent: &Self) -> Self {
        Self {
            position: parent.position + parent.orientation * self.position,
            orientation: (parent.orientation * self.orientation).normalize(),
        }
    }

    /// Matrice monde de l'objet.
    #[must_use]
    pub fn matrix(&self) -> Mat4 {
        Mat4::from_rotation_translation(self.orientation, self.position)
    }

    /// Nombres finis et quaternion utilisable.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.position.is_finite()
            && self.orientation.is_finite()
            && (self.orientation.length() - 1.0).abs() < 0.1
    }
}

/// Champ de vision d'un œil : quatre demi-angles (rad) depuis l'axe du regard. Gauche et
/// bas sont négatifs, comme dans OpenXR.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct EyeFov {
    /// Bord gauche (rad, négatif).
    pub left: f32,
    /// Bord droit (rad).
    pub right: f32,
    /// Bord haut (rad).
    pub up: f32,
    /// Bord bas (rad, négatif).
    pub down: f32,
}

impl EyeFov {
    /// Champ symétrique de `horizontal` × `vertical` degrés.
    #[must_use]
    pub fn symmetric(horizontal_deg: f32, vertical_deg: f32) -> Self {
        let h = (horizontal_deg * 0.5).to_radians();
        let v = (vertical_deg * 0.5).to_radians();
        Self {
            left: -h,
            right: h,
            up: v,
            down: -v,
        }
    }

    /// Champ typique d'un casque récent pour l'œil `eye` (un peu plus large côté tempe).
    #[must_use]
    pub fn typical(eye: Eye) -> Self {
        let (inner, outer) = (48f32.to_radians(), 54f32.to_radians());
        let (left, right) = match eye {
            Eye::Left => (-outer, inner),
            Eye::Right => (-inner, outer),
        };
        Self {
            left,
            right,
            up: 50f32.to_radians(),
            down: -55f32.to_radians(),
        }
    }

    /// Projection perspective asymétrique (main droite, profondeur 0..1).
    #[must_use]
    pub fn projection(&self, near: f32, far: f32) -> Mat4 {
        let l = self.left.tan();
        let r = self.right.tan();
        let u = self.up.tan();
        let d = self.down.tan();
        let w = r - l;
        let h = u - d;
        Mat4::from_cols_array(&[
            2.0 / w,
            0.0,
            0.0,
            0.0,
            0.0,
            2.0 / h,
            0.0,
            0.0,
            (r + l) / w,
            (u + d) / h,
            far / (near - far),
            -1.0,
            0.0,
            0.0,
            near * far / (near - far),
            0.0,
        ])
    }
}

/// Œil gauche ou droit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Eye {
    /// Œil gauche.
    Left,
    /// Œil droit.
    Right,
}

/// Une vue d'œil prête pour le rendu.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EyeView {
    /// Œil.
    pub eye: Eye,
    /// Pose de l'œil dans le monde.
    pub pose: XrPose,
    /// Champ de vision.
    pub fov: EyeFov,
    /// Matrice de vue (monde → œil).
    pub view: Mat4,
    /// Matrice de projection.
    pub projection: Mat4,
}

impl EyeView {
    /// Vue-projection combinée.
    #[must_use]
    pub fn view_projection(&self) -> Mat4 {
        self.projection * self.view
    }
}

/// Distance interpupillaire par défaut (m).
pub const DEFAULT_IPD: f32 = 0.063;

/// Les deux vues d'un casque à `head` (pose du milieu des yeux dans le monde), séparées de
/// `ipd` mètres. Un casque OpenXR fournit ses propres poses et champs par œil ; ce calcul
/// sert au casque simulé et au mode écran.
#[must_use]
pub fn eye_views(head: &XrPose, ipd: f32, fovs: [EyeFov; 2], near: f32, far: f32) -> [EyeView; 2] {
    [Eye::Left, Eye::Right].map(|eye| {
        let (offset, fov) = match eye {
            Eye::Left => (-ipd * 0.5, fovs[0]),
            Eye::Right => (ipd * 0.5, fovs[1]),
        };
        let pose = XrPose {
            position: head.position + head.right() * offset,
            orientation: head.orientation,
        };
        eye_view(eye, pose, fov, near, far)
    })
}

/// Vue d'un œil à `pose` dans le monde (pose et champ donnés par le runtime du casque).
#[must_use]
pub fn eye_view(eye: Eye, pose: XrPose, fov: EyeFov, near: f32, far: f32) -> EyeView {
    EyeView {
        eye,
        pose,
        fov,
        view: pose.matrix().inverse(),
        projection: fov.projection(near, far),
    }
}

/// Rectangle de rendu (pixels).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Viewport {
    /// Coin haut-gauche X.
    pub x: u32,
    /// Coin haut-gauche Y.
    pub y: u32,
    /// Largeur.
    pub width: u32,
    /// Hauteur.
    pub height: u32,
}

/// Côte à côte dans une image `width` × `height` (miroir sur l'écran du PC, captures,
/// casques sans tableau de textures) : œil gauche à gauche.
#[must_use]
pub fn side_by_side(width: u32, height: u32) -> [Viewport; 2] {
    let half = width / 2;
    [
        Viewport {
            x: 0,
            y: 0,
            width: half,
            height,
        },
        Viewport {
            x: half,
            y: 0,
            width: width - half,
            height,
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec4;

    fn ndc(m: Mat4, p: Vec3) -> Vec3 {
        let c = m * Vec4::new(p.x, p.y, p.z, 1.0);
        c.truncate() / c.w
    }

    #[test]
    fn symmetric_projection_maps_frustum_edges() {
        let fov = EyeFov::symmetric(90.0, 90.0);
        let m = fov.projection(0.1, 100.0);
        // Point au bord droit à 10 m : x = 1 ; au plan proche : profondeur 0, au loin : 1.
        assert!((ndc(m, Vec3::new(10.0, 0.0, -10.0)).x - 1.0).abs() < 1e-4);
        assert!(ndc(m, Vec3::new(0.0, 0.0, -0.1)).z.abs() < 1e-4);
        assert!((ndc(m, Vec3::new(0.0, 0.0, -100.0)).z - 1.0).abs() < 1e-4);
    }

    #[test]
    fn asymmetric_projection_keeps_its_edges() {
        let fov = EyeFov::typical(Eye::Left);
        let m = fov.projection(0.05, 500.0);
        let edge = Vec3::new(fov.right.tan() * 5.0, fov.down.tan() * 5.0, -5.0);
        let p = ndc(m, edge);
        assert!((p.x - 1.0).abs() < 1e-4 && (p.y + 1.0).abs() < 1e-4, "{p}");
    }

    #[test]
    fn eyes_are_separated_along_head_right() {
        let head = XrPose::at(Vec3::new(2.0, 1.7, 0.0), std::f32::consts::FRAC_PI_2);
        let views = eye_views(
            &head,
            0.064,
            [EyeFov::symmetric(100.0, 100.0); 2],
            0.05,
            100.0,
        );
        let gap = views[1].pose.position - views[0].pose.position;
        assert!((gap.length() - 0.064).abs() < 1e-5);
        // Tête tournée de 90° à gauche (regard vers −X) : sa droite est vers −Z.
        assert!(gap.normalize().distance(Vec3::NEG_Z) < 1e-4, "{gap}");
        // Un point droit devant la tête est au centre de l'image (à l'écart des yeux près).
        let ahead = head.position + head.forward() * 10.0;
        let p = ndc(views[0].view_projection(), ahead);
        assert!(p.x.abs() < 0.01 && p.y.abs() < 1e-4, "{p}");
    }

    #[test]
    fn pose_in_space_and_side_by_side() {
        let parent = XrPose::at(Vec3::new(10.0, 0.0, 0.0), std::f32::consts::PI);
        let child = XrPose::at(Vec3::new(0.0, 1.0, -1.0), 0.0).in_space(&parent);
        assert!(child.position.distance(Vec3::new(10.0, 1.0, 1.0)) < 1e-5);
        assert!((child.yaw().abs() - std::f32::consts::PI).abs() < 1e-4);
        let [a, b] = side_by_side(2881, 1600);
        assert_eq!((a.width, b.x, b.width), (1440, 1440, 1441));
    }
}
