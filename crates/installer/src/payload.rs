//! La **charge utile** : l'archive zip qui contient une version de SimpleEngine.
//!
//! Format (champ `version` comme tous les fichiers de données du moteur) :
//! - `payload.json` : [`PayloadManifest`] (version du moteur, cible, composants, fichiers + SHA-256) ;
//! - `files/<chemin>` : les fichiers à installer.
//!
//! La même archive sert trois fois : collée à la fin de l'installeur (avec un pied de
//! 24 octets [`FOOTER_MAGIC`] + position + taille), publiée seule comme version portable
//! (`SimpleEngine-<version>-<cible>.zip`) et téléchargée par le hub pour les mises à jour.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{Result, SetupError};

/// Signature du pied de charge utile, à la toute fin de l'exécutable.
pub const FOOTER_MAGIC: &[u8; 8] = b"SEPAYLD1";
/// Taille du pied : signature + position (u64 LE) + taille (u64 LE).
pub const FOOTER_LEN: u64 = 24;
/// Version actuelle du format `payload.json`.
pub const MANIFEST_VERSION: u32 = 1;
/// Nom du manifeste dans l'archive.
pub const MANIFEST_NAME: &str = "payload.json";
/// Préfixe des fichiers dans l'archive.
pub const FILES_PREFIX: &str = "files/";

/// Un composant installable (cases à cocher des options avancées).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Component {
    pub id: String,
    pub name: String,
    /// Toujours installé (l'éditeur et le runtime).
    #[serde(default)]
    pub required: bool,
    /// Coché par défaut.
    #[serde(default = "yes")]
    pub default: bool,
}

fn yes() -> bool {
    true
}

/// Un fichier de la version, avec son empreinte.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileEntry {
    /// Chemin relatif, séparateurs `/` (ex. `bin/editor.exe`).
    pub path: String,
    /// SHA-256 en hexadécimal minuscule.
    pub sha256: String,
    pub size: u64,
    /// Identifiant du composant qui contient ce fichier.
    pub component: String,
}

/// Contenu de `payload.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PayloadManifest {
    pub version: u32,
    pub product: String,
    /// Version du moteur (`0.1.0`).
    pub engine_version: String,
    /// Cible (`windows-x64`, `linux-x64`…).
    pub target: String,
    pub components: Vec<Component>,
    pub files: Vec<FileEntry>,
    /// Chemin relatif de l'exécutable principal (raccourcis, bouton Lancer).
    pub main_exe: String,
}

impl PayloadManifest {
    /// Taille totale des fichiers d'un ensemble de composants.
    pub fn size_of(&self, components: &[String]) -> u64 {
        self.files
            .iter()
            .filter(|f| components.contains(&f.component))
            .map(|f| f.size)
            .sum()
    }

    /// Composants cochés par défaut (les obligatoires toujours inclus).
    pub fn default_components(&self) -> Vec<String> {
        self.components
            .iter()
            .filter(|c| c.required || c.default)
            .map(|c| c.id.clone())
            .collect()
    }

    /// Vérifie une sélection et y ajoute les composants obligatoires.
    pub fn resolve_components(&self, wanted: &[String]) -> Result<Vec<String>> {
        for id in wanted {
            if !self.components.iter().any(|c| &c.id == id) {
                return Err(SetupError::UnknownComponent {
                    id: id.clone(),
                    existing: self
                        .components
                        .iter()
                        .map(|c| c.id.as_str())
                        .collect::<Vec<_>>()
                        .join(", "),
                });
            }
        }
        Ok(self
            .components
            .iter()
            .filter(|c| c.required || wanted.contains(&c.id))
            .map(|c| c.id.clone())
            .collect())
    }
}

/// Lecteur limité à une plage d'un fichier (la charge utile au bout de l'exécutable).
pub struct RangeReader {
    file: File,
    start: u64,
    len: u64,
    pos: u64,
}

impl RangeReader {
    pub fn new(mut file: File, start: u64, len: u64) -> std::io::Result<Self> {
        file.seek(SeekFrom::Start(start))?;
        Ok(Self {
            file,
            start,
            len,
            pos: 0,
        })
    }
}

impl Read for RangeReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let left = self.len.saturating_sub(self.pos);
        if left == 0 {
            return Ok(0);
        }
        let n = (buf.len() as u64).min(left) as usize;
        let read = self.file.read(&mut buf[..n])?;
        self.pos += read as u64;
        Ok(read)
    }
}

impl Seek for RangeReader {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        let target = match to {
            SeekFrom::Start(p) => p as i128,
            SeekFrom::End(d) => self.len as i128 + d as i128,
            SeekFrom::Current(d) => self.pos as i128 + d as i128,
        };
        if target < 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "position négative dans la charge utile",
            ));
        }
        self.pos = target as u64;
        self.file.seek(SeekFrom::Start(self.start + self.pos))?;
        Ok(self.pos)
    }
}

/// Où se trouve une charge utile : au bout d'un exécutable ou dans un zip seul.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PayloadSource {
    pub path: PathBuf,
    pub offset: u64,
    pub len: u64,
}

/// Une charge utile ouverte : son manifeste et l'archive.
pub struct Payload {
    pub source: PayloadSource,
    pub manifest: PayloadManifest,
    archive: zip::ZipArchive<RangeReader>,
}

impl std::fmt::Debug for Payload {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Payload")
            .field("source", &self.source)
            .field("engine_version", &self.manifest.engine_version)
            .finish()
    }
}

/// Lit le pied d'un exécutable. `Ok(None)` s'il n'y a pas de charge utile.
pub fn find_footer(exe: &Path) -> Result<Option<PayloadSource>> {
    let mut file = File::open(exe).map_err(|e| SetupError::io(exe, e))?;
    let total = file.metadata().map_err(|e| SetupError::io(exe, e))?.len();
    if total < FOOTER_LEN {
        return Ok(None);
    }
    let mut footer = [0u8; FOOTER_LEN as usize];
    file.seek(SeekFrom::Start(total - FOOTER_LEN))
        .and_then(|_| file.read_exact(&mut footer))
        .map_err(|e| SetupError::io(exe, e))?;
    if &footer[..8] != FOOTER_MAGIC {
        return Ok(None);
    }
    let mut word = [0u8; 8];
    word.copy_from_slice(&footer[8..16]);
    let offset = u64::from_le_bytes(word);
    word.copy_from_slice(&footer[16..24]);
    let len = u64::from_le_bytes(word);
    if offset.checked_add(len) != Some(total - FOOTER_LEN) {
        return Err(SetupError::BadPayload(format!(
            "pied incohérent (position {offset}, taille {len}, fichier {total} octets)"
        )));
    }
    Ok(Some(PayloadSource {
        path: exe.to_path_buf(),
        offset,
        len,
    }))
}

/// Taille de la partie « programme » d'un exécutable (sans charge utile).
pub fn program_len(exe: &Path) -> Result<u64> {
    match find_footer(exe)? {
        Some(src) => Ok(src.offset),
        None => Ok(std::fs::metadata(exe)
            .map_err(|e| SetupError::io(exe, e))?
            .len()),
    }
}

impl Payload {
    /// Ouvre la charge utile collée à un exécutable.
    pub fn from_exe(exe: &Path) -> Result<Self> {
        let source = find_footer(exe)?.ok_or_else(|| SetupError::NoPayload {
            exe: exe.to_path_buf(),
        })?;
        Self::open(source)
    }

    /// Ouvre une archive portable (`SimpleEngine-<version>-<cible>.zip`).
    pub fn from_zip(path: &Path) -> Result<Self> {
        let len = std::fs::metadata(path)
            .map_err(|e| SetupError::io(path, e))?
            .len();
        Self::open(PayloadSource {
            path: path.to_path_buf(),
            offset: 0,
            len,
        })
    }

    fn open(source: PayloadSource) -> Result<Self> {
        let file = File::open(&source.path).map_err(|e| SetupError::io(&source.path, e))?;
        let reader = RangeReader::new(file, source.offset, source.len)
            .map_err(|e| SetupError::io(&source.path, e))?;
        let mut archive = zip::ZipArchive::new(reader).map_err(|e| SetupError::Zip {
            context: source.path.display().to_string(),
            source: e,
        })?;
        let mut text = String::new();
        archive
            .by_name(MANIFEST_NAME)
            .map_err(|e| SetupError::Zip {
                context: format!("{MANIFEST_NAME} absent de {}", source.path.display()),
                source: e,
            })?
            .read_to_string(&mut text)
            .map_err(|e| SetupError::io(&source.path, e))?;
        let manifest: PayloadManifest =
            serde_json::from_str(&text).map_err(|e| SetupError::Json {
                context: MANIFEST_NAME.into(),
                source: e,
            })?;
        if manifest.version > MANIFEST_VERSION {
            return Err(SetupError::BadPayload(format!(
                "format {} trop récent (cet installeur lit jusqu'au format {MANIFEST_VERSION}) : \
                 télécharge le dernier installeur",
                manifest.version
            )));
        }
        for f in &manifest.files {
            check_relative(&f.path)?;
        }
        Ok(Self {
            source,
            manifest,
            archive,
        })
    }

    /// Ouvre en lecture le fichier `path` (chemin du manifeste) dans l'archive.
    pub fn open_file(&mut self, path: &str) -> Result<zip::read::ZipFile<'_, RangeReader>> {
        let name = format!("{FILES_PREFIX}{path}");
        self.archive.by_name(&name).map_err(|e| SetupError::Zip {
            context: format!("{name} absent de la charge utile"),
            source: e,
        })
    }
}

/// Refuse les chemins absolus ou qui remontent (`..`) : une archive ne doit jamais
/// écrire hors du dossier d'installation.
pub fn check_relative(path: &str) -> Result<()> {
    let bad = path.is_empty()
        || path.starts_with('/')
        || path.starts_with('\\')
        || path.contains(':')
        || path.split(['/', '\\']).any(|p| p == ".." || p.is_empty());
    if bad {
        Err(SetupError::UnsafePath(path.to_string()))
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_paths() {
        assert!(check_relative("bin/editor.exe").is_ok());
        assert!(check_relative("../evil").is_err());
        assert!(check_relative("/etc/passwd").is_err());
        assert!(check_relative("C:/x").is_err());
        assert!(check_relative("a//b").is_err());
    }
}
