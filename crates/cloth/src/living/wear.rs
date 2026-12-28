//! Vêtement porté : une coupe, les os qui la mènent et la peau qu'elle touche au départ.

use std::sync::Arc;

use glam::{Mat4, Vec3};
use se_render::SkinVertex;

use super::{Body, Shape, bone_of};

/// Pièce prête à être portée.
#[derive(Debug, Clone)]
pub struct Wear {
    /// Coupe.
    pub shape: Arc<Shape>,
    /// Os de chaque sommet du maillage fin.
    pub skin: Arc<Vec<SkinVertex>>,
    /// Triangle de peau le plus proche de chaque sommet au repos ; vide sans corps.
    pub starts: Arc<Vec<u32>>,
    /// Pièce portée juste dessous, dans la même tenue.
    pub under: Option<usize>,
}

impl Wear {
    /// Pièce de la coupe `shape`, posée au repos sur `body`. Sans `skin`, chaque sommet prend
    /// les os de la peau la plus proche.
    #[must_use]
    pub fn new(
        shape: Arc<Shape>,
        body: Option<&Body>,
        skin: Option<Vec<SkinVertex>>,
        under: Option<usize>,
    ) -> Self {
        let starts = body.map_or_else(Vec::new, |b| {
            shape.rest.iter().map(|p| b.closest(&b.rest, *p)).collect()
        });
        let fixed = SkinVertex {
            joints: [0; 4],
            weights: [1.0, 0.0, 0.0, 0.0],
        };
        let mut skin = skin.unwrap_or_else(|| {
            (shape.rest.iter())
                .map(|p| body.map_or(fixed, |b| b.lend(*p)))
                .collect()
        });
        skin.resize(shape.rest.len(), fixed);
        Self {
            shape,
            skin: Arc::new(skin),
            starts: Arc::new(starts),
            under,
        }
    }

    /// Sommets menés par les os seuls.
    #[must_use]
    pub fn posed(&self, bones: &[Mat4]) -> Vec<Vec3> {
        (self.skin.iter().zip(&self.shape.rest))
            .map(|(skin, p)| bone_of(skin, bones).transform_point3(*p))
            .collect()
    }
}
