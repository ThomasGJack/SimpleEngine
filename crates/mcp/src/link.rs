//! Lien entre un logiciel d'IA et l'éditeur ouvert (`editor --mcp-lien CLIENT`).
//!
//! Le logiciel (Claude Desktop, Codex, Cursor…) lance ce lien et lui parle par l'entrée et la
//! sortie standard ; le lien transmet chaque appel à l'éditeur, sur `127.0.0.1`. Par rapport à
//! une adresse HTTP donnée au logiciel :
//!
//! - **aucun jeton dans les réglages du logiciel** : le lien le lit dans le `mcp.toml` de
//!   l'utilisateur ;
//! - l'éditeur peut être ouvert après le logiciel, fermé puis rouvert, ou changer de port ;
//! - un logiciel qui supporte mal des centaines d'outils n'en reçoit que l'essentiel, plus
//!   `find_tools`, `tool_help` et `use_tool` pour atteindre les autres.
//!
//! Le dossier de liaison (dossier de réglages de l'éditeur) contient `mcp.toml` et
//! `editeurs/<pid>.json`, une fiche par éditeur ouvert ([`announce`]).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use base64::Engine as _;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation,
    ListToolsResult, MetaObject, PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool,
};
use rmcp::service::RequestContext;
use rmcp::{ErrorData as McpError, RoleServer, ServerHandler, ServiceExt};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::{
    ClientEntry, McpConfig, Permission, ToolContent, ToolDef, ToolHints, generate_token, tool_defs,
};

/// Fichier des clients autorisés, dans le dossier de liaison.
pub const CONFIG_FILE: &str = "mcp.toml";
/// Fiches des éditeurs ouverts, dans le dossier de liaison.
const EDITORS_DIR: &str = "editeurs";
/// Le lien signale sa présence à cet intervalle.
const PRESENCE_EVERY: Duration = Duration::from_secs(2);
/// Sans signe de vie pendant ce temps, un lien n'est plus considéré comme branché.
pub const PRESENCE_TIMEOUT: Duration = Duration::from_secs(6);
/// Un peu plus que l'outil le plus long de l'éditeur.
const CALL_TIMEOUT: Duration = Duration::from_secs(930);

/// Outils toujours montrés, même quand la liste est réduite.
const ESSENTIAL: &[&str] = &[
    "find_tools",
    "tech_guide",
    "list_project_templates",
    "create_project",
    "open_project",
    "create_scene",
    "get_hierarchy",
    "query_entities",
    "create_entity",
    "delete_entity",
    "get_component",
    "set_component",
    "remove_component",
    "describe_component",
    "place_assets",
    "read_script",
    "write_script",
    "check_script",
    "script_api",
    "run",
    "press_action",
    "stop",
    "get_logs",
    "screenshot",
    "undo",
    "redo",
    "save_scene",
    "build_game",
    "build_status",
];

/// Fiche d'un éditeur ouvert. Ne contient aucun jeton.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditorRecord {
    /// Version du format.
    pub version: u32,
    /// Processus.
    pub pid: u32,
    /// Port du serveur MCP, sur `127.0.0.1`.
    pub port: u16,
    /// Instant d'ouverture, en millisecondes depuis 1970 : le dernier ouvert est servi.
    pub started: u64,
}

fn record_path(dir: &Path, pid: u32) -> PathBuf {
    dir.join(EDITORS_DIR).join(format!("{pid}.json"))
}

/// Écrit la fiche de cet éditeur dans le dossier de liaison `dir`.
///
/// # Errors
/// Dossier ou fichier impossible à écrire.
pub fn announce(dir: &Path, port: u16) -> Result<(), String> {
    let record = EditorRecord {
        version: 1,
        pid: std::process::id(),
        port,
        started: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX)),
    };
    let path = record_path(dir, record.pid);
    let fail = |e: std::io::Error| format!("« {} » : {e}", path.display());
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder).map_err(fail)?;
    }
    let text = serde_json::to_vec(&record).map_err(|e| e.to_string())?;
    se_core::write_atomic(&path, text).map_err(fail)
}

/// Retire la fiche de cet éditeur.
pub fn withdraw(dir: &Path) {
    let _ = std::fs::remove_file(record_path(dir, std::process::id()));
}

/// Éditeurs annoncés dans `dir`, le dernier ouvert d'abord. Certains peuvent s'être arrêtés
/// sans retirer leur fiche.
#[must_use]
pub fn open_editors(dir: &Path) -> Vec<EditorRecord> {
    let Ok(files) = std::fs::read_dir(dir.join(EDITORS_DIR)) else {
        return Vec::new();
    };
    let mut found: Vec<EditorRecord> = files
        .flatten()
        .filter_map(|f| serde_json::from_str(&std::fs::read_to_string(f.path()).ok()?).ok())
        .collect();
    found.sort_by_key(|r| std::cmp::Reverse(r.started));
    found
}

/// Autorise le client `name` dans le `mcp.toml` de `dir`, avec toutes les permissions et un
/// jeton neuf. Un client déjà inscrit garde son jeton et ses permissions.
///
/// # Errors
/// Configuration illisible ou impossible à écrire.
pub fn allow_client(dir: &Path, name: &str) -> Result<ClientEntry, String> {
    let path = dir.join(CONFIG_FILE);
    let mut config = McpConfig::load_or_create(&path).map_err(|e| e.to_string())?;
    if let Some(known) = config.clients.iter().find(|c| c.name == name) {
        return Ok(known.clone());
    }
    let entry = ClientEntry {
        name: name.to_owned(),
        token: generate_token(),
        permissions: Permission::ALL.to_vec(),
    };
    config.clients.push(entry.clone());
    config.save(&path).map_err(|e| e.to_string())?;
    Ok(entry)
}

/// Dernier signe de vie d'une IA.
#[derive(Debug, Clone)]
pub struct LinkStatus {
    /// Le lien tourne encore : le logiciel est ouvert.
    pub seen: Option<Instant>,
    /// Nom donné par le logiciel (« claude-ai », « codex »…).
    pub software: Option<String>,
    /// Outils appelés depuis l'ouverture de l'éditeur.
    pub calls: u64,
}

impl LinkStatus {
    /// Le logiciel a donné signe de vie il y a peu.
    #[must_use]
    pub fn connected(&self) -> bool {
        self.seen.is_some_and(|t| t.elapsed() < PRESENCE_TIMEOUT)
    }
}

/// Signes de vie par client, partagés entre le serveur et l'interface.
#[derive(Debug, Clone, Default)]
pub struct Links(Arc<Mutex<BTreeMap<String, LinkStatus>>>);

impl Links {
    fn edit(&self, client: &str, change: impl FnOnce(&mut LinkStatus)) {
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        change(all.entry(client.to_owned()).or_insert(LinkStatus {
            seen: None,
            software: None,
            calls: 0,
        }));
    }

    pub(crate) fn called(&self, client: &str) {
        self.edit(client, |s| s.calls += 1);
    }

    pub(crate) fn seen(&self, client: &str, software: Option<String>) {
        self.edit(client, |s| {
            s.seen = Some(Instant::now());
            if software.is_some() {
                s.software = software;
            }
        });
    }

    /// Copie de l'état actuel.
    #[must_use]
    pub fn all(&self) -> BTreeMap<String, LinkStatus> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

/// Ce que `/lien/appel` répond : contenu d'un outil, ou son erreur.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Answer {
    pub(crate) error: bool,
    pub(crate) content: Vec<Part>,
}

impl Answer {
    /// L'outil travaille encore : ses arguments ne sont pas en cause.
    fn unfinished(&self) -> bool {
        self.content
            .iter()
            .any(|p| matches!(p, Part::Text(t) if t.contains(crate::server::UNFINISHED)))
    }
}

/// Morceau de réponse.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Part {
    Text(String),
    /// PNG en base64.
    Png(String),
}

impl Answer {
    pub(crate) fn new(result: Result<Vec<ToolContent>, String>) -> Self {
        match result {
            Err(message) => Self {
                error: true,
                content: vec![Part::Text(message)],
            },
            Ok(content) => Self {
                error: false,
                content: content
                    .into_iter()
                    .map(|c| match c {
                        ToolContent::Text(t) => Part::Text(crate::reach::compact(t)),
                        ToolContent::Json(v) => Part::Text(v.to_string()),
                        ToolContent::Png(bytes) => {
                            Part::Png(base64::engine::general_purpose::STANDARD.encode(bytes))
                        }
                    })
                    .collect(),
            },
        }
    }

    fn into_result(self) -> CallToolResult {
        let blocks = self
            .content
            .into_iter()
            .map(|p| match p {
                Part::Text(t) => ContentBlock::text(t),
                Part::Png(data) => ContentBlock::image(data, "image/png"),
            })
            .collect();
        if self.error {
            CallToolResult::error(blocks)
        } else {
            CallToolResult::success(blocks)
        }
    }
}

/// Pourquoi l'éditeur n'a pas répondu.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LinkError {
    /// Aucun éditeur ouvert, ou son serveur MCP est arrêté.
    #[error(
        "SimpleEngine n'est pas ouvert sur cet ordinateur, ou son accès IA est arrêté. Demande à \
         la personne d'ouvrir SimpleEngine, puis recommence."
    )]
    NoEditor,
    /// Client absent de `mcp.toml`, ou retiré.
    #[error(
        "SimpleEngine n'autorise pas « {0} ». Dans SimpleEngine, ouvrir Aide > Brancher une IA et \
         refaire le branchement."
    )]
    Refused(String),
    /// Configuration illisible, réponse inattendue.
    #[error("{0}")]
    Other(String),
}

/// Accès à l'éditeur ouvert, au nom d'un client.
#[derive(Clone)]
struct Editor {
    client: String,
    dir: PathBuf,
    agent: ureq::Agent,
    /// Essai du branchement : ses appels ne comptent pas comme ceux d'une IA.
    trial: bool,
}

impl Editor {
    fn new(client: &str, dir: &Path) -> Self {
        Self {
            client: client.to_owned(),
            dir: dir.to_path_buf(),
            trial: false,
            agent: ureq::Agent::config_builder()
                // Toujours sur cette machine : jamais par le proxy du système.
                .proxy(None)
                .http_status_as_error(false)
                .timeout_connect(Some(Duration::from_secs(3)))
                .timeout_global(Some(CALL_TIMEOUT))
                .build()
                .into(),
        }
    }

    /// Envoie `body` au dernier éditeur ouvert qui répond. Jeton et port sont relus à chaque
    /// fois : ils peuvent changer pendant la conversation.
    fn post(&self, route: &str, body: &Value) -> Result<Vec<u8>, LinkError> {
        let config = self.dir.join(CONFIG_FILE);
        if !config.is_file() {
            return Err(LinkError::Refused(self.client.clone()));
        }
        let config =
            McpConfig::load_or_create(&config).map_err(|e| LinkError::Other(e.to_string()))?;
        let token = config
            .clients
            .iter()
            .find(|c| c.name == self.client && !c.token.is_empty())
            .map(|c| c.token.clone())
            .ok_or_else(|| LinkError::Refused(self.client.clone()))?;
        for editor in open_editors(&self.dir) {
            let url = format!("http://127.0.0.1:{}/lien/{route}", editor.port);
            let sent = self
                .agent
                .post(&url)
                .header("Content-Type", "application/json")
                .header("Authorization", &format!("Bearer {token}"))
                .send(body.to_string());
            let mut response = match sent {
                Ok(response) => response,
                // Fermé sans retirer sa fiche : rien n'a été envoyé, on passe au suivant.
                Err(ureq::Error::Io(e)) if e.kind() == std::io::ErrorKind::ConnectionRefused => {
                    let _ = std::fs::remove_file(record_path(&self.dir, editor.pid));
                    continue;
                }
                Err(ureq::Error::ConnectionFailed) => {
                    let _ = std::fs::remove_file(record_path(&self.dir, editor.pid));
                    continue;
                }
                Err(e) => return Err(LinkError::Other(format!("SimpleEngine : {e}"))),
            };
            return match response.status().as_u16() {
                200 => response
                    .body_mut()
                    .with_config()
                    .limit(256 * 1024 * 1024)
                    .read_to_vec()
                    .map_err(|e| LinkError::Other(format!("réponse illisible : {e}"))),
                401 => Err(LinkError::Refused(self.client.clone())),
                // Un autre programme a repris le port d'un éditeur fermé.
                404 | 405 => continue,
                status => Err(LinkError::Other(format!("SimpleEngine a répondu {status}"))),
            };
        }
        Err(LinkError::NoEditor)
    }

    fn call(&self, tool: &str, args: Map<String, Value>) -> Result<Answer, LinkError> {
        let body = self.post(
            "appel",
            &json!({ "tool": tool, "args": args, "trial": self.trial }),
        )?;
        serde_json::from_slice(&body)
            .map_err(|e| LinkError::Other(format!("réponse illisible : {e}")))
    }
}

/// Serveur MCP vu par le logiciel d'IA.
#[derive(Clone)]
struct LinkServer {
    editor: Editor,
    tools: Arc<Vec<ToolDef>>,
    /// Ne montrer que [`ESSENTIAL`] et de quoi trouver le reste.
    short: bool,
}

/// Outils propres au lien, avec une liste réduite.
fn short_tools() -> [ToolDef; 2] {
    [
        ToolDef {
            name: "tool_help",
            description: "Mode d'emploi complet d'un outil trouvé avec find_tools : description et arguments. À lire avant use_tool quand le résumé et les arguments donnés par find_tools ne suffisent pas.",
            schema: json!({ "type": "object", "properties": {
                "name": { "type": "string" }
            }, "required": ["name"] }),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "use_tool",
            description: "Utilise n'importe quel outil de SimpleEngine, même absent de cette liste. Marche à suivre : find_tools pour le trouver avec ses arguments (tool_help pour le détail), puis use_tool avec `name` et `args`, ex. {\"name\": \"river_create\", \"args\": {\"description\": \"une rivière calme\"}}.",
            schema: json!({ "type": "object", "properties": {
                "name": { "type": "string" },
                "args": { "type": "object" }
            }, "required": ["name"] }),
            permission: Permission::Read,
            hints: ToolHints::DESTROY.online(),
        },
    ]
}

pub(crate) fn as_tool(def: ToolDef) -> Tool {
    let (description, schema) = crate::reach::served(&def);
    let tool = Tool::new(def.name, description, Arc::new(schema))
        .with_annotations(def.hints.annotations());
    if !crate::reach::always_shown(def.name) {
        return tool;
    }
    let mut meta = MetaObject::new();
    meta.insert("anthropic/alwaysLoad".to_owned(), json!(true));
    tool.with_meta(meta)
}

/// Outil et arguments d'un appel à `use_tool`.
fn unwrap_call(mut args: Map<String, Value>) -> Result<(String, Map<String, Value>), String> {
    let Some(Value::String(name)) = args.remove("name") else {
        return Err("argument « name » requis : le nom d'un outil".to_owned());
    };
    let inner = match args.remove("args") {
        Some(Value::Object(inner)) => inner,
        // Certains modèles envoient les arguments en texte.
        Some(Value::String(inner)) if !inner.trim().is_empty() => serde_json::from_str(&inner)
            .map_err(|e| format!("« args » n'est pas un objet JSON : {e}"))?,
        None | Some(Value::Null | Value::String(_)) => Map::new(),
        Some(other) => return Err(format!("« args » doit être un objet JSON, reçu : {other}")),
    };
    // D'autres les posent à côté de `name` : les ignorer ferait autre chose que la demande.
    args.extend(inner);
    Ok((name, args))
}

impl LinkServer {
    fn shown(&self) -> Vec<Tool> {
        if !self.short {
            return self.tools.iter().cloned().map(as_tool).collect();
        }
        ESSENTIAL
            .iter()
            .filter_map(|name| self.tools.iter().find(|t| t.name == *name).cloned())
            .chain(short_tools())
            .map(as_tool)
            .collect()
    }

    fn help(&self, args: &Map<String, Value>) -> Result<String, String> {
        let name = args
            .get("name")
            .and_then(Value::as_str)
            .ok_or("argument « name » requis : le nom d'un outil")?;
        let tool = self
            .tools
            .iter()
            .find(|t| t.name == name)
            .ok_or_else(|| format!("outil « {name} » inconnu : le chercher avec find_tools"))?;
        let (description, schema) = crate::reach::served(tool);
        serde_json::to_string(&json!({
            "name": tool.name,
            "description": description,
            "arguments": schema,
            "annotations": tool.hints.annotations(),
        }))
        .map_err(|e| e.to_string())
    }
}

impl ServerHandler for LinkServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("simpleengine", se_core::ENGINE_VERSION))
            .with_instructions(if self.short {
                crate::server::SHORT_INSTRUCTIONS
            } else {
                crate::server::INSTRUCTIONS
            })
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, McpError> {
        Ok(ListToolsResult::with_all_items(self.shown()))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, McpError> {
        let text = |t: String| vec![ContentBlock::text(t)];
        let mut tool = request.name.to_string();
        let mut args = request.arguments.unwrap_or_default();
        if self.short && tool == "tool_help" {
            return Ok(match self.help(&args) {
                Ok(help) => CallToolResult::success(text(help)),
                Err(e) => CallToolResult::error(text(e)),
            }
            .into());
        }
        // À ajouter à la réponse : (seulement en cas d'erreur, texte).
        let mut usage: Option<(bool, String)> = None;
        if self.short && tool == "use_tool" {
            (tool, args) = match unwrap_call(args) {
                Ok(call) => call,
                Err(e) => return Ok(CallToolResult::error(text(e)).into()),
            };
            usage = self.tools.iter().find(|t| t.name == tool).map(|t| {
                (
                    true,
                    format!("Arguments de {tool} : {}", crate::signature(&t.schema)),
                )
            });
        } else if self.short && tool == "find_tools" {
            usage = Some((
                false,
                "Un outil absent de ta liste s'appelle par use_tool {\"name\", \"args\"} ; \
                 tool_help donne son mode d'emploi complet."
                    .to_owned(),
            ));
        }
        let editor = self.editor.clone();
        let result = tokio::task::spawn_blocking(move || editor.call(&tool, args)).await;
        Ok(match result {
            Ok(Ok(mut answer)) => {
                // Après une erreur, l'IA a de quoi corriger son appel sans autre lecture.
                if let Some((_, text)) =
                    usage.filter(|(on_error, _)| *on_error == answer.error && !answer.unfinished())
                {
                    answer.content.push(Part::Text(text));
                }
                answer.into_result()
            }
            Ok(Err(e)) => CallToolResult::error(text(e.to_string())),
            Err(e) => CallToolResult::error(text(format!("appel interrompu : {e}"))),
        }
        .into())
    }
}

/// Sert le lien sur l'entrée et la sortie standard jusqu'à ce que le logiciel les ferme.
/// `dir` : dossier de liaison. `short` : liste d'outils réduite. `discreet` : n'annonce pas de
/// présence à l'éditeur (essai du branchement).
///
/// Rien d'autre ne doit être écrit sur la sortie standard.
///
/// # Errors
/// Fil d'exécution impossible à créer, ou échange refusé par le logiciel.
pub fn serve(
    client: &str,
    dir: &Path,
    short: bool,
    discreet: bool,
    extra_tools: Vec<ToolDef>,
) -> Result<(), String> {
    let mut editor = Editor::new(client, dir);
    editor.trial = discreet;
    let mut tools = tool_defs();
    tools.extend(extra_tools);
    let server = LinkServer {
        editor: editor.clone(),
        tools: Arc::new(tools),
        short,
    };
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .thread_name("se-lien")
        .build()
        .map_err(|e| format!("lien impossible : {e}"))?;
    let result = runtime.block_on(async move {
        let running = server
            .serve(rmcp::transport::stdio())
            .await
            .map_err(|e| format!("échange MCP refusé : {e}"))?;
        if !discreet {
            let software = running
                .peer()
                .peer_info()
                .map(|info| info.client_info.name.clone());
            std::thread::spawn(move || {
                loop {
                    // Éditeur fermé : on réessaie, il peut être ouvert plus tard.
                    let _ = editor.post("presence", &json!({ "software": software }));
                    std::thread::sleep(PRESENCE_EVERY);
                }
            });
        }
        running
            .waiting()
            .await
            .map(drop)
            .map_err(|e| format!("lien interrompu : {e}"))
    });
    // La lecture de l'entrée standard peut rester bloquée : ne pas l'attendre.
    runtime.shutdown_background();
    result
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("se_lien_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_client_keeps_its_token_and_the_record_has_none() {
        let dir = folder("client");
        let first = allow_client(&dir, "codex").unwrap();
        assert_eq!(allow_client(&dir, "codex").unwrap(), first);
        announce(&dir, 7878).unwrap();
        let record = std::fs::read_to_string(record_path(&dir, std::process::id())).unwrap();
        assert!(!record.contains(&first.token));
        assert_eq!(open_editors(&dir)[0].port, 7878);
        withdraw(&dir);
        assert!(open_editors(&dir).is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn without_an_editor_the_message_says_to_open_it() {
        let dir = folder("ferme");
        let editor = Editor::new("codex", &dir);
        assert_eq!(
            editor.call("run", Map::new()).unwrap_err(),
            LinkError::Refused("codex".into())
        );
        allow_client(&dir, "codex").unwrap();
        assert_eq!(
            editor.call("run", Map::new()).unwrap_err(),
            LinkError::NoEditor
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_closed_editor_is_forgotten_and_the_open_one_answers() {
        let dir = folder("rouvert");
        let entry = allow_client(&dir, "codex").unwrap();
        // Fiche laissée par un éditeur planté, plus récente que la vraie.
        std::fs::create_dir_all(dir.join(EDITORS_DIR)).unwrap();
        let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = free.local_addr().unwrap().port();
        drop(free);
        let dead = EditorRecord {
            version: 1,
            pid: u32::MAX,
            port,
            started: u64::MAX,
        };
        std::fs::write(
            record_path(&dir, u32::MAX),
            serde_json::to_string(&dead).unwrap(),
        )
        .unwrap();
        // L'éditeur a sa propre configuration (celle d'un projet) : le client du dossier de
        // liaison est accepté quand même.
        let mut own = McpConfig::with_client("projet");
        own.port = 0;
        let mut server =
            crate::McpServer::start_http_linked(own, Vec::new(), Some(dir.clone())).unwrap();
        announce(&dir, server.addr().unwrap().port()).unwrap();
        let editor = Editor::new("codex", &dir);
        let asked = std::thread::spawn({
            let editor = editor.clone();
            move || editor.call("get_logs", Map::new())
        });
        let request = server
            .requests
            .recv_timeout(Duration::from_secs(10))
            .unwrap();
        assert_eq!(
            (request.client.as_str(), request.tool.as_str()),
            ("codex", "get_logs")
        );
        request
            .reply
            .send(Ok(vec![ToolContent::Text("bien reçu".into())]))
            .unwrap();
        let answer = asked.join().unwrap().unwrap();
        assert!(!answer.error);
        assert!(matches!(&answer.content[0], Part::Text(t) if t == "bien reçu"));
        assert!(!record_path(&dir, u32::MAX).exists());

        editor
            .post("presence", &json!({ "software": "essai" }))
            .unwrap();
        let status = server.links().all().remove("codex").unwrap();
        assert!(status.connected());
        assert_eq!(status.calls, 1);
        assert_eq!(status.software.as_deref(), Some("essai"));

        // Retiré de `mcp.toml` : refusé aussitôt, sans relancer le serveur.
        let path = dir.join(CONFIG_FILE);
        let mut config = McpConfig::load_or_create(&path).unwrap();
        config.clients.retain(|c| c.token != entry.token);
        config.save(&path).unwrap();
        assert_eq!(
            editor.call("get_logs", Map::new()).unwrap_err(),
            LinkError::Refused("codex".into())
        );
        server.stop();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn use_tool_understands_what_models_send() {
        let call = |args: Value| unwrap_call(args.as_object().unwrap().clone());
        let expected = (
            "step".to_owned(),
            json!({ "n": 2 }).as_object().unwrap().clone(),
        );
        for args in [
            json!({ "name": "step", "args": { "n": 2 } }),
            json!({ "name": "step", "args": "{\"n\": 2}" }),
            json!({ "name": "step", "n": 2 }),
        ] {
            assert_eq!(call(args).unwrap(), expected);
        }
        let inner = call(json!({ "name": "create_entity", "args": { "name": "balle" } })).unwrap();
        assert_eq!(inner.1["name"], "balle");
        assert!(call(json!({ "name": "step", "args": "{n: 2" })).is_err());
        assert!(call(json!({ "name": "step", "args": [2] })).is_err());
        assert!(call(json!({ "args": {} })).is_err());
    }

    #[test]
    fn the_short_list_exists_and_reaches_every_tool() {
        let dir = folder("court");
        let server = LinkServer {
            editor: Editor::new("cursor", &dir),
            tools: Arc::new(tool_defs()),
            short: true,
        };
        let shown = server.shown();
        assert!(shown.len() < 40, "{}", shown.len());
        for name in ["find_tools", "tool_help", "use_tool"] {
            assert!(shown.iter().any(|t| t.name == name), "{name}");
        }
        let mut args = Map::new();
        args.insert("name".into(), json!("physics_raycast"));
        let help = server.help(&args).unwrap();
        assert!(
            help.contains("arguments") && help.contains("\"readOnlyHint\":true"),
            "{help}"
        );
        // Les quatre annotations partent toujours, écrites en toutes lettres.
        for tool in shown
            .into_iter()
            .chain(tool_defs().into_iter().map(as_tool))
        {
            let sent = serde_json::to_value(&tool).unwrap();
            for hint in [
                "readOnlyHint",
                "destructiveHint",
                "idempotentHint",
                "openWorldHint",
            ] {
                assert!(
                    sent["annotations"][hint].is_boolean(),
                    "{} : {hint}",
                    tool.name
                );
            }
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}
