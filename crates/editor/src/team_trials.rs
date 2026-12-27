//! Phase 224 : serveurs de test du projet partagé. Le jeu tourne sur le serveur d'équipe ; l'éditeur
//! le lance, le suit et le rejoint dans la version exacte qui y tourne.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Child;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::time::{Duration, Instant};

use se_team::sync::{Options, Shared};
use serde_json::{Map, Value, json};

use crate::multiplayer::{command, forward, sibling};
use crate::project::OpenProject;
use crate::state::{EditorState, PlayMode, Severity};
use crate::team_files::{Done, ENGINE, Reply, Work, answer, shared_reply, team_call};

/// Outils MCP de cette phase.
pub const TRIAL_TOOLS: [&str; 5] = [
    "team_test_servers",
    "team_test_start",
    "team_test_restart",
    "team_test_stop",
    "team_test_join",
];

/// Temps entre deux lectures de la liste quand la fenêtre est ouverte.
const EVERY: Duration = Duration::from_secs(2);
/// Copies du jeu gardées, une par version essayée.
const KEEP_COPIES: usize = 2;

/// Un collègue enregistre la scène en direct pour tous : au-delà, il ne répond plus.
const SAVE_WAIT: Duration = Duration::from_secs(20);

/// Lancement qui attend que les derniers changements soient partis.
struct Launch {
    /// Depuis quand la scène en direct s'enregistre ; `None` : l'échange est demandé.
    saving: Option<Instant>,
    reply: Option<Reply>,
    ai: bool,
}

/// Partie prête à s'ouvrir sur ce PC.
pub(crate) struct Ready {
    dir: PathBuf,
    address: String,
    password: String,
    name: String,
    id: u64,
}

/// Serveurs de test vus d'ici.
#[derive(Default)]
pub struct TeamTrials {
    /// Dernière liste reçue.
    pub board: Option<Value>,
    /// Serveur dont on suit le journal.
    pub watch: Option<u64>,
    /// Journal de ce serveur.
    pub log: Vec<String>,
    /// Dernier refus.
    pub error: Option<String>,
    call: Option<Receiver<Seen>>,
    at: Option<Instant>,
    launch: Option<Launch>,
    games: Vec<Child>,
    lines: Option<(Sender<Line>, Receiver<Line>)>,
}

type Line = (Severity, String);
/// Liste relue et journal du serveur suivi.
type Seen = Result<(Value, Vec<String>), String>;

impl Drop for TeamTrials {
    fn drop(&mut self) {
        for game in &mut self.games {
            let _ = game.kill();
            let _ = game.wait();
        }
    }
}

impl TeamTrials {
    /// Une demande est en route.
    #[must_use]
    pub fn busy(&self) -> bool {
        self.call.is_some() || self.launch.is_some()
    }
}

/// Garde les copies les plus récentes ; `keep` ne s'efface jamais.
pub(crate) fn tidy(folder: &Path, keep: &Path) {
    let mut old: Vec<(std::time::SystemTime, PathBuf)> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path() != keep)
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    old.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
    for (_, dir) in old.into_iter().skip(KEEP_COPIES - 1) {
        // Une partie encore ouverte la retient sous Windows : ce sera pour la prochaine fois.
        let _ = std::fs::remove_dir_all(dir);
    }
}

impl EditorState {
    /// Relit la liste, si la dernière lecture date.
    pub fn trials_fresh(&mut self) {
        let trials = &self.team.trials;
        if trials.call.is_none() && trials.at.is_none_or(|t| t.elapsed() > EVERY) {
            self.trials_ask(None);
        }
    }

    /// Fait une demande sur les serveurs de test (méthode, suite de l'adresse), puis relit la
    /// liste.
    pub fn trials_ask(&mut self, action: Option<(&'static str, String, Value)>) {
        self.team.trials.at = Some(Instant::now());
        let (access, id) = match self.team_target(None, false) {
            Ok(x) => x,
            Err(e) => {
                self.team.trials.error = Some(e);
                return;
            }
        };
        if action.is_some() {
            self.team.trials.error = None;
        }
        let watch = self.team.trials.watch;
        let (send, receive) = channel();
        let started = std::thread::Builder::new()
            .name("se_equipe_essais".into())
            .spawn(move || {
                let ask = || {
                    let client = access.client()?;
                    let base = format!("/projects/{id}/trials");
                    if let Some((method, path, body)) = action {
                        client.call(method, &format!("{base}{path}"), Some(&body))?;
                    }
                    let board = client.get(&base)?;
                    let known = |n: &u64| {
                        let mut all = board["servers"].as_array().into_iter().flatten();
                        board["can_manage"] == true && all.any(|t| t["id"] == *n)
                    };
                    let log = match watch.filter(known) {
                        Some(n) => client.get(&format!("{base}/{n}"))?["log"].take(),
                        None => json!([]),
                    };
                    let log = serde_json::from_value(log).unwrap_or_default();
                    Ok::<_, se_team::TeamError>((board, log))
                };
                let _ = send.send(ask().map_err(|e| e.to_string()));
            });
        match started {
            Ok(_) => self.team.trials.call = Some(receive),
            Err(e) => self.team.trials.error = Some(e.to_string()),
        }
    }

    /// Lance le projet partagé sur le serveur d'équipe, dans son état actuel : ce qui est à
    /// l'écran est enregistré et envoyé d'abord.
    ///
    /// # Errors
    /// Projet non partagé, pas de serveur, partie en cours.
    pub fn trial_launch(&mut self, ai: bool, reply: Option<Reply>) -> Result<(), String> {
        self.team_target(None, ai)?;
        if self.team.trials.launch.is_some() {
            return Err("un serveur de test est déjà en train de partir".to_owned());
        }
        let live = !self.live_saved();
        if self.has_unsaved_changes() || live {
            if self.mode() != PlayMode::Edit {
                return Err(
                    "arrêter la partie en cours d'abord : la scène a des changements pas \
                            encore enregistrés"
                        .to_owned(),
                );
            }
            self.save_scene();
            if self.has_unsaved_changes() && !live {
                return Err("la scène n'a pas pu être enregistrée".to_owned());
            }
        }
        if !live {
            self.team_sync("", true, ai, None)?;
        }
        self.team.trials.error = None;
        let saving = live.then(Instant::now);
        self.team.trials.launch = Some(Launch { saving, reply, ai });
        Ok(())
    }

    /// Tout ce qui s'est fait dans la scène en direct est dans le projet.
    fn live_saved(&self) -> bool {
        let settled = self.collab.as_ref().is_none_or(|c| c.settled());
        self.team.live.scene().is_none() || (self.team.live.all_saved() && settled)
    }

    /// La scène en direct est-elle enregistrée ? L'échange peut alors partir.
    fn trial_saving(&mut self) {
        let Some(launch) = &self.team.trials.launch else {
            return;
        };
        let (Some(since), ai) = (launch.saving, launch.ai) else {
            return;
        };
        let started = if self.live_saved() {
            self.team_sync("", true, ai, None)
        } else if since.elapsed() > SAVE_WAIT {
            Err(
                "la scène en direct n'a pas pu être enregistrée pour l'équipe : réessayer une \
                 fois la connexion revenue"
                    .to_owned(),
            )
        } else {
            return;
        };
        if let Some(launch) = &mut self.team.trials.launch {
            launch.saving = None;
        }
        if let Err(e) = started {
            self.trial_synced(Some(e));
        }
    }

    /// L'échange demandé par [`Self::trial_launch`] est fini.
    pub(crate) fn trial_synced(&mut self, problem: Option<String>) {
        let ready = |l: &mut Launch| l.saving.is_none();
        let Some(launch) = self.team.trials.launch.take_if(ready) else {
            return;
        };
        if let Some(e) = problem {
            self.team.trials.error = Some(e.clone());
            if let Some(reply) = launch.reply {
                reply(Err(e));
            }
            return;
        }
        match launch.reply {
            None => self.trials_ask(Some(("POST", String::new(), json!({})))),
            Some(reply) => {
                if let Err(e) = self.trial_call("POST", "", json!({}), launch.ai, reply) {
                    self.team.trials.error = Some(e);
                }
            }
        }
    }

    fn trial_call(
        &mut self,
        method: &'static str,
        path: &str,
        body: Value,
        ai: bool,
        reply: Reply,
    ) -> Result<(), String> {
        let (access, id) = self.team_target(None, ai)?;
        let path = format!("/projects/{id}/trials{path}");
        // La fenêtre, si elle est ouverte, le montre au prochain tour.
        self.team.trials.at = None;
        let body = (method != "GET").then_some(body);
        team_call(access, method, path, body, move |r| {
            reply(r.map(|v| v.to_string()));
        })
    }

    /// Ouvre le jeu sur ce PC et entre sur le serveur `n`, dans la version qui y tourne.
    ///
    /// # Errors
    /// Projet non partagé, jeu introuvable à côté de l'éditeur, échange en cours.
    pub fn trial_join(&mut self, n: u64, ai: bool, reply: Option<Reply>) -> Result<(), String> {
        sibling("client")?;
        self.team_free()?;
        let dir = self.team_dir()?;
        let (access, id) = self.team_target(None, ai)?;
        let name = access.saved.name.clone();
        self.team.trials.error = None;
        let reply = shared_reply(reply);
        self.team.files.start(Work::Join, move |stop, progress| {
            let prepare = || {
                let client = access.client()?;
                let board = client.get(&format!("/projects/{id}/trials"))?;
                let all = board["servers"].as_array().map_or(&[][..], Vec::as_slice);
                let trial = all.iter().find(|t| t["id"] == n && t["phase"] == "open");
                let Some(trial) = trial else {
                    let open: Vec<String> = all
                        .iter()
                        .filter(|t| t["phase"] == "open")
                        .map(|t| t["id"].to_string())
                        .collect();
                    return Err(se_team::TeamError::NotFound(format!(
                        "aucun serveur de test {n} ouvert ; serveurs ouverts : {}",
                        if open.is_empty() {
                            "aucun".to_owned()
                        } else {
                            open.join(", ")
                        }
                    )));
                };
                let version = trial["version"].as_u64().unwrap_or(0);
                let copies = dir.join(".simpleengine/essais");
                let to = copies.join(version.to_string());
                tidy(&copies, &to);
                Shared::open(&dir)?.copy_version(
                    &client,
                    version,
                    &to,
                    &Options {
                        engine: ENGINE,
                        me: &name,
                        message: "",
                        hold: &BTreeSet::new(),
                        live: &BTreeMap::new(),
                        stop,
                        progress,
                    },
                )?;
                let text = |k: &str| trial[k].as_str().unwrap_or_default().to_owned();
                Ok(Ready {
                    dir: to,
                    address: text("address"),
                    password: text("password"),
                    name: name.clone(),
                    id: n,
                })
            };
            let result = prepare();
            answer(
                &reply,
                match &result {
                    Ok(r) => Ok(format!(
                        "le jeu s'ouvre sur ce PC et rejoint le serveur de test {n} ({}) ; ses \
                         messages arrivent dans la console de l'éditeur (get_logs)",
                        r.address
                    )),
                    Err(e) => Err(e.to_string()),
                },
            );
            Done::Joined(result)
        });
        Ok(())
    }

    /// Ouvre la fenêtre du jeu, une fois sa copie prête.
    pub(crate) fn trial_open_game(&mut self, ready: &Ready) -> Result<(), String> {
        let project = OpenProject::load(&ready.dir)?;
        let dir = std::path::absolute(&project.dir).unwrap_or_else(|_| project.dir.clone());
        let mut game = command(sibling("client")?, &dir)
            .args(["--connect", &ready.address, "--password", &ready.password])
            .args(["--name", &ready.name, "--size", "1280x720"])
            .arg("--title")
            .arg(format!(
                "{} — serveur de test {}",
                project.settings.name, ready.id
            ))
            .args(["--filter", &project.settings.filter])
            .arg("--assets")
            .arg(std::path::absolute(project.assets()).unwrap_or_else(|_| project.assets()))
            .spawn()
            .map_err(|e| format!("ouverture du jeu impossible : {e}"))?;
        let (tx, _) = self.team.trials.lines.get_or_insert_with(channel);
        forward(&mut game, "essai", tx);
        self.team.trials.games.push(game);
        self.say(
            Severity::Info,
            format!("jeu ouvert sur le serveur de test {}", ready.id),
        );
        Ok(())
    }

    /// Reçoit les réponses et les messages des parties. À appeler à chaque image.
    pub(crate) fn trials_tick(&mut self) {
        self.trial_saving();
        let trials = &mut self.team.trials;
        match trials.call.as_ref().map(Receiver::try_recv) {
            Some(Ok(result)) => {
                trials.call = None;
                match result {
                    Ok((board, log)) => {
                        trials.board = Some(board);
                        trials.log = log;
                    }
                    Err(e) => trials.error = Some(e),
                }
            }
            Some(Err(TryRecvError::Disconnected)) => trials.call = None,
            _ => {}
        }
        trials
            .games
            .retain_mut(|g| !matches!(g.try_wait(), Ok(Some(_))));
        let lines: Vec<Line> = trials
            .lines
            .iter()
            .flat_map(|(_, rx)| rx.try_iter())
            .collect();
        for (severity, line) in lines {
            self.say(severity, line);
        }
    }

    /// Répond aux outils de [`TRIAL_TOOLS`].
    pub(crate) fn team_trials_tool(
        &mut self,
        tool: &str,
        args: &Map<String, Value>,
        reply: Reply,
    ) -> Result<(), String> {
        let id = args.get("id").and_then(Value::as_u64);
        let need = || id.ok_or("donner `id`, le numéro du serveur (voir team_test_servers)");
        let (method, path, body) = match tool {
            "team_test_servers" => {
                let path = id.map(|n| format!("/{n}")).unwrap_or_default();
                ("GET", path, Value::Null)
            }
            "team_test_restart" => ("POST", format!("/{}/restart", need()?), json!({})),
            "team_test_stop" => ("DELETE", format!("/{}", need()?), json!({})),
            "team_test_join" => return self.trial_join(need()?, true, Some(reply)),
            _ => match args.get("version").and_then(Value::as_u64) {
                Some(n) => ("POST", String::new(), json!({ "version": n })),
                None => return self.trial_launch(true, Some(reply)),
            },
        };
        self.trial_call(method, &path, body, true, reply)
    }
}
