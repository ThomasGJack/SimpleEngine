//! Essai réel d'un branchement : lance le lien exactement comme le fera le logiciel d'IA, lui
//! parle en MCP, et lui fait demander quelque chose à l'éditeur ouvert.

use std::io::{BufRead as _, BufReader, Write as _};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::software::{DISCREET_ARG, LinkCommand, hide_console};

/// Outil sans effet, que seul l'éditeur connaît.
const PROBE: &str = "tutorial_status";
/// Temps laissé à l'essai entier.
pub const TRY_TIME: Duration = Duration::from_secs(20);

/// Pourquoi un essai a échoué.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    /// Serveur MCP coché « arrêté » dans les réglages.
    Off,
    /// Serveur MCP en erreur : port pris, réglages abîmés.
    Server(String),
    /// Le lien ne se lance pas.
    Launch(String),
    /// Le lien s'est arrêté ou ne répond pas.
    Silent,
    /// Le lien répond, l'éditeur refuse ou ne répond pas.
    Answer(String),
}

impl Problem {
    /// Ce qui se passe, en une phrase simple.
    #[must_use]
    pub fn title(&self) -> String {
        match self {
            Self::Off => "L'accès des IA est coupé dans SimpleEngine.".into(),
            Self::Server(e) if e.contains("port MCP") => {
                "Un autre programme utilise déjà la porte d'entrée des IA.".into()
            }
            Self::Server(_) => "L'accès des IA n'a pas pu démarrer.".into(),
            Self::Launch(_) => "Le programme de SimpleEngine ne se lance pas.".into(),
            Self::Silent => "SimpleEngine n'a pas répondu à temps.".into(),
            Self::Answer(_) => "SimpleEngine a refusé la demande.".into(),
        }
    }

    /// Quoi faire.
    #[must_use]
    pub fn advice(&self) -> &'static str {
        match self {
            Self::Off => "Clique sur « Autoriser les IA », puis recommence l'essai.",
            Self::Server(e) if e.contains("port MCP") => {
                "C'est souvent une deuxième fenêtre de SimpleEngine : ferme-la, puis clique sur \
                 « Autoriser les IA ». Sinon, change le port dans les réglages avancés."
            }
            Self::Server(_) => "Ouvre les réglages avancés et vérifie le port et les clients.",
            Self::Launch(_) => {
                "Un antivirus peut le bloquer. Autorise SimpleEngine, ou répare l'installation \
                 depuis le hub."
            }
            Self::Silent => {
                "L'ordinateur est peut-être très occupé, par une compilation par exemple. \
                 Attends un peu, puis recommence l'essai."
            }
            Self::Answer(_) => {
                "Vérifie dans les réglages avancés que ce logiciel est dans la liste et que la \
                 permission « read » est cochée, ou refais le branchement."
            }
        }
    }

    /// Message technique, s'il aide.
    #[must_use]
    pub fn detail(&self) -> Option<&str> {
        match self {
            Self::Off | Self::Silent => None,
            Self::Server(e) | Self::Launch(e) | Self::Answer(e) => Some(e),
        }
    }
}

/// Le processus du lien est arrêté quoi qu'il arrive.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Attend la réponse `id`.
fn answer(lines: &Receiver<String>, id: u64, end: Instant) -> Result<Value, Problem> {
    loop {
        let left = end.saturating_duration_since(Instant::now());
        let line = match lines.recv_timeout(left) {
            Ok(line) => line,
            Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => {
                return Err(Problem::Silent);
            }
        };
        let Ok(message) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if message["id"] == json!(id) {
            if let Some(error) = message.get("error") {
                let text = error["message"].as_str().unwrap_or("erreur inconnue");
                return Err(Problem::Answer(text.to_owned()));
            }
            return Ok(message["result"].clone());
        }
    }
}

/// Essaie `command`. L'éditeur doit continuer à tourner pendant ce temps : à appeler depuis un
/// autre fil. Rend le nombre d'outils proposés à l'IA.
///
/// # Errors
/// [`Problem`], avec son explication.
pub fn try_link(command: &LinkCommand, time: Duration) -> Result<usize, Problem> {
    let end = Instant::now() + time;
    let mut process = Command::new(&command.program);
    process
        .args(&command.args)
        .arg(DISCREET_ARG)
        .current_dir(command.program.parent().unwrap_or(Path::new(".")))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    hide_console(&mut process);
    let child = process
        .spawn()
        .map_err(|e| Problem::Launch(format!("« {} » : {e}", command.program.display())))?;
    let mut child = Running(child);
    let (Some(mut input), Some(output)) = (child.0.stdin.take(), child.0.stdout.take()) else {
        return Err(Problem::Silent);
    };
    let (tx, lines) = channel();
    std::thread::spawn(move || {
        for line in BufReader::new(output).lines().map_while(Result::ok) {
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    let mut send = |message: Value| {
        writeln!(input, "{message}")
            .and_then(|()| input.flush())
            .map_err(|_| Problem::Silent)
    };
    send(
        json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
        "protocolVersion": "2025-06-18",
        "capabilities": {},
        "clientInfo": { "name": "essai-simpleengine", "version": se_core::ENGINE_VERSION },
    } }),
    )?;
    answer(&lines, 1, end)?;
    send(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }))?;
    send(json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }))?;
    let tools = answer(&lines, 2, end)?["tools"]
        .as_array()
        .map_or(0, Vec::len);
    // Avec la liste réduite, cet outil passe par `use_tool`, comme le fera l'IA.
    let all = command
        .args
        .iter()
        .any(|a| a == super::software::ALL_TOOLS_ARG);
    let params = if all {
        json!({ "name": PROBE, "arguments": {} })
    } else {
        json!({ "name": "use_tool", "arguments": { "name": PROBE } })
    };
    send(json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": params }))?;
    let result = answer(&lines, 3, end)?;
    if result["isError"] == json!(true) {
        let text = result["content"][0]["text"].as_str().unwrap_or_default();
        return Err(Problem::Answer(text.to_owned()));
    }
    Ok(tools)
}
