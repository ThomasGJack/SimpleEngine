//! Phase 147 : prépare le moteur 3D sans bloquer la fenêtre.
//!
//! La première image 3D compile ses shaders : une à plusieurs secondes selon la machine. Android
//! ferme un jeu qui ne lit pas ses événements pendant 5 secondes, et Windows annonce qu'il ne
//! répond pas. Le moteur 3D est donc créé,
//! puis dessine une première image hors écran, sur un autre fil ; pendant ce temps la fenêtre
//! montre l'écran de chargement ([`crate::loading`]) et répond. L'attente dure aussi le temps de lire les modèles déjà
//! demandés par la scène ([`PATIENCE`] au plus) : ils n'arrivent pas en pleine partie.
//!
//! La barre et l'image hors écran passent dans la même file du GPU. Sur un téléphone lent, cette
//! image dure plusieurs secondes : la barre s'arrête alors ([`GpuTaken`]), et la fenêtre répond.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow};
use se_ecs::ComponentRegistry;
use se_ecs::world::World;
use se_loading::{Loading, Unit, Wait, steps};
use se_render::{GpuContext, Renderer3d, ShaderCount, WindowRenderer};

use crate::shader_cache::ShaderCache;
use crate::view3d::{self, SceneModels, Sent, WindowFrame};
use se_core::beside;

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
type Job = beside::Job<Result<(Box<Renderer3d>, Duration)>>;

/// Moteur 3D rendu avec les modèles qu'il vient de recevoir.
type Sending = beside::Job<Result<(Box<Renderer3d>, Vec<Sent>)>>;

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
    /// Shaders et modèles en route vers le GPU.
    Sending(Sending, Instant),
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
    /// Compte des shaders du moteur 3D, et ce qu'il valait au début de ce chargement.
    shaders: Option<ShaderCount>,
    before: (u32, u32),
    /// L'image de préparation a ses shaders : elle se dessine.
    compiled: Arc<AtomicBool>,
    /// La compilation des shaders est lancée.
    compiling: bool,
    gpu_taken: GpuTaken,
    /// Shaders gardés d'un lancement à l'autre (téléphone).
    kept: Arc<OnceLock<Option<ShaderCache>>>,
    spent: Spent,
}

impl Warmup {
    /// Avance la préparation, sans attendre un autre fil, et la compte dans `loading`. `false`
    /// quand la scène de `world` peut être dessinée. `wait` : ce que l'écran attend ; `hold` : la
    /// scène n'est pas finie (le jeu la construit encore).
    ///
    /// # Errors
    /// Moteur 3D impossible à créer, ou première image impossible à dessiner.
    pub fn advance(
        &mut self,
        renderer: &mut WindowRenderer,
        (world, registry): (&mut World, &ComponentRegistry),
        models: &mut SceneModels,
        loading: &mut Loading,
        (wait, hold): (Wait, bool),
    ) -> Result<bool> {
        if matches!(self.step, Step::Ready) || !view3d::has_3d(world) {
            return Ok(false);
        }
        self.step = match std::mem::take(&mut self.step) {
            Step::Waiting => {
                let (gpu, format) = (renderer.gpu().clone(), renderer.format());
                #[cfg(not(target_arch = "wasm32"))]
                if like_a_phone() {
                    se_render::limit_shader_threads(PHONE_SHADERS);
                }
                let shaders = Arc::clone(&self.kept);
                let open = move || {
                    let _ = shaders.set(ShaderCache::open(&gpu));
                    Ok((Renderer3d::boxed(&gpu, format)?, Duration::ZERO))
                };
                loading.start(steps::ENGINE);
                Step::Opening(spawn(open)?, Instant::now())
            }
            Step::Opening(job, since) if job.is_finished() => {
                renderer.set_3d(finish(job)?.0);
                self.spent.engine += since.elapsed();
                Step::NeedsFrame(Instant::now())
            }
            Step::NeedsFrame(since) => {
                loading.finish(steps::ENGINE);
                loading.start(steps::MODELS);
                loading.start(steps::SHADERS);
                let mut plan = None;
                if !self.compiling {
                    // Une page joue seule : sa scène est déjà là, réglages compris. Attendre
                    // laisserait un grand modèle figer la page avant la demande des shaders.
                    let anyway = cfg!(target_os = "wasi") || since.elapsed() >= SETTINGS_PATIENCE;
                    let shaders = renderer.gpu_and_renderer_3d()?.1.shader_count();
                    self.before = shaders.read();
                    self.shaders = Some(shaders);
                    plan = models.plan_shaders(world, renderer, anyway)?;
                    self.compiling = plan.is_some();
                }
                let patience = match wait {
                    Wait::All => PATIENCE,
                    Wait::Essential => Duration::ZERO,
                };
                let patient = since.elapsed() <= patience;
                if (patient || hold || plan.is_some())
                    && let Some(delivery) = models.delivery(plan)
                {
                    // Une page n'a qu'un fil : lire les modèles ici retiendrait la demande des
                    // shaders. Ils attendent le tour suivant.
                    if !cfg!(target_os = "wasi") {
                        models.look_ahead(world, true);
                    }
                    let gpu = renderer.gpu().clone();
                    let mut three = taken_3d(renderer)?;
                    let send = move || {
                        let sent = delivery.send(&gpu, &mut three);
                        Ok((three, sent))
                    };
                    self.step = Step::Sending(spawn(send)?, since);
                    return Ok(true);
                }
                let settled = models.settle(world, renderer)?;
                self.count(models, loading);
                if hold || (!settled && patient) {
                    Step::NeedsFrame(since)
                } else {
                    loading.finish(steps::MODELS);
                    self.spent.models += since.elapsed();
                    // Ce qui est arrivé pendant l'image précédente se prépare aussi ici.
                    let content = (world.entities().count_spawned(), models.len());
                    if self.rounds == ROUNDS || (self.rounds > 0 && content == self.drawn) {
                        let backend = format!("{:?}", renderer.gpu().adapter.get_info().backend);
                        println!("{}", self.spent.report(self.rounds, &backend));
                        loading.finish(steps::PREPARE);
                        self.keep_shaders()?;
                        Step::Ready
                    } else {
                        self.rounds += 1;
                        self.drawn = content;
                        let frame =
                            view3d::extract_window(renderer, world, registry, 1.0, models, 0.0)?;
                        self.compiled.store(false, Ordering::Release);
                        let signs = (&self.gpu_taken, &self.compiled);
                        hidden_frame(renderer, frame, signs)?
                    }
                }
            }
            Step::Sending(job, since) if job.is_finished() => {
                let (three, sent) = finish(job)?;
                renderer.set_3d(three);
                models.delivered(sent);
                self.count(models, loading);
                Step::NeedsFrame(since)
            }
            Step::Drawing(job, since) if job.is_finished() && !page::is_busy() => {
                let (three, compiling) = finish(job)?;
                self.gpu_taken = GpuTaken::default();
                renderer.set_3d(three);
                self.spent.shaders += compiling;
                self.spent.drawing += since.elapsed().saturating_sub(compiling);
                loading.finish(steps::SHADERS);
                loading.start(steps::PREPARE);
                Step::NeedsFrame(Instant::now())
            }
            // Le moteur 3D est sur un autre fil : les modèles se lisent pendant ce temps.
            step => {
                models.look_ahead(world, true);
                self.count(models, loading);
                if matches!(step, Step::Drawing(..)) && self.compiled.load(Ordering::Acquire) {
                    loading.finish(steps::SHADERS);
                    loading.start(steps::PREPARE);
                }
                step
            }
        };
        Ok(!matches!(self.step, Step::Ready))
    }

    /// Enregistre les shaders compilés sur un autre fil, puis ceux que la partie a encore demandés.
    fn keep_shaders(&self) -> Result<()> {
        if !matches!(self.kept.get(), Some(Some(_))) {
            return Ok(());
        }
        let kept = Arc::clone(&self.kept);
        beside::spawn("shaders gardés", move || {
            if let Some(Some(shaders)) = kept.get() {
                shaders.save();
                std::thread::sleep(LATE_SHADERS);
                shaders.save();
            }
        })
        .context("fil d'enregistrement des shaders impossible à créer")?;
        Ok(())
    }

    /// Modèles lus et shaders prêts.
    fn count(&self, models: &SceneModels, loading: &mut Loading) {
        let (done, asked) = models.models_count();
        if asked > 0 {
            let total = Some(asked as f64);
            loading.count(steps::MODELS, Unit::Items, done as f64, total);
        }
        let Some(shaders) = &self.shaders else {
            return;
        };
        let (done, asked) = shaders.read();
        let (done, asked) = (done - self.before.0, asked - self.before.1);
        if asked > 0 {
            let (done, total) = (f64::from(done), Some(f64::from(asked)));
            loading.count(steps::SHADERS, Unit::Items, done, total);
        }
    }

    /// La fenêtre passe à une autre scène : ses modèles et ses shaders se préparent à leur tour,
    /// avec le moteur 3D déjà ouvert.
    pub fn next_scene(&mut self) {
        if matches!(self.step, Step::Ready | Step::NeedsFrame(_)) {
            self.step = Step::NeedsFrame(Instant::now());
        }
        self.rounds = 0;
        self.drawn = (0, 0);
        self.compiling = false;
        self.spent = Spent::default();
    }

    /// Dessine l'écran d'attente avec `draw`, sauf si une image de préparation occupe tout le
    /// GPU d'un téléphone : la fenêtre se figerait derrière elle.
    ///
    /// # Errors
    /// Celle de `draw`.
    pub fn draw_between(&self, draw: impl FnOnce() -> Result<()>) -> Result<()> {
        let taken = self
            .gpu_taken
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if *taken { Ok(()) } else { draw() }
    }

    /// Le GPU a été perdu : tout est à refaire.
    pub fn gpu_lost(&mut self) {
        *self = Self::default();
    }
}

/// Dans une page (phase 214), le navigateur prépare ensemble les programmes d'une image entière au
/// lieu d'un par un (`crates/page/web/cadre.js`).
#[cfg(target_os = "wasi")]
pub(crate) mod page {
    use js_sys::wasm_bindgen::JsValue;

    fn call(name: &str, args: &[JsValue]) -> Option<JsValue> {
        let found = js_sys::Reflect::get(&js_sys::global(), &name.into()).ok()?;
        let args: js_sys::Array = args.iter().collect();
        js_sys::Reflect::apply(&found.into(), &JsValue::UNDEFINED, &args).ok()
    }

    /// Ouvre ou ferme la préparation : entre les deux, aucun programme n'arrête le navigateur.
    pub(crate) fn batch(on: bool) {
        call("seGpuBatch", &[on.into()]);
    }

    /// Des programmes se préparent encore.
    pub(crate) fn is_busy() -> bool {
        call("seGpuBusy", &[]).is_some_and(|busy| busy.is_truthy())
    }
}

#[cfg(not(target_os = "wasi"))]
pub(crate) mod page {
    pub(crate) fn batch(_on: bool) {}

    pub(crate) fn is_busy() -> bool {
        false
    }
}

/// Dessine `frame` hors écran sur un autre fil, avec le moteur 3D de `renderer`. Sur un téléphone,
/// `gpu_taken` passe à `true` une fois les shaders prêts.
fn hidden_frame(
    renderer: &mut WindowRenderer,
    frame: WindowFrame,
    (gpu_taken, compiled): (&GpuTaken, &Arc<AtomicBool>),
) -> Result<Step> {
    let mut three = taken_3d(renderer)?;
    let gpu: GpuContext = renderer.gpu().clone();
    let size = renderer.size();
    let (gpu_taken, compiled) = (Arc::clone(gpu_taken), Arc::clone(compiled));
    let draw = move || {
        // Dans une page aussi, rien d'autre ne se dessine pendant ce temps.
        let phone = like_a_phone() || cfg!(target_os = "wasi");
        let ready = || {
            compiled.store(true, Ordering::Release);
            *gpu_taken.lock().unwrap_or_else(PoisonError::into_inner) = phone;
        };
        page::batch(true);
        let compiling = frame.warm_up(&gpu, &mut three, size, ready);
        page::batch(false);
        Ok((three, compiling?))
    };
    Ok(Step::Drawing(spawn(draw)?, Instant::now()))
}

fn taken_3d(renderer: &mut WindowRenderer) -> Result<Box<Renderer3d>> {
    renderer
        .take_3d()
        .context("moteur 3D absent pendant sa préparation")
}

fn spawn<T: Send + 'static>(
    job: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<beside::Job<Result<T>>> {
    beside::spawn("préparation 3D", job)
        .context("fil de préparation du moteur 3D impossible à créer")
}

fn finish<T>(job: beside::Job<Result<T>>) -> Result<T> {
    job.join()
        .map_err(|_| anyhow!("la préparation du moteur 3D s'est arrêtée"))?
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Le moteur 3D passe d'un fil à l'autre par son adresse. Recopié, il remplissait le tiers de
    /// la pile du fil principal (1 Mo sous Windows), et les jeux 3D s'arrêtaient au démarrage.
    #[test]
    fn the_3d_engine_stays_on_the_heap() {
        assert!(size_of::<Renderer3d>() > 10_000);
        assert!(size_of::<Warmup>() < 1_000, "{}", size_of::<Warmup>());
    }
}
