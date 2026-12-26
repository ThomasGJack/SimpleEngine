//! Petits films de visage : un personnage en gros plan dit sa réplique, une image par instant demandé.
//! Même rendu et mêmes calculs que dans le jeu.

use anyhow::Result;
use glam::{Mat4, Vec3};
use se_character::{Character, Figure, FilmAsk};

use crate::character_view::CharacterRenderer;
use crate::face_view::Face;

/// Studio : un rendu gardé d'un film à l'autre.
pub struct FaceStudio(CharacterRenderer);

impl FaceStudio {
    /// Studio qui lit les pièces dans `asset_root`.
    #[must_use]
    pub fn new(asset_root: impl Into<std::path::PathBuf>) -> Self {
        Self(CharacterRenderer::new(asset_root))
    }

    /// Dessine chaque instant de `ask` et passe son image à `each`.
    ///
    /// # Errors
    /// Rendu impossible, ou erreur de `each`.
    pub fn film(
        &mut self,
        character: &Character,
        figure: Option<&Figure>,
        ask: &FilmAsk,
        mut each: impl FnMut(usize, se_render::ImageData) -> Result<()>,
    ) -> Result<()> {
        let height = character.proportions.taille;
        let target = Vec3::new(0.0, 1.655 * height, 0.0);
        let angle = ask.turn.to_radians();
        let camera = se_render::Camera3d {
            fov_y: 19f32.to_radians(),
            ..se_render::Camera3d::look_at(
                target + Vec3::new(angle.sin(), 0.04, angle.cos()) * 1.1 * height,
                target,
            )
        };
        let start = ask.speech.as_ref().map_or(0.0, |lip| lip.start);
        let mut face = Face::still(ask.speech.as_ref(), Some(&ask.expression), start);
        if ask.instants.len() > 1 {
            face = face.alive(5);
        }
        for (k, now) in ask.instants.iter().enumerate() {
            let image = self.0.render_faces(
                ask.size,
                &[(character.clone(), Mat4::IDENTITY, None)],
                &[Some(face.clone())],
                (figure, None, Some(camera)),
                *now,
            )?;
            each(k, image)?;
        }
        Ok(())
    }
}
