//! Lecture et écriture d'un cerveau : `.sebrain` (TOML) + `.sebrain.bin` (poids), avec
//! vérification de l'empreinte SHA-256 des poids au chargement.

use std::path::Path;

use sha2::{Digest, Sha256};

use crate::error::{BrainError, BrainResult};
use crate::net::Network;
use crate::spec::{BrainSpec, Precision};

/// Un cerveau prêt à décider.
#[derive(Debug, Clone)]
pub struct LoadedBrain {
    /// Chemin du `.sebrain` (relatif à la racine du projet).
    pub path: String,
    /// Description.
    pub spec: BrainSpec,
    /// Réseau.
    pub net: Network,
}

/// Empreinte SHA-256 en hexadécimal.
#[must_use]
pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Nom du fichier de poids par défaut d'un `.sebrain` (`a/b.sebrain` → `b.sebrain.bin`).
#[must_use]
pub fn default_weights_name(sebrain: &str) -> String {
    let file = Path::new(sebrain).file_name().map_or_else(
        || "brain.sebrain".to_owned(),
        |f| f.to_string_lossy().into_owned(),
    );
    format!("{file}.bin")
}

/// Contenu des deux fichiers d'un cerveau, sans rien écrire : `(toml, poids)`.
/// Les poids sont quantifiés si `spec.precision` est `i8`. `spec.weights` (nom du fichier
/// de poids, défaut `<nom>.sebrain.bin`) et `spec.weights_sha256` sont remplis.
///
/// # Errors
/// Description invalide, ou réseau d'une autre architecture que `spec`.
pub fn export_brain(
    spec: &mut BrainSpec,
    net: &Network,
    sebrain: &str,
) -> BrainResult<(String, Vec<u8>)> {
    spec.validate()?;
    let net = match spec.precision {
        Precision::I8 => net.quantize(),
        Precision::F32 => net.clone(),
    };
    if spec.weights.is_empty() {
        spec.weights = default_weights_name(sebrain);
    }
    let bytes = net.to_bytes();
    // Vérifie que le réseau correspond bien à la description.
    Network::from_bytes(&bytes, spec, sebrain)?;
    spec.weights_sha256 = sha256_hex(&bytes);
    Ok((spec.to_toml()?, bytes))
}

/// Écrit les deux fichiers (`root/rel` et le fichier de poids à côté).
///
/// # Errors
/// Voir [`export_brain`] ; erreurs d'écriture.
pub fn save_brain(root: &Path, rel: &str, spec: &mut BrainSpec, net: &Network) -> BrainResult<()> {
    let (text, bytes) = export_brain(spec, net, rel)?;
    let path = root.join(rel);
    let io = |p: &Path, source| BrainError::Io {
        path: p.display().to_string(),
        source,
    };
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| io(dir, e))?;
    }
    se_core::write_atomic(&path, text).map_err(|e| io(&path, e))?;
    let wpath = path.with_file_name(&spec.weights);
    se_core::write_atomic(&wpath, bytes).map_err(|e| io(&wpath, e))
}

/// Charge `root/rel` : description, poids, empreinte et forme vérifiées.
///
/// # Errors
/// Fichier absent, TOML invalide, poids modifiés (empreinte) ou de mauvaise forme.
pub fn load_brain(root: &Path, rel: &str) -> BrainResult<LoadedBrain> {
    let path = se_core::asset_path(root, rel);
    let text = std::fs::read_to_string(&path).map_err(|source| BrainError::Io {
        path: rel.to_owned(),
        source,
    })?;
    let spec = BrainSpec::from_toml_str(&text, rel)?;
    load_with_spec(&path, rel, spec)
}

fn load_with_spec(path: &Path, rel: &str, spec: BrainSpec) -> BrainResult<LoadedBrain> {
    if spec.weights.is_empty()
        || spec.weights.contains("..")
        || Path::new(&spec.weights).is_absolute()
    {
        return Err(BrainError::Invalid {
            name: spec.name.clone(),
            message: format!(
                "« weights » = « {} » : nom de fichier à côté du .sebrain attendu (ex. {})",
                spec.weights,
                default_weights_name(rel)
            ),
        });
    }
    let wpath = path.with_file_name(&spec.weights);
    let wrel = Path::new(rel)
        .with_file_name(&spec.weights)
        .display()
        .to_string();
    let bytes = std::fs::read(&wpath).map_err(|source| BrainError::Io {
        path: wrel.clone(),
        source,
    })?;
    let found = sha256_hex(&bytes);
    if !found.eq_ignore_ascii_case(spec.weights_sha256.trim()) {
        return Err(BrainError::HashMismatch {
            path: wrel,
            expected: if spec.weights_sha256.is_empty() {
                "(vide)".to_owned()
            } else {
                spec.weights_sha256.clone()
            },
            found,
        });
    }
    let net = Network::from_bytes(&bytes, &spec, rel)?;
    Ok(LoadedBrain {
        path: rel.to_owned(),
        spec,
        net,
    })
}
