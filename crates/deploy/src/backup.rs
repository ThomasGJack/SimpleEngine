//! Sauvegardes (phase 40) : archive zip du dossier `--save-dir` (+ dump PostgreSQL si
//! `pg_dump` est présent), gardée en local et envoyée vers un stockage S3, avec rétention
//! des N dernières.
//!
//! Contenu de l'archive `backup-AAAAMMJJ-HHMMSS.zip` :
//!
//! ```text
//! backup.json     métadonnées (version, serveur, date, fichiers, base)
//! save/…          copie du dossier de sauvegarde du monde (world.sescene…)
//! database.sql    dump PostgreSQL (si une base est configurée et pg_dump trouvé)
//! ```

use std::io::Write;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::json;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use crate::DeployError;
use crate::clock::{Civil, now_unix};
use crate::s3::S3Client;

/// Version du fichier `backup.json`.
pub const BACKUP_FORMAT_VERSION: u32 = 1;
/// Nombre d'archives gardées par défaut.
pub const DEFAULT_KEEP: usize = 10;

/// Paramètres d'une sauvegarde.
#[derive(Debug, Clone)]
pub struct BackupOptions {
    /// Dossier sauvegardé (`--save-dir` du serveur).
    pub save_dir: PathBuf,
    /// Dossier des archives locales.
    pub local_dir: PathBuf,
    /// Nom du serveur (sert de sous-dossier dans le bucket).
    pub server_name: String,
    /// URL PostgreSQL à exporter avec `pg_dump` (facultatif).
    pub database_url: Option<String>,
    /// Archives gardées (en local et dans le bucket), au moins 1.
    pub keep: usize,
}

impl BackupOptions {
    /// Options par défaut : archives dans `<save_dir>/../backups`, 10 gardées.
    #[must_use]
    pub fn new(save_dir: impl Into<PathBuf>, server_name: &str) -> Self {
        let save_dir = save_dir.into();
        let local_dir = save_dir
            .parent()
            .map_or_else(|| PathBuf::from("backups"), |p| p.join("backups"));
        Self {
            save_dir,
            local_dir,
            server_name: server_name.to_owned(),
            database_url: None,
            keep: DEFAULT_KEEP,
        }
    }

    /// Préfixe des clés dans le bucket : `<SE_S3_PREFIX><serveur>/`.
    #[must_use]
    pub fn remote_prefix(&self, s3: &S3Client) -> String {
        format!("{}{}/", s3.config().prefix, slug(&self.server_name))
    }
}

/// Nom de serveur réduit à `[a-z0-9-]`.
#[must_use]
pub fn slug(name: &str) -> String {
    let s: String = name
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let s = s.trim_matches('-').to_owned();
    if s.is_empty() {
        "serveur".to_owned()
    } else {
        s
    }
}

/// Export de la base.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case", tag = "state", content = "detail")]
pub enum DatabaseDump {
    /// Aucune base configurée.
    NotConfigured,
    /// Dump inclus (`database.sql`, octets).
    Included(u64),
    /// Base configurée mais dump impossible (raison).
    Skipped(String),
}

/// Résultat d'une sauvegarde.
#[derive(Debug, Clone, Serialize)]
pub struct BackupReport {
    /// Nom de l'archive (`backup-AAAAMMJJ-HHMMSS.zip`).
    pub name: String,
    /// Chemin local.
    pub archive: PathBuf,
    /// Taille.
    pub bytes: u64,
    /// Fichiers du monde inclus.
    pub files: usize,
    /// État du dump PostgreSQL.
    pub database: DatabaseDump,
    /// Clé S3 si l'archive a été envoyée.
    pub uploaded_key: Option<String>,
    /// Archives supprimées par la rétention (locales et distantes).
    pub pruned: Vec<String>,
}

impl BackupReport {
    /// Résumé d'une ligne.
    #[must_use]
    pub fn summary(&self) -> String {
        let place = self.uploaded_key.as_ref().map_or_else(
            || "en local seulement (SE_S3_* non défini)".to_owned(),
            |k| format!("envoyée sur S3 « {k} »"),
        );
        let db = match &self.database {
            DatabaseDump::NotConfigured => String::new(),
            DatabaseDump::Included(b) => format!(", base incluse ({b} o)"),
            DatabaseDump::Skipped(r) => format!(", base NON incluse ({r})"),
        };
        format!(
            "sauvegarde {} : {} fichier(s), {} o, {place}{db}{}",
            self.name,
            self.files,
            self.bytes,
            if self.pruned.is_empty() {
                String::new()
            } else {
                format!(", {} ancienne(s) supprimée(s)", self.pruned.len())
            }
        )
    }
}

/// Archive listée.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BackupEntry {
    /// Nom de l'archive.
    pub name: String,
    /// Taille.
    pub bytes: u64,
    /// `"local"` ou `"s3"`.
    pub location: &'static str,
    /// Chemin local ou clé S3.
    pub path: String,
}

fn collect_files(dir: &Path, skip: &Path, out: &mut Vec<PathBuf>) -> Result<(), DeployError> {
    let entries = std::fs::read_dir(dir).map_err(|e| DeployError::io(dir, &e))?;
    for entry in entries {
        let entry = entry.map_err(|e| DeployError::io(dir, &e))?;
        let path = entry.path();
        if path == skip {
            continue;
        }
        let kind = entry.file_type().map_err(|e| DeployError::io(&path, &e))?;
        if kind.is_dir() {
            collect_files(&path, skip, out)?;
        } else if kind.is_file() {
            out.push(path);
        }
    }
    Ok(())
}

/// Lance `pg_dump` ; `Ok(None)` si l'outil est absent.
fn pg_dump(url: &str) -> Result<Option<Vec<u8>>, String> {
    let output = match std::process::Command::new("pg_dump")
        .args(["--no-owner", "--no-privileges", "--dbname", url])
        .output()
    {
        Ok(o) => o,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("pg_dump impossible à lancer : {e}")),
    };
    if output.status.success() {
        Ok(Some(output.stdout))
    } else {
        Err(format!(
            "pg_dump a échoué ({}) : {}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }
}

/// Écrit l'archive : fichiers de `save_dir` sous `save/`, plus les fichiers `extra`.
/// Renvoie le nombre de fichiers du monde.
///
/// # Errors
/// [`DeployError::Io`] si un fichier est illisible ou l'archive impossible à écrire.
pub fn create_archive(
    save_dir: &Path,
    skip: &Path,
    extra: &[(&str, &[u8])],
    out: &Path,
) -> Result<usize, DeployError> {
    let mut files = Vec::new();
    if save_dir.is_dir() {
        collect_files(save_dir, skip, &mut files)?;
    }
    files.sort();
    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent).map_err(|e| DeployError::io(parent, &e))?;
    }
    let tmp = out.with_extension("zip.tmp");
    let file = std::fs::File::create(&tmp).map_err(|e| DeployError::io(&tmp, &e))?;
    let mut zip = ZipWriter::new(std::io::BufWriter::new(file));
    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .unix_permissions(0o600);
    let zerr = |e: zip::result::ZipError| DeployError::io(&tmp, &e);
    for (name, data) in extra {
        zip.start_file(*name, options).map_err(zerr)?;
        zip.write_all(data).map_err(|e| DeployError::io(&tmp, &e))?;
    }
    for path in &files {
        let rel = path.strip_prefix(save_dir).unwrap_or(path);
        let name = format!(
            "save/{}",
            rel.components()
                .map(|c| c.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/")
        );
        let data = std::fs::read(path).map_err(|e| DeployError::io(path, &e))?;
        zip.start_file(name, options).map_err(zerr)?;
        zip.write_all(&data)
            .map_err(|e| DeployError::io(&tmp, &e))?;
    }
    let mut writer = zip.finish().map_err(zerr)?;
    writer.flush().map_err(|e| DeployError::io(&tmp, &e))?;
    drop(writer);
    std::fs::rename(&tmp, out).map_err(|e| DeployError::io(out, &e))?;
    Ok(files.len())
}

fn is_backup_name(name: &str) -> bool {
    name.starts_with("backup-") && name.ends_with(".zip")
}

/// Archives locales, de la plus ancienne à la plus récente.
fn local_backups(dir: &Path) -> Vec<BackupEntry> {
    let mut out: Vec<BackupEntry> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .filter_map(|e| {
                    let name = e.file_name().to_string_lossy().into_owned();
                    is_backup_name(&name).then(|| BackupEntry {
                        bytes: e.metadata().map_or(0, |m| m.len()),
                        location: "local",
                        path: e.path().display().to_string(),
                        name,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// Sauvegarde complète : archive, envoi S3 (si `s3`), rétention.
///
/// # Errors
/// Archive impossible, envoi refusé. La rétention ne fait pas échouer la sauvegarde.
pub fn run_backup(
    options: &BackupOptions,
    s3: Option<&S3Client>,
) -> Result<BackupReport, DeployError> {
    run_backup_at(options, s3, now_unix())
}

/// [`run_backup`] avec un instant donné (noms d'archives déterministes dans les tests).
///
/// # Errors
/// Voir [`run_backup`].
pub fn run_backup_at(
    options: &BackupOptions,
    s3: Option<&S3Client>,
    now: i64,
) -> Result<BackupReport, DeployError> {
    let civil = Civil::from_unix(now);
    let name = format!("backup-{}.zip", civil.stamp());
    let archive = options.local_dir.join(&name);
    let (database, dump) = match &options.database_url {
        None => (DatabaseDump::NotConfigured, None),
        Some(url) => match pg_dump(url) {
            Ok(Some(data)) => (DatabaseDump::Included(data.len() as u64), Some(data)),
            Ok(None) => (
                DatabaseDump::Skipped(
                    "pg_dump introuvable dans le PATH (installer postgresql-client)".to_owned(),
                ),
                None,
            ),
            Err(e) => (DatabaseDump::Skipped(e), None),
        },
    };
    let meta = json!({
        "version": BACKUP_FORMAT_VERSION,
        "server": options.server_name,
        "created_unix": now,
        "created": civil.amz_date(),
        "save_dir": options.save_dir.display().to_string(),
        "database": database,
    });
    let meta = serde_json::to_vec_pretty(&meta).unwrap_or_default();
    let mut extra: Vec<(&str, &[u8])> = vec![("backup.json", &meta)];
    if let Some(d) = &dump {
        extra.push(("database.sql", d));
    }
    let files = create_archive(&options.save_dir, &options.local_dir, &extra, &archive)?;
    let bytes = std::fs::metadata(&archive).map_or(0, |m| m.len());
    let keep = options.keep.max(1);
    let mut pruned = Vec::new();
    let mut uploaded_key = None;
    if let Some(s3) = s3 {
        let data = std::fs::read(&archive).map_err(|e| DeployError::io(&archive, &e))?;
        let prefix = options.remote_prefix(s3);
        let key = format!("{prefix}{name}");
        s3.put_object(&key, &data)?;
        uploaded_key = Some(key);
        if let Ok(list) = s3.list_objects(&prefix) {
            let remote: Vec<_> = list
                .into_iter()
                .filter(|o| is_backup_name(o.key.rsplit('/').next().unwrap_or_default()))
                .collect();
            let excess = remote.len().saturating_sub(keep);
            for o in remote.into_iter().take(excess) {
                if s3.delete_object(&o.key).is_ok() {
                    pruned.push(o.key);
                }
            }
        }
    }
    let local = local_backups(&options.local_dir);
    let excess = local.len().saturating_sub(keep);
    for e in local.into_iter().take(excess) {
        if std::fs::remove_file(&e.path).is_ok() {
            pruned.push(e.path);
        }
    }
    Ok(BackupReport {
        name,
        archive,
        bytes,
        files,
        database,
        uploaded_key,
        pruned,
    })
}

/// Archives existantes (locales puis S3), de la plus ancienne à la plus récente.
///
/// # Errors
/// [`DeployError::S3`] si la liste distante est refusée.
pub fn list_backups(
    options: &BackupOptions,
    s3: Option<&S3Client>,
) -> Result<Vec<BackupEntry>, DeployError> {
    let mut all = local_backups(&options.local_dir);
    if let Some(s3) = s3 {
        for o in s3.list_objects(&options.remote_prefix(s3))? {
            let name = o.key.rsplit('/').next().unwrap_or_default().to_owned();
            if is_backup_name(&name) {
                all.push(BackupEntry {
                    name,
                    bytes: o.size,
                    location: "s3",
                    path: o.key,
                });
            }
        }
    }
    Ok(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_backup_and_retention() {
        let root = std::env::temp_dir().join(format!("se_deploy_backup_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let save = root.join("save");
        std::fs::create_dir_all(save.join("sub")).unwrap();
        std::fs::write(save.join("world.sescene"), "{\"version\":1}").unwrap();
        std::fs::write(save.join("sub/x.txt"), "x").unwrap();
        let mut opts = BackupOptions::new(&save, "Arène Démo !");
        opts.keep = 2;
        assert_eq!(slug(&opts.server_name), "ar-ne-d-mo");
        let mut last = None;
        for i in 0..3 {
            let r = run_backup_at(&opts, None, 1_797_638_400 + i).unwrap();
            assert_eq!(r.files, 2);
            assert!(
                r.summary().contains("en local seulement"),
                "{}",
                r.summary()
            );
            last = Some(r);
        }
        let list = list_backups(&opts, None).unwrap();
        assert_eq!(list.len(), 2, "{list:?}");
        assert_eq!(list[1].name, "backup-20261219-000002.zip");
        let r = last.unwrap();
        assert_eq!(r.pruned.len(), 1);
        // Contenu de l'archive.
        let mut zip = zip::ZipArchive::new(std::fs::File::open(&r.archive).unwrap()).unwrap();
        let mut names: Vec<String> = (0..zip.len())
            .map(|i| zip.by_index(i).unwrap().name().unwrap().to_string())
            .collect();
        names.sort();
        assert_eq!(
            names,
            ["backup.json", "save/sub/x.txt", "save/world.sescene"]
        );
        // Base demandée sans pg_dump joignable : la sauvegarde réussit quand même.
        opts.database_url = Some("postgres://127.0.0.1:1/absente".into());
        let r = run_backup_at(&opts, None, 1_797_638_500).unwrap();
        assert!(
            matches!(r.database, DatabaseDump::Skipped(_)),
            "{:?}",
            r.database
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
