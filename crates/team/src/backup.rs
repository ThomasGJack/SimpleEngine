//! Sauvegardes : une par jour, une avant chaque mise à jour, suppression ou restauration.
//!
//! Une archive contient `equipe.json`, le journal, le certificat du serveur (les éditeurs le
//! reconnaissent donc après une réinstallation) et les fichiers des projets sous `save/`.
//! La restauration prépare tout dans un dossier à part, puis échange : coupée au milieu, elle
//! est terminée ou annulée au démarrage suivant.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::PoisonError;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use zip::ZipArchive;

use crate::TeamError;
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
        archive.extract(&work, "", |_| true)?;
        write_json(&work.join(DATA_FILE), &data)?;
        if !self.needs_setup() {
            self.write_backup("restauration")?;
        }
        write_private(&work.join(READY), b"")?;
        let mut inner = self.lock();
        swap(&self.root)?;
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
        archive.extract(&work, &prefix, |n| n.starts_with("save/"))?;
        let fresh = work.join(PROJECTS_DIR).join(id);
        create_dir(&fresh)?;
        self.write_backup("restauration")?;

        let live = project_dir(&self.root, id);
        let old = work.join("ancien").join(id);
        create_dir(&work.join("ancien"))?;
        create_dir(&self.root.join(PROJECTS_DIR))?;
        if live.exists() {
            rename(&live, &old)?;
        }
        rename(&fresh, &live)?;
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
        clear(&work)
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
        s3.put_object(&key, &bytes).map_err(net)?;
        Ok(true)
    }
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
    fn extract(&mut self, work: &Path, prefix: &str, keep: impl Fn(&str) -> bool) -> Res<()> {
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
