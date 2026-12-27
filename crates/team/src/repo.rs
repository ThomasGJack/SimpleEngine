//! Fichiers et historique des projets partagés (phase 222).
//!
//! - `objets/ab/<empreinte>` : chaque contenu, une seule fois pour tout le serveur, jamais
//!   modifié. Un contenu n'est lisible que par un projet qui l'a reçu.
//! - `projets/<id>/historique.jsonl` : une ligne par version (qui, quand, quels fichiers).
//!   L'état d'un projet est la somme de ces lignes ; une ligne coupée par un arrêt brutal est
//!   une version qui n'a jamais été acceptée.
//! - `envois/<id>/` : morceaux reçus, repris après une coupure.
//!
//! Revenir en arrière ajoute une version : l'historique ne se réécrit jamais.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::TeamError;
use crate::roles::{Permission, Role};
use crate::share::{
    CHUNK, Change, Commit, FileRef, Files, MAX_FILES, SMALL_FILE, check_engine, check_path,
    hash_file, ignored, is_hash, pack, suspect, unpack,
};
use crate::store::{BACKUPS_DIR, project_dir};
use crate::team::{Caller, Team};

/// Contenus des fichiers, communs à tous les projets.
pub const OBJECTS_DIR: &str = "objets";
/// Historique d'un projet, dans son dossier.
pub const HISTORY_FILE: &str = "historique.jsonl";
const UPLOADS_DIR: &str = "envois";
/// Un envoi abandonné, ou un contenu qui ne sert plus à rien, est effacé après ce délai.
const KEEP_UNUSED: Duration = Duration::from_secs(7 * 86_400);
/// Contenu d'un `.zip` importé, une fois décompressé.
const MAX_UNPACKED: u64 = 100 << 30;

type Res<T> = Result<T, TeamError>;

fn invalid<T>(m: impl Into<String>) -> Res<T> {
    Err(TeamError::Invalid(m.into()))
}

/// Une version du projet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Version {
    /// Numéro, à partir de 1.
    pub n: u64,
    /// Secondes Unix.
    pub time: u64,
    /// Nom de l'auteur.
    pub who: String,
    /// Envoyée par l'IA de l'auteur.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ai: bool,
    /// Phrase de l'auteur.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub message: String,
    /// Version du moteur.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub engine: String,
    /// Fichiers changés ; `None` : supprimé.
    pub changes: BTreeMap<String, Option<FileRef>>,
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum Line {
    Version(Version),
    Label { version: u64, label: String },
}

/// Historique d'un projet, relu une fois puis gardé en mémoire.
#[derive(Default)]
pub(crate) struct Repo {
    versions: Vec<Version>,
    labels: BTreeMap<u64, String>,
    files: Files,
    /// Contenus que ce projet a le droit de lire.
    known: HashSet<String>,
    /// Sceau de chaque version : change si l'historique qui y mène n'est plus le même (serveur
    /// remis à une sauvegarde, puis reparti).
    seals: Vec<String>,
}

impl Repo {
    fn apply(&mut self, v: Version) {
        for (path, to) in &v.changes {
            match to {
                Some(f) => {
                    self.known.insert(f.hash.clone());
                    self.files.insert(path.clone(), f.clone());
                }
                None => {
                    self.files.remove(path);
                }
            }
        }
        let mut sealed = self.seals.last().cloned().unwrap_or_default();
        sealed.push_str(&serde_json::to_string(&v).unwrap_or_default());
        self.seals.push(crate::sha256_hex(sealed.as_bytes()));
        self.versions.push(v);
    }

    fn seal(&self, n: u64) -> &str {
        usize::try_from(n)
            .ok()
            .and_then(|n| self.seals.get(n.checked_sub(1)?))
            .map_or("", String::as_str)
    }

    fn number(&self) -> u64 {
        self.versions.last().map_or(0, |v| v.n)
    }

    fn engine(&self) -> &str {
        self.versions
            .iter()
            .rev()
            .map(|v| v.engine.as_str())
            .find(|e| !e.is_empty())
            .unwrap_or_default()
    }

    /// Fichiers à la version `n`.
    fn at(&self, n: u64) -> Files {
        let mut files = Files::new();
        for v in self.versions.iter().take_while(|v| v.n <= n) {
            for (path, to) in &v.changes {
                match to {
                    Some(f) => files.insert(path.clone(), f.clone()),
                    None => files.remove(path),
                };
            }
        }
        files
    }

    fn check_version(&self, n: u64) -> Res<()> {
        if n >= 1 && n <= self.number() {
            return Ok(());
        }
        Err(TeamError::NotFound(format!(
            "version {n} inconnue ; versions : 1 à {}",
            self.number()
        )))
    }

    /// Lit un historique. Renvoie aussi la longueur des lignes entières.
    fn read(path: &Path) -> Res<(Self, u64)> {
        let mut repo = Self::default();
        let file = match std::fs::File::open(path) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok((repo, 0)),
            Err(e) => return Err(TeamError::file(path, e)),
        };
        let mut good = 0u64;
        let mut line = Vec::new();
        let mut reader = BufReader::new(file);
        loop {
            line.clear();
            let n = reader
                .read_until(b'\n', &mut line)
                .map_err(|e| TeamError::file(path, e))?;
            if n == 0 || line.last() != Some(&b'\n') {
                // Fin, ou dernière ligne coupée : cette version n'a jamais été acceptée.
                return Ok((repo, good));
            }
            let at = repo.versions.len() + 1;
            let parsed: Line = serde_json::from_slice(&line)
                .map_err(|e| TeamError::file(path, format!("après la version {at} : {e}")))?;
            match parsed {
                Line::Version(v) if v.n == at as u64 => repo.apply(v),
                Line::Version(v) => {
                    return Err(TeamError::file(
                        path,
                        format!("version {} trouvée à la place de la {at}", v.n),
                    ));
                }
                Line::Label { version, label } => {
                    repo.name(version, label);
                }
            }
            good += n as u64;
        }
    }

    fn name(&mut self, version: u64, label: String) {
        if label.is_empty() {
            self.labels.remove(&version);
        } else {
            self.labels.insert(version, label);
        }
    }
}

/// Empreintes citées par un historique, même dans une version ancienne.
pub(crate) fn hashes_of(reader: impl Read) -> Result<HashSet<String>, String> {
    let mut out = HashSet::new();
    for line in BufReader::new(reader).split(b'\n') {
        let line = line.map_err(|e| e.to_string())?;
        // Une dernière ligne coupée ne cite rien d'accepté.
        if let Ok(Line::Version(v)) = serde_json::from_slice(&line) {
            out.extend(v.changes.into_values().flatten().map(|f| f.hash));
        }
    }
    Ok(out)
}

fn append(path: &Path, line: &Line) -> Res<()> {
    let err = |e: std::io::Error| TeamError::file(path, e);
    let mut text = serde_json::to_vec(line).map_err(|e| TeamError::file(path, e))?;
    text.push(b'\n');
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(err)?;
    let before = file.metadata().map_err(err)?.len();
    let written = file.write_all(&text).and_then(|()| file.sync_data());
    if let Err(e) = written {
        // Disque plein : la demi-ligne empêcherait d'écrire la suivante.
        let _ = file.set_len(before);
        return Err(err(e));
    }
    Ok(())
}

pub(crate) fn object_path(root: &Path, hash: &str) -> PathBuf {
    root.join(OBJECTS_DIR)
        .join(hash.get(..2).unwrap_or("xx"))
        .join(hash)
}

fn create_dir(dir: &Path) -> Res<()> {
    std::fs::create_dir_all(dir).map_err(|e| TeamError::file(dir, e))
}

/// Range un contenu dont l'empreinte vient d'être vérifiée.
pub(crate) fn keep_object(root: &Path, hash: &str, bytes: &[u8]) -> Res<()> {
    let path = object_path(root, hash);
    if touch(&path) {
        return Ok(());
    }
    if let Some(dir) = path.parent() {
        create_dir(dir)?;
    }
    se_core::write_atomic(&path, bytes).map_err(|e| TeamError::file(&path, e))
}

/// Range un fichier entier déjà sur ce disque.
pub(crate) fn move_object(root: &Path, hash: &str, from: &Path) -> Res<()> {
    let path = object_path(root, hash);
    if touch(&path) {
        return std::fs::remove_file(from).map_err(|e| TeamError::file(from, e));
    }
    if let Some(dir) = path.parent() {
        create_dir(dir)?;
    }
    std::fs::rename(from, &path).map_err(|e| TeamError::file(&path, e))
}

/// Un contenu renvoyé redevient récent : le ménage ne l'effacera pas avant la version qui
/// l'attend. `false` s'il n'existe pas.
fn touch(path: &Path) -> bool {
    std::fs::OpenOptions::new()
        .append(true)
        .open(path)
        .and_then(|f| f.set_modified(SystemTime::now()))
        .is_ok()
}

fn age(path: &Path) -> Duration {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok())
        .unwrap_or_default()
}

/// Place d'un morceau dans le fichier envoyé.
#[derive(Debug, Clone, Copy, Deserialize)]
pub struct Piece {
    /// Premier octet.
    pub offset: u64,
    /// Taille du fichier entier.
    pub size: u64,
    /// L'envoi porte l'empreinte du fichier. Sinon l'auteur ne la connaît pas encore, et choisit
    /// un nom de même forme.
    #[serde(default)]
    pub named: bool,
}

/// Envoi en cours : deux connexions n'écrivent pas le même fichier.
struct Sending<'a> {
    team: &'a Team,
    key: String,
}

impl Drop for Sending<'_> {
    fn drop(&mut self) {
        self.team
            .sending
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&self.key);
    }
}

pub(crate) type Repos = BTreeMap<String, Repo>;

/// Fichiers d'une version, et s'ils existent encore après elle.
fn touched_paths(changes: &BTreeMap<String, Option<FileRef>>) -> Vec<(String, bool)> {
    changes
        .iter()
        .map(|(path, now)| (path.clone(), now.is_some()))
        .collect()
}

/// Version d'un projet à essayer.
pub(crate) struct TrialSource {
    pub version: u64,
    /// C'est l'état actuel.
    pub latest: bool,
    pub label: Option<String>,
    pub engine: String,
    pub files: Files,
}

impl TrialSource {
    pub fn what(&self) -> String {
        match &self.label {
            Some(label) => format!("version {} « {label} »", self.version),
            None if self.latest => format!("état actuel (version {})", self.version),
            None => format!("version {}", self.version),
        }
    }
}

impl Team {
    pub(crate) fn repos(&self) -> MutexGuard<'_, Repos> {
        self.repos.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn history_path(&self, project: &str) -> PathBuf {
        project_dir(&self.root, project).join(HISTORY_FILE)
    }

    /// Empreinte actuelle d'un fichier du projet.
    pub(crate) fn file_hash(
        &self,
        repos: &mut Repos,
        project: &str,
        path: &str,
    ) -> Res<Option<String>> {
        let repo = self.repo(repos, project)?;
        Ok(repo.files.get(path).map(|f| f.hash.clone()))
    }

    fn repo<'a>(&self, repos: &'a mut Repos, project: &str) -> Res<&'a mut Repo> {
        if !repos.contains_key(project) {
            let path = self.history_path(project);
            let (repo, good) = Repo::read(&path)?;
            if std::fs::metadata(&path).is_ok_and(|m| m.len() > good) {
                std::fs::OpenOptions::new()
                    .write(true)
                    .open(&path)
                    .and_then(|f| f.set_len(good))
                    .map_err(|e| TeamError::file(&path, e))?;
            }
            repos.insert(project.to_owned(), repo);
        }
        Ok(repos.entry(project.to_owned()).or_default())
    }

    /// Fichiers à copier pour un serveur de test ; les droits sont déjà vérifiés.
    pub(crate) fn trial_source(&self, id: &str, version: Option<u64>) -> Res<TrialSource> {
        let mut repos = self.repos();
        let repo = self.repo(&mut repos, id)?;
        let last = repo.number();
        if last == 0 {
            return invalid("ce projet n'a pas encore de fichiers : l'envoyer depuis l'éditeur");
        }
        let n = version.unwrap_or(last);
        repo.check_version(n)?;
        Ok(TrialSource {
            version: n,
            latest: n == last,
            label: repo.labels.get(&n).cloned(),
            engine: repo.engine().to_owned(),
            files: if n == last {
                repo.files.clone()
            } else {
                repo.at(n)
            },
        })
    }

    // ----- Lecture ---------------------------------------------------------------------

    /// Version, moteur et taille d'un projet.
    ///
    /// # Errors
    /// Droits manquants, historique illisible.
    pub fn project_state(&self, who: &Caller, id: &str) -> Res<Value> {
        let role = self.require(who, id, Permission::View)?;
        let mut repos = self.repos();
        let repo = self.repo(&mut repos, id)?;
        let bytes: u64 = repo.files.values().map(|f| f.size).sum();
        let (closed, open) = self.live_closed(who, id);
        Ok(json!({
            "version": repo.number(), "engine": repo.engine(), "files": repo.files.len(),
            "bytes": bytes, "role": role, "server_engine": env!("CARGO_PKG_VERSION"),
            "closed": closed, "open": open,
            "last": repo.versions.last().map(|v| json!({
                "time": v.time, "who": v.who, "ai": v.ai, "message": v.message,
            })),
        }))
    }

    /// Fichiers à une version (la dernière par défaut), ou seulement ce qui a changé depuis
    /// `since` si `seal` est bien le sceau de cette version.
    ///
    /// # Errors
    /// Droits manquants, version inconnue.
    pub fn project_files(
        &self,
        who: &Caller,
        id: &str,
        version: Option<u64>,
        since: Option<(u64, String)>,
    ) -> Res<Value> {
        self.require(who, id, Permission::View)?;
        let mut repos = self.repos();
        let repo = self.repo(&mut repos, id)?;
        if let Some((since, _)) = since.filter(|(n, seal)| *n > 0 && repo.seal(*n) == seal) {
            let mut changes: BTreeMap<&str, Option<&FileRef>> = BTreeMap::new();
            for v in repo.versions.iter().filter(|v| v.n > since) {
                for (path, to) in &v.changes {
                    changes.insert(path, to.as_ref());
                }
            }
            return Ok(json!({
                "version": repo.number(), "seal": repo.seal(repo.number()),
                "engine": repo.engine(), "changes": changes,
            }));
        }
        let n = version.unwrap_or_else(|| repo.number());
        if n > 0 {
            repo.check_version(n)?;
        }
        let old;
        let files = if n == repo.number() {
            &repo.files
        } else {
            old = repo.at(n);
            &old
        };
        Ok(json!({
            "version": n, "seal": repo.seal(n), "engine": repo.engine(), "files": files,
        }))
    }

    /// Versions, la plus récente d'abord ; seulement celles qui touchent `path` s'il est donné.
    ///
    /// # Errors
    /// Droits manquants.
    pub fn project_versions(
        &self,
        who: &Caller,
        id: &str,
        before: Option<u64>,
        path: Option<&str>,
        limit: usize,
    ) -> Res<Value> {
        self.require(who, id, Permission::View)?;
        let mut repos = self.repos();
        let repo = self.repo(&mut repos, id)?;
        let list: Vec<Value> = repo
            .versions
            .iter()
            .rev()
            .filter(|v| before.is_none_or(|b| v.n < b))
            .filter(|v| path.is_none_or(|p| v.changes.contains_key(p)))
            .take(limit.clamp(1, 200))
            .map(|v| {
                // La première version d'un projet peut avoir des milliers de fichiers.
                let some: BTreeMap<&str, &Option<FileRef>> = v
                    .changes
                    .iter()
                    .filter(|(p, _)| path.is_none_or(|only| only == p.as_str()))
                    .take(50)
                    .map(|(p, f)| (p.as_str(), f))
                    .collect();
                json!({
                    "n": v.n, "time": v.time, "who": v.who, "ai": v.ai, "message": v.message,
                    "engine": v.engine, "label": repo.labels.get(&v.n),
                    "count": v.changes.len(), "changes": some,
                })
            })
            .collect();
        Ok(json!({ "versions": list, "last": repo.number() }))
    }

    /// Chemin et taille d'un contenu de ce projet.
    ///
    /// # Errors
    /// Droits manquants, contenu inconnu de ce projet.
    pub fn object(&self, who: &Caller, id: &str, hash: &str) -> Res<(PathBuf, u64)> {
        self.require(who, id, Permission::View)?;
        let known = self.repo(&mut self.repos(), id)?.known.contains(hash);
        let path = object_path(&self.root, hash);
        match std::fs::metadata(&path) {
            Ok(m) if known => Ok((path, m.len())),
            _ => Err(TeamError::NotFound(format!(
                "fichier {hash} inconnu de ce projet"
            ))),
        }
    }

    /// Plusieurs petits contenus d'un coup, dans l'ordre demandé, jusqu'à [`CHUNK`] octets.
    ///
    /// # Errors
    /// Voir [`Self::object`].
    pub fn objects(&self, who: &Caller, id: &str, hashes: &[String]) -> Res<Vec<u8>> {
        self.require(who, id, Permission::View)?;
        let mut lot = Vec::new();
        for hash in hashes {
            let (path, size) = self.object(who, id, hash)?;
            if size > SMALL_FILE {
                return invalid(format!("fichier {hash} trop gros pour un lot"));
            }
            let bytes = std::fs::read(&path).map_err(|e| TeamError::file(&path, e))?;
            if !lot.is_empty() && lot.len() + bytes.len() + 40 > CHUNK {
                break;
            }
            pack(&mut lot, hash, &bytes);
        }
        Ok(lot)
    }

    // ----- Envoi -----------------------------------------------------------------------

    pub(crate) fn uploads_dir(&self, project: &str) -> PathBuf {
        self.root.join(UPLOADS_DIR).join(project)
    }

    /// `true` si ce projet a reçu ce contenu, déjà dans une version ou pas encore.
    fn received(&self, repo: &Repo, project: &str, hash: &str) -> bool {
        let sent = || {
            self.uploads_dir(project)
                .join(format!("{hash}.recu"))
                .exists()
        };
        (repo.known.contains(hash) || sent()) && object_path(&self.root, hash).exists()
    }

    /// Un contenu déjà envoyé à ce projet.
    pub(crate) fn received_file(&self, id: &str, hash: &str) -> Res<FileRef> {
        let mut repos = self.repos();
        if !is_hash(hash) || !self.received(self.repo(&mut repos, id)?, id, hash) {
            return Err(TeamError::NotFound(
                "fichier pas encore reçu : l'envoyer d'abord".to_owned(),
            ));
        }
        let path = object_path(&self.root, hash);
        let size = std::fs::metadata(&path).map_err(|e| TeamError::file(&path, e))?;
        Ok(FileRef {
            hash: hash.to_owned(),
            size: size.len(),
        })
    }

    /// Droit d'envoyer un contenu : pour le projet, ou pour une démo.
    fn may_send(&self, who: &Caller, id: &str) -> Res<()> {
        match self.require(who, id, Permission::Edit) {
            Err(e) if self.require(who, id, Permission::Demo).is_err() => Err(e),
            _ => Ok(()),
        }
    }

    fn mark_received(&self, project: &str, hash: &str) -> Res<()> {
        let path = self.uploads_dir(project).join(format!("{hash}.recu"));
        std::fs::write(&path, b"").map_err(|e| TeamError::file(&path, e))
    }

    /// Ce que le serveur a déjà de chaque envoi : `null` s'il est complet, sinon le nombre
    /// d'octets reçus.
    ///
    /// # Errors
    /// Droits manquants.
    pub fn uploads(&self, who: &Caller, id: &str, keys: &[String]) -> Res<Value> {
        self.may_send(who, id)?;
        let mut repos = self.repos();
        let repo = self.repo(&mut repos, id)?;
        let dir = self.uploads_dir(id);
        let mut out = serde_json::Map::new();
        for key in keys.iter().filter(|k| is_hash(k)) {
            let done = std::fs::read_to_string(dir.join(format!("{key}.fini")))
                .ok()
                .filter(|h| self.received(repo, id, h));
            let state = if let Some(hash) = done {
                json!({ "hash": hash })
            } else if self.received(repo, id, key) {
                json!({ "hash": key })
            } else {
                let have = std::fs::metadata(dir.join(format!("{key}.part")));
                json!({ "have": have.map_or(0, |m| m.len()) })
            };
            out.insert(key.clone(), state);
        }
        Ok(Value::Object(out))
    }

    /// Reçoit un morceau de fichier. `key` nomme l'envoi (voir [`Piece::named`]). Au dernier morceau, l'empreinte est calculée et renvoyée.
    ///
    /// # Errors
    /// Droits manquants, morceau hors de sa place, contenu différent de son empreinte.
    pub fn receive(
        &self,
        who: &Caller,
        id: &str,
        key: &str,
        piece: Piece,
        bytes: &[u8],
    ) -> Res<Value> {
        let Piece {
            offset,
            size,
            named,
        } = piece;
        self.may_send(who, id)?;
        if !is_hash(key) {
            return invalid("nom d'envoi refusé : 64 caractères hexadécimaux attendus");
        }
        let slot = format!("{id}/{key}");
        let free = self
            .sending
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(slot.clone());
        if !free {
            return Err(TeamError::Conflict(
                "ce fichier est déjà en cours d'envoi".to_owned(),
            ));
        }
        let _slot = Sending {
            team: self,
            key: slot,
        };
        let dir = self.uploads_dir(id);
        create_dir(&dir)?;
        let part = dir.join(format!("{key}.part"));
        let err = |e: std::io::Error| TeamError::file(&part, e);
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&part)
            .map_err(err)?;
        let have = file.metadata().map_err(err)?.len();
        if have != offset {
            // L'auteur reprend là où le serveur en est vraiment.
            return Ok(json!({ "have": have }));
        }
        let after = have + bytes.len() as u64;
        if after > size {
            return invalid(format!(
                "morceau trop long : {after} octets reçus sur {size}"
            ));
        }
        if let Err(e) = file.write_all(bytes) {
            let _ = file.set_len(have);
            return Err(err(e));
        }
        if after < size {
            return Ok(json!({ "have": after }));
        }
        file.sync_all().map_err(err)?;
        drop(file);
        let (found, _) = hash_file(&part)?;
        if named && found.hash != key {
            // Le fichier a changé pendant l'envoi, ou un morceau est abîmé : tout reprendre.
            let _ = std::fs::remove_file(&part);
            return Err(TeamError::Conflict(
                "le fichier reçu ne correspond pas à son empreinte : à renvoyer".to_owned(),
            ));
        }
        move_object(&self.root, &found.hash, &part)?;
        self.mark_received(id, &found.hash)?;
        if !named {
            let done = dir.join(format!("{key}.fini"));
            std::fs::write(&done, &found.hash).map_err(|e| TeamError::file(&done, e))?;
        }
        Ok(json!({ "hash": found.hash }))
    }

    /// Reçoit un lot de petits fichiers.
    ///
    /// # Errors
    /// Droits manquants, lot abîmé : rien n'est alors gardé.
    pub fn receive_lot(&self, who: &Caller, id: &str, lot: &[u8]) -> Res<Value> {
        self.may_send(who, id)?;
        let files = unpack(lot).map_err(TeamError::Invalid)?;
        create_dir(&self.uploads_dir(id))?;
        for (f, bytes) in &files {
            keep_object(&self.root, &f.hash, bytes)?;
            self.mark_received(id, &f.hash)?;
        }
        Ok(json!({ "received": files.len() }))
    }

    /// Trie des chemins avant un envoi depuis le panneau : ce qui ne partira pas, et ce qui
    /// ressemble à un secret par son nom. Donne aussi de quoi repérer un secret par son contenu,
    /// que le navigateur vérifie sans l'envoyer.
    ///
    /// # Errors
    /// Droits manquants.
    pub fn check_names(&self, who: &Caller, id: &str, paths: &[String]) -> Res<Value> {
        self.require(who, id, Permission::Edit)?;
        let (mut left, mut suspects) = (BTreeMap::new(), BTreeMap::new());
        for path in paths {
            if let Err(why) = check_path(path) {
                left.insert(path, why);
            } else if let Some(why) = suspect(path, b"") {
                suspects.insert(path, why);
            }
        }
        Ok(json!({
            "ignored": left, "suspects": suspects,
            "tokens": crate::share::TOKENS, "private_key": crate::share::PRIVATE_KEY,
        }))
    }

    /// Ouvre un `.zip` déjà envoyé et range ses fichiers, sans rien changer au projet. Renvoie
    /// ce qui partirait, ce qui est laissé de côté et ce qui ressemble à un secret.
    ///
    /// # Errors
    /// Droits manquants, archive illisible ou démesurée.
    pub fn unpack_archive(&self, who: &Caller, id: &str, hash: &str) -> Res<Value> {
        self.require(who, id, Permission::Edit)?;
        if !is_hash(hash) || !self.received(self.repo(&mut self.repos(), id)?, id, hash) {
            return Err(TeamError::NotFound("archive non reçue".to_owned()));
        }
        let path = object_path(&self.root, hash);
        let bad = |e: String| TeamError::Invalid(format!("ce .zip ne s'ouvre pas : {e}"));
        let file = std::fs::File::open(&path).map_err(|e| TeamError::file(&path, e))?;
        let mut zip = zip::ZipArchive::new(BufReader::new(file)).map_err(|e| bad(e.to_string()))?;
        if zip.len() > MAX_FILES * 2 {
            return invalid(format!("trop de fichiers ({MAX_FILES} au plus)"));
        }
        let mut names = Vec::new();
        for i in 0..zip.len() {
            let entry = zip.by_index_raw(i).map_err(|e| bad(e.to_string()))?;
            if entry.is_dir() || entry.is_symlink() {
                continue;
            }
            let name = entry.name().map_err(|e| bad(e.to_string()))?;
            names.push((i, name.replace('\\', "/")));
        }
        let top = common_folder(names.iter().map(|(_, n)| n.as_str()));
        let (mut files, mut left, mut suspects) = (Files::new(), Vec::new(), Vec::new());
        let mut total = 0u64;
        let dir = self.uploads_dir(id);
        let work = dir.join(format!("{hash}.zip.part"));
        for (i, name) in names {
            let rel = name.strip_prefix(&top).unwrap_or(&name).to_owned();
            if let Err(why) = check_path(&rel) {
                left.push(json!({ "path": rel, "why": why }));
                continue;
            }
            let entry = zip.by_index(i).map_err(|e| bad(e.to_string()))?;
            let room = MAX_UNPACKED - total;
            let mut out = std::fs::File::create(&work).map_err(|e| TeamError::file(&work, e))?;
            let n = std::io::copy(&mut entry.take(room + 1), &mut out)
                .map_err(|e| bad(format!("{name} : {e}")))?;
            total += n;
            if n > room {
                let _ = std::fs::remove_file(&work);
                return invalid("contenu décompressé trop gros (100 Go au plus)");
            }
            out.sync_all().map_err(|e| TeamError::file(&work, e))?;
            drop(out);
            let (found, start) = hash_file(&work)?;
            if let Some(why) = suspect(&rel, &start) {
                suspects.push(json!({ "path": rel, "why": why }));
            }
            move_object(&self.root, &found.hash, &work)?;
            self.mark_received(id, &found.hash)?;
            files.insert(rel, found);
        }
        Ok(json!({ "files": files, "ignored": left, "suspects": suspects }))
    }

    // ----- Versions --------------------------------------------------------------------

    /// Ajoute une version. Tout passe, ou rien : un fichier changé par quelqu'un d'autre depuis
    /// ([`Change::from`]) fait refuser l'ensemble.
    ///
    /// # Errors
    /// Droits manquants, chemin refusé, fichier pas encore reçu, autre version du moteur, ou
    /// [`TeamError::Conflict`].
    pub fn commit(&self, who: &Caller, id: &str, commit: &Commit) -> Res<Value> {
        let role = self.require(who, id, Permission::Edit)?;
        if commit.raise_engine {
            self.require(who, id, Permission::Members)?;
        }
        let message = short(&commit.message)?;
        if commit.engine.len() > 32 || commit.engine.chars().any(char::is_control) {
            return invalid("version du moteur illisible");
        }
        let mut repos = self.repos();
        let repo = self.repo(&mut repos, id)?;
        if !(commit.raise_engine
            && crate::share::engine_series(&commit.engine)
                > crate::share::engine_series(repo.engine()))
        {
            check_engine(repo.engine(), &commit.engine).map_err(TeamError::Invalid)?;
        }
        let mut changes = BTreeMap::new();
        let mut moved = Vec::new();
        let mut closed = None;
        for (path, Change { from, to }) in &commit.changes {
            check_path(path).map_err(|e| TeamError::Invalid(format!("{path} : {e}")))?;
            let now = repo.files.get(path);
            if now == to.as_ref() {
                continue;
            }
            if now.map(|f| &f.hash) != from.as_ref() {
                moved.push(path.as_str());
                continue;
            }
            if !role.can_edit(path) {
                return Err(TeamError::Forbidden(format!(
                    "le rôle « {} » ne permet pas de modifier « {path} » ; fichiers permis : {}",
                    role.name,
                    role.only.join(", ")
                )));
            }
            closed = closed.or_else(|| self.live_refusal(who, id, path, &commit.live));
            if let Some(f) = to {
                let real = std::fs::metadata(object_path(&self.root, &f.hash)).map(|m| m.len());
                if !is_hash(&f.hash) || !self.received(repo, id, &f.hash) {
                    return invalid(format!("contenu de « {path} » pas encore envoyé"));
                }
                if real.ok() != Some(f.size) {
                    return invalid(format!("taille de « {path} » fausse"));
                }
            }
            changes.insert(path.clone(), to.clone());
        }
        if !moved.is_empty() {
            let more = moved.len().saturating_sub(5);
            moved.truncate(5);
            return Err(TeamError::Conflict(format!(
                "changé par quelqu'un d'autre entre-temps : {}{}",
                moved.join(", "),
                if more > 0 {
                    format!(" et {more} autres")
                } else {
                    String::new()
                }
            )));
        }
        // Occupé par quelqu'un d'autre depuis que l'auteur a lu l'état du projet.
        if let Some(why) = closed {
            return Err(TeamError::Conflict(why));
        }
        if changes.is_empty() && !commit.raise_engine {
            // Une scène en direct revenue à son état enregistré l'est toujours.
            let n = repo.number();
            drop(repos);
            if !commit.live.is_empty() {
                let paths: Vec<_> = commit.live.keys().map(|p| (p.clone(), true)).collect();
                self.live_committed(who, id, n, &paths, &commit.live, false);
            }
            return Ok(json!({ "version": n }));
        }
        check_together(&repo.files, &changes)?;
        let message = if message.is_empty() {
            self.live_message(id, &commit.live)
        } else {
            message
        };
        let paths = touched_paths(&changes);
        let n = self.add_version(who, id, repo, message, commit.engine.clone(), changes)?;
        drop(repos);
        self.live_committed(who, id, n, &paths, &commit.live, false);
        Ok(json!({ "version": n }))
    }

    fn add_version(
        &self,
        who: &Caller,
        id: &str,
        repo: &mut Repo,
        message: String,
        engine: String,
        changes: BTreeMap<String, Option<FileRef>>,
    ) -> Res<u64> {
        let name = self
            .lock()
            .data
            .accounts
            .get(&who.account)
            .map_or_else(|| who.account.clone(), |a| a.name.clone());
        let version = Version {
            n: repo.number() + 1,
            time: self.now(),
            who: name,
            ai: who.ai,
            message,
            engine,
            changes,
        };
        let n = version.n;
        let line = Line::Version(version);
        append(&self.history_path(id), &line)?;
        if let Line::Version(v) = line {
            repo.apply(v);
        }
        Ok(n)
    }

    /// Remet le projet, ou seulement `paths`, dans l'état de la version `version`. C'est une
    /// nouvelle version : rien n'est perdu.
    ///
    /// # Errors
    /// Droits manquants, version ou fichier inconnu.
    pub fn restore_version(
        &self,
        who: &Caller,
        id: &str,
        version: u64,
        paths: &[String],
    ) -> Res<Value> {
        let role: Role = self.require(who, id, Permission::Restore)?;
        let mut repos = self.repos();
        let repo = self.repo(&mut repos, id)?;
        repo.check_version(version)?;
        let old = repo.at(version);
        let wanted: BTreeSet<&String> = if paths.is_empty() {
            old.keys().chain(repo.files.keys()).collect()
        } else {
            paths.iter().collect()
        };
        let mut changes = BTreeMap::new();
        for path in wanted {
            let (then, now) = (old.get(path), repo.files.get(path));
            if then.is_none() && now.is_none() {
                return Err(TeamError::NotFound(format!(
                    "« {path} » n'existe ni maintenant ni à la version {version}"
                )));
            }
            if then == now {
                continue;
            }
            if !role.only.is_empty() && !role.can_edit(path) {
                return Err(TeamError::Forbidden(format!(
                    "le rôle « {} » ne permet pas de modifier « {path} »",
                    role.name
                )));
            }
            if let Some(why) = self.restore_refusal(who, id, path) {
                return Err(TeamError::Conflict(why));
            }
            changes.insert(path.clone(), then.cloned());
        }
        if changes.is_empty() {
            return Ok(json!({ "version": repo.number(), "changed": 0 }));
        }
        check_together(&repo.files, &changes)?;
        let count = changes.len();
        let touched = touched_paths(&changes);
        let engine = repo.engine().to_owned();
        let message = if paths.is_empty() {
            format!("Retour à la version {version}")
        } else {
            format!("Fichiers repris de la version {version}")
        };
        let n = self.add_version(who, id, repo, message, engine, changes)?;
        drop(repos);
        self.live_committed(who, id, n, &touched, &BTreeMap::new(), true);
        self.note(
            Some(who),
            Some(id),
            format!("retour à la version {version} ({count} fichiers)"),
        );
        Ok(json!({ "version": n, "changed": count }))
    }

    /// Nomme une version (« Démo du 3 mars ») ; un nom vide l'efface.
    ///
    /// # Errors
    /// Droits manquants, version inconnue, nom trop long.
    pub fn name_version(&self, who: &Caller, id: &str, version: u64, label: &str) -> Res<()> {
        self.require(who, id, Permission::Edit)?;
        let label = short(label)?;
        let mut repos = self.repos();
        let repo = self.repo(&mut repos, id)?;
        repo.check_version(version)?;
        append(
            &self.history_path(id),
            &Line::Label {
                version,
                label: label.clone(),
            },
        )?;
        repo.name(version, label);
        Ok(())
    }

    // ----- Ménage et sauvegardes -------------------------------------------------------

    /// Contenus cités par les projets.
    pub(crate) fn needed_objects(&self, repos: &mut Repos) -> Res<HashSet<String>> {
        let ids: Vec<String> = self.lock().data.projects.keys().cloned().collect();
        let mut all = HashSet::new();
        for id in ids {
            all.extend(self.repo(repos, &id)?.known.iter().cloned());
            all.extend(self.showcase_hashes(&id)?);
        }
        Ok(all)
    }

    /// Efface les envois abandonnés et les contenus qui ne servent plus à aucun projet ni à
    /// aucune sauvegarde gardée. Au moindre doute, rien n'est effacé.
    ///
    /// # Errors
    /// Historique ou sauvegarde illisible.
    pub fn clean_objects(&self) -> Res<usize> {
        let _one = self.backup.lock().unwrap_or_else(PoisonError::into_inner);
        let mut repos = self.repos();
        let mut needed = self.needed_objects(&mut repos)?;
        for entry in entries(&self.root.join(BACKUPS_DIR)) {
            if entry.extension().is_some_and(|e| e == "zip") {
                needed.extend(crate::backup::objects_of(&entry)?);
            }
        }
        let mut gone = 0;
        for dir in entries(&self.root.join(UPLOADS_DIR)) {
            for file in entries(&dir) {
                if age(&file) > KEEP_UNUSED {
                    std::fs::remove_file(&file).map_err(|e| TeamError::file(&file, e))?;
                }
            }
        }
        for dir in entries(&self.root.join(OBJECTS_DIR)) {
            for file in entries(&dir) {
                let name = file
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or_default();
                if !needed.contains(name) && age(&file) > KEEP_UNUSED {
                    std::fs::remove_file(&file).map_err(|e| TeamError::file(&file, e))?;
                    gone += 1;
                }
            }
        }
        Ok(gone)
    }
}

fn entries(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .collect()
}

fn short(text: &str) -> Res<String> {
    let text = text.trim();
    if text.chars().count() > 200 || text.chars().any(char::is_control) {
        return invalid("200 caractères au plus, sur une seule ligne");
    }
    Ok(text.to_owned())
}

/// Deux noms qui ne diffèrent que par les majuscules sont le même fichier sous Windows, et un
/// nom ne peut pas être à la fois un fichier et un dossier.
fn check_together(files: &Files, changes: &BTreeMap<String, Option<FileRef>>) -> Res<()> {
    let mut all: BTreeMap<String, &str> = files
        .keys()
        .filter(|p| !changes.contains_key(*p))
        .map(|p| (p.to_lowercase(), p.as_str()))
        .collect();
    let added = || {
        changes
            .iter()
            .filter(|(_, to)| to.is_some())
            .map(|(p, _)| p)
    };
    for path in added() {
        if let Some(other) = all.insert(path.to_lowercase(), path) {
            return invalid(format!(
                "« {path} » et « {other} » seraient le même fichier sous Windows : en renommer un"
            ));
        }
    }
    if all.len() > MAX_FILES {
        return invalid(format!(
            "trop de fichiers dans ce projet ({MAX_FILES} au plus)"
        ));
    }
    for path in added() {
        let lower = path.to_lowercase();
        for (i, _) in lower.match_indices('/') {
            if let Some(file) = all.get(&lower[..i]) {
                return invalid(format!(
                    "« {file} » est un fichier : « {path} » ne peut pas être dedans"
                ));
            }
        }
        let inside = format!("{lower}/");
        if let Some((_, other)) = all.range(inside.clone()..).next()
            && other.to_lowercase().starts_with(&inside)
        {
            return invalid(format!("« {path} » est déjà un dossier (« {other} »)"));
        }
    }
    Ok(())
}

/// Un `.zip` contient souvent un seul dossier, celui du projet : on entre dedans.
fn common_folder<'a>(names: impl Iterator<Item = &'a str>) -> String {
    let mut top: Option<&str> = None;
    // Un Mac ajoute « __MACOSX/ » et des fichiers cachés à côté du dossier.
    for name in names.filter(|n| ignored(n).is_none() && !n.starts_with("__MACOSX/")) {
        let Some((first, _)) = name.split_once('/') else {
            return String::new();
        };
        if top.is_some_and(|t| t != first) {
            return String::new();
        }
        top = Some(first);
    }
    // « assets/ » seul est le contenu du projet, pas son dossier.
    top.filter(|t| !matches!(*t, "assets" | "resources"))
        .map_or_else(String::new, |t| format!("{t}/"))
}

/// Lit `path` à partir de `offset`.
pub(crate) fn open_at(path: &Path, offset: u64) -> Res<std::fs::File> {
    let mut file = std::fs::File::open(path).map_err(|e| TeamError::file(path, e))?;
    file.seek(SeekFrom::Start(offset))
        .map_err(|e| TeamError::file(path, e))?;
    Ok(file)
}
