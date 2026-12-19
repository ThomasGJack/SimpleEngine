//! Validation phase 5 (partie automatisable) : un client MCP HTTP crée 3 entités, demande
//! une capture, et un undo côté moteur annule la dernière action de l'IA.

#![allow(clippy::unwrap_used)]

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use se_command::{CommandHistory, CommandSource, existing_ids};
use se_core::Engine;
use se_mcp::{
    ClientEntry, McpConfig, McpLog, McpServer, Permission, RunState, ScreenshotRequest,
    ToolContext, handle_request,
};
use serde_json::{Value, json};

/// Requête HTTP/1.1 minimale ; renvoie (statut, en-tête de session, messages JSON-RPC).
fn post(
    addr: SocketAddr,
    token: Option<&str>,
    session: Option<&str>,
    body: &Value,
) -> (u16, Option<String>, Vec<Value>) {
    let body = body.to_string();
    let mut stream = TcpStream::connect(addr).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(30)))
        .unwrap();
    let mut head = format!(
        "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nContent-Type: application/json\r\n\
         Accept: application/json, text/event-stream\r\nConnection: close\r\nContent-Length: {}\r\n",
        addr.port(),
        body.len()
    );
    if let Some(t) = token {
        head.push_str(&format!("Authorization: Bearer {t}\r\n"));
    }
    if let Some(s) = session {
        head.push_str(&format!("Mcp-Session-Id: {s}\r\n"));
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes()).unwrap();
    stream.write_all(body.as_bytes()).unwrap();
    let mut raw = Vec::new();
    // Les réponses SSE restent ouvertes : on lit jusqu'au premier message complet.
    let mut buf = [0u8; 8192];
    loop {
        match stream.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => raw.extend_from_slice(&buf[..n]),
        }
        let text = String::from_utf8_lossy(&raw);
        if text.contains("\"jsonrpc\"") && text.ends_with("\n\n") {
            break;
        }
        if (text.starts_with("HTTP/1.1 202") || text.starts_with("HTTP/1.1 401"))
            && text.contains("\r\n\r\n")
            && !text.contains("chunked")
        {
            break;
        }
    }
    let text = String::from_utf8_lossy(&raw).into_owned();
    let status: u16 = text[9..12].parse().unwrap();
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
    (status, session_id, messages)
}

struct Client {
    addr: SocketAddr,
    token: String,
    session: Option<String>,
    next_id: u64,
}

impl Client {
    fn new(addr: SocketAddr, token: &str) -> Self {
        let mut c = Self {
            addr,
            token: token.to_owned(),
            session: None,
            next_id: 1,
        };
        let (status, session, msgs) = post(
            addr,
            Some(token),
            None,
            &json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {
                "protocolVersion": "2025-06-18", "capabilities": {},
                "clientInfo": {"name": "test", "version": "1"}}}),
        );
        assert_eq!(status, 200, "{msgs:?}");
        assert_eq!(msgs[0]["result"]["serverInfo"]["name"], "simpleengine");
        c.session = session;
        post(
            addr,
            Some(token),
            c.session.as_deref(),
            &json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
        );
        c
    }

    fn call(&mut self, tool: &str, args: Value) -> Value {
        self.next_id += 1;
        let (_, _, msgs) = post(
            self.addr,
            Some(&self.token),
            self.session.as_deref(),
            &json!({"jsonrpc": "2.0", "id": self.next_id, "method": "tools/call",
                    "params": {"name": tool, "arguments": args}}),
        );
        msgs.into_iter().find(|m| m["id"] == self.next_id).unwrap()["result"].clone()
    }
}

fn text(result: &Value) -> String {
    result["content"][0]["text"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

#[test]
fn ai_creates_entities_screenshots_and_engine_undo_reverts() {
    let mut config = McpConfig::with_client("claude-code");
    config.port = 0;
    config.clients.push(ClientEntry {
        name: "lecteur".into(),
        token: "jeton-lecture-seule".into(),
        permissions: vec![Permission::Read],
    });
    let token = config.clients[0].token.clone();
    let server = McpServer::start_http(config).unwrap();
    let addr = server.addr().unwrap();

    let (done_tx, done_rx) = mpsc::channel();
    let ai = thread::spawn(move || {
        // Sans jeton : refusé avant même le protocole.
        let (status, _, _) = post(addr, None, None, &json!({}));
        assert_eq!(status, 401);

        let mut ai = Client::new(addr, &token);
        for (name, x) in [("a", -2.0), ("b", 0.0), ("c", 2.0)] {
            let r = ai.call(
                "create_entity",
                json!({"components": {"Name": name, "Transform": {"translation": [x, 0]},
                                      "Sprite": {"image": "test/smiley_16.png"}}}),
            );
            assert_eq!(r["isError"], json!(false), "{r}");
        }
        let shot = ai.call("screenshot", json!({"width": 64, "height": 32}));
        assert_eq!(shot["content"][0]["type"], "image", "{shot}");
        assert_eq!(shot["content"][0]["mimeType"], "image/png");

        let err = ai.call("get_component", json!({"id": 42}));
        assert_eq!(err["isError"], json!(true));
        assert_eq!(
            text(&err),
            "entité 42 introuvable ; IDs existants : 1, 2, 3"
        );

        let del = ai.call("delete_entity", json!({"id": 1}));
        assert!(text(&del).contains("confirmation requise"), "{del}");

        let mut reader = Client::new(addr, "jeton-lecture-seule");
        let denied = reader.call("create_entity", json!({"components": {}}));
        assert!(
            text(&denied).contains("permission « scenes » requise"),
            "{denied}"
        );
        assert!(text(&reader.call("query_entities", json!({}))).contains("\"total\": 3"));
        done_tx.send(()).unwrap();
    });

    // Fil du moteur : traite les appels comme le ferait le client entre deux images.
    let mut engine = Engine::new(20.0).unwrap();
    let mut history = CommandHistory::default();
    let mut run = RunState::default();
    let mut log = McpLog::default();
    let assets = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let mut shots = 0;
    let mut capture = |_: &mut Engine, req: &ScreenshotRequest| {
        shots += 1;
        assert_eq!((req.width, req.height), (64, 32));
        Ok(vec![0x89, b'P', b'N', b'G'])
    };
    let start = Instant::now();
    while done_rx.try_recv().is_err() {
        assert!(start.elapsed() < Duration::from_secs(60), "délai dépassé");
        while let Ok(request) = server.requests.try_recv() {
            let mut ctx = ToolContext {
                engine: &mut engine,
                history: &mut history,
                run: &mut run,
                log: &mut log,
                assets_root: &assets,
                screenshot: Some(&mut capture),
                asset_server: None,
            };
            handle_request(&mut ctx, request);
        }
        thread::sleep(Duration::from_millis(2));
    }
    ai.join().unwrap();

    assert_eq!(existing_ids(&mut engine.world).len(), 3);
    // Journal IA : client, outil, paramètres, résultat.
    let first = log.entries().next().unwrap();
    assert_eq!(
        (first.client.as_str(), first.tool.as_str()),
        ("claude-code", "create_entity")
    );
    assert!(first.result.is_ok());
    assert!(
        log.entries()
            .any(|e| e.tool == "delete_entity" && e.result.is_err())
    );

    // Undo dans le moteur (Ctrl+Z de l'éditeur) : la dernière création de l'IA disparaît.
    assert_eq!(
        history.next_undo_source(),
        Some(&CommandSource::Mcp {
            client: "claude-code".into(),
            tool: "create_entity".into()
        })
    );
    history
        .undo(&mut engine.world, &engine.registry, CommandSource::Editor)
        .unwrap();
    let ids: Vec<u64> = existing_ids(&mut engine.world)
        .iter()
        .map(|i| i.0)
        .collect();
    assert_eq!(ids, [1, 2]);
}
