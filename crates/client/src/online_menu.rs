//! Menu en ligne : héberger une partie (actions d'écran `host`, et `invite` pour ouvrir
//! aussitôt la partie aux amis) ou en rejoindre une, par son adresse (`online`), par le code d'un
//! ami (`join`, phase 215) ou sur le serveur du jeu (`server`).
//!
//! | Clé d'écran | Sens |
//! |---|---|
//! | `player.name` | pseudo saisi (vide : « Visiteur » et un numéro) |
//! | `online.address` | adresse saisie (vide : celle du projet ; sans port : le port du projet) |
//! | `online.code` | code reçu d'un ami (action `join`) |
//! | `online.status` | texte : ce qui se passe, ou pourquoi la partie n'a pas démarré |
//! | `online.lan` | texte : adresse de cet ordinateur, à donner aux amis du même réseau |
//!
//! La recherche se fait sur un autre fil : le menu reste vivant, et reste ouvert en cas d'échec.
//!
//! **Pas de serveur orphelin.** Le serveur hébergé tourne avec `--exit-with-stdin` : il s'arrête
//! quand son entrée standard se ferme. L'autre bout de ce tube est tenu par le menu, puis donné à
//! la fenêtre de la partie. Quand elle se ferme, plante ou est tuée, le système ferme le tube,
//! sous Windows comme sous Linux : le serveur enregistre et s'arrête seul.

#[cfg(any(unix, windows))]
use std::io::Write;
use std::io::{Read, Seek, SeekFrom};
use std::net::{SocketAddr, ToSocketAddrs, UdpSocket};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use se_ecs::world::World;
use se_net::{ClientOptions, ClientState, MoveInput, NetClient, ServerConfig};
use se_race::ui::{NAME_KEY, remember};

use crate::game::GameSource;
use crate::menu_memory::{ADDRESS_KEY, text};

/// Texte d'écran : avancement ou raison d'un échec.
pub const STATUS_KEY: &str = "online.status";
/// Texte d'écran : adresse de cet ordinateur sur le réseau local.
pub const LAN_KEY: &str = "online.lan";

/// Champ de saisie du code d'un ami.
pub const CODE_KEY: &str = "online.code";

/// Longueur d'un pseudo, comme sur le serveur.
const NAME_LENGTH: usize = 32;
/// Attente d'une réponse d'un serveur distant.
const REACH: Duration = Duration::from_secs(6);
/// Attente du démarrage du serveur hébergé : un gros jeu met du temps à se charger.
const START: Duration = Duration::from_secs(90);
/// Le port de la partie précédente se libère le temps que son serveur enregistre.
const PORT_WAIT: Duration = Duration::from_secs(4);
/// Version annoncée pour frapper à la porte : le serveur la refuse aussitôt, sans créer de joueur.
const KNOCK_VERSION: u32 = 0;

/// Pseudo tel qu'il sera affiché ; `None` si le champ est vide.
///
/// # Errors
/// Pseudo trop long ou illisible.
pub fn check_name(typed: &str) -> Result<Option<String>, String> {
    let name = typed.trim();
    if name.is_empty() {
        return Ok(None);
    }
    if name.chars().count() > NAME_LENGTH {
        return Err(format!(
            "Pseudo trop long : {NAME_LENGTH} caractères au plus."
        ));
    }
    if name.chars().any(char::is_control) || !name.chars().any(char::is_alphanumeric) {
        return Err("Pseudo invalide : il faut au moins une lettre ou un chiffre.".to_owned());
    }
    // `--name --headless` serait lu comme une option.
    Ok(Some(name.trim_start_matches('-').to_owned()))
}

/// Sépare `hôte:port` ; une adresse IPv6 est entre crochets ou sans port.
fn split_address(address: &str) -> (&str, Option<&str>) {
    if let Some(rest) = address.strip_prefix('[')
        && let Some((host, after)) = rest.split_once(']')
    {
        return (host, after.strip_prefix(':'));
    }
    match address.split_once(':') {
        Some((_, port)) if port.contains(':') => (address, None),
        Some((host, port)) => (host, Some(port)),
        None => (address, None),
    }
}

/// Adresse complète à rejoindre : `typed`, sinon `default` ; sans port, celui de `default`.
///
/// # Errors
/// Adresse mal écrite.
pub fn full_address(typed: &str, default: &str) -> Result<String, String> {
    let typed = typed.trim();
    let address = if typed.is_empty() { default } else { typed };
    let (host, port) = split_address(address);
    let port = match port {
        Some(port) => port,
        None => split_address(default).1.unwrap_or("5000"),
    };
    let good_host = !host.is_empty()
        && host.len() <= 253
        && host
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '.' | '-' | '_' | ':'))
        && !host.starts_with('-');
    let port: u16 = port
        .parse()
        .ok()
        .filter(|p| *p != 0 && good_host)
        .ok_or_else(|| {
            let short: String = address.chars().take(60).collect();
            format!("Adresse « {short} » invalide. Exemples : 192.168.1.20 ou 192.168.1.20:5000.")
        })?;
    Ok(if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    })
}

/// Un serveur de jeu répond à cette adresse. `alive` arrête l'attente plus tôt.
fn knock(address: SocketAddr, wait: Duration, mut alive: impl FnMut() -> bool) -> bool {
    let mut options = ClientOptions::new(address, "menu");
    options.protocol_version = KNOCK_VERSION;
    let Ok(mut client) = NetClient::connect(options) else {
        return false;
    };
    let start = Instant::now();
    let step = Duration::from_millis(15);
    while start.elapsed() < wait && alive() {
        client.update(step, MoveInput::default());
        match client.state() {
            // Refusé pour sa version : c'est bien un serveur du moteur.
            ClientState::Rejected(_) | ClientState::Connected => {
                client.disconnect();
                return true;
            }
            ClientState::Disconnected(_) => return false,
            ClientState::Connecting | ClientState::Reconnecting(_) => {}
        }
        std::thread::sleep(step);
    }
    false
}

/// Trouve le serveur et vérifie qu'il répond.
///
/// # Errors
/// Nom inconnu, serveur absent.
pub fn reach(address: &str) -> Result<SocketAddr, String> {
    let found = address
        .to_socket_addrs()
        .ok()
        .and_then(|mut list| list.next())
        .ok_or_else(|| {
            format!("Adresse « {address} » introuvable. Vérifier l'adresse et la connexion.")
        })?;
    if knock(found, REACH, || true) {
        Ok(found)
    } else {
        Err(format!(
            "Aucun serveur ne répond à {address}. Vérifier l'adresse, et que l'hôte a lancé la partie."
        ))
    }
}

/// Serveur lancé par le menu. Il s'arrête de lui-même quand sa laisse est lâchée.
#[derive(Debug)]
pub struct LocalServer {
    child: Child,
    leash: Option<ChildStdin>,
    /// Port UDP.
    pub port: u16,
}

impl LocalServer {
    /// La laisse, à donner à l'entrée standard de la fenêtre de la partie : le serveur vivra
    /// aussi longtemps qu'elle.
    pub fn take_leash(&mut self) -> Option<ChildStdin> {
        self.leash.take()
    }

    /// Le serveur tourne encore.
    pub fn running(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    /// Demande au serveur de s'arrêter, et l'attend au plus `limit`.
    pub fn stop(&mut self, limit: Duration) {
        drop(self.leash.take());
        let start = Instant::now();
        while self.running() && start.elapsed() < limit {
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Arrête le serveur net.
    pub fn kill(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// L'hôte s'en va : demande à son serveur de s'arrêter, par la laisse que tient l'entrée
/// standard. La fermer suffirait, mais Windows peut en avoir donné une copie à un programme
/// ouvert par le jeu.
pub fn release_server() {
    #[cfg(unix)]
    let copy = {
        use std::os::fd::AsFd;
        std::io::stdin().as_fd().try_clone_to_owned()
    };
    #[cfg(windows)]
    let copy = {
        use std::os::windows::io::AsHandle;
        std::io::stdin().as_handle().try_clone_to_owned()
    };
    #[cfg(any(unix, windows))]
    if let Err(e) = copy.and_then(|leash| std::fs::File::from(leash).write_all(b"exit\n")) {
        eprintln!("arrêt du serveur hébergé : {e}");
    }
}

/// Programme `server` livré avec le jeu : à côté du client, ou dans `serveur/` à côté du dossier
/// du jeu.
fn server_program() -> Result<PathBuf, String> {
    let file = format!("server{}", std::env::consts::EXE_SUFFIX);
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    exe.ancestors()
        .skip(1)
        .take(2)
        .flat_map(|dir| [dir.join(&file), dir.join(se_build::SERVER_DIR).join(&file)])
        .find(|path| path.is_file())
        .ok_or_else(|| {
            format!("Impossible d'héberger : le programme « {file} » n'est pas à côté du jeu.")
        })
}

/// Dernière ligne utile du journal du serveur.
fn last_words(log: &Path) -> String {
    let read = || -> std::io::Result<String> {
        let mut file = std::fs::File::open(log)?;
        let from = file.metadata()?.len().saturating_sub(4096);
        file.seek(SeekFrom::Start(from))?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    };
    let text = read().unwrap_or_default();
    let error = text.lines().rev().find(|l| l.starts_with("Error"));
    let line = error.or_else(|| text.lines().rev().find(|l| !l.trim().is_empty()));
    line.unwrap_or("aucun message")
        .trim()
        .chars()
        .take(160)
        .collect()
}

/// Serveur à lancer sur cet ordinateur.
#[derive(Debug, Clone)]
pub struct Hosting {
    /// Programme `server`.
    pub program: PathBuf,
    /// Configuration `.seserver`.
    pub config: PathBuf,
    /// Dossier du joueur : journal, copie de la partie.
    pub user: PathBuf,
    /// Dossier des sauvegardes du serveur.
    pub save_dir: PathBuf,
    /// Copie d'une partie à reprendre (phase 215).
    pub take_over: Option<PathBuf>,
    /// N'importe quel port libre, au lieu de celui de la configuration.
    pub any_port: bool,
}

impl Hosting {
    /// Serveur de la configuration `config`, sauvegardes dans le dossier `user` du joueur.
    #[must_use]
    pub fn new(program: &Path, config: &Path, user: &Path) -> Self {
        Self {
            program: program.to_path_buf(),
            config: config.to_path_buf(),
            user: user.to_path_buf(),
            save_dir: user.join("serveur"),
            take_over: None,
            any_port: false,
        }
    }

    /// Serveur du jeu `game`. `program` : absent, il est cherché à côté du jeu.
    ///
    /// # Errors
    /// Jeu sans partie en ligne, programme ou configuration introuvable.
    pub fn of(game: &GameSource, program: Option<&Path>, user: &Path) -> Result<Self, String> {
        let program = program.map_or_else(server_program, |p| Ok(p.to_path_buf()))?;
        let config = server_config(game, &program)?;
        Ok(Self::new(&program, &config, user))
    }

    fn port(&self, settings: &ServerConfig) -> Result<u16, String> {
        if self.any_port {
            return UdpSocket::bind((settings.bind, 0))
                .and_then(|socket| socket.local_addr())
                .map(|address| address.port())
                .map_err(|e| format!("Impossible d'héberger : {e}"));
        }
        let port = settings.port;
        let waited = Instant::now();
        while let Err(e) = UdpSocket::bind((settings.bind, port)) {
            if waited.elapsed() > PORT_WAIT {
                return Err(match e.kind() {
                    std::io::ErrorKind::AddrInUse => format!(
                        "Impossible d'héberger : le port {port} est déjà pris. Une autre partie \
                         tourne sans doute sur cet ordinateur : la fermer, ou la rejoindre à \
                         127.0.0.1:{port}."
                    ),
                    _ => format!("Impossible d'héberger sur le port {port} : {e}"),
                });
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        Ok(port)
    }

    /// Lance le serveur et attend qu'il réponde.
    ///
    /// # Errors
    /// Port pris, programme absent, serveur qui s'arrête ou ne répond pas.
    pub fn start(&self) -> Result<LocalServer, String> {
        let (program, config) = (&self.program, &self.config);
        let settings =
            ServerConfig::load(config).map_err(|e| format!("Impossible d'héberger : {e}"))?;
        let port = self.port(&settings)?;
        let failed = |e: std::io::Error| format!("Impossible d'héberger : {e}");
        std::fs::create_dir_all(&self.user).map_err(failed)?;
        let log = self.user.join("serveur.log");
        // Un fichier et non un tube : le menu se ferme avant le serveur.
        let out = std::fs::File::create(&log).map_err(failed)?;
        let mut command = Command::new(program);
        command
            .arg("--headless")
            .arg("--exit-with-stdin")
            .arg("--config")
            .arg(config)
            .arg("--port")
            .arg(port.to_string())
            .arg("--save-dir")
            .arg(&self.save_dir)
            .arg("--keep")
            .arg(self.user.join(crate::friends::KEPT_FILE))
            .stdin(Stdio::piped())
            .stdout(out.try_clone().map_err(failed)?)
            .stderr(out);
        if let Some(copy) = &self.take_over {
            command.arg("--take-over").arg(copy);
        }
        let resources = config
            .parent()
            .map(|dir| dir.join(se_build::RESOURCES_DIR))
            .filter(|dir| dir.is_dir());
        if let Some(dir) = resources {
            command.arg("--resources").arg(dir);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // Pas de fenêtre de console à côté du jeu.
            command.creation_flags(0x0800_0000);
        }
        let mut child = command
            .spawn()
            .map_err(|e| format!("Impossible de lancer « {} » : {e}", program.display()))?;
        let mut server = LocalServer {
            leash: child.stdin.take(),
            child,
            port,
        };
        let host = if settings.bind.is_unspecified() {
            [127, 0, 0, 1].into()
        } else {
            settings.bind
        };
        let ready = knock(SocketAddr::new(host, port), START, || server.running());
        if ready {
            return Ok(server);
        }
        if server.running() {
            // Jamais prêt : il ne sert à personne.
            server.kill();
            return Err(format!(
                "Le serveur ne répond pas après {} s. Journal : {}",
                START.as_secs(),
                log.display()
            ));
        }
        Err(format!("Le serveur s'est arrêté : {}", last_words(&log)))
    }
}

/// Lance le serveur de la configuration `config` et attend qu'il réponde. `user` : dossier du
/// joueur, où vont le journal et les sauvegardes.
///
/// # Errors
/// Voir [`Hosting::start`].
pub fn start_server(program: &Path, config: &Path, user: &Path) -> Result<LocalServer, String> {
    Hosting::new(program, config, user).start()
}

/// Configuration `.seserver` du jeu : celle livrée avec `program`, sinon celle du projet.
fn server_config(game: &GameSource, program: &Path) -> Result<PathBuf, String> {
    let settings = game.project.multiplayer.as_ref().ok_or_else(|| {
        format!(
            "« {} » n'a pas de partie en ligne : section [multiplayer] absente de son .seproj.",
            game.project.name
        )
    })?;
    let beside = program
        .parent()
        .map(|dir| dir.join("assets").join(&settings.server));
    beside
        .into_iter()
        .chain([game.assets.join(&settings.server)])
        .find(|path| path.is_file())
        .map(|path| std::path::absolute(&path).unwrap_or(path))
        .ok_or_else(|| {
            format!(
                "Impossible d'héberger : configuration « {} » introuvable.",
                settings.server
            )
        })
}

/// Façon de jouer demandée.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ask {
    /// Héberger ; `true` : et inviter tout de suite.
    Host(bool),
    /// Rejoindre une adresse, ou un code tapé à sa place.
    Address,
    /// Rejoindre avec un code (phase 215).
    Code,
    /// Rejoindre le serveur du projet, quelle que soit l'adresse retenue d'une autre fois.
    Server,
}

/// Ce que le joueur demande.
#[derive(Debug, Clone)]
struct Request {
    ask: Ask,
    code: String,
    name: String,
    address: String,
    game: GameSource,
    project: Option<PathBuf>,
}

/// Partie prête à être jouée.
#[derive(Debug)]
pub struct Ready {
    /// Options du client en ligne.
    pub args: Vec<String>,
    /// Serveur hébergé par ce joueur.
    pub server: Option<LocalServer>,
}

impl Ready {
    /// Ouvre la partie dans une nouvelle fenêtre, qui tient désormais la laisse du serveur.
    /// `window` : options de placement ([`crate::net_game::window_args`]).
    ///
    /// # Errors
    /// Programme impossible à relancer.
    pub fn open_window(mut self, window: Vec<String>) -> Result<Child> {
        let leash = self.server.as_mut().and_then(LocalServer::take_leash);
        let exe = std::env::current_exe()?;
        Command::new(&exe)
            .args(&self.args)
            .args(window)
            .stdin(leash.map_or_else(Stdio::null, Stdio::from))
            .spawn()
            .with_context(|| format!("ouverture de « {} »", exe.display()))
    }
}

/// Remplace la valeur de l'option `flag`, ou l'ajoute.
fn set_arg(args: &mut Vec<String>, flag: &str, value: String) {
    match args.iter().position(|a| a == flag) {
        Some(at) if at + 1 < args.len() => args[at + 1] = value,
        _ => args.extend([flag.to_owned(), value]),
    }
}

/// Le jeu a-t-il un serveur à lui, ailleurs que sur l'ordinateur du joueur ?
#[must_use]
pub fn has_server(address: &str) -> bool {
    !address.starts_with("127.") && !address.starts_with("localhost")
}

fn prepare(request: &Request, say: &dyn Fn(String)) -> Result<Ready, String> {
    let name = check_name(&request.name)?;
    let readable = |e: anyhow::Error| format!("Partie en ligne impossible : {e:#}");
    let mut args = crate::net_game::online_args(Some(&request.game), request.project.as_deref())
        .map_err(readable)?;
    let default = args
        .iter()
        .position(|a| a == "--connect")
        .and_then(|at| args.get(at + 1).cloned())
        .unwrap_or_default();
    if let Some(name) = name {
        set_arg(&mut args, "--name", name);
    }
    // Le champ du code accepte aussi une adresse ; vide, il mène au serveur du jeu s'il en a un.
    let server = has_server(&default);
    let typed = request.code.trim();
    if request.ask == Ask::Code && typed.is_empty() && !server {
        return Err("Taper le code reçu de votre ami, six lettres ou chiffres.".to_owned());
    }
    let addressed = typed.is_empty() || (typed.contains(['.', ':']) && !typed.contains("//"));
    let request = &Request {
        ask: match request.ask {
            Ask::Code if addressed => Ask::Address,
            Ask::Server => Ask::Address,
            ask => ask,
        },
        address: match request.ask {
            Ask::Code => typed.to_owned(),
            Ask::Server => String::new(),
            _ => request.address.clone(),
        },
        ..request.clone()
    };
    let by_code = match request.ask {
        Ask::Code => Some(&request.code),
        Ask::Address => Some(&request.address).filter(|a| se_invite::InviteCode::looks_like(a)),
        Ask::Host(_) | Ask::Server => None,
    };
    if let Some(typed) = by_code {
        say("Recherche de la partie…".to_owned());
        let setup = crate::friends::FriendsSetup {
            game: Some(request.game.clone()),
            name: request.name.trim().to_owned(),
            user_dir: crate::friends::user_dir(Some(&request.game)),
            server: None,
            hide_address: false,
        };
        let invitation = setup.check(typed).map_err(|e| e.to_string())?;
        // L'adresse sera celle que tient l'invitation, sur cet ordinateur.
        set_arg(&mut args, "--connect", "127.0.0.1:1".to_owned());
        set_arg(&mut args, "--invite", invitation.link(None));
        return Ok(Ready { args, server: None });
    }
    if request.ask == Ask::Address {
        let address = full_address(&request.address, &default)?;
        say(format!("Recherche de la partie à {address}…"));
        set_arg(&mut args, "--connect", reach(&address)?.to_string());
        return Ok(Ready { args, server: None });
    }
    if crate::warmup::like_a_phone() {
        return Err(
            "Un téléphone ne peut pas héberger : lancer la partie sur un ordinateur, puis la \
             rejoindre d'ici."
                .to_owned(),
        );
    }
    let user = se_platform::paths::user_data_dir(&request.game.project.executable_name());
    let hosting = Hosting::of(&request.game, None, &user)?;
    say("Lancement du serveur…".to_owned());
    let server = hosting.start()?;
    set_arg(&mut args, "--connect", format!("127.0.0.1:{}", server.port));
    args.push("--hosted".to_owned());
    if request.ask == Ask::Host(true) {
        args.push("--open-invite".to_owned());
    }
    Ok(Ready {
        args,
        server: Some(server),
    })
}

enum Step {
    Status(String),
    Done(Box<Result<Ready, String>>),
}

/// Demande en cours, au plus une à la fois.
#[derive(Default)]
pub struct OnlineMenu {
    job: Option<Receiver<Step>>,
}

impl OnlineMenu {
    /// Écrit au menu l'adresse à donner aux amis, si le jeu se joue en ligne.
    pub fn show_address(world: &mut World, game: Option<&GameSource>) {
        let port = game
            .and_then(|g| Some((g, g.project.multiplayer.as_ref()?)))
            .and_then(|(g, m)| ServerConfig::load(g.assets.join(&m.server)).ok())
            .filter(|c| !c.bind.is_loopback())
            .map(|c| c.port);
        if let Some(port) = port {
            show_lan(world, port);
        }
    }

    /// Suit les actions `host`, `invite` (héberger et inviter), `online`, `join` (code) et `server`
    /// (serveur du jeu). Rend la partie quand elle est prête ; un échec s'écrit dans l'écran (`online.status`) et le menu reste ouvert.
    pub fn frame(
        &mut self,
        world: &mut World,
        events: &[se_ui::FlowEvent],
        game: Option<&GameSource>,
        project: Option<&Path>,
    ) -> Option<Ready> {
        let asked = events.iter().find_map(|e| match e {
            se_ui::FlowEvent::Action { action, .. } => match action.as_str() {
                "host" => Some(Ask::Host(false)),
                "invite" => Some(Ask::Host(true)),
                "online" => Some(Ask::Address),
                "server" => Some(Ask::Server),
                "join" => Some(Ask::Code),
                _ => None,
            },
            _ => None,
        });
        if let Some(ask) = asked
            && self.job.is_none()
        {
            self.start(world, ask, game, project);
        }
        let job = self.job.as_ref()?;
        let done = loop {
            match job.try_recv() {
                Ok(Step::Status(line)) => status(world, &line),
                Ok(Step::Done(result)) => break *result,
                Err(TryRecvError::Empty) => return None,
                Err(TryRecvError::Disconnected) => {
                    break Err("Recherche de la partie interrompue.".to_owned());
                }
            }
        };
        self.job = None;
        match done {
            Ok(ready) => {
                status(world, "Ouverture de la partie…");
                Some(ready)
            }
            Err(e) => {
                status(world, &e);
                None
            }
        }
    }

    fn start(
        &mut self,
        world: &mut World,
        ask: Ask,
        game: Option<&GameSource>,
        project: Option<&Path>,
    ) {
        let Some(game) = game else {
            status(
                world,
                "Partie en ligne : lancer le jeu avec --project ou le jeu compilé.",
            );
            return;
        };
        // Un jeu publié n'a pas de réseau dans sa page (phase 214).
        if cfg!(target_arch = "wasm32") {
            let line = "Dans une page, ce jeu se joue seul. La partie en ligne est dans la version à télécharger.";
            status(world, line);
            return;
        }
        let request = Request {
            ask,
            code: text(world, CODE_KEY),
            name: text(world, NAME_KEY),
            address: text(world, ADDRESS_KEY),
            game: game.clone(),
            project: project.map(Path::to_path_buf),
        };
        let (send, job): (Sender<Step>, _) = channel();
        let work = move || {
            let say = |line| drop(send.send(Step::Status(line)));
            let result = prepare(&request, &say);
            // Menu fermé entre-temps : la partie rendue par l'échec lâche la laisse du serveur.
            drop(send.send(Step::Done(Box::new(result))));
        };
        match std::thread::Builder::new()
            .name("en ligne".into())
            .spawn(work)
        {
            Ok(_) => self.job = Some(job),
            Err(e) => status(world, &format!("Partie en ligne impossible : {e}")),
        }
    }
}

/// Écrit `line` dans l'écran et dans la console.
pub fn status(world: &mut World, line: &str) {
    println!("partie en ligne : {line}");
    remember(world, STATUS_KEY, line);
}

/// Écrit l'adresse locale de cet ordinateur dans les écrans.
pub fn show_lan(world: &mut World, port: u16) {
    if let Some(address) = se_net::lan_address(port) {
        remember(world, LAN_KEY, &address.to_string());
    }
}

/// Rouvre le jeu en solo sur son menu, à la place de la fenêtre en ligne.
///
/// # Errors
/// Programme impossible à relancer.
pub fn reopen_menu(project: Option<&Path>, window: Vec<String>) -> Result<()> {
    let mut args = Vec::new();
    if let Some(project) = project {
        args.extend([
            "--project".to_owned(),
            project.to_string_lossy().into_owned(),
        ]);
    }
    args.extend(window.into_iter().map(|a| match a.as_str() {
        "--size" => "--window-size".to_owned(),
        _ => a,
    }));
    let exe = std::env::current_exe()?;
    if args.is_empty() && crate::game::GameSource::pak_next_to_exe().is_none() {
        bail!("menu du jeu introuvable : ni projet, ni jeu compilé");
    }
    Command::new(&exe)
        .args(args)
        // Jamais l'entrée de cette fenêtre : elle tient peut-être la laisse du serveur.
        .stdin(Stdio::null())
        .spawn()
        .with_context(|| format!("ouverture de « {} »", exe.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_addresses_are_completed_or_refused() {
        let full = |typed: &str| full_address(typed, "jeu.exemple.fr:5123");
        assert_eq!(full("").unwrap(), "jeu.exemple.fr:5123");
        assert_eq!(full(" 192.168.1.20 ").unwrap(), "192.168.1.20:5123");
        assert_eq!(full("192.168.1.20:6000").unwrap(), "192.168.1.20:6000");
        assert_eq!(full("::1").unwrap(), "[::1]:5123");
        assert_eq!(full("[::1]:7").unwrap(), "[::1]:7");
        for bad in [
            "a b",
            "1.2.3.4:",
            "1.2.3.4:99999",
            ":5000",
            "x:0",
            "--headless",
            "http://a",
        ] {
            let e = full(bad).unwrap_err();
            assert!(e.contains("invalide") && e.contains(bad), "{e}");
        }
    }

    #[test]
    fn typed_names_are_checked() {
        assert_eq!(check_name("  ").unwrap(), None);
        assert_eq!(check_name(" Léa ").unwrap().as_deref(), Some("Léa"));
        assert_eq!(
            check_name("--headless").unwrap().as_deref(),
            Some("headless")
        );
        assert!(check_name(&"a".repeat(33)).unwrap_err().contains("32"));
        assert!(check_name("***").is_err());
    }

    #[test]
    fn nobody_answers() {
        // Port réservé puis libéré : personne n'y écoute.
        let port = UdpSocket::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let address = SocketAddr::from(([127, 0, 0, 1], port));
        assert!(!knock(address, Duration::from_millis(300), || true));
    }

    #[test]
    fn options_are_replaced_not_repeated() {
        let mut args = vec!["--name".to_owned(), "Visiteur".to_owned()];
        set_arg(&mut args, "--name", "Léa".to_owned());
        set_arg(&mut args, "--connect", "a:1".to_owned());
        assert_eq!(args, ["--name", "Léa", "--connect", "a:1"]);
    }
}
