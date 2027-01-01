//! Serveur MCP (`rmcp`) : HTTP Streamable sur `127.0.0.1` avec jeton, ou stdio.

use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use axum::Extension;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Request, State};
use axum::http::{StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use base64::Engine as _;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation,
    ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerConfig,
};
use rmcp::service::RequestContext;
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use rmcp::{ErrorData as McpError, RoleServer, ServerHandler, ServiceExt};
use serde_json::Value;
use tokio_util::sync::CancellationToken;

use crate::link::{self, Links};
use crate::reach::compact;
use crate::{ClientEntry, McpConfig, McpRequest, Permission, ToolContent, ToolDef, tool_defs};

/// Dit dans l'erreur d'un outil qui n'a pas fini à temps.
pub(crate) const UNFINISHED: &str = "peut encore aboutir";

/// Le moteur doit répondre en moins de ce délai (il traite les requêtes entre deux images).
const ENGINE_TIMEOUT: Duration = Duration::from_secs(30);
/// Outils longs (rendu d'une vidéo image par image, simulation enregistrée,
/// parcours d'éditeur, image du jeu) : délai étendu.
const LONG_TOOL_TIMEOUT: Duration = Duration::from_secs(900);

/// Taille maximale d'un appel transmis par le lien.
const LINK_BODY_LIMIT: usize = 64 * 1024 * 1024;

fn engine_timeout(tool: &str) -> Duration {
    match tool {
        "cine_export_video"
        | "replay_record"
        | "run_journey"
        | "race_create"
        | "race_track"
        | "race_test_drive"
        | "create_game"
        | "net_probe"
        | "compare_with_reference"
        // Première image d'un projet : le pilote de la carte prépare les shaders, plus de
        // 30 s sur une machine occupée.
        | "screenshot"
        | "screenshot_path_traced"
        | "cine_preview"
        | "photo_capture"
        | "photo_save"
        | "patine_preview"
        | "sprite_preview"
        | "view_from"
        | "record_video"
        | "observe"
        | "check_flashes" => LONG_TOOL_TIMEOUT,
        _ => ENGINE_TIMEOUT,
    }
}

/// Le début tient en 512 caractères et se suffit : certains logiciels ne gardent que lui.
macro_rules! instructions {
    ($reach:literal) => {
        concat!(
            "SimpleEngine : moteur de jeu 2D et 3D ouvert sur cet ordinateur ; ces outils agissent sur le projet \
affiché. ",
            $reach,
            " Avant de coder un effet ou un système, lis tech_guide : le moteur l'a \
souvent déjà. Travaille en boucle : regarder (query_entities, screenshot), modifier, essayer (run, press_action, \
get_logs, stop), vérifier avec screenshot. Tout s'annule (undo).\n\
Nouveau jeu : list_project_templates puis create_project (dans l'éditeur), ou create_scene pour une scène vide. \
tech_guide couvre le ciel, la pluie, l'eau, la lumière, les voitures, les foules, les personnages, la nature, le feu, \
la destruction, les matières, le son… : recette, réglages réalistes et coût mesuré. N'écris un script ou un shader que \
pour ce que le moteur ne fait pas. describe_component donne les composants et leurs champs, script_api l'API des \
scripts Luau. Range chaque fichier créé dans un dossier parlant (images/ennemis, scripts/pnj) ; asset_organize \
trie un projet en désordre. Repère Y vers le haut, 1 unité = 1 mètre. Les entités ont un ID stable, et `id` accepte aussi leur nom ; \
les composants de base sont Name (texte), Transform ({translation: [x, y], rotation, scale: [sx, sy]}), \
Sprite ({image, size: [w, h], color: [r, g, b, a]}) et Script ({path}) ; en 3D, Transform3d, Model3d et Camera3d. \
Une erreur dit ce qui manque et ce qui existe : la lire avant de réessayer. Réponds à la personne dans sa langue."
        )
    };
}

/// Mode d'emploi donné à la connexion.
pub(crate) const INSTRUCTIONS: &str = instructions!(
    "Il y a des centaines d'outils : décris à find_tools ce que tu veux faire (« ajouter un ennemi », \
« river »), avant de conclure qu'une chose est impossible."
);

/// Le même, quand le logiciel ne reçoit que la liste réduite ([`crate::link`]).
pub(crate) const SHORT_INSTRUCTIONS: &str = instructions!(
    "Seuls les outils courants sont listés ; il y en a des centaines d'autres : décris à find_tools \
ce que tu veux faire (« river »), puis appelle use_tool {name, args}."
);

#[derive(Clone)]
struct EngineServer {
    config: Arc<McpConfig>,
    requests: Sender<McpRequest>,
    /// Client imposé (stdio) ; sinon déduit du jeton HTTP.
    fixed_client: Option<String>,
    /// Outils propres à l'application (ex. outils du serveur de jeu), après ceux du moteur.
    extra_tools: Arc<Vec<ToolDef>>,
    /// Dossier de liaison ([`crate::link`]) : ses clients sont acceptés aussi.
    link_dir: Option<PathBuf>,
    /// Signes de vie des IA.
    links: Links,
}

/// Nom d'un outil tel que le moteur l'écrit : une IA reprend parfois le nom Luau (`crowd.join`)
/// ou le préfixe que son logiciel ajoute (`mcp__simpleengine__run`).
fn known_name(all: &[ToolDef], name: &str) -> String {
    let short = name.rsplit("__").next().unwrap_or(name).replace('.', "_");
    let known = |name: &str| all.iter().any(|d| d.name == name);
    if !known(name) && known(&short) {
        short
    } else {
        name.to_owned()
    }
}

fn bearer(value: &str) -> Option<&str> {
    value.strip_prefix("Bearer ").map(str::trim)
}

impl EngineServer {
    fn all_tools(&self) -> Vec<ToolDef> {
        let mut tools = tool_defs();
        tools.extend(self.extra_tools.iter().cloned());
        tools
    }

    fn client(
        &self,
        context: &RequestContext<RoleServer>,
    ) -> Result<(String, Vec<Permission>), String> {
        if let Some(name) = &self.fixed_client {
            let entry = self.config.clients.iter().find(|c| &c.name == name);
            return Ok((
                name.clone(),
                entry.map(|c| c.permissions.clone()).unwrap_or_default(),
            ));
        }
        let parts = context
            .extensions
            .get::<axum::http::request::Parts>()
            .ok_or("requête sans en-têtes HTTP")?;
        let token = parts
            .headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(bearer)
            .ok_or("jeton manquant (en-tête Authorization: Bearer <jeton>)")?;
        let entry = self.client_by_token(token).ok_or("jeton inconnu")?;
        Ok((entry.name, entry.permissions))
    }

    /// Client de la configuration, sinon du dossier de liaison. Son fichier est relu à chaque
    /// fois : une IA branchée ou retirée pendant que l'éditeur tourne l'est tout de suite.
    fn client_by_token(&self, token: &str) -> Option<ClientEntry> {
        let linked = || {
            let path = self.link_dir.as_ref()?.join(link::CONFIG_FILE);
            // Sans fichier, `load_or_create` en créerait un.
            let config = path
                .is_file()
                .then(|| McpConfig::load_or_create(&path).ok())??;
            config.client_by_token(token).cloned()
        };
        self.config.client_by_token(token).cloned().or_else(linked)
    }

    /// Fait exécuter un outil par le moteur, au nom de `client`.
    async fn run(
        &self,
        client: String,
        permissions: &[Permission],
        name: &str,
        args: serde_json::Map<String, Value>,
    ) -> Result<Vec<ToolContent>, String> {
        let all = self.all_tools();
        let name = &known_name(&all, name);
        // Phase 157 : un outil dépassé est encore servi, avec la nouvelle écriture en réponse.
        let call = crate::replaced::modernize(
            se_compat::Replacements::shipped(),
            se_compat::engine_version(),
            name,
            args,
            |name| all.iter().any(|d| d.name == name),
        )?;
        let tool = call.tool;
        let Some(def) = all.iter().find(|d| d.name == tool).cloned() else {
            return Err(crate::catalog::unknown_tool(all, &tool));
        };
        if !permissions.contains(&def.permission) {
            let have: Vec<_> = permissions.iter().map(|p| p.as_str()).collect();
            return Err(format!(
                "permission « {} » requise pour {tool} ; le client « {client} » a : {}",
                def.permission.as_str(),
                if have.is_empty() {
                    "aucune".into()
                } else {
                    have.join(", ")
                }
            ));
        }
        let timeout = engine_timeout(&tool);
        let slow = tool.clone();
        let (message, reply) = McpRequest::new(client, tool, Value::Object(call.args));
        if self.requests.send(message).is_err() {
            return Err("le moteur est arrêté".to_owned());
        }
        match tokio::time::timeout(timeout, reply).await {
            Ok(Ok(Ok(mut content))) => {
                content.extend(call.warnings.into_iter().map(ToolContent::Text));
                Ok(content)
            }
            Ok(Ok(Err(message))) => Err(message),
            Ok(Err(_)) => Err("le moteur a abandonné la requête".to_owned()),
            Err(_) => Err(format!(
                "« {slow} » dure plus de {} s et {UNFINISHED} : vérifier avec query_entities \
                 et get_logs avant de recommencer (sinon, fenêtre figée ou pause du débogueur)",
                timeout.as_secs()
            )),
        }
    }
}

/// Client reconnu par [`require_token`], pour les routes du lien.
#[derive(Clone)]
struct Caller(ClientEntry);

/// `POST /lien/appel` : un outil demandé par le lien ([`crate::link`]).
async fn link_call(
    State(server): State<EngineServer>,
    Extension(Caller(client)): Extension<Caller>,
    body: Bytes,
) -> Response {
    let body: Value = serde_json::from_slice(&body).unwrap_or_default();
    let tool = body["tool"].as_str().unwrap_or_default();
    let args = body["args"].as_object().cloned().unwrap_or_default();
    if body["trial"] != true {
        server.links.called(&client.name);
    }
    let result = server
        .run(client.name, &client.permissions, tool, args)
        .await;
    match serde_json::to_vec(&link::Answer::new(result)) {
        Ok(bytes) => bytes.into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    }
}

/// `POST /lien/presence` : le logiciel d'IA est ouvert.
async fn link_presence(
    State(server): State<EngineServer>,
    Extension(Caller(client)): Extension<Caller>,
    body: Bytes,
) -> StatusCode {
    let body: Value = serde_json::from_slice(&body).unwrap_or_default();
    let software = body["software"].as_str().map(str::to_owned);
    server.links.seen(&client.name, software);
    StatusCode::OK
}

fn to_blocks(content: Vec<ToolContent>) -> Vec<ContentBlock> {
    content
        .into_iter()
        .map(|c| match c {
            ToolContent::Text(t) => ContentBlock::text(compact(t)),
            ToolContent::Json(v) => ContentBlock::text(v.to_string()),
            ToolContent::Png(bytes) => ContentBlock::image(
                base64::engine::general_purpose::STANDARD.encode(bytes),
                "image/png",
            ),
        })
        .collect()
}

impl ServerHandler for EngineServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("simpleengine", se_core::ENGINE_VERSION))
            .with_instructions(INSTRUCTIONS)
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, McpError> {
        let tools = self.all_tools().into_iter().map(link::as_tool).collect();
        Ok(ListToolsResult::with_all_items(tools))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, McpError> {
        let error = |message: String| CallToolResult::error(vec![ContentBlock::text(message)]);
        let result = match self.client(&context) {
            Ok((client, permissions)) => {
                let args = request.arguments.unwrap_or_default();
                self.links.called(&client);
                self.run(client, &permissions, &request.name, args).await
            }
            Err(e) => Err(e),
        };
        Ok(match result {
            Ok(content) => CallToolResult::success(to_blocks(content)),
            Err(message) => error(message),
        }
        .into())
    }
}

async fn require_token(
    State(server): State<EngineServer>,
    mut request: Request,
    next: Next,
) -> Response {
    let token = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(bearer);
    match token.map(|t| server.client_by_token(t)) {
        Some(Some(client)) => {
            request.extensions_mut().insert(Caller(client));
            next.run(request).await
        }
        Some(None) => (StatusCode::UNAUTHORIZED, "jeton MCP inconnu").into_response(),
        None => (
            StatusCode::UNAUTHORIZED,
            "jeton MCP manquant : en-tête « Authorization: Bearer <jeton> » (voir la configuration MCP du moteur)",
        )
            .into_response(),
    }
}

/// Serveur MCP lancé dans son propre fil. Les requêtes arrivent sur [`Self::requests`].
pub struct McpServer {
    /// Appels d'outils à traiter par le fil du moteur (`try_recv` à chaque image).
    pub requests: Receiver<McpRequest>,
    addr: Option<SocketAddr>,
    links: Links,
    shutdown: CancellationToken,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl McpServer {
    /// Démarre le serveur HTTP sur `127.0.0.1:<port>` (port 0 = choisi par le système).
    ///
    /// # Errors
    /// Texte lisible si le port est pris ou si la configuration n'a aucun client.
    pub fn start_http(config: McpConfig) -> Result<Self, String> {
        Self::start_http_with_tools(config, Vec::new())
    }

    /// Comme [`Self::start_http`], avec des outils propres à l'application en plus de ceux du
    /// moteur ; leurs appels arrivent aussi sur [`Self::requests`].
    ///
    /// # Errors
    /// Voir [`Self::start_http`].
    pub fn start_http_with_tools(
        config: McpConfig,
        extra_tools: Vec<ToolDef>,
    ) -> Result<Self, String> {
        Self::start_http_linked(config, extra_tools, None)
    }

    /// Comme [`Self::start_http_with_tools`], en acceptant aussi les IA branchées dans le
    /// dossier de liaison `link_dir` ([`crate::link`]).
    ///
    /// # Errors
    /// Voir [`Self::start_http`].
    pub fn start_http_linked(
        config: McpConfig,
        extra_tools: Vec<ToolDef>,
        link_dir: Option<PathBuf>,
    ) -> Result<Self, String> {
        if config.clients.iter().all(|c| c.token.is_empty()) {
            return Err("configuration MCP sans client ni jeton : ajoutez un client".to_owned());
        }
        let config = Arc::new(config);
        let (tx, requests) = channel();
        let links = Links::default();
        let shutdown = CancellationToken::new();
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .thread_name("se-mcp")
            .build()
            .map_err(|e| format!("runtime MCP impossible : {e}"))?;
        // Toujours 127.0.0.1 : jamais exposé hors de la machine.
        let listener = runtime
            .block_on(tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, config.port)))
            .map_err(|e| {
                format!(
                    "port MCP 127.0.0.1:{} indisponible : {e} (changez « port » dans la configuration)",
                    config.port
                )
            })?;
        let addr = listener.local_addr().map_err(|e| e.to_string())?;
        let server = EngineServer {
            config,
            requests: tx,
            fixed_client: None,
            extra_tools: Arc::new(extra_tools),
            link_dir,
            links: links.clone(),
        };
        let for_mcp = server.clone();
        let service = StreamableHttpService::new(
            move || Ok(for_mcp.clone()),
            Arc::new(LocalSessionManager::default()),
            StreamableHttpServerConfig::default().with_cancellation_token(shutdown.child_token()),
        );
        let app = axum::Router::new()
            .route("/lien/appel", post(link_call))
            .route("/lien/presence", post(link_presence))
            // Une image ou un script donné en argument dépasse les 2 Mo par défaut.
            .layer(DefaultBodyLimit::max(LINK_BODY_LIMIT))
            .with_state(server.clone())
            .nest_service("/mcp", service)
            .layer(axum::middleware::from_fn_with_state(server, require_token));
        let stop = shutdown.clone();
        let thread = std::thread::Builder::new()
            .name("se-mcp-http".into())
            .spawn(move || {
                runtime.block_on(async move {
                    let _ = axum::serve(listener, app)
                        .with_graceful_shutdown(async move { stop.cancelled().await })
                        .await;
                });
            })
            .map_err(|e| format!("fil MCP impossible : {e}"))?;
        Ok(Self {
            requests,
            addr: Some(addr),
            links,
            shutdown,
            thread: Some(thread),
        })
    }

    /// Démarre le serveur sur l'entrée/sortie standard, au nom de `client` (qui doit exister
    /// dans la configuration ; ses permissions s'appliquent).
    ///
    /// # Errors
    /// Texte lisible si le client est inconnu.
    pub fn start_stdio(config: McpConfig, client: &str) -> Result<Self, String> {
        Self::start_stdio_with_tools(config, client, Vec::new())
    }

    /// Comme [`Self::start_stdio`], avec des outils propres à l'application.
    ///
    /// # Errors
    /// Voir [`Self::start_stdio`].
    pub fn start_stdio_with_tools(
        config: McpConfig,
        client: &str,
        extra_tools: Vec<ToolDef>,
    ) -> Result<Self, String> {
        if !config.clients.iter().any(|c| c.name == client) {
            return Err(format!(
                "client MCP « {client} » absent de la configuration ; clients : {}",
                config
                    .clients
                    .iter()
                    .map(|c| c.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        let (tx, requests) = channel();
        let links = Links::default();
        let shutdown = CancellationToken::new();
        let server = EngineServer {
            config: Arc::new(config),
            requests: tx,
            fixed_client: Some(client.to_owned()),
            extra_tools: Arc::new(extra_tools),
            link_dir: None,
            links: links.clone(),
        };
        let stop = shutdown.clone();
        let thread = std::thread::Builder::new()
            .name("se-mcp-stdio".into())
            .spawn(move || {
                let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                else {
                    return;
                };
                runtime.block_on(async move {
                    if let Ok(running) = server.serve(rmcp::transport::stdio()).await {
                        tokio::select! {
                            _ = running.waiting() => {}
                            () = stop.cancelled() => {}
                        }
                    }
                });
            })
            .map_err(|e| format!("fil MCP impossible : {e}"))?;
        Ok(Self {
            requests,
            addr: None,
            links,
            shutdown,
            thread: Some(thread),
        })
    }

    /// Adresse HTTP d'écoute (`None` en stdio).
    #[must_use]
    pub fn addr(&self) -> Option<SocketAddr> {
        self.addr
    }

    /// Signes de vie des IA branchées.
    #[must_use]
    pub fn links(&self) -> &Links {
        &self.links
    }

    /// URL de l'endpoint MCP, ex. `http://127.0.0.1:7878/mcp`.
    #[must_use]
    pub fn url(&self) -> Option<String> {
        self.addr.map(|a| format!("http://{a}/mcp"))
    }

    /// Arrête le serveur et attend la fin de son fil.
    pub fn stop(&mut self) {
        self.shutdown.cancel();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for McpServer {
    fn drop(&mut self) {
        self.shutdown.cancel();
    }
}

/// Ce qui remplace le jeton dans les messages écrits aux journaux ([`client_config_hint`]).
pub const TOKEN_PLACEHOLDER: &str = "JETON";

/// Comme [`client_config_snippet`], mais avec le jeton masqué ([`TOKEN_PLACEHOLDER`]) : à
/// utiliser pour tout ce qui part dans la console ou les journaux (journalctl, fichiers de log),
/// lisibles par d'autres que le propriétaire du jeton. Le vrai jeton reste dans `mcp.toml`.
#[must_use]
pub fn client_config_hint(kind: &str, url: &str) -> String {
    client_config_snippet(kind, url, TOKEN_PLACEHOLDER)
}

/// Configuration à coller dans un client IA (`kind` : `claude-code`, `codex`, `lmstudio`).
#[must_use]
pub fn client_config_snippet(kind: &str, url: &str, token: &str) -> String {
    match kind {
        "codex" => format!(
            "[mcp_servers.simpleengine]\nurl = \"{url}\"\nhttp_headers = {{ Authorization = \"Bearer {token}\" }}\n"
        ),
        "lmstudio" => format!(
            "{{\n  \"mcpServers\": {{\n    \"simpleengine\": {{\n      \"url\": \"{url}\",\n      \"headers\": {{ \"Authorization\": \"Bearer {token}\" }}\n    }}\n  }}\n}}\n"
        ),
        _ => format!(
            "claude mcp add --transport http simpleengine {url} --header \"Authorization: Bearer {token}\"\n"
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn close_names_reach_the_tool() {
        let all = tool_defs();
        assert_eq!(known_name(&all, "crowd.join"), "crowd_join");
        assert_eq!(known_name(&all, "mcp__simpleengine__run"), "run");
        assert_eq!(known_name(&all, "inconnu.outil"), "inconnu.outil");
    }

    /// Codex ne garde que les 512 premiers caractères : ils disent comment trouver et vérifier.
    #[test]
    fn the_start_of_the_instructions_is_enough() {
        for text in [INSTRUCTIONS, SHORT_INSTRUCTIONS] {
            let start: String = text.chars().take(512).collect();
            for word in ["find_tools", "tech_guide", "query_entities", "screenshot"] {
                assert!(start.contains(word), "{word} : {start}");
            }
        }
        assert!(
            SHORT_INSTRUCTIONS
                .chars()
                .take(512)
                .collect::<String>()
                .contains("use_tool")
        );
    }

    #[test]
    fn hints_never_contain_the_token() {
        let token = "secret-0123456789abcdef";
        for kind in ["claude-code", "codex", "lmstudio"] {
            let full = client_config_snippet(kind, "http://127.0.0.1:7879/mcp", token);
            assert!(
                full.contains(token),
                "{kind} : la commande complète porte le jeton"
            );
            let hint = client_config_hint(kind, "http://127.0.0.1:7879/mcp");
            assert!(
                !hint.contains(token),
                "{kind} : jeton visible dans « {hint} »"
            );
            assert!(hint.contains(TOKEN_PLACEHOLDER));
        }
    }
}
