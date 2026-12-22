//! Lien entre un jeu et son créateur : note la partie en cours et vide la file d'envoi.
//!
//! Sans accord, aucune mesure n'est prise, aucun fichier d'envoi n'est écrit et aucune
//! connexion n'est ouverte.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};

use se_debug::crash::{self, CrashReport};
use serde::{Deserialize, Serialize};

use crate::anonymize::anonymize;
use crate::error::{read_json, write_json};
use crate::group::CrashUpload;
use crate::{
    Consent, CreatorApi, CreatorError, Fps, LevelVisit, Machine, PlaySession, SESSION_VERSION,
    check_game, check_url, now_unix, random_id,
};

/// Dossier de la file d'envoi.
const OUTBOX: &str = "envois";
/// Rapports de plantage déjà mis en file.
const SENT_FILE: &str = "plantages-envoyes.json";
/// Envois gardés au plus quand le serveur ne répond pas.
const MAX_PENDING: usize = 200;
/// Écriture de la partie en cours sur le disque : un plantage ne perd que ce délai.
const CHECKPOINT: Duration = Duration::from_secs(30);
/// Erreurs de script différentes envoyées au plus par partie.
const MAX_SCRIPT_ERRORS: usize = 20;

/// Section `[creator]` du `.seproj` : à qui envoyer.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct CreatorConfig {
    /// Adresse du serveur du créateur (`https://…`). Vide : rien n'est jamais demandé ni envoyé.
    pub url: String,
    /// Nom du jeu sur ce serveur (lettres, chiffres, « - », « _ »).
    pub game: String,
    /// Proposer les sauvegardes en ligne.
    pub cloud_saves: bool,
}

impl CreatorConfig {
    /// `true` sans réglage (section omise à l'écriture).
    #[must_use]
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Vérifie la section. `Ok(false)` si elle est vide.
    ///
    /// # Errors
    /// Adresse ou nom refusés.
    pub fn check(&self) -> Result<bool, CreatorError> {
        if self.url.is_empty() {
            return Ok(false);
        }
        check_url(&self.url)?;
        check_game(&self.game)?;
        Ok(true)
    }
}

/// Envois faits depuis l'ouverture.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Sent {
    /// Plantages et parties reçus par le serveur.
    pub done: u32,
    /// Dernière erreur.
    pub last_error: Option<String>,
}

/// Histogramme des durées d'image, par pas d'un quart de milliseconde.
struct FrameTimes {
    buckets: Vec<u32>,
    count: u32,
    seconds: f64,
}

const BUCKET: f32 = 0.000_25;

impl FrameTimes {
    fn new() -> Self {
        Self {
            buckets: vec![0; 1000],
            count: 0,
            seconds: 0.0,
        }
    }

    fn add(&mut self, seconds: f32) {
        // Au-delà d'une seconde : fenêtre déplacée, PC en veille ou chargement.
        if !(seconds > 0.0 && seconds < 1.0) {
            return;
        }
        let at = ((seconds / BUCKET) as usize).min(self.buckets.len() - 1);
        self.buckets[at] += 1;
        self.count += 1;
        self.seconds += f64::from(seconds);
    }

    fn fps(&self) -> Fps {
        if self.count == 0 {
            return Fps::default();
        }
        let slowest = self.count.div_ceil(100);
        let (mut left, mut time) = (slowest, 0.0);
        for (i, n) in self.buckets.iter().enumerate().rev() {
            let taken = (*n).min(left);
            time += taken as f32 * (i as f32 + 0.5) * BUCKET;
            left -= taken;
            if left == 0 {
                break;
            }
        }
        Fps {
            average: (f64::from(self.count) / self.seconds) as f32,
            low: slowest as f32 / time.max(BUCKET),
        }
    }
}

struct Live {
    session: PlaySession,
    frames: FrameTimes,
    start: Instant,
    level_start: Instant,
    written: Instant,
}

impl Live {
    fn end_level(&mut self, now: Instant) {
        let seconds = now.duration_since(self.level_start).as_secs_f32();
        if let Some(level) = self.session.levels.last_mut().filter(|l| !l.finished) {
            level.seconds += seconds;
        }
        self.level_start = now;
    }

    fn snapshot(&mut self) -> &PlaySession {
        let now = Instant::now();
        self.end_level(now);
        self.session.seconds = now.duration_since(self.start).as_secs_f32();
        self.session.fps = self.frames.fps();
        &self.session
    }
}

/// Lien d'un jeu avec son créateur.
pub struct CreatorLink {
    config: CreatorConfig,
    dir: PathBuf,
    crash_dir: PathBuf,
    game_version: String,
    machine: Machine,
    consent: Consent,
    /// Relu avant chaque envoi : un refus arrête aussi l'envoi en cours de route.
    allowed: Arc<AtomicBool>,
    live: Option<Live>,
    script_errors: HashSet<String>,
    worker: Option<JoinHandle<()>>,
    done: Arc<AtomicU32>,
    last_error: Arc<Mutex<Option<String>>>,
}

impl CreatorLink {
    /// Ouvre le lien. `dir` : dossier de données du jeu ; `crash_dir` : rapports de plantage.
    /// `None` si le `.seproj` n'a pas de serveur.
    ///
    /// # Errors
    /// Section `[creator]` invalide.
    pub fn open(
        config: CreatorConfig,
        dir: &Path,
        crash_dir: &Path,
        game_version: &str,
    ) -> Result<Option<Self>, CreatorError> {
        if !config.check()? {
            return Ok(None);
        }
        let consent = Consent::load(dir);
        let mut link = Self {
            config,
            dir: dir.to_path_buf(),
            crash_dir: crash_dir.to_path_buf(),
            game_version: game_version.to_owned(),
            machine: Machine::default(),
            allowed: Arc::new(AtomicBool::new(consent.any())),
            consent,
            live: None,
            script_errors: HashSet::new(),
            worker: None,
            done: Arc::default(),
            last_error: Arc::default(),
        };
        if link.consent.any() {
            link.recover_sessions();
            link.queue_crashes()?;
            link.send();
        }
        if link.consent.erase_requested {
            // Demande faite sans réseau la dernière fois.
            match erase_former(&link.config, link.consent.clone(), &link.dir) {
                Ok(consent) => link.consent = consent,
                Err(e) => *link.error_slot() = Some(e.to_string()),
            }
        }
        Ok(Some(link))
    }

    /// Choix actuel du joueur.
    #[must_use]
    pub fn consent(&self) -> &Consent {
        &self.consent
    }

    /// Réglages du serveur.
    #[must_use]
    pub fn config(&self) -> &CreatorConfig {
        &self.config
    }

    /// Envois faits depuis l'ouverture.
    #[must_use]
    pub fn sent(&self) -> Sent {
        Sent {
            done: self.done.load(Ordering::Relaxed),
            last_error: self.error_slot().clone(),
        }
    }

    fn error_slot(&self) -> std::sync::MutexGuard<'_, Option<String>> {
        self.last_error
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Machine du joueur, jointe aux statistiques.
    pub fn set_machine(&mut self, gpu: &str, resolution: [u32; 2]) {
        self.machine = Machine {
            os: std::env::consts::OS.to_owned(),
            gpu: gpu.chars().take(120).collect(),
            cpu_threads: std::thread::available_parallelism()
                .map_or(0, |n| u32::try_from(n.get()).unwrap_or(u32::MAX)),
            resolution,
        };
        if let Some(live) = &mut self.live {
            live.session.machine.clone_from(&self.machine);
        }
    }

    /// Réponse du joueur à la question, ou changement d'avis dans les options. Un refus jette
    /// tout ce qui attendait d'être envoyé ; ce qui est déjà parti s'efface avec
    /// [`Self::erase`].
    ///
    /// # Errors
    /// Choix impossible à enregistrer : il vaut alors un refus.
    pub fn answer(&mut self, crashes: bool, stats: bool) -> Result<(), CreatorError> {
        // Fermé pendant le changement : rien ne part avec l'ancien choix.
        self.allowed.store(false, Ordering::SeqCst);
        let answered = self
            .consent
            .answer(crashes, stats)
            .and_then(|c| c.save(&self.dir).map(|()| c));
        let consent = match answered {
            Ok(consent) => consent,
            Err(e) => {
                self.consent = Consent::default();
                self.live = None;
                self.discard("");
                return Err(e);
            }
        };
        if consent.player != self.consent.player {
            // Nouveau numéro : la partie notée avec l'ancien ne s'y mélange pas.
            self.live = None;
        }
        self.consent = consent;
        if !stats {
            self.live = None;
            self.discard("partie-");
            self.discard("encours-");
        }
        if !crashes {
            self.discard("plantage-");
        }
        self.allowed.store(self.consent.any(), Ordering::SeqCst);
        Ok(())
    }

    /// Retire l'accord et demande au serveur d'effacer tout ce qui vient de ce joueur.
    ///
    /// # Errors
    /// Serveur injoignable : l'accord est retiré quand même, et l'effacement sera redemandé au
    /// prochain lancement.
    pub fn erase(&mut self) -> Result<(), CreatorError> {
        self.answer(false, false)?;
        if let Some(worker) = self.worker.take() {
            // Un envoi déjà parti doit arriver avant l'effacement.
            let _ = worker.join();
        }
        self.consent.erase_requested = true;
        self.consent.save(&self.dir)?;
        self.consent = erase_former(&self.config, self.consent.clone(), &self.dir)?;
        Ok(())
    }

    /// Supprime de la file les fichiers qui commencent par `prefix`.
    fn discard(&self, prefix: &str) {
        for path in self.pending(prefix) {
            let _ = std::fs::remove_file(path);
        }
    }

    fn pending(&self, prefix: &str) -> Vec<PathBuf> {
        pending_in(&self.dir.join(OUTBOX), prefix)
    }

    /// Commence à noter la partie, si le joueur l'accepte.
    ///
    /// # Errors
    /// Générateur aléatoire indisponible.
    pub fn start_session(&mut self) -> Result<(), CreatorError> {
        if !self.consent.stats || self.live.is_some() {
            return Ok(());
        }
        let now = Instant::now();
        self.live = Some(Live {
            session: PlaySession {
                version: SESSION_VERSION,
                id: random_id(16)?,
                player: self.consent.player.clone(),
                game_version: self.game_version.chars().take(120).collect(),
                started: now_unix() / 3600 * 3600,
                machine: self.machine.clone(),
                ..PlaySession::default()
            },
            frames: FrameTimes::new(),
            start: now,
            level_start: now,
            written: now,
        });
        Ok(())
    }

    /// Le joueur entre dans un niveau.
    pub fn level(&mut self, name: &str) {
        let Some(live) = &mut self.live else {
            return;
        };
        let name: String = name.trim().chars().take(120).collect();
        let current = live.session.levels.last();
        if name.is_empty() || current.is_some_and(|l| l.name == name && !l.finished) {
            return;
        }
        live.end_level(Instant::now());
        if live.session.levels.len() < 1000 {
            live.session.levels.push(LevelVisit {
                name,
                ..LevelVisit::default()
            });
        }
    }

    /// Le joueur a fini le niveau en cours.
    pub fn level_done(&mut self) {
        if let Some(live) = &mut self.live {
            live.end_level(Instant::now());
            if let Some(level) = live.session.levels.last_mut() {
                level.finished = true;
            }
        }
    }

    /// Une image vient d'être affichée ; `seconds` : temps depuis la précédente.
    pub fn frame(&mut self, seconds: f32) {
        let Some(live) = &mut self.live else {
            return;
        };
        live.frames.add(seconds);
        if live.written.elapsed() >= CHECKPOINT {
            live.written = Instant::now();
            let path = self
                .dir
                .join(OUTBOX)
                .join(format!("encours-{}.json", live.session.id));
            let result = write_json(&path, live.snapshot());
            if let Err(e) = result {
                *self.error_slot() = Some(e.to_string());
            }
        }
    }

    /// Une erreur de script est arrivée. Elle part comme un plantage, une fois par partie.
    ///
    /// # Errors
    /// File d'envoi impossible à écrire.
    pub fn script_error(&mut self, message: &str) -> Result<(), CreatorError> {
        if !self.consent.crashes
            || self.script_errors.len() >= MAX_SCRIPT_ERRORS
            || !self.script_errors.insert(message.to_owned())
        {
            return Ok(());
        }
        let mut report = crash::build_report(message.to_owned(), None);
        report.backtrace.clear();
        self.queue_crash(&report)?;
        self.send();
        Ok(())
    }

    fn queue_crash(&self, report: &CrashReport) -> Result<(), CreatorError> {
        let id = random_id(16)?;
        let mut upload = CrashUpload::from_report(report, id.clone(), &self.consent.player);
        upload.game_version.clone_from(&self.game_version);
        write_json(
            &self.dir.join(OUTBOX).join(format!("plantage-{id}.json")),
            &upload,
        )
    }

    /// Met en file les plantages de ce jeu arrivés depuis l'accord.
    fn queue_crashes(&self) -> Result<(), CreatorError> {
        if !self.consent.crashes {
            return Ok(());
        }
        let sent_path = self.dir.join(SENT_FILE);
        let mut sent: HashSet<String> = read_json(&sent_path).ok().flatten().unwrap_or_default();
        let before = sent.len();
        for summary in crash::list_crashes(&self.crash_dir) {
            if summary.time_unix < self.consent.since || sent.contains(&summary.file) {
                continue;
            }
            let Ok(report) = crash::read_crash(&self.crash_dir, &summary.file) else {
                continue;
            };
            // Le dossier des rapports est commun à tous les jeux lancés par le moteur.
            if report.game.as_deref() != Some(self.config.game.as_str()) {
                continue;
            }
            self.queue_crash(&report)?;
            sent.insert(summary.file);
        }
        if sent.len() != before {
            write_json(&sent_path, &sent)?;
        }
        Ok(())
    }

    /// Parties interrompues par un plantage : elles partent telles quelles.
    fn recover_sessions(&self) {
        for path in self.pending("encours-") {
            // Récente : une autre fenêtre du jeu est encore ouverte.
            let live = std::fs::metadata(&path)
                .and_then(|m| m.modified())
                .is_ok_and(|t| {
                    SystemTime::now()
                        .duration_since(t)
                        .is_ok_and(|age| age < CHECKPOINT * 4)
                });
            if live {
                continue;
            }
            if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                let done = path.with_file_name(name.replacen("encours-", "partie-", 1));
                let _ = std::fs::rename(&path, done);
            }
        }
    }

    /// Envoie la file en arrière-plan. Sans accord : ne fait rien.
    pub fn send(&mut self) {
        if !self.allowed.load(Ordering::SeqCst)
            || self.worker.as_ref().is_some_and(|w| !w.is_finished())
        {
            return;
        }
        let Ok(api) = CreatorApi::new(&self.config.url, &self.config.game, None) else {
            return;
        };
        let outbox = self.dir.join(OUTBOX);
        let (allowed, done, error) = (
            self.allowed.clone(),
            self.done.clone(),
            self.last_error.clone(),
        );
        self.worker = std::thread::Builder::new()
            .name("envoi au créateur".into())
            .spawn(move || {
                let result = send_all(&api, &outbox, &allowed, &done);
                *error.lock().unwrap_or_else(PoisonError::into_inner) =
                    result.err().map(|e| anonymize(&e.to_string()));
            })
            .ok();
    }

    /// Attend la fin de l'envoi en cours, `limit` au plus. `true` s'il est fini.
    pub fn wait(&mut self, limit: Duration) -> bool {
        let start = Instant::now();
        while self.worker.as_ref().is_some_and(|w| !w.is_finished()) {
            if start.elapsed() >= limit {
                return false;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        true
    }

    /// Fin de la partie : la range dans la file et l'envoie. Ce qui n'est pas parti dans
    /// `limit` partira au prochain lancement.
    ///
    /// # Errors
    /// File d'envoi impossible à écrire.
    pub fn finish(&mut self, limit: Duration) -> Result<(), CreatorError> {
        if let Some(mut live) = self.live.take() {
            live.snapshot();
            live.session.closed = true;
            let outbox = self.dir.join(OUTBOX);
            let id = &live.session.id;
            write_json(&outbox.join(format!("partie-{id}.json")), &live.session)?;
            let _ = std::fs::remove_file(outbox.join(format!("encours-{id}.json")));
        }
        let start = Instant::now();
        if self.wait(limit) {
            self.send();
            self.wait(limit.saturating_sub(start.elapsed()));
        }
        Ok(())
    }
}

fn erase_former(
    config: &CreatorConfig,
    mut consent: Consent,
    dir: &Path,
) -> Result<Consent, CreatorError> {
    let api = CreatorApi::new(&config.url, &config.game, None)?;
    while let Some(player) = consent.former.last() {
        api.erase_player(player)?;
        consent.former.pop();
        consent.save(dir)?;
    }
    consent.erase_requested = false;
    consent.save(dir)?;
    Ok(consent)
}

fn pending_in(outbox: &Path, prefix: &str) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(outbox)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or_default();
            name.starts_with(prefix) && name.ends_with(".json")
        })
        .collect();
    files.sort();
    files
}

fn send_all(
    api: &CreatorApi,
    outbox: &Path,
    allowed: &AtomicBool,
    done: &AtomicU32,
) -> Result<(), CreatorError> {
    let mut files = pending_in(outbox, "plantage-");
    files.extend(pending_in(outbox, "partie-"));
    // Serveur longtemps absent : seuls les derniers envois sont gardés.
    let extra = files.len().saturating_sub(MAX_PENDING);
    for path in files.drain(..extra) {
        let _ = std::fs::remove_file(path);
    }
    for path in files {
        let crash = path
            .file_name()
            .is_some_and(|n| n.to_string_lossy().starts_with("plantage-"));
        // Refus du joueur entre deux envois, ou fichier effacé par ce refus.
        if !allowed.load(Ordering::SeqCst) {
            return Ok(());
        }
        let result = if crash {
            read_json(&path).and_then(|c| c.map_or(Ok(()), |c: CrashUpload| api.send_crash(&c)))
        } else {
            read_json(&path).and_then(|s| s.map_or(Ok(()), |s: PlaySession| api.send_session(&s)))
        };
        match result {
            Ok(()) => {
                done.fetch_add(1, Ordering::Relaxed);
            }
            // Fichier abîmé ou contenu refusé : inutile de réessayer.
            Err(CreatorError::File { .. }) => {}
            Err(CreatorError::Refused {
                status: 400 | 413 | 422,
                ..
            }) => {}
            Err(e) => return Err(e),
        }
        let _ = std::fs::remove_file(&path);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_times_give_the_average_and_the_slowest() {
        let mut t = FrameTimes::new();
        for i in 0..1000 {
            t.add(if i % 100 == 0 { 0.05 } else { 0.01 });
        }
        t.add(5.0);
        let fps = t.fps();
        assert!((fps.average - 1000.0 / 10.4).abs() < 0.1, "{fps:?}");
        assert!((fps.low - 20.0).abs() < 0.2, "{fps:?}");
    }
}
