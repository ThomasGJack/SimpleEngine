//! Exploitation du serveur déployé (phase 40) : fichier de santé pour le `HEALTHCHECK`
//! Docker, sauvegardes automatiques (zip + S3), redémarrages planifiés.
//!
//! Module du binaire `server` : la logique réutilisable vit dans `se_deploy`.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use se_deploy::{BackupOptions, RestartSchedule, RestartTracker, S3Client, S3Config, now_unix};
use se_net::ServerConfig;
use server::say;

/// Période d'écriture du fichier de santé.
pub const HEALTH_PERIOD: Duration = Duration::from_secs(5);
/// Âge maximal du fichier de santé pour `--check-health`.
pub const HEALTH_MAX_AGE: Duration = Duration::from_secs(30);

/// `server --check-health F` : code 0 si `F` a été réécrit il y a moins de 30 s.
pub fn check_health(path: &Path) -> i32 {
    let age = std::fs::metadata(path)
        .and_then(|m| m.modified())
        .map(|t| t.elapsed().unwrap_or_default());
    match age {
        Ok(age) if age <= HEALTH_MAX_AGE => {
            println!(
                "en bonne santé (dernier battement il y a {:.0} s)",
                age.as_secs_f64()
            );
            0
        }
        Ok(age) => {
            eprintln!(
                "boucle bloquée : « {} » n'a pas été réécrit depuis {:.0} s (maximum {} s)",
                path.display(),
                age.as_secs_f64(),
                HEALTH_MAX_AGE.as_secs()
            );
            1
        }
        Err(e) => {
            eprintln!("fichier de santé « {} » illisible : {e}", path.display());
            1
        }
    }
}

/// Écrit `{"unix":…, "ticks":…, "players":…}` toutes les 5 s (écriture atomique).
pub struct HealthFile {
    path: PathBuf,
    last: Option<Instant>,
}

impl HealthFile {
    pub fn new(path: PathBuf) -> Self {
        Self { path, last: None }
    }

    pub fn beat(&mut self, ticks: u64, players: usize) {
        if self.last.is_some_and(|t| t.elapsed() < HEALTH_PERIOD) {
            return;
        }
        self.last = Some(Instant::now());
        let body = format!(
            "{{\"unix\":{},\"ticks\":{ticks},\"players\":{players}}}\n",
            now_unix()
        );
        let tmp = self.path.with_extension("tmp");
        let written = self
            .path
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(&tmp, body))
            .and_then(|()| std::fs::rename(&tmp, &self.path));
        if let Err(e) = written {
            eprintln!(
                "santé : écriture de « {} » impossible : {e}",
                self.path.display()
            );
        }
    }
}

/// Planning des redémarrages lu dans le `.seserver` (`None` si vide).
pub fn restart_tracker(config: &ServerConfig) -> Result<Option<RestartTracker>> {
    let schedule = RestartSchedule::parse(&config.restart_schedule, &config.restart_utc_offset)
        .context("restart_schedule / restart_utc_offset du .seserver")?;
    if schedule.is_empty() {
        return Ok(None);
    }
    let tracker = RestartTracker::new(schedule, config.restart_warning, now_unix());
    if let Some((at, time)) = tracker.next() {
        let offset = if config.restart_utc_offset.is_empty() {
            "UTC".to_owned()
        } else {
            format!("UTC{}", config.restart_utc_offset)
        };
        say!(
            "redémarrages planifiés : {} ({offset}) ; prochain à {} dans {:.1} h, annoncé {} s avant",
            config.restart_schedule.join(", "),
            time.label(),
            (at - now_unix()) as f64 / 3600.0,
            config.restart_warning
        );
    }
    Ok(Some(tracker))
}

/// Sauvegardes périodiques ou à la demande, dans un fil (le jeu ne s'arrête pas).
pub struct Backups {
    options: BackupOptions,
    s3: Option<S3Client>,
    every: Option<Duration>,
    last: Instant,
    running: Option<Receiver<String>>,
}

impl Backups {
    /// `every_minutes` : 0 = seulement à la demande (commande console `backup`).
    pub fn new(
        save_dir: &Path,
        config: &ServerConfig,
        every_minutes: u32,
        database: Option<String>,
    ) -> Result<Self> {
        let s3 = S3Config::from_env()?.map(S3Client::new);
        let mut options = BackupOptions::new(save_dir, &config.name);
        options.keep = config.backup_keep;
        options.database_url = database;
        let every = (every_minutes > 0).then(|| Duration::from_secs(u64::from(every_minutes) * 60));
        if every_minutes > 0 || s3.is_some() {
            say!(
                "sauvegardes : {} ; archives dans « {} » ({} gardées){}",
                every.map_or_else(
                    || "à la demande (commande « backup »)".to_owned(),
                    |_| format!("toutes les {every_minutes} min")
                ),
                options.local_dir.display(),
                options.keep,
                s3.as_ref().map_or_else(
                    || " ; S3 non configuré (SE_S3_*)".to_owned(),
                    |c| format!(
                        " ; envoi S3 vers {}/{}",
                        c.config().endpoint,
                        c.config().bucket
                    )
                )
            );
        }
        Ok(Self {
            options,
            s3,
            every,
            last: Instant::now(),
            running: None,
        })
    }

    /// `true` si une sauvegarde périodique est due (et aucune ne tourne).
    pub fn due(&self) -> bool {
        self.running.is_none() && self.every.is_some_and(|e| self.last.elapsed() >= e)
    }

    /// Lance l'archive + envoi dans un fil. À appeler après avoir écrit l'instantané du monde.
    pub fn start(&mut self) -> Result<()> {
        if self.running.is_some() {
            bail!("une sauvegarde est déjà en cours");
        }
        self.last = Instant::now();
        let (tx, rx) = channel();
        let options = self.options.clone();
        let s3 = self.s3.clone();
        std::thread::Builder::new()
            .name("se-backup".into())
            .spawn(move || {
                let line = match se_deploy::run_backup(&options, s3.as_ref()) {
                    Ok(r) => r.summary(),
                    Err(e) => format!("sauvegarde échouée : {e}"),
                };
                let _ = tx.send(line);
            })
            .context("fil de sauvegarde impossible à créer")?;
        self.running = Some(rx);
        Ok(())
    }

    /// Résultat de la sauvegarde terminée, s'il y en a un.
    pub fn poll(&mut self) -> Option<String> {
        let line = self.running.as_ref()?.try_recv().ok()?;
        self.running = None;
        Some(line)
    }
}
