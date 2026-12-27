//! Un serveur de test, vu de près : reçoit les fichiers du jeu, lance le serveur de jeu, le
//! surveille et l'arrête (phase 224).
//!
//! Le dialogue passe par deux flux, pour que ce code tourne aussi bien dans un fil du serveur
//! d'équipe (essais, machine sans systemd) que dans un service isolé lancé par systemd
//! (`se_team essai`, voir `scripts/equipe.sh`), qui ne voit ni les comptes ni les projets.
//!
//! - entrée : une ligne [`Order`], le contenu des fichiers à la suite, puis une commande par
//!   ligne. L'entrée qui se ferme arrête le jeu : rien ne survit au serveur d'équipe.
//! - sortie : une ligne [`Report`] à chaque nouvelle.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::share::check_path;

/// Commande : repartir avec les mêmes fichiers et le même monde.
pub(crate) const RESTART: &str = "redemarrer";
/// Commande : s'arrêter proprement.
pub(crate) const STOP: &str = "arreter";

/// Taille maximale de la première ligne (la liste des fichiers).
const MAX_ORDER: u64 = 64 << 20;
/// Un serveur de jeu qui ne donne plus signe de vie depuis ce temps est bloqué.
const HUNG: Duration = Duration::from_secs(20);
/// Temps laissé à un gros monde pour se charger.
const START: Duration = Duration::from_secs(120);
/// Temps laissé pour enregistrer le monde avant d'être arrêté de force.
const GOODBYE: Duration = Duration::from_secs(10);
/// Lignes du journal gardées par seconde : un script bavard n'encombre pas le serveur d'équipe.
const LINES_PER_SECOND: u32 = 40;
/// Longueur d'une ligne du journal.
const LONG_LINE: u64 = 2000;
/// Place laissée au programme lui-même en plus de la limite, avant que le système refuse.
const SPARE_MB: u64 = 256;

/// Ce qu'il faut pour lancer un jeu.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct Order {
    /// Port UDP.
    pub port: u16,
    /// Mot de passe d'entrée ; vide pour une démo.
    pub password: String,
    /// Démo : le jeu n'écoute que cette machine et parle WebSocket sur le même numéro de port.
    /// Les joueurs arrivent par la page du serveur d'équipe, qui vérifie leur lien.
    #[serde(default)]
    pub web: bool,
    /// Joueurs au plus.
    pub players: usize,
    /// Mémoire au plus.
    pub memory_mb: u64,
    /// `.seserver`, relatif au projet.
    pub config: String,
    /// Fichiers du projet et leur taille, dans l'ordre où ils suivent.
    pub files: Vec<(String, u64)>,
}

/// Nouvelle d'un serveur de test.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub(crate) enum Report {
    /// Ligne du journal du jeu.
    Log { line: String },
    /// Le jeu accepte les joueurs.
    Ready,
    /// Signe de vie régulier.
    Beat { players: usize, memory_mb: u64 },
    /// Le jeu redémarre, à la demande.
    Restarting,
    /// Fini, et pourquoi.
    Over { why: String },
}

/// Sortie partagée par les fils ; `gone` dès que plus personne n'écoute.
#[derive(Clone)]
struct Out {
    to: Arc<Mutex<Box<dyn Write + Send>>>,
    gone: Arc<AtomicBool>,
}

impl Out {
    fn say(&self, report: &Report) {
        let Ok(mut line) = serde_json::to_vec(report) else {
            return;
        };
        line.push(b'\n');
        let mut to = self.to.lock().unwrap_or_else(PoisonError::into_inner);
        if to.write_all(&line).and_then(|()| to.flush()).is_err() {
            self.gone.store(true, Ordering::Relaxed);
        }
    }

    fn log(&self, line: impl Into<String>) {
        self.say(&Report::Log { line: line.into() });
    }
}

/// Dossier de travail, effacé à la fin.
struct Scratch(PathBuf);

impl Scratch {
    fn new(parent: &Path) -> std::io::Result<Self> {
        static N: AtomicU32 = AtomicU32::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let dir = parent.join(format!("se-essai-{}-{n}", std::process::id()));
        // Reste d'un arrêt brutal : même nom, donc même usage.
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir)?;
        Ok(Self(dir))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Fait vivre un serveur de test jusqu'à son arrêt. `program` : le serveur de jeu ; `parent` :
/// dossier où créer le dossier de travail.
pub(crate) fn run(
    input: impl Read + Send + 'static,
    output: impl Write + Send + 'static,
    program: &Path,
    parent: &Path,
) {
    let out = Out {
        to: Arc::new(Mutex::new(Box::new(output))),
        gone: Arc::default(),
    };
    let why = follow(input, &out, program, parent).unwrap_or_else(|e| e);
    out.say(&Report::Over { why });
}

fn follow(
    input: impl Read + Send + 'static,
    out: &Out,
    program: &Path,
    parent: &Path,
) -> Result<String, String> {
    let mut input = BufReader::new(input);
    let mut line = Vec::new();
    (&mut input)
        .take(MAX_ORDER)
        .read_until(b'\n', &mut line)
        .map_err(|e| format!("demande de lancement illisible : {e}"))?;
    let order: Order = serde_json::from_slice(&line)
        .map_err(|e| format!("demande de lancement illisible : {e}"))?;
    let scratch =
        Scratch::new(parent).map_err(|e| format!("dossier de travail impossible à créer : {e}"))?;
    let game = scratch.0.join("jeu");
    receive(&mut input, &game, &order.files)?;
    let config = game.join(&order.config);
    let text = std::fs::read_to_string(&config)
        .map_err(|e| format!("« {} » illisible : {e}", order.config))?;
    std::fs::write(&config, tame(&text, &order)?)
        .map_err(|e| format!("« {} » : {e}", order.config))?;

    let (tx, asked) = channel();
    std::thread::spawn(move || {
        for line in input.lines().map_while(Result::ok) {
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    loop {
        match play(out, &order, program, &scratch.0, &config, &asked)? {
            End::Restart => out.say(&Report::Restarting),
            End::Stop(why) => return Ok(why),
        }
    }
}

/// Écrit les fichiers du jeu, tels qu'ils arrivent.
fn receive(input: &mut impl Read, game: &Path, files: &[(String, u64)]) -> Result<(), String> {
    std::fs::create_dir_all(game).map_err(|e| format!("disque : {e}"))?;
    for (path, size) in files {
        check_path(path).map_err(|why| format!("« {path} » : {why}"))?;
        let to = game.join(path);
        let full = |e: std::io::Error| format!("« {path} » impossible à écrire : {e}");
        if let Some(dir) = to.parent() {
            std::fs::create_dir_all(dir).map_err(full)?;
        }
        let mut file = std::fs::File::create(&to).map_err(full)?;
        let got = std::io::copy(&mut input.take(*size), &mut file).map_err(full)?;
        if got != *size {
            return Err("lancement interrompu pendant l'envoi des fichiers".to_owned());
        }
    }
    Ok(())
}

/// Réglages du serveur du jeu, ramenés à ceux d'un essai : fermé par un mot de passe (ou, pour
/// une démo, joignable seulement par le serveur d'équipe), absent des listes publiques, sans redémarrage ni sauvegarde programmés.
fn tame(text: &str, order: &Order) -> Result<String, String> {
    let bad = |e: String| format!("« {} » : {e}", order.config);
    let mut all: toml::Table = toml::from_str(text).map_err(|e| bad(e.to_string()))?;
    let number = |n: u64| toml::Value::Integer(i64::try_from(n).unwrap_or(i64::MAX));
    for key in [
        "public_addresses",
        "secure",
        "restart_schedule",
        "restart_utc_offset",
        "restart_warning",
        "backup_every",
        "backup_keep",
        "web",
    ] {
        all.remove(key);
    }
    let asked = all.get("slots").and_then(toml::Value::as_integer);
    let slots = asked
        .and_then(|n| u64::try_from(n).ok())
        .map_or(order.players as u64, |n| n.min(order.players as u64));
    all.insert("slots".to_owned(), number(slots.max(1)));
    let bind = if order.web { "127.0.0.1" } else { "0.0.0.0" };
    all.insert("bind".to_owned(), bind.into());
    all.insert("port".to_owned(), number(u64::from(order.port)));
    let mut lobby = toml::Table::new();
    if !order.password.is_empty() {
        lobby.insert("password".to_owned(), order.password.clone().into());
    }
    if order.web {
        let mut web = toml::Table::new();
        web.insert("websocket_port".to_owned(), number(u64::from(order.port)));
        web.insert("websocket_tls_proxy".to_owned(), true.into());
        all.insert("web".to_owned(), toml::Value::Table(web));
    }
    if let Some(old) = all.get("lobby").and_then(toml::Value::as_table)
        && let Some(queue) = old.get("queue_size")
    {
        lobby.insert("queue_size".to_owned(), queue.clone());
    }
    all.insert("lobby".to_owned(), toml::Value::Table(lobby));
    toml::to_string(&all).map_err(|e| bad(e.to_string()))
}

enum End {
    Restart,
    Stop(String),
}

/// Le programme du jeu, sous limites : priorité basse, mémoire plafonnée par le système.
fn command(program: &Path, order: &Order, scratch: &Path) -> Command {
    let mut command = if cfg!(unix) {
        let mut c = Command::new("/bin/sh");
        // La limite est posée avant de devenir le jeu, qui ne peut plus la relever.
        c.args([
            "-c",
            "ulimit -c 0; ulimit -d \"$1\"; shift; exec nice -n 10 \"$@\"",
            "essai",
        ]);
        c.arg(((order.memory_mb + SPARE_MB) * 1024).to_string());
        c.arg(program);
        // Aucun réglage du serveur d'équipe ne passe au jeu.
        c.env_clear().env("PATH", "/usr/local/bin:/usr/bin:/bin");
        c.env("HOME", scratch).env("TMPDIR", scratch);
        c
    } else {
        Command::new(program)
    };
    // Un script qui remplit la mémoire reçoit une erreur lisible, avant que le jeu entier tombe.
    command.env(
        "SE_LUAU_MEMORY_MB",
        (order.memory_mb / 2).max(64).to_string(),
    );
    command
}

/// Une vie du serveur de jeu, du lancement à l'arrêt.
fn play(
    out: &Out,
    order: &Order,
    program: &Path,
    scratch: &Path,
    config: &Path,
    asked: &Receiver<String>,
) -> Result<End, String> {
    let health = scratch.join("sante.json");
    let _ = std::fs::remove_file(&health);
    let mut command = command(program, order, scratch);
    command.arg("--config").arg(config);
    if let Some(resources) = config.parent().map(|d| d.join("resources"))
        && resources.is_dir()
    {
        command.arg("--resources").arg(resources);
    }
    command
        .args([
            "--no-database",
            "--no-admin-web",
            "--exit-with-stdin",
            "--restore",
        ])
        .arg("--save-dir")
        .arg(scratch.join("monde"))
        .arg("--health-file")
        .arg(&health)
        .current_dir(scratch.join("jeu"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut game = Game::spawn(&mut command, out).map_err(|e| {
        format!(
            "serveur de jeu « {} » impossible à lancer : {e}",
            program.display()
        )
    })?;
    let started = Instant::now();
    let mut alive = Instant::now();
    let mut last = String::new();
    let mut told_ready = false;
    let mut measured = Instant::now();
    loop {
        match asked.recv_timeout(Duration::from_millis(100)) {
            Ok(line) if line == RESTART => {
                game.goodbye();
                return Ok(End::Restart);
            }
            Ok(line) if line == STOP => {
                game.goodbye();
                return Ok(End::Stop("arrêté".to_owned()));
            }
            Ok(_) => {}
            Err(RecvTimeoutError::Timeout) if !out.gone.load(Ordering::Relaxed) => {}
            Err(_) => {
                game.goodbye();
                return Ok(End::Stop("serveur d'équipe arrêté".to_owned()));
            }
        }
        if let Some(status) = game.over() {
            return Err(game.epitaph(status, order));
        }
        if !told_ready && game.ready.load(Ordering::Relaxed) {
            told_ready = true;
            alive = Instant::now();
            out.say(&Report::Ready);
        }
        if measured.elapsed() < Duration::from_secs(1) {
            continue;
        }
        measured = Instant::now();
        let memory_mb = memory_of(game.child.id());
        if memory_mb > order.memory_mb {
            return Err(format!(
                "arrêté : {memory_mb} Mo de mémoire utilisés, la limite du projet est de {} Mo",
                order.memory_mb
            ));
        }
        let beat = std::fs::read_to_string(&health).unwrap_or_default();
        if beat != last {
            last = beat;
            alive = Instant::now();
        }
        let patience = if told_ready { HUNG } else { START };
        if alive.elapsed() > patience {
            return Err(if told_ready {
                format!(
                    "arrêté : le jeu ne répond plus depuis {} s, sans doute bloqué dans une \
                     boucle sans fin",
                    HUNG.as_secs()
                )
            } else {
                format!(
                    "arrêté : le jeu n'a pas fini de démarrer en {:.0} s",
                    started.elapsed().as_secs_f64()
                )
            });
        }
        let players = serde_json::from_str::<serde_json::Value>(&last)
            .ok()
            .and_then(|v| v["players"].as_u64())
            .map_or(0, |n| usize::try_from(n).unwrap_or(usize::MAX));
        if told_ready {
            out.say(&Report::Beat { players, memory_mb });
        }
    }
}

/// Mémoire vive d'un programme (Mo) ; 0 si le système ne la donne pas.
fn memory_of(pid: u32) -> u64 {
    std::fs::read_to_string(format!("/proc/{pid}/status"))
        .ok()
        .and_then(|s| {
            let line = s.lines().find_map(|l| l.strip_prefix("VmRSS:"))?;
            line.split_whitespace().next()?.parse::<u64>().ok()
        })
        .map_or(0, |kb| kb / 1024)
}

/// Serveur de jeu en marche ; tué si on l'oublie.
struct Game {
    child: Child,
    ready: Arc<AtomicBool>,
    /// Le système a refusé de la mémoire au jeu.
    starved: Arc<AtomicBool>,
    readers: Vec<std::thread::JoinHandle<()>>,
}

impl Game {
    fn spawn(command: &mut Command, out: &Out) -> std::io::Result<Self> {
        let mut child = command.spawn()?;
        let streams: [Option<Box<dyn Read + Send>>; 2] = [
            child.stdout.take().map(|s| Box::new(s) as _),
            child.stderr.take().map(|s| Box::new(s) as _),
        ];
        let mut game = Self {
            child,
            ready: Arc::default(),
            starved: Arc::default(),
            readers: Vec::new(),
        };
        for stream in streams.into_iter().flatten() {
            let (out, ready) = (out.clone(), game.ready.clone());
            let starved = game.starved.clone();
            game.readers.push(std::thread::spawn(move || {
                listen(stream, &out, &ready, &starved)
            }));
        }
        Ok(game)
    }

    fn over(&mut self) -> Option<ExitStatus> {
        self.child.try_wait().ok().flatten()
    }

    /// Demande au jeu d'enregistrer son monde et de s'arrêter ; le coupe s'il tarde.
    fn goodbye(&mut self) {
        // Fermer l'entrée suffit : le serveur est lancé avec --exit-with-stdin.
        drop(self.child.stdin.take());
        let asked = Instant::now();
        while asked.elapsed() < GOODBYE {
            if self.over().is_some() {
                self.finish_reading();
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn finish_reading(&mut self) {
        for reader in self.readers.drain(..) {
            let _ = reader.join();
        }
    }

    /// Pourquoi le jeu s'est arrêté tout seul.
    fn epitaph(&mut self, status: ExitStatus, order: &Order) -> String {
        self.finish_reading();
        if self.starved.load(Ordering::Relaxed) {
            return format!(
                "arrêté : le jeu a rempli sa mémoire, la limite du projet est de {} Mo",
                order.memory_mb
            );
        }
        match status.code() {
            Some(code) => format!("le serveur de jeu s'est arrêté (code {code}) : voir le journal"),
            None => "le serveur de jeu s'est arrêté brusquement : voir le journal".to_owned(),
        }
    }
}

impl Drop for Game {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Transmet le journal du jeu, sans se laisser submerger.
fn listen(stream: impl Read, out: &Out, ready: &AtomicBool, starved: &AtomicBool) {
    let mut stream = BufReader::new(stream);
    let mut buffer = Vec::new();
    let mut second = Instant::now();
    let (mut told, mut quiet) = (0, 0u32);
    loop {
        buffer.clear();
        match (&mut stream).take(LONG_LINE).read_until(b'\n', &mut buffer) {
            Ok(n) if n > 0 => {}
            _ => break,
        }
        let line = String::from_utf8_lossy(&buffer);
        let line = line.trim_end();
        if line == "serveur prêt" {
            ready.store(true, Ordering::Relaxed);
        }
        if line.starts_with("memory allocation of ") {
            starved.store(true, Ordering::Relaxed);
        }
        // Mesures régulières : déjà données par le signe de vie.
        if line.is_empty() || line.starts_with("tick ") {
            continue;
        }
        if second.elapsed() >= Duration::from_secs(1) {
            if quiet > 0 {
                out.log(format!("… {quiet} lignes de plus"));
            }
            (second, told, quiet) = (Instant::now(), 0, 0);
        }
        if told < LINES_PER_SECOND {
            told += 1;
            out.log(line);
        } else {
            quiet += 1;
        }
    }
    if quiet > 0 {
        out.log(format!("… {quiet} lignes de plus"));
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn a_trial_never_opens_the_game_to_the_public() {
        let order = Order {
            port: 5103,
            password: "abc".to_owned(),
            players: 8,
            memory_mb: 512,
            ..Order::default()
        };
        let text = r#"
version = 1
name = "Ville"
port = 5000
bind = "127.0.0.1"
slots = 200
secure = true
restart_schedule = ["04:00"]
[lobby]
queue_size = 3
master = "http://liste.exemple"
accounts = ["steam"]
password = "vrai mot de passe"
[web]
websocket_port = 80
"#;
        let new: toml::Table = toml::from_str(&tame(text, &order).unwrap()).unwrap();
        assert_eq!(new["name"].as_str(), Some("Ville"));
        assert_eq!(new["port"].as_integer(), Some(5103));
        assert_eq!(new["slots"].as_integer(), Some(8));
        assert_eq!(new["lobby"]["password"].as_str(), Some("abc"));
        assert_eq!(new["lobby"]["queue_size"].as_integer(), Some(3));
        for gone in ["secure", "restart_schedule", "web"] {
            assert!(!new.contains_key(gone), "{gone}");
        }
        for gone in ["master", "accounts"] {
            assert!(new["lobby"].get(gone).is_none(), "{gone}");
        }
        let small: toml::Table = toml::from_str(&tame("slots = 4", &order).unwrap()).unwrap();
        assert_eq!(small["slots"].as_integer(), Some(4));
        assert!(tame("slots = [", &order).is_err());
        // Une démo ne s'ouvre qu'au serveur d'équipe.
        let demo = Order {
            web: true,
            password: String::new(),
            ..order
        };
        let new: toml::Table = toml::from_str(&tame(text, &demo).unwrap()).unwrap();
        assert_eq!(new["bind"].as_str(), Some("127.0.0.1"));
        assert_eq!(new["web"]["websocket_port"].as_integer(), Some(5103));
        assert!(new["lobby"].get("password").is_none());
    }

    #[test]
    fn files_cannot_leave_the_working_folder() {
        let dir = std::env::temp_dir().join(format!("se_essai_recu_{}", std::process::id()));
        for bad in ["../x", "/etc/x", ".ssh/x"] {
            let e = receive(&mut &b"x"[..], &dir, &[(bad.to_owned(), 1)]).unwrap_err();
            assert!(e.contains(bad), "{e}");
        }
        let e = receive(&mut &b"x"[..], &dir, &[("a".to_owned(), 2)]).unwrap_err();
        assert!(e.contains("interrompu"), "{e}");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
