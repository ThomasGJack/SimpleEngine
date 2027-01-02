//! Phase 120 : création des pipelines du moteur 3D, comptée et chronométrée.
//!
//! Compiler un shader prend de quelques millisecondes à plusieurs centaines : en pleine partie,
//! l'image se fige. Avant la première image, au contraire, chacun fait attendre le joueur : elle
//! ne crée que ceux dont la scène a besoin ([`Later`]), et les autres suivent à côté, sur
//! quelques fils ([`BackgroundWork`]). Le profil
//! ([`RenderProfile::pipelines_created`](super::RenderProfile)) signale ceux qu'une image a dû
//! créer ou attendre.

use std::cell::Cell;

use crate::clock::Instant;

thread_local! {
    /// Pipelines créés par ce fil et temps passé (ms). Par fil : deux moteurs de rendu qui
    /// tournent en même temps (tests) ne se mélangent pas.
    static CREATED: Cell<(u32, f32)> = const { Cell::new((0, 0.0)) };
}

/// Phase 147 : au plus `count` pipelines du moteur 3D se compilent à la fois, tous fils confondus.
/// Pour un téléphone : chaque variante des matières prend au pilote des centaines de mégaoctets le
/// temps de se compiler, et tous les cœurs ensemble dépassaient la mémoire. À appeler avant de
/// créer le moteur 3D ; 0 : sans limite.
#[cfg(not(target_arch = "wasm32"))]
pub fn limit_shader_threads(count: usize) {
    native::PLACES.limit(count);
}

/// Pipelines du moteur 3D créés depuis le lancement, tous fils confondus.
static ALL: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Programmes graphiques compilés par le moteur 3D depuis le lancement, y compris ceux préparés
/// à côté du jeu, que le profil d'une image ne voit pas.
#[must_use]
pub fn pipelines_compiled() -> u32 {
    ALL.load(std::sync::atomic::Ordering::Relaxed)
}

fn timed<T>(label: Option<&str>, create: impl FnOnce() -> T) -> T {
    let start = Instant::now();
    #[cfg(not(target_arch = "wasm32"))]
    let _place = native::PLACES.take();
    let out = create();
    let ms = start.elapsed().as_secs_f32() * 1000.0;
    println!("shader {} {ms:.0} ms", label.unwrap_or("-"));
    ALL.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    CREATED.with(|c| {
        let (count, total) = c.get();
        c.set((count + 1, total + ms));
    });
    out
}

/// Pipeline de dessin du moteur 3D. Se passe partout où `wgpu` attend le sien.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use wgpu::RenderPipeline;

/// Pipeline de calcul du moteur 3D.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use wgpu::ComputePipeline;

#[cfg(target_arch = "wasm32")]
pub(crate) use web::{ComputePipeline, RenderPipeline, compute, render};

/// Cache de shaders donné par [`use_pipeline_cache`], et le périphérique auquel il est lié.
#[cfg(not(target_arch = "wasm32"))]
static KEPT: std::sync::Mutex<Option<(wgpu::Device, wgpu::PipelineCache)>> =
    std::sync::Mutex::new(None);

/// Phase 147 : les pipelines du moteur 3D créés ensuite sur `device` passent par `cache`, que
/// l'appelant garde d'un lancement à l'autre. Remplace le précédent.
#[cfg(not(target_arch = "wasm32"))]
pub fn use_pipeline_cache(device: &wgpu::Device, cache: wgpu::PipelineCache) {
    let mut kept = KEPT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    *kept = Some((device.clone(), cache));
}

#[cfg(not(target_arch = "wasm32"))]
fn kept_for(device: &wgpu::Device) -> Option<wgpu::PipelineCache> {
    let kept = KEPT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let (owner, cache) = kept.as_ref()?;
    (owner == device).then(|| cache.clone())
}

/// Crée un pipeline de dessin.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn render(
    device: &wgpu::Device,
    desc: &wgpu::RenderPipelineDescriptor<'_>,
) -> RenderPipeline {
    let kept = kept_for(device);
    let desc = wgpu::RenderPipelineDescriptor {
        cache: kept.as_ref().or(desc.cache),
        ..desc.clone()
    };
    timed(desc.label, || device.create_render_pipeline(&desc))
}

/// Crée un pipeline de calcul.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn compute(
    device: &wgpu::Device,
    desc: &wgpu::ComputePipelineDescriptor<'_>,
) -> ComputePipeline {
    let kept = kept_for(device);
    let desc = wgpu::ComputePipelineDescriptor {
        cache: kept.as_ref().or(desc.cache),
        ..desc.clone()
    };
    timed(desc.label, || device.create_compute_pipeline(&desc))
}

/// Exécute `a` et `b` en même temps si un cœur est libre. Le pilote compile sur le fil qui crée le
/// pipeline : en répartir la création divise le temps de chargement. Les pipelines créés comptent
/// pour le fil appelant (temps cumulé des cœurs).
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn both<A: Send, B: Send>(
    a: impl FnOnce() -> A + Send,
    b: impl FnOnce() -> B + Send,
) -> (A, B) {
    // Un fil qui attend peut exécuter le travail d'un autre moteur : chaque part a son compte.
    fn counted<T>(run: impl FnOnce() -> T) -> (T, (u32, f32)) {
        let outer = CREATED.with(Cell::take);
        let out = run();
        (out, CREATED.with(|c| c.replace(outer)))
    }
    let ((a, (na, ta)), (b, (nb, tb))) = rayon::join(|| counted(a), || counted(b));
    CREATED.with(|c| {
        let (count, total) = c.get();
        c.set((count + na + nb, total + ta + tb));
    });
    (a, b)
}

/// Exécute `work` ; ce qu'il répartit ([`both`]) n'occupe qu'un quart des cœurs, le reste est au jeu.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn on_few_threads<T: Send>(work: impl FnOnce() -> T + Send) -> T {
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(native::spare_cores())
        .thread_name(|_| "shaders".to_owned())
        .start_handler(|_| se_threads::background())
        .build();
    match pool {
        Ok(pool) => pool.install(work),
        // Pas de fil disponible : le travail se fait quand même.
        Err(_) => work(),
    }
}

/// Exécute `a` puis `b` : le navigateur n'a qu'un fil.
#[cfg(target_arch = "wasm32")]
pub(crate) fn both<A, B>(a: impl FnOnce() -> A, b: impl FnOnce() -> B) -> (A, B) {
    (a(), b())
}

/// Pipelines créés sur ce fil depuis l'appel précédent, et temps passé (ms).
pub(crate) fn take() -> (u32, f32) {
    CREATED.with(Cell::take)
}

/// Compte des shaders demandés à une file de travail et de ceux qui sont prêts, lisible d'un
/// autre fil pendant que le moteur 3D travaille (phase 180).
#[derive(Debug, Clone, Default)]
pub struct ShaderCount(std::sync::Arc<[std::sync::atomic::AtomicU32; 2]>);

impl ShaderCount {
    /// (prêts, demandés).
    #[must_use]
    pub fn read(&self) -> (u32, u32) {
        let [done, asked] = &*self.0;
        // Dans cet ordre : un shader fini entre les deux lectures ne dépasse jamais le total.
        let done = done.load(std::sync::atomic::Ordering::Acquire);
        (done, asked.load(std::sync::atomic::Ordering::Acquire))
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn follow(&self, job: Job) -> Job {
        self.0[1].fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        let count = self.clone();
        Box::new(move || {
            job();
            count.0[0].fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        })
    }
}

/// Travail à faire à côté du jeu.
pub(crate) type Job = Box<dyn FnOnce() + Send>;

#[cfg(not(target_arch = "wasm32"))]
pub(crate) use native::{BackgroundWork, Later};
#[cfg(target_arch = "wasm32")]
pub(crate) use web::{BackgroundWork, Later};

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::cell::Cell;
    use std::collections::VecDeque;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
    use std::thread::JoinHandle;

    use super::{CREATED, Instant, Job, ShaderCount};

    /// Compilations permises en même temps, tous moteurs 3D confondus.
    pub(super) static PLACES: Places = Places::new();

    pub(super) struct Places {
        /// (compilations en cours, limite). Limite 0 : aucune.
        state: Mutex<(usize, usize)>,
        freed: Condvar,
    }

    /// Place prise le temps d'une compilation.
    pub(super) struct Place<'a>(&'a Places);

    impl Places {
        pub(super) const fn new() -> Self {
            Self {
                state: Mutex::new((0, 0)),
                freed: Condvar::new(),
            }
        }

        fn state(&self) -> MutexGuard<'_, (usize, usize)> {
            self.state.lock().unwrap_or_else(PoisonError::into_inner)
        }

        pub(super) fn limit(&self, count: usize) {
            self.state().1 = count;
            self.freed.notify_all();
        }

        fn limited(&self) -> bool {
            self.state().1 != 0
        }

        /// Attend une place libre.
        pub(super) fn take(&self) -> Place<'_> {
            let full = |(busy, limit): &mut (usize, usize)| *limit != 0 && *busy >= *limit;
            let mut state = self
                .freed
                .wait_while(self.state(), full)
                .unwrap_or_else(PoisonError::into_inner);
            state.0 += 1;
            Place(self)
        }
    }

    impl Drop for Place<'_> {
        fn drop(&mut self) {
            self.0.state().0 -= 1;
            self.0.freed.notify_one();
        }
    }

    struct Slot<T> {
        value: OnceLock<T>,
        make: Box<dyn Fn() -> T + Send + Sync>,
        /// Un fil s'en charge déjà.
        taken: AtomicBool,
    }

    /// Pipeline créé à sa première utilisation, ou d'avance par [`BackgroundWork`].
    pub(crate) struct Later<T>(Arc<Slot<T>>);

    impl<T> Clone for Later<T> {
        fn clone(&self) -> Self {
            Self(Arc::clone(&self.0))
        }
    }

    impl<T: Send + Sync + 'static> Later<T> {
        pub(crate) fn new(make: impl Fn() -> T + Send + Sync + 'static) -> Self {
            Self(Arc::new(Slot {
                value: OnceLock::new(),
                make: Box::new(make),
                taken: AtomicBool::new(false),
            }))
        }

        /// Le pipeline est créé : [`Self::get`] répond tout de suite.
        pub(crate) fn ready(&self) -> bool {
            self.0.value.get().is_some()
        }

        /// Le pipeline, créé sur-le-champ s'il manque. Attendre un autre fil qui le crée
        /// fige l'image tout autant : cela compte aussi.
        pub(crate) fn get(&self) -> &T {
            if let Some(ready) = self.0.value.get() {
                return ready;
            }
            let start = Instant::now();
            let mut created_here = false;
            let value = self.0.value.get_or_init(|| {
                created_here = true;
                (self.0.make)()
            });
            if !created_here {
                let ms = start.elapsed().as_secs_f32() * 1000.0;
                CREATED.with(|c| {
                    let (count, total) = c.get();
                    c.set((count + 1, total + ms));
                });
            }
            value
        }

        /// Ajoute sa création à `jobs` s'il manque encore et que personne n'y travaille.
        pub(crate) fn plan(&self, jobs: &mut Vec<Job>) {
            if !self.ready() && !self.0.taken.load(Ordering::Relaxed) {
                let slot = self.clone();
                jobs.push(Box::new(move || {
                    if !slot.0.taken.swap(true, Ordering::Relaxed) {
                        slot.get();
                    }
                }));
            }
        }
    }

    #[derive(Default)]
    struct Waiting {
        jobs: VecDeque<Job>,
        /// Fils qui prendront encore un travail. Compté sous le même verrou que la file : un
        /// travail ajouté ne compte jamais sur un fil qui s'en va.
        workers: usize,
    }

    type Queue = Arc<Mutex<Waiting>>;

    fn lock(queue: &Queue) -> MutexGuard<'_, Waiting> {
        queue.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Exécute les travaux en attente jusqu'au dernier, ou jusqu'à `stop`.
    fn work(queue: &Queue, stop: &AtomicBool) {
        while !stop.load(Ordering::Relaxed) {
            let next = lock(queue).jobs.pop_front();
            let Some(job) = next else { break };
            job();
        }
    }

    /// Fil compté dans [`Waiting::workers`] ; un travail qui échoue le décompte aussi.
    struct Hired(Option<Queue>);

    impl Hired {
        fn work(mut self, stop: &AtomicBool) {
            while let Some(queue) = &self.0 {
                let mut waiting = lock(queue);
                let next = waiting.jobs.pop_front();
                let Some(job) = next.filter(|_| !stop.load(Ordering::Relaxed)) else {
                    waiting.workers -= 1;
                    drop(waiting);
                    self.0 = None;
                    return;
                };
                drop(waiting);
                job();
            }
        }
    }

    impl Drop for Hired {
        fn drop(&mut self) {
            if let Some(queue) = &self.0 {
                lock(queue).workers -= 1;
            }
        }
    }

    /// Fils qui créent les pipelines en attente pendant que le jeu tourne. Ils s'arrêtent
    /// quand le moteur 3D disparaît : le pilote ne doit plus compiler quand le jeu se ferme.
    #[derive(Default)]
    pub(crate) struct BackgroundWork {
        queue: Queue,
        stop: Arc<AtomicBool>,
        threads: Vec<JoinHandle<()>>,
        count: ShaderCount,
    }

    impl BackgroundWork {
        /// Lance `jobs`, dans l'ordre. Un quart des cœurs au plus : le reste est au jeu. Derrière
        /// l'écran d'attente (`hurry`), la moitié : l'autre lit les modèles.
        pub(crate) fn run(&mut self, jobs: Vec<Job>, hurry: bool) {
            let threads = if hurry {
                (cores() / 2).max(1)
            } else {
                spare_cores()
            };
            // Le moteur peut appeler à chaque image : les fils déjà au travail comptent. Sinon,
            // autant de fils que de shaders en attente se disputeraient les cœurs du jeu.
            let count = {
                let mut waiting = lock(&self.queue);
                waiting
                    .jobs
                    .extend(jobs.into_iter().map(|j| self.count.follow(j)));
                let count = threads
                    .saturating_sub(waiting.workers)
                    .min(waiting.jobs.len());
                waiting.workers += count;
                count
            };
            self.threads.retain(|t| !t.is_finished());
            for _ in 0..count {
                let hired = Hired(Some(Arc::clone(&self.queue)));
                let stop = Arc::clone(&self.stop);
                // Sans fil disponible, chaque pipeline attendra sa première utilisation.
                if let Ok(thread) = std::thread::Builder::new()
                    .name("shaders".to_owned())
                    .spawn(move || {
                        se_threads::background();
                        hired.work(&stop);
                    })
                {
                    self.threads.push(thread);
                }
            }
        }

        /// Les premiers travaux d'une scène, derrière l'écran d'attente.
        pub(crate) fn begin(&mut self, jobs: Vec<Job>) {
            self.run(jobs, true);
        }

        /// Shaders prêts et demandés depuis la création de la file.
        pub(crate) fn count(&self) -> ShaderCount {
            self.count.clone()
        }

        /// Fait passer `jobs` devant les travaux lancés par [`Self::run`].
        pub(crate) fn first(&mut self, jobs: Vec<Job>) {
            if jobs.is_empty() {
                return;
            }
            let jobs: VecDeque<Job> = jobs.into_iter().map(|j| self.count.follow(j)).collect();
            {
                let mut waiting = lock(&self.queue);
                let after = std::mem::replace(&mut waiting.jobs, jobs);
                waiting.jobs.extend(after);
            }
            self.run(Vec::new(), false);
        }

        /// Plus rien en attente ni en cours.
        #[cfg(test)]
        pub(crate) fn is_done(&mut self) -> bool {
            self.threads.retain(|t| !t.is_finished());
            self.threads.is_empty() && lock(&self.queue).jobs.is_empty()
        }

        #[cfg(test)]
        pub(crate) fn threads_are_idle(&self) -> bool {
            lock(&self.queue).workers == 0
        }

        /// Termine les travaux lancés, sur tous les cœurs : ici, rien d'autre ne presse.
        pub(crate) fn finish(&mut self) {
            // Le temps passé ici n'est pas celui d'une image : le compte du fil reste le sien.
            let counted = CREATED.with(Cell::take);
            std::thread::scope(|s| {
                for _ in 1..cores() {
                    s.spawn(|| work(&self.queue, &self.stop));
                }
                work(&self.queue, &self.stop);
            });
            for thread in self.threads.drain(..) {
                // Un fil en échec laisse son pipeline à créer : la première image qui le
                // demande montrera l'erreur.
                let _ = thread.join();
            }
            CREATED.with(|c| c.set(counted));
        }
    }

    /// Fils qui peuvent travailler à côté du jeu. Un seul quand les compilations sont comptées : la
    /// place qui reste est à ce que l'image attend.
    pub(super) fn spare_cores() -> usize {
        if PLACES.limited() {
            return 1;
        }
        (cores() / 4).clamp(1, 4)
    }

    fn cores() -> usize {
        std::thread::available_parallelism().map_or(1, usize::from)
    }

    impl Drop for BackgroundWork {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
            for thread in self.threads.drain(..) {
                let _ = thread.join();
            }
        }
    }
}

/// Dans le navigateur, un pipeline n'est qu'une description jusqu'à sa première utilisation.
///
/// Le navigateur traduit et compile les shaders l'un après l'autre, et une image attend tous ceux
/// demandés avant elle, même ceux qu'elle n'utilise pas. Le moteur en prévoit plus de cent, une
/// scène en montre une quarantaine : les créer tous d'avance retenait la première image une
/// demi-minute.
#[cfg(target_arch = "wasm32")]
mod web {
    use std::any::Any;
    use std::ops::Deref;
    use std::sync::{Arc, OnceLock};

    use super::{Job, timed};

    struct Slot<T> {
        value: OnceLock<T>,
        make: Box<dyn Fn() -> T + Send + Sync>,
    }

    /// Valeur créée à sa première utilisation.
    pub(crate) struct OnUse<T>(Arc<Slot<T>>);

    pub(crate) type RenderPipeline = OnUse<wgpu::RenderPipeline>;
    pub(crate) type ComputePipeline = OnUse<wgpu::ComputePipeline>;

    impl<T> OnUse<T> {
        fn new(make: impl Fn() -> T + Send + Sync + 'static) -> Self {
            Self(Arc::new(Slot {
                value: OnceLock::new(),
                make: Box::new(make),
            }))
        }
    }

    impl<T> Clone for OnUse<T> {
        fn clone(&self) -> Self {
            Self(Arc::clone(&self.0))
        }
    }

    impl<T> Deref for OnUse<T> {
        type Target = T;

        fn deref(&self) -> &T {
            self.0.value.get_or_init(|| timed(&self.0.make))
        }
    }

    /// Copie d'une étape de shader : module, point d'entrée et réglages.
    struct Stage {
        module: wgpu::ShaderModule,
        entry: Option<String>,
        constants: Vec<(String, f64)>,
        zero_memory: bool,
    }

    impl Stage {
        fn new(
            module: &wgpu::ShaderModule,
            entry: Option<&str>,
            options: &wgpu::PipelineCompilationOptions<'_>,
        ) -> Self {
            Self {
                module: module.clone(),
                entry: entry.map(str::to_owned),
                constants: options
                    .constants
                    .iter()
                    .map(|(name, value)| ((*name).to_owned(), *value))
                    .collect(),
                zero_memory: options.zero_initialize_workgroup_memory,
            }
        }

        fn constants(&self) -> Vec<(&str, f64)> {
            self.constants
                .iter()
                .map(|(name, value)| (name.as_str(), *value))
                .collect()
        }

        fn options<'a>(
            &self,
            constants: &'a [(&'a str, f64)],
        ) -> wgpu::PipelineCompilationOptions<'a> {
            wgpu::PipelineCompilationOptions {
                constants,
                zero_initialize_workgroup_memory: self.zero_memory,
            }
        }
    }

    /// Décrit un pipeline de dessin, créé à sa première utilisation.
    pub(crate) fn render(
        device: &wgpu::Device,
        desc: &wgpu::RenderPipelineDescriptor<'_>,
    ) -> RenderPipeline {
        let device = device.clone();
        let label = desc.label.map(str::to_owned);
        let layout = desc.layout.cloned();
        let vertex = Stage::new(
            desc.vertex.module,
            desc.vertex.entry_point,
            &desc.vertex.compilation_options,
        );
        let buffers: Vec<_> = desc
            .vertex
            .buffers
            .iter()
            .map(|slot| {
                slot.as_ref()
                    .map(|b| (b.array_stride, b.step_mode, b.attributes.to_vec()))
            })
            .collect();
        let primitive = desc.primitive;
        let depth_stencil = desc.depth_stencil.clone();
        let multisample = desc.multisample;
        let fragment = desc.fragment.as_ref().map(|f| {
            let stage = Stage::new(f.module, f.entry_point, &f.compilation_options);
            (stage, f.targets.to_vec())
        });
        let multiview_mask = desc.multiview_mask;
        OnUse::new(move || {
            let vertex_constants = vertex.constants();
            let fragment_constants = fragment
                .as_ref()
                .map(|(stage, _)| stage.constants())
                .unwrap_or_default();
            let buffers: Vec<_> = buffers
                .iter()
                .map(|slot| {
                    slot.as_ref().map(|(array_stride, step_mode, attributes)| {
                        wgpu::VertexBufferLayout {
                            array_stride: *array_stride,
                            step_mode: *step_mode,
                            attributes,
                        }
                    })
                })
                .collect();
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: label.as_deref(),
                layout: layout.as_ref(),
                vertex: wgpu::VertexState {
                    module: &vertex.module,
                    entry_point: vertex.entry.as_deref(),
                    compilation_options: vertex.options(&vertex_constants),
                    buffers: &buffers,
                },
                primitive,
                depth_stencil: depth_stencil.clone(),
                multisample,
                fragment: fragment
                    .as_ref()
                    .map(|(stage, targets)| wgpu::FragmentState {
                        module: &stage.module,
                        entry_point: stage.entry.as_deref(),
                        compilation_options: stage.options(&fragment_constants),
                        targets,
                    }),
                multiview_mask,
                cache: None,
            })
        })
    }

    /// Décrit un pipeline de calcul, créé à sa première utilisation.
    pub(crate) fn compute(
        device: &wgpu::Device,
        desc: &wgpu::ComputePipelineDescriptor<'_>,
    ) -> ComputePipeline {
        let device = device.clone();
        let label = desc.label.map(str::to_owned);
        let layout = desc.layout.cloned();
        let stage = Stage::new(desc.module, desc.entry_point, &desc.compilation_options);
        OnUse::new(move || {
            let constants = stage.constants();
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: label.as_deref(),
                layout: layout.as_ref(),
                module: &stage.module,
                entry_point: stage.entry.as_deref(),
                compilation_options: stage.options(&constants),
                cache: None,
            })
        })
    }

    /// Rien à remettre à plus tard ici : les pipelines attendent déjà d'être utiles.
    #[derive(Clone)]
    pub(crate) struct Later<T>(T);

    impl<T> Later<T> {
        pub(crate) fn new(make: impl Fn() -> T + 'static) -> Self {
            Self(make())
        }

        pub(crate) fn ready(&self) -> bool {
            true
        }

        pub(crate) fn get(&self) -> &T {
            &self.0
        }

        /// Ajoute sa création à `jobs` si c'est un pipeline de dessin qui manque encore.
        pub(crate) fn plan(&self, jobs: &mut Vec<Job>)
        where
            T: 'static,
        {
            let pipeline = (&self.0 as &dyn Any).downcast_ref::<RenderPipeline>();
            if let Some(pipeline) = pipeline.filter(|p| p.0.value.get().is_none()) {
                let pipeline = pipeline.clone();
                jobs.push(Box::new(move || {
                    let _: &wgpu::RenderPipeline = &pipeline;
                }));
            }
        }
    }

    #[derive(Default)]
    pub(crate) struct BackgroundWork {}

    impl BackgroundWork {
        pub(crate) fn run(&mut self, _jobs: Vec<Job>, _hurry: bool) {}

        /// Demande `jobs` tout de suite : la page les fait préparer par le navigateur à côté du
        /// jeu.
        pub(crate) fn begin(&mut self, jobs: Vec<Job>) {
            for job in jobs {
                job();
            }
        }

        pub(crate) fn first(&mut self, _jobs: Vec<Job>) {}

        pub(crate) fn count(&self) -> super::ShaderCount {
            super::ShaderCount::default()
        }

        pub(crate) fn finish(&mut self) {}
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::time::Duration;

    use super::{BackgroundWork, Later, take};

    fn counted(made: &Arc<AtomicU32>, ms: u64) -> Later<u32> {
        let made = Arc::clone(made);
        Later::new(move || {
            std::thread::sleep(Duration::from_millis(ms));
            made.fetch_add(1, Ordering::Relaxed)
        })
    }

    #[test]
    fn each_pipeline_is_created_once_by_whoever_needs_it_first() {
        let made = Arc::new(AtomicU32::new(0));
        let slots: Vec<_> = (0..20).map(|_| counted(&made, 1)).collect();
        slots[7].get();
        let mut jobs = Vec::new();
        slots.iter().for_each(|s| s.plan(&mut jobs));
        assert_eq!(jobs.len(), 19);
        let mut background = BackgroundWork::default();
        background.run(jobs, false);
        slots.iter().rev().for_each(|s| {
            s.get();
        });
        background.finish();
        assert_eq!(made.load(Ordering::Relaxed), 20);
        assert_eq!(background.count().read(), (19, 19));
    }

    /// Le moteur peut relancer la file à chaque image : les shaders n'occupent pas plus de cœurs.
    #[test]
    fn asking_again_every_frame_takes_no_more_threads() {
        let (busy, most) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicU32::new(0)));
        let jobs = (0..40).map(|_| {
            let (busy, most) = (Arc::clone(&busy), Arc::clone(&most));
            Box::new(move || {
                most.fetch_max(busy.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                std::thread::sleep(Duration::from_millis(5));
                busy.fetch_sub(1, Ordering::SeqCst);
            }) as super::Job
        });
        let mut background = BackgroundWork::default();
        background.run(jobs.collect(), false);
        while !background.is_done() {
            background.run(Vec::new(), false);
            std::thread::sleep(Duration::from_millis(1));
        }
        let most = most.load(Ordering::SeqCst) as usize;
        assert!(
            most <= super::native::spare_cores(),
            "{most} shaders à la fois"
        );
    }

    /// Un travail ajouté au moment où le dernier fil s'arrête est fait quand même.
    #[test]
    fn a_job_added_as_the_last_thread_leaves_is_not_forgotten() {
        let done = Arc::new(AtomicU32::new(0));
        let mut background = BackgroundWork::default();
        for _ in 0..2000 {
            let done = Arc::clone(&done);
            background.first(vec![Box::new(move || {
                done.fetch_add(1, Ordering::Relaxed);
            })]);
        }
        while !background.threads_are_idle() {
            std::thread::yield_now();
        }
        assert_eq!(done.load(Ordering::Relaxed), 2000);
    }

    /// Un téléphone n'a pas la mémoire de compiler sur tous ses cœurs.
    #[test]
    fn a_limit_holds_whatever_the_number_of_threads() {
        let places = super::native::Places::new();
        places.limit(2);
        let (busy, most) = (AtomicU32::new(0), AtomicU32::new(0));
        std::thread::scope(|s| {
            for _ in 0..8 {
                s.spawn(|| {
                    for _ in 0..5 {
                        let _place = places.take();
                        most.fetch_max(busy.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                        std::thread::sleep(Duration::from_millis(2));
                        busy.fetch_sub(1, Ordering::SeqCst);
                    }
                });
            }
        });
        assert_eq!(most.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn waiting_for_another_thread_counts_as_a_stutter() {
        let slot = counted(&Arc::default(), 200);
        let mut jobs = Vec::new();
        slot.plan(&mut jobs);
        let mut background = BackgroundWork::default();
        background.run(jobs, false);
        std::thread::sleep(Duration::from_millis(50));
        take();
        slot.get();
        assert_eq!(take().0, 1);
        slot.get();
        assert_eq!(take().0, 0);
    }

    #[test]
    fn closing_the_engine_drops_what_is_still_waiting() {
        let made = Arc::new(AtomicU32::new(0));
        let mut jobs = Vec::new();
        (0..1000).for_each(|_| counted(&made, 5).plan(&mut jobs));
        let mut background = BackgroundWork::default();
        background.run(jobs, false);
        drop(background);
        assert!(made.load(Ordering::Relaxed) < 100);
    }
}
