//! Liste de serveurs : serveur maître HTTP (`axum`), enregistrement par battement de cœur,
//! recherche avec filtres.
//!
//! - Un serveur de jeu envoie `POST /v1/heartbeat` (JSON [`ServerInfo`]) toutes les
//!   ~10 s ([`Registrar`]). Son adresse est l'IP source de la requête + `port` (une adresse
//!   publique explicite n'est acceptée que si elle a la même IP, ou depuis la boucle locale).
//! - Sans battement pendant `ttl` (30 s par défaut), il disparaît de la liste.
//! - Les clients appellent `GET /v1/servers?not_full=true&tags=rp&region=eu…`
//!   ([`ServerFilter`], [`MasterClient::list`]).
//!
//! Le cœur ([`ServerRegistry`]) ne dépend pas du temps réel : testable à la milliseconde.

use std::collections::BTreeMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use axum::Router;
use axum::extract::{ConnectInfo, RawQuery, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use serde::{Deserialize, Serialize};
use tokio::sync::oneshot;

use crate::LobbyError;
use crate::http::{HttpClient, url_decode, url_encode};

/// Version de l'API du serveur maître.
pub const MASTER_API_VERSION: u32 = 1;
/// Durée de vie d'une entrée sans battement de cœur.
pub const DEFAULT_TTL: Duration = Duration::from_secs(30);
/// Intervalle conseillé entre deux battements.
pub const DEFAULT_HEARTBEAT: Duration = Duration::from_secs(10);
/// Résultats renvoyés au plus par requête.
pub const MAX_RESULTS: usize = 1000;
/// Serveurs enregistrés au plus (protection mémoire).
pub const MAX_SERVERS: usize = 20_000;

/// Ce qu'un serveur de jeu annonce à chaque battement de cœur.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerInfo {
    /// Nom affiché.
    pub name: String,
    /// Port UDP du jeu.
    pub port: u16,
    /// Adresse publique explicite (`ip:port`), sinon IP source + `port`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub address: Option<String>,
    /// Jeu (nom du `.seproj`), pour qu'un maître serve plusieurs jeux.
    #[serde(default)]
    pub game: String,
    /// Joueurs en jeu.
    pub players: u32,
    /// Places.
    pub max_players: u32,
    /// Joueurs en file d'attente.
    #[serde(default)]
    pub queue: u32,
    /// Étiquettes libres (`rp`, `survie`, `fr`…).
    #[serde(default)]
    pub tags: Vec<String>,
    /// Version du protocole réseau du serveur.
    pub protocol_version: u32,
    /// Mot de passe demandé.
    #[serde(default)]
    pub password: bool,
    /// Région (`eu`, `na`, `asia`…).
    #[serde(default)]
    pub region: String,
    /// Liste blanche active.
    #[serde(default)]
    pub whitelist: bool,
    /// Phase 88 : nombre de mods imposés (0 = vanilla).
    #[serde(default)]
    pub mods: u32,
    /// Phase 88 : taille totale des mods à télécharger, en octets.
    #[serde(default)]
    pub mods_bytes: u64,
    /// Phase 88 : URL du serveur d'assets qui publie la liste des mods (`mods.json`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mods_url: Option<String>,
}

impl ServerInfo {
    /// Phase 88 : étiquette « moddé » ou « vanilla » de la liste des serveurs.
    #[must_use]
    pub fn label(&self) -> &'static str {
        if self.mods > 0 { "moddé" } else { "vanilla" }
    }

    /// Valide les champs (longueurs, places).
    ///
    /// # Errors
    /// Message lisible.
    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() || self.name.len() > 64 {
            return Err("nom vide ou de plus de 64 caractères".into());
        }
        if self.port == 0 {
            return Err("port 0 invalide".into());
        }
        if self.tags.len() > 16 || self.tags.iter().any(|t| t.is_empty() || t.len() > 24) {
            return Err("16 étiquettes au plus, de 1 à 24 caractères".into());
        }
        if self.region.len() > 16 || self.game.len() > 64 {
            return Err("région (16) ou jeu (64) trop long".into());
        }
        Ok(())
    }
}

/// Une ligne de la liste.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerEntry {
    /// Adresse à laquelle se connecter.
    pub address: String,
    /// Informations annoncées.
    #[serde(flatten)]
    pub info: ServerInfo,
    /// Âge du dernier battement (ms).
    pub last_seen_ms: u64,
}

/// Filtres de recherche (tous optionnels, combinés par « et »).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerFilter {
    /// Sous-chaîne du nom (casse ignorée).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Jeu exact.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game: Option<String>,
    /// Au moins tant de joueurs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_players: Option<u32>,
    /// Au plus tant de joueurs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_players: Option<u32>,
    /// Au moins tant de places libres (1 = pas plein).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub free_slots: Option<u32>,
    /// Exclure les serveurs vides.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub not_empty: bool,
    /// Toutes ces étiquettes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// Version de protocole exacte (celle du client : serveurs compatibles seulement).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub protocol_version: Option<u32>,
    /// `Some(false)` : sans mot de passe ; `Some(true)` : avec.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<bool>,
    /// Région exacte.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region: Option<String>,
    /// Résultats au plus (100 par défaut, [`MAX_RESULTS`] au plus).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<usize>,
}

impl ServerFilter {
    /// Vrai si le serveur passe tous les filtres.
    #[must_use]
    pub fn matches(&self, info: &ServerInfo) -> bool {
        let free = info.max_players.saturating_sub(info.players);
        self.name
            .as_ref()
            .is_none_or(|n| info.name.to_lowercase().contains(&n.to_lowercase()))
            && self.game.as_ref().is_none_or(|g| &info.game == g)
            && self.min_players.is_none_or(|m| info.players >= m)
            && self.max_players.is_none_or(|m| info.players <= m)
            && self.free_slots.is_none_or(|m| free >= m)
            && (!self.not_empty || info.players > 0)
            && self
                .tags
                .iter()
                .all(|t| info.tags.iter().any(|it| it.eq_ignore_ascii_case(t)))
            && self
                .protocol_version
                .is_none_or(|v| info.protocol_version == v)
            && self.password.is_none_or(|p| info.password == p)
            && self
                .region
                .as_ref()
                .is_none_or(|r| info.region.eq_ignore_ascii_case(r))
    }

    /// Chaîne de requête (`name=…&tags=a,b…`), sans `?`.
    #[must_use]
    pub fn to_query(&self) -> String {
        let mut parts = Vec::new();
        let mut push = |k: &str, v: String| parts.push(format!("{k}={}", url_encode(&v)));
        if let Some(v) = &self.name {
            push("name", v.clone());
        }
        if let Some(v) = &self.game {
            push("game", v.clone());
        }
        if let Some(v) = self.min_players {
            push("min_players", v.to_string());
        }
        if let Some(v) = self.max_players {
            push("max_players", v.to_string());
        }
        if let Some(v) = self.free_slots {
            push("free_slots", v.to_string());
        }
        if self.not_empty {
            push("not_empty", "true".into());
        }
        if !self.tags.is_empty() {
            push("tags", self.tags.join(","));
        }
        if let Some(v) = self.protocol_version {
            push("protocol_version", v.to_string());
        }
        if let Some(v) = self.password {
            push("password", v.to_string());
        }
        if let Some(v) = &self.region {
            push("region", v.clone());
        }
        if let Some(v) = self.limit {
            push("limit", v.to_string());
        }
        parts.join("&")
    }

    /// Lit une chaîne de requête.
    ///
    /// # Errors
    /// Message lisible (paramètre inconnu, nombre invalide), avec la liste des paramètres.
    pub fn from_query(query: &str) -> Result<Self, String> {
        let mut filter = Self::default();
        for pair in query.split('&').filter(|p| !p.is_empty()) {
            let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
            let v = url_decode(v);
            let num = |v: &str| {
                v.parse::<u32>()
                    .map_err(|_| format!("paramètre « {k} » : nombre entier attendu, reçu « {v} »"))
            };
            let boolean = |v: &str| match v {
                "true" | "1" => Ok(true),
                "false" | "0" => Ok(false),
                _ => Err(format!(
                    "paramètre « {k} » : true ou false attendu, reçu « {v} »"
                )),
            };
            match k {
                "name" => filter.name = Some(v),
                "game" => filter.game = Some(v),
                "min_players" => filter.min_players = Some(num(&v)?),
                "max_players" => filter.max_players = Some(num(&v)?),
                "free_slots" => filter.free_slots = Some(num(&v)?),
                "not_full" => {
                    if boolean(&v)? {
                        filter.free_slots = Some(filter.free_slots.unwrap_or(0).max(1));
                    }
                }
                "not_empty" => filter.not_empty = boolean(&v)?,
                "tags" => {
                    filter.tags = v
                        .split(',')
                        .map(str::trim)
                        .filter(|t| !t.is_empty())
                        .map(str::to_owned)
                        .collect();
                }
                "protocol_version" => filter.protocol_version = Some(num(&v)?),
                "password" => filter.password = Some(boolean(&v)?),
                "region" => filter.region = Some(v),
                "limit" => filter.limit = Some(num(&v)? as usize),
                other => {
                    return Err(format!(
                        "paramètre « {other} » inconnu ; paramètres : name, game, min_players, max_players, free_slots, not_full, not_empty, tags, protocol_version, password, region, limit"
                    ));
                }
            }
        }
        Ok(filter)
    }
}

#[derive(Debug, Clone)]
struct Registered {
    info: ServerInfo,
    seen_ms: u64,
}

/// Registre des serveurs (cœur du serveur maître, sans réseau ni horloge).
#[derive(Debug, Clone)]
pub struct ServerRegistry {
    servers: BTreeMap<String, Registered>,
    ttl_ms: u64,
}

/// Réponse à un battement de cœur.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeartbeatAck {
    /// Adresse retenue pour ce serveur.
    pub address: String,
    /// Durée de vie de l'entrée (s).
    pub ttl_secs: u64,
    /// Serveurs dans la liste.
    pub servers: usize,
}

/// Réponse de `GET /v1/servers`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerList {
    /// Version de l'API.
    pub version: u32,
    /// Serveurs vivants (avant filtres).
    pub total: usize,
    /// Serveurs qui passent les filtres, avant la limite.
    pub matched: usize,
    /// Résultats (plus de joueurs d'abord, puis nom, puis adresse).
    pub servers: Vec<ServerEntry>,
}

impl ServerRegistry {
    /// Registre avec cette durée de vie.
    #[must_use]
    pub fn new(ttl: Duration) -> Self {
        Self {
            servers: BTreeMap::new(),
            ttl_ms: u64::try_from(ttl.as_millis()).unwrap_or(u64::MAX),
        }
    }

    /// Adresse retenue pour un battement venu de `source`.
    ///
    /// # Errors
    /// Adresse explicite illisible ou d'une autre IP que la source (hors boucle locale).
    pub fn resolve_address(source: IpAddr, info: &ServerInfo) -> Result<String, String> {
        match &info.address {
            None => Ok(SocketAddr::new(source, info.port).to_string()),
            Some(text) => {
                let addr: SocketAddr = text
                    .parse()
                    .map_err(|_| format!("adresse « {text} » illisible (ip:port attendu)"))?;
                if !source.is_loopback() && addr.ip() != source {
                    return Err(format!(
                        "adresse {addr} refusée : le battement vient de {source} (seule la même IP est acceptée)"
                    ));
                }
                Ok(addr.to_string())
            }
        }
    }

    /// Enregistre ou rafraîchit un serveur.
    ///
    /// # Errors
    /// Infos invalides, adresse refusée, registre plein.
    pub fn heartbeat(
        &mut self,
        source: IpAddr,
        info: ServerInfo,
        now_ms: u64,
    ) -> Result<HeartbeatAck, String> {
        info.validate()?;
        let address = Self::resolve_address(source, &info)?;
        self.expire(now_ms);
        if !self.servers.contains_key(&address) && self.servers.len() >= MAX_SERVERS {
            return Err(format!("registre plein ({MAX_SERVERS} serveurs)"));
        }
        self.servers.insert(
            address.clone(),
            Registered {
                info,
                seen_ms: now_ms,
            },
        );
        Ok(HeartbeatAck {
            address,
            ttl_secs: self.ttl_ms / 1000,
            servers: self.servers.len(),
        })
    }

    /// Retire un serveur (arrêt propre). Renvoie `true` s'il était listé.
    pub fn remove(&mut self, address: &str) -> bool {
        self.servers.remove(address).is_some()
    }

    /// Retire les serveurs muets depuis plus de `ttl`. Renvoie le nombre retiré.
    pub fn expire(&mut self, now_ms: u64) -> usize {
        let before = self.servers.len();
        let ttl = self.ttl_ms;
        self.servers
            .retain(|_, s| now_ms.saturating_sub(s.seen_ms) <= ttl);
        before - self.servers.len()
    }

    /// Serveurs vivants.
    #[must_use]
    pub fn len(&self) -> usize {
        self.servers.len()
    }

    /// Aucun serveur.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.servers.is_empty()
    }

    /// Recherche.
    pub fn list(&mut self, filter: &ServerFilter, now_ms: u64) -> ServerList {
        self.expire(now_ms);
        let mut matched: Vec<ServerEntry> = self
            .servers
            .iter()
            .filter(|(_, s)| filter.matches(&s.info))
            .map(|(addr, s)| ServerEntry {
                address: addr.clone(),
                info: s.info.clone(),
                last_seen_ms: now_ms.saturating_sub(s.seen_ms),
            })
            .collect();
        matched.sort_by(|a, b| {
            b.info
                .players
                .cmp(&a.info.players)
                .then_with(|| a.info.name.cmp(&b.info.name))
                .then_with(|| a.address.cmp(&b.address))
        });
        let count = matched.len();
        matched.truncate(filter.limit.unwrap_or(100).min(MAX_RESULTS));
        ServerList {
            version: MASTER_API_VERSION,
            total: self.servers.len(),
            matched: count,
            servers: matched,
        }
    }
}

struct MasterState {
    registry: Mutex<ServerRegistry>,
    start: Instant,
}

impl MasterState {
    fn now_ms(&self) -> u64 {
        u64::try_from(self.start.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    fn with<R>(&self, f: impl FnOnce(&mut ServerRegistry) -> R) -> R {
        let mut guard = self.registry.lock().unwrap_or_else(PoisonError::into_inner);
        f(&mut guard)
    }
}

fn json_response(status: StatusCode, body: String) -> Response {
    (status, [(header::CONTENT_TYPE, "application/json")], body).into_response()
}

fn error_response(status: StatusCode, message: &str) -> Response {
    json_response(status, serde_json::json!({ "error": message }).to_string())
}

async fn heartbeat_route(
    State(state): State<Arc<MasterState>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    body: String,
) -> Response {
    let info: ServerInfo = match serde_json::from_str(&body) {
        Ok(info) => info,
        Err(e) => {
            return error_response(
                StatusCode::BAD_REQUEST,
                &format!("battement illisible : {e} (JSON ServerInfo attendu)"),
            );
        }
    };
    let now = state.now_ms();
    match state.with(|r| r.heartbeat(peer.ip(), info, now)) {
        Ok(ack) => json_response(
            StatusCode::OK,
            serde_json::to_string(&ack).unwrap_or_default(),
        ),
        Err(e) => error_response(StatusCode::BAD_REQUEST, &e),
    }
}

#[derive(Deserialize)]
struct Unregister {
    port: u16,
    #[serde(default)]
    address: Option<String>,
}

async fn unregister_route(
    State(state): State<Arc<MasterState>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    body: String,
) -> Response {
    let request: Unregister = match serde_json::from_str(&body) {
        Ok(r) => r,
        Err(e) => {
            return error_response(
                StatusCode::BAD_REQUEST,
                &format!("requête illisible : {e} ({{\"port\": …}} attendu)"),
            );
        }
    };
    let probe = ServerInfo {
        name: "x".into(),
        port: request.port,
        address: request.address,
        game: String::new(),
        players: 0,
        max_players: 0,
        queue: 0,
        tags: Vec::new(),
        protocol_version: 0,
        password: false,
        region: String::new(),
        whitelist: false,
        mods: 0,
        mods_bytes: 0,
        mods_url: None,
    };
    match ServerRegistry::resolve_address(peer.ip(), &probe) {
        Ok(address) => {
            let removed = state.with(|r| r.remove(&address));
            json_response(
                StatusCode::OK,
                serde_json::json!({ "address": address, "removed": removed }).to_string(),
            )
        }
        Err(e) => error_response(StatusCode::BAD_REQUEST, &e),
    }
}

async fn list_route(State(state): State<Arc<MasterState>>, RawQuery(query): RawQuery) -> Response {
    let filter = match ServerFilter::from_query(query.as_deref().unwrap_or("")) {
        Ok(f) => f,
        Err(e) => return error_response(StatusCode::BAD_REQUEST, &e),
    };
    let now = state.now_ms();
    let list = state.with(|r| r.list(&filter, now));
    json_response(
        StatusCode::OK,
        serde_json::to_string(&list).unwrap_or_default(),
    )
}

/// Serveur maître en marche (fil + runtime `tokio` privés).
pub struct MasterServer {
    addr: SocketAddr,
    state: Arc<MasterState>,
    shutdown: Option<oneshot::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl MasterServer {
    /// Écoute sur `bind` (ex. `0.0.0.0:7800` en production, `127.0.0.1:0` en test).
    ///
    /// # Errors
    /// [`LobbyError::Master`] si l'adresse est prise.
    pub fn start(bind: SocketAddr, ttl: Duration) -> Result<Self, LobbyError> {
        let err = |e: &dyn std::fmt::Display| LobbyError::Master {
            url: format!("http://{bind}"),
            reason: e.to_string(),
        };
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("se_lobby.master")
            .enable_all()
            .build()
            .map_err(|e| err(&e))?;
        let listener = runtime
            .block_on(async {
                // Par `std` : ce module se compile aussi pour une page web, qui n'écoute rien.
                let listener = std::net::TcpListener::bind(bind)?;
                listener.set_nonblocking(true)?;
                tokio::net::TcpListener::from_std(listener)
            })
            .map_err(|e| err(&e))?;
        let addr = listener.local_addr().map_err(|e| err(&e))?;
        let state = Arc::new(MasterState {
            registry: Mutex::new(ServerRegistry::new(ttl)),
            start: Instant::now(),
        });
        let app = Router::new()
            .route("/v1/heartbeat", post(heartbeat_route))
            .route("/v1/unregister", post(unregister_route))
            .route("/v1/servers", get(list_route))
            .with_state(Arc::clone(&state));
        let (shutdown, stop) = oneshot::channel::<()>();
        let thread = std::thread::Builder::new()
            .name("se_lobby.master".into())
            .spawn(move || {
                runtime.block_on(async move {
                    let _ = axum::serve(
                        listener,
                        app.into_make_service_with_connect_info::<SocketAddr>(),
                    )
                    .with_graceful_shutdown(async {
                        let _ = stop.await;
                    })
                    .await;
                });
            })
            .map_err(|e| err(&e))?;
        Ok(Self {
            addr,
            state,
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

    /// Serveurs vivants.
    #[must_use]
    pub fn server_count(&self) -> usize {
        let now = self.state.now_ms();
        self.state.with(|r| {
            r.expire(now);
            r.len()
        })
    }

    /// Arrête le serveur.
    pub fn stop(&mut self) {
        if let Some(tx) = self.shutdown.take() {
            let _ = tx.send(());
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for MasterServer {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Client du serveur maître (serveur de jeu et lanceur).
#[derive(Clone)]
pub struct MasterClient {
    base: String,
    http: Arc<dyn HttpClient>,
}

impl MasterClient {
    /// Client vers `base` (ex. `http://127.0.0.1:7800`).
    #[must_use]
    pub fn new(base: impl Into<String>, http: Arc<dyn HttpClient>) -> Self {
        Self {
            base: base.into().trim_end_matches('/').to_owned(),
            http,
        }
    }

    /// URL de base.
    #[must_use]
    pub fn base(&self) -> &str {
        &self.base
    }

    fn fail(&self, reason: impl Into<String>) -> LobbyError {
        LobbyError::Master {
            url: self.base.clone(),
            reason: reason.into(),
        }
    }

    fn error_of(&self, status: u16, body: &str) -> LobbyError {
        let message = serde_json::from_str::<serde_json::Value>(body)
            .ok()
            .and_then(|v| v["error"].as_str().map(str::to_owned))
            .unwrap_or_else(|| body.to_owned());
        self.fail(format!("statut {status} : {message}"))
    }

    /// Envoie un battement de cœur.
    ///
    /// # Errors
    /// [`LobbyError::Master`] (injoignable, refus avec la raison).
    pub fn heartbeat(&self, info: &ServerInfo) -> Result<HeartbeatAck, LobbyError> {
        let body = serde_json::to_string(info).map_err(|e| self.fail(e.to_string()))?;
        let response = self
            .http
            .post_json(&format!("{}/v1/heartbeat", self.base), &body)
            .map_err(|e| self.fail(e.to_string()))?;
        if !response.is_success() {
            return Err(self.error_of(response.status, &response.body));
        }
        serde_json::from_str(&response.body).map_err(|e| self.fail(e.to_string()))
    }

    /// Retire ce serveur de la liste (arrêt propre).
    ///
    /// # Errors
    /// [`LobbyError::Master`].
    pub fn unregister(&self, port: u16, address: Option<&str>) -> Result<bool, LobbyError> {
        let body = serde_json::json!({ "port": port, "address": address }).to_string();
        let response = self
            .http
            .post_json(&format!("{}/v1/unregister", self.base), &body)
            .map_err(|e| self.fail(e.to_string()))?;
        if !response.is_success() {
            return Err(self.error_of(response.status, &response.body));
        }
        let value: serde_json::Value =
            serde_json::from_str(&response.body).map_err(|e| self.fail(e.to_string()))?;
        Ok(value["removed"].as_bool().unwrap_or(false))
    }

    /// Liste filtrée.
    ///
    /// # Errors
    /// [`LobbyError::Master`] (injoignable, filtre refusé).
    pub fn list(&self, filter: &ServerFilter) -> Result<ServerList, LobbyError> {
        let query = filter.to_query();
        let url = if query.is_empty() {
            format!("{}/v1/servers", self.base)
        } else {
            format!("{}/v1/servers?{query}", self.base)
        };
        let response = self
            .http
            .get(&url, &[])
            .map_err(|e| self.fail(e.to_string()))?;
        if !response.is_success() {
            return Err(self.error_of(response.status, &response.body));
        }
        serde_json::from_str(&response.body).map_err(|e| self.fail(e.to_string()))
    }
}

/// État de l'enregistrement d'un serveur de jeu (outil MCP `server_register_status`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegisterStatus {
    /// URL du serveur maître.
    pub master: String,
    /// Dernier battement accepté.
    pub registered: bool,
    /// Adresse retenue par le maître.
    pub address: Option<String>,
    /// Battements acceptés.
    pub heartbeats_ok: u64,
    /// Battements en échec.
    pub heartbeats_failed: u64,
    /// Dernière erreur.
    pub last_error: Option<String>,
    /// Âge du dernier battement accepté (ms).
    pub last_ok_ms_ago: Option<u64>,
}

struct RegistrarShared {
    info: ServerInfo,
    status: RegisterStatus,
    last_ok: Option<Instant>,
}

/// Envoie les battements de cœur d'un serveur de jeu sur un fil dédié.
pub struct Registrar {
    shared: Arc<Mutex<RegistrarShared>>,
    stop: Option<Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Registrar {
    /// Démarre : premier battement tout de suite, puis toutes les `interval`.
    ///
    /// # Errors
    /// [`LobbyError::Config`] si le fil ne peut pas être créé.
    pub fn start(
        client: MasterClient,
        info: ServerInfo,
        interval: Duration,
    ) -> Result<Self, LobbyError> {
        let shared = Arc::new(Mutex::new(RegistrarShared {
            info,
            status: RegisterStatus {
                master: client.base().to_owned(),
                ..RegisterStatus::default()
            },
            last_ok: None,
        }));
        let (stop, stop_rx) = channel::<()>();
        let worker = Arc::clone(&shared);
        let thread = std::thread::Builder::new()
            .name("se_lobby.registrar".into())
            .spawn(move || {
                loop {
                    let info = lock(&worker).info.clone();
                    let result = client.heartbeat(&info);
                    {
                        let mut s = lock(&worker);
                        match result {
                            Ok(ack) => {
                                s.status.registered = true;
                                s.status.address = Some(ack.address);
                                s.status.heartbeats_ok += 1;
                                s.status.last_error = None;
                                s.last_ok = Some(Instant::now());
                            }
                            Err(e) => {
                                s.status.registered = false;
                                s.status.heartbeats_failed += 1;
                                s.status.last_error = Some(e.to_string());
                            }
                        }
                    }
                    match stop_rx.recv_timeout(interval) {
                        Err(RecvTimeoutError::Timeout) => {}
                        _ => break,
                    }
                }
                let (port, address) = {
                    let s = lock(&worker);
                    (s.info.port, s.info.address.clone())
                };
                let _ = client.unregister(port, address.as_deref());
            })
            .map_err(|e| LobbyError::Config(format!("fil d'enregistrement : {e}")))?;
        Ok(Self {
            shared,
            stop: Some(stop),
            thread: Some(thread),
        })
    }

    /// Met à jour ce qui sera annoncé au prochain battement (joueurs, file…).
    pub fn update(&self, f: impl FnOnce(&mut ServerInfo)) {
        f(&mut lock(&self.shared).info);
    }

    /// Infos annoncées.
    #[must_use]
    pub fn info(&self) -> ServerInfo {
        lock(&self.shared).info.clone()
    }

    /// État de l'enregistrement.
    #[must_use]
    pub fn status(&self) -> RegisterStatus {
        let s = lock(&self.shared);
        let mut status = s.status.clone();
        status.last_ok_ms_ago = s
            .last_ok
            .map(|t| u64::try_from(t.elapsed().as_millis()).unwrap_or(u64::MAX));
        status
    }

    /// Arrête les battements et se retire de la liste.
    pub fn stop(&mut self) {
        self.stop = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for Registrar {
    fn drop(&mut self) {
        self.stop();
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}
