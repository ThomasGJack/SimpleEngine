//! Annuaire de serveurs : les serveurs s'enregistrent et envoient un battement régulier, le
//! launcher (ou l'IA, outil MCP `list_servers`) lit la liste.
//!
//! Routes HTTP de [`DirectoryServer`] :
//!
//! - `POST /register` : corps JSON [`ServerEntry`] ; enregistre ou rafraîchit (battement).
//! - `POST /unregister` : corps JSON `{"address": "ip:port"}`.
//! - `GET /servers` : `{"version": 1, "servers": [...]}`, entrées vivantes seulement.
//! - `GET /news` et `GET /launcher` : fil d'actualités et manifeste du launcher, s'ils
//!   ont été donnés au démarrage (le launcher n'a ainsi qu'une adresse à connaître).
//!
//! Une entrée sans battement depuis `ttl` disparaît.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use axum::Router;
use axum::extract::State;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use serde::{Deserialize, Serialize};
use tokio::sync::oneshot;

use crate::error::CommunityError;

/// Version de la réponse `/servers`.
pub const DIRECTORY_VERSION: u32 = 1;
/// Durée de vie d'une entrée sans battement.
pub const DEFAULT_TTL: Duration = Duration::from_secs(30);
/// Intervalle conseillé entre deux battements.
pub const DEFAULT_HEARTBEAT: Duration = Duration::from_secs(10);
/// Nombre maximal d'entrées (protection contre l'inondation).
pub const MAX_SERVERS: usize = 10_000;
/// Taille maximale d'une requête.
const MAX_BODY: usize = 16 * 1024;

/// Un serveur de jeu annoncé.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerEntry {
    /// Nom affiché.
    pub name: String,
    /// Adresse de connexion « ip:port » (clé de l'entrée).
    pub address: String,
    /// Joueurs connectés.
    #[serde(default)]
    pub players: u32,
    /// Places.
    #[serde(default)]
    pub max_players: u32,
    /// Version du jeu.
    #[serde(default)]
    pub version: String,
    /// Mode, carte, langue…
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
}

impl ServerEntry {
    /// Vérifie les champs.
    ///
    /// # Errors
    /// Nom vide ou trop long, adresse invalide.
    pub fn validate(&self) -> Result<(), CommunityError> {
        if self.name.trim().is_empty() || self.name.chars().count() > 64 {
            return Err(CommunityError::Invalid(format!(
                "nom de serveur « {} » refusé : 1 à 64 caractères",
                self.name
            )));
        }
        if self.address.parse::<SocketAddr>().is_err() {
            return Err(CommunityError::Invalid(format!(
                "adresse « {} » refusée : « ip:port » attendu (ex. 127.0.0.1:7777)",
                self.address
            )));
        }
        if self.tags.len() > 16 {
            return Err(CommunityError::Invalid("16 étiquettes au plus".into()));
        }
        Ok(())
    }
}

/// Réponse de `GET /servers`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerListing {
    /// Version ([`DIRECTORY_VERSION`]).
    pub version: u32,
    /// Serveurs vivants, triés par joueurs décroissants puis par nom.
    pub servers: Vec<ServerEntry>,
}

/// Liste en mémoire, avec expiration.
#[derive(Debug)]
pub struct ServerList {
    ttl: Duration,
    entries: BTreeMap<String, (ServerEntry, Instant)>,
}

impl ServerList {
    /// Liste vide ; une entrée expire après `ttl` sans battement.
    #[must_use]
    pub fn new(ttl: Duration) -> Self {
        Self {
            ttl,
            entries: BTreeMap::new(),
        }
    }

    /// Enregistre ou rafraîchit une entrée.
    ///
    /// # Errors
    /// Entrée invalide, annuaire plein.
    pub fn register(&mut self, entry: ServerEntry, now: Instant) -> Result<(), CommunityError> {
        entry.validate()?;
        self.expire(now);
        if !self.entries.contains_key(&entry.address) && self.entries.len() >= MAX_SERVERS {
            return Err(CommunityError::Invalid(format!(
                "annuaire plein ({MAX_SERVERS} serveurs)"
            )));
        }
        self.entries.insert(entry.address.clone(), (entry, now));
        Ok(())
    }

    /// Retire une entrée ; `true` si elle existait.
    pub fn unregister(&mut self, address: &str) -> bool {
        self.entries.remove(address).is_some()
    }

    fn expire(&mut self, now: Instant) {
        let ttl = self.ttl;
        self.entries
            .retain(|_, (_, seen)| now.saturating_duration_since(*seen) < ttl);
    }

    /// Entrées vivantes à l'instant `now`.
    pub fn listing(&mut self, now: Instant) -> ServerListing {
        self.expire(now);
        let mut servers: Vec<ServerEntry> = self.entries.values().map(|(e, _)| e.clone()).collect();
        servers.sort_by(|a, b| b.players.cmp(&a.players).then_with(|| a.name.cmp(&b.name)));
        ServerListing {
            version: DIRECTORY_VERSION,
            servers,
        }
    }
}

/// Options de [`DirectoryServer::start`].
#[derive(Debug, Clone)]
pub struct DirectoryOptions {
    /// Durée de vie d'une entrée sans battement.
    pub ttl: Duration,
    /// Fichier `news.json` servi sur `/news`.
    pub news_file: Option<PathBuf>,
    /// Fichier `launcher.json` servi sur `/launcher`.
    pub launcher_file: Option<PathBuf>,
}

impl Default for DirectoryOptions {
    fn default() -> Self {
        Self {
            ttl: DEFAULT_TTL,
            news_file: None,
            launcher_file: None,
        }
    }
}

struct Shared {
    list: Mutex<ServerList>,
    options: DirectoryOptions,
}

impl Shared {
    fn list(&self) -> std::sync::MutexGuard<'_, ServerList> {
        self.list.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn reply(status: StatusCode, content_type: &'static str, body: impl Into<String>) -> Response {
    (status, [(header::CONTENT_TYPE, content_type)], body.into()).into_response()
}

async fn servers_route(State(shared): State<Arc<Shared>>) -> Response {
    let listing = shared.list().listing(Instant::now());
    reply(
        StatusCode::OK,
        "application/json",
        serde_json::to_string(&listing).unwrap_or_default(),
    )
}

async fn register_route(State(shared): State<Arc<Shared>>, body: String) -> Response {
    if body.len() > MAX_BODY {
        return reply(
            StatusCode::PAYLOAD_TOO_LARGE,
            "text/plain",
            "requête trop grande",
        );
    }
    let entry: ServerEntry = match serde_json::from_str(&body) {
        Ok(e) => e,
        Err(e) => {
            return reply(
                StatusCode::BAD_REQUEST,
                "text/plain",
                format!(
                    "entrée de serveur invalide : {e} ; champs : name, address, players, max_players, version, tags"
                ),
            );
        }
    };
    match shared.list().register(entry, Instant::now()) {
        Ok(()) => reply(
            StatusCode::OK,
            "application/json",
            format!("{{\"ttl_seconds\": {}}}", shared.options.ttl.as_secs()),
        ),
        Err(e) => reply(StatusCode::BAD_REQUEST, "text/plain", e.to_string()),
    }
}

#[derive(Deserialize)]
struct Unregister {
    address: String,
}

async fn unregister_route(State(shared): State<Arc<Shared>>, body: String) -> Response {
    match serde_json::from_str::<Unregister>(&body) {
        Ok(u) => {
            let removed = shared.list().unregister(&u.address);
            reply(
                StatusCode::OK,
                "application/json",
                format!("{{\"removed\": {removed}}}"),
            )
        }
        Err(e) => reply(
            StatusCode::BAD_REQUEST,
            "text/plain",
            format!("{{\"address\"}} attendu : {e}"),
        ),
    }
}

async fn file_route(path: Option<PathBuf>, what: &str) -> Response {
    let Some(path) = path else {
        return reply(
            StatusCode::NOT_FOUND,
            "text/plain",
            format!("aucun fichier {what} configuré sur cet annuaire"),
        );
    };
    match tokio::task::spawn_blocking(move || std::fs::read_to_string(path)).await {
        Ok(Ok(text)) => reply(StatusCode::OK, "application/json", text),
        Ok(Err(e)) => reply(
            StatusCode::NOT_FOUND,
            "text/plain",
            format!("{what} illisible : {e}"),
        ),
        Err(e) => reply(
            StatusCode::INTERNAL_SERVER_ERROR,
            "text/plain",
            e.to_string(),
        ),
    }
}

async fn news_route(State(shared): State<Arc<Shared>>) -> Response {
    file_route(shared.options.news_file.clone(), "news.json").await
}

async fn launcher_route(State(shared): State<Arc<Shared>>) -> Response {
    file_route(shared.options.launcher_file.clone(), "launcher.json").await
}

/// Annuaire HTTP en cours d'exécution (fil à part). S'arrête quand il est détruit.
pub struct DirectoryServer {
    addr: SocketAddr,
    shutdown: Option<oneshot::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl DirectoryServer {
    /// Démarre l'annuaire sur `bind` (ex. `127.0.0.1:0`).
    ///
    /// # Errors
    /// Adresse prise ou runtime impossible à créer.
    pub fn start(bind: SocketAddr, options: DirectoryOptions) -> Result<Self, CommunityError> {
        let err = |message: String| CommunityError::Server {
            addr: bind.to_string(),
            message,
        };
        let shared = Arc::new(Shared {
            list: Mutex::new(ServerList::new(options.ttl)),
            options,
        });
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .thread_name("se_community.http")
            .enable_all()
            .build()
            .map_err(|e| err(e.to_string()))?;
        let listener = runtime
            .block_on(tokio::net::TcpListener::bind(bind))
            .map_err(|e| err(e.to_string()))?;
        let addr = listener.local_addr().map_err(|e| err(e.to_string()))?;
        let app = Router::new()
            .route("/servers", get(servers_route))
            .route("/register", post(register_route))
            .route("/unregister", post(unregister_route))
            .route("/news", get(news_route))
            .route("/launcher", get(launcher_route))
            .with_state(shared);
        let (shutdown, stop) = oneshot::channel::<()>();
        let thread = std::thread::Builder::new()
            .name("se_community.directory".into())
            .spawn(move || {
                runtime.block_on(async move {
                    let _ = axum::serve(listener, app)
                        .with_graceful_shutdown(async {
                            let _ = stop.await;
                        })
                        .await;
                });
            })
            .map_err(|e| err(e.to_string()))?;
        Ok(Self {
            addr,
            shutdown: Some(shutdown),
            thread: Some(thread),
        })
    }

    /// Adresse réelle.
    #[must_use]
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// URL de base (`http://ip:port`).
    #[must_use]
    pub fn url(&self) -> String {
        format!("http://{}", self.addr)
    }
}

impl Drop for DirectoryServer {
    fn drop(&mut self) {
        if let Some(tx) = self.shutdown.take() {
            let _ = tx.send(());
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Client HTTP de l'annuaire (serveurs de jeu, launcher, outils MCP).
#[derive(Clone)]
pub struct DirectoryClient {
    base: String,
    agent: ureq::Agent,
}

impl std::fmt::Debug for DirectoryClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DirectoryClient")
            .field("base", &self.base)
            .finish()
    }
}

impl DirectoryClient {
    /// Client vers `base_url` (ex. `http://127.0.0.1:7880`).
    #[must_use]
    pub fn new(base_url: &str) -> Self {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .proxy(None)
            .timeout_global(Some(Duration::from_secs(5)))
            .http_status_as_error(false)
            .build()
            .into();
        Self {
            base: base_url.trim_end_matches('/').to_owned(),
            agent,
        }
    }

    /// URL de base.
    #[must_use]
    pub fn base_url(&self) -> &str {
        &self.base
    }

    fn read(
        &self,
        mut response: ureq::http::Response<ureq::Body>,
        url: &str,
    ) -> Result<String, CommunityError> {
        let status = response.status();
        let body = response
            .body_mut()
            .with_config()
            .limit(4 * 1024 * 1024)
            .read_to_string()
            .map_err(|e| CommunityError::Http {
                url: url.into(),
                message: e.to_string(),
            })?;
        if status.is_success() {
            Ok(body)
        } else {
            Err(CommunityError::Http {
                url: url.into(),
                message: format!("HTTP {status} : {body}"),
            })
        }
    }

    fn get(&self, route: &str) -> Result<String, CommunityError> {
        let url = format!("{}{route}", self.base);
        let response = self
            .agent
            .get(&url)
            .call()
            .map_err(|e| CommunityError::Http {
                url: url.clone(),
                message: e.to_string(),
            })?;
        self.read(response, &url)
    }

    fn post(&self, route: &str, body: &str) -> Result<String, CommunityError> {
        let url = format!("{}{route}", self.base);
        let response = self
            .agent
            .post(&url)
            .header("content-type", "application/json")
            .send(body)
            .map_err(|e| CommunityError::Http {
                url: url.clone(),
                message: e.to_string(),
            })?;
        self.read(response, &url)
    }

    /// Enregistre ou rafraîchit un serveur.
    ///
    /// # Errors
    /// Annuaire injoignable ou entrée refusée.
    pub fn register(&self, entry: &ServerEntry) -> Result<(), CommunityError> {
        let body = serde_json::to_string(entry).unwrap_or_default();
        self.post("/register", &body).map(|_| ())
    }

    /// Retire un serveur.
    ///
    /// # Errors
    /// Annuaire injoignable.
    pub fn unregister(&self, address: &str) -> Result<(), CommunityError> {
        let body = serde_json::json!({ "address": address }).to_string();
        self.post("/unregister", &body).map(|_| ())
    }

    /// Serveurs vivants.
    ///
    /// # Errors
    /// Annuaire injoignable ou réponse invalide.
    pub fn servers(&self) -> Result<ServerListing, CommunityError> {
        let text = self.get("/servers")?;
        serde_json::from_str(&text).map_err(|e| CommunityError::Http {
            url: format!("{}/servers", self.base),
            message: format!("réponse invalide : {e}"),
        })
    }

    /// Fil d'actualités servi par l'annuaire.
    ///
    /// # Errors
    /// Annuaire injoignable, pas de fil configuré, JSON invalide.
    pub fn news(&self) -> Result<crate::NewsFeed, CommunityError> {
        let text = self.get("/news")?;
        crate::NewsFeed::from_json(&text, &format!("{}/news", self.base))
    }

    /// Manifeste du launcher servi par l'annuaire.
    ///
    /// # Errors
    /// Annuaire injoignable, pas de manifeste configuré, JSON invalide.
    pub fn launcher_manifest(&self) -> Result<crate::LauncherManifest, CommunityError> {
        let text = self.get("/launcher")?;
        crate::LauncherManifest::from_json(&text, &format!("{}/launcher", self.base))
    }
}

/// Fournit l'entrée à jour à chaque battement (nombre de joueurs…).
pub type EntrySource = Box<dyn FnMut() -> ServerEntry + Send>;

/// Fil qui annonce un serveur à l'annuaire toutes les `interval`, et le retire à l'arrêt.
pub struct Heartbeat {
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
    last_error: Arc<Mutex<Option<String>>>,
    sent: Arc<std::sync::atomic::AtomicU64>,
}

impl Heartbeat {
    /// Démarre les battements (le premier part tout de suite).
    ///
    /// # Errors
    /// Fil impossible à créer.
    pub fn start(
        client: DirectoryClient,
        interval: Duration,
        mut source: EntrySource,
    ) -> Result<Self, CommunityError> {
        let stop = Arc::new(AtomicBool::new(false));
        let last_error = Arc::new(Mutex::new(None));
        let sent = Arc::new(std::sync::atomic::AtomicU64::new(0));
        let (stop2, err2, sent2) = (
            Arc::clone(&stop),
            Arc::clone(&last_error),
            Arc::clone(&sent),
        );
        let thread = std::thread::Builder::new()
            .name("se_community.heartbeat".into())
            .spawn(move || {
                let mut address = String::new();
                while !stop2.load(Ordering::Relaxed) {
                    let entry = source();
                    address.clone_from(&entry.address);
                    let result = client.register(&entry);
                    *err2.lock().unwrap_or_else(PoisonError::into_inner) =
                        result.err().map(|e| e.to_string());
                    sent2.fetch_add(1, Ordering::Relaxed);
                    let until = Instant::now() + interval;
                    while Instant::now() < until && !stop2.load(Ordering::Relaxed) {
                        std::thread::sleep(Duration::from_millis(20));
                    }
                }
                if !address.is_empty() {
                    let _ = client.unregister(&address);
                }
            })
            .map_err(|e| CommunityError::Invalid(e.to_string()))?;
        Ok(Self {
            stop,
            thread: Some(thread),
            last_error,
            sent,
        })
    }

    /// Nombre de battements envoyés.
    #[must_use]
    pub fn sent(&self) -> u64 {
        self.sent.load(Ordering::Relaxed)
    }

    /// Erreur du dernier battement.
    #[must_use]
    pub fn last_error(&self) -> Option<String> {
        self.last_error
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl Drop for Heartbeat {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, port: u16, players: u32) -> ServerEntry {
        ServerEntry {
            name: name.into(),
            address: format!("127.0.0.1:{port}"),
            players,
            max_players: 64,
            version: "0.1.0".into(),
            tags: vec![],
        }
    }

    #[test]
    fn list_expires_and_sorts() {
        let t0 = Instant::now();
        let mut list = ServerList::new(Duration::from_secs(30));
        list.register(entry("B", 1, 5), t0).unwrap();
        list.register(entry("A", 2, 9), t0 + Duration::from_secs(20))
            .unwrap();
        let names: Vec<_> = list
            .listing(t0 + Duration::from_secs(21))
            .servers
            .into_iter()
            .map(|e| e.name)
            .collect();
        assert_eq!(names, ["A", "B"]);
        assert_eq!(list.listing(t0 + Duration::from_secs(31)).servers.len(), 1);
        let err = list.register(
            ServerEntry {
                address: "x".into(),
                ..entry("C", 3, 0)
            },
            t0,
        );
        assert!(err.unwrap_err().to_string().contains("ip:port"));
    }
}
