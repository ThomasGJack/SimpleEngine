//! Format `.setalk` : modèle de dialogue (TOML lisible : architecture, PNJ, lore, historique
//! des versions) + `.setalk.bin` à côté (tokeniseur et poids quantifiés), vérifié par
//! empreinte SHA-256.
//!
//! Poids `i8` par blocs de 64 valeurs avec une échelle `f32` chacun (≈ 1,06 octet par
//! paramètre) ou `f32` brut.

use std::path::Path;

use serde::{Deserialize, Serialize};

use super::infer::Talker;
use super::model::{TalkConfig, TalkModel};
use super::tokenizer::{BYTE_BASE, Tokenizer};
use super::world::{Persona, TalkWorld};
use crate::file::sha256_hex;
use crate::{BrainError, BrainResult, Precision};

/// Version du format `.setalk`.
pub const SETALK_VERSION: u32 = 1;
/// Signature du fichier binaire.
pub const SETALK_MAGIC: &[u8; 8] = b"SETALK1\0";
const BLOCK: usize = 64;

/// Une version notée du modèle (boucle d'itérations).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TalkVersion {
    /// Numéro (1, 2, 3…).
    pub version: u32,
    /// Note d'évaluation sur 1.
    pub score: f32,
    /// Exemples d'entraînement utilisés.
    pub examples: usize,
    /// Pas d'entraînement cumulés.
    pub steps: usize,
    /// Catégories renforcées pour cette version.
    #[serde(default)]
    pub focus: Vec<String>,
    /// Essais d'entraînement pour obtenir cette version.
    #[serde(default)]
    pub attempts: usize,
    /// La note a dépassé celle de la version précédente.
    #[serde(default)]
    pub improved: bool,
}

/// Description d'un modèle de dialogue (`.setalk`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TalkSpec {
    /// Version du format.
    pub version: u32,
    /// Nom.
    pub name: String,
    /// Modèle de base dont il est affiné (vide = modèle de base lui-même).
    #[serde(default)]
    pub base: String,
    /// Précision des poids enregistrés.
    pub precision: Precision,
    /// Fichier binaire à côté.
    pub weights: String,
    /// Empreinte du fichier binaire.
    pub weights_sha256: String,
    /// Architecture.
    pub config: TalkConfig,
    /// PNJ par défaut.
    #[serde(default)]
    pub persona: Persona,
    /// Lore et quêtes appris à l'affinage.
    #[serde(default)]
    pub world: TalkWorld,
    /// Historique des versions.
    #[serde(default)]
    pub history: Vec<TalkVersion>,
}

/// Nom du binaire par défaut : `forgeron.setalk` → `forgeron.setalk.bin`.
#[must_use]
pub fn talk_weights_name(rel: &str) -> String {
    let file = Path::new(rel).file_name().map_or_else(
        || "modele.setalk".into(),
        |f| f.to_string_lossy().into_owned(),
    );
    format!("{file}.bin")
}

fn invalid(name: &str, message: String) -> BrainError {
    BrainError::Invalid {
        name: name.to_owned(),
        message,
    }
}

/// Octets du binaire : signature, fusions du tokeniseur, paramètres.
#[must_use]
pub fn talk_to_bytes(talker: &Talker, precision: Precision) -> Vec<u8> {
    let mut out = SETALK_MAGIC.to_vec();
    out.extend((talker.tokenizer.merges.len() as u32).to_le_bytes());
    for &(a, b) in &talker.tokenizer.merges {
        out.extend(a.to_le_bytes());
        out.extend(b.to_le_bytes());
    }
    let p = &talker.model.params;
    out.extend((p.len() as u64).to_le_bytes());
    match precision {
        Precision::F32 => {
            out.push(0);
            for v in p {
                out.extend(v.to_le_bytes());
            }
        }
        Precision::I8 => {
            out.push(1);
            for chunk in p.chunks(BLOCK) {
                let max = chunk.iter().fold(0.0f32, |m, v| m.max(v.abs()));
                let scale = if max > 0.0 { max / 127.0 } else { 1.0 };
                out.extend(scale.to_le_bytes());
                for v in chunk {
                    out.push(crate::math::quantize_127(v / scale) as i8 as u8);
                }
            }
        }
    }
    out
}

struct Reader<'a> {
    b: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn take(&mut self, n: usize) -> Option<&[u8]> {
        let s = self.b.get(self.at..self.at + n)?;
        self.at += n;
        Some(s)
    }
    fn u32(&mut self) -> Option<u32> {
        self.take(4)?.try_into().ok().map(u32::from_le_bytes)
    }
    fn u64(&mut self) -> Option<u64> {
        self.take(8)?.try_into().ok().map(u64::from_le_bytes)
    }
    fn f32(&mut self) -> Option<f32> {
        self.take(4)?.try_into().ok().map(f32::from_le_bytes)
    }
}

/// Relit un binaire (contrôle de forme contre `config`).
///
/// # Errors
/// Fichier tronqué, signature inconnue, taille différente de l'architecture.
pub fn talk_from_bytes(bytes: &[u8], config: TalkConfig, name: &str) -> BrainResult<Talker> {
    let bad = |m: &str| invalid(name, format!("binaire du modèle illisible : {m}"));
    let mut r = Reader { b: bytes, at: 0 };
    if r.take(8) != Some(SETALK_MAGIC.as_slice()) {
        return Err(bad("signature SETALK1 absente"));
    }
    config.check().map_err(|m| invalid(name, m))?;
    let n = r.u32().ok_or_else(|| bad("tronqué (fusions)"))? as usize;
    let vocab = n.saturating_add(BYTE_BASE as usize + 256);
    if vocab != config.vocab {
        return Err(invalid(
            name,
            format!(
                "le tokeniseur a {vocab} jetons mais l'architecture en annonce {}",
                config.vocab
            ),
        ));
    }
    let mut merges = Vec::with_capacity(n);
    for i in 0..n {
        let (a, b) = r.u32().zip(r.u32()).ok_or_else(|| bad("tronqué"))?;
        if a.max(b) as usize >= BYTE_BASE as usize + 256 + i {
            return Err(bad("une fusion désigne un jeton qui n'existe pas encore"));
        }
        merges.push((a, b));
    }
    let tokenizer = Tokenizer::from_merges(merges);
    let count = r.u64().ok_or_else(|| bad("tronqué (taille)"))? as usize;
    let want = config.param_count();
    if count != want {
        return Err(invalid(
            name,
            format!("{count} paramètres dans le binaire, {want} attendus par l'architecture"),
        ));
    }
    // Un octet par paramètre au moins : pas de réservation plus grande que le fichier.
    if count > bytes.len() {
        return Err(bad("tronqué (poids)"));
    }
    let kind = r.take(1).ok_or_else(|| bad("tronqué (précision)"))?[0];
    let mut params = Vec::with_capacity(count);
    match kind {
        0 => {
            for _ in 0..count {
                params.push(r.f32().ok_or_else(|| bad("tronqué (poids)"))?);
            }
        }
        1 => {
            while params.len() < count {
                let scale = r.f32().ok_or_else(|| bad("tronqué (échelle)"))?;
                let len = BLOCK.min(count - params.len());
                let q = r.take(len).ok_or_else(|| bad("tronqué (poids)"))?;
                params.extend(q.iter().map(|&b| f32::from(b as i8) * scale));
            }
        }
        k => return Err(bad(&format!("précision {k} inconnue (0 = f32, 1 = i8)"))),
    }
    let model = TalkModel::from_params(config, params).map_err(|m| invalid(name, m))?;
    Ok(Talker { tokenizer, model })
}

/// Contenu des deux fichiers, sans rien écrire : `(toml, binaire)`.
///
/// # Errors
/// Architecture différente de celle du modèle.
pub fn export_talk(
    spec: &mut TalkSpec,
    talker: &Talker,
    rel: &str,
) -> BrainResult<(String, Vec<u8>)> {
    spec.version = SETALK_VERSION;
    spec.config = talker.model.config;
    if spec.weights.is_empty() {
        spec.weights = talk_weights_name(rel);
    }
    let bytes = talk_to_bytes(talker, spec.precision);
    spec.weights_sha256 = sha256_hex(&bytes);
    let text = toml::to_string_pretty(spec).map_err(|e| invalid(&spec.name, e.to_string()))?;
    Ok((text, bytes))
}

/// Écrit `root/rel` et son binaire.
///
/// # Errors
/// Voir [`export_talk`] ; erreurs d'écriture.
pub fn save_talk(root: &Path, rel: &str, spec: &mut TalkSpec, talker: &Talker) -> BrainResult<()> {
    let (text, bytes) = export_talk(spec, talker, rel)?;
    let path = root.join(rel);
    let io = |p: &Path, source| BrainError::Io {
        path: p.display().to_string(),
        source,
    };
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| io(dir, e))?;
    }
    se_core::write_atomic(&path, text).map_err(|e| io(&path, e))?;
    let w = path.with_file_name(&spec.weights);
    se_core::write_atomic(&w, bytes).map_err(|e| io(&w, e))
}

/// Lit un `.setalk` (TOML seul).
///
/// # Errors
/// Fichier absent ou TOML invalide.
pub fn read_talk_spec(root: &Path, rel: &str) -> BrainResult<TalkSpec> {
    let text = std::fs::read_to_string(se_core::asset_path(root, rel)).map_err(|source| {
        BrainError::Io {
            path: rel.to_owned(),
            source,
        }
    })?;
    let spec: TalkSpec = toml::from_str(&text).map_err(|e| BrainError::Parse {
        path: rel.to_owned(),
        message: e.to_string(),
    })?;
    if spec.version != SETALK_VERSION {
        return Err(invalid(
            &spec.name,
            format!(
                "version {} non gérée (attendue {SETALK_VERSION})",
                spec.version
            ),
        ));
    }
    Ok(spec)
}

/// Charge un modèle : description, binaire, empreinte et forme vérifiées.
///
/// # Errors
/// Fichier absent, empreinte différente, binaire abîmé.
pub fn load_talk(root: &Path, rel: &str) -> BrainResult<(TalkSpec, Talker)> {
    let spec = read_talk_spec(root, rel)?;
    if spec.weights.is_empty()
        || spec.weights.contains("..")
        || Path::new(&spec.weights).is_absolute()
    {
        return Err(invalid(
            &spec.name,
            format!(
                "« weights » = « {} » : nom de fichier à côté du .setalk attendu (ex. {})",
                spec.weights,
                talk_weights_name(rel)
            ),
        ));
    }
    let wpath = se_core::asset_path(root, rel).with_file_name(&spec.weights);
    let bytes = std::fs::read(&wpath).map_err(|source| BrainError::Io {
        path: wpath.display().to_string(),
        source,
    })?;
    let found = sha256_hex(&bytes);
    if found != spec.weights_sha256 {
        return Err(BrainError::HashMismatch {
            path: wpath.display().to_string(),
            expected: spec.weights_sha256.clone(),
            found,
        });
    }
    let talker = talk_from_bytes(&bytes, spec.config, &spec.name)?;
    Ok((spec, talker))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_and_load_round_trip() {
        let tok = Tokenizer::train(["bonjour le forgeron", "le forgeron vend"], 300);
        let cfg = TalkConfig {
            vocab: tok.vocab_size(),
            dim: 16,
            layers: 1,
            heads: 2,
            hidden: 16,
            context: 32,
        };
        let model = TalkModel::new(cfg, 2).unwrap_or_else(|e| panic!("{e}"));
        let talker = Talker {
            tokenizer: tok,
            model,
        };
        let dir = std::env::temp_dir().join(format!("se_talk_file_{}", std::process::id()));
        let mut spec = TalkSpec {
            version: 0,
            name: "test".into(),
            base: String::new(),
            precision: Precision::I8,
            weights: String::new(),
            weights_sha256: String::new(),
            config: cfg,
            persona: Persona::default(),
            world: TalkWorld::default(),
            history: vec![],
        };
        save_talk(&dir, "talk/test.setalk", &mut spec, &talker).unwrap_or_else(|e| panic!("{e}"));
        let (back, t2) = load_talk(&dir, "talk/test.setalk").unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(back.weights, "test.setalk.bin");
        assert_eq!(t2.tokenizer, talker.tokenizer);
        let err = talker
            .model
            .params
            .iter()
            .zip(&t2.model.params)
            .fold(0.0f32, |m, (a, b)| m.max((a - b).abs()));
        // Demi-pas d'un bloc dont le plus grand poids vaut 1 (gains) : 1 / 254.
        assert!(err <= 1.0 / 254.0 + 1e-6, "erreur de quantification {err}");
        // Des jetons qui doublent à chaque fusion ne remplissent pas la mémoire.
        let mut bomb = SETALK_MAGIC.to_vec();
        bomb.extend(60_u32.to_le_bytes());
        for i in 0..60 {
            let last = if i == 0 {
                BYTE_BASE
            } else {
                BYTE_BASE + 255 + i
            };
            bomb.extend([last.to_le_bytes(), last.to_le_bytes()].concat());
        }
        let vocab = BYTE_BASE as usize + 256 + 60;
        assert!(talk_from_bytes(&bomb, TalkConfig { vocab, ..cfg }, "bombe").is_err());
        let huge = TalkConfig {
            dim: usize::MAX / 2,
            ..cfg
        };
        assert!(talk_from_bytes(&bomb, huge, "démesuré").is_err());
        // Binaire modifié → refusé.
        let w = dir.join("talk/test.setalk.bin");
        let mut bytes = std::fs::read(&w).unwrap_or_default();
        let last = bytes.len() - 1;
        bytes[last] ^= 1;
        let _ = std::fs::write(&w, bytes);
        assert!(matches!(
            load_talk(&dir, "talk/test.setalk"),
            Err(BrainError::HashMismatch { .. })
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
