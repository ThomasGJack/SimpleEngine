//! Phase 147 : prépare le moteur 3D sans bloquer la fenêtre.
//!
//! La première image 3D compile ses shaders : une à plusieurs secondes selon la machine. Android
//! ferme un jeu qui ne lit pas ses événements pendant 5 secondes, et Windows annonce qu'il ne
//! répond pas. Le moteur 3D est donc créé,
//! puis dessine une première image hors écran, sur un autre fil ; pendant ce temps la fenêtre
//! montre une barre d'attente et répond.

use std::thread::JoinHandle;

use anyhow::{Context, Result, anyhow};
use glam::Vec2;
use se_render::{
    Camera2d, FrameStatus, GpuContext, ImageData, Renderer3d, Sprite, TextureId, WindowRenderer,
};

use crate::view3d::WindowFrame;

/// Le jeu tourne sur un téléphone, ou doit s'y comporter comme (`SE_WARMUP=1`, pour essayer) :
/// une seule fenêtre, et rien de long sur le fil des événements.
#[must_use]
pub fn like_a_phone() -> bool {
    cfg!(target_os = "android") || std::env::var_os("SE_WARMUP").is_some()
}

type Job = JoinHandle<Result<Renderer3d>>;

#[derive(Default)]
enum Step {
    #[default]
    Waiting,
    /// Création du moteur 3D et de ses shaders.
    Opening(Job),
    /// Le moteur est là : il faut une image de la scène à dessiner hors écran.
    NeedsFrame,
    /// Première image, hors écran.
    Drawing(Job),
    Ready,
}

/// Ce que la fenêtre doit faire pour cette image.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WarmupState {
    /// Montrer l'attente ([`Warmup::draw_waiting`]).
    Busy,
    /// Lire la scène et la donner à [`Warmup::first_frame`].
    NeedsFrame,
    /// Dessiner normalement.
    Ready,
}

/// Préparation du moteur 3D d'une fenêtre.
#[derive(Default)]
pub struct Warmup {
    step: Step,
    white: Option<TextureId>,
    turns: f32,
}

impl Warmup {
    /// Avance la préparation, sans jamais attendre.
    ///
    /// # Errors
    /// Moteur 3D impossible à créer, ou première image impossible à dessiner.
    pub fn advance(&mut self, renderer: &mut WindowRenderer) -> Result<WarmupState> {
        self.step = match std::mem::take(&mut self.step) {
            Step::Waiting => {
                let (gpu, format) = (renderer.gpu().clone(), renderer.format());
                Step::Opening(spawn(move || Ok(Renderer3d::new(&gpu, format)?))?)
            }
            Step::Opening(job) if job.is_finished() => {
                renderer.set_3d(finish(job)?);
                Step::NeedsFrame
            }
            Step::Drawing(job) if job.is_finished() => {
                renderer.set_3d(finish(job)?);
                Step::Ready
            }
            step => step,
        };
        Ok(match self.step {
            Step::NeedsFrame => WarmupState::NeedsFrame,
            Step::Ready => WarmupState::Ready,
            Step::Waiting | Step::Opening(_) | Step::Drawing(_) => WarmupState::Busy,
        })
    }

    /// Dessine `frame` hors écran sur un autre fil, avec le moteur 3D de `renderer`.
    ///
    /// # Errors
    /// Moteur 3D absent, ou fil impossible à créer.
    pub fn first_frame(&mut self, renderer: &mut WindowRenderer, frame: WindowFrame) -> Result<()> {
        let mut three = renderer
            .take_3d()
            .context("moteur 3D absent pendant sa préparation")?;
        let gpu: GpuContext = renderer.gpu().clone();
        let size = renderer.size();
        self.step = Step::Drawing(spawn(move || {
            frame.warm_up(&gpu, &mut three, size)?;
            Ok(three)
        })?);
        Ok(())
    }

    /// Le GPU a été perdu : tout est à refaire.
    pub fn gpu_lost(&mut self) {
        *self = Self::default();
    }

    /// Barre d'attente ; `dt` : secondes depuis l'image précédente.
    ///
    /// # Errors
    /// Erreur GPU.
    pub fn draw_waiting(&mut self, renderer: &mut WindowRenderer, dt: f32) -> Result<FrameStatus> {
        let white = match self.white {
            Some(id) => id,
            None => {
                let image = ImageData::from_rgba(1, 1, vec![255; 4])?;
                *self.white.insert(renderer.load_texture(&image)?)
            }
        };
        self.turns = (self.turns + dt.min(0.1) * 0.6).fract();
        Ok(renderer.render(&Camera2d::default(), &waiting_bar(white, self.turns))?)
    }
}

/// Barre où un trait va et vient ; `turns` de 0 à 1 pour un aller-retour.
fn waiting_bar(white: TextureId, turns: f32) -> [Sprite; 2] {
    const BAR: Vec2 = Vec2::new(3.0, 0.08);
    const MARK: Vec2 = Vec2::new(0.6, 0.08);
    let side = 1.0 - 4.0 * (turns - 0.5).abs();
    let x = side * (BAR.x - MARK.x) / 2.0;
    let mut back = Sprite::new(white, Vec2::ZERO, BAR);
    back.color = [1.0, 1.0, 1.0, 0.15];
    [back, Sprite::new(white, Vec2::new(x, 0.0), MARK)]
}

fn spawn(job: impl FnOnce() -> Result<Renderer3d> + Send + 'static) -> Result<Job> {
    std::thread::Builder::new()
        .name("préparation 3D".to_owned())
        .spawn(job)
        .context("fil de préparation du moteur 3D impossible à créer")
}

fn finish(job: Job) -> Result<Renderer3d> {
    job.join()
        .map_err(|_| anyhow!("la préparation du moteur 3D s'est arrêtée"))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mark_stays_inside_the_bar() {
        for step in 0..=20 {
            let [back, mark] = waiting_bar(TextureId(0), step as f32 / 20.0);
            let reach = mark.position.x.abs() + mark.size.x / 2.0;
            assert!(reach <= back.size.x / 2.0 + 1e-5, "étape {step} : {reach}");
        }
    }
}
