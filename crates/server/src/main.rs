//! Serveur de jeu SimpleEngine : headless, autoritaire, 20 Hz.
//!
//! ```text
//! cargo run -p server -- --headless [options]
//!
//!   --config F.seserver   configuration (défaut : assets/server.seserver s'il existe)
//!   --port N              port UDP (remplace la configuration)
//!   --bind IP             adresse d'écoute (défaut 0.0.0.0)
//!   --scene F.sescene     scène chargée au démarrage (remplace la configuration)
//!   --tick-rate HZ        fréquence logique
//!   --bots N              ajoute N bots au démarrage (montée en charge)
//!   --ticks N             s'arrête après N ticks
//!   --seconds N           s'arrête après N secondes
//!   --mcp                 serveur MCP HTTP sur 127.0.0.1 (outils du moteur + list_players,
//!                         server_metrics, spawn_bots, kick_bots)
//!   --mcp-config F        configuration MCP (défaut : .simpleengine/mcp.toml)
//!   --mcp-port N          port MCP (défaut : celui de la configuration + 1, pour ne pas
//!                         gêner l'éditeur ou le client sur la même machine)
//!   --mcp-stdio NOM       serveur MCP sur stdin/stdout au nom du client NOM
//!   --headless            accepté pour la cohérence ; le serveur n'a jamais de fenêtre
//!   --resources D         ressources (D/<nom>/<nom>.seres) : scripts server/ + shared/
//!                         exécutés ici, client/ + shared/ envoyés aux joueurs ; console sur
//!                         l'entrée standard (`restart <ressource>`, `list`, `stop`, `help`)
//! ```

use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use se_command::CommandHistory;
use se_core::{ENGINE_NAME, ENGINE_VERSION};
use se_mcp::{McpConfig, McpLog, McpServer, RunState, client_config_snippet};
use se_net::{PROTOCOL_VERSION, ServerConfig, ServerEvent};
use server::{GameServer, ServerMcp, server_tool_defs};

const OPTIONS_LIST: &str = "--config, --port, --bind, --scene, --tick-rate, --bots, --ticks, \
                            --seconds, --mcp, --mcp-config, --mcp-port, --mcp-stdio, --headless, --resources";

struct Options {
    config: ServerConfig,
    bots: usize,
    ticks: Option<u64>,
    seconds: Option<f64>,
    resources: Option<PathBuf>,
    mcp: bool,
    mcp_config: PathBuf,
    mcp_port: Option<u16>,
    mcp_stdio: Option<String>,
}

fn parse_value<T: std::str::FromStr>(flag: &str, value: Option<String>) -> Result<T> {
    let value = value.with_context(|| format!("{flag} attend une valeur"))?;
    value
        .parse()
        .map_err(|_| anyhow::anyhow!("{flag} : « {value} » n'est pas une valeur valide"))
}

fn assets_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets")
}

impl Options {
    fn parse() -> Result<Self> {
        let args: Vec<String> = std::env::args().skip(1).collect();
        let config_path = args
            .iter()
            .position(|a| a == "--config")
            .map(|i| {
                args.get(i + 1)
                    .cloned()
                    .context("--config attend un fichier .seserver")
            })
            .transpose()?
            .map(PathBuf::from);
        let default_path = assets_root().join("server.seserver");
        let mut config = match config_path {
            Some(path) => ServerConfig::load(&path)?,
            None if default_path.is_file() => ServerConfig::load(default_path)?,
            None => ServerConfig::default(),
        };
        let mut options = Self {
            config: ServerConfig::default(),
            bots: 0,
            ticks: None,
            seconds: None,
            resources: None,
            mcp: false,
            mcp_config: PathBuf::from(".simpleengine/mcp.toml"),
            mcp_port: None,
            mcp_stdio: None,
        };
        let mut it = args.into_iter();
        while let Some(arg) = it.next() {
            match arg.as_str() {
                "--config" => {
                    it.next();
                }
                "--port" => config.port = parse_value("--port", it.next())?,
                "--bind" => config.bind = parse_value("--bind", it.next())?,
                "--scene" => {
                    config.scene = Some(it.next().context("--scene attend un fichier")?.into());
                }
                "--tick-rate" => config.tick_rate = parse_value("--tick-rate", it.next())?,
                "--bots" => options.bots = parse_value("--bots", it.next())?,
                "--ticks" => options.ticks = Some(parse_value("--ticks", it.next())?),
                "--seconds" => options.seconds = Some(parse_value("--seconds", it.next())?),
                "--mcp" => options.mcp = true,
                "--mcp-config" => {
                    options.mcp_config =
                        it.next().context("--mcp-config attend un fichier")?.into();
                }
                "--mcp-port" => options.mcp_port = Some(parse_value("--mcp-port", it.next())?),
                "--mcp-stdio" => {
                    options.mcp_stdio =
                        Some(it.next().context("--mcp-stdio attend un nom de client")?);
                }
                "--headless" => {}
                "--resources" => {
                    options.resources =
                        Some(it.next().context("--resources attend un dossier")?.into());
                }
                other => {
                    bail!("option inconnue « {other} » ; options disponibles : {OPTIONS_LIST}")
                }
            }
        }
        options.config = config;
        Ok(options)
    }
}

/// Lit l'entrée standard sur un fil.
fn spawn_console() -> std::sync::mpsc::Receiver<String> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let stdin = std::io::stdin();
        let mut line = String::new();
        while stdin.read_line(&mut line).is_ok_and(|n| n > 0) {
            if tx.send(std::mem::take(&mut line)).is_err() {
                break;
            }
        }
    });
    rx
}

fn start_mcp(options: &Options) -> Result<Option<ServerMcp>> {
    if !options.mcp && options.mcp_stdio.is_none() {
        return Ok(None);
    }
    let mut config = McpConfig::load_or_create(&options.mcp_config)?;
    config.port = options.mcp_port.unwrap_or(config.port.saturating_add(1));
    let server = match &options.mcp_stdio {
        Some(client) => {
            McpServer::start_stdio_with_tools(config.clone(), client, server_tool_defs())
        }
        None => McpServer::start_http_with_tools(config.clone(), server_tool_defs()),
    }
    .map_err(anyhow::Error::msg)?;
    if let Some(url) = server.url() {
        println!(
            "MCP : {url} (configuration : « {} »)",
            options.mcp_config.display()
        );
        if let Some(client) = config.clients.first() {
            println!(
                "MCP : pour Claude Code → {}",
                client_config_snippet("claude-code", &url, &client.token).trim()
            );
        }
    }
    Ok(Some(ServerMcp {
        server,
        history: CommandHistory::default(),
        run: RunState::default(),
        log: McpLog::default(),
        assets_root: assets_root(),
    }))
}

fn main() -> Result<()> {
    let options = Options::parse()?;
    let config = &options.config;
    let mut game = GameServer::with_resources(config, options.resources.as_deref())?;
    game.mcp = start_mcp(&options)?;
    let console = game.resources.then(spawn_console);
    if options.bots > 0 {
        game.net.spawn_bots(&mut game.engine.world, options.bots);
    }
    let addr = game
        .net
        .local_addr()
        .context("adresse locale du serveur inconnue")?;
    println!(
        "{ENGINE_NAME} {ENGINE_VERSION} — serveur « {} » sur UDP {addr}, protocole {PROTOCOL_VERSION}, {} Hz, {} places, {} bots",
        config.name, config.tick_rate, config.slots, options.bots
    );
    let started = Instant::now();
    let mut report = Instant::now();
    loop {
        if let Some(console) = console.as_ref() {
            while let Ok(line) = console.try_recv() {
                println!("{}", game.console_line(&line));
            }
        }
        for event in game.poll() {
            match event {
                ServerEvent::PlayerJoined {
                    client_id,
                    name,
                    net_id,
                    resumed,
                } => {
                    println!(
                        "+ {name} (client {client_id}, entité {net_id}){}",
                        if resumed { ", session reprise" } else { "" }
                    );
                }
                ServerEvent::Rejected { client_id, reason } => {
                    println!("refus du client {client_id} : {}", reason.message());
                }
                ServerEvent::Disconnected {
                    client_id,
                    name,
                    reason,
                } => println!(
                    "- {} (client {client_id}) : {reason}",
                    name.as_deref().unwrap_or("connexion sans handshake")
                ),
            }
        }
        if report.elapsed() >= Duration::from_secs(10) {
            let m = game.metrics();
            println!(
                "tick {} — {} joueurs, {} bots, tick moyen {:.2} ms (max {:.2}), {:.1} Hz, {:.2} Ko/s par client (max {:.2})",
                m.ticks,
                m.players,
                m.bots,
                m.tick_ms_avg,
                m.tick_ms_max,
                m.tick_rate_measured,
                m.kb_per_client_avg,
                m.kb_per_client_max
            );
            report = Instant::now();
        }
        if options.ticks.is_some_and(|max| game.ticks.total() >= max)
            || options
                .seconds
                .is_some_and(|max| started.elapsed().as_secs_f64() >= max)
        {
            break;
        }
        // Le réseau est relevé ~1000 fois par seconde ; la logique reste à pas fixe.
        std::thread::sleep(game.until_next_tick().min(Duration::from_millis(1)));
    }
    game.net.shutdown();
    println!("arrêt du serveur après {} ticks", game.ticks.total());
    Ok(())
}
