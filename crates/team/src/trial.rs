//! Serveurs de test d'une équipe (phase 224) : lancer le jeu d'un projet, le suivre, l'arrêter.
//!
//! Le jeu tourne à part, sur une copie des fichiers : il ne voit ni les comptes ni les projets,
//! et ce qu'il enregistre disparaît avec lui. Ses limites sont tenues par `trial_run`, et par
//! systemd quand l'installeur a posé le service `simpleengine-equipe-essai@`.

use std::collections::{BTreeMap, VecDeque};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::TeamError;
use crate::config::TeamConfig;
use crate::repo::{TrialSource, object_path};
use crate::roles::Permission;
use crate::share::{Files, engine_series};
use crate::team::{Caller, Team};
use crate::trial_run::{Order, RESTART, Report, STOP, run};

/// Prise du service système qui isole les serveurs de test ; absente, ils tournent sous
/// l'utilisateur du serveur d'équipe.
const SOCKET_ENV: &str = "SE_TEAM_ESSAIS";
/// Lignes de journal gardées par serveur.
const LOG_LINES: usize = 400;
/// Serveurs arrêtés dont on garde le motif et le journal, par projet.
const KEEP_OVER: usize = 5;
/// Taille d'un projet copié pour un essai.
const MAX_COPY: u64 = 20 << 30;
/// Minutes sans joueur avant l'arrêt du jeu d'une démo : il repart au prochain clic.
const DEMO_IDLE: u64 = 15;
/// Secondes avant de relancer le jeu d'une démo qui vient de tomber.
const DEMO_REST: u64 = 20;

type Res<T> = Result<T, TeamError>;

fn invalid<T>(m: impl Into<String>) -> Res<T> {
    Err(TeamError::Invalid(m.into()))
}

/// Limites des serveurs de test d'un projet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TestLimits {
    /// Serveurs en même temps ; 0 : aucun.
    pub servers: usize,
    /// Mémoire de chacun.
    pub memory_mb: u64,
    /// Joueurs de chacun.
    pub players: usize,
    /// Minutes sans joueur avant l'arrêt.
    pub idle_minutes: u64,
}

impl Default for TestLimits {
    fn default() -> Self {
        Self {
            servers: 2,
            memory_mb: 1024,
            players: 16,
            idle_minutes: 120,
        }
    }
}

impl TestLimits {
    pub(crate) fn check(self) -> Res<()> {
        let within = [
            ("serveurs en même temps", self.servers as u64, 0, 50),
            ("mémoire (Mo)", self.memory_mb, 256, 65_536),
            ("joueurs", self.players as u64, 1, 1000),
            ("minutes sans joueur", self.idle_minutes, 5, 10_080),
        ];
        for (what, n, low, high) in within {
            if !(low..=high).contains(&n) {
                return invalid(format!(
                    "serveurs de test, {what} : de {low} à {high}, pas {n}"
                ));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Phase {
    /// Fichiers copiés, jeu lancé, pas encore d'entrée possible.
    Starting,
    /// Un joueur peut entrer.
    Open,
    /// Arrêt demandé.
    Stopping,
    /// Arrêté ; le motif est gardé.
    Over,
}

/// Ce que le serveur de jeu écrit quand [`Trials::open`] le teste : quelqu'un qui lit le journal
/// croirait à un intrus.
const PROBE_LINES: [&str; 2] = ["refus du client ", "- connexion sans handshake "];

struct Trial {
    project: String,
    /// Démo dont c'est le jeu ; ses joueurs entrent par la page, sans mot de passe.
    demo: Option<u64>,
    version: u64,
    label: Option<String>,
    by: String,
    ai: bool,
    port: u16,
    password: String,
    limits: TestLimits,
    phase: Phase,
    why: String,
    asked: Instant,
    /// Secondes entre la demande et l'entrée possible.
    opened_in: Option<f64>,
    started: u64,
    players: usize,
    memory_mb: u64,
    /// Dernière fois que quelqu'un y jouait, ou début.
    used: u64,
    log: VecDeque<String>,
    /// Lignes que notre propre essai d'entrée va laisser dans le journal.
    probing: [bool; 2],
    commands: Option<Box<dyn Write + Send>>,
    /// Quand il s'est arrêté.
    ended: u64,
    /// La fin est écrite dans le journal du projet.
    noted: bool,
}

/// Ce qui change d'un serveur de test à l'autre.
struct Launch {
    demo: Option<u64>,
    by: String,
    ai: bool,
    limits: TestLimits,
}

impl Trial {
    fn log(&mut self, line: String) {
        for (mine, start) in self.probing.iter_mut().zip(PROBE_LINES) {
            if *mine && line.starts_with(start) {
                *mine = false;
                return;
            }
        }
        if self.log.len() >= LOG_LINES {
            self.log.pop_front();
        }
        self.log.push_back(line);
    }

    fn send(&mut self, command: &str) {
        if let Some(to) = &mut self.commands {
            // Un serveur déjà tombé le dira lui-même.
            let _ = writeln!(to, "{command}").and_then(|()| to.flush());
        }
    }

    fn stop(&mut self, why: String) {
        if matches!(self.phase, Phase::Starting | Phase::Open) {
            self.phase = Phase::Stopping;
            self.why = why;
            self.send(STOP);
        }
    }

    fn end(&mut self, why: String) {
        if self.phase != Phase::Over {
            // Un arrêt demandé garde son motif.
            if self.phase != Phase::Stopping {
                self.why = why;
            }
            self.phase = Phase::Over;
            self.players = 0;
            self.memory_mb = 0;
            self.commands = None;
        }
    }
}

/// Où et comment les serveurs de test tournent.
#[derive(Debug, Clone, Default)]
struct Setup {
    ports: Vec<u16>,
    host: String,
    socket: Option<PathBuf>,
    program: PathBuf,
}

impl Setup {
    fn check(&self) -> Res<()> {
        if self.socket.is_none() && !self.program.is_file() {
            return invalid(format!(
                "serveur de jeu « {} » introuvable : réinstaller le serveur d'équipe avec la \
                 commande d'installation",
                self.program.display()
            ));
        }
        Ok(())
    }
}

#[derive(Default)]
struct Board {
    next: u64,
    setup: Setup,
    all: BTreeMap<u64, Trial>,
}

/// Tous les serveurs de test. Rien n'est écrit sur le disque : ils finissent avec le serveur
/// d'équipe.
#[derive(Default, Clone)]
pub(crate) struct Trials(Arc<Mutex<Board>>);

impl Trials {
    fn board(&self) -> MutexGuard<'_, Board> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Règle les ports, l'adresse et le programme.
    pub(crate) fn configure(&self, config: &TeamConfig) {
        let (low, high) = config.trial_ports;
        self.board().setup = Setup {
            ports: (low..=high).filter(|p| *p != 0).collect(),
            host: if config.address.is_empty() {
                "127.0.0.1".to_owned()
            } else {
                config.address.clone()
            },
            socket: std::env::var_os(SOCKET_ENV).map(PathBuf::from),
            program: config.game_server.clone().unwrap_or_else(game_server),
        };
    }

    /// Arrête tout et attend un peu que chaque jeu ait fini.
    pub(crate) fn close(&self) {
        for t in self.board().all.values_mut() {
            t.stop("serveur d'équipe arrêté".to_owned());
        }
        let asked = Instant::now();
        while asked.elapsed() < Duration::from_secs(10)
            && self.board().all.values().any(|t| t.phase != Phase::Over)
        {
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Arrête les serveurs d'un projet supprimé.
    pub(crate) fn close_project(&self, id: &str) {
        for t in self.board().all.values_mut().filter(|t| t.project == id) {
            t.stop("projet supprimé".to_owned());
        }
    }

    /// Arrête le jeu d'une démo.
    pub(crate) fn close_demo(&self, project: &str, demo: u64, why: &str) {
        for t in self.board().all.values_mut() {
            if t.project == project && t.demo == Some(demo) {
                t.stop(why.to_owned());
            }
        }
    }

    /// Arrête les jeux des démos, d'un projet ou de tous.
    pub(crate) fn close_demos(&self, project: Option<&str>) {
        for t in self.board().all.values_mut() {
            if t.demo.is_some() && project.is_none_or(|p| p == t.project) {
                t.stop("sauvegarde restaurée".to_owned());
            }
        }
    }

    /// Port du jeu d'une démo, si on peut y entrer.
    pub(crate) fn demo_port(&self, project: &str, demo: u64) -> Option<u16> {
        self.board()
            .all
            .values()
            .find(|t| t.project == project && t.demo == Some(demo) && t.phase == Phase::Open)
            .map(|t| t.port)
    }

    /// Serveur d'une démo, vu par l'équipe ; `null` s'il ne tourne pas.
    pub(crate) fn of_demo(&self, project: &str, demo: u64) -> Value {
        let board = self.board();
        let mine = |t: &&Trial| t.project == project && t.demo == Some(demo);
        let live = board.all.values().filter(mine);
        live.filter(|t| t.phase != Phase::Over)
            .map(|t| json!({ "phase": t.phase, "players": t.players, "places": t.limits.players }))
            .next()
            .unwrap_or_default()
    }

    fn with(&self, id: u64, f: impl FnOnce(&mut Trial)) {
        if let Some(t) = self.board().all.get_mut(&id) {
            f(t);
        }
    }

    /// Suit un serveur de test, de la copie des fichiers à son arrêt.
    fn drive(&self, id: u64, order: &Order, sources: &[PathBuf]) {
        let why = self
            .follow(id, order, sources)
            .unwrap_or_else(|e| format!("lancement impossible : {e}"));
        self.with(id, |t| t.end(why));
    }

    fn follow(&self, id: u64, order: &Order, sources: &[PathBuf]) -> std::io::Result<String> {
        let setup = self.board().setup.clone();
        let (reports, mut commands) = connect(&setup)?;
        let mut line = serde_json::to_vec(order)?;
        line.push(b'\n');
        let sent = commands.write_all(&line).and_then(|()| {
            for path in sources {
                std::io::copy(&mut std::fs::File::open(path)?, &mut commands)?;
            }
            commands.flush()
        });
        // Un envoi coupé s'explique par la réponse, si elle existe.
        self.with(id, |t| {
            t.commands = Some(commands);
            if t.phase == Phase::Stopping {
                t.send(STOP);
            }
        });
        let port = order.port;
        for line in BufReader::new(reports).lines() {
            match serde_json::from_str(&line?)? {
                Report::Log { line } => self.with(id, |t| t.log(line)),
                Report::Ready => {
                    self.with(id, |t| t.probing = [true; 2]);
                    self.open(id, port);
                }
                Report::Beat { players, memory_mb } => self.with(id, |t| {
                    t.players = players;
                    t.memory_mb = memory_mb;
                }),
                Report::Restarting => self.with(id, |t| {
                    t.log("— redémarrage —".to_owned());
                    t.players = 0;
                }),
                Report::Over { why } => return Ok(why),
            }
        }
        Ok(match sent {
            Err(e) => format!("lancement impossible : {e}"),
            Ok(()) => "serveur de test interrompu".to_owned(),
        })
    }

    /// Vérifie qu'un joueur peut entrer (il est refusé, faute de mot de passe : le jeu répond).
    fn open(&self, id: u64, port: u16) {
        let here = std::net::SocketAddr::from(([127, 0, 0, 1], port));
        let checked = se_deploy::probe::probe_server(here, Duration::from_secs(10));
        self.with(id, |t| {
            if t.phase != Phase::Starting {
                return;
            }
            match checked {
                Ok(_) => {
                    t.phase = Phase::Open;
                    t.opened_in = Some(
                        t.opened_in
                            .unwrap_or_else(|| t.asked.elapsed().as_secs_f64()),
                    );
                }
                Err(e) => t.stop(format!(
                    "le jeu démarre mais aucun joueur ne peut entrer : {e}"
                )),
            }
        });
    }
}

/// Serveur de jeu livré à côté du serveur d'équipe.
fn game_server() -> PathBuf {
    let name = format!("server{}", std::env::consts::EXE_SUFFIX);
    std::env::current_exe()
        .ok()
        .and_then(|p| Some(p.parent()?.join(&name)))
        .unwrap_or_else(|| PathBuf::from(name))
}

type Lines = Box<dyn Read + Send>;
type Commands = Box<dyn Write + Send>;

/// Ouvre un dialogue avec un serveur de test neuf : dans un service isolé, ou dans un fil.
fn connect(setup: &Setup) -> std::io::Result<(Lines, Commands)> {
    #[cfg(unix)]
    if let Some(socket) = &setup.socket {
        let stream = std::os::unix::net::UnixStream::connect(socket)?;
        return Ok((Box::new(stream.try_clone()?), Box::new(stream)));
    }
    let (input, commands) = std::io::pipe()?;
    let (reports, output) = std::io::pipe()?;
    let program = setup.program.clone();
    std::thread::Builder::new()
        .name("se-essai".into())
        .spawn(move || run(input, output, &program, &std::env::temp_dir()))?;
    Ok((Box::new(reports), Box::new(commands)))
}

/// `se_team essai` : lancé par systemd, qui branche le dialogue sur l'entrée et la sortie.
pub fn serve_trial() {
    run(
        std::io::stdin(),
        std::io::stdout(),
        &game_server(),
        &std::env::temp_dir(),
    );
}

/// Serveur en ligne d'un projet, d'après son `.seproj`.
#[derive(Deserialize)]
pub(crate) struct Seproj {
    #[serde(default = "assets")]
    pub assets: String,
    #[serde(default)]
    pub start_scene: String,
    pub multiplayer: Option<Online>,
}

#[derive(Deserialize)]
pub(crate) struct Online {
    pub server: String,
}

fn assets() -> String {
    "assets".to_owned()
}

impl Team {
    /// Serveurs de test d'un projet : ceux qui tournent, puis les derniers arrêtés.
    ///
    /// # Errors
    /// Projet non partagé avec ce compte, ou sans le droit d'y jouer.
    pub fn trials(&self, who: &Caller, id: &str) -> Res<Value> {
        let role = self.require(who, id, Permission::Play)?;
        let manage = role.permissions.contains(&Permission::TestServer);
        let limits = self.test_limits(id);
        let board = self.trials.board();
        let mut list: Vec<Value> = board
            .all
            .iter()
            .filter(|(_, t)| t.project == id)
            .map(|(n, t)| shown(*n, t, &board.setup))
            .collect();
        list.reverse();
        list.sort_by_key(|t| t["phase"] == "over");
        Ok(json!({
            "servers": list, "can_manage": manage, "limits": limits,
            "ready": board.setup.socket.is_some() || board.setup.program.is_file(),
            "isolated": board.setup.socket.is_some(),
        }))
    }

    /// Un serveur de test et son journal.
    ///
    /// # Errors
    /// Droits manquants, serveur inconnu.
    pub fn trial(&self, who: &Caller, id: &str, n: u64) -> Res<Value> {
        self.require(who, id, Permission::TestServer)?;
        let board = self.trials.board();
        let t = find(&board, id, n)?;
        let mut v = shown(n, t, &board.setup);
        v["log"] = json!(t.log);
        Ok(v)
    }

    /// Lance le jeu du projet, dans son état actuel ou à la version `version`. Rend le numéro du
    /// serveur, qui finit de démarrer tout seul.
    ///
    /// # Errors
    /// Droits manquants, jeu sans partie en ligne, limite atteinte.
    pub fn start_trial(&self, who: &Caller, id: &str, version: Option<u64>) -> Res<u64> {
        self.require(who, id, Permission::TestServer)?;
        let source = self.trial_source(id, version)?;
        let what = source.what();
        let launch = Launch {
            demo: None,
            by: self.name_of(who),
            ai: who.ai,
            limits: self.test_limits(id),
        };
        let n = self.launch(id, source, launch)?;
        self.note(
            Some(who),
            Some(id),
            format!("serveur de test {n} lancé, {what}"),
        );
        Ok(n)
    }

    /// Le serveur d'équipe sait-il lancer cette version ?
    pub(crate) fn check_trial_engine(&self, source: &TrialSource) -> Res<()> {
        let mine = env!("CARGO_PKG_VERSION");
        if !source.engine.is_empty() && engine_series(&source.engine) != engine_series(mine) {
            return invalid(format!(
                "ce projet utilise SimpleEngine {} et le serveur d'équipe est en {mine} : mettre \
                 le serveur d'équipe à jour, dans la page « Serveur » du panneau",
                source.engine
            ));
        }
        Ok(())
    }

    /// Le projet a-t-il le droit d'avoir des serveurs, et la machine de quoi en lancer ?
    pub(crate) fn check_demo_servers(&self, id: &str) -> Res<()> {
        if self.test_limits(id).servers == 0 {
            return invalid(
                "ce projet n'a droit à aucun serveur de test, et une démo en a besoin : un \
                 administrateur change ses limites dans la page « Serveurs de test »",
            );
        }
        self.trials.board().setup.check()
    }

    /// Lance le jeu d'une démo s'il ne tourne pas ; rend où il en est.
    pub(crate) fn run_demo(&self, id: &str, demo: u64, title: &str, game: u64) -> Res<Value> {
        // Dix testeurs qui cliquent ensemble ne lancent qu'un serveur.
        let _one = self
            .demo_start
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let now = self.now();
        let last = {
            let board = self.trials.board();
            let mine = |t: &&Trial| t.project == id && t.demo == Some(demo);
            board
                .all
                .values()
                .rfind(mine)
                .map(|t| (t.phase, t.ended, t.players >= t.limits.players))
        };
        match last {
            Some((Phase::Open, _, true)) => return Ok(json!({ "phase": "full" })),
            Some((phase @ (Phase::Open | Phase::Starting), ..)) => {
                return Ok(json!({ "phase": phase }));
            }
            Some((Phase::Over, ended, _)) if ended + DEMO_REST > now => {
                return Ok(json!({ "phase": "down", "seconds": ended + DEMO_REST - now }));
            }
            Some((Phase::Stopping, ..)) => return Ok(json!({ "phase": "starting" })),
            _ => {}
        }
        self.check_demo_servers(id)?;
        let source = self.trial_source(id, Some(game))?;
        let limits = self.test_limits(id);
        let launch = Launch {
            demo: Some(demo),
            by: format!("Démo « {title} »"),
            ai: false,
            limits: TestLimits {
                idle_minutes: limits.idle_minutes.min(DEMO_IDLE),
                ..limits
            },
        };
        self.launch(id, source, launch)?;
        Ok(json!({ "phase": "starting" }))
    }

    fn launch(&self, id: &str, source: TrialSource, launch: Launch) -> Res<u64> {
        self.check_trial_engine(&source)?;
        let config = self.online_config(&source.files)?;
        let size: u64 = source.files.values().map(|f| f.size).sum();
        if size > MAX_COPY {
            return invalid(format!(
                "projet de {} Go : {} Go au plus pour un serveur de test",
                size >> 30,
                MAX_COPY >> 30
            ));
        }
        let limits = launch.limits;
        let now = self.now();
        let password = if launch.demo.is_some() {
            String::new()
        } else {
            crate::secret::random_code(2)?
        };
        let mut board = self.trials.board();
        let board = &mut *board;
        board.setup.check()?;
        let busy = |t: &&Trial| t.phase != Phase::Over;
        // Les démos ont leur propre limite, le nombre de démos ouvertes.
        let test = |t: &&Trial| t.project == id && t.demo.is_none();
        let mine = board.all.values().filter(test).filter(busy);
        if launch.demo.is_none() && mine.count() >= limits.servers {
            return Err(TeamError::Conflict(format!(
                "limite atteinte : {} serveur(s) de test à la fois pour ce projet ; en arrêter un \
                 d'abord",
                limits.servers
            )));
        }
        let taken: Vec<u16> = board.all.values().filter(busy).map(|t| t.port).collect();
        // Une démo parle aussi en TCP, sur le même numéro.
        let tcp = |p: u16| std::net::TcpListener::bind(("127.0.0.1", p)).is_ok();
        let free = |p: &&u16| {
            !taken.contains(p)
                && std::net::UdpSocket::bind(("0.0.0.0", **p)).is_ok()
                && (launch.demo.is_none() || tcp(**p))
        };
        let Some(port) = board.setup.ports.iter().find(free).copied() else {
            return Err(TeamError::Conflict(format!(
                "les {} ports des serveurs de test sont tous pris : en arrêter un, ou élargir \
                 `trial_ports` dans equipe.toml",
                board.setup.ports.len()
            )));
        };
        board.next += 1;
        let n = board.next;
        let (files, sources) = source
            .files
            .iter()
            .map(|(path, f)| ((path.clone(), f.size), object_path(&self.root, &f.hash)))
            .unzip();
        let order = Order {
            port,
            password: password.clone(),
            web: launch.demo.is_some(),
            players: limits.players,
            memory_mb: limits.memory_mb,
            config,
            files,
        };
        let sources: Vec<PathBuf> = sources;
        let trials = self.trials.clone();
        std::thread::Builder::new()
            .name("se-suivi-essai".into())
            .spawn(move || trials.drive(n, &order, &sources))
            .map_err(|e| TeamError::Network(e.to_string()))?;
        board.all.insert(
            n,
            Trial {
                project: id.to_owned(),
                demo: launch.demo,
                version: source.version,
                label: source.label,
                by: launch.by,
                ai: launch.ai,
                port,
                password,
                limits,
                phase: Phase::Starting,
                why: String::new(),
                asked: Instant::now(),
                opened_in: None,
                started: now,
                players: 0,
                memory_mb: 0,
                used: now,
                log: VecDeque::new(),
                probing: [false; 2],
                commands: None,
                ended: 0,
                noted: false,
            },
        );
        Ok(n)
    }

    /// Redémarre un serveur de test : mêmes fichiers, même monde.
    ///
    /// # Errors
    /// Droits manquants, serveur inconnu ou arrêté.
    pub fn restart_trial(&self, who: &Caller, id: &str, n: u64) -> Res<()> {
        self.require(who, id, Permission::TestServer)?;
        {
            let now = self.now();
            let mut board = self.trials.board();
            find(&board, id, n)?;
            if let Some(t) = board.all.get_mut(&n) {
                if t.phase != Phase::Open {
                    return Err(TeamError::Conflict(format!(
                        "serveur de test {n} : seul un serveur ouvert se redémarre ; en lancer un \
                         nouveau"
                    )));
                }
                t.phase = Phase::Starting;
                t.used = now;
                t.send(RESTART);
            }
        }
        self.note(
            Some(who),
            Some(id),
            format!("serveur de test {n} redémarré"),
        );
        Ok(())
    }

    /// Arrête un serveur de test.
    ///
    /// # Errors
    /// Droits manquants, serveur inconnu.
    pub fn stop_trial(&self, who: &Caller, id: &str, n: u64) -> Res<()> {
        self.require(who, id, Permission::TestServer)?;
        let name = self.name_of(who);
        let mut board = self.trials.board();
        find(&board, id, n)?;
        if let Some(t) = board.all.get_mut(&n) {
            t.stop(format!("arrêté par {name}"));
        }
        Ok(())
    }

    /// À appeler chaque seconde : arrête les serveurs vides, note ceux qui ont fini.
    pub(crate) fn trial_tick(&self) {
        let now = self.now();
        let mut ended = Vec::new();
        {
            let mut board = self.trials.board();
            for (n, t) in &mut board.all {
                if t.players > 0 {
                    t.used = now;
                }
                let minutes = t.limits.idle_minutes;
                if t.phase == Phase::Open && t.used + minutes * 60 <= now {
                    t.stop(format!("arrêté tout seul après {}", spell(minutes)));
                }
                if t.phase == Phase::Over && !t.noted {
                    t.noted = true;
                    t.ended = now;
                    ended.push((*n, t.project.clone(), t.why.clone()));
                }
            }
            for (_, project, _) in &ended {
                let over: Vec<u64> = board
                    .all
                    .iter()
                    .filter(|(_, t)| &t.project == project && t.phase == Phase::Over)
                    .map(|(n, _)| *n)
                    .collect();
                for n in &over[..over.len().saturating_sub(KEEP_OVER)] {
                    board.all.remove(n);
                }
            }
        }
        for (n, project, why) in ended {
            self.note(None, Some(&project), format!("serveur de test {n} : {why}"));
        }
    }

    fn test_limits(&self, id: &str) -> TestLimits {
        let inner = self.lock();
        inner
            .data
            .projects
            .get(id)
            .map_or_else(TestLimits::default, |p| p.tests)
    }

    /// `.seproj` d'une version : son nom et son contenu.
    pub(crate) fn seproj(&self, files: &Files) -> Res<(String, Seproj)> {
        let (path, f) = files
            .iter()
            .find(|(p, _)| p.ends_with(".seproj") && !p.contains('/'))
            .ok_or_else(|| {
                TeamError::Invalid(
                    "aucun fichier .seproj à la racine du projet : envoyer le projet depuis \
                     l'éditeur d'abord"
                        .to_owned(),
                )
            })?;
        let object = object_path(&self.root, &f.hash);
        let text = std::fs::read_to_string(&object).map_err(|e| TeamError::file(&object, e))?;
        let project = toml::from_str(&text)
            .map_err(|e| TeamError::Invalid(format!("« {path} » illisible : {e}")))?;
        Ok((path.clone(), project))
    }

    /// `.seserver` du jeu, relatif au projet.
    pub(crate) fn online_config(&self, files: &Files) -> Res<String> {
        let (_, project) = self.seproj(files)?;
        let Some(online) = project.multiplayer else {
            return invalid(
                "ce jeu se joue seul, il n'a pas de serveur à lancer ; dans l'éditeur, « Rendre \
                 jouable à plusieurs » (outil make_multiplayer) prépare la partie en ligne",
            );
        };
        let config = format!("{}/{}", project.assets, online.server);
        let config = crate::roles::clean_path(&config).filter(|c| files.contains_key(c));
        config.ok_or_else(|| {
            TeamError::Invalid(format!(
                "réglages du serveur « {}/{} » absents du projet partagé",
                project.assets, online.server
            ))
        })
    }
}

fn find<'a>(board: &'a Board, project: &str, n: u64) -> Res<&'a Trial> {
    board
        .all
        .get(&n)
        .filter(|t| t.project == project)
        .ok_or_else(|| {
            let known: Vec<String> = board
                .all
                .iter()
                .filter(|(_, t)| t.project == project)
                .map(|(n, _)| n.to_string())
                .collect();
            TeamError::NotFound(format!(
                "serveur de test {n} inconnu ; serveurs de ce projet : {}",
                if known.is_empty() {
                    "aucun".to_owned()
                } else {
                    known.join(", ")
                }
            ))
        })
}

fn shown(n: u64, t: &Trial, setup: &Setup) -> Value {
    let host = match setup.host.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V6(v6)) => format!("[{v6}]"),
        _ => setup.host.clone(),
    };
    json!({
        "id": n, "demo": t.demo, "version": t.version, "label": t.label, "by": t.by, "ai": t.ai,
        "phase": t.phase, "why": t.why, "started": t.started,
        "opened_in": t.opened_in, "players": t.players, "places": t.limits.players,
        "memory_mb": t.memory_mb, "memory_limit_mb": t.limits.memory_mb,
        "address": format!("{host}:{}", t.port), "password": t.password,
    })
}

fn spell(minutes: u64) -> String {
    match (minutes / 60, minutes % 60) {
        (0, m) => format!("{m} minutes sans joueur"),
        (1, 0) => "une heure sans joueur".to_owned(),
        (h, 0) => format!("{h} heures sans joueur"),
        (h, m) => format!("{h} h {m:02} sans joueur"),
    }
}
