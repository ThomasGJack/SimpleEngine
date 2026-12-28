//! Sauvegardes : une par jour, une avant chaque mise à jour, suppression ou restauration.
//!
//! Une archive contient `equipe.json`, le journal, le certificat du serveur (les éditeurs le
//! reconnaissent donc après une réinstallation) et l'historique des projets sous `save/`.
//! Le contenu des fichiers n'y est pas recopié chaque jour : il reste dans `objets/`, où rien de
//! ce que cite une sauvegarde gardée n'est effacé. Une sauvegarde **téléchargée** est complète :
//! elle contient aussi ces fichiers et suffit à remonter un serveur ailleurs.
//! La restauration prépare tout dans un dossier à part, puis échange : coupée au milieu, elle
//! est terminée ou annulée au démarrage suivant.

use std::collections::HashSet;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::PoisonError;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::TeamError;
use crate::repo::{HISTORY_FILE, OBJECTS_DIR, hashes_of, move_object, object_path};
use crate::share::{hash_file, is_hash};
use crate::showcase::{SHOWCASE_FILE, hashes_in};
use crate::store::{
    BACKUPS_DIR, DATA_FILE, JOURNAL_FILE, PROJECTS_DIR, SESSIONS_FILE, SETUP_FILE, TLS_DIR,
    TeamData, project_dir, read_json, write_json, write_private,
};
use crate::team::{Caller, Team};

/// Durée de garde des sauvegardes (jours). Les trois plus récentes restent toujours.
pub const KEEP_DAYS: u64 = 14;

const WORK_DIR: &str = "restauration.tmp";
const READY: &str = "pret";
const INFO_FILE: &str = "sauvegarde.json";
/// Fichiers du serveur gardés dans l'archive, en plus des projets.
const TLS_FILES: [&str; 2] = [crate::tls::INTERNAL_CERT, crate::tls::INTERNAL_KEY];

type Res<T> = Result<T, TeamError>;

/// Une sauvegarde du serveur.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupInfo {
    /// Nom du fichier.
    #[serde(default)]
    pub name: String,
    /// Date (secondes Unix).
    pub time: u64,
    /// `quotidienne`, `manuelle`, `mise-a-jour`, `suppression` ou `restauration`.
    pub reason: String,
    /// Taille en octets.
    #[serde(default)]
    pub bytes: u64,
    /// Équipe.
    pub team: String,
    /// Nombre de comptes.
    pub accounts: usize,
    /// Projets : identifiant et nom.
    pub projects: Vec<(String, String)>,
}

impl Team {
    fn backups_dir(&self) -> PathBuf {
        self.root.join(BACKUPS_DIR)
    }

    /// Crée une sauvegarde maintenant et retire les trop vieilles.
    ///
    /// # Errors
    /// Fichier illisible ou disque plein.
    pub fn backup_now(&self, reason: &str) -> Res<BackupInfo> {
        let _one = self.backup.lock().unwrap_or_else(PoisonError::into_inner);
        self.write_backup(reason)
    }

    fn write_backup(&self, reason: &str) -> Res<BackupInfo> {
        let time = self.now();
        let data = self.lock().data.clone();
        let civil = se_deploy::Civil::from_unix(i64::try_from(time).unwrap_or(0));
        let dir = self.backups_dir();
        let name = (0..)
            .map(|n| {
                let more = if n == 0 {
                    String::new()
                } else {
                    format!("-{n}")
                };
                format!("equipe-{}{more}-{reason}.zip", civil.stamp())
            })
            .find(|n| !dir.join(n).exists())
            .unwrap_or_default();
        let mut info = BackupInfo {
            name: name.clone(),
            time,
            reason: reason.to_owned(),
            bytes: 0,
            team: data.name.clone(),
            accounts: data.accounts.len(),
            projects: data
                .projects
                .iter()
                .map(|(id, p)| (id.clone(), p.name.clone()))
                .collect(),
        };
        let json = |v: Result<Vec<u8>, serde_json::Error>| v.map_err(|e| TeamError::file(&dir, e));
        let mut files: Vec<(String, Vec<u8>)> = vec![
            (
                INFO_FILE.to_owned(),
                json(serde_json::to_vec_pretty(&info))?,
            ),
            (
                DATA_FILE.to_owned(),
                json(serde_json::to_vec_pretty(&data))?,
            ),
        ];
        let others = std::iter::once(JOURNAL_FILE.to_owned())
            .chain(TLS_FILES.iter().map(|f| format!("{TLS_DIR}/{f}")));
        for rel in others {
            let path = self.root.join(&rel);
            match std::fs::read(&path) {
                Ok(bytes) => files.push((rel, bytes)),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(TeamError::file(&path, e)),
            }
        }
        let extra: Vec<(&str, &[u8])> = files
            .iter()
            .map(|(n, b)| (n.as_str(), b.as_slice()))
            .collect();
        let out = dir.join(&name);
        se_deploy::backup::create_archive(&self.root.join(PROJECTS_DIR), &dir, &extra, &out)
            .map_err(|e| TeamError::file(&out, e))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&out, std::fs::Permissions::from_mode(0o600))
                .map_err(|e| TeamError::file(&out, e))?;
        }
        info.bytes = std::fs::metadata(&out).map_or(0, |m| m.len());
        self.prune(time);
        self.note(None, None, format!("sauvegarde {reason} : {name}"));
        Ok(info)
    }

    fn prune(&self, now: u64) {
        for old in self.list_backups().into_iter().skip(3) {
            if old.time + KEEP_DAYS * 86_400 < now {
                let _ = std::fs::remove_file(self.backups_dir().join(&old.name));
            }
        }
    }

    /// Sauvegardes du disque, la plus récente d'abord. Un fichier illisible est ignoré.
    #[must_use]
    pub fn list_backups(&self) -> Vec<BackupInfo> {
        let mut all: Vec<BackupInfo> = std::fs::read_dir(self.backups_dir())
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().into_string().ok()?;
                if !name.ends_with(".zip") {
                    return None;
                }
                let mut info = Archive::open(&e.path()).ok()?.info;
                info.bytes = e.metadata().map_or(0, |m| m.len());
                info.name = name;
                Some(info)
            })
            .collect();
        all.sort_by(|a, b| (b.time, &b.name).cmp(&(a.time, &a.name)));
        all
    }

    /// `true` si l'heure de la sauvegarde quotidienne est passée sans qu'elle soit faite.
    #[must_use]
    pub fn daily_backup_due(&self) -> bool {
        let now = self.now();
        let hour = {
            let inner = self.lock();
            if inner.data.accounts.is_empty() {
                return false;
            }
            u64::from(inner.data.backup_hour)
        };
        let today = now - now % 86_400 + hour * 3600;
        let slot = if today > now { today - 86_400 } else { today };
        !self
            .list_backups()
            .iter()
            .any(|b| b.reason == "quotidienne" && b.time >= slot)
    }

    /// Liste pour le panneau.
    ///
    /// # Errors
    /// Réservé aux administrateurs.
    pub fn backups(&self, who: &Caller) -> Res<Value> {
        self.admin(who)?;
        Ok(json!({ "backups": self.list_backups(), "keep_days": KEEP_DAYS }))
    }

    /// Sauvegarde demandée depuis le panneau.
    ///
    /// # Errors
    /// Réservé aux administrateurs ; disque plein.
    pub fn make_backup(&self, who: &Caller) -> Res<BackupInfo> {
        self.admin(who)?;
        self.backup_now("manuelle")
    }

    /// Chemin d'une sauvegarde à télécharger.
    ///
    /// # Errors
    /// Réservé aux administrateurs ; nom inconnu.
    pub fn backup_file(&self, who: &Caller, name: &str) -> Res<PathBuf> {
        self.admin_person(who)?;
        let path = self.known_backup(name)?;
        self.note(Some(who), None, format!("sauvegarde téléchargée : {name}"));
        Ok(path)
    }

    /// Le nom doit être celui d'une sauvegarde listée : aucun chemin n'est accepté.
    fn known_backup(&self, name: &str) -> Res<PathBuf> {
        let all = self.list_backups();
        if all.iter().any(|b| b.name == name) {
            return Ok(self.backups_dir().join(name));
        }
        let names: Vec<&str> = all.iter().take(10).map(|b| b.name.as_str()).collect();
        Err(TeamError::NotFound(format!(
            "sauvegarde « {name} » inconnue ; sauvegardes : {}",
            names.join(", ")
        )))
    }

    /// Restaure tout le serveur, ou un seul projet si `project` est donné. L'état actuel est
    /// sauvegardé d'abord. Une restauration complète déconnecte tout le monde.
    ///
    /// # Errors
    /// Réservé aux administrateurs ; sauvegarde inconnue ou abîmée : rien n'est alors changé.
    pub fn restore(&self, who: &Caller, name: &str, project: Option<&str>) -> Res<()> {
        self.admin_person(who)?;
        let path = self.known_backup(name)?;
        match project {
            None => {
                let by = self
                    .lock()
                    .data
                    .accounts
                    .get(&who.account)
                    .map(|a| a.name.clone());
                self.restore_archive(&path)?;
                self.note(
                    None,
                    None,
                    format!(
                        "serveur restauré depuis {name} par {}",
                        by.unwrap_or_default()
                    ),
                );
            }
            Some(id) => {
                self.restore_project(&path, id)?;
                self.note(
                    Some(who),
                    Some(id),
                    format!("projet restauré depuis {name}"),
                );
            }
        }
        Ok(())
    }

    /// Restaure tout le serveur depuis un fichier (ligne de commande, serveur neuf).
    ///
    /// # Errors
    /// Archive abîmée ou d'une autre origine : rien n'est alors changé.
    pub fn restore_archive(&self, path: &Path) -> Res<BackupInfo> {
        let _one = self.backup.lock().unwrap_or_else(PoisonError::into_inner);
        let mut archive = Archive::open(path)?;
        let data = archive.data()?;
        let work = self.root.join(WORK_DIR);
        clear(&work)?;
        archive.extract(&self.root, &work, "", |_| true)?;
        self.find_objects(path, &work)?;
        write_json(&work.join(DATA_FILE), &data)?;
        if !self.needs_setup() {
            self.write_backup("restauration")?;
        }
        write_private(&work.join(READY), b"")?;
        let mut repos = self.repos();
        self.close_halls();
        let mut inner = self.lock();
        repos.clear();
        self.trials.close_demos(None);
        swap(&self.root)?;
        self.forget_showcase(None);
        inner.data = data;
        inner.sessions.clear();
        Ok(archive.info)
    }

    fn restore_project(&self, path: &Path, id: &str) -> Res<()> {
        let _one = self.backup.lock().unwrap_or_else(PoisonError::into_inner);
        let mut archive = Archive::open(path)?;
        let data = archive.data()?;
        let Some(mut project) = data.projects.get(id).cloned() else {
            let known: Vec<&str> = data.projects.keys().map(String::as_str).collect();
            return Err(TeamError::NotFound(format!(
                "projet « {id} » absent de cette sauvegarde ; projets : {}",
                known.join(", ")
            )));
        };
        let work = self.root.join(WORK_DIR);
        clear(&work)?;
        let prefix = format!("{id}/");
        archive.extract(&self.root, &work, &prefix, |n| {
            n.starts_with("save/") || n.starts_with("objets/")
        })?;
        self.find_objects(path, &work)?;
        let fresh = work.join(PROJECTS_DIR).join(id);
        create_dir(&fresh)?;
        self.write_backup("restauration")?;

        let live = project_dir(&self.root, id);
        let old = work.join("ancien").join(id);
        create_dir(&work.join("ancien"))?;
        create_dir(&self.root.join(PROJECTS_DIR))?;
        let mut repos = self.repos();
        repos.remove(id);
        self.close_hall(id);
        if live.exists() {
            rename(&live, &old)?;
        }
        self.trials.close_demos(Some(id));
        rename(&fresh, &live)?;
        self.forget_showcase(Some(id));
        let mut inner = self.lock();
        if !inner.data.projects.contains_key(id) {
            // Projet supprimé depuis : il revient avec ses membres encore présents.
            let mut next = inner.data.clone();
            project.members.retain(|account, m| {
                next.accounts.contains_key(account) && next.role(&m.role).is_some()
            });
            next.projects.insert(id.to_owned(), project);
            write_json(&self.root.join(DATA_FILE), &next)?;
            inner.data = next;
        }
        drop(inner);
        drop(repos);
        clear(&work)
    }

    /// Vérifie que le contenu de chaque fichier cité est là. Il peut aussi attendre dans un
    /// dossier `objets` posé à côté de l'archive (copie faite sur un stockage S3).
    fn find_objects(&self, archive: &Path, work: &Path) -> Res<()> {
        let beside = archive.parent().map(|d| d.join(OBJECTS_DIR));
        let mut missing = 0usize;
        for project in std::fs::read_dir(work.join(PROJECTS_DIR))
            .into_iter()
            .flatten()
            .flatten()
        {
            let mut cited = HashSet::new();
            let path = project.path().join(HISTORY_FILE);
            if let Ok(file) = std::fs::File::open(&path) {
                cited.extend(hashes_of(file).map_err(|e| TeamError::file(&path, e))?);
            }
            let path = project.path().join(SHOWCASE_FILE);
            if let Ok(bytes) = std::fs::read(&path) {
                cited.extend(hashes_in(&bytes).map_err(|e| TeamError::file(&path, e))?);
            }
            for hash in cited {
                if !is_hash(&hash) {
                    return Err(TeamError::file(
                        archive,
                        format!("empreinte « {hash} » refusée"),
                    ));
                }
                if object_path(&self.root, &hash).exists() {
                    continue;
                }
                let copy = beside
                    .as_ref()
                    .map(|d| d.join(&hash))
                    .filter(|p| p.exists());
                let Some(from) = copy else {
                    missing += 1;
                    continue;
                };
                let tmp = work.join("objet.tmp");
                std::fs::copy(&from, &tmp).map_err(|e| TeamError::file(&from, e))?;
                keep_checked(&self.root, &hash, &tmp)?;
            }
        }
        if missing == 0 {
            return Ok(());
        }
        Err(TeamError::file(
            archive,
            format!(
                "il manque le contenu de {missing} fichiers : utiliser une sauvegarde téléchargée \
                 depuis le panneau (complète), ou poser le dossier « {OBJECTS_DIR} » à côté de \
                 celle-ci"
            ),
        ))
    }

    /// Écrit une sauvegarde complète : celle du disque, plus le contenu des fichiers.
    ///
    /// # Errors
    /// Sauvegarde ou fichier illisible, ou envoi interrompu.
    pub(crate) fn write_full_backup(&self, path: &Path, out: impl Write) -> Res<()> {
        let err = |e: &dyn std::fmt::Display| TeamError::file(path, e);
        let mut archive = Archive::open(path)?;
        let mut zip = ZipWriter::new_stream(out);
        let options = SimpleFileOptions::default().unix_permissions(0o600);
        for i in 0..archive.zip.len() {
            let mut entry = archive.zip.by_index(i).map_err(|e| err(&e))?;
            let name = entry.name().map_err(|e| err(&e))?.into_owned();
            zip.start_file(name, options).map_err(|e| err(&e))?;
            std::io::copy(&mut entry, &mut zip).map_err(|e| err(&e))?;
        }
        // Déjà compressés pour la plupart (images, sons, modèles).
        let stored = options
            .compression_method(CompressionMethod::Stored)
            .large_file(true);
        let mut hashes: Vec<String> = objects_of(path)?.into_iter().collect();
        hashes.sort();
        for hash in hashes {
            let from = object_path(&self.root, &hash);
            let mut file = std::fs::File::open(&from).map_err(|e| TeamError::file(&from, e))?;
            zip.start_file(format!("{OBJECTS_DIR}/{hash}"), stored)
                .map_err(|e| err(&e))?;
            std::io::copy(&mut file, &mut zip).map_err(|e| err(&e))?;
        }
        zip.finish().map_err(|e| err(&e))?;
        Ok(())
    }

    /// Envoie la sauvegarde sur le stockage S3 des variables `SE_S3_*`, s'il est réglé.
    ///
    /// # Errors
    /// Réglage incomplet, envoi refusé.
    pub fn copy_to_s3(&self, info: &BackupInfo) -> Res<bool> {
        let net = |e: se_deploy::DeployError| TeamError::Network(e.to_string());
        let Some(config) = se_deploy::S3Config::from_env().map_err(net)? else {
            return Ok(false);
        };
        let path = self.backups_dir().join(&info.name);
        let bytes = std::fs::read(&path).map_err(|e| TeamError::file(&path, e))?;
        let s3 = se_deploy::S3Client::new(config);
        let key = format!("{}equipe/{}", s3.config().prefix, info.name);
        // Le contenu des fichiers ne part qu'une fois. L'archive vient en dernier : si elle est
        // là, tout ce qu'elle cite y est aussi.
        let folder = format!("{}equipe/{OBJECTS_DIR}/", s3.config().prefix);
        let there: HashSet<String> = s3
            .list_objects(&folder)
            .map_err(net)?
            .into_iter()
            .map(|o| o.key)
            .collect();
        for hash in objects_of(&path)? {
            let key = format!("{folder}{hash}");
            if !there.contains(&key) {
                let from = object_path(&self.root, &hash);
                let bytes = std::fs::read(&from).map_err(|e| TeamError::file(&from, e))?;
                s3.put_object(&key, &bytes).map_err(net)?;
            }
        }
        s3.put_object(&key, &bytes).map_err(net)?;
        Ok(true)
    }
}

/// Contenus cités par une sauvegarde.
pub(crate) fn objects_of(path: &Path) -> Res<HashSet<String>> {
    let err = |e: &dyn std::fmt::Display| TeamError::file(path, e);
    let mut archive = Archive::open(path)?;
    let mut all = HashSet::new();
    for i in 0..archive.zip.len() {
        let mut entry = archive.zip.by_index(i).map_err(|e| err(&e))?;
        let name = entry.name().map_err(|e| err(&e))?.into_owned();
        if name.starts_with("save/") && name.ends_with(&format!("/{HISTORY_FILE}")) {
            all.extend(hashes_of(entry).map_err(|e| err(&e))?);
        } else if name.starts_with("save/") && name.ends_with(&format!("/{SHOWCASE_FILE}")) {
            let mut bytes = Vec::new();
            entry.read_to_end(&mut bytes).map_err(|e| err(&e))?;
            all.extend(hashes_in(&bytes).map_err(|e| err(&e))?);
        }
    }
    Ok(all)
}

/// Range un contenu venu d'ailleurs, si son empreinte est la bonne.
fn keep_checked(root: &Path, hash: &str, tmp: &Path) -> Res<()> {
    let (found, _) = hash_file(tmp)?;
    if found.hash != hash {
        return Err(TeamError::file(
            tmp,
            format!("fichier {hash} abîmé dans la sauvegarde"),
        ));
    }
    move_object(root, hash, tmp)
}

struct Archive {
    path: PathBuf,
    zip: ZipArchive<std::io::BufReader<std::fs::File>>,
    info: BackupInfo,
}

impl Archive {
    fn open(path: &Path) -> Res<Self> {
        let err = |e: &dyn std::fmt::Display| {
            TeamError::file(
                path,
                format!("ce n'est pas une sauvegarde d'équipe lisible ({e})"),
            )
        };
        let file = std::fs::File::open(path).map_err(|e| TeamError::file(path, e))?;
        let mut zip = ZipArchive::new(std::io::BufReader::new(file)).map_err(|e| err(&e))?;
        let info = read_entry(&mut zip, INFO_FILE).map_err(|e| err(&e))?;
        let info = serde_json::from_slice(&info).map_err(|e| err(&e))?;
        Ok(Self {
            path: path.to_path_buf(),
            zip,
            info,
        })
    }

    fn data(&mut self) -> Res<TeamData> {
        let bytes =
            read_entry(&mut self.zip, DATA_FILE).map_err(|e| TeamError::file(&self.path, e))?;
        let data: TeamData =
            serde_json::from_slice(&bytes).map_err(|e| TeamError::file(&self.path, e))?;
        data.check().map_err(|e| TeamError::file(&self.path, e))?;
        Ok(data)
    }

    /// Extrait vers `work` : `save/X` devient `projets/X`, limité à ce qui commence par
    /// `prefix`. Chaque fichier est relu en entier : une archive abîmée est refusée ici.
    /// Les contenus (`objets/`) vont tout de suite à leur place dans `root` : en trop, ils ne
    /// gênent pas, et le ménage les retire.
    fn extract(
        &mut self,
        root: &Path,
        work: &Path,
        prefix: &str,
        keep: impl Fn(&str) -> bool,
    ) -> Res<()> {
        create_dir(&work.join(PROJECTS_DIR))?;
        for i in 0..self.zip.len() {
            let mut entry = self
                .zip
                .by_index(i)
                .map_err(|e| TeamError::file(&self.path, e))?;
            let name = entry
                .name()
                .map_err(|e| TeamError::file(&self.path, e))?
                .into_owned();
            if entry.is_dir() || name == INFO_FILE || name == DATA_FILE || !keep(&name) {
                continue;
            }
            if let Some(hash) = name.strip_prefix("objets/") {
                if !is_hash(hash) {
                    return Err(TeamError::file(&self.path, format!("« {name} » refusé")));
                }
                if object_path(root, hash).exists() {
                    continue;
                }
                let tmp = work.join("objet.tmp");
                let mut file = std::fs::File::create(&tmp).map_err(|e| TeamError::file(&tmp, e))?;
                std::io::copy(&mut entry, &mut file)
                    .and_then(|_| file.sync_all())
                    .map_err(|e| TeamError::file(&self.path, format!("{name} : {e}")))?;
                drop(file);
                keep_checked(root, hash, &tmp)?;
                continue;
            }
            let rel = match name.strip_prefix("save/") {
                Some(rest) if !rest.starts_with(prefix) => continue,
                Some(rest) => format!("{PROJECTS_DIR}/{rest}"),
                None if name == JOURNAL_FILE => name.clone(),
                None if TLS_FILES.iter().any(|f| name == format!("{TLS_DIR}/{f}")) => name.clone(),
                None => continue,
            };
            let Some(rel) = crate::roles::clean_path(&rel) else {
                return Err(TeamError::file(
                    &self.path,
                    format!("chemin « {name} » refusé : il sort du dossier du serveur"),
                ));
            };
            let out = work.join(rel);
            if let Some(parent) = out.parent() {
                create_dir(parent)?;
            }
            let mut file = std::fs::File::create(&out).map_err(|e| TeamError::file(&out, e))?;
            std::io::copy(&mut entry, &mut file)
                .map_err(|e| TeamError::file(&self.path, format!("{name} : {e}")))?;
        }
        Ok(())
    }
}

fn read_entry(
    zip: &mut ZipArchive<std::io::BufReader<std::fs::File>>,
    name: &str,
) -> Result<Vec<u8>, String> {
    let entry = zip.by_name(name).map_err(|e| format!("{name} : {e}"))?;
    let mut out = Vec::new();
    // 64 Mio : bien plus que mille comptes et projets.
    entry
        .take(64 << 20)
        .read_to_end(&mut out)
        .map_err(|e| format!("{name} : {e}"))?;
    Ok(out)
}

/// Met en place une restauration complète préparée ; peut être relancée après une coupure.
fn swap(root: &Path) -> Res<()> {
    let work = root.join(WORK_DIR);
    let fresh = work.join(PROJECTS_DIR);
    if fresh.exists() {
        let live = root.join(PROJECTS_DIR);
        clear(&live)?;
        rename(&fresh, &live)?;
    }
    for file in TLS_FILES {
        let from = work.join(TLS_DIR).join(file);
        if from.exists() {
            create_dir(&root.join(TLS_DIR))?;
            let bytes = std::fs::read(&from).map_err(|e| TeamError::file(&from, e))?;
            write_private(&root.join(TLS_DIR).join(file), &bytes)?;
        }
    }
    // Le journal en place raconte aussi ce qui a suivi la sauvegarde : il reste.
    let journal = root.join(JOURNAL_FILE);
    if work.join(JOURNAL_FILE).exists() && !journal.exists() {
        rename(&work.join(JOURNAL_FILE), &journal)?;
    }
    for file in [SESSIONS_FILE, SETUP_FILE] {
        let _ = std::fs::remove_file(root.join(file));
    }
    let data: Option<TeamData> = read_json(&work.join(DATA_FILE))?;
    if let Some(data) = data {
        write_json(&root.join(DATA_FILE), &data)?;
    }
    let ready = work.join(READY);
    std::fs::remove_file(&ready).map_err(|e| TeamError::file(&ready, e))?;
    clear(&work)
}

/// Au démarrage : termine une restauration prête, annule une restauration inachevée.
pub(crate) fn finish_interrupted(root: &Path) -> Res<()> {
    let work = root.join(WORK_DIR);
    if !work.exists() {
        return Ok(());
    }
    if work.join(READY).exists() {
        return swap(root);
    }
    for old in std::fs::read_dir(work.join("ancien"))
        .into_iter()
        .flatten()
        .flatten()
    {
        let live = root.join(PROJECTS_DIR).join(old.file_name());
        if !live.exists() {
            rename(&old.path(), &live)?;
        }
    }
    clear(&work)
}

fn clear(dir: &Path) -> Res<()> {
    match std::fs::remove_dir_all(dir) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(TeamError::file(dir, e)),
        _ => Ok(()),
    }
}

fn create_dir(dir: &Path) -> Res<()> {
    std::fs::create_dir_all(dir).map_err(|e| TeamError::file(dir, e))
}

fn rename(from: &Path, to: &Path) -> Res<()> {
    std::fs::rename(from, to).map_err(|e| TeamError::file(from, e))
}
