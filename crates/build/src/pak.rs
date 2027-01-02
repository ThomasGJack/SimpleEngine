//! Archive `.sepak` (zip) : le projet et tous ses assets dans un seul fichier.
//!
//! Contenu : `project.seproj` (avec `assets = "assets"`) puis `assets/…`. L'écriture est
//! déterministe (ordre trié, dates fixes) : deux builds identiques donnent le même fichier.
//! Au lancement, le runtime « monte » l'archive : il l'extrait une fois dans un cache
//! utilisateur nommé d'après son empreinte, puis réutilise ce cache tant que l'archive ne
//! change pas.

use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, DateTime, ZipArchive, ZipWriter};

use crate::BuildError;
use crate::project::ProjectFile;

/// Extension des archives.
pub const PAK_EXTENSION: &str = "sepak";
/// Nom du fichier projet à la racine de l'archive.
pub const PAK_PROJECT_FILE: &str = "project.seproj";
/// Dossier des assets dans l'archive.
pub const PAK_ASSETS_DIR: &str = "assets";
/// Fils d'extraction au plus (au-delà, le disque limite).
const MAX_EXTRACT_THREADS: usize = 8;
/// Fichier témoin d'une extraction complète.
const MOUNT_MARKER: &str = ".sepak-ok";
/// Dernière archive montée, telle que [`glance`] la voit, et son empreinte.
const SEEN_FILE: &str = "archive.txt";
/// Fin d'archive relue à chaque lancement : plusieurs milliers de fichiers y tiennent.
const GLANCE_BYTES: u64 = 1 << 20;

/// Bilan de l'écriture d'une archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PakReport {
    /// Fichiers d'assets inclus (chemins relatifs au dossier des assets, triés).
    pub files: Vec<String>,
    /// Taille totale des assets non compressés, en octets.
    pub raw_bytes: u64,
    /// Taille de l'archive, en octets.
    pub pak_bytes: u64,
    /// Empreinte FNV-1a 64 bits de l'archive (hexadécimal).
    pub hash: String,
}

/// Archive montée (extraite dans le cache).
#[derive(Debug, Clone)]
pub struct MountedPak {
    /// Dossier d'extraction.
    pub root: PathBuf,
    /// Projet lu dans l'archive.
    pub project: ProjectFile,
    /// Empreinte de l'archive.
    pub hash: String,
    /// `true` si le cache existait déjà (aucune extraction).
    pub reused: bool,
}

impl MountedPak {
    /// Dossier des assets extraits.
    #[must_use]
    pub fn assets_dir(&self) -> PathBuf {
        self.root.join(PAK_ASSETS_DIR)
    }

    /// Chemin de la scène de départ.
    #[must_use]
    pub fn start_scene(&self) -> PathBuf {
        self.assets_dir().join(&self.project.start_scene)
    }
}

/// Liste triée des fichiers de `dir` (chemins relatifs avec `/`), sans fichiers ni dossiers
/// cachés (`.git`, `.simpleengine`…) ni fiches `.semeta`.
///
/// # Errors
/// Dossier illisible.
pub fn list_files(dir: &Path) -> Result<Vec<String>, BuildError> {
    fn walk(base: &Path, dir: &Path, out: &mut Vec<String>) -> Result<(), BuildError> {
        let entries = std::fs::read_dir(dir).map_err(|e| BuildError::io(dir, &e))?;
        for entry in entries {
            let entry = entry.map_err(|e| BuildError::io(dir, &e))?;
            let name = entry.file_name();
            let name = name.to_string_lossy();
            // Les fiches d'asset (phase 133) restent chez le créateur du jeu.
            if name.starts_with('.') || name.ends_with(".semeta") {
                continue;
            }
            let path = entry.path();
            let kind = entry.file_type().map_err(|e| BuildError::io(&path, &e))?;
            if kind.is_dir() {
                walk(base, &path, out)?;
            } else if kind.is_file()
                && let Ok(rel) = path.strip_prefix(base)
            {
                let parts: Vec<String> = rel
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy().into_owned())
                    .collect();
                out.push(parts.join("/"));
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out)?;
    out.sort();
    Ok(out)
}

/// Fichiers déjà compressés : stockés tels quels (plus rapide à extraire, aussi petit).
fn is_precompressed(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    [".png", ".ogg", ".glb", ".jpg", ".jpeg", ".zip", ".ktx2"]
        .iter()
        .any(|ext| lower.ends_with(ext))
}

/// Compression des fichiers texte de l'archive.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PakCompression {
    /// zstd niveau 19 (phase 60, défaut) : nettement plus petit que deflate sur les JSON.
    #[default]
    Zstd,
    /// deflate (format de la phase 16, lisible par tout outil zip).
    Deflate,
    /// zstd, modèles 3D compris : le plus petit, pour un jeu téléchargé à chaque première partie
    /// (phase 214). Ailleurs ils sont stockés tels quels, plus rapides à lire.
    Smallest,
}

/// Niveau zstd des entrées de l'archive.
const PAK_ZSTD_LEVEL: i64 = 19;

/// Écrit l'archive `out` pour le projet `project` dont les assets sont dans `assets_dir`
/// (fichiers texte compressés en zstd).
///
/// # Errors
/// Scène de départ absente, fichier illisible, écriture impossible.
pub fn write_pak(
    project: &ProjectFile,
    assets_dir: &Path,
    out: &Path,
) -> Result<PakReport, BuildError> {
    write_pak_with(project, assets_dir, out, PakCompression::Zstd)
}

/// Comme [`write_pak`], avec la compression choisie.
///
/// # Errors
/// Scène de départ absente, fichier illisible, écriture impossible.
pub fn write_pak_with(
    project: &ProjectFile,
    assets_dir: &Path,
    out: &Path,
    compression: PakCompression,
) -> Result<PakReport, BuildError> {
    if !assets_dir.is_dir() {
        return Err(BuildError::Missing {
            what: "dossier des assets".to_owned(),
            path: assets_dir.display().to_string(),
            hint: "vérifier « assets » dans le .seproj (chemin relatif au .seproj)".to_owned(),
        });
    }
    let files = list_files(assets_dir)?;
    if !files.contains(&project.start_scene) {
        let scenes: Vec<&str> = files
            .iter()
            .filter(|f| f.ends_with(".sescene"))
            .map(String::as_str)
            .collect();
        return Err(BuildError::Missing {
            what: "scène de départ".to_owned(),
            path: project.start_scene.clone(),
            hint: format!("scènes disponibles : {}", list_or_none(&scenes)),
        });
    }
    let mut packed = project.clone();
    PAK_ASSETS_DIR.clone_into(&mut packed.assets);

    let file = File::create(out).map_err(|e| BuildError::io(out, &e))?;
    let mut zip = ZipWriter::new(BufWriter::new(file));
    let base = SimpleFileOptions::default()
        .last_modified_time(DateTime::default())
        .unix_permissions(0o644);
    let deflated = match compression {
        PakCompression::Zstd | PakCompression::Smallest => base
            .compression_method(CompressionMethod::Zstd)
            .compression_level(Some(PAK_ZSTD_LEVEL)),
        PakCompression::Deflate => base.compression_method(CompressionMethod::Deflated),
    };
    let stored = base.compression_method(CompressionMethod::Stored);
    let zip_err = |e: zip::result::ZipError| BuildError::Pak {
        path: out.display().to_string(),
        reason: e.to_string(),
    };

    zip.start_file(PAK_PROJECT_FILE, deflated)
        .map_err(zip_err)?;
    zip.write_all(packed.to_toml()?.as_bytes())
        .map_err(|e| BuildError::io(out, &e))?;
    let mut raw_bytes = 0;
    if !files.iter().any(|f| f == se_core::ASSET_INDEX_FILE)
        && let Some(index) = link_index(assets_dir, &files)?
    {
        let name = format!("{PAK_ASSETS_DIR}/{}", se_core::ASSET_INDEX_FILE);
        zip.start_file(name, deflated).map_err(zip_err)?;
        zip.write_all(index.as_bytes())
            .map_err(|e| BuildError::io(out, &e))?;
    }
    for name in &files {
        let path = assets_dir.join(name);
        let data = std::fs::read(&path).map_err(|e| BuildError::io(&path, &e))?;
        raw_bytes += data.len() as u64;
        let model = compression == PakCompression::Smallest && name.ends_with(".glb");
        let options = if (is_precompressed(name) && !model) || data.len() < 64 {
            stored
        } else {
            deflated
        };
        zip.start_file(format!("{PAK_ASSETS_DIR}/{name}"), options)
            .map_err(zip_err)?;
        zip.write_all(&data)
            .map_err(|e| BuildError::io(&path, &e))?;
    }
    let mut writer = zip.finish().map_err(zip_err)?;
    writer.flush().map_err(|e| BuildError::io(out, &e))?;
    drop(writer);

    let hash = hash_file(out)?;
    let pak_bytes = std::fs::metadata(out)
        .map_err(|e| BuildError::io(out, &e))?
        .len();
    Ok(PakReport {
        files,
        raw_bytes,
        pak_bytes,
        hash,
    })
}

/// Index des liens (phase 133) d'un dossier archivé sans passer par le pipeline.
fn link_index(assets_dir: &Path, files: &[String]) -> Result<Option<String>, BuildError> {
    let fail = |reason: String| BuildError::Pak {
        path: assets_dir.display().to_string(),
        reason,
    };
    let index = se_core::AssetIndex::load(assets_dir).map_err(fail)?;
    se_assetpipe::ids::runtime_index(&index, &files.iter().cloned().collect())
        .map_err(|e| fail(e.to_string()))
}

fn list_or_none(items: &[&str]) -> String {
    if items.is_empty() {
        "aucune".to_owned()
    } else {
        items.join(", ")
    }
}

/// Empreinte FNV-1a 64 bits d'un fichier, en hexadécimal (stable d'une version à l'autre).
///
/// # Errors
/// Fichier illisible.
pub fn hash_file(path: &Path) -> Result<String, BuildError> {
    let mut reader = BufReader::new(File::open(path).map_err(|e| BuildError::io(path, &e))?);
    let mut hash = FNV_START;
    let mut buf = [0_u8; 64 * 1024];
    loop {
        let n = reader
            .read(&mut buf)
            .map_err(|e| BuildError::io(path, &e))?;
        if n == 0 {
            break;
        }
        hash = fnv(hash, &buf[..n]);
    }
    Ok(format!("{hash:016x}"))
}

const FNV_START: u64 = 0xcbf2_9ce4_8422_2325;

fn fnv(start: u64, bytes: &[u8]) -> u64 {
    bytes.iter().fold(start, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// Monte l'archive `pak` : l'extrait dans `cache_root/<empreinte>/` si besoin, puis lit son
/// projet. Les anciennes extractions du même dossier de cache sont supprimées.
///
/// # Errors
/// Archive illisible ou corrompue, projet invalide, cache non inscriptible.
pub fn mount_pak(pak: &Path, cache_root: &Path) -> Result<MountedPak, BuildError> {
    if !pak.is_file() {
        return Err(BuildError::Missing {
            what: "archive .sepak".to_owned(),
            path: pak.display().to_string(),
            hint: "relancer le build (sebuild) ou réinstaller le jeu".to_owned(),
        });
    }
    // L'archive d'un gros jeu prend plusieurs secondes à relire en entier : au lancement suivant,
    // ses derniers octets suffisent à la reconnaître.
    let note = cache_root.join(SEEN_FILE);
    let seen = glance(pak);
    if let Some(seen) = &seen
        && let Ok(known) = std::fs::read_to_string(&note)
        && let Some((known, hash)) = known.trim().rsplit_once(' ')
        && known == seen
        && let Some(mounted) = mounted_pak(hash, cache_root)?
    {
        return Ok(mounted);
    }
    let hash = hash_file(pak)?;
    let mounted = if let Some(mounted) = mounted_pak(&hash, cache_root)? {
        mounted
    } else {
        extract(pak, cache_root, &cache_root.join(&hash))?;
        open_mount(hash, cache_root, false)?
    };
    if let Some(seen) = seen {
        // Sans cette note, le prochain lancement relit l'archive.
        let _ = std::fs::write(&note, format!("{seen} {}", mounted.hash));
    }
    Ok(mounted)
}

/// De quoi reconnaître une archive sans la relire : sa taille, sa date et l'empreinte de sa fin, où
/// un zip range le nom, la taille et la somme de contrôle de chaque fichier.
fn glance(pak: &Path) -> Option<String> {
    let mut file = File::open(pak).ok()?;
    let about = file.metadata().ok()?;
    let date = about.modified().ok()?;
    let date = date.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos();
    let from = about.len().saturating_sub(GLANCE_BYTES);
    file.seek(SeekFrom::Start(from)).ok()?;
    let mut end = Vec::new();
    file.read_to_end(&mut end).ok()?;
    Some(format!(
        "{} {date} {:016x}",
        about.len(),
        fnv(FNV_START, &end)
    ))
}

/// Archive d'empreinte `hash` déjà extraite dans `cache_root` ; `None` sinon. Évite de recopier
/// l'archive d'une application Android à chaque lancement (phase 147).
///
/// # Errors
/// Projet extrait invalide.
pub fn mounted_pak(hash: &str, cache_root: &Path) -> Result<Option<MountedPak>, BuildError> {
    // L'empreinte vient d'un fichier : jamais un chemin.
    if hash.is_empty() || !hash.chars().all(|c| c.is_ascii_hexdigit()) {
        return Ok(None);
    }
    if !cache_root.join(hash).join(MOUNT_MARKER).is_file() {
        return Ok(None);
    }
    open_mount(hash.to_owned(), cache_root, true).map(Some)
}

fn open_mount(hash: String, cache_root: &Path, reused: bool) -> Result<MountedPak, BuildError> {
    let root = cache_root.join(&hash);
    purge_old_mounts(cache_root, &hash);
    let project_path = root.join(PAK_PROJECT_FILE);
    let project = ProjectFile::load(&project_path)?;
    Ok(MountedPak {
        root,
        project,
        hash,
        reused,
    })
}

fn extract(pak: &Path, cache_root: &Path, root: &Path) -> Result<(), BuildError> {
    let pak_err = |reason: String| BuildError::Pak {
        path: pak.display().to_string(),
        reason,
    };
    let tmp = cache_root.join(format!(".extract-{}", se_core::beside::process_number()));
    if tmp.exists() {
        std::fs::remove_dir_all(&tmp).map_err(|e| BuildError::io(&tmp, &e))?;
    }
    std::fs::create_dir_all(&tmp).map_err(|e| BuildError::io(&tmp, &e))?;
    let open = || -> Result<ZipArchive<BufReader<File>>, BuildError> {
        let file = File::open(pak).map_err(|e| BuildError::io(pak, &e))?;
        ZipArchive::new(BufReader::new(file)).map_err(|e| pak_err(e.to_string()))
    };
    // 1. Liste des fichiers et dossiers (chemins vérifiés), dossiers créés d'avance.
    let mut archive = open()?;
    let mut files: Vec<(usize, PathBuf, u64)> = Vec::new();
    for i in 0..archive.len() {
        let entry = archive
            .by_index_raw(i)
            .map_err(|e| pak_err(e.to_string()))?;
        // `enclosed_name` refuse les chemins absolus et les « .. » (zip slip).
        let Some(rel) = entry.enclosed_name() else {
            return Err(pak_err(format!(
                "chemin interdit dans l'archive : « {} »",
                entry.name().unwrap_or_default()
            )));
        };
        let dest = tmp.join(rel);
        if entry.is_dir() {
            std::fs::create_dir_all(&dest).map_err(|e| BuildError::io(&dest, &e))?;
            continue;
        }
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent).map_err(|e| BuildError::io(parent, &e))?;
        }
        files.push((i, dest, entry.size()));
    }
    drop(archive);
    // 2. Décompression sur plusieurs fils (phase 101) : chaque fil ouvre l'archive et prend
    //    les fichiers par lots équilibrés (les plus gros d'abord).
    files.sort_by(|a, b| b.2.cmp(&a.2).then(a.0.cmp(&b.0)));
    let workers = std::thread::available_parallelism()
        .map_or(1, std::num::NonZero::get)
        .min(files.len().max(1))
        .min(MAX_EXTRACT_THREADS);
    let next = std::sync::atomic::AtomicUsize::new(0);
    let worker = || -> Result<(), BuildError> {
        let mut archive = open()?;
        loop {
            let k = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let Some((index, dest, _)) = files.get(k) else {
                return Ok(());
            };
            let mut entry = archive
                .by_index(*index)
                .map_err(|e| pak_err(e.to_string()))?;
            let mut out = BufWriter::new(File::create(dest).map_err(|e| BuildError::io(dest, &e))?);
            std::io::copy(&mut entry, &mut out).map_err(|e| BuildError::io(dest, &e))?;
            out.flush().map_err(|e| BuildError::io(dest, &e))?;
        }
    };
    if workers <= 1 {
        worker()?;
    } else {
        let results: Vec<Result<(), BuildError>> = std::thread::scope(|scope| {
            let handles: Vec<_> = (0..workers).map(|_| scope.spawn(worker)).collect();
            handles
                .into_iter()
                .map(|h| {
                    h.join()
                        .unwrap_or_else(|_| Err(pak_err("fil d'extraction interrompu".to_owned())))
                })
                .collect()
        });
        for result in results {
            result?;
        }
    }
    std::fs::write(tmp.join(MOUNT_MARKER), b"ok").map_err(|e| BuildError::io(&tmp, &e))?;
    if root.exists() {
        // Extraction incomplète d'un lancement précédent.
        std::fs::remove_dir_all(root).map_err(|e| BuildError::io(root, &e))?;
    }
    std::fs::rename(&tmp, root).map_err(|e| BuildError::io(root, &e))?;
    Ok(())
}

/// Supprime (au mieux) les extractions d'autres versions de l'archive.
fn purge_old_mounts(cache_root: &Path, keep: &str) {
    let Ok(entries) = std::fs::read_dir(cache_root) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let is_mount = name.len() == 16 && name.chars().all(|c| c.is_ascii_hexdigit());
        if is_mount && name != keep {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}
