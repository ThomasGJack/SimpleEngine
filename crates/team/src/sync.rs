//! Copie d'un projet partagé sur ce PC, et ses échanges avec le serveur.
//!
//! Le dossier du projet reste un dossier normal : on y travaille hors ligne, avec n'importe quel
//! outil. `.simpleengine/equipe.json` retient l'état du dernier échange, ce qui permet de
//! comparer trois versions de chaque fichier : la dernière commune, la mienne et celle du
//! serveur. Un seul côté a changé : l'autre suit. Les deux ont changé : la mienne est rangée dans
//! `conflits/`, celle du serveur prend sa place, et les deux sont partagées.
//!
//! Rien n'est écrasé sans être ailleurs : ce qui est remplacé ou effacé ici est dans l'historique
//! du serveur, ou dans `conflits/`.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::client::TeamClient;
use crate::roles::{Permission, Role};
use crate::share::{
    CHUNK, Change, Commit, FileRef, Files, MAX_FILES, SMALL_FILE, check_engine, check_path,
    hash_file, ignored, suspect, unpack,
};
use crate::work::Target;
use crate::{TeamError, share};

/// Dossier privé du projet, jamais partagé.
const PRIVATE_DIR: &str = ".simpleengine";
const LINK_FILE: &str = "equipe.json";
const COPIES_FILE: &str = "direct.json";
const LOCK_FILE: &str = "equipe.lock";
const RECEIVED_DIR: &str = "recu";
/// Versions qui se sont croisées. Hors de `assets/` et `resources/` : le jeu ne les charge pas.
pub const CONFLICTS_DIR: &str = "conflits";
/// Un fichier modifié il y a moins longtemps peut encore changer sans que sa date bouge.
const FRESH: Duration = Duration::from_secs(2);
/// Échanges refaits quand quelqu'un d'autre passe avant.
const TRIES: usize = 6;

type Res<T> = Result<T, TeamError>;

fn invalid<T>(m: impl Into<String>) -> Res<T> {
    Err(TeamError::Invalid(m.into()))
}

/// Fichier déjà lu : son empreinte sert tant que sa taille et sa date ne bougent pas.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Seen {
    hash: String,
    size: u64,
    /// Nanosecondes Unix.
    time: u64,
    /// Lu assez longtemps après sa dernière modification.
    sure: bool,
    /// Pourquoi il ressemble à un secret.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    suspect: Option<String>,
}

/// Ce que retient le dossier (aucun secret).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Link {
    server: String,
    project: String,
    name: String,
    version: u64,
    #[serde(default)]
    seal: String,
    /// Fichiers du serveur à cette version.
    remote: Files,
    /// Dernière version commune, là où elle n'est pas celle du serveur.
    #[serde(default)]
    late: BTreeMap<String, Option<FileRef>>,
    /// Dernier envoi : si la réponse s'est perdue, ce qui revient du serveur est à moi.
    #[serde(default)]
    sending: BTreeMap<String, Option<FileRef>>,
    #[serde(default)]
    seen: BTreeMap<String, Seen>,
    /// Fichiers qui ressemblent à un secret, mais qu'on a choisi d'envoyer.
    #[serde(default)]
    accepted: BTreeSet<String>,
}

impl Link {
    fn base(&self, path: &str) -> Option<&FileRef> {
        match self.late.get(path) {
            Some(f) => f.as_ref(),
            None => self.remote.get(path),
        }
    }

    fn set_base(&mut self, path: &str, base: Option<FileRef>) {
        if self.remote.get(path) == base.as_ref() {
            self.late.remove(path);
        } else {
            self.late.insert(path.to_owned(), base);
        }
    }

    fn set_remote(&mut self, path: &str, to: Option<FileRef>) {
        let base = self.base(path).cloned();
        match to {
            Some(f) => self.remote.insert(path.to_owned(), f),
            None => self.remote.remove(path),
        };
        self.set_base(path, base);
    }
}

/// Fichier laissé de côté, et pourquoi.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Aside {
    /// Chemin dans le projet.
    pub path: String,
    /// Raison lisible.
    pub why: String,
}

/// Ce qui partirait si on envoyait ce dossier.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Report {
    /// Fichiers à envoyer.
    pub files: usize,
    /// Octets à envoyer.
    pub bytes: u64,
    /// Les plus gros, pour vérifier d'un coup d'œil.
    pub biggest: Vec<(String, u64)>,
    /// Laissés de côté (un dossier entier compte pour un).
    pub ignored: Vec<Aside>,
    /// Ressemblent à un secret : envoyés seulement si on le demande.
    pub suspects: Vec<Aside>,
    /// Nom impossible sur un des systèmes : à renommer pour les partager.
    pub refused: Vec<Aside>,
}

/// Avancement d'un échange.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Progress {
    /// Étape en cours.
    pub step: Step,
    /// Octets faits.
    pub done: u64,
    /// Octets à faire.
    pub total: u64,
}

/// Étape d'un échange.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Step {
    /// Lecture du dossier.
    #[default]
    Reading,
    /// Fichiers qui arrivent.
    Receiving,
    /// Fichiers qui partent.
    Sending,
}

/// Réglages d'un échange.
pub struct Options<'a> {
    /// Version de cet éditeur.
    pub engine: &'a str,
    /// Nom affiché sur les versions mises de côté.
    pub me: &'a str,
    /// Phrase qui décrit les changements, ou vide.
    pub message: &'a str,
    /// Fichiers ouverts avec des changements pas encore enregistrés : ne pas y toucher.
    pub hold: &'a BTreeSet<String>,
    /// Scènes ouvertes en direct ici.
    pub live: &'a BTreeMap<String, Live>,
    /// Passe à `true` pour arrêter ; l'échange suivant reprend.
    pub stop: &'a AtomicBool,
    /// Suit l'avancement.
    pub progress: &'a dyn Fn(Progress),
}

/// Fichier d'une scène ouverte en direct : ses changements passent par le salon, pas par ici.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Live {
    /// Cet éditeur vient de l'enregistrer pour tous, jusqu'à ce changement : sa version remplace
    /// celle du serveur, qu'elle contient déjà.
    Writer(u64),
    /// Un autre l'enregistre : prendre sa version dès qu'elle arrive. Celle d'ici n'a rien de
    /// plus que le salon.
    Follow,
    /// Sur le point d'entrer : si d'autres y sont déjà, une version changée ici à part est rangée
    /// dans `conflits/`.
    Enter,
}

/// Résultat d'un échange.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Outcome {
    /// Version du projet sur le serveur.
    pub version: u64,
    /// Fichiers envoyés (ou supprimés chez les autres).
    pub sent: Vec<String>,
    /// Fichiers reçus (ou supprimés ici).
    pub received: Vec<String>,
    /// Fichiers changés des deux côtés, et où ma version est rangée.
    pub conflicts: Vec<(String, String)>,
    /// Changements d'ici qui ne partent pas, et pourquoi.
    pub kept_here: Vec<Aside>,
    /// Changements du serveur qui attendent, et pourquoi.
    pub waiting: Vec<Aside>,
}

/// État du projet sur le serveur.
#[derive(Deserialize)]
struct State {
    engine: String,
    role: Role,
    /// Fichiers et dossiers occupés par d'autres, et pourquoi.
    #[serde(default)]
    closed: BTreeMap<String, String>,
    /// Scènes ouvertes en direct.
    #[serde(default)]
    open: BTreeSet<String>,
}

impl State {
    fn closed(&self, path: &str) -> Option<&String> {
        self.closed
            .iter()
            .find(|(area, _)| Target::file(area.as_str()).covers(path))
            .map(|(_, why)| why)
    }
}

struct Scan {
    files: Files,
    ignored: Vec<Aside>,
    refused: Vec<Aside>,
    /// Fichiers qui changent pendant la lecture, ou illisibles : laissés tranquilles ce tour-ci.
    busy: BTreeMap<String, String>,
    seen: BTreeMap<String, Seen>,
}

fn nanos(meta: &fs::Metadata) -> u64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| u64::try_from(d.as_nanos()).unwrap_or(u64::MAX))
}

/// Lit un dossier : empreinte de chaque fichier partageable.
fn scan(
    root: &Path,
    before: &BTreeMap<String, Seen>,
    stop: &AtomicBool,
    progress: &dyn Fn(Progress),
) -> Res<Scan> {
    let mut out = Scan {
        files: Files::new(),
        ignored: Vec::new(),
        refused: Vec::new(),
        busy: BTreeMap::new(),
        seen: BTreeMap::new(),
    };
    let mut found: Vec<(String, u64, u64)> = Vec::new();
    let mut names: HashMap<String, String> = HashMap::new();
    let mut dirs = vec![String::new()];
    while let Some(dir) = dirs.pop() {
        let here = root.join(&dir);
        let list = fs::read_dir(&here).map_err(|e| TeamError::file(&here, e))?;
        for entry in list {
            let entry = entry.map_err(|e| TeamError::file(&here, e))?;
            let kind = entry.file_type().map_err(|e| TeamError::file(&here, e))?;
            let shown = entry.file_name().to_string_lossy().into_owned();
            let path = if dir.is_empty() {
                shown
            } else {
                format!("{dir}/{shown}")
            };
            if entry.file_name().to_str().is_none() {
                let why = "nom illisible".to_owned();
                out.refused.push(Aside { path, why });
                continue;
            }
            if kind.is_symlink() {
                let why = "raccourci vers un autre endroit du PC".to_owned();
                out.ignored.push(Aside { path, why });
            } else if kind.is_dir() {
                // `x` : un dossier se juge par ce qu'il contiendrait.
                match ignored(&format!("{path}/x")) {
                    Some(why) => out.ignored.push(Aside {
                        path: format!("{path}/"),
                        why: why.to_owned(),
                    }),
                    None => dirs.push(path),
                }
            } else if let Some(why) = ignored(&path) {
                let why = why.to_owned();
                out.ignored.push(Aside { path, why });
            } else if let Err(why) = check_path(&path) {
                out.refused.push(Aside { path, why });
            } else if let Some(other) = names.insert(path.to_lowercase(), path.clone()) {
                let why = format!("même nom que « {other} » sous Windows");
                out.refused.push(Aside { path, why });
            } else if let Ok(meta) = entry.metadata() {
                found.push((path, meta.len(), nanos(&meta)));
            }
        }
    }
    if found.len() > MAX_FILES {
        return invalid(format!(
            "ce dossier contient {} fichiers ; un projet partagé en accepte {MAX_FILES}",
            found.len()
        ));
    }
    let known = |path: &str, size: u64, time: u64| {
        before
            .get(path)
            .filter(|s| s.sure && s.size == size && s.time == time)
    };
    let total = found
        .iter()
        .filter(|(p, s, t)| known(p, *s, *t).is_none())
        .map(|(_, s, _)| s)
        .sum();
    let mut done = 0;
    for (path, size, time) in found {
        if let Some(seen) = known(&path, size, time) {
            let hash = seen.hash.clone();
            out.seen.insert(path.clone(), seen.clone());
            out.files.insert(path, FileRef { hash, size });
            continue;
        }
        stopped(stop)?;
        let step = Step::Reading;
        progress(Progress { step, done, total });
        let file = root.join(&path);
        let (f, start) = match hash_file(&file) {
            Ok(x) => x,
            Err(e) => {
                out.busy
                    .insert(path, format!("illisible pour l'instant : {e}"));
                continue;
            }
        };
        done += size;
        let after = fs::metadata(&file).ok();
        let same = after.is_some_and(|m| m.len() == f.size && f.size == size && nanos(&m) == time);
        if !same {
            out.busy
                .insert(path, "en train d'être écrit par un programme".to_owned());
            continue;
        }
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        let now = now.map_or(0, |d| u64::try_from(d.as_nanos()).unwrap_or(u64::MAX));
        let seen = Seen {
            hash: f.hash.clone(),
            size,
            time,
            sure: now.saturating_sub(time) > u64::try_from(FRESH.as_nanos()).unwrap_or(u64::MAX),
            suspect: suspect(&path, &start).map(str::to_owned),
        };
        out.seen.insert(path.clone(), seen);
        out.files.insert(path, f);
    }
    out.ignored.sort();
    out.refused.sort();
    Ok(out)
}

fn stopped(stop: &AtomicBool) -> Res<()> {
    if stop.load(Ordering::Relaxed) {
        return Err(TeamError::Network(
            "échange arrêté : il reprendra où il en était".to_owned(),
        ));
    }
    Ok(())
}

/// Dit ce qui partirait en envoyant ce dossier, sans rien envoyer ni modifier.
///
/// # Errors
/// Dossier illisible, ou trop de fichiers.
pub fn examine(root: &Path, stop: &AtomicBool, progress: &dyn Fn(Progress)) -> Res<Report> {
    let scan = scan(root, &BTreeMap::new(), stop, progress)?;
    if let Some((path, why)) = scan.busy.into_iter().next() {
        return invalid(format!("« {path} » : {why}. Réessayer."));
    }
    let mut biggest: Vec<(String, u64)> = scan
        .files
        .iter()
        .map(|(p, f)| (p.clone(), f.size))
        .collect();
    biggest.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    biggest.truncate(5);
    let suspects = scan
        .seen
        .iter()
        .filter_map(|(path, s)| {
            Some(Aside {
                path: path.clone(),
                why: s.suspect.clone()?,
            })
        })
        .collect();
    Ok(Report {
        files: scan.files.len(),
        bytes: scan.files.values().map(|f| f.size).sum(),
        biggest,
        ignored: scan.ignored,
        suspects,
        refused: scan.refused,
    })
}

/// Projet partagé présent sur ce PC.
pub struct Shared {
    root: PathBuf,
    link: Link,
    /// Deux éditeurs ouverts sur le même dossier n'échangent pas en même temps.
    _lock: fs::File,
}

/// Ce qu'on sait du lien d'un dossier sans rien ouvrir d'autre.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Linked {
    /// Adresse du serveur.
    pub server: String,
    /// Identifiant du projet.
    pub project: String,
    /// Nom du projet.
    pub name: String,
    /// Dernière version échangée.
    pub version: u64,
}

fn link_path(root: &Path) -> PathBuf {
    root.join(PRIVATE_DIR).join(LINK_FILE)
}

fn read_copies(root: &Path) -> BTreeMap<String, String> {
    fs::read(root.join(PRIVATE_DIR).join(COPIES_FILE))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// Retient que le fichier `path` de `root`, d'empreinte `hash`, est la copie d'une scène en
/// direct : tout ce qu'il contient est déjà sur le serveur, il ne donnera jamais de conflit.
///
/// # Errors
/// Dossier privé du projet impossible à écrire.
pub fn note_live_copy(root: &Path, path: &str, hash: &str) -> Res<()> {
    let file = root.join(PRIVATE_DIR).join(COPIES_FILE);
    let mut all = read_copies(root);
    all.insert(path.to_owned(), hash.to_owned());
    let bytes = serde_json::to_vec(&all).map_err(|e| TeamError::file(&file, e))?;
    se_core::write_atomic(&file, &bytes).map_err(|e| TeamError::file(&file, e))
}

fn read_link(root: &Path) -> Res<Option<Link>> {
    let path = link_path(root);
    match fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|e| TeamError::file(&path, e)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(TeamError::file(&path, e)),
    }
}

/// Dit si ce dossier est la copie d'un projet partagé, et duquel.
///
/// # Errors
/// Fichier de lien illisible.
pub fn linked(root: &Path) -> Res<Option<Linked>> {
    Ok(read_link(root)?.map(|l| Linked {
        server: l.server,
        project: l.project,
        name: l.name,
        version: l.version,
    }))
}

/// Oublie le lien d'un dossier : il redevient un projet normal, avec tous ses fichiers.
///
/// # Errors
/// Fichier qui ne s'efface pas, ou échange en cours.
pub fn unlink(root: &Path) -> Res<()> {
    let _lock = lock(root)?;
    let path = link_path(root);
    match fs::remove_file(&path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(TeamError::file(&path, e)),
        _ => Ok(()),
    }
}

fn lock(root: &Path) -> Res<fs::File> {
    let dir = root.join(PRIVATE_DIR);
    fs::create_dir_all(&dir).map_err(|e| TeamError::file(&dir, e))?;
    let path = dir.join(LOCK_FILE);
    let file = fs::File::create(&path).map_err(|e| TeamError::file(&path, e))?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(_) => Err(TeamError::Conflict(
            "un échange est déjà en cours pour ce projet, ici ou dans un autre éditeur".to_owned(),
        )),
    }
}

impl Shared {
    /// Reprend le projet partagé de ce dossier.
    ///
    /// # Errors
    /// Dossier qui n'est pas partagé, ou échange déjà en cours.
    pub fn open(root: &Path) -> Res<Self> {
        let lock = lock(root)?;
        let link = read_link(root)?.ok_or_else(|| {
            TeamError::NotFound(format!(
                "{} n'est pas un projet partagé avec un serveur d'équipe",
                root.display()
            ))
        })?;
        Ok(Self {
            root: root.to_owned(),
            link,
            _lock: lock,
        })
    }

    /// Prépare l'envoi d'un projet de ce PC vers le projet vide `id` du serveur. Le dossier
    /// d'origine reste en place et devient la copie partagée. Rappelée après une coupure,
    /// l'envoi reprend.
    ///
    /// # Errors
    /// Dossier déjà partagé ailleurs, ou projet du serveur qui a déjà des fichiers.
    pub fn send(root: &Path, client: &TeamClient, id: &str, name: &str) -> Res<Self> {
        let lock = lock(root)?;
        if let Some(link) = same_link(root, client, id)? {
            return Ok(Self {
                root: root.to_owned(),
                link,
                _lock: lock,
            });
        }
        let state = client.call("GET", &format!("/projects/{id}/state"), None)?;
        if state["version"].as_u64() != Some(0) {
            return invalid(format!(
                "« {name} » a déjà des fichiers sur le serveur : ils ne seront pas écrasés. \
                 Créer un projet avec un autre nom."
            ));
        }
        Self::start(root, lock, client, id, name)
    }

    /// Prépare l'ouverture du projet `id` du serveur dans `root`, un dossier vide ou à créer.
    /// Rappelée après une coupure, la réception reprend.
    ///
    /// # Errors
    /// Dossier qui contient déjà autre chose.
    pub fn receive(root: &Path, client: &TeamClient, id: &str, name: &str) -> Res<Self> {
        let full = match fs::read_dir(root) {
            Ok(list) => list
                .flatten()
                .any(|e| e.file_name() != std::ffi::OsStr::new(PRIVATE_DIR)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
            Err(e) => return Err(TeamError::file(root, e)),
        };
        if full && read_link(root)?.is_none() {
            return invalid(format!(
                "{} contient déjà des fichiers : choisir un dossier vide",
                root.display()
            ));
        }
        let lock = lock(root)?;
        if let Some(link) = same_link(root, client, id)? {
            return Ok(Self {
                root: root.to_owned(),
                link,
                _lock: lock,
            });
        }
        Self::start(root, lock, client, id, name)
    }

    fn start(root: &Path, lock: fs::File, client: &TeamClient, id: &str, name: &str) -> Res<Self> {
        let shared = Self {
            root: root.to_owned(),
            link: Link {
                server: client.address().to_string(),
                project: id.to_owned(),
                name: name.to_owned(),
                ..Link::default()
            },
            _lock: lock,
        };
        shared.save()?;
        Ok(shared)
    }

    /// Accepte d'envoyer ces fichiers malgré leur ressemblance avec un secret.
    ///
    /// # Errors
    /// Dossier en lecture seule.
    pub fn accept(&mut self, paths: impl IntoIterator<Item = String>) -> Res<()> {
        self.link.accepted.extend(paths);
        self.save()
    }

    fn save(&self) -> Res<()> {
        let path = link_path(&self.root);
        let bytes = serde_json::to_vec(&self.link).map_err(|e| TeamError::file(&path, e))?;
        se_core::write_atomic(&path, &bytes).map_err(|e| TeamError::file(&path, e))
    }

    fn api(&self, rest: &str) -> String {
        format!("/projects/{}/{rest}", self.link.project)
    }

    /// Échange tout ce qui a changé, dans les deux sens. Sans risque à tout moment : une coupure
    /// laisse chaque fichier entier, et l'appel suivant reprend.
    ///
    /// # Errors
    /// Serveur injoignable, droits retirés, autre version du moteur, disque plein.
    pub fn sync(&mut self, client: &TeamClient, options: &Options<'_>) -> Res<Outcome> {
        let mine = client.address().to_string();
        if mine != self.link.server {
            return invalid(format!(
                "ce projet est partagé avec {} et l'éditeur est connecté à {mine}",
                self.link.server
            ));
        }
        let mut out = Outcome::default();
        for _ in 0..TRIES {
            stopped(options.stop)?;
            let state = retry(options.stop, || {
                client.call("GET", &self.api("state"), None)
            })?;
            let state: State = serde_json::from_value(state)
                .map_err(|e| TeamError::Network(format!("réponse du serveur illisible : {e}")))?;
            check_engine(&state.engine, options.engine).map_err(TeamError::Invalid)?;
            self.refresh(client, options.stop)?;
            let scan = scan(&self.root, &self.link.seen, options.stop, options.progress)?;
            self.link.seen.clone_from(&scan.seen);
            let mut local = scan.files;
            out.version = self.link.version;
            out.kept_here = scan.refused;
            out.waiting.clear();
            self.take(
                client,
                options,
                &state.open,
                &mut local,
                &scan.busy,
                &mut out,
            )?;
            self.save()?;
            match self.give(client, options, &state, &local, &scan.busy, &mut out) {
                Ok(true) => {}
                // Quelqu'un est passé avant : ses changements arrivent d'abord.
                Err(TeamError::Conflict(_)) => continue,
                Ok(false) => {
                    self.save()?;
                    return Ok(out);
                }
                Err(e) => return Err(e),
            }
            // Ce qui vient de partir devient la version commune, avec ce que d'autres ont
            // envoyé au même moment.
            let others = self.refresh(client, options.stop)?;
            out.version = self.link.version;
            self.save()?;
            if !others {
                return Ok(out);
            }
        }
        Err(TeamError::Conflict(
            "le projet change trop vite en ce moment : l'échange reprendra dans un instant"
                .to_owned(),
        ))
    }

    /// Relit la liste des fichiers du serveur. `true` si quelque chose reste à recevoir.
    fn refresh(&mut self, client: &TeamClient, stop: &AtomicBool) -> Res<bool> {
        #[derive(Deserialize)]
        struct List {
            version: u64,
            seal: String,
            files: Option<Files>,
            changes: Option<BTreeMap<String, Option<FileRef>>>,
        }
        let path = self.api(&format!(
            "files?since={}&seal={}",
            self.link.version, self.link.seal
        ));
        let value = retry(stop, || client.call("GET", &path, None))?;
        let list: List = serde_json::from_value(value)
            .map_err(|e| TeamError::Network(format!("réponse du serveur illisible : {e}")))?;
        let changes = match (list.changes, list.files) {
            (Some(c), _) => c,
            (None, Some(files)) => {
                let mut all: BTreeMap<String, Option<FileRef>> = self
                    .link
                    .remote
                    .keys()
                    .filter(|p| !files.contains_key(*p))
                    .map(|p| (p.clone(), None))
                    .collect();
                all.extend(files.into_iter().map(|(p, f)| (p, Some(f))));
                all
            }
            (None, None) => {
                return Err(TeamError::Network(
                    "réponse du serveur illisible".to_owned(),
                ));
            }
        };
        for (path, to) in changes {
            // Un serveur ne peut pas faire écrire hors du projet, ni dans ses fichiers cachés.
            if let Err(why) = check_path(&path) {
                return Err(TeamError::Network(format!(
                    "le serveur propose un fichier refusé, « {path} » : {why}"
                )));
            }
            if let Some(f) = to.as_ref().filter(|f| !share::is_hash(&f.hash)) {
                return Err(TeamError::Network(format!(
                    "le serveur propose une empreinte refusée, « {} »",
                    f.hash
                )));
            }
            self.link.set_remote(&path, to.clone());
            if self.link.sending.get(&path) == Some(&to) {
                self.link.set_base(&path, to);
            }
        }
        (self.link.version, self.link.seal) = (list.version, list.seal);
        Ok(!self.link.late.is_empty()
            && self.link.late.iter().any(|(p, base)| {
                self.link.seen.get(p).map(|s| &s.hash) == base.as_ref().map(|f| &f.hash)
            }))
    }

    /// Reçoit ce que les autres ont changé.
    fn take(
        &mut self,
        client: &TeamClient,
        options: &Options<'_>,
        open: &BTreeSet<String>,
        local: &mut Files,
        busy: &BTreeMap<String, String>,
        out: &mut Outcome,
    ) -> Res<()> {
        let mut wanted: Vec<(String, Option<FileRef>)> = Vec::new();
        for (path, hash) in read_copies(&self.root) {
            let mine = local.get(&path).filter(|f| f.hash == hash);
            // Écrite d'un salon qui l'a enregistrée depuis : rien à mettre de côté.
            if mine.is_some() && self.link.base(&path) != self.link.remote.get(&path) {
                self.link.late.insert(path, mine.cloned());
            }
        }
        for (path, live) in options.live {
            let mine = local.get(path);
            let theirs = self.link.remote.get(path).cloned();
            if busy.contains_key(path) || mine == theirs.as_ref() {
                continue;
            }
            match live {
                Live::Writer(_) => self.link.set_base(path, theirs),
                Live::Follow if self.link.base(path) != theirs.as_ref() => {
                    // Rien à mettre de côté : ma version est la version commune.
                    self.link.late.insert(path.clone(), mine.cloned());
                }
                Live::Follow => {}
                Live::Enter
                    if theirs.is_some() && open.contains(path) && !options.hold.contains(path) =>
                {
                    let base = self.link.base(path).cloned();
                    self.link.late.insert(path.clone(), base);
                }
                Live::Enter => {}
            }
        }
        let late: Vec<String> = self.link.late.keys().cloned().collect();
        for path in late {
            let mine = local.get(&path);
            let theirs = self.link.remote.get(&path);
            if mine == theirs {
                self.link.late.remove(&path);
                continue;
            }
            // Supprimé là-bas et modifié ici : la modification l'emporte et repart.
            let changed_here = mine != self.link.base(&path);
            if changed_here && theirs.is_none() {
                self.link.late.remove(&path);
                continue;
            }
            if let Some(why) = busy.get(&path) {
                let why = why.clone();
                out.waiting.push(Aside { path, why });
                continue;
            }
            if options.hold.contains(&path) {
                let why = "ouvert ici avec des changements pas encore enregistrés".to_owned();
                out.waiting.push(Aside { path, why });
                continue;
            }
            let theirs = theirs.cloned();
            wanted.push((path, theirs));
        }
        self.fetch(client, options, &wanted, local)?;

        // Les suppressions d'abord : un fichier renommé peut ne changer que de majuscules.
        wanted.sort_by_key(|(_, to)| to.is_some());
        let mut folder: Option<String> = None;
        let mut uses: HashMap<String, usize> = HashMap::new();
        for f in wanted.iter().filter_map(|(_, to)| to.as_ref()) {
            *uses.entry(f.hash.clone()).or_default() += 1;
        }
        for (path, to) in wanted {
            stopped(options.stop)?;
            let left = to.as_ref().and_then(|f| uses.get_mut(&f.hash));
            let last_use = left.is_none_or(|n| {
                *n -= 1;
                *n == 0
            });
            match self.place(&path, to.as_ref(), last_use, local, options, &mut folder) {
                Ok(copies) => {
                    match &to {
                        Some(f) => local.insert(path.clone(), f.clone()),
                        None => local.remove(&path),
                    };
                    self.link.late.remove(&path);
                    out.conflicts.extend(copies);
                    out.received.push(path);
                }
                Err(e) => out.waiting.push(Aside {
                    path,
                    why: e.to_string(),
                }),
            }
        }
        Ok(())
    }

    /// Met un fichier reçu à sa place, après avoir rangé ce qui s'y trouvait et que le serveur
    /// n'a pas. `last_use` : aucun autre fichier n'attend le même contenu, qui se déplace alors
    /// sans être recopié.
    fn place(
        &mut self,
        path: &str,
        to: Option<&FileRef>,
        last_use: bool,
        local: &mut Files,
        options: &Options<'_>,
        folder: &mut Option<String>,
    ) -> Res<Vec<(String, String)>> {
        let target = self.root.join(path);
        let err = |e: std::io::Error| TeamError::file(&target, e);
        let mut copies = Vec::new();
        self.untouched(path, local)?;
        if to.is_none() {
            fs::remove_file(&target).map_err(err)?;
            // Un dossier qui se vide disparaît, comme chez l'auteur.
            let mut dir = target.parent();
            while let Some(d) = dir.filter(|d| *d != self.root) {
                if fs::remove_dir(d).is_err() {
                    break;
                }
                dir = d.parent();
            }
            self.link.seen.remove(path);
            return Ok(copies);
        }
        // Sous Windows et macOS, `Arbre.png` et `arbre.png` sont le même fichier.
        let lower = path.to_lowercase();
        let twin = local
            .keys()
            .find(|p| p.as_str() != path && p.to_lowercase() == lower)
            .cloned();
        let mine = local
            .get(path)
            .filter(|f| self.link.base(path) != Some(*f))
            .map(|_| path.to_owned());
        for from in mine.into_iter().chain(twin) {
            self.untouched(&from, local)?;
            let copy = self.set_aside(&from, options, folder)?;
            if let Some(f) = local.remove(&from) {
                local.insert(copy.clone(), f);
            }
            if let Some(seen) = self.link.seen.remove(&from) {
                self.link.seen.insert(copy.clone(), seen);
            }
            copies.push((from, copy));
        }
        if let Some(dir) = target.parent() {
            fs::create_dir_all(dir).map_err(err)?;
        }
        let ready = self.received(to.map_or("", |f| &f.hash));
        if last_use {
            fs::rename(&ready, &target).map_err(err)?;
        } else {
            let work = ready.with_extension("pose");
            fs::copy(&ready, &work).map_err(|e| TeamError::file(&ready, e))?;
            fs::rename(&work, &target).map_err(err)?;
        }
        self.link.seen.remove(path);
        Ok(copies)
    }

    /// Vérifie qu'un fichier n'a pas bougé depuis la lecture du dossier.
    fn untouched(&self, path: &str, local: &Files) -> Res<()> {
        let target = self.root.join(path);
        let now = fs::symlink_metadata(&target).ok();
        let same = match (local.get(path), self.link.seen.get(path), &now) {
            (Some(_), Some(seen), Some(m)) => {
                m.is_file() && m.len() == seen.size && nanos(m) == seen.time
            }
            (None, _, None) => true,
            // Un autre nom, aux majuscules près, pour un système qui ne les distingue pas.
            (None, _, Some(_)) => local
                .keys()
                .any(|p| p.to_lowercase() == path.to_lowercase()),
            _ => false,
        };
        if same {
            return Ok(());
        }
        invalid(format!(
            "« {path} » vient de changer ici : au prochain échange"
        ))
    }

    /// Range ma version d'un fichier dans `conflits/`.
    fn set_aside(
        &self,
        path: &str,
        options: &Options<'_>,
        folder: &mut Option<String>,
    ) -> Res<String> {
        let folder = folder.get_or_insert_with(|| aside_folder(&self.root, options.me));
        let copy = format!("{folder}/{path}");
        let to = self.root.join(&copy);
        let err = |e: std::io::Error| TeamError::file(&to, e);
        if let Some(dir) = to.parent() {
            fs::create_dir_all(dir).map_err(err)?;
        }
        fs::rename(self.root.join(path), &to).map_err(err)?;
        Ok(copy)
    }

    /// Le dossier est-il exactement la version `n`, sans rien de changé ici ?
    ///
    /// # Errors
    /// Dossier illisible, demande arrêtée.
    pub fn is_exactly(&mut self, n: u64, options: &Options<'_>) -> Res<bool> {
        if self.link.version != n || !self.link.late.is_empty() {
            return Ok(false);
        }
        let here = scan(&self.root, &self.link.seen, options.stop, options.progress)?;
        Ok(here.files == self.link.remote)
    }

    /// Pose dans `to` une copie exacte de la version `n`, sans toucher au projet : les fichiers
    /// déjà sur ce PC servent, les autres viennent du serveur. `to` ne contient que cette copie ;
    /// rappelée avec une autre version, elle ne change que ce qui diffère.
    ///
    /// # Errors
    /// Serveur injoignable, version inconnue, disque plein.
    pub fn copy_version(
        &self,
        client: &TeamClient,
        n: u64,
        to: &Path,
        options: &Options<'_>,
    ) -> Res<()> {
        let list = retry(options.stop, || {
            client.call("GET", &self.api(&format!("files?version={n}")), None)
        })?;
        let files: Files = serde_json::from_value(list["files"].clone())
            .map_err(|e| TeamError::Network(format!("réponse du serveur illisible : {e}")))?;
        fs::create_dir_all(to).map_err(|e| TeamError::file(to, e))?;
        let there = scan(to, &BTreeMap::new(), options.stop, &|_| {})?;
        let missing: Vec<(String, Option<FileRef>)> = files
            .iter()
            .filter(|(path, f)| there.files.get(*path) != Some(f))
            .map(|(path, f)| (path.clone(), Some(f.clone())))
            .collect();
        for (path, _) in &missing {
            check_path(path).map_err(|e| TeamError::Invalid(format!("{path} : {e}")))?;
        }
        let here = scan(&self.root, &self.link.seen, options.stop, options.progress)?;
        self.fetch(client, options, &missing, &here.files)?;
        for path in there.files.keys().filter(|p| !files.contains_key(*p)) {
            let old = to.join(path);
            fs::remove_file(&old).map_err(|e| TeamError::file(&old, e))?;
        }
        let mut uses: BTreeMap<&str, usize> = BTreeMap::new();
        for f in missing.iter().filter_map(|(_, f)| f.as_ref()) {
            *uses.entry(&f.hash).or_default() += 1;
        }
        for (path, f) in missing.iter().filter_map(|(p, f)| Some((p, f.as_ref()?))) {
            let place = to.join(path);
            let err = |e: std::io::Error| TeamError::file(&place, e);
            if let Some(dir) = place.parent() {
                fs::create_dir_all(dir).map_err(err)?;
            }
            let from = self.received(&f.hash);
            let left = uses.entry(&f.hash).or_default();
            *left = left.saturating_sub(1);
            if *left > 0 {
                fs::copy(&from, &place).map_err(err)?;
            } else {
                fs::rename(&from, &place).map_err(err)?;
            }
        }
        Ok(())
    }

    fn received(&self, hash: &str) -> PathBuf {
        self.root.join(PRIVATE_DIR).join(RECEIVED_DIR).join(hash)
    }

    /// Fait venir les contenus qui manquent dans `.simpleengine/recu/`.
    fn fetch(
        &self,
        client: &TeamClient,
        options: &Options<'_>,
        wanted: &[(String, Option<FileRef>)],
        local: &Files,
    ) -> Res<()> {
        let dir = self.received("");
        fs::create_dir_all(&dir).map_err(|e| TeamError::file(&dir, e))?;
        let needed: BTreeSet<&FileRef> = wanted.iter().filter_map(|(_, to)| to.as_ref()).collect();
        // Restes d'un échange coupé qui ne servent plus.
        for entry in fs::read_dir(&dir).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let hash = name.split('.').next().unwrap_or_default();
            if name.ends_with(".pose") || !needed.iter().any(|f| f.hash == hash) {
                let _ = fs::remove_file(entry.path());
            }
        }
        let here: HashMap<&str, &str> = local
            .iter()
            .map(|(p, f)| (f.hash.as_str(), p.as_str()))
            .collect();
        let total = needed.iter().map(|f| f.size).sum();
        let mut done = 0;
        let step = Step::Receiving;
        let mut small = Vec::new();
        for f in needed {
            (options.progress)(Progress { step, done, total });
            stopped(options.stop)?;
            let ready = self.received(&f.hash);
            if ready.exists() {
                done += f.size;
                continue;
            }
            // Déjà ici sous un autre nom : inutile de le faire venir.
            if let Some(path) = here.get(f.hash.as_str()) {
                let part = ready.with_extension("copie");
                if fs::copy(self.root.join(path), &part).is_ok()
                    && hash_file(&part).is_ok_and(|(found, _)| found == *f)
                {
                    fs::rename(&part, &ready).map_err(|e| TeamError::file(&ready, e))?;
                    done += f.size;
                    continue;
                }
            }
            if f.size <= SMALL_FILE {
                small.push(f);
                continue;
            }
            self.fetch_big(client, options, f, |now| {
                (options.progress)(Progress {
                    step,
                    done: done + now,
                    total,
                });
            })?;
            done += f.size;
        }
        let mut rest = small.as_slice();
        while !rest.is_empty() {
            stopped(options.stop)?;
            (options.progress)(Progress { step, done, total });
            let names: Vec<&str> = rest.iter().take(2000).map(|f| f.hash.as_str()).collect();
            let lot = retry(options.stop, || {
                client.fetch_lot(&self.api("objects"), &json!({ "names": names }))
            })?;
            let files = unpack(&lot).map_err(TeamError::Network)?;
            if files.is_empty() {
                return Err(TeamError::Network("lot de fichiers vide".to_owned()));
            }
            for ((f, bytes), want) in files.iter().zip(rest) {
                if f != *want {
                    return Err(TeamError::Network(
                        "le serveur a envoyé un autre fichier que celui demandé".to_owned(),
                    ));
                }
                let ready = self.received(&f.hash);
                let part = ready.with_extension("part");
                fs::write(&part, bytes)
                    .and_then(|()| fs::rename(&part, &ready))
                    .map_err(|e| TeamError::file(&ready, e))?;
                done += f.size;
            }
            rest = rest.get(files.len()..).unwrap_or_default();
        }
        (options.progress)(Progress { step, done, total });
        Ok(())
    }

    /// Fait venir un gros fichier, en reprenant là où une coupure l'a laissé.
    fn fetch_big(
        &self,
        client: &TeamClient,
        options: &Options<'_>,
        f: &FileRef,
        progress: impl Fn(u64),
    ) -> Res<()> {
        let ready = self.received(&f.hash);
        let part = ready.with_extension("part");
        let err = |e: std::io::Error| TeamError::file(&part, e);
        let mut failures = 0;
        loop {
            stopped(options.stop)?;
            let mut file = fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&part)
                .map_err(err)?;
            let mut have = file.metadata().map_err(err)?.len();
            if have > f.size {
                file.set_len(0).map_err(err)?;
                have = 0;
            }
            let before = have;
            let path = self.api(&format!("objects/{}?offset={have}", f.hash));
            let cut = if have == f.size {
                None
            } else {
                match client.open_stream(&path) {
                    Ok(stream) => {
                        let mut stream = stream.take(f.size - have);
                        let mut buffer = vec![0u8; 256 << 10];
                        loop {
                            stopped(options.stop)?;
                            match stream.read(&mut buffer) {
                                Ok(0) => break None,
                                Ok(n) => {
                                    file.write_all(&buffer[..n]).map_err(err)?;
                                    have += n as u64;
                                    progress(have);
                                }
                                Err(e) => break Some(TeamError::Network(e.to_string())),
                            }
                        }
                    }
                    Err(TeamError::Network(e)) => Some(TeamError::Network(e)),
                    Err(e) => return Err(e),
                }
            };
            drop(file);
            if have == f.size {
                let (found, _) = hash_file(&part)?;
                if found == *f {
                    return fs::rename(&part, &ready).map_err(|e| TeamError::file(&ready, e));
                }
                // Abîmé : tout reprendre.
                fs::remove_file(&part).map_err(err)?;
            }
            failures = if have > before && have < f.size {
                1
            } else {
                failures + 1
            };
            if failures >= 4 {
                return Err(cut.unwrap_or_else(|| {
                    TeamError::Network(format!("fichier {} reçu abîmé plusieurs fois", f.hash))
                }));
            }
            pause(options.stop, failures)?;
        }
    }

    /// Envoie ce qui a changé ici. `true` si une version est partie.
    fn give(
        &mut self,
        client: &TeamClient,
        options: &Options<'_>,
        state: &State,
        local: &Files,
        busy: &BTreeMap<String, String>,
        out: &mut Outcome,
    ) -> Res<bool> {
        let role = &state.role;
        let live: BTreeMap<String, u64> = options
            .live
            .iter()
            .filter_map(|(path, l)| match l {
                Live::Writer(seq) if !busy.contains_key(path) => Some((path.clone(), *seq)),
                _ => None,
            })
            .collect();
        let mut changes: BTreeMap<String, Change> = BTreeMap::new();
        let paths: BTreeSet<&String> = local.keys().chain(self.link.remote.keys()).collect();
        for path in paths {
            let (to, from) = (local.get(path), self.link.remote.get(path));
            // En retard : à recevoir d'abord.
            if to == from || self.link.late.contains_key(path) || busy.contains_key(path) {
                continue;
            }
            let secret = to
                .and_then(|_| self.link.seen.get(path)?.suspect.as_ref())
                .filter(|_| !self.link.accepted.contains(path));
            // Un nom refusé ici n'est pas un fichier supprimé.
            let renamed = to.is_none() && out.kept_here.iter().any(|a| a.path == *path);
            let why = if !role.permissions.contains(&Permission::Edit) {
                Some("ton rôle permet de voir ce projet, pas de le modifier".to_owned())
            } else if !role.can_edit(path) {
                Some(format!(
                    "ton rôle « {} » ne modifie que : {}",
                    role.name,
                    role.only.join(", ")
                ))
            } else if let Some(s) = secret {
                Some(format!("ressemble à un secret ({s})"))
            } else {
                state
                    .closed(path)
                    .filter(|_| !live.contains_key(path))
                    .cloned()
            };
            if renamed || options.live.get(path) == Some(&Live::Follow) {
                continue;
            }
            if let Some(why) = why {
                let path = path.clone();
                out.kept_here.push(Aside { path, why });
                continue;
            }
            changes.insert(
                path.clone(),
                Change {
                    from: from.map(|f| f.hash.clone()),
                    to: to.cloned(),
                },
            );
        }
        self.upload(client, options, &mut changes)?;
        if changes.is_empty() && live.is_empty() {
            return Ok(false);
        }
        let commit = Commit {
            message: options.message.to_owned(),
            engine: options.engine.to_owned(),
            raise_engine: false,
            live,
            changes,
        };
        let body = serde_json::to_value(&commit)
            .map_err(|e| TeamError::Network(format!("envoi impossible : {e}")))?;
        self.link.sending = commit
            .changes
            .iter()
            .map(|(p, c)| (p.clone(), c.to.clone()))
            .collect();
        self.save()?;
        client.call("POST", &self.api("versions"), Some(&body))?;
        for (path, to) in std::mem::take(&mut self.link.sending) {
            self.link.set_base(&path, to);
        }
        out.sent.extend(commit.changes.keys().cloned());
        Ok(true)
    }

    /// Envoie les contenus que le serveur n'a pas. Un fichier qui change pendant l'envoi est
    /// retiré de `changes` : il partira au prochain échange.
    fn upload(
        &self,
        client: &TeamClient,
        options: &Options<'_>,
        changes: &mut BTreeMap<String, Change>,
    ) -> Res<()> {
        let mut contents: BTreeMap<FileRef, &str> = BTreeMap::new();
        for (path, change) in changes.iter() {
            if let Some(f) = &change.to {
                contents.insert(f.clone(), path);
            }
        }
        let hashes: Vec<&str> = contents.keys().map(|f| f.hash.as_str()).collect();
        let mut there: HashMap<String, Value> = HashMap::new();
        for names in hashes.chunks(20_000) {
            let reply = retry(options.stop, || {
                client.call(
                    "POST",
                    &self.api("uploads"),
                    Some(&json!({ "names": names })),
                )
            })?;
            if let Value::Object(map) = reply {
                there.extend(map);
            }
        }
        let step = Step::Sending;
        let total = contents.keys().map(|f| f.size).sum();
        let mut done = 0;
        let mut lost: BTreeSet<FileRef> = BTreeSet::new();
        let mut lot: Vec<u8> = Vec::new();
        let send_lot = |lot: &mut Vec<u8>| -> Res<()> {
            if !lot.is_empty() {
                retry(options.stop, || {
                    client.send_bytes("POST", &self.api("lot"), lot)
                })?;
                lot.clear();
            }
            Ok(())
        };
        for (f, path) in &contents {
            stopped(options.stop)?;
            (options.progress)(Progress { step, done, total });
            let state = there.get(&f.hash).unwrap_or(&Value::Null);
            if state["hash"].is_string() {
                done += f.size;
                continue;
            }
            let from = self.root.join(path);
            if f.size > SMALL_FILE {
                let have = state["have"].as_u64().unwrap_or(0);
                let ok = self.send_big(client, options, f, &from, have, |now| {
                    (options.progress)(Progress {
                        step,
                        done: done + now,
                        total,
                    });
                })?;
                if !ok {
                    lost.insert(f.clone());
                }
                done += f.size;
                continue;
            }
            done += f.size;
            let bytes = fs::read(&from).unwrap_or_default();
            if crate::sha256_hex(&bytes) != f.hash {
                lost.insert(f.clone());
                continue;
            }
            if lot.len() + bytes.len() + 40 > CHUNK {
                send_lot(&mut lot)?;
            }
            share::pack(&mut lot, &f.hash, &bytes);
        }
        send_lot(&mut lot)?;
        (options.progress)(Progress { step, done, total });
        changes.retain(|_, c| c.to.as_ref().is_none_or(|f| !lost.contains(f)));
        Ok(())
    }

    /// Envoie un fichier qui ne fait pas partie du projet : image, vidéo ou jeu exporté pour la
    /// page des démos.
    ///
    /// # Errors
    /// Fichier illisible ou changé pendant l'envoi, serveur injoignable, envoi refusé.
    pub fn send_file(
        &self,
        client: &TeamClient,
        options: &Options<'_>,
        from: &Path,
    ) -> Res<FileRef> {
        let f = hash_file(from)?.0;
        let names = json!({ "names": [f.hash] });
        let there = retry(options.stop, || {
            client.call("POST", &self.api("uploads"), Some(&names))
        })?;
        let state = &there[&f.hash];
        if state["hash"].is_string() {
            return Ok(f);
        }
        let have = state["have"].as_u64().unwrap_or(0);
        let (step, total) = (Step::Sending, f.size);
        let sent = self.send_big(client, options, &f, from, have, |done| {
            (options.progress)(Progress { step, done, total });
        })?;
        if !sent {
            return Err(TeamError::Conflict(format!(
                "« {} » a changé pendant l'envoi : réessayer",
                from.display()
            )));
        }
        Ok(f)
    }

    /// Envoie un gros fichier par morceaux à partir de `have`. `false` s'il a changé entre-temps.
    fn send_big(
        &self,
        client: &TeamClient,
        options: &Options<'_>,
        f: &FileRef,
        from: &Path,
        mut have: u64,
        progress: impl Fn(u64),
    ) -> Res<bool> {
        let Ok(mut file) = fs::File::open(from) else {
            return Ok(false);
        };
        let err = |e: std::io::Error| TeamError::file(from, e);
        let mut bytes = Vec::new();
        loop {
            stopped(options.stop)?;
            progress(have);
            bytes.clear();
            file.seek(SeekFrom::Start(have)).map_err(err)?;
            let left = f.size.saturating_sub(have).min(CHUNK as u64);
            (&mut file)
                .take(left)
                .read_to_end(&mut bytes)
                .map_err(err)?;
            if (bytes.len() as u64) < left {
                return Ok(false);
            }
            let path = self.api(&format!(
                "uploads/{}?offset={have}&size={}&named=true",
                f.hash, f.size
            ));
            // Un morceau reçu dont la réponse s'est perdue : le serveur dit où il en est.
            let reply = match retry(options.stop, || client.send_bytes("PUT", &path, &bytes)) {
                Err(TeamError::Conflict(_)) if hash_file(from)?.0 != *f => return Ok(false),
                r => r?,
            };
            if reply["hash"].is_string() {
                return Ok(true);
            }
            have = reply["have"]
                .as_u64()
                .ok_or_else(|| TeamError::Network("réponse du serveur illisible".to_owned()))?;
        }
    }
}

/// Dossier libre de `conflits/` pour les versions de `me` rangées aujourd'hui.
fn aside_folder(root: &Path, me: &str) -> String {
    let me: String = me
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, ' ' | '-' | '_') {
                c
            } else {
                '-'
            }
        })
        .take(24)
        .collect();
    let name = format!("{CONFLICTS_DIR}/{} {}", today(), me.trim());
    let name = name.trim_end().to_owned();
    let free = |n: &String| !root.join(n).exists();
    let mut numbered = (2..).map(|i| format!("{name} {i}"));
    Some(name.clone())
        .filter(free)
        .or_else(|| numbered.find(free))
        .unwrap_or(name)
}

/// Range dans `conflits/` une version de `path` qui n'est dans aucun fichier. Renvoie son chemin
/// dans le projet.
///
/// # Errors
/// Écriture impossible.
pub fn keep_aside(root: &Path, me: &str, path: &str, bytes: &[u8]) -> Res<String> {
    let copy = format!("{}/{path}", aside_folder(root, me));
    let to = root.join(&copy);
    if let Some(dir) = to.parent() {
        fs::create_dir_all(dir).map_err(|e| TeamError::file(&to, e))?;
    }
    se_core::write_atomic(&to, bytes).map_err(|e| TeamError::file(&to, e))?;
    Ok(copy)
}

/// Lien déjà présent, s'il mène bien au même projet.
fn same_link(root: &Path, client: &TeamClient, id: &str) -> Res<Option<Link>> {
    match read_link(root)? {
        Some(l) if l.server == client.address().to_string() && l.project == id => Ok(Some(l)),
        Some(l) => invalid(format!(
            "ce dossier est déjà la copie du projet « {} » de {} : arrêter ce partage d'abord",
            l.name, l.server
        )),
        None => Ok(None),
    }
}

/// Refait un appel coupé par le réseau, trois fois au plus.
fn retry<T>(stop: &AtomicBool, mut call: impl FnMut() -> Res<T>) -> Res<T> {
    for i in 1..3 {
        match call() {
            Err(TeamError::Network(_)) => pause(stop, i)?,
            r => return r,
        }
    }
    call()
}

fn pause(stop: &AtomicBool, times: u32) -> Res<()> {
    for _ in 0..times * 5 {
        stopped(stop)?;
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

/// Date du jour, `2026-12-26` (UTC).
fn today() -> String {
    let days = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() / 86_400);
    // Calendrier grégorien, à partir du 1er mars de l'an 0.
    let z = days + 719_468;
    let era = z / 146_097;
    let doe = z % 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + u64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}
