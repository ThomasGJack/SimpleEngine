//! Serveur HTTP d'assets (`axum`, fil à part) : manifeste, fichiers par hash, révisions.
//!
//! Routes :
//!
//! - `GET /manifest` : manifeste publié (JSON `.semanifest`).
//! - `GET /revision?after=N&wait_ms=M` : attend (au plus `M` ms) une révision > `N`, puis
//!   renvoie la révision actuelle. Les clients s'en servent comme notification.
//! - `GET /files/<hash>` : contenu d'un fichier publié, désigné par son hash.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};
use std::time::Duration;

use axum::Router;
use axum::extract::{Path as UrlPath, State};
use axum::http::{StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use serde::Serialize;
use tokio::sync::{oneshot, watch};

use crate::{AssetError, AssetManifest, ManifestChanges};

/// Attente maximale acceptée pour `/revision` (au-delà, la valeur est plafonnée).
const MAX_WAIT: Duration = Duration::from_secs(30);

struct Published {
    manifest: AssetManifest,
    json: String,
    path_by_hash: HashMap<String, String>,
}

impl Published {
    fn new(manifest: AssetManifest) -> Self {
        let path_by_hash = manifest
            .files
            .iter()
            .map(|(p, e)| (e.hash.clone(), p.clone()))
            .collect();
        Self {
            json: manifest.to_json(),
            manifest,
            path_by_hash,
        }
    }
}

struct Shared {
    root: PathBuf,
    current: RwLock<Arc<Published>>,
    revision: watch::Sender<u64>,
}

impl Shared {
    fn current(&self) -> Arc<Published> {
        match self.current.read() {
            Ok(guard) => Arc::clone(&guard),
            Err(poisoned) => Arc::clone(&poisoned.into_inner()),
        }
    }
}

/// Résultat d'une publication (`push_assets`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PushReport {
    /// Révision publiée (inchangée si rien n'a bougé).
    pub revision: u64,
    /// Nombre de fichiers publiés.
    pub files: usize,
    /// Ce qui a changé depuis la publication précédente.
    pub changes: ManifestChanges,
}

/// Serveur d'assets en cours d'exécution. S'arrête quand il est détruit.
pub struct AssetServer {
    addr: SocketAddr,
    shared: Arc<Shared>,
    shutdown: Option<oneshot::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

fn text(status: StatusCode, content_type: &'static str, body: impl Into<String>) -> Response {
    (status, [(header::CONTENT_TYPE, content_type)], body.into()).into_response()
}

fn query_u64(uri: &Uri, name: &str) -> Option<u64> {
    uri.query()?
        .split('&')
        .filter_map(|kv| kv.split_once('='))
        .find(|(k, _)| *k == name)
        .and_then(|(_, v)| v.parse().ok())
}

async fn manifest_route(State(shared): State<Arc<Shared>>) -> Response {
    text(
        StatusCode::OK,
        "application/json",
        shared.current().json.clone(),
    )
}

async fn revision_route(State(shared): State<Arc<Shared>>, uri: Uri) -> Response {
    let after = query_u64(&uri, "after").unwrap_or(0);
    let wait = Duration::from_millis(query_u64(&uri, "wait_ms").unwrap_or(0)).min(MAX_WAIT);
    let mut rx = shared.revision.subscribe();
    let deadline = tokio::time::Instant::now() + wait;
    loop {
        let current = *rx.borrow_and_update();
        if current > after {
            return text(StatusCode::OK, "text/plain", current.to_string());
        }
        match tokio::time::timeout_at(deadline, rx.changed()).await {
            Ok(Ok(())) => {}
            _ => return text(StatusCode::OK, "text/plain", current.to_string()),
        }
    }
}

async fn file_route(State(shared): State<Arc<Shared>>, UrlPath(hash): UrlPath<String>) -> Response {
    let published = shared.current();
    let Some(rel) = published.path_by_hash.get(&hash).cloned() else {
        return text(
            StatusCode::NOT_FOUND,
            "text/plain",
            format!(
                "aucun asset publié avec le hash « {hash} » (révision {}) : relisez /manifest",
                published.manifest.revision
            ),
        );
    };
    let path = shared.root.join(&rel);
    match tokio::task::spawn_blocking(move || std::fs::read(path)).await {
        Ok(Ok(bytes)) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "application/octet-stream")],
            bytes,
        )
            .into_response(),
        Ok(Err(e)) => text(
            StatusCode::INTERNAL_SERVER_ERROR,
            "text/plain",
            format!("asset « {rel} » illisible sur le serveur : {e}"),
        ),
        Err(e) => text(
            StatusCode::INTERNAL_SERVER_ERROR,
            "text/plain",
            e.to_string(),
        ),
    }
}

impl AssetServer {
    /// Calcule le manifeste de `root` (révision 1) et le sert sur `bind`
    /// (ex. `127.0.0.1:0` pour un port libre, `0.0.0.0:7879` pour le réseau local).
    ///
    /// # Errors
    /// [`AssetError::Io`] si le dossier est illisible, [`AssetError::Server`] si
    /// l'adresse est prise ou invalide.
    pub fn start(root: impl Into<PathBuf>, bind: SocketAddr) -> Result<Self, AssetError> {
        let root = root.into();
        let mut manifest = AssetManifest::scan(&root)?;
        manifest.revision = 1;
        let (revision, _) = watch::channel(1);
        let shared = Arc::new(Shared {
            root,
            current: RwLock::new(Arc::new(Published::new(manifest))),
            revision,
        });
        let server_err = |message: String| AssetError::Server {
            addr: bind.to_string(),
            message,
        };
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("se_assets.http")
            .enable_all()
            .build()
            .map_err(|e| server_err(e.to_string()))?;
        let listener = runtime
            .block_on(async {
                // Par `std` : ce module se compile aussi pour une page web, qui n'écoute rien.
                let listener = std::net::TcpListener::bind(bind)?;
                listener.set_nonblocking(true)?;
                tokio::net::TcpListener::from_std(listener)
            })
            .map_err(|e| server_err(e.to_string()))?;
        let addr = listener
            .local_addr()
            .map_err(|e| server_err(e.to_string()))?;
        let app = Router::new()
            .route("/manifest", get(manifest_route))
            .route("/revision", get(revision_route))
            .route("/files/{hash}", get(file_route))
            .with_state(Arc::clone(&shared));
        let (shutdown, stop) = oneshot::channel::<()>();
        let thread = std::thread::Builder::new()
            .name("se_assets.server".into())
            .spawn(move || {
                runtime.block_on(async move {
                    let _ = axum::serve(listener, app)
                        .with_graceful_shutdown(async {
                            let _ = stop.await;
                        })
                        .await;
                });
            })
            .map_err(|e| server_err(e.to_string()))?;
        Ok(Self {
            addr,
            shared,
            shutdown: Some(shutdown),
            thread: Some(thread),
        })
    }

    /// Adresse réelle d'écoute.
    #[must_use]
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// URL de base (ex. `http://127.0.0.1:7879`).
    #[must_use]
    pub fn url(&self) -> String {
        format!("http://{}", self.addr)
    }

    /// Dossier publié.
    #[must_use]
    pub fn root(&self) -> &std::path::Path {
        &self.shared.root
    }

    /// Manifeste publié.
    #[must_use]
    pub fn manifest(&self) -> AssetManifest {
        self.shared.current().manifest.clone()
    }

    /// Relit le dossier (outil `push_assets`) : si des fichiers ont changé, publie une
    /// nouvelle révision et réveille les clients qui attendent sur `/revision`.
    ///
    /// # Errors
    /// [`AssetError::Io`] si le dossier est illisible (l'ancienne révision reste publiée).
    pub fn republish(&self) -> Result<PushReport, AssetError> {
        let mut manifest = AssetManifest::scan(&self.shared.root)?;
        let old = self.shared.current();
        let changes = old.manifest.changes_to(&manifest);
        if changes.is_empty() {
            return Ok(PushReport {
                revision: old.manifest.revision,
                files: old.manifest.files.len(),
                changes,
            });
        }
        manifest.revision = old.manifest.revision + 1;
        let report = PushReport {
            revision: manifest.revision,
            files: manifest.files.len(),
            changes,
        };
        let published = Arc::new(Published::new(manifest));
        match self.shared.current.write() {
            Ok(mut guard) => *guard = published,
            Err(poisoned) => *poisoned.into_inner() = published,
        }
        self.shared.revision.send_replace(report.revision);
        Ok(report)
    }

    /// Arrête le serveur et attend la fin de son fil.
    pub fn stop(&mut self) {
        if let Some(tx) = self.shutdown.take() {
            let _ = tx.send(());
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for AssetServer {
    fn drop(&mut self) {
        self.stop();
    }
}
