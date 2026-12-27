//! Phase 221 : lien de l'éditeur avec un serveur d'équipe.
//!
//! Tout passe par le réseau sur d'autres fils : l'éditeur ne l'attend jamais. Le mot de passe
//! part au serveur et n'est gardé nulle part ; seul le jeton reste, dans le dossier de la
//! personne. Les IA voient l'état et les projets, jamais le mot de passe ni le jeton.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use se_team::TeamError;
use se_team::client::{Invitation, SavedConnection, ServerAddress, TeamClient, probe};
use serde_json::{Map, Value, json};

use crate::team_bugs::TeamBugs;
use crate::team_files::{Access, TeamFiles};
use crate::team_live::TeamLive;
use crate::team_trials::TeamTrials;

/// Outils MCP dont la réponse vient du serveur d'équipe.
pub const ONLINE_TOOLS: [&str; 26] = [
    "team_status",
    "team_project_create",
    "team_project_open",
    "team_project_send",
    "team_sync",
    "team_history",
    "team_restore",
    "team_version_name",
    "team_work",
    "team_reserve",
    "team_release",
    "team_ask_place",
    "team_answer",
    "team_note",
    "team_test_servers",
    "team_test_start",
    "team_test_restart",
    "team_test_stop",
    "team_test_join",
    "team_media_add",
    "team_demos",
    "team_demo_prepare",
    "team_bugs",
    "team_bug_open",
    "team_bug_state",
    "team_bug_report",
];
/// Script d'installation, joint à chaque version publiée.
pub const INSTALL_URL: &str =
    "https://github.com/ThomasGJack/SimpleEngine/releases/latest/download/equipe.sh";
/// Fichier de la connexion, dans le dossier de la personne.
pub const CONNECTION_FILE: &str = "equipe.json";
/// Temps entre deux lectures des projets quand la fenêtre est ouverte.
const REFRESH: Duration = Duration::from_secs(20);

/// Ce que la fenêtre doit demander à la personne avant d'aller plus loin.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Ask {
    /// Rien.
    #[default]
    Nothing,
    /// Première connexion à ce serveur : comparer son empreinte.
    Fingerprint(ServerAddress, String),
    /// Le compte demande le code du téléphone.
    Code,
}

/// Comment entrer sur le serveur.
#[derive(Debug, Clone)]
pub enum Entry {
    /// Lien reçu et mot de passe choisi.
    Invitation(Invitation, String),
    /// Compte existant : nom, mot de passe, code du téléphone (vide sinon).
    Account(String, String, String),
}

/// Ouverture de la fenêtre demandée par une IA, champs remplis.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct OpenTeam {
    /// Lien d'invitation, ou adresse du serveur.
    pub link: Option<String>,
    /// Assistant d'installation : compte et machine Linux.
    pub install: Option<(String, String)>,
}

enum Done {
    Probed(ServerAddress, Result<String, TeamError>),
    Entered(Box<Result<(TeamClient, SavedConnection, Value), TeamError>>),
    Read(Box<Result<(TeamClient, Value), TeamError>>),
    Left(Result<(), TeamError>),
}

/// Lien avec le serveur d'équipe.
pub struct TeamLink {
    file: PathBuf,
    saved: Option<SavedConnection>,
    client: Option<TeamClient>,
    view: Option<Value>,
    /// Empreinte acceptée par la personne, pour cette adresse.
    trusted: Option<(ServerAddress, String)>,
    job: Option<Receiver<Done>>,
    read_at: Option<Instant>,
    /// Dernière erreur, à montrer dans la fenêtre.
    pub error: Option<String>,
    /// Question en attente.
    pub ask: Ask,
    /// Ouverture demandée par un outil MCP.
    pub open: Option<OpenTeam>,
    /// Fichiers du projet ouvert (phase 222).
    pub files: TeamFiles,
    /// Scène en direct et « Qui fait quoi » (phase 223).
    pub live: TeamLive,
    /// Serveurs de test (phase 224).
    pub trials: TeamTrials,
    /// Démos et bugs signalés (phase 225).
    pub bugs: TeamBugs,
}

fn this_device() -> String {
    std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .or_else(|_| std::fs::read_to_string("/etc/hostname"))
        .map_or_else(
            |_| "SimpleEngine".to_owned(),
            |n| format!("SimpleEngine sur {}", n.trim()),
        )
}

/// Compte et projets, d'un seul coup.
fn read(client: &TeamClient) -> Result<Value, TeamError> {
    let mut view = client.get("/me")?;
    view["projects"] = client.get("/projects")?["projects"].take();
    Ok(view)
}

fn load(file: &Path) -> Result<Option<SavedConnection>, String> {
    match std::fs::read_to_string(file) {
        Ok(text) => serde_json::from_str(&text).map(Some).map_err(|e| {
            format!(
                "« {} » illisible : {e}. Se connecter à nouveau.",
                file.display()
            )
        }),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("« {} » illisible : {e}", file.display())),
    }
}

/// Écrit le jeton dans un fichier que seule la personne peut lire.
fn store(file: &Path, saved: &SavedConnection) -> Result<(), String> {
    use std::io::Write as _;
    let write = || -> std::io::Result<()> {
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let new = file.with_extension("nouveau");
        // Un reste d'écriture interrompue pourrait avoir d'autres droits.
        match std::fs::remove_file(&new) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            options.mode(0o600);
        }
        let mut out = options.open(&new)?;
        out.write_all(serde_json::to_string_pretty(saved)?.as_bytes())?;
        out.sync_all()?;
        std::fs::rename(&new, file)
    };
    write().map_err(|e| {
        format!(
            "connexion non gardée, il faudra se reconnecter au prochain lancement : « {} » : {e}",
            file.display()
        )
    })
}

impl TeamLink {
    /// Lien dont la connexion est gardée dans `file`.
    #[must_use]
    pub fn new(file: PathBuf) -> Self {
        let (saved, error) = match load(&file) {
            Ok(saved) => (saved, None),
            Err(e) => (None, Some(e)),
        };
        Self {
            file,
            saved,
            client: None,
            view: None,
            trusted: None,
            job: None,
            read_at: None,
            error,
            ask: Ask::Nothing,
            open: None,
            files: TeamFiles::default(),
            live: TeamLive::default(),
            trials: TeamTrials::default(),
            bugs: TeamBugs::default(),
        }
    }

    /// De quoi parler au serveur depuis un autre fil.
    pub(crate) fn access(&self, ai: bool) -> Option<Access> {
        Some(Access::new(self.client.clone(), self.saved.clone()?, ai))
    }

    /// La connexion ne répond plus : la prochaine demande en ouvre une autre, et dit si le jeton
    /// ne vaut plus rien.
    pub(crate) fn lost_connection(&mut self) {
        self.client = None;
        self.read_at = None;
    }

    /// Serveur et compte gardés.
    #[must_use]
    pub fn saved(&self) -> Option<&SavedConnection> {
        self.saved.as_ref()
    }

    /// Compte et projets lus en dernier.
    #[must_use]
    pub fn view(&self) -> Option<&Value> {
        self.view.as_ref()
    }

    /// Une demande est en route.
    #[must_use]
    pub fn busy(&self) -> bool {
        self.job.is_some()
    }

    fn start(&mut self, work: impl FnOnce() -> Done + Send + 'static) {
        let (send, receive) = channel();
        let started = std::thread::Builder::new()
            .name("se_equipe".into())
            .spawn(move || {
                let _ = send.send(work());
            });
        match started {
            Ok(_) => self.job = Some(receive),
            Err(e) => self.error = Some(format!("fil « se_equipe » : {e}")),
        }
    }

    /// Demande son empreinte à un serveur jamais vu.
    pub fn probe(&mut self, address: ServerAddress) {
        self.error = None;
        self.ask = Ask::Nothing;
        self.start(move || {
            let found = probe(&address);
            Done::Probed(address, found)
        });
    }

    /// La personne a reconnu l'empreinte affichée (`true`), ou renonce.
    pub fn answer_fingerprint(&mut self, yes: bool) {
        if let Ask::Fingerprint(address, found) = std::mem::take(&mut self.ask)
            && yes
        {
            self.trusted = Some((address, found));
        }
    }

    /// Empreinte déjà acceptée pour cette adresse.
    #[must_use]
    pub fn trusted(&self, address: &ServerAddress) -> Option<&str> {
        self.trusted
            .as_ref()
            .filter(|(a, _)| a == address)
            .map(|(_, f)| f.as_str())
    }

    /// Entre sur le serveur `address`, dont l'empreinte doit être `fingerprint`.
    pub fn enter(&mut self, address: ServerAddress, fingerprint: String, entry: Entry) {
        self.error = None;
        self.ask = Ask::Nothing;
        self.start(move || {
            let enter = || {
                let mut client = TeamClient::connect(&address, &fingerprint)?;
                let device = this_device();
                let saved = match entry {
                    Entry::Invitation(i, password) => client.accept(&i.code, &password, &device)?,
                    Entry::Account(name, password, code) => {
                        client.sign_in(&name, &password, &code, &device)?
                    }
                };
                let view = read(&client)?;
                Ok((client, saved, view))
            };
            Done::Entered(Box::new(enter()))
        });
    }

    /// Relit le compte et les projets.
    pub fn refresh(&mut self) {
        let (Some(saved), None) = (self.saved.clone(), &self.job) else {
            return;
        };
        self.read_at = Some(Instant::now());
        let client = self.client.clone();
        self.start(move || {
            let read = || {
                let client = match client {
                    Some(c) => c,
                    None => TeamClient::resume(&saved)?,
                };
                let view = read(&client)?;
                Ok((client, view))
            };
            Done::Read(Box::new(read()))
        });
    }

    /// Relit de temps en temps, tant que la fenêtre est ouverte.
    pub fn keep_fresh(&mut self) {
        if self.read_at.is_none_or(|t| t.elapsed() > REFRESH) {
            self.refresh();
        }
    }

    /// Oublie la connexion ici, puis prévient le serveur que ce jeton ne sert plus.
    pub fn sign_out(&mut self) {
        let Some(saved) = self.saved.clone() else {
            return;
        };
        self.forget();
        self.start(move || {
            Done::Left(
                TeamClient::resume(&saved)
                    .and_then(|c| c.call("DELETE", "/session", None))
                    .map(|_| ()),
            )
        });
    }

    fn forget(&mut self) {
        self.saved = None;
        self.client = None;
        self.view = None;
        self.read_at = None;
        match std::fs::remove_file(&self.file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                self.error = Some(format!("« {} » non effacé : {e}", self.file.display()));
            }
            _ => {}
        }
    }

    fn failed(&mut self, e: &TeamError) {
        // Un accès retiré ou périmé ne reviendra pas tout seul.
        if matches!(e, TeamError::SignedOut(_)) && self.saved.is_some() {
            self.forget();
        }
        // Le serveur a pu redémarrer ou changer d'adresse IP : la prochaine demande se relie.
        self.client = None;
        self.error = Some(e.to_string());
    }

    /// Reçoit les réponses. `true` si la personne vient d'entrer sur le serveur.
    pub fn poll(&mut self) -> bool {
        let done = match self.job.as_ref().map(Receiver::try_recv) {
            Some(Ok(done)) => done,
            Some(Err(TryRecvError::Disconnected)) => {
                self.job = None;
                self.error = Some("demande au serveur interrompue".to_owned());
                return false;
            }
            Some(Err(TryRecvError::Empty)) | None => return false,
        };
        self.job = None;
        match done {
            Done::Probed(address, Ok(found)) => self.ask = Ask::Fingerprint(address, found),
            Done::Probed(_, Err(e)) => self.error = Some(e.to_string()),
            Done::Entered(result) => match *result {
                Ok((client, saved, view)) => {
                    self.error = store(&self.file, &saved).err();
                    self.saved = Some(saved);
                    self.client = Some(client);
                    self.view = Some(view);
                    self.read_at = Some(Instant::now());
                    return true;
                }
                Err(e) if TeamClient::needs_code(&e) => self.ask = Ask::Code,
                Err(e) => self.error = Some(e.to_string()),
            },
            Done::Read(result) => match *result {
                Ok((client, view)) => {
                    self.error = None;
                    self.client = Some(client);
                    self.view = Some(view);
                }
                Err(e) => self.failed(&e),
            },
            Done::Left(Ok(()) | Err(TeamError::SignedOut(_))) => {}
            Done::Left(Err(e)) => {
                self.error = Some(format!(
                    "déconnecté sur ce PC, mais le serveur n'a pas pu être prévenu ({e}) : \
                     l'appareil reste dans « Mon compte » du panneau, où il se retire"
                ));
            }
        }
        false
    }

    /// Répond à un outil de [`ONLINE_TOOLS`] sur un autre fil. Les demandes sont signalées au
    /// serveur comme venant d'une IA, qui a au plus les droits que la personne lui laisse.
    /// `files` : partage du projet ouvert, joint à `team_status`.
    pub fn answer(
        &self,
        tool: &str,
        args: &Map<String, Value>,
        files: Value,
        reply: impl FnOnce(Result<String, String>) + Send + 'static,
    ) {
        let Some(saved) = self.saved.clone() else {
            reply(Err(
                "aucun serveur d'équipe : la personne se connecte elle-même (menu Fichier, \
                 Serveur d'équipe). team_connect ouvre la fenêtre avec un lien ou une adresse, \
                 team_install_command donne la commande pour créer un serveur"
                    .to_owned(),
            ));
            return;
        };
        let text = |k: &str| args.get(k).and_then(Value::as_str).unwrap_or("").to_owned();
        let project = (tool == "team_project_create")
            .then(|| json!({ "name": text("name"), "description": text("description") }));
        let client = self.client.clone();
        let ask = move || -> Result<Value, TeamError> {
            let client = match client {
                Some(c) => c,
                None => TeamClient::resume(&saved)?,
            }
            .for_ai();
            if let Some(project) = project {
                return client.call("POST", "/projects", Some(&project));
            }
            let mut view = read(&client)?;
            view["server"] = json!(saved.address.to_string());
            view["files"] = files;
            view["panel"] = json!(format!("https://{}/", saved.address));
            Ok(view)
        };
        // Un fil qui ne démarre pas perd la réponse : l'appelant reçoit alors « sans réponse ».
        let _ = std::thread::Builder::new()
            .name("se_equipe_ia".into())
            .spawn(move || reply(ask().map(|v| v.to_string()).map_err(|e| e.to_string())));
    }
}

/// Machine où installer un serveur d'équipe : compte et adresse, vérifiés parce qu'ils entrent
/// dans une commande.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallTarget {
    user: String,
    host: String,
}

impl InstallTarget {
    /// Vérifie le compte et l'adresse.
    ///
    /// # Errors
    /// Nom ou adresse avec d'autres caractères que ceux d'un compte ou d'une machine.
    pub fn new(user: &str, host: &str) -> Result<Self, String> {
        let (user, host) = (user.trim(), host.trim());
        let plain = |t: &str, more: &str| {
            t.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
                && t.len() <= 253
                && t.chars()
                    .all(|c| c.is_ascii_alphanumeric() || more.contains(c))
        };
        if !plain(user, "_-.") {
            return Err(format!(
                "compte « {user} » incompris : le nom utilisé pour se connecter au serveur, \
                 comme root, debian ou ubuntu"
            ));
        }
        if !plain(host, ".-:") {
            return Err(format!(
                "adresse « {host} » incomprise : l'IP ou le nom du serveur Linux, comme 51.15.1.2"
            ));
        }
        Ok(Self {
            user: user.to_owned(),
            host: host.to_owned(),
        })
    }

    /// Commande à lancer depuis ce PC, par l'`ssh` du système.
    #[must_use]
    pub fn command(&self) -> String {
        format!(
            "ssh -t {}@{} \"{}\"",
            self.user,
            self.host,
            install_command()
        )
    }

    /// Ouvre un terminal qui lance la commande. C'est `ssh` qui demande la clé ou le mot de
    /// passe : SimpleEngine ne les voit pas.
    ///
    /// # Errors
    /// Aucun terminal trouvé : la commande reste à copier.
    pub fn open_terminal(&self) -> Result<(), String> {
        #[cfg(windows)]
        let tries = {
            use std::os::windows::process::CommandExt as _;
            // Une vraie console, qui reste ouverte : le lien du panneau s'y lit.
            const CREATE_NEW_CONSOLE: u32 = 0x10;
            let place = format!("{}@{}", self.user, self.host);
            let mut cmd = Command::new("cmd");
            cmd.args(["/K", "ssh", "-t", &place, &install_command()])
                .creation_flags(CREATE_NEW_CONSOLE);
            [cmd]
        };
        #[cfg(target_os = "macos")]
        let tries = {
            let script = self.command().replace('\\', "\\\\").replace('"', "\\\"");
            let mut osascript = Command::new("osascript");
            osascript.args([
                "-e",
                &format!("tell application \"Terminal\" to do script \"{script}\""),
                "-e",
                "tell application \"Terminal\" to activate",
            ]);
            [osascript]
        };
        #[cfg(not(any(windows, target_os = "macos")))]
        let tries = {
            // La fenêtre reste ouverte : le lien du panneau s'y lit.
            let line = format!(
                "{}; printf '\\nEntrée pour fermer '; read -r _",
                self.command()
            );
            [
                ("x-terminal-emulator", "-e"),
                ("gnome-terminal", "--"),
                ("konsole", "-e"),
                ("xfce4-terminal", "-x"),
                ("xterm", "-e"),
            ]
            .map(|(name, flag)| {
                let mut terminal = Command::new(name);
                terminal
                    .args([flag, "sh", "-c", &line])
                    .stdin(std::process::Stdio::null());
                terminal
            })
        };
        for mut command in tries {
            if command.spawn().is_ok() {
                return Ok(());
            }
        }
        Err("aucun terminal trouvé : copier la commande et la lancer soi-même".to_owned())
    }
}

/// Commande à lancer sur le serveur Linux.
#[must_use]
pub fn install_command() -> String {
    format!("curl -fsSL {INSTALL_URL} | sudo sh")
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn a_machine_name_cannot_carry_another_command() {
        let ok = InstallTarget::new(" debian ", "51.15.1.2").unwrap();
        assert!(ok.command().starts_with("ssh -t debian@51.15.1.2 \"curl "));
        for (user, host) in [
            ("root", "-oProxyCommand=calc"),
            ("root", "a;reboot"),
            ("root", "a b"),
            ("-l", "51.15.1.2"),
            ("ro\"ot", "51.15.1.2"),
            ("root", ""),
            ("", "51.15.1.2"),
            ("root", "a&calc"),
        ] {
            assert!(InstallTarget::new(user, host).is_err(), "{user}@{host}");
        }
    }

    #[test]
    fn the_token_is_kept_for_the_person_only() {
        let dir = std::env::temp_dir().join(format!("se_equipe_jeton_{}", std::process::id()));
        let file = dir.join("connexion.json");
        let saved = SavedConnection {
            address: ServerAddress::parse("127.0.0.1:8443").unwrap(),
            fingerprint: "ab".repeat(32),
            name: "Léa".into(),
            token: "secret".into(),
        };
        store(&file, &saved).unwrap();
        store(&file, &saved).unwrap();
        assert_eq!(TeamLink::new(file.clone()).saved(), Some(&saved));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(&file).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        std::fs::write(&file, "{").unwrap();
        assert!(TeamLink::new(file).error.unwrap().contains("illisible"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
