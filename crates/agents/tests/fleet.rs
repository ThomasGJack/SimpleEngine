//! Validation phase 45 (MCP distant sécurisé) : deux moteurs derrière une passerelle de
//! flotte ; un client obtient un jeton OAuth, voit les outils des deux serveurs, agit sur l'un
//! sans toucher l'autre ; un jeton en lecture seule est limité ; sans jeton : 401.

#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use se_agents::{FleetConfig, FleetGateway, FleetServer, McpHttpClient, OAuthClient, hash_secret};
use se_command::CommandHistory;
use se_core::Engine;
use se_mcp::{McpConfig, McpLog, McpServer, Permission, RunState, ToolContext, handle_request};
use serde_json::{Value, json};

/// Un moteur et son serveur MCP, pompé dans un fil comme le ferait l'éditeur.
fn engine_server(stop: Arc<AtomicBool>) -> (String, String, thread::JoinHandle<()>) {
    let mut config = McpConfig::with_client("flotte");
    config.port = 0;
    let token = config.clients[0].token.clone();
    let server = McpServer::start_http(config).unwrap();
    let url = server.url().unwrap();
    let handle = thread::spawn(move || {
        let mut engine = Engine::new(20.0).unwrap();
        let mut history = CommandHistory::default();
        let mut run = RunState::default();
        let mut log = McpLog::default();
        let assets = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        while !stop.load(Ordering::Relaxed) {
            if let Ok(req) = server.requests.recv_timeout(Duration::from_millis(10)) {
                let mut ctx = ToolContext {
                    engine: &mut engine,
                    history: &mut history,
                    run: &mut run,
                    log: &mut log,
                    assets_root: &assets,
                    screenshot: None,
                    asset_server: None,
                };
                handle_request(&mut ctx, req);
            }
        }
    });
    (url, token, handle)
}

fn token(url: &str, body: &str) -> (u16, Value) {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .proxy(None)
        .http_status_as_error(false)
        .build()
        .into();
    let mut resp = agent
        .post(url)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .send(body)
        .unwrap();
    let status = resp.status().as_u16();
    let text = resp.body_mut().read_to_string().unwrap();
    (status, serde_json::from_str(&text).unwrap())
}

fn text(result: &Value) -> String {
    result["content"][0]["text"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

#[test]
fn fleet_gateway_routes_tools_with_oauth_tokens() {
    let stop = Arc::new(AtomicBool::new(false));
    let (alpha_url, alpha_token, a) = engine_server(Arc::clone(&stop));
    let (beta_url, beta_token, b) = engine_server(Arc::clone(&stop));
    let config = FleetConfig {
        version: 1,
        port: 0,
        token_ttl_secs: 600,
        servers: vec![
            FleetServer {
                name: "alpha".into(),
                url: alpha_url,
                token: alpha_token,
            },
            FleetServer {
                name: "beta".into(),
                url: beta_url,
                token: beta_token,
            },
        ],
        clients: vec![OAuthClient {
            client_id: "ia-distante".into(),
            secret_sha256: hash_secret("mot de passe"),
            scopes: Permission::ALL.to_vec(),
        }],
    };
    let mut gateway = FleetGateway::start(config).unwrap();
    assert!(gateway.addr().ip().is_loopback());

    // Sans jeton OAuth : refusé avant le protocole.
    let err = McpHttpClient::connect(&gateway.url(), "n'importe quoi")
        .err()
        .unwrap();
    assert!(err.contains("401"), "{err}");

    let (status, bad) = token(
        &gateway.token_url(),
        "grant_type=client_credentials&client_id=ia-distante&client_secret=faux",
    );
    assert_eq!(
        (status, bad["error"].as_str()),
        (401, Some("invalid_client"))
    );

    let (status, full) = token(
        &gateway.token_url(),
        "grant_type=client_credentials&client_id=ia-distante&client_secret=mot%20de+passe",
    );
    assert_eq!(status, 200, "{full}");
    assert_eq!(full["token_type"], "Bearer");
    let mut ai =
        McpHttpClient::connect(&gateway.url(), full["access_token"].as_str().unwrap()).unwrap();

    let tools: Vec<String> = ai
        .list_tools()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_owned())
        .collect();
    for expected in [
        "fleet_servers",
        "alpha__create_entity",
        "beta__query_entities",
    ] {
        assert!(
            tools.iter().any(|t| t == expected),
            "{expected} absent de {tools:?}"
        );
    }

    let created = ai
        .call_tool(
            "alpha__create_entity",
            json!({"components": {"Name": "phare", "Transform": {"translation": [0, 0]}}}),
        )
        .unwrap();
    assert_eq!(created["isError"], json!(false), "{created}");
    let alpha = ai.call_tool("alpha__query_entities", json!({})).unwrap();
    assert!(text(&alpha).contains("phare"), "{alpha}");
    let beta = ai.call_tool("beta__query_entities", json!({})).unwrap();
    assert!(text(&beta).contains("\"total\": 0"), "{beta}");
    let fleet = ai.call_tool("fleet_servers", json!({})).unwrap();
    assert!(text(&fleet).contains("\"reachable\": true"), "{fleet}");
    let unknown = ai.call_tool("gamma__run", json!({})).unwrap();
    assert!(
        text(&unknown).contains("serveurs : alpha, beta"),
        "{unknown}"
    );

    // Jeton limité à la lecture : la modification est refusée par la passerelle.
    let (_, read) = token(
        &gateway.token_url(),
        "grant_type=client_credentials&client_id=ia-distante&client_secret=mot%20de%20passe&scope=read",
    );
    let read_token = read["access_token"].as_str().unwrap().to_owned();
    let mut reader = McpHttpClient::connect(&gateway.url(), &read_token).unwrap();
    let denied = reader
        .call_tool("beta__create_entity", json!({"components": {}}))
        .unwrap();
    assert!(
        text(&denied).contains("permission « scenes » requise"),
        "{denied}"
    );

    // Jeton révoqué : plus aucun accès.
    assert!(gateway.issuer().revoke(&read_token));
    assert!(McpHttpClient::connect(&gateway.url(), &read_token).is_err());

    gateway.stop();
    stop.store(true, Ordering::Relaxed);
    a.join().unwrap();
    b.join().unwrap();
}
