//! Phase 123 : décor vu par les effets. La fumée le contourne et les étincelles y
//! rebondissent, même hors de l'image (rien n'est lu à l'écran).

use std::sync::Arc;

use glam::{Quat, Vec3};

/// Obstacles pris en compte par effet (les plus proches de l'émetteur).
pub const MAX_EFFECT_OBSTACLES: usize = 96;
/// Points par côté du morceau de relief donné à un effet.
pub const GROUND_PATCH_SIDE: usize = 33;

/// Forme d'un obstacle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ObstacleShape {
    /// Boîte (demi-tailles).
    Box(Vec3),
    /// Sphère (rayon).
    Sphere(f32),
    /// Capsule verticale dans son repère.
    Capsule {
        /// Demi-hauteur de la partie droite.
        half_height: f32,
        /// Rayon.
        radius: f32,
    },
}

/// Objet solide que les effets ne traversent pas.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Obstacle {
    /// Centre dans le monde.
    pub center: Vec3,
    /// Orientation.
    pub rotation: Quat,
    /// Forme, en mètres.
    pub shape: ObstacleShape,
}

impl Obstacle {
    /// Rayon de la sphère englobante.
    #[must_use]
    pub fn radius(&self) -> f32 {
        match self.shape {
            ObstacleShape::Box(half) => half.length(),
            ObstacleShape::Sphere(r) => r,
            ObstacleShape::Capsule {
                half_height,
                radius,
            } => half_height + radius,
        }
    }

    /// Distance signée du point `p` à la surface (négative dedans).
    #[must_use]
    pub fn distance(&self, p: Vec3) -> f32 {
        let q = self.rotation.inverse() * (p - self.center);
        match self.shape {
            ObstacleShape::Box(half) => {
                let d = q.abs() - half;
                d.max(Vec3::ZERO).length() + d.max_element().min(0.0)
            }
            ObstacleShape::Sphere(r) => q.length() - r,
            ObstacleShape::Capsule {
                half_height,
                radius,
            } => (q - Vec3::Y * q.y.clamp(-half_height, half_height)).length() - radius,
        }
    }

    fn to_gpu(self) -> [[f32; 4]; 3] {
        let (kind, size) = match self.shape {
            ObstacleShape::Box(half) => (0.0, half),
            ObstacleShape::Sphere(r) => (1.0, Vec3::new(r, 0.0, 0.0)),
            ObstacleShape::Capsule {
                half_height,
                radius,
            } => (2.0, Vec3::new(radius, half_height, 0.0)),
        };
        [
            self.center.extend(kind).to_array(),
            size.extend(0.0).to_array(),
            self.rotation.inverse().normalize().to_array(),
        ]
    }
}

/// Morceau de relief sous un effet : grille carrée de hauteurs.
#[derive(Debug, Clone, PartialEq)]
pub struct GroundPatch {
    /// Effet concerné ([`crate::ParticleSystem::key`] ou [`crate::VolumeSystem::key`]).
    pub key: u64,
    /// Coin (x, z) de la grille.
    pub corner: [f32; 2],
    /// Écart entre deux points (m).
    pub spacing: f32,
    /// [`GROUND_PATCH_SIDE`]² hauteurs, rangées par z puis x.
    pub heights: Arc<[f32]>,
}

/// Taille en octets du tampon d'obstacles d'un effet.
pub(crate) const OBSTACLE_BYTES: u64 =
    ((3 * MAX_EFFECT_OBSTACLES + 1) * 16 + (GROUND_PATCH_SIDE * GROUND_PATCH_SIDE).div_ceil(4) * 16)
        as u64;

/// Obstacles d'un effet, prêts pour le GPU (voir `obstacles.wgsl`).
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct ObstacleSet {
    pub(crate) data: Vec<[f32; 4]>,
    pub(crate) count: u32,
}

impl ObstacleSet {
    /// Obstacles à moins de `reach` de `center`, les plus proches d'abord.
    pub(crate) fn gather(
        obstacles: &[Obstacle],
        ground: Option<&GroundPatch>,
        center: Vec3,
        reach: f32,
    ) -> Self {
        let mut near: Vec<(f32, &Obstacle)> = obstacles
            .iter()
            .filter(|o| o.center.is_finite() && o.rotation.is_finite())
            .map(|o| (o.center.distance(center) - o.radius(), o))
            .filter(|(d, _)| *d < reach)
            .collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        near.truncate(MAX_EFFECT_OBSTACLES);
        let mut data: Vec<[f32; 4]> = near.iter().flat_map(|(_, o)| o.to_gpu()).collect();
        match ground.filter(|g| g.heights.len() == GROUND_PATCH_SIDE * GROUND_PATCH_SIDE) {
            Some(g) => {
                data.push([
                    g.corner[0],
                    g.corner[1],
                    g.spacing.max(1e-3),
                    GROUND_PATCH_SIDE as f32,
                ]);
                data.extend(g.heights.chunks(4).map(|c| {
                    let mut v = [0.0; 4];
                    v[..c.len()].copy_from_slice(c);
                    v
                }));
            }
            None => data.push([0.0; 4]),
        }
        Self {
            data,
            count: near.len() as u32,
        }
    }
}

/// Sous-tampon de stockage pour [`ObstacleSet`].
pub(crate) fn obstacle_buffer(device: &wgpu::Device) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("se_render.effect_obstacles"),
        size: OBSTACLE_BYTES,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distances_follow_the_formula() {
        let cube = Obstacle {
            center: Vec3::new(1.0, 0.0, 0.0),
            rotation: Quat::from_rotation_y(std::f32::consts::FRAC_PI_4),
            shape: ObstacleShape::Box(Vec3::ONE),
        };
        // Le coin du cube tourné de 45° est à √2 du centre.
        assert!((cube.distance(Vec3::new(3.0, 0.0, 0.0)) - (2.0 - 2f32.sqrt())).abs() < 1e-5);
        assert!((cube.distance(Vec3::new(1.0, 0.0, 0.0)) + 1.0).abs() < 1e-6);
        let capsule = Obstacle {
            center: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            shape: ObstacleShape::Capsule {
                half_height: 1.0,
                radius: 0.5,
            },
        };
        assert!((capsule.distance(Vec3::new(0.0, 3.0, 0.0)) - 1.5).abs() < 1e-6);
    }

    #[test]
    fn set_keeps_the_nearest_and_fits_its_buffer() {
        let many: Vec<Obstacle> = (0..300)
            .map(|i| Obstacle {
                center: Vec3::new(300.0 - i as f32, 0.0, 0.0),
                rotation: Quat::IDENTITY,
                shape: ObstacleShape::Sphere(0.5),
            })
            .collect();
        let ground = GroundPatch {
            key: 1,
            corner: [0.0; 2],
            spacing: 1.0,
            heights: vec![0.0; GROUND_PATCH_SIDE * GROUND_PATCH_SIDE].into(),
        };
        let set = ObstacleSet::gather(&many, Some(&ground), Vec3::ZERO, 1000.0);
        assert_eq!(set.count as usize, MAX_EFFECT_OBSTACLES);
        assert_eq!(set.data[0][0], 1.0);
        assert_eq!((set.data.len() * 16) as u64, OBSTACLE_BYTES);
        assert_eq!(ObstacleSet::gather(&many, None, Vec3::ZERO, 10.0).count, 10);
    }
}
