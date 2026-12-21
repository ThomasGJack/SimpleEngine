//! Phase 38 (Toile) : jetons du mode sécurisé pour les joueurs navigateur.
//!
//! Compilé avec la feature `web` (le binaire `server` l'active, donc `cargo test
//! --workspace` passe ici). Le test complet dans Chromium est `crates/web/tests/browser.mjs`
//! (scénario « secure »).
#![cfg(feature = "web")]
#![allow(clippy::unwrap_used)]

use se_net::{NetServer, ReplicationRegistry, ServerConfig, WebConfig, WebTransportKind};

fn server(secure: bool, websocket_port: u16) -> NetServer {
    let config = ServerConfig {
        bind: [127, 0, 0, 1].into(),
        port: 0,
        secure,
        web: WebConfig {
            websocket_port,
            webtransport_port: 0,
            ..WebConfig::default()
        },
        ..ServerConfig::default()
    };
    let key = secure.then_some([7u8; se_net::NET_KEY_BYTES]);
    NetServer::bind_with_key(&config, ReplicationRegistry::base(), key).unwrap()
}

#[test]
fn web_tokens_name_the_web_socket_and_its_address() {
    let server = server(true, 5671);
    let access = server.web_access();
    assert!(access.secure);
    let (_, ws_socket) = access.websocket.clone().unwrap();

    let bytes = server
        .issue_web_connect_token(42, WebTransportKind::WebSocket, None)
        .unwrap();
    let token = renet2_netcode::ConnectToken::read(&mut bytes.as_slice()).unwrap();
    assert_eq!(token.client_id, 42);
    assert_eq!(token.socket_id, ws_socket);
    assert_eq!(
        token.server_addresses[0],
        Some("127.0.0.1:5671".parse().unwrap())
    );

    // Adresse choisie par le service de connexion : elle passe en premier, et une adresse
    // inconnue est refusée avec la liste des possibles.
    let err = server
        .issue_web_connect_token(
            1,
            WebTransportKind::WebSocket,
            Some("10.9.8.7:5671".parse().unwrap()),
        )
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("10.9.8.7:5671") && err.contains("127.0.0.1:5671"),
        "{err}"
    );

    // Transport fermé : l'erreur dit lesquels sont ouverts.
    let err = server
        .issue_web_connect_token(1, WebTransportKind::WebTransport, None)
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("webtransport") && err.contains("websocket"),
        "{err}"
    );
}

#[test]
fn unsecure_server_refuses_to_issue_tokens() {
    let server = server(false, 5672);
    assert!(!server.web_access().secure);
    let err = server
        .issue_web_connect_token(1, WebTransportKind::WebSocket, None)
        .unwrap_err()
        .to_string();
    assert!(err.contains("secure = true"), "{err}");
}
