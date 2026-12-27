//! Aides partagées par les tests du serveur : client MCP HTTP minimal (comme une IA).

#![allow(dead_code, clippy::unwrap_used)]

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::PathBuf;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use se_command::CommandHistory;
use se_gameplay::GameData;
use se_mcp::{McpConfig, McpLog, McpServer, RunState};
use se_net::ServerConfig;
use serde_json::{Value, json};
use server::GameServer;
use server::mcp::{ServerMcp, server_tool_defs};

pub fn post(
    addr: SocketAddr,
    token: &str,
    session: Option<&str>,
    body: &Value,
) -> (Option<String>, Vec<Value>) {
    let body = body.to_string();
    let mut stream = TcpStream::connect(addr).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(30)))
        .unwrap();
    let mut head = format!(
        "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nContent-Type: application/json\r\n\
         Accept: application/json, text/event-stream\r\nConnection: close\r\nContent-Length: {}\r\n\
         Authorization: Bearer {token}\r\n",
        addr.port(),
        body.len()
    );
    if let Some(s) = session {
        head.push_str(&format!("Mcp-Session-Id: {s}\r\n"));
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes()).unwrap();
    stream.write_all(body.as_bytes()).unwrap();
    let mut raw = Vec::new();
    let mut buf = [0u8; 8192];
    loop {
        match stream.read(&mut buf) {
            // Processus figé puis relancé (essais de gel) : la lecture reprend.
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Ok(0) | Err(_) => break,
            Ok(n) => raw.extend_from_slice(&buf[..n]),
        }
        let text = String::from_utf8_lossy(&raw);
        if text.contains("\"jsonrpc\"") && text.ends_with("\n\n") {
            break;
        }
        if text.starts_with("HTTP/1.1 202")
            && text.contains("\r\n\r\n")
            && !text.contains("chunked")
        {
            break;
        }
    }
    let text = String::from_utf8_lossy(&raw).into_owned();
    let session_id = text.lines().find_map(|l| {
        l.to_ascii_lowercase()
            .starts_with("mcp-session-id:")
            .then(|| l[15..].trim().to_owned())
    });
    let messages = text
        .lines()
        .filter_map(|l| l.strip_prefix("data:"))
        .filter_map(|d| serde_json::from_str(d.trim()).ok())
        .collect();
    (session_id, messages)
}

pub struct Ai {
    addr: SocketAddr,
    token: String,
    session: Option<String>,
    id: u64,
}

impl Ai {
    pub fn new(addr: SocketAddr, token: String) -> Self {
        let (session, msgs) = post(
            addr,
            &token,
            None,
            &json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {
                "protocolVersion": "2025-06-18", "capabilities": {},
                "clientInfo": {"name": "test", "version": "1"}}}),
        );
        assert_eq!(msgs[0]["result"]["serverInfo"]["name"], "simpleengine");
        post(
            addr,
            &token,
            session.as_deref(),
            &json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
        );
        Self {
            addr,
            token,
            session,
            id: 1,
        }
    }

    pub fn request(&mut self, method: &str, params: Value) -> Value {
        self.id += 1;
        let (_, msgs) = post(
            self.addr,
            &self.token,
            self.session.as_deref(),
            &json!({"jsonrpc": "2.0", "id": self.id, "method": method, "params": params}),
        );
        msgs.into_iter().find(|m| m["id"] == self.id).unwrap()["result"].clone()
    }

    /// Appelle un outil et renvoie son résultat JSON.
    pub fn call(&mut self, tool: &str, args: Value) -> Value {
        let result = self.request("tools/call", json!({"name": tool, "arguments": args}));
        assert_eq!(result["isError"], json!(false), "{tool} : {result}");
        let text = result["content"][0]["text"].as_str().unwrap_or_default();
        serde_json::from_str(text).unwrap()
    }

    /// Appelle un outil et renvoie son premier texte (résultat non JSON).
    pub fn call_text(&mut self, tool: &str, args: Value) -> String {
        let result = self.request("tools/call", json!({"name": tool, "arguments": args}));
        assert_eq!(result["isError"], json!(false), "{tool} : {result}");
        result["content"][0]["text"]
            .as_str()
            .unwrap_or_default()
            .to_owned()
    }

    /// Appelle un outil qui doit échouer et renvoie le message d'erreur.
    pub fn call_error(&mut self, tool: &str, args: Value) -> String {
        let result = self.request("tools/call", json!({"name": tool, "arguments": args}));
        assert_eq!(result["isError"], json!(true), "{tool} : {result}");
        result["content"][0]["text"]
            .as_str()
            .unwrap_or_default()
            .to_owned()
    }
}

/// Serveur 3D vide avec son MCP ; `script` joue le rôle de l'IA sur un autre fil.
pub fn with_ai(script: impl FnOnce(&mut Ai) + Send + 'static) -> GameServer {
    let assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let mut config = ServerConfig::load(assets.join("immersion.seserver")).unwrap();
    config.bind = [127, 0, 0, 1].into();
    config.port = 0;
    let mut game = GameServer::new(&config).unwrap();
    // Les objets créés par l'IA vont dans un dossier jetable.
    let data = std::env::temp_dir().join(format!("se_test_mcp_{}", std::process::id()));
    std::fs::create_dir_all(&data).unwrap();
    game.engine
        .world
        .get_resource_or_insert_with(GameData::default)
        .root = data;
    let mut mcp_config = McpConfig::with_client("claude-code");
    mcp_config.port = 0;
    let token = mcp_config.clients[0].token.clone();
    let server = McpServer::start_http_with_tools(mcp_config, server_tool_defs()).unwrap();
    let addr = server.addr().unwrap();
    game.mcp = Some(ServerMcp {
        server,
        history: CommandHistory::default(),
        run: RunState::default(),
        log: McpLog::default(),
        assets_root: assets,
    });
    let (tx, rx) = mpsc::channel();
    let ai = thread::spawn(move || {
        script(&mut Ai::new(addr, token));
        tx.send(()).unwrap();
    });
    let begin = Instant::now();
    while rx.try_recv().is_err() && !ai.is_finished() {
        assert!(begin.elapsed() < Duration::from_secs(60), "essai trop long");
        game.poll();
        thread::sleep(Duration::from_millis(1));
    }
    ai.join().unwrap();
    game
}
