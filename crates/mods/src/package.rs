//! Paquet de mod : dossier ou archive `.semod` (zip), empreinte des fichiers et signature
//! ed25519 de l'auteur.

use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use sha2::{Digest, Sha256};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, DateTime, ZipArchive, ZipWriter};

use crate::ModError;
use crate::manifest::{MOD_EXTENSION, MOD_MANIFEST, ModManifest, ModSignature};

/// Marqueur d'une extraction complète dans le cache.
const EXTRACT_MARKER: &str = ".semod-ok";

/// Plafonds d'extraction d'un `.semod` (protection contre les « bombes zip » : une petite
/// archive qui se décompresse en dizaines de Go et remplit la RAM ou le disque).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExtractLimits {
    /// Taille maximale de l'archive elle-même, en octets.
    pub archive_bytes: u64,
    /// Nombre maximal d'entrées.
    pub entries: usize,
    /// Taille décompressée maximale d'une entrée, en octets.
    pub entry_bytes: u64,
    /// Taille décompressée totale maximale, en octets.
    pub total_bytes: u64,
    /// Rapport de compression maximal d'une entrée de plus de 1 Mo (taille / taille
    /// compressée). Les vraies ressources (PNG, OGG, glb) sont déjà compressées.
    pub ratio: u64,
}

impl Default for ExtractLimits {
    fn default() -> Self {
        const MIB: u64 = 1024 * 1024;
        Self {
            archive_bytes: 1024 * MIB,
            entries: 20_000,
            entry_bytes: 1024 * MIB,
            total_bytes: 4096 * MIB,
            ratio: 200,
        }
    }
}

/// État de la signature d'un mod.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignatureState {
    /// Signé, signature et empreinte correctes ; clé publique de l'auteur.
    Signed(String),
    /// Aucune signature (accepté en solo seulement).
    Unsigned,
}

/// Mod ouvert, prêt à être chargé.
#[derive(Debug, Clone)]
pub struct ModPackage {
    /// Dossier du mod (le dossier lui-même ou son extraction dans le cache).
    pub root: PathBuf,
    /// Dossier ou archive d'origine.
    pub source: PathBuf,
    /// Manifeste.
    pub manifest: ModManifest,
    /// Empreinte des fichiers (`sha256:<hex>`, sans `mod.toml`).
    pub files_hash: String,
    /// Signature vérifiée ou absente.
    pub signature: SignatureState,
}

impl ModPackage {
    /// Ouvre un mod : dossier contenant `mod.toml` ou archive `.semod` extraite une fois
    /// dans `cache`. Vérifie l'empreinte et la signature si elle existe.
    ///
    /// # Errors
    /// Manifeste invalide, archive illisible, empreinte ou signature fausse.
    pub fn open(path: &Path, cache: &Path) -> Result<Self, ModError> {
        let root = if path.is_dir() {
            path.to_path_buf()
        } else {
            extract(path, cache)?
        };
        let manifest = ModManifest::load(&root)?;
        let files_hash = files_hash(&root)?;
        let signature = verify(&manifest, &files_hash)?;
        Ok(Self {
            root,
            source: path.to_path_buf(),
            manifest,
            files_hash,
            signature,
        })
    }

    /// Identifiant du mod.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.manifest.id
    }

    /// Fichiers du mod (relatifs, triés, sans `mod.toml` ni fichiers cachés).
    ///
    /// # Errors
    /// Dossier illisible.
    pub fn files(&self) -> Result<Vec<String>, ModError> {
        list_mod_files(&self.root)
    }
}

/// Fichiers d'un dossier de mod (relatifs avec `/`, triés), sans `mod.toml`.
///
/// # Errors
/// Dossier illisible.
pub fn list_mod_files(root: &Path) -> Result<Vec<String>, ModError> {
    let files = se_build::pak::list_files(root).map_err(|e| ModError::io(root, &e))?;
    Ok(files.into_iter().filter(|f| f != MOD_MANIFEST).collect())
}

/// Empreinte SHA-256 des fichiers d'un mod (chemins + contenus, ordre trié).
///
/// # Errors
/// Fichier illisible.
pub fn files_hash(root: &Path) -> Result<String, ModError> {
    let mut hasher = Sha256::new();
    for rel in list_mod_files(root)? {
        let path = root.join(&rel);
        let data = std::fs::read(&path).map_err(|e| ModError::io(&path, &e))?;
        hasher.update(rel.as_bytes());
        hasher.update([0]);
        hasher.update((data.len() as u64).to_le_bytes());
        hasher.update(&data);
    }
    Ok(format!("sha256:{}", hex(&hasher.finalize())))
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

fn signed_message(manifest: &ModManifest, files_hash: &str) -> Vec<u8> {
    format!(
        "semod\n{}\n{}\n{files_hash}",
        manifest.id, manifest.mod_version
    )
    .into_bytes()
}

/// Nouvelle paire de clés d'auteur : (clé secrète base64, clé publique `ed25519:<base64>`).
///
/// # Errors
/// Générateur aléatoire du système indisponible.
pub fn generate_key() -> Result<(String, String), ModError> {
    let mut seed = [0u8; 32];
    getrandom::getrandom(&mut seed).map_err(|e| ModError::Signature {
        id: "-".to_owned(),
        reason: format!("aléa du système indisponible : {e}"),
    })?;
    let key = SigningKey::from_bytes(&seed);
    Ok((
        B64.encode(key.to_bytes()),
        format!("ed25519:{}", B64.encode(key.verifying_key().to_bytes())),
    ))
}

fn signing_key(secret: &str, id: &str) -> Result<SigningKey, ModError> {
    let bytes = B64.decode(secret.trim()).map_err(|e| ModError::Signature {
        id: id.to_owned(),
        reason: format!("clé secrète illisible (base64 attendu) : {e}"),
    })?;
    let seed: [u8; 32] = bytes.try_into().map_err(|_| ModError::Signature {
        id: id.to_owned(),
        reason: "clé secrète : 32 octets attendus".to_owned(),
    })?;
    Ok(SigningKey::from_bytes(&seed))
}

/// Signe le mod du dossier `root` avec la clé secrète de l'auteur et réécrit `mod.toml`.
///
/// # Errors
/// Clé invalide, manifeste illisible ou écriture impossible.
pub fn sign_mod(root: &Path, secret: &str) -> Result<ModManifest, ModError> {
    let mut manifest = ModManifest::load(root)?;
    let key = signing_key(secret, &manifest.id)?;
    let hash = files_hash(root)?;
    let sig = key.sign(&signed_message(&manifest, &hash));
    manifest.signature = Some(ModSignature {
        key: format!("ed25519:{}", B64.encode(key.verifying_key().to_bytes())),
        files_hash: hash,
        value: B64.encode(sig.to_bytes()),
    });
    let path = root.join(MOD_MANIFEST);
    std::fs::write(&path, manifest.to_toml()).map_err(|e| ModError::io(&path, &e))?;
    Ok(manifest)
}

/// Vérifie la signature d'un manifeste pour l'empreinte calculée.
///
/// # Errors
/// Fichiers modifiés depuis la signature, clé ou signature invalide.
pub fn verify(manifest: &ModManifest, files_hash: &str) -> Result<SignatureState, ModError> {
    let Some(sig) = &manifest.signature else {
        return Ok(SignatureState::Unsigned);
    };
    let fail = |reason: String| {
        Err(ModError::Signature {
            id: manifest.id.clone(),
            reason,
        })
    };
    if sig.files_hash != files_hash {
        return fail(format!(
            "fichiers modifiés depuis la signature (empreinte {files_hash}, signée {})",
            sig.files_hash
        ));
    }
    let Some(key_b64) = sig.key.strip_prefix("ed25519:") else {
        return fail(format!(
            "clé « {} » : forme « ed25519:<base64> » attendue",
            sig.key
        ));
    };
    let key_bytes: Option<[u8; 32]> = B64.decode(key_b64).ok().and_then(|b| b.try_into().ok());
    let Some(key) = key_bytes.and_then(|b| VerifyingKey::from_bytes(&b).ok()) else {
        return fail("clé publique illisible".to_owned());
    };
    let sig_bytes: Option<[u8; 64]> = B64.decode(&sig.value).ok().and_then(|b| b.try_into().ok());
    let Some(signature) = sig_bytes.map(|b| Signature::from_bytes(&b)) else {
        return fail("signature illisible".to_owned());
    };
    if key
        .verify(&signed_message(manifest, files_hash), &signature)
        .is_err()
    {
        return fail("signature fausse : le manifeste ou les fichiers ont été modifiés".to_owned());
    }
    Ok(SignatureState::Signed(sig.key.clone()))
}

/// Écrit l'archive `.semod` (zip déterministe) du dossier `root` dans `out`.
///
/// # Errors
/// Manifeste invalide ou écriture impossible.
pub fn write_semod(root: &Path, out: &Path) -> Result<ModManifest, ModError> {
    let manifest = ModManifest::load(root)?;
    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent).map_err(|e| ModError::io(parent, &e))?;
    }
    let file = File::create(out).map_err(|e| ModError::io(out, &e))?;
    let mut zip = ZipWriter::new(file);
    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .last_modified_time(DateTime::default());
    let mut files = vec![MOD_MANIFEST.to_owned()];
    files.extend(list_mod_files(root)?);
    for rel in files {
        let path = root.join(&rel);
        let data = std::fs::read(&path).map_err(|e| ModError::io(&path, &e))?;
        zip.start_file(rel.as_str(), options)
            .map_err(|e| ModError::io(out, &e))?;
        zip.write_all(&data).map_err(|e| ModError::io(out, &e))?;
    }
    zip.finish().map_err(|e| ModError::io(out, &e))?;
    Ok(manifest)
}

/// Extrait une archive `.semod` dans `cache/<empreinte>` (une seule fois).
fn extract(archive: &Path, cache: &Path) -> Result<PathBuf, ModError> {
    extract_with_limits(archive, cache, ExtractLimits::default())
}

/// [`extract`] avec des plafonds choisis.
fn extract_with_limits(
    archive: &Path,
    cache: &Path,
    limits: ExtractLimits,
) -> Result<PathBuf, ModError> {
    if archive.extension().and_then(|e| e.to_str()) != Some(MOD_EXTENSION) {
        return Err(ModError::Io {
            path: archive.display().to_string(),
            reason: format!("ni dossier de mod ni archive .{MOD_EXTENSION}"),
        });
    }
    let refuse = |reason: String| ModError::Io {
        path: archive.display().to_string(),
        reason,
    };
    let size = std::fs::metadata(archive)
        .map_err(|e| ModError::io(archive, &e))?
        .len();
    if size > limits.archive_bytes {
        return Err(refuse(format!(
            "archive de {} Mo, au-delà du maximum de {} Mo",
            size / (1024 * 1024),
            limits.archive_bytes / (1024 * 1024)
        )));
    }
    let mut bytes = Vec::new();
    File::open(archive)
        .and_then(|f| f.take(limits.archive_bytes + 1).read_to_end(&mut bytes))
        .map_err(|e| ModError::io(archive, &e))?;
    let digest = hex(&Sha256::digest(&bytes));
    let dir = cache.join(&digest[..16]);
    if dir.join(EXTRACT_MARKER).exists() {
        return Ok(dir);
    }
    let _ = std::fs::remove_dir_all(&dir);
    let mut zip =
        ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|e| ModError::io(archive, &e))?;
    if zip.len() > limits.entries {
        return Err(refuse(format!(
            "{} entrées dans l'archive, au-delà du maximum de {}",
            zip.len(),
            limits.entries
        )));
    }
    // Une archive refusée en cours de route ne laisse pas de fichiers à moitié extraits.
    let written = (|| -> Result<(), ModError> {
        let mut total: u64 = 0;
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i).map_err(|e| ModError::io(archive, &e))?;
            let Some(rel) = entry.enclosed_name() else {
                return Err(ModError::Io {
                    path: archive.display().to_string(),
                    reason: format!("chemin interdit dans l'archive (entrée {i})"),
                });
            };
            let dest = dir.join(&rel);
            if entry.is_dir() {
                continue;
            }
            if let Some(parent) = dest.parent() {
                std::fs::create_dir_all(parent).map_err(|e| ModError::io(parent, &e))?;
            }
            let declared = entry.size();
            let packed = entry.compressed_size().max(1);
            if declared > 1024 * 1024 && declared / packed > limits.ratio {
                return Err(refuse(format!(
                    "« {} » se décompresse {} fois (maximum {}) : archive suspecte (bombe zip)",
                    rel.display(),
                    declared / packed,
                    limits.ratio
                )));
            }
            // La taille annoncée peut mentir : la lecture elle-même est bornée.
            let mut data = Vec::new();
            entry
                .by_ref()
                .take(limits.entry_bytes + 1)
                .read_to_end(&mut data)
                .map_err(|e| ModError::io(archive, &e))?;
            let read = data.len() as u64;
            if read > limits.entry_bytes {
                return Err(refuse(format!(
                    "« {} » dépasse {} Mo une fois décompressé",
                    rel.display(),
                    limits.entry_bytes / (1024 * 1024)
                )));
            }
            total += read;
            if total > limits.total_bytes {
                return Err(refuse(format!(
                    "plus de {} Mo une fois décompressée : archive refusée",
                    limits.total_bytes / (1024 * 1024)
                )));
            }
            std::fs::write(&dest, data).map_err(|e| ModError::io(&dest, &e))?;
        }
        Ok(())
    })();
    if let Err(e) = written {
        let _ = std::fs::remove_dir_all(&dir);
        return Err(e);
    }
    std::fs::write(dir.join(EXTRACT_MARKER), digest).map_err(|e| ModError::io(&dir, &e))?;
    Ok(dir)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn sign_pack_open_and_tamper() {
        let tmp = std::env::temp_dir().join(format!("se_mods_pkg_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let dir = tmp.join("m");
        std::fs::create_dir_all(dir.join("assets")).unwrap();
        std::fs::write(
            dir.join(MOD_MANIFEST),
            ModManifest::new("a.b", "AB", "demo").to_toml(),
        )
        .unwrap();
        std::fs::write(dir.join("assets/x.txt"), "x").unwrap();
        let (secret, public) = generate_key().unwrap();
        sign_mod(&dir, &secret).unwrap();
        let pkg = ModPackage::open(&dir, &tmp.join("cache")).unwrap();
        assert_eq!(pkg.signature, SignatureState::Signed(public));
        let archive = tmp.join("ab.semod");
        write_semod(&dir, &archive).unwrap();
        let from_zip = ModPackage::open(&archive, &tmp.join("cache")).unwrap();
        assert_eq!(from_zip.files_hash, pkg.files_hash);
        assert_eq!(from_zip.files().unwrap(), vec!["assets/x.txt"]);
        std::fs::write(dir.join("assets/x.txt"), "triche").unwrap();
        let e = ModPackage::open(&dir, &tmp.join("cache"))
            .unwrap_err()
            .to_string();
        assert!(e.contains("a.b") && e.contains("modifiés"), "{e}");
        let _ = std::fs::remove_dir_all(&tmp);
    }

    fn zip_with(path: &Path, entries: &[(&str, Vec<u8>)]) {
        let file = File::create(path).unwrap();
        let mut zip = ZipWriter::new(file);
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        for (name, data) in entries {
            zip.start_file(*name, options).unwrap();
            zip.write_all(data).unwrap();
        }
        zip.finish().unwrap();
    }

    #[test]
    fn zip_bomb_and_oversized_archives_are_refused() {
        let tmp = std::env::temp_dir().join(format!("se_mods_bomb_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        let cache = tmp.join("cache");

        // 64 Mo de zéros : quelques dizaines de Ko compressés, rapport bien au-delà de 200.
        let bomb = tmp.join("bombe.semod");
        zip_with(&bomb, &[("assets/zero.bin", vec![0; 64 * 1024 * 1024])]);
        let err = extract(&bomb, &cache).unwrap_err().to_string();
        assert!(err.contains("bombe zip"), "{err}");
        assert!(
            std::fs::read_dir(&cache).map_or(true, |mut d| d.next().is_none()),
            "aucun fichier à moitié extrait ne doit rester"
        );

        // Trop d'entrées, ou trop gros une fois décompressé (plafonds réduits pour le test).
        let many = tmp.join("nombreux.semod");
        let entries: Vec<(String, Vec<u8>)> = (0..5)
            .map(|i| (format!("assets/{i}.txt"), vec![b'a' + i as u8; 10]))
            .collect();
        let refs: Vec<(&str, Vec<u8>)> = entries
            .iter()
            .map(|(n, d)| (n.as_str(), d.clone()))
            .collect();
        zip_with(&many, &refs);
        let small = ExtractLimits {
            entries: 3,
            ..ExtractLimits::default()
        };
        let err = extract_with_limits(&many, &cache, small)
            .unwrap_err()
            .to_string();
        assert!(err.contains("entrées"), "{err}");
        let tight = ExtractLimits {
            total_bytes: 25,
            ..ExtractLimits::default()
        };
        let err = extract_with_limits(&many, &cache, tight)
            .unwrap_err()
            .to_string();
        assert!(err.contains("décompressée"), "{err}");

        // Une archive normale passe toujours.
        let dir = extract_with_limits(&many, &cache, ExtractLimits::default()).unwrap();
        assert!(dir.join("assets/4.txt").exists());
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
