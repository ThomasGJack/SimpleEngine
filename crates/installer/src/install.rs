//! Installation, vérification, réparation et désinstallation des fichiers.
//!
//! Tout se passe dans le dossier de l'utilisateur, sans droits administrateur.
//! Une version s'extrait d'abord dans `versions/<v>.partial` en vérifiant le SHA-256
//! de chaque fichier pendant l'écriture, puis le dossier est renommé : une installation
//! coupée en plein milieu ne laisse jamais une version à moitié copiée.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use sha2::{Digest, Sha256};

use crate::error::{Result, SetupError};
use crate::payload::{FileEntry, MANIFEST_NAME, Payload, PayloadManifest};
use crate::state::{InstallState, InstalledVersion, META_DIR, VERSIONS_DIR, now_secs};

/// Événement de progression envoyé à l'interface.
#[derive(Debug, Clone, PartialEq)]
pub enum Progress {
    /// Début de l'installation : octets à écrire, composants dans l'ordre.
    Start {
        total_bytes: u64,
        components: Vec<String>,
        /// Octets de chaque composant, dans le même ordre.
        sizes: Vec<u64>,
    },
    /// Un composant commence.
    Component { id: String },
    /// Octets écrits pour un fichier (cumul global).
    Bytes {
        path: String,
        component: String,
        done_bytes: u64,
        file_done: u64,
        file_size: u64,
    },
    /// Un fichier a été écrit et son SHA-256 est bon.
    Verified { path: String },
    /// Un composant est terminé.
    ComponentDone { id: String },
}

/// Ce qu'on installe.
#[derive(Debug, Clone)]
pub struct InstallRequest {
    pub root: PathBuf,
    /// Composants voulus (les obligatoires sont ajoutés d'office).
    pub components: Vec<String>,
    /// Devient la version courante (faux pour « installer à côté »).
    pub make_current: bool,
}

/// Résultat d'une installation.
#[derive(Debug, Clone, PartialEq)]
pub struct InstallReport {
    pub version: String,
    pub dir: PathBuf,
    pub files: usize,
    pub bytes: u64,
    pub state: InstallState,
}

/// Empreinte SHA-256 hexadécimale d'un flux.
pub fn sha256_reader(mut r: impl Read) -> std::io::Result<String> {
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = r.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(hex(&h.finalize()))
}

/// Encode en hexadécimal minuscule.
pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Installe la version contenue dans `payload`.
pub fn install(
    payload: &mut Payload,
    req: &InstallRequest,
    progress: &mut dyn FnMut(Progress),
    cancel: &AtomicBool,
) -> Result<InstallReport> {
    let manifest = payload.manifest.clone();
    let components = manifest.resolve_components(&req.components)?;
    let files: Vec<FileEntry> = manifest
        .files
        .iter()
        .filter(|f| components.contains(&f.component))
        .cloned()
        .collect();
    let total: u64 = files.iter().map(|f| f.size).sum();
    progress(Progress::Start {
        total_bytes: total,
        components: components.clone(),
        sizes: components
            .iter()
            .map(|c| manifest.size_of(std::slice::from_ref(c)))
            .collect(),
    });

    let versions = req.root.join(VERSIONS_DIR);
    let final_dir = versions.join(&manifest.engine_version);
    let partial = versions.join(format!("{}.partial", manifest.engine_version));
    remove_dir_if_exists(&partial)?;
    std::fs::create_dir_all(&partial).map_err(|e| SetupError::io(&partial, e))?;

    let mut done = 0u64;
    let result = (|| -> Result<()> {
        for comp in &components {
            progress(Progress::Component { id: comp.clone() });
            for f in files.iter().filter(|f| &f.component == comp) {
                done = extract_one(payload, f, &partial, done, progress, cancel)?;
            }
            progress(Progress::ComponentDone { id: comp.clone() });
        }
        // Manifeste copié dans la version : sert à « Réparer » sans réseau.
        let meta = partial.join(META_DIR);
        std::fs::create_dir_all(&meta).map_err(|e| SetupError::io(&meta, e))?;
        let text = serde_json::to_string_pretty(&manifest).map_err(|e| SetupError::Json {
            context: MANIFEST_NAME.into(),
            source: e,
        })?;
        let mpath = meta.join(MANIFEST_NAME);
        std::fs::write(&mpath, text).map_err(|e| SetupError::io(&mpath, e))
    })();
    if let Err(e) = result {
        let _ = std::fs::remove_dir_all(&partial);
        return Err(e);
    }

    if let Err(e) = replace_dir(&partial, &final_dir) {
        let _ = std::fs::remove_dir_all(&partial);
        return Err(e);
    }

    let mut state = InstallState::load(&req.root)?.unwrap_or_default();
    state.upsert(InstalledVersion {
        version: manifest.engine_version.clone(),
        dir: format!("{VERSIONS_DIR}/{}", manifest.engine_version),
        components,
        size: total,
        installed_at: now_secs(),
        main_exe: manifest.main_exe.clone(),
    });
    if req.make_current || state.current_version().is_none() {
        state.current = Some(manifest.engine_version.clone());
    }
    state.save(&req.root)?;
    Ok(InstallReport {
        version: manifest.engine_version,
        dir: final_dir,
        files: files.len(),
        bytes: total,
        state,
    })
}

fn extract_one(
    payload: &mut Payload,
    f: &FileEntry,
    dir: &Path,
    mut done: u64,
    progress: &mut dyn FnMut(Progress),
    cancel: &AtomicBool,
) -> Result<u64> {
    let dest = dir.join(&f.path);
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|e| SetupError::io(parent, e))?;
    }
    let mut out = std::fs::File::create(&dest).map_err(|e| SetupError::io(&dest, e))?;
    let mut entry = payload.open_file(&f.path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    let mut file_done = 0u64;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(SetupError::Cancelled);
        }
        let n = entry.read(&mut buf).map_err(|e| SetupError::io(&dest, e))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        out.write_all(&buf[..n])
            .map_err(|e| SetupError::io(&dest, e))?;
        file_done += n as u64;
        done += n as u64;
        progress(Progress::Bytes {
            path: f.path.clone(),
            component: f.component.clone(),
            done_bytes: done,
            file_done,
            file_size: f.size,
        });
    }
    out.flush().map_err(|e| SetupError::io(&dest, e))?;
    let actual = hex(&hasher.finalize());
    if actual != f.sha256 || file_done != f.size {
        return Err(SetupError::Integrity {
            path: f.path.clone(),
            expected: f.sha256.clone(),
            actual,
        });
    }
    #[cfg(unix)]
    if f.path.starts_with("bin/") {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&dest, std::fs::Permissions::from_mode(0o755));
    }
    progress(Progress::Verified {
        path: f.path.clone(),
    });
    Ok(done)
}

fn remove_dir_if_exists(dir: &Path) -> Result<()> {
    match std::fs::remove_dir_all(dir) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(SetupError::io(dir, e)),
    }
}

/// Nom provisoire d'un dossier qu'on retire.
fn retired(dir: &Path) -> PathBuf {
    let mut name = dir.file_name().unwrap_or_default().to_owned();
    name.push(".ancien");
    dir.with_file_name(name)
}

/// Écarte `dir` d'un seul renommage : sous Windows, il échoue sans rien toucher si un programme
/// du dossier tourne, alors qu'une suppression s'arrête au milieu et laisse une version cassée.
/// Rend le nouveau nom, ou `None` si `dir` n'existe pas.
fn retire_dir(dir: &Path) -> Result<Option<PathBuf>> {
    let old = retired(dir);
    remove_dir_if_exists(&old)?;
    match std::fs::rename(dir, &old) {
        Ok(()) => Ok(Some(old)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        // 32 : « utilisé par un autre processus ».
        Err(e)
            if cfg!(windows)
                && (e.kind() == std::io::ErrorKind::PermissionDenied
                    || e.raw_os_error() == Some(32)) =>
        {
            Err(SetupError::InUse { path: dir.into() })
        }
        Err(e) => Err(SetupError::io(dir, e)),
    }
}

/// Supprime `dir` en entier, ou n'y touche pas s'il est utilisé.
fn remove_unused_dir(dir: &Path) -> Result<()> {
    match retire_dir(dir)? {
        Some(old) => remove_dir_if_exists(&old),
        None => Ok(()),
    }
}

/// Met `new` à la place de `dir`. En cas d'échec, l'ancien contenu de `dir` reste en place.
fn replace_dir(new: &Path, dir: &Path) -> Result<()> {
    let old = retire_dir(dir)?;
    if let Err(e) = std::fs::rename(new, dir) {
        if let Some(old) = &old {
            let _ = std::fs::rename(old, dir);
        }
        return Err(SetupError::io(dir, e));
    }
    if let Some(old) = old {
        // Un reste éventuel part à la prochaine installation.
        let _ = std::fs::remove_dir_all(old);
    }
    Ok(())
}

/// Supprime toutes les versions installées, ou aucune si SimpleEngine est ouvert.
pub fn remove_all_versions(root: &Path) -> Result<()> {
    remove_unused_dir(&root.join(VERSIONS_DIR))
}

/// Manifeste copié dans une version installée.
pub fn installed_manifest(root: &Path, v: &InstalledVersion) -> Result<PayloadManifest> {
    let path = root.join(&v.dir).join(META_DIR).join(MANIFEST_NAME);
    let text = std::fs::read_to_string(&path).map_err(|e| SetupError::io(&path, e))?;
    serde_json::from_str(&text).map_err(|e| SetupError::Json {
        context: path.display().to_string(),
        source: e,
    })
}

/// Vérifie une version installée : renvoie les fichiers manquants ou modifiés.
pub fn verify(root: &Path, version: &str) -> Result<Vec<String>> {
    let state = InstallState::load(root)?.unwrap_or_default();
    let v = state.find(version)?;
    let manifest = installed_manifest(root, v)?;
    let dir = root.join(&v.dir);
    let mut bad = Vec::new();
    for f in manifest
        .files
        .iter()
        .filter(|f| v.components.contains(&f.component))
    {
        let ok = std::fs::File::open(dir.join(&f.path))
            .and_then(sha256_reader)
            .map(|h| h == f.sha256)
            .unwrap_or(false);
        if !ok {
            bad.push(f.path.clone());
        }
    }
    Ok(bad)
}

/// Répare une version : réécrit depuis `payload` les fichiers abîmés. Renvoie leur liste.
pub fn repair(root: &Path, version: &str, payload: &mut Payload) -> Result<Vec<String>> {
    if payload.manifest.engine_version != version {
        return Err(SetupError::BadPayload(format!(
            "la charge utile contient la version {}, pas {version}",
            payload.manifest.engine_version
        )));
    }
    let bad = verify(root, version)?;
    let state = InstallState::load(root)?.unwrap_or_default();
    let dir = root.join(&state.find(version)?.dir);
    let never = AtomicBool::new(false);
    for path in &bad {
        let entry = payload
            .manifest
            .files
            .iter()
            .find(|f| &f.path == path)
            .cloned()
            .ok_or_else(|| SetupError::BadPayload(format!("{path} absent de la charge utile")))?;
        extract_one(payload, &entry, &dir, 0, &mut |_| {}, &never)?;
    }
    Ok(bad)
}

/// Retire une version (ses fichiers et son entrée dans `install.json`).
/// Si c'était la version courante, la plus récente restante le devient.
pub fn remove_version(root: &Path, version: &str) -> Result<InstallState> {
    let mut state = InstallState::load(root)?.unwrap_or_default();
    let dir = root.join(&state.find(version)?.dir);
    remove_unused_dir(&dir)?;
    state.versions.retain(|v| v.version != version);
    if state.current.as_deref() == Some(version) {
        state.current = state.versions.first().map(|v| v.version.clone());
    }
    state.save(root)?;
    Ok(state)
}

/// Supprime tous les fichiers installés par SimpleEngine Setup dans `root`
/// (versions, état, hub). Les projets de l'utilisateur ne sont jamais dans ce dossier.
/// Le binaire en cours d'exécution est ignoré s'il ne peut pas être supprimé (Windows) :
/// voir [`crate::system::schedule_self_delete`].
pub fn remove_all_files(root: &Path) -> Result<()> {
    remove_all_versions(root)?;
    for p in [
        crate::state::STATE_FILE,
        crate::setup_exe_name(),
        crate::system::ICON_FILE,
    ]
    .map(|n| root.join(n))
    .into_iter()
    .chain([se_starter::replaced_program(
        &root.join(crate::setup_exe_name()),
    )]) {
        match std::fs::remove_file(&p) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) if cfg!(windows) => {}
            Err(e) => return Err(SetupError::io(p, e)),
        }
    }
    // Le dossier racine n'est retiré que s'il est vide.
    let _ = std::fs::remove_dir(root);
    Ok(())
}
