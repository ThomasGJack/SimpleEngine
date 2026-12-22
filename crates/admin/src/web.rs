//! Console web d'admin : HTTP sur **127.0.0.1 seulement** (comme le MCP), protégée par les
//! jetons des administrateurs d'`admin.toml` (`Authorization: Bearer JETON`). Pour y
//! accéder à distance : tunnel SSH (`ssh -L 7900:127.0.0.1:7900 serveur`).
//!
//! - `GET /` : page de la console (HTML + JS intégrés, aucune ressource externe).
//! - `GET /api/state` : état (joueurs, sanctions, alertes, mesures) + rôle de l'utilisateur.
//! - `POST /api/call` `{"tool": "admin_ban", "args": {…}}` : un outil `admin_*`, si le rôle
//!   de l'utilisateur le permet.
//! - `GET /metrics` : métriques Prometheus (pour Grafana).
//!
//! Le fil HTTP ne touche jamais au monde : chaque requête devient un [`WebRequest`] traité
//! par le serveur de jeu entre deux ticks, exactement comme un appel MCP.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use tokio::sync::oneshot;

use crate::AdminError;
use crate::config::AdminConfig;
use crate::roles::AdminPermission;
use crate::tools::permission_of;

/// Outil interne : état complet pour la page.
pub const STATE_TOOL: &str = "web_state";
/// Outil interne : texte Prometheus.
pub const METRICS_TOOL: &str = "web_metrics";

const PAGE: &str = include_str!("console.html");

/// Requête de la console web, à traiter sur le fil du jeu.
pub struct WebRequest {
    /// Administrateur authentifié (nom d'`admin.toml`).
    pub user: String,
    /// Outil (`admin_*`, [`STATE_TOOL`] ou [`METRICS_TOOL`]).
    pub tool: String,
    /// Arguments.
    pub args: Map<String, Value>,
    /// Réponse.
    pub reply: oneshot::Sender<Result<Value, String>>,
}

#[derive(Clone)]
struct Shared {
    config: Arc<AdminConfig>,
    requests: Sender<WebRequest>,
}

/// Console web démarrée.
pub struct AdminWeb {
    /// Requêtes à traiter (fil du jeu).
    pub requests: Receiver<WebRequest>,
    addr: SocketAddr,
    stop: Option<oneshot::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl AdminWeb {
    /// Démarre la console sur `127.0.0.1:<port>` (0 = port choisi par le système).
    ///
    /// # Errors
    /// Aucun administrateur configuré, port pris.
    pub fn start(config: AdminConfig, port: u16) -> Result<Self, AdminError> {
        Self::start_on(config, IpAddr::V4(Ipv4Addr::LOCALHOST), port)
    }

    /// Comme [`AdminWeb::start`], sur l'adresse `bind`. Réservé au conteneur Docker, dont le
    /// `127.0.0.1` est coupé de la machine : le port n'y est publié que sur le `127.0.0.1` de
    /// l'hôte.
    ///
    /// # Errors
    /// Aucun administrateur configuré, port pris.
    pub fn start_on(config: AdminConfig, bind: IpAddr, port: u16) -> Result<Self, AdminError> {
        if config.admins.is_empty() {
            return Err(AdminError::Web(
                "aucun administrateur dans admin.toml : ajoutez [[admins]] avec name, role et \
                 token_sha256 (`server --hash-admin-token JETON`)"
                    .into(),
            ));
        }
        let (tx, requests) = channel();
        let shared = Shared {
            config: Arc::new(config),
            requests: tx,
        };
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .thread_name("se-admin-web")
            .build()
            .map_err(|e| AdminError::Web(e.to_string()))?;
        let listener = runtime
            .block_on(tokio::net::TcpListener::bind((bind, port)))
            .map_err(|e| AdminError::Web(format!("port {bind}:{port} indisponible : {e}")))?;
        let addr = listener
            .local_addr()
            .map_err(|e| AdminError::Web(e.to_string()))?;
        let app = axum::Router::new()
            .route("/", get(|| async { Html(PAGE) }))
            .route("/api/state", get(state))
            .route("/api/call", post(call))
            .route("/metrics", get(metrics))
            .with_state(shared);
        let (stop, stopped) = oneshot::channel::<()>();
        let thread = std::thread::Builder::new()
            .name("se-admin-web".into())
            .spawn(move || {
                runtime.block_on(async move {
                    let _ = axum::serve(listener, app)
                        .with_graceful_shutdown(async move {
                            let _ = stopped.await;
                        })
                        .await;
                });
            })
            .map_err(|e| AdminError::Web(e.to_string()))?;
        Ok(Self {
            requests,
            addr,
            stop: Some(stop),
            thread: Some(thread),
        })
    }

    /// Adresse d'écoute.
    #[must_use]
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// URL de la console.
    #[must_use]
    pub fn url(&self) -> String {
        format!("http://{}/", self.addr)
    }

    /// Arrête le serveur HTTP.
    pub fn stop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for AdminWeb {
    fn drop(&mut self) {
        self.stop();
    }
}

fn error(status: StatusCode, message: impl Into<String>) -> Response {
    (status, Json(json!({ "error": message.into() }))).into_response()
}

/// Utilisateur authentifié par l'en-tête `Authorization: Bearer`.
fn user_of(shared: &Shared, headers: &HeaderMap) -> Result<(String, String), Response> {
    let token = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .unwrap_or_default();
    shared
        .config
        .authenticate(token)
        .map(|u| (u.name.clone(), u.role.clone()))
        .ok_or_else(|| {
            error(
                StatusCode::UNAUTHORIZED,
                "jeton absent ou inconnu (en-tête Authorization: Bearer JETON d'un \
                 administrateur d'admin.toml)",
            )
        })
}

fn allowed(shared: &Shared, user: &str, permission: AdminPermission) -> bool {
    shared
        .config
        .admins
        .iter()
        .find(|a| a.name == user)
        .is_some_and(|a| shared.config.allows(a, permission))
}

async fn forward(shared: &Shared, user: String, tool: &str, args: Map<String, Value>) -> Response {
    let (reply, answer) = oneshot::channel();
    let request = WebRequest {
        user,
        tool: tool.to_owned(),
        args,
        reply,
    };
    if shared.requests.send(request).is_err() {
        return error(StatusCode::SERVICE_UNAVAILABLE, "serveur de jeu arrêté");
    }
    match tokio::time::timeout(std::time::Duration::from_secs(10), answer).await {
        Ok(Ok(Ok(value))) => Json(value).into_response(),
        Ok(Ok(Err(message))) => error(StatusCode::BAD_REQUEST, message),
        _ => error(
            StatusCode::GATEWAY_TIMEOUT,
            "le serveur de jeu n'a pas répondu en 10 s",
        ),
    }
}

async fn state(State(shared): State<Shared>, headers: HeaderMap) -> Response {
    let (user, role) = match user_of(&shared, &headers) {
        Ok(u) => u,
        Err(r) => return r,
    };
    let permissions: Vec<&str> = shared
        .config
        .role(&role)
        .map(|r| r.permissions.iter().map(|p| p.name()).collect())
        .unwrap_or_default();
    let mut args = Map::new();
    args.insert(
        "me".into(),
        json!({ "name": user, "role": role, "permissions": permissions }),
    );
    forward(&shared, user, STATE_TOOL, args).await
}

#[derive(Deserialize)]
struct CallBody {
    tool: String,
    #[serde(default)]
    args: Map<String, Value>,
}

async fn call(
    State(shared): State<Shared>,
    headers: HeaderMap,
    Json(body): Json<CallBody>,
) -> Response {
    let (user, role) = match user_of(&shared, &headers) {
        Ok(u) => u,
        Err(r) => return r,
    };
    let Some(permission) = permission_of(&body.tool) else {
        return error(
            StatusCode::NOT_FOUND,
            format!(
                "outil « {} » inconnu ; outils : {}",
                body.tool,
                crate::tools::admin_tool_defs()
                    .iter()
                    .map(|d| d.name)
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        );
    };
    if !allowed(&shared, &user, permission) {
        return error(
            StatusCode::FORBIDDEN,
            format!(
                "le rôle « {role} » de {user} ne permet pas « {} » (permission {})",
                body.tool,
                permission.name()
            ),
        );
    }
    forward(&shared, user, &body.tool, body.args).await
}

async fn metrics(State(shared): State<Shared>, headers: HeaderMap) -> Response {
    let (user, _) = match user_of(&shared, &headers) {
        Ok(u) => u,
        Err(r) => return r,
    };
    let response = forward(&shared, user, METRICS_TOOL, Map::new()).await;
    if response.status() != StatusCode::OK {
        return response;
    }
    let bytes = axum::body::to_bytes(response.into_body(), 4 << 20)
        .await
        .unwrap_or_default();
    let text = serde_json::from_slice::<Value>(&bytes)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default();
    (
        [(
            header::CONTENT_TYPE,
            "text/plain; version=0.0.4; charset=utf-8",
        )],
        text,
    )
        .into_response()
}
