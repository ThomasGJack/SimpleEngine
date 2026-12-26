//! Phase 147 : prépare le moteur 3D sans bloquer la fenêtre.
//!
//! La première image 3D compile ses shaders : une à plusieurs secondes selon la machine. Android
//! ferme un jeu qui ne lit pas ses événements pendant 5 secondes, et Windows annonce qu'il ne
//! répond pas. Le moteur 3D est donc créé,
//! puis dessine une première image hors écran, sur un autre fil ; pendant ce temps la fenêtre
//! montre une barre d'attente et répond. L'attente dure aussi le temps de lire les modèles déjà
//! demandés par la scène ([`PATIENCE`] au plus) : ils n'arrivent pas en pleine partie.
//!
//! La barre et l'image hors écran passent dans la même file du GPU. Sur un téléphone lent, cette
//! image dure plusieurs secondes : la barre s'arrête alors ([`GpuTaken`]), et la fenêtre répond.

use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow};
use glam::Vec2;
use se_ecs::ComponentRegistry;
use se_ecs::world::World;
use se_render::{
    Camera2d, FrameStatus, GpuContext, ImageData, Renderer3d, Sprite, TextureId, WindowRenderer,
};

use crate::shader_cache::ShaderCache;
use crate::view3d::{self, SceneModels, WindowFrame};

/// Attente la plus longue des modèles avant chaque image de préparation, et nombre d'images : un
/// monde qui ne cesse d'arriver se joue quand même.
const PATIENCE: Duration = Duration::from_secs(20);
const ROUNDS: u32 = 3;
/// Attente la plus longue des réglages de la scène avant de compiler les shaders sans eux.
const SETTINGS_PATIENCE: Duration = Duration::from_secs(1);
/// Shaders compilés à la fois sur un téléphone. Sur un Galaxy S22, tous les cœurs ensemble
/// montaient à 2,8 Go, et le pilote fermait le jeu faute de mémoire.
const PHONE_SHADERS: usize = 2;

/// Délai avant d'enregistrer aussi les shaders compilés pendant le début de la partie.
const LATE_SHADERS: Duration = Duration::from_secs(40);

/// Le jeu tourne sur un téléphone, ou doit s'y comporter comme (`SE_WARMUP=1`, pour essayer) :
/// une seule fenêtre, et rien de long sur le fil des événements.
#[must_use]
pub fn like_a_phone() -> bool {
    cfg!(target_os = "android") || std::env::var_os("SE_WARMUP").is_some()
}

/// Moteur 3D prêt, et temps passé à compiler ses shaders avant de dessiner.
type Job = JoinHandle<Result<(Renderer3d, Duration)>>;

/// `true` tant que l'image hors écran occupe le GPU. Le verrou est tenu le temps de dessiner la
/// barre : aucune ne part juste après cette image, pour attendre derrière elle.
type GpuTaken = Arc<Mutex<bool>>;

/// Où passe le temps de l'écran d'attente.
#[derive(Default)]
struct Spent {
    engine: Duration,
    models: Duration,
    shaders: Duration,
    drawing: Duration,
}

impl Spent {
    fn report(&self, rounds: u32, backend: &str) -> String {
        let s = |d: Duration| d.as_secs_f32();
        format!(
            "ouverture 3D ({backend}) : {:.1} s, dont moteur {:.1} s, modèles {:.1} s, shaders {:.1} s, {rounds} images de préparation {:.1} s",
            s(self.engine + self.models + self.shaders + self.drawing),
            s(self.engine),
            s(self.models),
            s(self.shaders),
            s(self.drawing),
        )
    }
}

#[derive(Default)]
enum Step {
    #[default]
    Waiting,
    /// Création du moteur 3D et de ses shaders.
    Opening(Job, Instant),
    /// Le moteur est là : il faut une image de la scène à dessiner hors écran.
    NeedsFrame(Instant),
    /// Image de préparation, hors écran.
    Drawing(Job, Instant),
    Ready,
}

/// Préparation du moteur 3D d'une fenêtre.
#[derive(Default)]
pub struct Warmup {
    step: Step,
    /// Images de préparation dessinées, et ce que la scène contenait à la dernière.
    rounds: u32,
    drawn: (u32, usize),
    white: Option<TextureId>,
    turns: f32,
    /// La compilation des shaders est lancée.
    compiling: bool,
    gpu_taken: GpuTaken,
    /// Shaders gardés d'un lancement à l'autre (téléphone).
    kept: Arc<OnceLock<Option<ShaderCache>>>,
    spent: Spent,
}

impl Warmup {
    /// Avance la préparation, sans attendre un autre fil, et montre l'attente. `false` quand la
    /// scène de `world` peut être dessinée ; `dt` : durée de l'image précédente.
    ///
    /// # Errors
    /// Moteur 3D impossible à créer, ou première image impossible à dessiner.
    pub fn advance(
        &mut self,
        renderer: &mut WindowRenderer,
        (world, registry): (&mut World, &ComponentRegistry),
        models: &mut SceneModels,
        dt: Duration,
    ) -> Result<bool> {
        if matches!(self.step, Step::Ready) || !view3d::has_3d(world) {
            return Ok(false);
        }
        self.step = match std::mem::take(&mut self.step) {
            Step::Waiting => {
                let (gpu, format) = (renderer.gpu().clone(), renderer.format());
                if like_a_phone() {
                    se_render::limit_shader_threads(PHONE_SHADERS);
                }
                let shaders = Arc::clone(&self.kept);
                let open = move || {
                    let _ = shaders.set(ShaderCache::open(&gpu));
                    Ok((Renderer3d::new(&gpu, format)?, Duration::ZERO))
                };
                Step::Opening(spawn(open)?, Instant::now())
            }
            Step::Opening(job, since) if job.is_finished() => {
                renderer.set_3d(finish(job)?.0);
                self.spent.engine += since.elapsed();
                Step::NeedsFrame(Instant::now())
            }
            Step::NeedsFrame(since) => {
                if !self.compiling {
                    let anyway = since.elapsed() >= SETTINGS_PATIENCE;
                    self.compiling = models.begin_shaders(world, renderer, anyway)?;
                }
                if !models.settle(world, renderer)? && since.elapsed() <= PATIENCE {
                    Step::NeedsFrame(since)
                } else {
                    self.spent.models += since.elapsed();
                    // Ce qui est arrivé pendant l'image précédente se prépare aussi ici.
                    let content = (world.entities().count_spawned(), models.len());
                    if self.rounds == ROUNDS || (self.rounds > 0 && content == self.drawn) {
                        let backend = format!("{:?}", renderer.gpu().adapter.get_info().backend);
                        println!("{}", self.spent.report(self.rounds, &backend));
                        self.keep_shaders()?;
                        Step::Ready
                    } else {
                        self.rounds += 1;
                        self.drawn = content;
                        let frame =
                            view3d::extract_window(renderer, world, registry, 1.0, models, 0.0)?;
                        hidden_frame(renderer, frame, &self.gpu_taken)?
                    }
                }
            }
            Step::Drawing(job, since) if job.is_finished() => {
                let (three, compiling) = finish(job)?;
                self.gpu_taken = GpuTaken::default();
                renderer.set_3d(three);
                self.spent.shaders += compiling;
                self.spent.drawing += since.elapsed().saturating_sub(compiling);
                Step::NeedsFrame(Instant::now())
            }
            // Le moteur 3D est sur un autre fil : les modèles se lisent pendant ce temps.
            step => {
                models.look_ahead(world, true);
                step
            }
        };
        if matches!(self.step, Step::Ready) {
            return Ok(false);
        }
        self.draw_waiting(renderer, dt.as_secs_f32())?;
        std::thread::sleep(Duration::from_millis(15));
        Ok(true)
    }

    /// Enregistre les shaders compilés sur un autre fil, puis ceux que la partie a encore demandés.
    fn keep_shaders(&self) -> Result<()> {
        if !matches!(self.kept.get(), Some(Some(_))) {
            return Ok(());
        }
        let kept = Arc::clone(&self.kept);
        std::thread::Builder::new()
            .name("shaders gardés".to_owned())
            .spawn(move || {
                if let Some(Some(shaders)) = kept.get() {
                    shaders.save();
                    std::thread::sleep(LATE_SHADERS);
                    shaders.save();
                }
            })
            .context("fil d'enregistrement des shaders impossible à créer")?;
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
    fn draw_waiting(&mut self, renderer: &mut WindowRenderer, dt: f32) -> Result<FrameStatus> {
        let gpu_taken = Arc::clone(&self.gpu_taken);
        let taken = gpu_taken.lock().unwrap_or_else(PoisonError::into_inner);
        if *taken {
            return Ok(FrameStatus::Skipped);
        }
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

/// Dessine `frame` hors écran sur un autre fil, avec le moteur 3D de `renderer`. Sur un téléphone,
/// `gpu_taken` passe à `true` une fois les shaders prêts.
fn hidden_frame(
    renderer: &mut WindowRenderer,
    frame: WindowFrame,
    gpu_taken: &GpuTaken,
) -> Result<Step> {
    let mut three = renderer
        .take_3d()
        .context("moteur 3D absent pendant sa préparation")?;
    let gpu: GpuContext = renderer.gpu().clone();
    let size = renderer.size();
    let gpu_taken = Arc::clone(gpu_taken);
    let draw = move || {
        let phone = like_a_phone();
        let ready = || *gpu_taken.lock().unwrap_or_else(PoisonError::into_inner) = phone;
        let compiling = frame.warm_up(&gpu, &mut three, size, ready)?;
        Ok((three, compiling))
    };
    Ok(Step::Drawing(spawn(draw)?, Instant::now()))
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

fn spawn(job: impl FnOnce() -> Result<(Renderer3d, Duration)> + Send + 'static) -> Result<Job> {
    std::thread::Builder::new()
        .name("préparation 3D".to_owned())
        .spawn(job)
        .context("fil de préparation du moteur 3D impossible à créer")
}

fn finish(job: Job) -> Result<(Renderer3d, Duration)> {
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
