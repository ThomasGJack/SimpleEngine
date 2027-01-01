//! Client de streaming : fil d'arrière-plan qui garde le cache à jour avec le serveur.

use std::io::Read;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::time::{Duration, Instant};

use crate::{AssetCache, AssetError, AssetManifest, ZoneSet, diff};

/// Taille maximale d'un asset téléchargé.
const MAX_ASSET_BYTES: u64 = 512 * 1024 * 1024;
/// Débit au-dessous duquel un fichier est abandonné (octets par seconde).
const SLOWEST: u64 = 16 * 1024;
/// Temps entre deux nouvelles de l'avancement.
const PROGRESS_EVERY: Duration = Duration::from_millis(50);
/// Taille maximale d'un manifeste.
const MAX_MANIFEST_BYTES: u64 = 64 * 1024 * 1024;

/// Réglages du streaming.
#[derive(Debug, Clone)]
pub struct StreamerConfig {
    /// URL du serveur d'assets (ex. `http://127.0.0.1:7879`).
    pub base_url: String,
    /// Dossier du cache local.
    pub cache_root: PathBuf,
    /// Zones à garder en cache.
    pub zones: ZoneSet,
    /// Durée d'une attente de notification (`/revision`) ; borne aussi le délai d'arrêt.
    pub poll_wait: Duration,
    /// Pause après une erreur réseau avant de réessayer.
    pub retry_delay: Duration,
}

impl StreamerConfig {
    /// Réglages par défaut pour `base_url` et `cache_root` (zone `common` seule).
    #[must_use]
    pub fn new(base_url: impl Into<String>, cache_root: impl Into<PathBuf>) -> Self {
        Self {
            base_url: base_url.into().trim_end_matches('/').to_owned(),
            cache_root: cache_root.into(),
            zones: ZoneSet::default(),
            poll_wait: Duration::from_secs(2),
            retry_delay: Duration::from_secs(2),
        }
    }
}

/// Résultat d'une synchronisation réussie.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncReport {
    /// Révision du serveur.
    pub revision: u64,
    /// Chemins téléchargés (nouveaux ou modifiés), triés.
    pub downloaded: Vec<String>,
    /// Chemins retirés du cache, triés.
    pub removed: Vec<String>,
    /// Objets supprimés du disque par la purge.
    pub purged: Vec<String>,
    /// Octets téléchargés.
    pub bytes: u64,
    /// Index du cache après synchronisation (pour résoudre les chemins).
    pub index: AssetManifest,
    /// Dossier du cache.
    pub cache_root: PathBuf,
}

/// Avancement d'un téléchargement.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DownloadProgress {
    /// Octets reçus.
    pub done: u64,
    /// Octets à recevoir en tout.
    pub total: u64,
}

/// Message du fil de streaming vers l'application.
#[derive(Debug, Clone)]
pub enum AssetEvent {
    /// Des fichiers arrivent ; rien n'est annoncé quand le cache est déjà à jour.
    Progress(DownloadProgress),
    /// Cache à jour avec une révision du serveur.
    Synced(SyncReport),
    /// Erreur (réseau, hash…) ; le fil réessaie après `retry_delay`.
    Error(String),
}

enum Control {
    SyncNow,
    SetZones(ZoneSet),
    Stop,
}

/// Fil de streaming en cours. S'arrête quand il est détruit.
pub struct AssetStreamer {
    events: Receiver<AssetEvent>,
    control: Sender<Control>,
    thread: Option<std::thread::JoinHandle<()>>,
}

struct Worker {
    agent: ureq::Agent,
    config: StreamerConfig,
    cache: AssetCache,
    events: Sender<AssetEvent>,
    control: Receiver<Control>,
    revision: u64,
    /// Arrêt demandé pendant un téléchargement.
    stopping: bool,
}

fn http_err(url: &str, e: &ureq::Error) -> AssetError {
    AssetError::Http {
        url: url.to_owned(),
        message: e.to_string(),
    }
}

impl Worker {
    fn get_bytes(&self, url: &str, limit: u64) -> Result<Vec<u8>, AssetError> {
        let mut response = self.agent.get(url).call().map_err(|e| http_err(url, &e))?;
        response
            .body_mut()
            .with_config()
            .limit(limit)
            .read_to_vec()
            .map_err(|e| http_err(url, &e))
    }

    /// Télécharge un fichier de `size` octets ; `news` reçoit ce qui est arrivé.
    fn get_file(
        &mut self,
        url: &str,
        size: u64,
        news: &mut dyn FnMut(u64, &Sender<AssetEvent>),
    ) -> Result<Vec<u8>, AssetError> {
        let broken = |message: String| AssetError::Http {
            url: url.to_owned(),
            message,
        };
        // Un gros fichier sur une petite ligne dépasse le délai des requêtes courtes.
        let patience = Duration::from_secs(30 + size / SLOWEST);
        let mut response = self
            .agent
            .get(url)
            .config()
            .timeout_global(Some(patience))
            .build()
            .call()
            .map_err(|e| http_err(url, &e))?;
        let mut reader = response
            .body_mut()
            .with_config()
            .limit(MAX_ASSET_BYTES)
            .reader();
        let mut bytes = Vec::with_capacity(size.min(MAX_ASSET_BYTES) as usize);
        let mut chunk = vec![0; 64 * 1024];
        loop {
            match reader.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => bytes.extend_from_slice(chunk.get(..n).unwrap_or_default()),
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(broken(e.to_string())),
            }
            news(bytes.len() as u64, &self.events);
            match self.control.try_recv() {
                Ok(Control::Stop) | Err(TryRecvError::Disconnected) => {
                    self.stopping = true;
                    return Err(broken("téléchargement arrêté".to_owned()));
                }
                Ok(Control::SetZones(zones)) => self.config.zones = zones,
                Ok(Control::SyncNow) | Err(TryRecvError::Empty) => {}
            }
        }
        Ok(bytes)
    }

    fn fetch_manifest(&self) -> Result<AssetManifest, AssetError> {
        let url = format!("{}/manifest", self.config.base_url);
        let bytes = self.get_bytes(&url, MAX_MANIFEST_BYTES)?;
        AssetManifest::from_json(&String::from_utf8_lossy(&bytes), &url)
    }

    /// Attend une révision plus récente ; renvoie la révision du serveur.
    fn wait_revision(&self) -> Result<u64, AssetError> {
        let url = format!(
            "{}/revision?after={}&wait_ms={}",
            self.config.base_url,
            self.revision,
            self.config.poll_wait.as_millis()
        );
        let bytes = self.get_bytes(&url, 64)?;
        String::from_utf8_lossy(&bytes)
            .trim()
            .parse()
            .map_err(|_| AssetError::Http {
                url,
                message: "révision illisible".to_owned(),
            })
    }

    fn sync(&mut self) -> Result<SyncReport, AssetError> {
        let remote = self.fetch_manifest()?;
        self.config.zones.check(&remote)?;
        let zones = self.config.zones.clone();
        let plan = diff(self.cache.index(), &remote, &zones);
        let mut bytes_total = 0;
        let total = plan
            .download
            .iter()
            .filter_map(|p| remote.files.get(p))
            .map(|e| e.size)
            .sum();
        let mut done = 0;
        let mut last: Option<Instant> = None;
        let mut tell = |done: u64, events: &Sender<AssetEvent>| {
            if last.is_none_or(|at| at.elapsed() >= PROGRESS_EVERY) || done >= total {
                last = Some(Instant::now());
                // Plus personne n'écoute : l'arrêt se voit à la fin.
                let _ = events.send(AssetEvent::Progress(DownloadProgress { done, total }));
            }
        };
        if !plan.download.is_empty() {
            tell(0, &self.events);
        }
        for path in &plan.download {
            let Some(entry) = remote.files.get(path) else {
                continue;
            };
            if !self.cache.holds(path, entry) {
                let url = format!("{}/files/{}", self.config.base_url, entry.hash);
                let bytes = self.get_file(&url, entry.size, &mut |got, events| {
                    tell(done + got.min(entry.size), events);
                })?;
                bytes_total += bytes.len() as u64;
                self.cache.store(path, entry, &bytes)?;
            }
            done += entry.size;
            tell(done, &self.events);
        }
        self.cache.commit(zones.filter(&remote))?;
        self.revision = remote.revision;
        let report = SyncReport {
            revision: remote.revision,
            downloaded: plan.download,
            removed: plan
                .remove
                .into_iter()
                .filter(|p| !self.cache.index().files.contains_key(p))
                .collect(),
            purged: Vec::new(),
            bytes: bytes_total,
            index: self.cache.index().clone(),
            cache_root: self.cache.root().to_path_buf(),
        };
        Ok(report)
    }

    /// Synchronise, en réessayant après chaque erreur. `false` : arrêt demandé.
    fn sync_and_report(&mut self) -> bool {
        loop {
            match self.sync() {
                Ok(mut report) => {
                    // Purge après l'index : les anciens objets ne sont plus référencés.
                    report.purged = self.cache.purge().unwrap_or_default();
                    return self.events.send(AssetEvent::Synced(report)).is_ok();
                }
                Err(e) => {
                    if self.stopping
                        || self.events.send(AssetEvent::Error(e.to_string())).is_err()
                        || !self.pause(self.config.retry_delay)
                    {
                        return false;
                    }
                }
            }
        }
    }

    /// Traite les messages de contrôle : (continuer ?, resynchroniser ?).
    fn handle_control(&mut self) -> (bool, bool) {
        let mut resync = false;
        loop {
            match self.control.try_recv() {
                Ok(Control::SyncNow) => resync = true,
                Ok(Control::SetZones(zones)) => {
                    self.config.zones = zones;
                    resync = true;
                }
                Ok(Control::Stop) | Err(TryRecvError::Disconnected) => return (false, resync),
                Err(TryRecvError::Empty) => return (true, resync),
            }
        }
    }

    /// Attend `delay` en restant à l'écoute des messages. `false` : arrêt demandé.
    fn pause(&mut self, delay: Duration) -> bool {
        match self.control.recv_timeout(delay) {
            Ok(Control::Stop) | Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => false,
            Ok(Control::SetZones(zones)) => {
                self.config.zones = zones;
                true
            }
            Ok(Control::SyncNow) | Err(std::sync::mpsc::RecvTimeoutError::Timeout) => true,
        }
    }

    fn run(mut self) {
        if !self.sync_and_report() {
            return;
        }
        loop {
            let (alive, resync) = self.handle_control();
            if !alive {
                return;
            }
            let newer = if resync {
                true
            } else {
                match self.wait_revision() {
                    Ok(revision) => revision != self.revision,
                    Err(e) => {
                        if self.events.send(AssetEvent::Error(e.to_string())).is_err()
                            || !self.pause(self.config.retry_delay)
                        {
                            return;
                        }
                        true
                    }
                }
            };
            if newer && !self.sync_and_report() {
                return;
            }
        }
    }
}

impl AssetStreamer {
    /// Ouvre le cache et lance le fil : première synchronisation immédiate, puis attente
    /// des nouvelles révisions du serveur.
    ///
    /// # Errors
    /// [`AssetError::Io`] si le cache ne peut pas être ouvert.
    pub fn start(config: StreamerConfig) -> Result<Self, AssetError> {
        let cache = AssetCache::open(&config.cache_root)?;
        let agent: ureq::Agent = ureq::Agent::config_builder()
            // Serveur de jeu en direct (réseau local ou Internet), jamais via un proxy.
            .proxy(None)
            .timeout_global(Some(config.poll_wait + Duration::from_secs(30)))
            .build()
            .into();
        let (events_tx, events) = channel();
        let (control, control_rx) = channel();
        let worker = Worker {
            agent,
            revision: cache.index().revision,
            config,
            cache,
            events: events_tx,
            control: control_rx,
            stopping: false,
        };
        let thread = std::thread::Builder::new()
            .name("se_assets.streamer".into())
            .spawn(move || {
                se_threads::background();
                worker.run();
            })
            .map_err(|e| AssetError::Io {
                path: "<fil de streaming>".into(),
                message: e.to_string(),
            })?;
        Ok(Self {
            events,
            control,
            thread: Some(thread),
        })
    }

    /// Événement suivant, sans attendre.
    #[must_use]
    pub fn try_next(&self) -> Option<AssetEvent> {
        self.events.try_recv().ok()
    }

    /// Événement suivant, en attendant au plus `timeout`.
    #[must_use]
    pub fn next_timeout(&self, timeout: Duration) -> Option<AssetEvent> {
        self.events.recv_timeout(timeout).ok()
    }

    /// Demande une synchronisation immédiate (notification reçue par un autre canal).
    pub fn sync_now(&self) {
        let _ = self.control.send(Control::SyncNow);
    }

    /// Change les zones gardées en cache (chargement par zone) et resynchronise.
    pub fn set_zones(&self, zones: ZoneSet) {
        let _ = self.control.send(Control::SetZones(zones));
    }

    /// Arrête le fil (attend au plus `poll_wait`).
    pub fn stop(&mut self) {
        let _ = self.control.send(Control::Stop);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for AssetStreamer {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::AssetServer;

    fn temp(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("se_assets_streamer_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn synced(streamer: &AssetStreamer) -> SyncReport {
        let mut before = DownloadProgress::default();
        loop {
            match streamer.next_timeout(Duration::from_secs(20)) {
                Some(AssetEvent::Synced(r)) => {
                    assert_eq!(before.done, before.total, "tout est annoncé reçu");
                    return r;
                }
                Some(AssetEvent::Progress(now)) => {
                    assert!(now.done >= before.done && now.done <= now.total);
                    before = now;
                }
                Some(AssetEvent::Error(e)) => panic!("erreur de streaming : {e}"),
                None => panic!("aucune synchronisation en 20 s"),
            }
        }
    }

    #[test]
    fn streams_zones_and_follows_pushes() {
        let server_dir = temp("srv");
        std::fs::create_dir_all(server_dir.join("zones/foret")).unwrap();
        std::fs::create_dir_all(server_dir.join("zones/ville")).unwrap();
        std::fs::write(server_dir.join("logo.png"), b"logo v1").unwrap();
        std::fs::write(server_dir.join("zones/foret/arbre.png"), b"arbre").unwrap();
        std::fs::write(server_dir.join("zones/ville/maison.png"), b"maison").unwrap();
        let server = AssetServer::start(&server_dir, "127.0.0.1:0".parse().unwrap()).unwrap();

        let cache_dir = temp("cache");
        let mut config = StreamerConfig::new(server.url(), &cache_dir);
        config.zones = ZoneSet::only(["foret"]);
        config.poll_wait = Duration::from_millis(300);
        let streamer = AssetStreamer::start(config).unwrap();
        let first = synced(&streamer);
        assert_eq!(first.downloaded, ["logo.png", "zones/foret/arbre.png"]);
        assert_eq!(first.revision, 1);

        // Changement côté serveur + push : le client est notifié et ne retélécharge que ça.
        std::fs::write(server_dir.join("logo.png"), b"logo v2").unwrap();
        let push = server.republish().unwrap();
        assert_eq!(push.revision, 2);
        assert_eq!(push.changes.changed, ["logo.png"]);
        let second = synced(&streamer);
        assert_eq!(second.downloaded, ["logo.png"]);
        assert_eq!(second.purged.len(), 1, "ancien logo purgé");
        let cache = AssetCache::open(&cache_dir).unwrap();
        assert_eq!(
            std::fs::read(cache.resolve("logo.png").unwrap()).unwrap(),
            b"logo v2"
        );
        assert_eq!(cache.object_files().unwrap().len(), 2);

        // Changement de zone : la forêt part du cache, la ville arrive.
        streamer.set_zones(ZoneSet::only(["ville"]));
        let third = synced(&streamer);
        assert_eq!(third.downloaded, ["zones/ville/maison.png"]);
        assert_eq!(third.removed, ["zones/foret/arbre.png"]);
        assert!(third.index.files.contains_key("zones/ville/maison.png"));

        // Push sans changement : même révision.
        assert_eq!(server.republish().unwrap().revision, 2);
        let _ = std::fs::remove_dir_all(&server_dir);
        let _ = std::fs::remove_dir_all(&cache_dir);
    }

    #[test]
    fn unknown_zone_and_dead_server_are_reported() {
        let cache_dir = temp("dead");
        let mut config = StreamerConfig::new("http://127.0.0.1:9", &cache_dir);
        config.retry_delay = Duration::from_millis(50);
        let streamer = AssetStreamer::start(config).unwrap();
        match streamer.next_timeout(Duration::from_secs(20)) {
            Some(AssetEvent::Error(e)) => assert!(e.contains("127.0.0.1:9"), "{e}"),
            other => panic!("erreur attendue, reçu {other:?}"),
        }
        drop(streamer);
        let _ = std::fs::remove_dir_all(&cache_dir);
    }
}
