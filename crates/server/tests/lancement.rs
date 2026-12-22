//! Le programme `server` tel qu'un hébergeur ou une IA le lance : un jeu créé depuis un modèle
//! se sert avec `--game DOSSIER`, et `--mcp-stdio` ne mêle rien au protocole.
#![allow(clippy::unwrap_used)]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

/// Programme arrêté même si l'essai échoue.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn arena(name: &str) -> (PathBuf, PathBuf) {
    let tmp = std::env::temp_dir().join(format!("se_lancement_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let project = se_starter::create_project("Mon arène", &tmp, "arene-multijoueur").unwrap();
    (tmp, project.dir.join("assets"))
}

fn server(game: &Path, work: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_server"));
    command
        .current_dir(work)
        .arg("--game")
        .arg(game)
        .args(["--bind", "127.0.0.1", "--port", "0", "--no-database"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command
}

fn free_tcp_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.local_addr().unwrap().port()
}

#[test]
fn a_game_folder_is_enough_to_serve_it() {
    let (tmp, assets) = arena("dossier");
    let token = "jeton-de-test";
    std::fs::write(
        assets.join("admin.toml"),
        format!(
            "version = 1\n[[admins]]\nname = \"Alice\"\nrole = \"owner\"\ntoken_sha256 = \"{}\"\n",
            se_admin::hash_token(token)
        ),
    )
    .unwrap();
    let port = free_tcp_port();
    let mut game = Running(
        server(&assets, &tmp)
            .args(["--admin-bind", "0.0.0.0", "--admin-port", &port.to_string()])
            .spawn()
            .unwrap(),
    );

    // La console d'administration répond, et refuse sans jeton.
    let ask = |authorization: &str| -> Option<String> {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).ok()?;
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .ok()?;
        write!(
            stream,
            "GET /api/state HTTP/1.1\r\nHost: localhost\r\n{authorization}Connection: close\r\n\r\n"
        )
        .ok()?;
        let mut answer = String::new();
        stream.read_to_string(&mut answer).ok()?;
        Some(answer)
    };
    let deadline = Instant::now() + Duration::from_secs(60);
    let refused = loop {
        if let Some(answer) = ask("") {
            break answer;
        }
        assert!(Instant::now() < deadline, "console injoignable");
        std::thread::sleep(Duration::from_millis(100));
    };
    assert!(refused.starts_with("HTTP/1.1 401"), "{refused}");
    let state = ask(&format!("Authorization: Bearer {token}\r\n")).unwrap();
    assert!(state.starts_with("HTTP/1.1 200"), "{state}");

    let _ = game.0.kill();
    let mut log = String::new();
    let mut out = game.0.stdout.take().unwrap();
    out.read_to_string(&mut log).unwrap();
    assert!(log.contains("« arene »"), "règles du jeu absentes : {log}");
    assert!(log.contains("console web d'admin"), "{log}");
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn a_folder_without_server_file_is_explained() {
    let (tmp, assets) = arena("vide");
    std::fs::remove_file(assets.join("serveur.seserver")).unwrap();
    let out = server(&assets, &tmp).output().unwrap();
    assert!(!out.status.success());
    let error = String::from_utf8_lossy(&out.stderr);
    assert!(error.contains("make_multiplayer"), "{error}");
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn stdio_mcp_carries_only_the_protocol() {
    let (tmp, assets) = arena("stdio");
    let mut game = Running(
        server(&assets, &tmp)
            .args(["--mcp-stdio", "claude-code", "--bots", "2"])
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let mut input = game.0.stdin.take().unwrap();
    let (tx, lines) = std::sync::mpsc::channel::<String>();
    let out = BufReader::new(game.0.stdout.take().unwrap());
    std::thread::spawn(move || {
        for line in out.lines().map_while(Result::ok) {
            let _ = tx.send(line);
        }
    });
    let mut ask = |request: Value| {
        writeln!(input, "{request}").unwrap();
        input.flush().unwrap();
    };
    let answer = |id: u64| -> Value {
        loop {
            let line = lines
                .recv_timeout(Duration::from_secs(60))
                .expect("réponse du serveur MCP");
            let message: Value = serde_json::from_str(&line)
                .unwrap_or_else(|e| panic!("ligne étrangère au protocole ({e}) : {line}"));
            if message["id"] == json!(id) {
                return message;
            }
        }
    };
    ask(json!({
        "jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": {
            "protocolVersion": "2025-06-18", "capabilities": {},
            "clientInfo": { "name": "essai", "version": "1" }
        }
    }));
    assert!(answer(1)["result"]["serverInfo"].is_object());
    ask(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
    // Plusieurs demandes de suite : aucune n'est avalée par la console du serveur.
    for id in 2..12 {
        ask(json!({
            "jsonrpc": "2.0", "id": id, "method": "tools/call",
            "params": { "name": "list_players", "arguments": {} }
        }));
        let reply = answer(id);
        assert!(reply["result"]["content"].is_array(), "{reply}");
    }
    let _ = std::fs::remove_dir_all(&tmp);
}
