//! Boîte noire : ce que le moteur et la machine ont fait, demi-seconde par demi-seconde.
//!
//! L'application appelle [`BlackBox::frame`] à chaque image. De temps en temps, la réponse
//! ([`Need`]) demande ce que seule l'application sait : objets, étapes les plus longues, contenu de
//! la mémoire. Un fil à part lit la machine ([`crate::machine`]) et écrit le fichier : le jeu
//! n'attend ni le système ni le disque.
//!
//! [`diagnose`] relit un enregistrement et dit ce qui a limité les images.

mod diagnose;
mod metric;
mod record;
mod worker;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use se_ecs::prelude::Resource;

pub use diagnose::{
    Change, Diagnosis, Finding, Level, Range, compare, diagnose, memory_growth, summary,
};
pub use metric::{Metric, Values, round2};
pub use record::{
    Activity, BLACKBOX_EXTENSION, BLACKBOX_VERSION, Event, Header, Hitch, Holder, MemoryContent,
    Moment, Recording, bucket_ms,
};
pub use worker::VideoProbe;

use crate::DebugError;
use crate::error::list_or_none;
use crate::profiler::FrameProfile;
use record::{Line, bucket_of};
use worker::Worker;

/// Durée d'une mesure (s).
pub const MOMENT_SECONDS: f64 = 0.5;
/// Temps entre deux relevés du contenu de la mémoire (s).
pub const MEMORY_SECONDS: f64 = 5.0;
/// Enregistrements gardés sur le disque ; les plus anciens sont effacés.
pub const KEPT_FILES: usize = 20;
/// Mesures gardées en mémoire : une heure. Le fichier, lui, garde tout.
const KEPT_MOMENTS: usize = 7_200;
/// Événements, images longues et relevés de mémoire gardés en mémoire.
const KEPT_OTHERS: usize = 2_000;

/// Ce que la boîte noire attend de l'application après une image.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Need {
    /// Une demi-seconde est finie : appeler [`BlackBox::complete`].
    pub facts: bool,
    /// Il faut aussi le contenu de la mémoire.
    pub memory: bool,
    /// Image longue : appeler [`BlackBox::explain_hitch`] avec ce qui l'a retardée.
    pub hitch: bool,
}

/// Ce que l'application sait d'un instant.
#[derive(Debug, Clone, Default)]
pub struct Facts {
    /// Valeurs du monde et du rendu.
    pub values: Values,
    /// Étapes de logique les plus longues (ms par tick).
    pub systems: Vec<(String, f64)>,
    /// Passes graphiques les plus longues (ms).
    pub passes: Vec<(String, f64)>,
    /// Place de la caméra.
    pub at: Option<[f64; 3]>,
    /// Ce qui occupe la mémoire vive, si [`Need::memory`] le demandait.
    pub ram: Option<Vec<Holder>>,
    /// Modèles les plus gros en mémoire vidéo : nom, Mo.
    pub video_models: Vec<(String, f64)>,
}

/// Nom donné, dans [`MemoryContent::ram`], à la mémoire que le moteur ne sait pas attribuer.
pub const UNKNOWN_HOLDER: &str = "non détaillé";

/// Nom donné à celle qu'il occupait déjà au premier relevé, avant de jouer.
pub const BASE_HOLDER: &str = "moteur et pilote graphique, à l'ouverture";
/// Nom donné, dans [`MemoryContent::ram`], à la mémoire vidéo d'une puce qui n'a pas la sienne.
pub const SHARED_HOLDER: &str = "mémoire vidéo, prise sur la mémoire vive";
/// Nom donné à la mémoire vidéo que le moteur n'a pas demandée lui-même.
pub const DRIVER_HOLDER: &str = "pilote graphique et affichage";
/// Nom donné à la mémoire vidéo demandée au pilote par gros blocs et pas encore remplie.
pub const SPARE_HOLDER: &str = "réservé d'avance, libre";

/// Images de la demi-seconde en cours.
#[derive(Default)]
struct Current {
    start: f64,
    frames: u32,
    total_ms: f64,
    worst_ms: f64,
    spread: std::collections::BTreeMap<u16, u32>,
    /// Logique, rendu, interface, outils : sommes en ms.
    parts: [f64; 4],
    gpu: (f64, u32),
    hitch: Option<Hitch>,
}

/// Portées du profileur suivies, dans l'ordre de [`Current::parts`].
const PARTS: [(&str, Metric); 4] = [
    ("logique", Metric::LogicMs),
    ("rendu", Metric::RenderMs),
    ("interface", Metric::InterfaceMs),
    ("mcp", Metric::McpMs),
];

#[derive(Default)]
struct Inner {
    worker: Option<Worker>,
    folder: Option<PathBuf>,
    gpu_name: String,
    probe: Option<VideoProbe>,
    origin: Option<Instant>,
    last_frame: Option<Instant>,
    live: Recording,
    last_game: Option<Arc<Recording>>,
    current: Current,
    usual_ms: f64,
    last_memory: Option<f64>,
    /// Mémoire non nommée au premier relevé (Mo) : le moteur ouvert, avant de jouer.
    base_mb: Option<f64>,
    /// La carte graphique n'a pas de mémoire à elle : la sienne compte dans la mémoire vive.
    shared_gpu: bool,
}

/// Boîte noire partagée (ressource du monde, lue par les outils MCP). Éteinte à la création.
#[derive(Resource, Clone, Default)]
pub struct BlackBox(Arc<Mutex<Inner>>);

/// Une image bien plus longue que les autres : au moins ce nombre de fois la durée habituelle…
const HITCH_RATIO: f64 = 3.0;
/// … et au moins ce temps de plus (ms), sinon personne ne la voit.
const HITCH_MORE_MS: f64 = 15.0;

fn keep<T>(list: &mut Vec<T>, limit: usize) {
    if list.len() > limit {
        // Par paquets : décaler toute la liste à chaque mesure coûterait pour rien.
        list.drain(..limit / 10);
    }
}

impl Inner {
    fn now(&self, now: Instant) -> f64 {
        self.origin
            .map_or(0.0, |o| now.saturating_duration_since(o).as_secs_f64())
    }

    fn write(&mut self, line: Line) {
        if let Some(worker) = &self.worker {
            worker.write(line.clone());
        }
        self.live.push(line);
        keep(&mut self.live.moments, KEPT_MOMENTS);
        keep(&mut self.live.hitches, KEPT_OTHERS);
        keep(&mut self.live.events, KEPT_OTHERS);
        keep(&mut self.live.memory, KEPT_OTHERS);
    }

    /// Ferme l'enregistrement en cours ; celui d'une partie reste lisible.
    fn close(&mut self) {
        let live = std::mem::take(&mut self.live);
        if live.header.activity != Activity::Editing && !live.moments.is_empty() {
            self.last_game = Some(Arc::new(live));
        }
        if let Some(worker) = &self.worker {
            worker.close();
        }
        self.origin = None;
    }

    fn begin(&mut self, now: Instant, activity: Activity, scene: Option<&str>) {
        self.close();
        let Some(worker) = &self.worker else { return };
        let header = Header {
            version: BLACKBOX_VERSION,
            engine: env!("CARGO_PKG_VERSION").to_owned(),
            debug_build: cfg!(debug_assertions),
            started_unix: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_secs()),
            activity,
            scene: scene.map(str::to_owned),
            hardware: worker.hardware(),
        };
        // L'édition reste en mémoire : elle dure des heures et sert surtout sur le moment.
        if activity != Activity::Editing
            && let Some(folder) = &self.folder
        {
            worker.open(folder.clone(), header.clone());
        }
        self.live.header = header;
        self.origin = Some(now);
        self.last_frame = None;
        self.current = Current::default();
        self.usual_ms = 0.0;
        self.last_memory = None;
    }

    fn frame(
        &mut self,
        now: Instant,
        frame: &FrameProfile,
        waited_ms: f64,
        images: Option<&[f64]>,
    ) -> Need {
        let mut need = Need::default();
        if self.worker.is_none() || self.origin.is_none() {
            return need;
        }
        let Some(before) = self.last_frame.replace(now) else {
            return need;
        };
        let t = self.now(now);
        let whole = [now.saturating_duration_since(before).as_secs_f64() * 1000.0];
        let current = &mut self.current;
        let mut ms = 0.0f64;
        for image in images.unwrap_or(&whole) {
            current.frames += 1;
            current.total_ms += image;
            *current.spread.entry(bucket_of(*image)).or_default() += 1;
            ms = ms.max(*image);
        }
        current.worst_ms = current.worst_ms.max(ms);
        let mut parts = [0.0; 4];
        for scope in frame.scopes.iter().filter(|s| s.depth == 0) {
            if let Some(i) = PARTS.iter().position(|(name, _)| *name == scope.name) {
                parts[i] += scope.duration_us / 1000.0;
            }
        }
        // L'écran s'attend pendant le dessin (jeu) ou l'interface (éditeur), jamais les deux.
        let host = if parts[2] > 0.0 { 2 } else { 1 };
        parts[host] = (parts[host] - waited_ms).max(0.0);
        for (sum, part) in current.parts.iter_mut().zip(parts) {
            *sum += part;
        }
        if let Some(gpu) = frame.gpu_ms {
            current.gpu.0 += gpu;
            current.gpu.1 += 1;
        }
        if self.usual_ms > 0.0
            && ms > self.usual_ms * HITCH_RATIO
            && ms > self.usual_ms + HITCH_MORE_MS
            && current.hitch.as_ref().is_none_or(|h| ms > h.ms)
        {
            let mut causes: Vec<(String, f64)> = PARTS
                .iter()
                .zip(parts)
                .filter(|(_, ms)| *ms >= 1.0)
                .map(|((name, _), ms)| ((*name).to_owned(), round2(ms)))
                .collect();
            let waited = (ms - parts.iter().sum::<f64>()).max(0.0);
            causes.push(("attente".to_owned(), round2(waited)));
            causes.sort_by(|a, b| b.1.total_cmp(&a.1));
            current.hitch = Some(Hitch {
                t: round2(t),
                ms: round2(ms),
                usual_ms: round2(self.usual_ms),
                parts: causes,
            });
            need.hitch = true;
        }
        need.facts = t - current.start >= MOMENT_SECONDS;
        need.memory = need.facts
            && self
                .last_memory
                .is_none_or(|last| t - last >= MEMORY_SECONDS);
        need
    }

    fn complete(&mut self, now: Instant, facts: Facts) {
        let t = self.now(now);
        let Current {
            start,
            frames,
            total_ms,
            worst_ms,
            spread,
            parts,
            gpu,
            hitch,
        } = std::mem::take(&mut self.current);
        self.current.start = t;
        if frames == 0 {
            return;
        }
        let count = f64::from(frames);
        let mean = total_ms / count;
        let mut values = facts.values;
        if total_ms > 0.0 {
            values.set(Metric::Fps, 1000.0 / mean);
        }
        values.set(Metric::FrameMs, mean);
        values.set(Metric::WorstMs, worst_ms);
        for ((_, metric), sum) in PARTS.iter().zip(parts) {
            values.set(*metric, sum / count);
        }
        let busy: f64 = parts.iter().sum();
        values.set(Metric::WaitMs, ((total_ms - busy) / count).max(0.0));
        if gpu.1 > 0 {
            values.set(Metric::GpuMs, gpu.0 / f64::from(gpu.1));
        }
        let mut video = Vec::new();
        if let Some(worker) = &self.worker {
            worker.fill(&mut values);
            video = worker.video();
            if self.live.header.hardware.ram_mb == 0.0 {
                self.live.header.hardware = worker.hardware();
            }
        }
        // Durée habituelle : la médiane, qu'une seule image longue ne déplace pas.
        let mut seen = 0;
        for (bucket, n) in &spread {
            seen += n;
            if seen * 2 >= frames {
                self.usual_ms = bucket_ms(*bucket);
                break;
            }
        }
        if let Some(hitch) = hitch {
            self.write(Line::Hitch(hitch));
        }
        let program = values.get(Metric::RamProgramMb);
        let vram = values.get(Metric::VramMb);
        self.write(Line::Moment(Moment {
            t: round2(t),
            seconds: round2(t - start),
            frames,
            spread: spread.into_iter().collect(),
            values,
            systems: facts.systems,
            passes: facts.passes,
            at: facts.at.map(|at| at.map(round2)),
        }));
        if let Some(mut ram) = facts.ram {
            self.last_memory = Some(t);
            let listed: f64 = video.iter().map(|h| h.mb).sum();
            if self.shared_gpu && listed >= 1.0 {
                // La place réservée d'avance n'occupe rien tant que rien n'y est écrit.
                let free = (video.iter().filter(|h| h.name == SPARE_HOLDER)).map(|h| h.mb);
                ram.push(Holder {
                    name: SHARED_HOLDER.to_owned(),
                    mb: round2(listed - free.sum::<f64>()),
                    largest: Vec::new(),
                });
            }
            let known: f64 = ram.iter().map(|h| h.mb).sum();
            let rest = program.map_or(0.0, |p| p - known).max(0.0);
            // Sans la mémoire du programme, le point de départ attend le relevé suivant.
            let base = match program {
                Some(_) => self.base_mb.get_or_insert(rest).min(rest),
                None => 0.0,
            };
            for (name, mb) in [(BASE_HOLDER, base), (UNKNOWN_HOLDER, rest - base)] {
                if mb >= 1.0 {
                    ram.push(Holder {
                        name: name.to_owned(),
                        mb: round2(mb),
                        largest: Vec::new(),
                    });
                }
            }
            ram.sort_by(|a, b| b.mb.total_cmp(&a.mb));
            // Ce que le programme occupe sur la carte sans passer par le moteur.
            let hidden = vram.map_or(0.0, |v| v - listed);
            if listed > 0.0 && hidden >= 1.0 {
                video.push(Holder {
                    name: DRIVER_HOLDER.to_owned(),
                    mb: round2(hidden),
                    largest: Vec::new(),
                });
                video.sort_by(|a, b| b.mb.total_cmp(&a.mb));
            }
            if let Some(worker) = &self.worker {
                // Le prochain relevé aura la mémoire vidéo de maintenant.
                worker.ask_video();
            }
            self.write(Line::Memory(MemoryContent {
                t: round2(t),
                ram,
                video,
                video_models: facts.video_models,
            }));
        }
    }
}

impl BlackBox {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Allume la boîte noire. Les parties s'écrivent dans `folder` ; sans dossier, elles restent
    /// en mémoire.
    pub fn start(&self, folder: Option<PathBuf>) {
        let mut inner = self.lock();
        inner.folder = folder;
        if inner.worker.is_none() {
            let worker = Worker::new();
            worker.set_gpu(&inner.gpu_name);
            if let Some(probe) = &inner.probe {
                worker.set_probe(probe.clone());
            }
            inner.worker = Some(worker);
        }
    }

    /// Éteint la boîte noire. Ce qui est enregistré reste lisible.
    pub fn stop(&self) {
        let mut inner = self.lock();
        inner.close();
        inner.worker = None;
    }

    /// `true` si elle enregistre.
    #[must_use]
    pub fn is_on(&self) -> bool {
        self.lock().worker.is_some()
    }

    /// Dossier des parties, s'il y en a un.
    #[must_use]
    pub fn folder(&self) -> Option<PathBuf> {
        self.lock().folder.clone()
    }

    /// Carte graphique du moteur, et de quoi lire ce qui occupe sa mémoire.
    pub fn set_gpu(&self, name: &str, shared: bool, probe: VideoProbe) {
        let mut inner = self.lock();
        inner.shared_gpu = shared;
        name.clone_into(&mut inner.gpu_name);
        inner.probe = Some(probe.clone());
        if let Some(worker) = &inner.worker {
            worker.set_gpu(name);
            worker.set_probe(probe);
        }
    }

    /// Change le dossier des prochaines parties.
    pub fn set_folder(&self, folder: PathBuf) {
        self.lock().folder = Some(folder);
    }

    /// Lâche la carte graphique : elle peut être recréée.
    pub fn forget_gpu(&self) {
        let mut inner = self.lock();
        inner.probe = None;
        if let Some(worker) = &inner.worker {
            worker.forget_probe();
        }
    }

    /// Commence un enregistrement ; celui en cours est fermé.
    pub fn begin(&self, activity: Activity, scene: Option<&str>) {
        self.lock().begin(Instant::now(), activity, scene);
    }

    /// Ce que fait le moteur d'après l'enregistrement en cours.
    #[must_use]
    pub fn activity(&self) -> Option<Activity> {
        let inner = self.lock();
        inner.origin.map(|_| inner.live.header.activity)
    }

    /// Note un événement à l'instant présent.
    pub fn event(&self, text: impl Into<String>) {
        let mut inner = self.lock();
        if inner.origin.is_none() {
            return;
        }
        let t = round2(inner.now(Instant::now()));
        inner.write(Line::Event(Event {
            t,
            text: text.into(),
        }));
    }

    /// Un tour de boucle est fini. `waited_ms` : attente de l'écran comprise dans ses portées.
    /// `images` : durée (ms) de chaque image montrée depuis le tour précédent, quand un autre fil
    /// en dessine aussi ; `None` : une seule, qui a duré tout le tour.
    pub fn frame(&self, frame: &FrameProfile, waited_ms: f64, images: Option<&[f64]>) -> Need {
        self.lock().frame(Instant::now(), frame, waited_ms, images)
    }

    /// La fenêtre ne se voit plus : plus d'image à mesurer. L'attente ne comptera pas comme une
    /// image interminable au retour.
    pub fn hidden(&self) {
        if self.lock().last_frame.take().is_some() {
            self.event("fenêtre réduite ou cachée : mesure des images en pause");
        }
    }

    /// Détail de la dernière image longue, à la suite de ce que disent les portées.
    pub fn explain_hitch(&self, causes: impl IntoIterator<Item = (String, f64)>) {
        if let Some(hitch) = &mut self.lock().current.hitch {
            hitch
                .parts
                .extend(causes.into_iter().map(|(name, ms)| (name, round2(ms))));
        }
    }

    /// Ferme la demi-seconde en cours avec ce que l'application en sait.
    pub fn complete(&self, facts: Facts) {
        self.lock().complete(Instant::now(), facts);
    }

    /// Enregistrement en cours.
    #[must_use]
    pub fn live(&self) -> Option<Recording> {
        let inner = self.lock();
        inner.origin.map(|_| inner.live.clone())
    }

    /// Les `seconds` dernières secondes de l'enregistrement en cours.
    #[must_use]
    pub fn recent(&self, seconds: f64) -> Option<Recording> {
        let inner = self.lock();
        let rec = inner.origin.map(|_| &inner.live)?;
        Some(rec.between(rec.seconds() - seconds, f64::INFINITY))
    }

    /// Dernière partie terminée depuis le lancement du moteur.
    #[must_use]
    pub fn last_game(&self) -> Option<Arc<Recording>> {
        self.lock().last_game.clone()
    }

    /// Attend que tout ce qui est noté soit sur le disque.
    pub fn flush(&self) {
        let waiting = self.lock().worker.as_ref().map(Worker::flush);
        if let Some(done) = waiting {
            let _ = done.recv_timeout(std::time::Duration::from_secs(5));
        }
    }
}

/// Dossier des enregistrements d'un projet, d'après son dossier d'assets. Il est caché : un jeu
/// exporté ne l'emporte pas.
#[must_use]
pub fn folder_of(assets_root: &Path) -> PathBuf {
    let holds_project = std::fs::read_dir(assets_root)
        .into_iter()
        .flatten()
        .flatten()
        .any(|e| e.path().extension().is_some_and(|x| x == "seproj"));
    // Les assets sont le projet lui-même, ou un dossier du projet.
    let project = if holds_project {
        assets_root
    } else {
        assets_root.parent().unwrap_or(assets_root)
    };
    project.join(".simpleengine").join("boite-noire")
}

/// Noms des enregistrements de `folder`, du plus récent au plus ancien.
#[must_use]
pub fn list(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let path = e.path();
            let name = path.file_stem()?.to_str()?.to_owned();
            (path.extension()? == BLACKBOX_EXTENSION).then_some(name)
        })
        .collect();
    // Le nom commence par la date.
    names.sort_unstable_by(|a, b| b.cmp(a));
    names
}

/// Lit l'en-tête de l'enregistrement `name` de `folder`, sans ses mesures.
///
/// # Errors
/// Voir [`load`].
pub fn header(folder: &Path, name: &str) -> Result<Header, DebugError> {
    Recording::load_header(&path_of(folder, name)?)
}

/// Lit l'enregistrement `name` de `folder`.
///
/// # Errors
/// Nom refusé, enregistrement introuvable ou illisible.
pub fn load(folder: &Path, name: &str) -> Result<Recording, DebugError> {
    Recording::load(&path_of(folder, name)?)
}

fn path_of(folder: &Path, name: &str) -> Result<PathBuf, DebugError> {
    let name = name
        .strip_suffix(&format!(".{BLACKBOX_EXTENSION}"))
        .unwrap_or(name);
    crate::error::check_name(name)?;
    let path = folder.join(format!("{name}.{BLACKBOX_EXTENSION}"));
    if !path.is_file() {
        return Err(DebugError::NotFound {
            what: "enregistrement",
            name: name.to_owned(),
            available: list_or_none(&list(folder)),
        });
    }
    Ok(path)
}

#[cfg(test)]
mod tests;
