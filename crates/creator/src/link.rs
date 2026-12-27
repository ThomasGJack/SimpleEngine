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
use crate::session::MAX_TOOLS;
use crate::{
    Consent, CreatorApi, CreatorError, Fps, LevelVisit, Machine, PlaySession, Preview,
    SESSION_VERSION, check_game, check_url, now_unix, random_id, sha256_hex,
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
    /// Éditeur du moteur : noms à effacer des rapports (session, ordinateur, projets).
    engine: Option<Vec<String>>,
    /// Effacement en arrière-plan : les numéros déjà effacés, et l'erreur qui l'a arrêté.
    eraser: Option<JoinHandle<Erased>>,
}

type Erased = (Vec<String>, Option<CreatorError>);

/// Rapports de l'éditeur montrés dans l'aperçu.
const MAX_PREVIEW: usize = 20;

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
        Self::open_as(config, dir, crash_dir, game_version, None).map(Some)
    }

    /// Ouvre le lien de l'éditeur avec l'équipe du moteur (phase 226) : il prend les rapports
    /// de l'éditeur, pas ceux des jeux, et efface `names` (session, ordinateur, projets).
    ///
    /// # Errors
    /// Adresse refusée.
    pub fn open_engine(
        config: CreatorConfig,
        dir: &Path,
        crash_dir: &Path,
        names: Vec<String>,
    ) -> Result<Self, CreatorError> {
        // Sans adresse, le lien s'ouvre quand même, pour l'aperçu : il n'envoie rien.
        config.check()?;
        let version = se_core::ENGINE_VERSION;
        Self::open_as(config, dir, crash_dir, version, Some(names))
    }

    /// `true` si un serveur est réglé.
    #[must_use]
    pub fn has_server(&self) -> bool {
        !self.config.url.is_empty()
    }

    fn open_as(
        config: CreatorConfig,
        dir: &Path,
        crash_dir: &Path,
        game_version: &str,
        engine: Option<Vec<String>>,
    ) -> Result<Self, CreatorError> {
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
            engine,
            eraser: None,
        };
        if link.has_server() && link.consent.any() {
            link.recover_sessions();
            link.queue_crashes()?;
            link.send();
        }
        if link.engine.is_some() {
            // L'éditeur s'ouvre aussi vite sans Internet.
            if link.consent.erase_requested {
                link.start_erase();
            }
        } else if link.consent.erase_requested {
            // Demande faite sans réseau la dernière fois.
            match erase_former(&link.config, link.consent.clone(), &link.dir) {
                Ok(consent) => link.consent = consent,
                Err(e) => *link.error_slot() = Some(e.to_string()),
            }
        }
        Ok(link)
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
        if !self.has_server() && (crashes || stats) {
            return Err(CreatorError::Url(String::new()));
        }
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

    /// Comme [`Self::erase`], sans attendre le serveur : [`Self::frame`] prend la réponse.
    pub fn ask_erase(&mut self) {
        let result = self.answer(false, false).and_then(|()| {
            self.consent.erase_requested = true;
            self.consent.save(&self.dir)
        });
        match result {
            Ok(()) => self.start_erase(),
            Err(e) => *self.error_slot() = Some(e.to_string()),
        }
    }

    /// `true` pendant un effacement demandé avec [`Self::ask_erase`].
    #[must_use]
    pub fn is_erasing(&self) -> bool {
        self.eraser.is_some()
    }

    fn start_erase(&mut self) {
        let Ok(api) = CreatorApi::new(&self.config.url, &self.config.game, None) else {
            return;
        };
        if self.eraser.is_some() {
            return;
        }
        let (worker, former) = (self.worker.take(), self.consent.former.clone());
        self.eraser = std::thread::Builder::new()
            .name("effacement chez le créateur".into())
            .spawn(move || {
                if let Some(worker) = worker {
                    // Un envoi déjà parti doit arriver avant l'effacement.
                    let _ = worker.join();
                }
                let mut erased = Vec::new();
                for player in former {
                    if let Err(e) = api.erase_player(&player) {
                        return (erased, Some(e));
                    }
                    erased.push(player);
                }
                (erased, None)
            })
            .ok();
    }

    /// Range la réponse d'un effacement terminé.
    fn poll_erase(&mut self) {
        let Some(eraser) = self.eraser.take_if(|e| e.is_finished()) else {
            return;
        };
        let (erased, error) = eraser.join().unwrap_or_default();
        self.consent.former.retain(|p| !erased.contains(p));
        self.consent.erase_requested = !self.consent.former.is_empty();
        let error = error.or(self.consent.save(&self.dir).err());
        *self.error_slot() = error.map(|e| anonymize(&e.to_string()));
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
        if !self.has_server() || !self.consent.stats || self.live.is_some() {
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
        self.poll_erase();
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

    /// Une fonction de l'éditeur a servi. Le nom est écrit dans le code du moteur : il ne peut
    /// rien dire du projet.
    pub fn tool(&mut self, name: &'static str) {
        if let Some(live) = &mut self.live {
            let tools = &mut live.session.tools;
            if tools.len() < MAX_TOOLS || tools.contains_key(name) {
                let n = tools.entry(name.to_owned()).or_default();
                *n = n.saturating_add(1);
            }
        }
    }

    /// Remplace les noms effacés des rapports de l'éditeur (projet ouvert, renommé…).
    pub fn set_names(&mut self, names: Vec<String>) {
        if self.engine.is_some() {
            self.engine = Some(names);
        }
    }

    /// Ce que l'éditeur enverrait si la personne acceptait, au mot près. N'envoie rien.
    #[must_use]
    pub fn preview(&mut self) -> Preview {
        let player = if self.consent.player.is_empty() {
            // Tiré au hasard à l'accord.
            "0".repeat(32)
        } else {
            self.consent.player.clone()
        };
        let names = self.engine.clone().unwrap_or_default();
        let mut crashes: Vec<CrashUpload> = self
            .pending("plantage-")
            .iter()
            .rev()
            .take(MAX_PREVIEW)
            .filter_map(|p| read_json(p).ok().flatten())
            .collect();
        if crashes.is_empty() {
            crashes = self
                .waiting_crashes()
                .iter()
                .take(MAX_PREVIEW)
                .map(|(file, r)| {
                    CrashUpload::from_engine(r, crash_id(&player, file), &player, &names)
                })
                .collect();
        }
        let example = crashes.is_empty();
        if example {
            let report = crash::build_report(
                "exemple : ce message montre la forme d'un rapport".to_owned(),
                Some("crates/editor/src/main.rs:1:1".to_owned()),
            );
            crashes.push(CrashUpload::from_engine(
                &report,
                "0".repeat(32),
                &player,
                &names,
            ));
        }
        let usage = match &mut self.live {
            Some(live) => serde_json::to_value(live.snapshot()),
            None => serde_json::to_value(PlaySession {
                version: SESSION_VERSION,
                id: "0".repeat(32),
                player,
                game_version: self.game_version.clone(),
                started: now_unix() / 3600 * 3600,
                machine: self.machine.clone(),
                ..PlaySession::default()
            }),
        };
        Preview {
            crashes: crashes
                .iter()
                .filter_map(|c| serde_json::to_value(c).ok())
                .collect(),
            example,
            usage: usage.unwrap_or_default(),
        }
    }

    /// Rapports de l'éditeur arrivés depuis l'accord et pas encore mis en file.
    fn waiting_crashes(&self) -> Vec<(String, CrashReport)> {
        let sent: HashSet<String> = read_json(&self.dir.join(SENT_FILE))
            .ok()
            .flatten()
            .unwrap_or_default();
        crash::list_crashes(&self.crash_dir)
            .into_iter()
            .filter(|s| s.time_unix >= self.consent.since && !sent.contains(&s.file))
            .filter_map(|s| {
                let report = crash::read_crash(&self.crash_dir, &s.file).ok()?;
                self.takes(&report).then_some((s.file, report))
            })
            .collect()
    }

    /// Le dossier des rapports peut être commun à plusieurs jeux lancés par le moteur.
    fn takes(&self, report: &CrashReport) -> bool {
        if self.engine.is_some() {
            report.app == "editor" && report.game.is_none()
        } else {
            report.game.as_deref() == Some(self.config.game.as_str())
        }
    }

    /// Une erreur de script est arrivée. Elle part comme un plantage, une fois par partie.
    ///
    /// # Errors
    /// File d'envoi impossible à écrire.
    pub fn script_error(&mut self, message: &str) -> Result<(), CreatorError> {
        if self.engine.is_some()
            || !self.consent.crashes
            || self.script_errors.len() >= MAX_SCRIPT_ERRORS
            || !self.script_errors.insert(message.to_owned())
        {
            return Ok(());
        }
        let mut report = crash::build_report(message.to_owned(), None);
        report.backtrace.clear();
        self.queue_crash(&report, "")?;
        self.send();
        Ok(())
    }

    fn queue_crash(&self, report: &CrashReport, file: &str) -> Result<(), CreatorError> {
        let player = &self.consent.player;
        let (id, upload) = if let Some(names) = &self.engine {
            let id = crash_id(player, file);
            let upload = CrashUpload::from_engine(report, id.clone(), player, names);
            (id, upload)
        } else {
            let id = random_id(16)?;
            let mut upload = CrashUpload::from_report(report, id.clone(), player);
            upload.game_version.clone_from(&self.game_version);
            (id, upload)
        };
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
        let waiting = self.waiting_crashes();
        for (file, report) in &waiting {
            self.queue_crash(report, file)?;
            sent.insert(file.clone());
        }
        if !waiting.is_empty() {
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

/// Numéro d'un rapport de l'éditeur : le même dans l'aperçu et dans l'envoi, et muet sur le
/// nom du fichier, puisque `player` est au hasard.
fn crash_id(player: &str, file: &str) -> String {
    sha256_hex(format!("{player}\n{file}").as_bytes())[..32].to_owned()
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
