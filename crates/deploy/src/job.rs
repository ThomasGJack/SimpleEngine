//! Déploiement en arrière-plan : plan d'étapes (pur, testable), exécution dans un fil,
//! état partagé lu par l'éditeur et les outils MCP (`deploy_status`).

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::DeployError;
use crate::probe::{probe_server, resolve};
use crate::target::{DeployTarget, TargetKind};

/// Secondes laissées au serveur pour sa sauvegarde finale quand Docker l'arrête.
const STOP_TIMEOUT_SECS: &str = "30";
/// Lignes de journal gardées.
const LOG_LINES: usize = 400;
/// Délai maximal d'attente du serveur après démarrage.
pub const PROBE_TIMEOUT: Duration = Duration::from_secs(90);
/// Dossier temporaire distant (cible SSH).
const REMOTE_TMP: &str = "/tmp/simpleengine-deploy";

/// Commande externe d'une étape.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CommandSpec {
    /// Programme (`docker`, `ssh`, `scp`, `cargo`).
    pub program: String,
    /// Arguments.
    pub args: Vec<String>,
    /// Variables d'environnement ajoutées (ex. `DOCKER_HOST`).
    pub env: Vec<(String, String)>,
    /// Dossier de travail.
    pub cwd: Option<PathBuf>,
    /// Un échec n'arrête pas le déploiement (ex. `docker rm -f` d'un conteneur absent).
    pub allow_fail: bool,
}

impl CommandSpec {
    fn new(program: &str, args: &[&str]) -> Self {
        Self {
            program: program.to_owned(),
            args: args.iter().map(|a| (*a).to_owned()).collect(),
            env: Vec::new(),
            cwd: None,
            allow_fail: false,
        }
    }

    /// Ligne lisible (`DOCKER_HOST=… docker run …`).
    #[must_use]
    pub fn display(&self) -> String {
        let env: String = self.env.iter().map(|(k, v)| format!("{k}={v} ")).collect();
        let args: Vec<String> = self
            .args
            .iter()
            .map(|a| {
                if a.is_empty() || a.contains(' ') {
                    format!("'{a}'")
                } else {
                    a.clone()
                }
            })
            .collect();
        format!("{env}{} {}", self.program, args.join(" "))
    }
}

/// Action d'une étape.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Action {
    /// Lancer une commande.
    Run(CommandSpec),
    /// Handshake UDP avec le serveur.
    Probe {
        /// Hôte.
        host: String,
        /// Port UDP.
        port: u16,
    },
}

/// Étape planifiée.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PlannedStep {
    /// Nom affiché.
    pub name: String,
    /// Action.
    pub action: Action,
}

fn step(name: &str, action: Action) -> PlannedStep {
    PlannedStep {
        name: name.to_owned(),
        action,
    }
}

/// Étapes d'un déploiement (sans rien exécuter).
///
/// `workspace` : racine du dépôt (contexte du build Docker, `cargo build`) ; `game` : dossier
/// du jeu côté serveur ([`DeployTarget::find_game`]) ; `env` : lit l'environnement (injectable
/// pour les tests).
#[must_use]
pub fn plan(
    target: &DeployTarget,
    workspace: &Path,
    game: &Path,
    env: &dyn Fn(&str) -> Option<String>,
) -> Vec<PlannedStep> {
    match target.kind {
        TargetKind::Docker => docker_plan(target, workspace, game, env),
        TargetKind::Ssh => ssh_plan(target, workspace, game),
    }
}

fn docker_plan(
    target: &DeployTarget,
    workspace: &Path,
    game: &Path,
    env: &dyn Fn(&str) -> Option<String>,
) -> Vec<PlannedStep> {
    let d = &target.docker;
    let with_host = |mut c: CommandSpec| {
        if !d.host.is_empty() {
            c.env.push(("DOCKER_HOST".into(), d.host.clone()));
        }
        c
    };
    let port = d.port.to_string();
    let mut steps = vec![step(
        "Docker joignable",
        Action::Run(with_host(CommandSpec::new(
            "docker",
            &["version", "--format", "{{.Server.Version}}"],
        ))),
    )];
    if d.build {
        let mut build = CommandSpec::new("docker", &["build"]);
        if !d.build_network.is_empty() {
            build
                .args
                .extend(["--network".into(), d.build_network.clone()]);
        }
        // Proxy éventuel de la machine : transmis par nom (valeur lue par docker).
        for k in [
            "HTTP_PROXY",
            "HTTPS_PROXY",
            "NO_PROXY",
            "http_proxy",
            "https_proxy",
            "no_proxy",
        ] {
            if env(k).is_some() {
                build.args.extend(["--build-arg".into(), k.to_owned()]);
            }
        }
        if !d.ca_file.is_empty() {
            build
                .args
                .extend(["--secret".into(), format!("id=ca,src={}", d.ca_file)]);
        }
        build.args.extend([
            // Le jeu ouvert, où qu'il soit : il remplace l'étape « game » du Dockerfile.
            "--build-context".into(),
            format!("game={}", game.display()),
            "--build-arg".into(),
            format!("SE_PORT={port}"),
            "-t".into(),
            d.image.clone(),
            workspace.display().to_string(),
        ]);
        build.env.push(("DOCKER_BUILDKIT".into(), "1".into()));
        steps.push(step(
            "Construction de l'image",
            Action::Run(with_host(build)),
        ));
    }
    // `docker stop` envoie SIGTERM et laisse 30 s au serveur pour enregistrer joueurs et
    // monde ; `rm -f` seul le tuerait net (SIGKILL) et perdrait la dernière sauvegarde.
    let mut stop = with_host(CommandSpec::new(
        "docker",
        &["stop", "--time", STOP_TIMEOUT_SECS, &d.container],
    ));
    stop.allow_fail = true;
    steps.push(step("Arrêt de l'ancien conteneur", Action::Run(stop)));
    let mut rm = with_host(CommandSpec::new("docker", &["rm", "-f", &d.container]));
    rm.allow_fail = true;
    steps.push(step("Suppression de l'ancien conteneur", Action::Run(rm)));
    let mut run = CommandSpec::new(
        "docker",
        &[
            "run",
            "-d",
            "--name",
            &d.container,
            "--restart",
            "unless-stopped",
            "--stop-timeout",
            STOP_TIMEOUT_SECS,
            "-p",
            &format!("{port}:{port}/udp"),
            "-v",
            &format!("{}:/data", d.volume),
        ],
    );
    // Console d'administration : `127.0.0.1` de la machine seulement, jeton obligatoire.
    let admin_port =
        (d.admin_port != 0 && game.join("admin.toml").is_file()).then(|| d.admin_port.to_string());
    if let Some(admin) = &admin_port {
        run.args
            .extend(["-p".into(), format!("127.0.0.1:{admin}:{admin}/tcp")]);
    }
    for k in &d.pass_env {
        if env(k).is_some() {
            // `-e NOM` sans valeur : docker lit la valeur chez lui, le secret
            // n'apparaît ni dans la commande ni dans le journal.
            run.args.extend(["-e".into(), k.clone()]);
        }
    }
    run.args.push(d.image.clone());
    run.args.extend(["--port".into(), port]);
    if let Some(admin) = admin_port {
        run.args.extend([
            "--admin-bind".into(),
            "0.0.0.0".into(),
            "--admin-port".into(),
            admin,
        ]);
    }
    run.args.extend(d.server_args.iter().cloned());
    steps.push(step("Démarrage du conteneur", Action::Run(with_host(run))));
    steps.push(step(
        "Serveur en ligne",
        Action::Probe {
            host: target.probe_host(),
            port: d.port,
        },
    ));
    steps
}

/// Mot protégé pour le shell de l'hôte distant.
fn shell_quoted(word: &str) -> String {
    format!("'{}'", word.replace('\'', r"'\''"))
}

fn ssh_plan(target: &DeployTarget, workspace: &Path, game: &Path) -> Vec<PlannedStep> {
    let s = &target.ssh;
    let mut ssh_base: Vec<String> = vec!["-p".into(), s.port.to_string()];
    let mut scp_base: Vec<String> = vec!["-P".into(), s.port.to_string(), "-r".into()];
    if !s.identity.is_empty() {
        for v in [&mut ssh_base, &mut scp_base] {
            v.extend(["-i".into(), s.identity.clone()]);
        }
    }
    let ssh = |remote: &str| {
        let mut c = CommandSpec::new("ssh", &[]);
        c.args.extend(ssh_base.iter().cloned());
        c.args.extend([s.host.clone(), remote.to_owned()]);
        c
    };
    let mut cargo = CommandSpec::new("cargo", &["build", "--release", "--locked", "-p", "server"]);
    cargo.cwd = Some(workspace.to_path_buf());
    let mut scp = CommandSpec::new("scp", &[]);
    scp.args.extend(scp_base.iter().cloned());
    scp.args.extend([
        workspace
            .join("target/release/server")
            .display()
            .to_string(),
        workspace
            .join("scripts/deploy-linux.sh")
            .display()
            .to_string(),
        game.display().to_string(),
        format!("{}:{REMOTE_TMP}/", s.host),
    ]);
    let game_name = game
        .file_name()
        .map_or_else(|| "assets".to_owned(), |n| n.to_string_lossy().into_owned());
    let remote_game = shell_quoted(&format!("{REMOTE_TMP}/{game_name}"));
    let install = format!(
        "sudo bash {REMOTE_TMP}/deploy-linux.sh --binary {REMOTE_TMP}/server --game-dir \
         {remote_game} --prefix {} --port {}",
        s.prefix, s.game_port
    );
    vec![
        step("Compilation du serveur (release)", Action::Run(cargo)),
        step(
            "Préparation de l'hôte",
            // Sans l'ancienne copie du jeu, dont les fichiers retirés depuis resteraient.
            Action::Run(ssh(&format!(
                "mkdir -p {REMOTE_TMP} && rm -rf {remote_game}"
            ))),
        ),
        step("Envoi des fichiers", Action::Run(scp)),
        step(
            "Installation du service systemd",
            Action::Run(ssh(&install)),
        ),
        step(
            "Serveur en ligne",
            Action::Probe {
                host: target.probe_host(),
                port: s.game_port,
            },
        ),
    ]
}

/// État d'une étape.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StepState {
    /// Pas encore lancée.
    Pending,
    /// En cours.
    Running,
    /// Réussie.
    Done,
    /// Échouée.
    Failed,
    /// Non exécutée (simulation, ou échec toléré).
    Skipped,
}

/// Étape suivie.
#[derive(Debug, Clone, Serialize)]
pub struct StepStatus {
    /// Nom.
    pub name: String,
    /// Commande ou sonde, en clair.
    pub command: String,
    /// État.
    pub state: StepState,
    /// Durée (s).
    pub seconds: f64,
}

/// Phase globale.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DeployPhase {
    /// Aucun déploiement lancé.
    Idle,
    /// En cours.
    Running,
    /// Terminé, serveur en ligne.
    Online,
    /// Simulation terminée (aucune commande lancée).
    Planned,
    /// Échec.
    Failed,
}

/// État d'un déploiement (copie lisible à tout moment).
#[derive(Debug, Clone, Serialize)]
pub struct DeployStatus {
    /// Cible (nom).
    pub target: String,
    /// Phase.
    pub phase: DeployPhase,
    /// Étapes.
    pub steps: Vec<StepStatus>,
    /// Dernières lignes des commandes.
    pub log: Vec<String>,
    /// Durée totale (s), en cours ou finale.
    pub seconds: f64,
    /// Adresse du serveur en ligne.
    pub address: Option<String>,
    /// Erreur.
    pub error: Option<String>,
    /// Numéro du déploiement terminé (1, 2…), pour n'annoncer chaque fin qu'une fois.
    pub seq: u64,
    /// Simulation.
    pub dry_run: bool,
    #[serde(skip)]
    started: Option<Instant>,
}

impl Default for DeployStatus {
    fn default() -> Self {
        Self {
            target: String::new(),
            phase: DeployPhase::Idle,
            steps: Vec::new(),
            log: Vec::new(),
            seconds: 0.0,
            address: None,
            error: None,
            seq: 0,
            dry_run: false,
            started: None,
        }
    }
}

impl DeployStatus {
    /// Résumé d'une ligne.
    #[must_use]
    pub fn summary(&self) -> String {
        let done = self
            .steps
            .iter()
            .filter(|s| s.state == StepState::Done)
            .count();
        match self.phase {
            DeployPhase::Idle => "aucun déploiement lancé".to_owned(),
            DeployPhase::Running => {
                let current = self
                    .steps
                    .iter()
                    .find(|s| s.state == StepState::Running)
                    .map_or("…", |s| s.name.as_str());
                format!(
                    "déploiement « {} » en cours depuis {:.0} s : étape {}/{} « {current} »",
                    self.target,
                    self.seconds,
                    done + 1,
                    self.steps.len()
                )
            }
            DeployPhase::Online => format!(
                "serveur « {} » en ligne sur {} (déployé en {:.0} s)",
                self.target,
                self.address.as_deref().unwrap_or("?"),
                self.seconds
            ),
            DeployPhase::Planned => format!(
                "simulation du déploiement « {} » : {} étape(s), rien n'a été exécuté",
                self.target,
                self.steps.len()
            ),
            DeployPhase::Failed => format!(
                "déploiement « {} » échoué après {:.0} s : {}",
                self.target,
                self.seconds,
                self.error.as_deref().unwrap_or("erreur inconnue")
            ),
        }
    }
}

static FINISHED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Déploiement partagé entre le fil de travail et l'interface (éditeur, MCP).
#[derive(Debug, Clone, Default)]
pub struct DeployJob(Arc<Mutex<DeployStatus>>);

impl DeployJob {
    fn with<R>(&self, f: impl FnOnce(&mut DeployStatus) -> R) -> R {
        let mut guard = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(t) = guard.started
            && matches!(guard.phase, DeployPhase::Running)
        {
            guard.seconds = t.elapsed().as_secs_f64();
        }
        f(&mut guard)
    }

    /// Copie de l'état.
    #[must_use]
    pub fn status(&self) -> DeployStatus {
        self.with(|s| s.clone())
    }

    /// `true` pendant un déploiement.
    #[must_use]
    pub fn running(&self) -> bool {
        self.with(|s| s.phase == DeployPhase::Running)
    }

    fn log(&self, line: impl Into<String>) {
        let line = line.into();
        self.with(|s| {
            s.log.push(line);
            let excess = s.log.len().saturating_sub(LOG_LINES);
            s.log.drain(..excess);
        });
    }

    /// Lance le déploiement dans un fil. `project` : dossier du projet ouvert ; `dry_run` :
    /// liste les étapes sans rien exécuter.
    ///
    /// # Errors
    /// Jeu sans partie en ligne, sources du moteur absentes, un déploiement tourne déjà, ou le fil ne peut pas être créé.
    pub fn start(
        &self,
        target: DeployTarget,
        workspace: &Path,
        project: &Path,
        dry_run: bool,
    ) -> Result<(), String> {
        let env = |k: &str| std::env::var(k).ok();
        let game = target
            .find_game(project, workspace)
            .map_err(|e| e.to_string())?;
        target.check_sources(workspace).map_err(|e| e.to_string())?;
        let steps = plan(&target, workspace, &game, &env);
        let busy = self.with(|s| {
            if s.phase == DeployPhase::Running {
                return Some(format!(
                    "un déploiement de « {} » tourne déjà depuis {:.0} s ; suivre avec deploy_status",
                    s.target, s.seconds
                ));
            }
            *s = DeployStatus {
                target: target.name.clone(),
                phase: DeployPhase::Running,
                steps: steps
                    .iter()
                    .map(|p| StepStatus {
                        name: p.name.clone(),
                        command: match &p.action {
                            Action::Run(c) => c.display(),
                            Action::Probe { host, port } => {
                                format!("handshake UDP se_net avec {host}:{port}")
                            }
                        },
                        state: StepState::Pending,
                        seconds: 0.0,
                    })
                    .collect(),
                dry_run,
                started: Some(Instant::now()),
                seq: s.seq,
                ..DeployStatus::default()
            };
            None
        });
        if let Some(e) = busy {
            return Err(e);
        }
        let job = self.clone();
        std::thread::Builder::new()
            .name("se-deploy".into())
            .spawn(move || job.run(&steps, dry_run))
            .map(|_| ())
            .map_err(|e| {
                self.with(|s| s.phase = DeployPhase::Failed);
                format!("fil de déploiement impossible à créer : {e}")
            })
    }

    fn set_step(&self, i: usize, state: StepState, seconds: f64) {
        self.with(|s| {
            if let Some(st) = s.steps.get_mut(i) {
                st.state = state;
                st.seconds = seconds;
            }
        });
    }

    fn finish(&self, phase: DeployPhase, address: Option<String>, error: Option<String>) {
        self.with(|s| {
            s.phase = phase;
            s.address = address;
            s.error = error;
            s.seq = FINISHED.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        });
    }

    fn run(&self, steps: &[PlannedStep], dry_run: bool) {
        let mut address = None;
        for (i, planned) in steps.iter().enumerate() {
            if dry_run {
                self.set_step(i, StepState::Skipped, 0.0);
                continue;
            }
            self.set_step(i, StepState::Running, 0.0);
            self.log(format!("▶ {}", planned.name));
            let t = Instant::now();
            let result = match &planned.action {
                Action::Run(cmd) => run_command(cmd, |l| self.log(l)).map(|()| None),
                Action::Probe { host, port } => resolve(host, *port)
                    .and_then(|addr| probe_server(addr, PROBE_TIMEOUT))
                    .map(|r| {
                        self.log(format!(
                            "handshake réussi avec {} en {} ms ({} essai(s)){}",
                            r.addr,
                            r.handshake.as_millis(),
                            r.attempts,
                            r.rejected
                                .as_ref()
                                .map_or_else(String::new, |m| format!(", refus : {m}"))
                        ));
                        Some(r.addr.to_string())
                    }),
            };
            let secs = t.elapsed().as_secs_f64();
            match result {
                Ok(addr) => {
                    if addr.is_some() {
                        address = addr;
                    }
                    self.set_step(i, StepState::Done, secs);
                }
                Err(e) if matches!(&planned.action, Action::Run(c) if c.allow_fail) => {
                    self.log(format!("(échec toléré) {e}"));
                    self.set_step(i, StepState::Skipped, secs);
                }
                Err(e) => {
                    self.set_step(i, StepState::Failed, secs);
                    self.log(format!("✗ {e}"));
                    self.finish(
                        DeployPhase::Failed,
                        None,
                        Some(format!("étape « {} » : {e}", planned.name)),
                    );
                    return;
                }
            }
        }
        if dry_run {
            self.finish(DeployPhase::Planned, None, None);
        } else {
            self.log("✓ serveur en ligne");
            self.finish(DeployPhase::Online, address, None);
        }
    }
}

/// Lance une commande ; chaque ligne de sortie (stdout et stderr) passe par `log`.
///
/// # Errors
/// [`DeployError::Command`] : programme absent ou code de sortie non nul (avec les
/// dernières lignes).
pub fn run_command(cmd: &CommandSpec, log: impl Fn(String) + Sync) -> Result<(), DeployError> {
    let shown = cmd.display();
    log(format!("$ {shown}"));
    let mut command = Command::new(&cmd.program);
    command
        .args(&cmd.args)
        .envs(cmd.env.iter().map(|(k, v)| (k, v)))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(dir) = &cmd.cwd {
        command.current_dir(dir);
    }
    let mut child = command.spawn().map_err(|e| DeployError::Command {
        command: shown.clone(),
        reason: if e.kind() == std::io::ErrorKind::NotFound {
            format!("« {} » introuvable dans le PATH ; l'installer", cmd.program)
        } else {
            e.to_string()
        },
    })?;
    let tail: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let push = |line: String| {
        {
            let mut t = tail.lock().unwrap_or_else(PoisonError::into_inner);
            t.push(line.clone());
            let excess = t.len().saturating_sub(5);
            t.drain(..excess);
        }
        log(line);
    };
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    std::thread::scope(|scope| {
        if let Some(out) = stdout {
            scope.spawn(|| {
                BufReader::new(out)
                    .lines()
                    .map_while(Result::ok)
                    .for_each(&push)
            });
        }
        if let Some(err) = stderr {
            scope.spawn(|| {
                BufReader::new(err)
                    .lines()
                    .map_while(Result::ok)
                    .for_each(&push)
            });
        }
    });
    let status = child.wait().map_err(|e| DeployError::Command {
        command: shown.clone(),
        reason: e.to_string(),
    })?;
    if status.success() {
        Ok(())
    } else {
        let tail = tail
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .join(" | ");
        Err(DeployError::Command {
            command: shown,
            reason: format!("code de sortie {status} ; dernières lignes : {tail}"),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn no_env(_: &str) -> Option<String> {
        None
    }

    fn scratch(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("se_deploy_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("assets")).unwrap();
        root
    }

    /// La console d'administration n'est publiée que si le jeu a des administrateurs, et
    /// seulement sur la machine du serveur.
    #[test]
    fn docker_publishes_the_admin_console_on_the_host_only() {
        let root = scratch("admin");
        let game = root.join("assets");
        let mut t = DeployTarget::local_docker();
        let command = |t: &DeployTarget| {
            let steps = plan(t, &root, &game, &no_env);
            let Action::Run(run) = &steps[4].action else {
                panic!()
            };
            run.display()
        };
        assert!(!command(&t).contains("7900"), "{}", command(&t));
        std::fs::write(game.join("admin.toml"), "version = 1").unwrap();
        let line = command(&t);
        assert!(line.contains("-p 127.0.0.1:7900:7900/tcp"), "{line}");
        assert!(
            line.contains("--admin-bind 0.0.0.0 --admin-port 7900"),
            "{line}"
        );
        t.docker.admin_port = 0;
        assert!(!command(&t).contains("--admin-bind"));
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// Le jeu ouvert part en ligne, pas la démo du moteur.
    #[test]
    fn deploys_the_open_project() {
        let (engine, project) = (scratch("moteur"), scratch("projet"));
        for (root, name) in [(&engine, "server"), (&project, "serveur")] {
            let file = root.join(format!("assets/{name}.seserver"));
            std::fs::write(file, "version = 1").unwrap();
        }
        let t = DeployTarget::local_docker();
        assert_eq!(
            t.find_game(&project, &engine).unwrap(),
            project.join("assets")
        );
        // Ancienne disposition : jeu copié dans les sources du moteur.
        std::fs::remove_dir_all(project.join("assets")).unwrap();
        assert_eq!(
            t.find_game(&project, &engine).unwrap(),
            engine.join("assets")
        );
        std::fs::remove_dir_all(&engine).unwrap();
        assert!(t.find_game(&project, &engine).is_err());
        let _ = std::fs::remove_dir_all(&project);
    }

    #[test]
    fn docker_plan_steps() {
        let mut t = DeployTarget::local_docker();
        t.docker.port = 5055;
        t.docker.server_args = vec!["--backup-every".into(), "60".into()];
        let env = |k: &str| (k == "SE_S3_BUCKET" || k == "HTTPS_PROXY").then(|| "x".to_owned());
        let steps = plan(&t, Path::new("/ws"), Path::new("/jeux/duel/assets"), &env);
        let names: Vec<&str> = steps.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "Docker joignable",
                "Construction de l'image",
                "Arrêt de l'ancien conteneur",
                "Suppression de l'ancien conteneur",
                "Démarrage du conteneur",
                "Serveur en ligne"
            ]
        );
        let Action::Run(build) = &steps[1].action else {
            panic!()
        };
        let line = build.display();
        assert!(
            line.contains("--build-arg HTTPS_PROXY ") && line.ends_with("/ws"),
            "{line}"
        );
        assert!(
            line.contains("--build-context game=/jeux/duel/assets "),
            "{line}"
        );
        let Action::Run(stop) = &steps[2].action else {
            panic!()
        };
        assert!(stop.display().contains("docker stop --time 30 "));
        let Action::Run(run) = &steps[4].action else {
            panic!()
        };
        let line = run.display();
        assert!(line.contains("-p 5055:5055/udp"), "{line}");
        assert!(line.contains("--stop-timeout 30"), "{line}");
        assert!(
            line.contains("-e SE_S3_BUCKET ") && !line.contains("SE_S3_SECRET"),
            "{line}"
        );
        assert!(line.ends_with("--port 5055 --backup-every 60"), "{line}");
        assert_eq!(
            steps[5].action,
            Action::Probe {
                host: "127.0.0.1".into(),
                port: 5055
            }
        );
        // Docker distant : DOCKER_HOST sur chaque commande, sonde vers l'hôte.
        t.docker.host = "ssh://deploy@vps.exemple.fr".into();
        t.docker.build = false;
        let steps = plan(
            &t,
            Path::new("/ws"),
            Path::new("/jeux/duel/assets"),
            &no_env,
        );
        assert_eq!(steps.len(), 5);
        let Action::Run(c) = &steps[0].action else {
            panic!()
        };
        assert!(
            c.display()
                .starts_with("DOCKER_HOST=ssh://deploy@vps.exemple.fr docker")
        );
        assert!(matches!(&steps[4].action, Action::Probe { host, .. } if host == "vps.exemple.fr"));
    }

    #[test]
    fn ssh_plan_and_dry_run() {
        let t = DeployTarget::from_toml(
            "version = 1\nname = \"vps\"\nkind = \"ssh\"\n[ssh]\nhost = \"deploy@vps.exemple.fr\"\nport = 2222",
            "vps.sedeploy",
        )
        .unwrap();
        let steps = plan(
            &t,
            Path::new("/ws"),
            Path::new("/jeux/duel/assets"),
            &no_env,
        );
        assert_eq!(steps.len(), 5);
        let Action::Run(install) = &steps[3].action else {
            panic!()
        };
        let line = install.display();
        assert!(line.contains("-p 2222 deploy@vps.exemple.fr"), "{line}");
        assert!(line.contains("deploy-linux.sh --binary"), "{line}");
        assert!(line.contains(&format!("{REMOTE_TMP}/assets")), "{line}");
        let Action::Run(send) = &steps[2].action else {
            panic!()
        };
        let line = send.display();
        assert!(line.contains("/jeux/duel/assets "), "{line}");

        let root = scratch("ssh");
        let job = DeployJob::default();
        let e = job.start(t.clone(), &root, &root, true).unwrap_err();
        assert!(e.contains("make_multiplayer"), "{e}");
        std::fs::write(root.join("assets/serveur.seserver"), "version = 1").unwrap();
        let e = job.start(t.clone(), &root, &root, true).unwrap_err();
        assert!(e.contains("Build"), "{e}");
        std::fs::write(root.join("Cargo.toml"), "").unwrap();
        job.start(t, &root, &root, true).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while job.running() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        let s = job.status();
        assert_eq!(s.phase, DeployPhase::Planned, "{s:?}");
        assert!(s.steps.iter().all(|st| st.state == StepState::Skipped));
        assert!(
            s.summary().contains("rien n'a été exécuté"),
            "{}",
            s.summary()
        );
    }

    #[test]
    fn command_errors_are_readable() {
        let e = run_command(&CommandSpec::new("programme-qui-n-existe-pas", &[]), |_| {})
            .unwrap_err()
            .to_string();
        assert!(e.contains("introuvable dans le PATH"), "{e}");
        let lines = Mutex::new(Vec::new());
        // Windows n'a pas de `sh`.
        let command = if cfg!(windows) {
            CommandSpec::new("cmd", &["/C", "echo bonjour& echo oups>&2& exit 3"])
        } else {
            CommandSpec::new("sh", &["-c", "echo bonjour; echo oups >&2; exit 3"])
        };
        let e = run_command(&command, |l| {
            lines.lock().unwrap().push(l);
        })
        .unwrap_err()
        .to_string();
        assert!(e.contains("oups") && e.contains('3'), "{e}");
        assert!(lines.lock().unwrap().iter().any(|l| l.trim() == "bonjour"));
    }
}
