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
//!   --database URL        PostgreSQL pour la persistance des joueurs (défaut : variable
//!                         SE_DATABASE_URL) ; positions écrites par lots et à la
//!                         déconnexion, relues à la reconnexion (`respawn_mode`)
//!                         ainsi que le monde modifiable (phase 29 : constructions,
//!                         meubles, sol, plantes, arbres, propriétés), monde nommé d'après
//!                         le `name` du .seserver
//!   --builders N          ajoute N bots bâtisseurs (phase 29) : une parcelle et une maison
//!                         chacun, construites action par action via le serveur
//!   --no-database         ignore SE_DATABASE_URL (sessions en mémoire seulement)
//!   --exit-with-stdin     s'arrête proprement quand l'entrée standard se ferme ou reçoit
//!                         `exit` : le serveur hébergé par un joueur ne survit pas à son jeu
//!   --keep F              tient dans F une copie de la partie, deux fois par seconde environ : un ami
//!                         peut la reprendre si l'hôte coupe (phase 215)
//!   --take-over F         reprend la partie de la copie F : même monde, mêmes personnages
//!   --headless            accepté pour la cohérence ; le serveur n'a jamais de fenêtre
//!   --game D              dossier du jeu : son .seserver, ses ressources (D/resources) et son
//!                         admin.toml, sans autre option
//!   --resources D         ressources (D/<nom>/<nom>.seres) : scripts server/ + shared/
//!                         exécutés ici, client/ + shared/ envoyés aux joueurs ; console sur
//!                         l'entrée standard (`restart <ressource>`, `list`, `stop`, `help`)
//!   --save-dir D          dossier de l'instantané du monde (défaut : .simpleengine/save)
//!   --restore             relit l'instantané au démarrage (ajouté seul après une mise à jour)
//!   --update-exit         après `update`, quitte avec le code 75 au lieu de se relancer
//!                         (serveur surveillé par systemd, Docker…)
//!   --cluster F.secluster phase 34 : un serveur par zone de la carte, dans ce processus
//!                         (transferts invisibles aux frontières, instances à la demande) ;
//!                         `--bots N` voyageurs répartis entre les zones ; avec `--mcp`, le
//!                         MCP de la zone n° i écoute sur le port MCP + i
//!   --master URL          phase 37 : s'enregistre auprès du serveur maître (liste de
//!                         serveurs, défaut : `[lobby] master` du .seserver)
//!   --public-address A    adresse ip:port annoncée au serveur maître (redirection de port)
//!   --slots N             places de jeu (au-delà : file d'attente `[lobby] queue_size`)
//!   --health-file F       réécrit F toutes les 5 s (HEALTHCHECK Docker, phase 40)
//!   --metrics-file F      ajoute à F une ligne JSON de mesures par seconde (ticks, joueurs)
//!   --endurance D         phase 142 : essai d'endurance dans le dossier D (serveur témoin,
//!                         coupures provoquées, rapport.html), avec `--bots N` (défaut 1000) ;
//!                         base PostgreSQL obligatoire ; code 0 si aucun critère n'échoue
//!   --endurance-seconds N durée (défaut 86400 = 24 h) ; --endurance-players N (50 joueurs) ;
//!                         --endurance-cut-every S ; --endurance-restarts N (3)
//!   --check-health F      vérifie que F a moins de 30 s (code 0) puis quitte
//!   --backup-every MIN    sauvegarde zip (+ S3 si SE_S3_*) toutes les MIN minutes
//!                         (remplace `backup_every` du .seserver ; 0 = désactivée)
//!   --admin-config F      administration (phase 39) : rôles, administrateurs, console web,
//!                         alertes (défaut : admin.toml à côté du .seserver)
//!   --admin-port N        port de la console web d'admin (127.0.0.1 ; défaut : admin.toml)
//!   --admin-bind A        adresse de cette console (défaut 127.0.0.1) ; seulement dans un
//!                         conteneur, avec un port publié sur le 127.0.0.1 de la machine
//!   --no-admin-web        pas de console web
//!   --hash-admin-token J  affiche l'empreinte SHA-256 du jeton J (pour admin.toml) et quitte
//!   --new-net-key         affiche une nouvelle clé du mode sécurisé (SE_NET_KEY) et quitte
//! ```
//!
//! Phase 40 : `restart_schedule = ["04:00"]` dans le `.seserver` lance le même compte à
//! rebours que `update` à heure fixe ; la commande console `backup` sauvegarde tout de suite.

//!
//! Console : les commandes d'admin du panneau en jeu marchent aussi (`/kick nom raison`,
//! `/ban nom 2h raison`, `/unban`, `/mute`, `/unmute`, `/rollback nom 5m`, `/announce …`).
//!
//! Console (entrée standard) : `update <secondes> [message]` annonce une mise à jour du
//! cœur (phase 13) : compte à rebours chez les joueurs, puis sauvegarde du monde, message
//! « redémarrage », arrêt et relance du binaire (éventuellement remplacé entre-temps) avec
//! `--restore`. Les joueurs se reconnectent seuls avec leur jeton.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use se_command::CommandHistory;
use se_core::{ENGINE_NAME, ENGINE_VERSION};
use se_mcp::{McpConfig, McpLog, McpServer, RunState, TOKEN_PLACEHOLDER, client_config_hint};
use se_net::{PROTOCOL_VERSION, ServerConfig, ServerEvent, save_world_snapshot};
use server::endurance::{EndurancePlan, MeasureFile};
use server::say;
use server::{GameServer, Persistence, ServerMcp, ServerSetup, WorldPersistence, server_tool_defs};

mod ops;

const OPTIONS_LIST: &str = "--game, --config, --port, --bind, --scene, --tick-rate, --bots, --ticks, \
                            --seconds, --mcp, --mcp-config, --mcp-port, --mcp-stdio, --headless, \
                            --resources, --save-dir, --restore, --keep, --take-over, --update-exit, \
                            --database, \
                            --no-database, --master, --public-address, --slots, --health-file, \
                            --check-health, --backup-every, --admin-config, --admin-port, --admin-bind, \
                            --no-admin-web, --hash-admin-token, --new-net-key, --builders, \
                            --cluster, --metrics-file, --endurance, --endurance-seconds, \
                            --endurance-players, --endurance-cut-every, --endurance-restarts, \
                            --exit-with-stdin";

/// Code de sortie après une mise à jour quand `--update-exit` est donné.
const EXIT_UPDATE: i32 = 75;
/// Lignes de journal par joueur entre deux rapports (10 s) : chat, signalements, anomalies.
const LINES_PER_PLAYER: u32 = 40;

struct Options {
    config: ServerConfig,
    admin: server::AdminSetup,
    bots: usize,
    bots_given: bool,
    builders: usize,
    ticks: Option<u64>,
    seconds: Option<f64>,
    exit_with_stdin: bool,
    keep: Option<PathBuf>,
    take_over: Option<PathBuf>,
    resources: Option<PathBuf>,
    mcp: bool,
    mcp_config: PathBuf,
    mcp_port: Option<u16>,
    mcp_stdio: Option<String>,
    save_dir: PathBuf,
    restore: bool,
    update_exit: bool,
    database: Option<String>,
    cluster: Option<PathBuf>,
    master: Option<String>,
    public_address: Option<String>,
    health_file: Option<PathBuf>,
    backup_every: Option<u32>,
    /// Phase 88 : dossier des mods imposés (`[mods] dir` du `.seserver`).
    mods_dir: Option<PathBuf>,
    metrics_file: Option<PathBuf>,
    endurance: Option<Endurance>,
}

/// Options `--endurance*`.
#[derive(Default)]
struct Endurance {
    dir: PathBuf,
    seconds: Option<u64>,
    players: Option<usize>,
    cut_every: Option<u64>,
    restarts: Option<usize>,
}

fn parse_value<T: std::str::FromStr>(flag: &str, value: Option<String>) -> Result<T> {
    let value = value.with_context(|| format!("{flag} attend une valeur"))?;
    value
        .parse()
        .map_err(|_| anyhow::anyhow!("{flag} : « {value} » n'est pas une valeur valide"))
}

fn assets_root() -> PathBuf {
    se_starter::engine_assets()
}

/// Dossier `assets/` du jeu servi : celui de sa scène, ou celui du moteur sans scène.
fn game_assets(config: &ServerConfig) -> PathBuf {
    if config.scene.is_some() {
        server::asset_root_of(config)
    } else {
        assets_root()
    }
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
        let game_dir = args
            .iter()
            .position(|a| a == "--game")
            .map(|i| {
                args.get(i + 1)
                    .map(PathBuf::from)
                    .context("--game attend le dossier du jeu (ses assets)")
            })
            .transpose()?;
        // `--game` trouve le `.seserver` du dossier ; un `--config` explicite garde la main.
        let config_path = match (&config_path, &game_dir) {
            (None, Some(dir)) => Some(ServerConfig::find_in(dir)?),
            _ => config_path,
        };
        let default_path = assets_root().join("server.seserver");
        let admin_default = config_path
            .as_ref()
            .and_then(|p| p.parent().map(|d| d.join("admin.toml")))
            .unwrap_or_else(|| assets_root().join("admin.toml"));
        let mut config = match &config_path {
            Some(path) => ServerConfig::load(path)?,
            None if default_path.is_file() => ServerConfig::load(default_path)?,
            None => ServerConfig::default(),
        };
        let mut options = Self {
            config: ServerConfig::default(),
            admin: server::AdminSetup {
                config: Some(admin_default),
                ..server::AdminSetup::default()
            },
            bots: 0,
            bots_given: false,
            builders: 0,
            ticks: None,
            seconds: None,
            exit_with_stdin: false,
            keep: None,
            take_over: None,
            resources: game_dir
                .map(|dir| dir.join("resources"))
                .filter(|dir| dir.is_dir()),
            mcp: false,
            mcp_config: PathBuf::from(".simpleengine/mcp.toml"),
            mcp_port: None,
            mcp_stdio: None,
            save_dir: PathBuf::from(".simpleengine/save"),
            restore: false,
            update_exit: false,
            health_file: None,
            backup_every: None,
            mods_dir: None,
            metrics_file: None,
            endurance: None,
            database: std::env::var(se_persist::DATABASE_URL_ENV)
                .ok()
                .filter(|v| !v.trim().is_empty()),
            cluster: None,
            master: None,
            public_address: None,
        };
        let mut it = args.into_iter();
        while let Some(arg) = it.next() {
            match arg.as_str() {
                "--config" | "--game" => {
                    it.next();
                }
                "--port" => config.port = parse_value("--port", it.next())?,
                "--bind" => config.bind = parse_value("--bind", it.next())?,
                "--scene" => {
                    config.scene = Some(it.next().context("--scene attend un fichier")?.into());
                }
                "--tick-rate" => config.tick_rate = parse_value("--tick-rate", it.next())?,
                "--bots" => {
                    options.bots = parse_value("--bots", it.next())?;
                    options.bots_given = true;
                }
                "--builders" => options.builders = parse_value("--builders", it.next())?,
                "--ticks" => options.ticks = Some(parse_value("--ticks", it.next())?),
                "--seconds" => options.seconds = Some(parse_value("--seconds", it.next())?),
                "--exit-with-stdin" => options.exit_with_stdin = true,
                "--keep" => {
                    options.keep = Some(it.next().context("--keep attend un fichier")?.into());
                }
                "--take-over" => {
                    options.take_over =
                        Some(it.next().context("--take-over attend un fichier")?.into());
                }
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
                "--save-dir" => {
                    options.save_dir = it.next().context("--save-dir attend un dossier")?.into();
                }
                "--restore" => options.restore = true,
                "--database" => {
                    options.database = Some(it.next().context("--database attend une URL")?);
                }
                "--no-database" => options.database = None,
                "--master" => options.master = Some(it.next().context("--master attend une URL")?),
                "--public-address" => {
                    options.public_address =
                        Some(it.next().context("--public-address attend ip:port")?);
                }
                "--slots" => config.slots = parse_value("--slots", it.next())?,
                "--update-exit" => options.update_exit = true,
                "--cluster" => {
                    options.cluster = Some(
                        it.next()
                            .context("--cluster attend un fichier .secluster")?
                            .into(),
                    );
                }
                "--health-file" => {
                    options.health_file =
                        Some(it.next().context("--health-file attend un fichier")?.into());
                }
                "--metrics-file" => {
                    options.metrics_file = Some(
                        it.next()
                            .context("--metrics-file attend un fichier")?
                            .into(),
                    );
                }
                "--endurance" => {
                    let dir = it.next().context("--endurance attend un dossier")?;
                    options.endurance.get_or_insert_default().dir = dir.into();
                }
                "--endurance-seconds" => {
                    options.endurance.get_or_insert_default().seconds =
                        Some(parse_value(&arg, it.next())?);
                }
                "--endurance-players" => {
                    options.endurance.get_or_insert_default().players =
                        Some(parse_value(&arg, it.next())?);
                }
                "--endurance-cut-every" => {
                    options.endurance.get_or_insert_default().cut_every =
                        Some(parse_value(&arg, it.next())?);
                }
                "--endurance-restarts" => {
                    options.endurance.get_or_insert_default().restarts =
                        Some(parse_value(&arg, it.next())?);
                }
                "--backup-every" => {
                    options.backup_every = Some(parse_value("--backup-every", it.next())?);
                }
                "--admin-config" => {
                    options.admin.config = Some(
                        it.next()
                            .context("--admin-config attend un fichier")?
                            .into(),
                    );
                }
                "--admin-port" => {
                    options.admin.web_port = Some(parse_value("--admin-port", it.next())?);
                }
                "--admin-bind" => {
                    options.admin.web_bind = Some(parse_value("--admin-bind", it.next())?);
                }
                "--no-admin-web" => options.admin.no_web = true,
                "--resources" => {
                    options.resources =
                        Some(it.next().context("--resources attend un dossier")?.into());
                }
                other => {
                    bail!("option inconnue « {other} » ; options disponibles : {OPTIONS_LIST}")
                }
            }
        }
        if options.master.is_none() {
            options.master.clone_from(&config.lobby.master);
        }
        if !config.mods.dir.is_empty() {
            let base = config_path
                .as_ref()
                .and_then(|p| p.parent().map(Path::to_path_buf))
                .unwrap_or_else(assets_root);
            options.mods_dir = Some(base.join(&config.mods.dir));
        }
        options.config = config;
        options.admin.data_dir = Some(server::admin::default_data_dir(&options.save_dir));
        Ok(options)
    }
}

/// Commande d'admin tapée dans la console du serveur (accès local = tous les droits).
fn console_admin(game: &mut GameServer, line: &str) -> String {
    match se_admin::AdminCommand::parse(line) {
        Ok(command) => match server::admin::call(game, "console", command.tool, &command.args) {
            Ok((_, summary)) => summary,
            Err(e) => format!("erreur : {e}"),
        },
        Err(e) => e,
    }
}

/// Commande `update <secondes> [message]`.
struct UpdatePlan {
    seconds: f32,
    message: String,
}

impl UpdatePlan {
    /// `None` si la ligne n'est pas une commande `update`.
    fn parse(line: &str) -> Option<Result<Self, String>> {
        let mut words = line.split_whitespace();
        if words.next() != Some("update") {
            return None;
        }
        let usage = "usage : update <secondes> [message] (ex. « update 30 Nouvelle version »)";
        let Some(seconds) = words.next() else {
            return Some(Err(usage.to_owned()));
        };
        let Ok(seconds) = seconds.parse::<f32>() else {
            return Some(Err(format!("« {seconds} » n'est pas un nombre ; {usage}")));
        };
        if !(0.0..=3600.0).contains(&seconds) {
            return Some(Err(format!(
                "délai {seconds} s hors limites (0 à 3600) ; {usage}"
            )));
        }
        let message = words.collect::<Vec<_>>().join(" ");
        let message = if message.is_empty() {
            "nouvelle version du serveur".to_owned()
        } else {
            message
        };
        Some(Ok(Self { seconds, message }))
    }

    fn start(self) -> RunningUpdate {
        RunningUpdate {
            deadline: Instant::now() + Duration::from_secs_f32(self.seconds),
            message: self.message,
            last_announce: None,
        }
    }
}

/// Compte à rebours en cours.
struct RunningUpdate {
    deadline: Instant,
    message: String,
    last_announce: Option<Instant>,
}

impl RunningUpdate {
    fn seconds_left(&self) -> f32 {
        self.deadline
            .saturating_duration_since(Instant::now())
            .as_secs_f32()
    }

    fn due(&self) -> bool {
        Instant::now() >= self.deadline
    }

    /// Réannonce chaque seconde (les joueurs arrivés pendant le compte à rebours le voient).
    fn announce_due(&mut self) -> bool {
        let due = self
            .last_announce
            .is_none_or(|t| t.elapsed() >= Duration::from_secs(1));
        if due {
            self.last_announce = Some(Instant::now());
        }
        due
    }
}

/// Fin du compte à rebours : message « redémarrage », sauvegarde du monde, arrêt, relance.
fn restart_for_update(options: &Options, game: GameServer, message: &str) -> Result<()> {
    let has_persistence = game.persistence.is_some();
    let done = game.shutdown_for_update(message, &options.save_dir)?;
    match &done.players {
        Ok(n) if has_persistence => say!("mise à jour : {n} joueur(s) sauvegardé(s)"),
        Ok(_) => {}
        Err(e) => eprintln!("mise à jour : sauvegarde des joueurs impossible : {e}"),
    }
    say!(
        "mise à jour : {} joueur(s) prévenu(s), monde sauvegardé ({} entités) dans « {} »",
        done.notified,
        done.entities,
        done.snapshot.display()
    );
    if options.update_exit {
        say!("arrêt pour mise à jour (code {EXIT_UPDATE}) : le superviseur relance le serveur");
        std::process::exit(EXIT_UPDATE);
    }
    let exe = std::env::current_exe().context("chemin du binaire serveur introuvable")?;
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    if !args.iter().any(|a| a == "--restore") {
        args.push("--restore".to_owned());
    }
    // Pas de mot de passe de base dans les journaux.
    let shown: Vec<String> = args.iter().map(|a| se_persist::redact_url(a)).collect();
    say!("relance de « {} » {}", exe.display(), shown.join(" "));
    std::process::Command::new(&exe)
        .args(&args)
        .spawn()
        .with_context(|| format!("relance de « {} » impossible", exe.display()))?;
    Ok(())
}

/// Instantané du monde (fil du jeu, rapide) puis archive + envoi S3 (fil à part).
fn start_backup(
    options: &Options,
    game: &mut GameServer,
    backups: &mut ops::Backups,
) -> Result<()> {
    if let Err(e) = game.save_players() {
        eprintln!("sauvegarde : joueurs non enregistrés en base : {e}");
    }
    let saved = save_world_snapshot(
        &mut game.engine.world,
        &game.engine.registry,
        &options.save_dir,
    )?;
    say!("sauvegarde : monde écrit ({saved} entités), archive en cours…");
    backups.start()
}

/// Connexion à PostgreSQL si une URL est donnée (option ou `SE_DATABASE_URL`).
fn start_persistence(options: &Options) -> Result<Option<Persistence>> {
    let Some(url) = &options.database else {
        say!(
            "persistance : aucune base (--database URL ou {}) ; sessions gardées en mémoire",
            se_persist::DATABASE_URL_ENV
        );
        return Ok(None);
    };
    let saver = se_persist::BatchSaver::connect_postgres(url, se_persist::DEFAULT_BATCH_INTERVAL)?;
    say!(
        "persistance : PostgreSQL {} (lots toutes les {} s, respawn_mode = {:?})",
        se_persist::redact_url(url),
        se_persist::DEFAULT_BATCH_INTERVAL.as_secs(),
        options.config.respawn_mode
    );
    Ok(Some(Persistence::new(saver, "postgres")))
}

/// Sauvegarde du monde modifiable (phase 29) dans la même base, monde nommé d'après la
/// configuration.
fn start_world_persistence(options: &Options) -> Result<Option<WorldPersistence>> {
    let Some(url) = &options.database else {
        say!("monde modifiable : aucune base ; constructions gardées en mémoire");
        return Ok(None);
    };
    let world = options.config.name.clone();
    let saver =
        se_persist::WorldSaver::connect_postgres(url, &world, se_persist::DEFAULT_BATCH_INTERVAL)?;
    say!("monde modifiable : PostgreSQL, monde « {world} »");
    Ok(Some(WorldPersistence::new(saver, "postgres")))
}

/// Lit l'entrée standard sur un fil. `leash` (`--exit-with-stdin`) : drapeau levé quand elle se
/// ferme, ou à la ligne `exit`.
fn spawn_console(leash: Option<server::shutdown::StopSignal>) -> std::sync::mpsc::Receiver<String> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let stdin = std::io::stdin();
        let mut line = String::new();
        while stdin.read_line(&mut line).is_ok_and(|n| n > 0) {
            if leash.is_some() && line.trim() == "exit" {
                break;
            }
            if tx.send(std::mem::take(&mut line)).is_err() {
                break;
            }
        }
        if let Some(leash) = leash {
            leash.request();
        }
    });
    rx
}

fn start_mcp(options: &Options) -> Result<Option<ServerMcp>> {
    if !options.mcp && options.mcp_stdio.is_none() {
        return Ok(None);
    }
    start_mcp_with(
        &options.mcp_config,
        options.mcp_port,
        options.mcp_stdio.as_deref(),
        0,
        game_assets(&options.config),
    )
}

/// Démarre le MCP ; `offset` décale le port (zone n° `offset` d'un cluster).
fn start_mcp_with(
    mcp_config: &std::path::Path,
    mcp_port: Option<u16>,
    mcp_stdio: Option<&str>,
    offset: u16,
    assets_root: PathBuf,
) -> Result<Option<ServerMcp>> {
    let mut config = McpConfig::load_or_create_on(mcp_config, mcp_port)?;
    config.port = mcp_port
        .unwrap_or(config.port.saturating_add(1))
        .saturating_add(offset);
    let server = match mcp_stdio {
        Some(client) => {
            McpServer::start_stdio_with_tools(config.clone(), client, server_tool_defs())
        }
        None => McpServer::start_http_with_tools(config.clone(), server_tool_defs()),
    }
    .map_err(anyhow::Error::msg)?;
    if let Some(url) = server.url() {
        say!("MCP : {url} (configuration : « {} »)", mcp_config.display());
        if let Some(client) = config.clients.first() {
            // Jamais le jeton en clair : la console du serveur finit dans les journaux.
            say!(
                "MCP : pour Claude Code → {} ({TOKEN_PLACEHOLDER} : jeton du client « {} » dans « {} »)",
                client_config_hint("claude-code", &url).trim(),
                client.name,
                mcp_config.display()
            );
        }
    }
    Ok(Some(ServerMcp {
        server,
        history: CommandHistory::default(),
        run: RunState::default(),
        log: McpLog::default(),
        assets_root,
    }))
}

/// Phase 34 : `--cluster F.secluster`.
fn run_cluster(options: &Options, map: &std::path::Path) -> Result<()> {
    say!(
        "{ENGINE_NAME} {ENGINE_VERSION} — cluster « {} », protocole {PROTOCOL_VERSION}, {} Hz, {} bots voyageurs",
        map.display(),
        options.config.tick_rate,
        options.bots
    );
    let mcp = options.mcp;
    let assets = game_assets(&options.config);
    let (mcp_config, mcp_port) = (options.mcp_config.clone(), options.mcp_port);
    server::cluster::run_cluster(
        map,
        &options.config,
        options.bots,
        options.seconds,
        move |index| {
            if !mcp {
                return Ok(None);
            }
            let offset = u16::try_from(index).unwrap_or(u16::MAX);
            start_mcp_with(&mcp_config, mcp_port, None, offset, assets.clone())
        },
    )
}

/// Phase 142 : `--endurance D`. Renvoie `true` si aucun critère n'a échoué.
fn run_endurance(options: &Options, asked: &Endurance) -> Result<bool> {
    if asked.dir.as_os_str().is_empty() {
        bail!("--endurance attend le dossier de l'essai");
    }
    let database = options.database.as_deref().with_context(|| {
        format!(
            "--endurance demande une base PostgreSQL (--database URL ou {}) ; en local : \
             scripts/dev-postgres.sh start",
            se_persist::DATABASE_URL_ENV
        )
    })?;
    let exe = std::env::current_exe().context("chemin du binaire serveur introuvable")?;
    let dir = std::path::absolute(&asked.dir)?;
    let seconds = asked.seconds.unwrap_or(EndurancePlan::DAY);
    let mut plan = EndurancePlan::new(seconds, dir, exe);
    if options.bots_given {
        plan.bots = options.bots;
    }
    plan.players = asked.players.unwrap_or(plan.players);
    plan.cut_every = asked.cut_every.unwrap_or(plan.cut_every);
    plan.restarts = asked.restarts.unwrap_or(plan.restarts);
    let report = server::endurance::run(&plan, database)?;
    Ok(report.passed != Some(false))
}

fn main() -> Result<()> {
    se_debug::crash::install(
        "server",
        se_core::ENGINE_VERSION,
        &se_debug::crash::default_dir("server"),
    );
    let args: Vec<String> = std::env::args().collect();
    if let Some(i) = args.iter().position(|a| a == "--check-health") {
        let file = args
            .get(i + 1)
            .context("--check-health attend le fichier écrit par --health-file")?;
        std::process::exit(ops::check_health(std::path::Path::new(file)));
    }
    if args.iter().any(|a| a == "--new-net-key") {
        // Phase 41 : clé du mode sécurisé (`secure = true`), à mettre dans SE_NET_KEY.
        println!("{}", se_net::new_net_key());
        return Ok(());
    }
    if let Some(i) = args.iter().position(|a| a == "--hash-admin-token") {
        let token = args
            .get(i + 1)
            .context("--hash-admin-token attend le jeton à hacher")?;
        println!("{}", se_admin::hash_token(token));
        return Ok(());
    }
    let options = Options::parse()?;
    if options.mcp_stdio.is_some() {
        say::reserve_stdout();
    }
    if let Some(asked) = &options.endurance {
        if !run_endurance(&options, asked)? {
            std::process::exit(1);
        }
        return Ok(());
    }
    if let Some(map) = options.cluster.clone() {
        return run_cluster(&options, &map);
    }
    let mut options = options;
    let kept = match &options.take_over {
        Some(copy) => {
            // Chacun reprend où il était, même si le jeu fait revenir au départ.
            options.config.respawn_mode = se_net::RespawnMode::LastPosition;
            Some(server::keep::unpack(copy, &options.save_dir)?)
        }
        None => None,
    };
    let options = options;
    let config = &options.config;
    let restore = (options.restore || kept.is_some()).then_some(options.save_dir.as_path());
    let persistence = start_persistence(&options)?;
    let world_persistence = start_world_persistence(&options)?;
    let mut game = GameServer::with_setup(
        config,
        ServerSetup {
            resources: options.resources.as_deref(),
            restore,
            persistence,
            journal: Some(&options.save_dir),
            admin: options.admin.clone(),
            world_persistence,
        },
    )?;
    if let Some(kept) = kept {
        say!(
            "partie reprise : {} entités, {} joueur(s)",
            kept.entities,
            kept.sessions.len()
        );
        game.net.import_sessions(kept.sessions);
    }
    let mut keep = options
        .keep
        .as_deref()
        .map(|path| server::keep::Keep::new(path, &game.engine.registry))
        .transpose()?;
    if let Some(web) = &game.admin.web {
        say!(
            "console web d'admin : {} (jeton d'un administrateur d'admin.toml)",
            web.url()
        );
    }
    game.mcp = start_mcp(&options)?;
    if let Some(dir) = &options.mods_dir {
        // Les mods sont servis sur le port TCP de même numéro que le port UDP du jeu.
        let bind = std::net::SocketAddr::new(config.bind, config.port);
        let work = options.save_dir.join("mods");
        for line in server::mods::install_server_mods(
            &mut game,
            dir,
            &work,
            bind,
            config.mods.permissions.clone(),
            config.mods.hooks.clone(),
        )? {
            say!("{line}");
        }
    }
    // Réglages du chat et de la voix : ceux du moteur, puis ceux du jeu.
    game.social.load_files(&assets_root())?;
    game.social.load_files(&game_assets(config))?;
    if let Some(master) = &options.master {
        server::lobby::start_registration(&mut game, master, options.public_address.clone())?;
        say!("liste de serveurs : battements de cœur vers {master}");
    }
    let leash = server::shutdown::StopSignal::new();
    // Avec `--mcp-stdio`, l'entrée standard porte les demandes de l'IA : pas de console.
    let console = options
        .mcp_stdio
        .is_none()
        .then(|| spawn_console(options.exit_with_stdin.then(|| leash.clone())));
    if options.bots > 0 {
        game.net.spawn_bots(&mut game.engine.world, options.bots);
    }
    if options.builders > 0 {
        let n = game
            .building
            .spawn_builders(&mut game.engine, options.builders)?;
        say!("{n} bot(s) bâtisseur(s) ajouté(s)");
    }
    game.settle();
    let addr = game
        .net
        .local_addr()
        .context("adresse locale du serveur inconnue")?;
    say!(
        "{ENGINE_NAME} {ENGINE_VERSION} — serveur « {} » sur UDP {addr}, protocole {PROTOCOL_VERSION}, {} Hz, {} places, {} bots",
        config.name,
        config.tick_rate,
        config.slots,
        options.bots
    );
    match game.net.lan_addr() {
        Some(lan) => say!("à donner aux joueurs du même réseau : {lan}"),
        None if config.bind.is_loopback() => say!(
            "ouvert à cet ordinateur seulement ; pour les autres : bind = \"0.0.0.0\" dans le .seserver"
        ),
        None => {}
    }
    // Phase 38 (Toile) : adresse à donner à la page du client navigateur.
    let web = game.net.web_access();
    if let Some((url, _)) = &web.webtransport {
        say!("navigateur : WebTransport {url}");
    }
    if let Some((url, _)) = &web.websocket {
        say!("navigateur : WebSocket {url}");
    }
    if web.websocket.is_some() || web.webtransport.is_some() {
        say!(
            "navigateur : ouvrir index.html?{} (build : sebuild --web)",
            web.join_query()
        );
        if web.secure {
            say!(
                "navigateur : mode sécurisé, chaque joueur ajoute son jeton « &token=… » \
                 (outil d'admin admin_connect_token, rôle « login »)"
            );
        }
    }
    let mut update: Option<RunningUpdate> = None;
    let mut restarts = ops::restart_tracker(config)?;
    let mut health = options.health_file.clone().map(ops::HealthFile::new);
    let mut backups = ops::Backups::new(
        &options.save_dir,
        config,
        options.backup_every.unwrap_or(config.backup_every),
        options.database.clone(),
    )?;
    let mut measures = options
        .metrics_file
        .as_deref()
        .map(MeasureFile::open)
        .transpose()
        .context("--metrics-file : fichier impossible à ouvrir")?;
    let started = Instant::now();
    let mut report = Instant::now();
    let mut chatter: std::collections::BTreeMap<String, u32> = std::collections::BTreeMap::new();
    // Ctrl+C, `docker stop`, `systemctl stop` : sortie de boucle puis sauvegarde complète.
    let stop = server::shutdown::StopSignal::install();
    say!("serveur prêt");
    loop {
        if stop.requested() {
            say!("arrêt demandé par le système : sauvegarde puis arrêt");
            break;
        }
        if leash.requested() {
            say!("l'hôte a quitté la partie : sauvegarde puis arrêt");
            break;
        }
        while let Some(Ok(line)) = console.as_ref().map(std::sync::mpsc::Receiver::try_recv) {
            match UpdatePlan::parse(&line) {
                Some(Ok(plan)) => {
                    say!(
                        "mise à jour annoncée : redémarrage dans {:.0} s ({})",
                        plan.seconds,
                        plan.message
                    );
                    update = Some(plan.start());
                }
                Some(Err(e)) => say!("{e}"),
                None if line.trim().is_empty() => {}
                None if line.trim() == "backup" => {
                    if let Err(e) = start_backup(&options, &mut game, &mut backups) {
                        say!("sauvegarde impossible : {e:#}");
                    }
                }
                None if line.trim_start().starts_with('/') => {
                    say!("{}", console_admin(&mut game, &line));
                }
                None if game.resources => say!("{}", game.console_line(&line)),
                None => say!(
                    "commande inconnue ; commandes : update <secondes> [message] \
                     (et ressources avec --resources)"
                ),
            }
        }
        if update.is_none()
            && let Some(due) = restarts
                .as_mut()
                .and_then(|r| r.poll(se_deploy::now_unix()))
        {
            say!(
                "{} : redémarrage dans {:.0} s",
                due.message,
                due.seconds_left
            );
            update = Some(
                UpdatePlan {
                    seconds: due.seconds_left,
                    message: due.message,
                }
                .start(),
            );
        }
        if backups.due()
            && let Err(e) = start_backup(&options, &mut game, &mut backups)
        {
            eprintln!("sauvegarde automatique impossible : {e:#}");
        }
        if let Some(line) = backups.poll() {
            say!("{line}");
        }
        if let Some(h) = health.as_mut() {
            h.beat(game.ticks.total(), game.net.player_count());
        }
        if let Some(m) = measures.as_mut() {
            m.beat(&mut game);
        }
        if let Some(running) = update.as_mut() {
            if running.due() {
                let message = running.message.clone();
                restart_for_update(&options, game, &message)?;
                return Ok(());
            }
            if running.announce_due() {
                game.net
                    .announce_update(running.seconds_left(), &running.message);
            }
        }
        let events = game.poll();
        if let Some(keep) = keep.as_mut() {
            keep.beat(&mut game);
        }
        for event in game.net.drain_lobby_events() {
            match event {
                se_net::LobbyEvent::Queued { name, position, .. } => {
                    say!("… {name} en file d'attente (position {position})")
                }
                se_net::LobbyEvent::Admitted {
                    name, waited_ticks, ..
                } => say!("… {name} sort de la file après {waited_ticks} ticks"),
                se_net::LobbyEvent::Authenticated { client_id, account } => {
                    say!("… client {client_id} connecté avec le compte {account}");
                }
            }
        }
        for event in events {
            // Un joueur modifié ne remplit pas le journal (et le disque) de ses messages.
            if let ServerEvent::AdminCommand { name, .. }
            | ServerEvent::Chat { name, .. }
            | ServerEvent::Report { name, .. }
            | ServerEvent::Suspicious { name, .. } = &event
            {
                let lines = chatter.entry(name.clone()).or_insert(0_u32);
                *lines += 1;
                if *lines > LINES_PER_PLAYER {
                    continue;
                }
            }
            match event {
                ServerEvent::PlayerJoined {
                    client_id,
                    name,
                    net_id,
                    resumed,
                } => {
                    say!(
                        "+ {name} (client {client_id}, entité {net_id}){}",
                        if resumed { ", session reprise" } else { "" }
                    );
                }
                ServerEvent::AdminCommand { name, command, .. } => {
                    say!("[admin] {name} : {command}");
                }
                ServerEvent::Rejected { client_id, reason } => {
                    say!("refus du client {client_id} : {}", reason.message());
                }
                ServerEvent::Chat { name, text, .. } => say!("[chat] {name} : {text}"),
                ServerEvent::Report { name, target, .. } => {
                    say!("[signalement] {name} signale {target}");
                }
                ServerEvent::Suspicious { name, what, .. } => {
                    say!("[anti-triche] {name} : {what}");
                }
                ServerEvent::Disconnected {
                    client_id,
                    name,
                    reason,
                } => say!(
                    "- {} (client {client_id}) : {reason}",
                    name.as_deref().unwrap_or("connexion sans handshake")
                ),
            }
        }
        if report.elapsed() >= Duration::from_secs(10) {
            for (name, lines) in std::mem::take(&mut chatter) {
                if lines > LINES_PER_PLAYER {
                    say!("{name} : {} autres messages", lines - LINES_PER_PLAYER);
                }
            }
            let m = game.metrics();
            say!(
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
    if let Some(keep) = keep
        && let Err(e) = keep.finish(&mut game)
    {
        eprintln!("dernière copie de la partie impossible : {e:#}");
    }
    match game.save_players() {
        Ok(n) if game.persistence.is_some() => say!("{n} joueur(s) sauvegardé(s)"),
        Ok(_) => {}
        Err(e) => eprintln!("sauvegarde des joueurs impossible : {e}"),
    }
    match game.save_world() {
        Ok(n) if game.building.persistence.is_some() => {
            say!("monde modifiable : {n} objet(s) écrit(s) au dernier lot");
        }
        Ok(_) => {}
        Err(e) => eprintln!("sauvegarde du monde modifiable impossible : {e:#}"),
    }
    // Instantané relu par `--restore` (Docker le passe toujours) : sans lui, un redémarrage
    // repartirait de la dernière sauvegarde planifiée.
    if stop.requested() || options.restore {
        match save_world_snapshot(
            &mut game.engine.world,
            &game.engine.registry,
            &options.save_dir,
        ) {
            Ok(n) => say!(
                "instantané du monde écrit ({n} entités) dans « {} »",
                options.save_dir.display()
            ),
            Err(e) => eprintln!("instantané du monde impossible : {e:#}"),
        }
    }
    game.net.shutdown();
    say!("arrêt du serveur après {} ticks", game.ticks.total());
    Ok(())
}
