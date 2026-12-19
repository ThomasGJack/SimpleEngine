//! Passerelle MCP pour une flotte de serveurs, avec jetons OAuth 2 à durée limitée.
//!
//! - [`McpHttpClient`] : client MCP « Streamable HTTP » minimal (bloquant), pour parler à un
//!   moteur ou un serveur de jeu SimpleEngine.
//! - [`OAuthIssuer`] : émet des jetons d'accès (`grant_type=client_credentials`) liés à des
//!   permissions (`scope = "read scenes …"`), qui expirent ; les secrets sont gardés hachés.
//! - [`FleetGateway`] : un seul point d'entrée MCP pour toute la flotte. Chaque outil d'un
//!   serveur y apparaît sous le nom `<serveur>__<outil>` ; `fleet_servers` liste la flotte.
//!
//! Sécurité : comme le serveur MCP du moteur, la passerelle écoute **uniquement** sur
//! `127.0.0.1` (règle de `CLAUDE.md`). L'accès depuis une autre machine passe par un tunnel
//! choisi par l'exploitant ; le jeton OAuth est exigé dans tous les cas.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read};
use std::net::{Ipv4Addr, SocketAddr};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::extract::{Request, State};
use axum::http::{StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation,
    ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool,
};
use rmcp::service::RequestContext;
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use rmcp::{ErrorData as McpError, RoleServer, ServerHandler};
use se_mcp::{Permission, generate_token, tool_defs};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio_util::sync::CancellationToken;

use crate::AgentError;

/// Version du format `fleet.toml`.
pub const FLEET_CONFIG_VERSION: u32 = 1;

/// Séparateur entre le serveur et l'outil dans les noms exposés.
const SEPARATOR: &str = "__";

/// Empreinte SHA-256 (hexadécimal) d'un secret client.
#[must_use]
pub fn hash_secret(secret: &str) -> String {
    Sha256::digest(secret.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Client OAuth autorisé à demander des jetons.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OAuthClient {
    /// Identifiant public.
    pub client_id: String,
    /// SHA-256 du secret (voir [`hash_secret`]) ; le secret lui-même n'est jamais stocké.
    pub secret_sha256: String,
    /// Permissions maximales.
    pub scopes: Vec<Permission>,
}

/// Un serveur de la flotte (moteur, serveur de jeu…).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FleetServer {
    /// Nom court (lettres, chiffres, « - »), préfixe de ses outils.
    pub name: String,
    /// URL MCP, ex. `http://127.0.0.1:7878/mcp`.
    pub url: String,
    /// Jeton du serveur (`Authorization: Bearer`).
    pub token: String,
}

/// Configuration de la passerelle (`fleet.toml`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FleetConfig {
    /// Version du format.
    pub version: u32,
    /// Port sur `127.0.0.1` (0 = choisi par le système).
    #[serde(default = "default_port")]
    pub port: u16,
    /// Durée de vie d'un jeton d'accès, en secondes.
    #[serde(default = "default_ttl")]
    pub token_ttl_secs: u64,
    /// Serveurs de la flotte.
    #[serde(default)]
    pub servers: Vec<FleetServer>,
    /// Clients OAuth.
    #[serde(default)]
    pub clients: Vec<OAuthClient>,
}

fn default_port() -> u16 {
    7979
}

fn default_ttl() -> u64 {
    3600
}

impl FleetConfig {
    /// Lit une configuration TOML et la vérifie.
    ///
    /// # Errors
    /// Message lisible (TOML invalide, version, nom de serveur refusé ou en double).
    pub fn from_toml_str(text: &str) -> Result<Self, String> {
        let config: Self = toml::from_str(text).map_err(|e| e.to_string())?;
        config.validate()?;
        Ok(config)
    }

    /// Lit un `fleet.toml`.
    ///
    /// # Errors
    /// [`AgentError`] si le fichier est illisible ou invalide.
    pub fn load(path: &Path) -> Result<Self, AgentError> {
        let text = std::fs::read_to_string(path).map_err(|e| AgentError::io(path, &e))?;
        Self::from_toml_str(&text).map_err(|e| AgentError::format(path, e))
    }

    /// Vérifie version et noms.
    ///
    /// # Errors
    /// Message lisible.
    pub fn validate(&self) -> Result<(), String> {
        if self.version != FLEET_CONFIG_VERSION {
            return Err(format!(
                "version {} non prise en charge (attendue : {FLEET_CONFIG_VERSION})",
                self.version
            ));
        }
        let mut seen = Vec::new();
        for s in &self.servers {
            let ok = !s.name.is_empty()
                && !s.name.contains(SEPARATOR)
                && s.name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-');
            if !ok {
                return Err(format!(
                    "serveur « {} » : nom refusé (lettres, chiffres et « - » uniquement)",
                    s.name
                ));
            }
            if seen.contains(&s.name) {
                return Err(format!("serveur « {} » en double", s.name));
            }
            seen.push(s.name.clone());
        }
        Ok(())
    }
}

/// Réponse du point `/oauth/token` (RFC 6749 §5.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OAuthToken {
    /// Jeton à envoyer en `Authorization: Bearer`.
    pub access_token: String,
    /// Toujours « Bearer ».
    pub token_type: String,
    /// Validité en secondes.
    pub expires_in: u64,
    /// Permissions accordées, séparées par des espaces.
    pub scope: String,
}

#[derive(Debug, Clone)]
struct Issued {
    client_id: String,
    scopes: Vec<Permission>,
    expires: Instant,
}

/// Émetteur et vérificateur de jetons OAuth 2 (`client_credentials`).
#[derive(Debug)]
pub struct OAuthIssuer {
    clients: Vec<OAuthClient>,
    ttl: Duration,
    tokens: Mutex<HashMap<String, Issued>>,
}

fn parse_scope(scope: &str) -> Result<Vec<Permission>, String> {
    scope
        .split_whitespace()
        .map(|s| {
            Permission::ALL
                .into_iter()
                .find(|p| p.as_str() == s)
                .ok_or_else(|| {
                    format!(
                        "permission « {s} » inconnue ; permissions : {}",
                        Permission::ALL.map(Permission::as_str).join(", ")
                    )
                })
        })
        .collect()
}

impl OAuthIssuer {
    /// Émetteur pour `clients`, jetons valables `ttl`.
    #[must_use]
    pub fn new(clients: Vec<OAuthClient>, ttl: Duration) -> Self {
        Self {
            clients,
            ttl,
            tokens: Mutex::new(HashMap::new()),
        }
    }

    /// Émet un jeton. `scope` absent = toutes les permissions du client.
    ///
    /// # Errors
    /// Code OAuth (`invalid_client`, `invalid_scope`) et explication.
    pub fn issue(
        &self,
        client_id: &str,
        secret: &str,
        scope: Option<&str>,
    ) -> Result<OAuthToken, (&'static str, String)> {
        let client = self
            .clients
            .iter()
            .find(|c| c.client_id == client_id && c.secret_sha256 == hash_secret(secret))
            .ok_or((
                "invalid_client",
                format!("client « {client_id} » inconnu ou secret faux"),
            ))?;
        let scopes = match scope {
            None => client.scopes.clone(),
            Some(s) => parse_scope(s).map_err(|e| ("invalid_scope", e))?,
        };
        if let Some(extra) = scopes.iter().find(|p| !client.scopes.contains(p)) {
            return Err((
                "invalid_scope",
                format!(
                    "permission « {} » non accordée au client « {client_id} » (il a : {})",
                    extra.as_str(),
                    client
                        .scopes
                        .iter()
                        .map(|p| p.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            ));
        }
        let access_token = generate_token();
        let mut tokens = self
            .tokens
            .lock()
            .map_err(|_| ("server_error", "table des jetons inaccessible".to_owned()))?;
        let now = Instant::now();
        tokens.retain(|_, t| t.expires > now);
        tokens.insert(
            access_token.clone(),
            Issued {
                client_id: client_id.to_owned(),
                scopes: scopes.clone(),
                expires: now + self.ttl,
            },
        );
        Ok(OAuthToken {
            access_token,
            token_type: "Bearer".to_owned(),
            expires_in: self.ttl.as_secs(),
            scope: scopes
                .iter()
                .map(|p| p.as_str())
                .collect::<Vec<_>>()
                .join(" "),
        })
    }

    /// Client et permissions d'un jeton encore valable.
    #[must_use]
    pub fn validate(&self, token: &str) -> Option<(String, Vec<Permission>)> {
        let tokens = self.tokens.lock().ok()?;
        tokens
            .get(token)
            .filter(|t| t.expires > Instant::now())
            .map(|t| (t.client_id.clone(), t.scopes.clone()))
    }

    /// Révoque un jeton. Renvoie `true` s'il existait.
    pub fn revoke(&self, token: &str) -> bool {
        self.tokens
            .lock()
            .map(|mut t| t.remove(token).is_some())
            .unwrap_or(false)
    }
}

/// Client MCP « Streamable HTTP » bloquant (JSON ou SSE).
pub struct McpHttpClient {
    url: String,
    token: String,
    session: Option<String>,
    next_id: u64,
    agent: ureq::Agent,
}

impl McpHttpClient {
    /// Se connecte (`initialize` + `notifications/initialized`).
    ///
    /// # Errors
    /// Texte lisible si le serveur est injoignable ou refuse le jeton.
    pub fn connect(url: &str, token: &str) -> Result<Self, String> {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            // Serveurs locaux : jamais via le proxy du système.
            .proxy(None)
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(60)))
            .build()
            .into();
        let mut client = Self {
            url: url.to_owned(),
            token: token.to_owned(),
            session: None,
            next_id: 0,
            agent,
        };
        let init = client.request(
            "initialize",
            json!({
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": { "name": "simpleengine-fleet", "version": se_core::ENGINE_VERSION }
            }),
        )?;
        if init.get("serverInfo").is_none() {
            return Err(format!(
                "réponse d'initialisation inattendue de {url} : {init}"
            ));
        }
        client.notify("notifications/initialized")?;
        Ok(client)
    }

    fn post(&mut self, body: &Value) -> Result<ureq::http::Response<ureq::Body>, String> {
        let mut req = self
            .agent
            .post(&self.url)
            .header("Content-Type", "application/json")
            .header("Accept", "application/json, text/event-stream")
            .header("Authorization", &format!("Bearer {}", self.token));
        if let Some(s) = &self.session {
            req = req.header("Mcp-Session-Id", s);
        }
        let resp = req
            .send(body.to_string())
            .map_err(|e| format!("serveur MCP {} injoignable : {e}", self.url))?;
        let status = resp.status().as_u16();
        if status == 401 {
            return Err(format!("serveur MCP {} : jeton refusé (401)", self.url));
        }
        if !(200..300).contains(&status) {
            return Err(format!("serveur MCP {} : statut HTTP {status}", self.url));
        }
        if let Some(s) = resp
            .headers()
            .get("mcp-session-id")
            .and_then(|v| v.to_str().ok())
        {
            self.session = Some(s.to_owned());
        }
        Ok(resp)
    }

    fn notify(&mut self, method: &str) -> Result<(), String> {
        self.post(&json!({ "jsonrpc": "2.0", "method": method }))
            .map(drop)
    }

    /// Requête JSON-RPC ; renvoie son champ `result`.
    ///
    /// # Errors
    /// Erreur réseau, HTTP ou JSON-RPC, lisible.
    pub fn request(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.next_id += 1;
        let id = self.next_id;
        let resp =
            self.post(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))?;
        let is_json = resp
            .headers()
            .get(header::CONTENT_TYPE.as_str())
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.starts_with("application/json"));
        let mut reader = resp.into_body().into_reader();
        let message = if is_json {
            let mut text = String::new();
            reader
                .read_to_string(&mut text)
                .map_err(|e| format!("réponse illisible de {} : {e}", self.url))?;
            serde_json::from_str::<Value>(&text).map_err(|e| e.to_string())?
        } else {
            // SSE : on lit les événements jusqu'à la réponse portant notre identifiant.
            let mut lines = BufReader::new(reader);
            let mut line = String::new();
            loop {
                line.clear();
                let n = lines
                    .read_line(&mut line)
                    .map_err(|e| format!("flux SSE interrompu ({}) : {e}", self.url))?;
                if n == 0 {
                    return Err(format!(
                        "{} : flux fermé sans réponse à « {method} »",
                        self.url
                    ));
                }
                if let Some(data) = line.trim_end().strip_prefix("data:")
                    && let Ok(v) = serde_json::from_str::<Value>(data.trim())
                    && v.get("id") == Some(&json!(id))
                {
                    break v;
                }
            }
        };
        if let Some(err) = message.get("error") {
            return Err(format!("{} : erreur « {method} » : {err}", self.url));
        }
        Ok(message.get("result").cloned().unwrap_or(Value::Null))
    }

    /// Outils du serveur (objets `{name, description, inputSchema}`).
    ///
    /// # Errors
    /// Voir [`Self::request`].
    pub fn list_tools(&mut self) -> Result<Vec<Value>, String> {
        let result = self.request("tools/list", json!({}))?;
        Ok(result
            .get("tools")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default())
    }

    /// Appelle un outil ; renvoie le `CallToolResult` brut (`content`, `isError`).
    ///
    /// # Errors
    /// Voir [`Self::request`].
    pub fn call_tool(&mut self, name: &str, args: Value) -> Result<Value, String> {
        self.request("tools/call", json!({ "name": name, "arguments": args }))
    }
}

/// Connexions ouvertes vers les serveurs de la flotte.
type Pool = Arc<Mutex<HashMap<String, McpHttpClient>>>;

fn with_server<T>(
    pool: &Pool,
    server: &FleetServer,
    f: impl Fn(&mut McpHttpClient) -> Result<T, String>,
) -> Result<T, String> {
    let mut pool = pool
        .lock()
        .map_err(|_| "connexions de la flotte inaccessibles".to_owned())?;
    if let Some(client) = pool.get_mut(&server.name)
        && let Ok(v) = f(client)
    {
        return Ok(v);
    }
    // Pas de connexion, ou session expirée (serveur redémarré) : on se reconnecte une fois.
    let mut client = McpHttpClient::connect(&server.url, &server.token)?;
    let out = f(&mut client);
    pool.insert(server.name.clone(), client);
    out
}

#[derive(Clone)]
struct GatewayServer {
    issuer: Arc<OAuthIssuer>,
    servers: Arc<Vec<FleetServer>>,
    pool: Pool,
}

fn bearer(value: &str) -> Option<&str> {
    value.strip_prefix("Bearer ").map(str::trim)
}

fn required_permission(tool: &str) -> Permission {
    if tool == "fleet_servers" {
        return Permission::Read;
    }
    tool_defs()
        .into_iter()
        .find(|d| d.name == tool)
        .map_or(Permission::Run, |d| d.permission)
}

impl GatewayServer {
    fn caller(
        &self,
        context: &RequestContext<RoleServer>,
    ) -> Result<(String, Vec<Permission>), String> {
        let parts = context
            .extensions
            .get::<axum::http::request::Parts>()
            .ok_or("requête sans en-têtes HTTP")?;
        let token = parts
            .headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(bearer)
            .ok_or("jeton manquant")?;
        self.issuer
            .validate(token)
            .ok_or_else(|| "jeton expiré ou inconnu : redemandez-en un sur /oauth/token".to_owned())
    }

    fn fleet_status(&self) -> Value {
        let list: Vec<Value> = self
            .servers
            .iter()
            .map(|s| {
                let tools = with_server(&self.pool, s, McpHttpClient::list_tools);
                json!({
                    "name": s.name,
                    "url": s.url,
                    "reachable": tools.is_ok(),
                    "tools": tools.as_ref().map(Vec::len).unwrap_or(0),
                    "error": tools.err(),
                })
            })
            .collect();
        json!({ "servers": list })
    }

    fn all_tools(&self) -> Vec<Tool> {
        let mut out = vec![Tool::new(
            "fleet_servers",
            "Liste les serveurs de la flotte (nom, URL, joignable, nombre d'outils). Les outils d'un serveur s'appellent « <serveur>__<outil> ».",
            Arc::new(serde_json::Map::from_iter([
                ("type".to_owned(), json!("object")),
                ("properties".to_owned(), json!({})),
            ])),
        )];
        for server in self.servers.iter() {
            let Ok(tools) = with_server(&self.pool, server, McpHttpClient::list_tools) else {
                continue;
            };
            for t in tools {
                let name = t.get("name").and_then(Value::as_str).unwrap_or_default();
                let description = t
                    .get("description")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let schema = match t.get("inputSchema") {
                    Some(Value::Object(m)) => m.clone(),
                    _ => serde_json::Map::new(),
                };
                out.push(Tool::new(
                    format!("{}{SEPARATOR}{name}", server.name),
                    format!("[{}] {description}", server.name),
                    Arc::new(schema),
                ));
            }
        }
        out
    }

    fn forward(&self, tool: &str, args: Value) -> Result<CallToolResult, String> {
        if tool == "fleet_servers" {
            let status = self.fleet_status();
            return Ok(CallToolResult::success(vec![ContentBlock::text(
                serde_json::to_string_pretty(&status).unwrap_or_default(),
            )]));
        }
        let names = || {
            self.servers
                .iter()
                .map(|s| s.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        };
        let (server_name, inner) = tool.split_once(SEPARATOR).ok_or_else(|| {
            format!(
                "outil « {tool} » : nom attendu « <serveur>{SEPARATOR}<outil> » ; serveurs : {}",
                names()
            )
        })?;
        let server = self
            .servers
            .iter()
            .find(|s| s.name == server_name)
            .ok_or_else(|| format!("serveur « {server_name} » inconnu ; serveurs : {}", names()))?;
        let raw = with_server(&self.pool, server, |c| c.call_tool(inner, args.clone()))?;
        serde_json::from_value(raw)
            .map_err(|e| format!("réponse de « {server_name} » illisible : {e}"))
    }
}

impl ServerHandler for GatewayServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new(
                "simpleengine-fleet",
                se_core::ENGINE_VERSION,
            ))
            .with_instructions(
                "Passerelle SimpleEngine : une flotte de moteurs et de serveurs de jeu. \
                 fleet_servers liste la flotte ; chaque outil s'appelle « <serveur>__<outil> ».",
            )
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, McpError> {
        let me = self.clone();
        let tools = tokio::task::spawn_blocking(move || me.all_tools())
            .await
            .unwrap_or_default();
        Ok(ListToolsResult::with_all_items(tools))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, McpError> {
        let error = |message: String| -> Result<CallToolResponse, McpError> {
            Ok(CallToolResult::error(vec![ContentBlock::text(message)]).into())
        };
        let (client, permissions) = match self.caller(&context) {
            Ok(c) => c,
            Err(e) => return error(e),
        };
        let tool = request.name.to_string();
        let inner = tool.split_once(SEPARATOR).map_or(tool.as_str(), |(_, t)| t);
        let needed = required_permission(inner);
        if !permissions.contains(&needed) {
            return error(format!(
                "permission « {} » requise pour {tool} ; le jeton de « {client} » a : {}",
                needed.as_str(),
                permissions
                    .iter()
                    .map(|p| p.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        let args = Value::Object(request.arguments.unwrap_or_default());
        let me = self.clone();
        match tokio::task::spawn_blocking(move || me.forward(&tool, args)).await {
            Ok(Ok(result)) => Ok(result.into()),
            Ok(Err(e)) => error(e),
            Err(_) => error("appel interrompu".to_owned()),
        }
    }
}

async fn require_oauth(
    State(issuer): State<Arc<OAuthIssuer>>,
    request: Request,
    next: Next,
) -> Response {
    let token = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(bearer);
    match token {
        Some(t) if issuer.validate(t).is_some() => next.run(request).await,
        _ => (
            StatusCode::UNAUTHORIZED,
            [(header::WWW_AUTHENTICATE, "Bearer error=\"invalid_token\"")],
            "jeton d'accès manquant, expiré ou inconnu : POST /oauth/token avec grant_type=client_credentials",
        )
            .into_response(),
    }
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < bytes.len() => {
                match std::str::from_utf8(&bytes[i + 1..i + 3])
                    .ok()
                    .and_then(|h| u8::from_str_radix(h, 16).ok())
                {
                    Some(b) => {
                        out.push(b);
                        i += 2;
                    }
                    None => out.push(b'%'),
                }
            }
            b => out.push(b),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn json_response(status: StatusCode, body: &Value) -> Response {
    (
        status,
        [
            (header::CONTENT_TYPE, "application/json"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        body.to_string(),
    )
        .into_response()
}

async fn token_endpoint(State(issuer): State<Arc<OAuthIssuer>>, body: String) -> Response {
    // Formulaire (RFC 6749) ou JSON.
    let fields: HashMap<String, String> =
        match serde_json::from_str::<HashMap<String, String>>(&body) {
            Ok(map) => map,
            Err(_) => body
                .split('&')
                .filter_map(|kv| kv.split_once('='))
                .map(|(k, v)| (percent_decode(k), percent_decode(v)))
                .collect(),
        };
    let get = |k: &str| fields.get(k).map(String::as_str);
    if get("grant_type") != Some("client_credentials") {
        return json_response(
            StatusCode::BAD_REQUEST,
            &json!({ "error": "unsupported_grant_type", "error_description": "seul grant_type=client_credentials est accepté" }),
        );
    }
    let (Some(id), Some(secret)) = (get("client_id"), get("client_secret")) else {
        return json_response(
            StatusCode::BAD_REQUEST,
            &json!({ "error": "invalid_request", "error_description": "client_id et client_secret requis" }),
        );
    };
    match issuer.issue(id, secret, get("scope")) {
        Ok(token) => json_response(
            StatusCode::OK,
            &serde_json::to_value(token).unwrap_or_default(),
        ),
        Err((code, description)) => json_response(
            if code == "invalid_client" {
                StatusCode::UNAUTHORIZED
            } else {
                StatusCode::BAD_REQUEST
            },
            &json!({ "error": code, "error_description": description }),
        ),
    }
}

async fn metadata(State(addr): State<SocketAddr>) -> Response {
    let base = format!("http://{addr}");
    json_response(
        StatusCode::OK,
        &json!({
            "issuer": base,
            "token_endpoint": format!("{base}/oauth/token"),
            "grant_types_supported": ["client_credentials"],
            "token_endpoint_auth_methods_supported": ["client_secret_post"],
            "scopes_supported": Permission::ALL.map(Permission::as_str),
        }),
    )
}

/// Passerelle MCP de flotte lancée dans son propre fil.
pub struct FleetGateway {
    addr: SocketAddr,
    issuer: Arc<OAuthIssuer>,
    shutdown: CancellationToken,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl FleetGateway {
    /// Démarre la passerelle sur `127.0.0.1:<port>`.
    ///
    /// # Errors
    /// [`AgentError::Gateway`] si la configuration est invalide ou le port pris.
    pub fn start(config: FleetConfig) -> Result<Self, AgentError> {
        config.validate().map_err(AgentError::Gateway)?;
        if config.clients.is_empty() {
            return Err(AgentError::Gateway(
                "aucun client OAuth configuré : ajoutez [[clients]] dans fleet.toml".to_owned(),
            ));
        }
        let issuer = Arc::new(OAuthIssuer::new(
            config.clients.clone(),
            Duration::from_secs(config.token_ttl_secs.max(1)),
        ));
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .thread_name("se-fleet")
            .build()
            .map_err(|e| AgentError::Gateway(format!("runtime impossible : {e}")))?;
        // Toujours 127.0.0.1 : jamais exposée directement hors de la machine.
        let listener = runtime
            .block_on(tokio::net::TcpListener::bind((
                Ipv4Addr::LOCALHOST,
                config.port,
            )))
            .map_err(|e| {
                AgentError::Gateway(format!("port 127.0.0.1:{} indisponible : {e}", config.port))
            })?;
        let addr = listener
            .local_addr()
            .map_err(|e| AgentError::Gateway(e.to_string()))?;
        let shutdown = CancellationToken::new();
        let server = GatewayServer {
            issuer: Arc::clone(&issuer),
            servers: Arc::new(config.servers),
            pool: Arc::new(Mutex::new(HashMap::new())),
        };
        let service = StreamableHttpService::new(
            move || Ok(server.clone()),
            Arc::new(LocalSessionManager::default()),
            StreamableHttpServerConfig::default().with_cancellation_token(shutdown.child_token()),
        );
        let mcp = axum::Router::new().nest_service("/mcp", service).layer(
            axum::middleware::from_fn_with_state(Arc::clone(&issuer), require_oauth),
        );
        let oauth = axum::Router::new()
            .route("/oauth/token", axum::routing::post(token_endpoint))
            .with_state(Arc::clone(&issuer));
        let meta = axum::Router::new()
            .route(
                "/.well-known/oauth-authorization-server",
                axum::routing::get(metadata),
            )
            .with_state(addr);
        let app = mcp.merge(oauth).merge(meta);
        let stop = shutdown.clone();
        let thread = std::thread::Builder::new()
            .name("se-fleet-http".into())
            .spawn(move || {
                runtime.block_on(async move {
                    let _ = axum::serve(listener, app)
                        .with_graceful_shutdown(async move { stop.cancelled().await })
                        .await;
                });
            })
            .map_err(|e| AgentError::Gateway(format!("fil impossible : {e}")))?;
        Ok(Self {
            addr,
            issuer,
            shutdown,
            thread: Some(thread),
        })
    }

    /// Adresse d'écoute.
    #[must_use]
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// URL MCP de la passerelle.
    #[must_use]
    pub fn url(&self) -> String {
        format!("http://{}/mcp", self.addr)
    }

    /// URL du point d'émission des jetons.
    #[must_use]
    pub fn token_url(&self) -> String {
        format!("http://{}/oauth/token", self.addr)
    }

    /// Émetteur de jetons (révocation, émission directe).
    #[must_use]
    pub fn issuer(&self) -> &OAuthIssuer {
        &self.issuer
    }

    /// Arrête la passerelle.
    pub fn stop(&mut self) {
        self.shutdown.cancel();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for FleetGateway {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oauth_issue_validate_scope_and_revoke() {
        let issuer = OAuthIssuer::new(
            vec![OAuthClient {
                client_id: "ops".into(),
                secret_sha256: hash_secret("s3cret"),
                scopes: vec![Permission::Read, Permission::Run],
            }],
            Duration::from_secs(60),
        );
        assert_eq!(
            issuer.issue("ops", "faux", None).unwrap_err().0,
            "invalid_client"
        );
        assert_eq!(
            issuer.issue("ops", "s3cret", Some("scenes")).unwrap_err().0,
            "invalid_scope"
        );
        let t = issuer.issue("ops", "s3cret", Some("read")).unwrap();
        assert_eq!(t.scope, "read");
        assert_eq!(
            issuer.validate(&t.access_token),
            Some(("ops".to_owned(), vec![Permission::Read]))
        );
        assert!(issuer.revoke(&t.access_token));
        assert!(issuer.validate(&t.access_token).is_none());
        assert_eq!(percent_decode("a%20b+c"), "a b c");
        assert!(
            FleetConfig::from_toml_str(
                "version = 1\n[[servers]]\nname = \"a__b\"\nurl = \"x\"\ntoken = \"t\"\n"
            )
            .is_err()
        );
    }
}
