//! Petits films de visage : un personnage en gros plan dit sa réplique, une image par instant demandé.
//! Même rendu et mêmes calculs que dans le jeu.

use anyhow::Result;
use glam::{Mat4, Vec3};
use se_character::{Character, Figure, FilmAsk};

use crate::character_view::CharacterRenderer;
use crate::face_view::Face;

/// Points calculés par pixel, sur chaque côté : un cil ou un poil de sourcil est plus fin qu'un pixel,
/// et une image seule ne peut pas compter sur les précédentes pour le lisser, comme le fait le jeu.
const FINE: u32 = 2;

/// Réduit une image `FINE` fois, en moyennant la lumière et non les valeurs codées.
fn reduced(
    image: &se_render::ImageData,
    (width, height): (u32, u32),
) -> Result<se_render::ImageData> {
    let light: Vec<f32> = (0..256).map(|v| (v as f32 / 255.0).powf(2.2)).collect();
    let (from, row) = (image.rgba(), (width * FINE * 4) as usize);
    let count = (FINE * FINE) as f32;
    let mut out = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            for channel in 0..4usize {
                let mut sum = 0.0;
                for dy in 0..FINE {
                    for dx in 0..FINE {
                        let at = (y * FINE + dy) as usize * row + (x * FINE + dx) as usize * 4;
                        sum += light[usize::from(from[at + channel])];
                    }
                }
                out.push(((sum / count).powf(1.0 / 2.2) * 255.0).round() as u8);
            }
        }
    }
    Ok(se_render::ImageData::from_rgba(width, height, out)?)
}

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
                (ask.size.0 * FINE, ask.size.1 * FINE),
                &[(character.clone(), Mat4::IDENTITY, None)],
                &[Some(face.clone())],
                (figure, None, Some(camera)),
                *now,
            )?;
            each(k, reduced(&image, ask.size)?)?;
        }
        Ok(())
    }
}
