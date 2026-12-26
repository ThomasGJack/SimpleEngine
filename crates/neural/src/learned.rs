//! Calcul appris, prêt à servir : fiche, échelle des entrées, domaine connu, réseau, base.
//!
//! Deux fichiers : `nom.selearned` (TOML, la fiche) et `nom.selearned.bin` (les nombres), liés
//! par une empreinte.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::basis::Basis;
use crate::domain::Domain;
use crate::error::NeuralError;
use crate::examples::Scaling;
use crate::mlp::{Mlp, MlpWork};

/// Version du format.
pub const LEARNED_VERSION: u32 = 1;
const MAGIC: &[u8; 8] = b"SELEARN1";

/// Fiche d'un calcul appris.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Card {
    /// Version du format.
    pub version: u32,
    /// Nom court.
    pub name: String,
    /// Calcul exact qu'il remplace.
    pub replaces: String,
    /// D'où viennent les exemples, et leur licence.
    pub data: String,
    /// Exemples appris.
    pub examples: usize,
    /// Graine : la même redonne le même fichier.
    pub seed: u64,
    /// Ce que le réseau connaît, en mots.
    pub knows: String,
    /// Unité de l'erreur.
    pub unit: String,
    /// Erreur sur des cas jamais appris : moyenne, puis valeur que 99 % ne dépassent pas.
    pub error: [f32; 2],
    /// Nombre d'entrées, couches cachées et sorties du réseau.
    pub sizes: Vec<usize>,
    /// Nombres par forme rendue ; 0 : le réseau rend directement ses sorties.
    pub shape: usize,
    /// Mesures d'ensemble surveillées par [`Learned::guard`] ; 0 : aucune.
    #[serde(default)]
    pub watched: usize,
    /// Empreinte SHA-256 des nombres.
    pub sha256: String,
}

/// Mémoire de travail d'un [`Learned`].
#[derive(Debug, Clone, Default)]
pub struct Work {
    scaled: Vec<f32>,
    net: MlpWork,
}

/// Calcul appris.
#[derive(Debug, Clone, PartialEq)]
pub struct Learned {
    /// Fiche.
    pub card: Card,
    /// Mise à l'échelle des entrées.
    pub scaling: Scaling,
    /// Situations connues.
    pub domain: Domain,
    /// Bornes de quelques mesures d'ensemble, que l'appelant suit sur processeur pour rendre la
    /// main au calcul exact sans attendre la carte graphique. Vide : rien à surveiller.
    pub guard: Domain,
    /// Réseau.
    pub net: Mlp,
    /// Base des formes ; vide si le réseau rend directement ses sorties.
    pub basis: Basis,
}

fn hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

impl Learned {
    /// Regarde `x` ; `None` si la situation est étrangère : au calcul exact de travailler. Sinon
    /// les sorties du réseau (poids de la base, s'il y en a une).
    pub fn answer<'a>(&self, x: &[f32], work: &'a mut Work) -> Option<&'a [f32]> {
        let Work { scaled, net } = work;
        self.scaling.apply(x, scaled);
        if !self.domain.knows(scaled) {
            return None;
        }
        Some(self.net.run(scaled, 1, net))
    }

    /// Nombres rangés à la suite, petit-boutistes.
    fn numbers(&self) -> Vec<u8> {
        let mut out = MAGIC.to_vec();
        let mut put = |values: &[f32]| {
            values
                .iter()
                .for_each(|v| out.extend_from_slice(&v.to_le_bytes()));
        };
        put(&self.scaling.mean);
        put(&self.scaling.scale);
        put(&self.domain.low);
        put(&self.domain.high);
        put(&[self.domain.limit]);
        put(&self.net.params());
        put(&self.basis.mean);
        put(&self.basis.axes);
        if !self.guard.low.is_empty() {
            put(&self.guard.low);
            put(&self.guard.high);
            put(&[self.guard.limit]);
        }
        out
    }

    /// Fiche et nombres prêts à écrire.
    ///
    /// # Errors
    /// Fiche impossible à écrire en TOML.
    pub fn to_files(&self) -> Result<(String, Vec<u8>), NeuralError> {
        let numbers = self.numbers();
        let card = Card {
            version: LEARNED_VERSION,
            sizes: self.net.sizes(),
            shape: self.basis.mean.len(),
            watched: self.guard.low.len(),
            sha256: hex(&numbers),
            ..self.card.clone()
        };
        let text = toml::to_string_pretty(&card).map_err(|e| NeuralError::Format {
            path: card.name.clone(),
            message: e.to_string(),
        })?;
        Ok((text, numbers))
    }

    /// Relit [`Self::to_files`].
    ///
    /// # Errors
    /// Fiche illisible, version inconnue, nombres abîmés ou d'une autre fiche.
    pub fn from_files(name: &str, card: &str, numbers: &[u8]) -> Result<Self, NeuralError> {
        let fail = |message: String| NeuralError::Format {
            path: name.to_owned(),
            message,
        };
        let card: Card = toml::from_str(card).map_err(|e| fail(e.to_string()))?;
        if card.version != LEARNED_VERSION {
            return Err(fail(format!(
                "version {} inconnue (attendue : {LEARNED_VERSION})",
                card.version
            )));
        }
        if hex(numbers) != card.sha256 {
            return Err(fail(
                "les nombres du fichier .bin ne sont pas ceux de la fiche (empreinte différente)"
                    .into(),
            ));
        }
        let body = numbers
            .strip_prefix(MAGIC)
            .ok_or_else(|| fail("signature SELEARN1 absente".into()))?;
        let all: Vec<f32> = body
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_le_bytes(*b))
            .collect();
        let (Some(&inputs), Some(&outputs)) = (card.sizes.first(), card.sizes.last()) else {
            return Err(fail("« sizes » est vide".into()));
        };
        let count: usize = (card.sizes.windows(2))
            .map(|w| w[1].saturating_mul(w[0].saturating_add(1)))
            .fold(0, usize::saturating_add);
        let mut rest = all.as_slice();
        let mut take = |n: usize| -> Result<Vec<f32>, NeuralError> {
            let (head, tail) = rest.split_at_checked(n).ok_or_else(|| {
                fail(format!(
                    "{} nombres seulement : la fiche en demande davantage",
                    all.len()
                ))
            })?;
            rest = tail;
            Ok(head.to_vec())
        };
        let scaling = Scaling {
            mean: take(inputs)?,
            scale: take(inputs)?,
        };
        let (low, high) = (take(inputs)?, take(inputs)?);
        let limit = take(1)?.first().copied().unwrap_or_default();
        let net = Mlp::from_params(&card.sizes, &take(count)?)
            .ok_or_else(|| fail("« sizes » demande au moins une entrée et une sortie".into()))?;
        let mean = take(card.shape)?;
        let axes = take(if card.shape == 0 {
            0
        } else {
            outputs.saturating_mul(card.shape)
        })?;
        let guard = if card.watched == 0 {
            Domain::default()
        } else {
            Domain {
                low: take(card.watched)?,
                high: take(card.watched)?,
                limit: take(1)?.first().copied().unwrap_or_default(),
            }
        };
        if !rest.is_empty() {
            return Err(fail(format!("{} nombres en trop", rest.len())));
        }
        Ok(Self {
            card,
            scaling,
            domain: Domain { low, high, limit },
            guard,
            net,
            basis: Basis { mean, axes },
        })
    }

    /// Fichier des nombres de la fiche `path`.
    fn numbers_path(path: &Path) -> PathBuf {
        let mut name = path.as_os_str().to_owned();
        name.push(".bin");
        name.into()
    }

    /// Écrit `path` et `path.bin`.
    ///
    /// # Errors
    /// Dossier absent ou protégé.
    pub fn save(&self, path: &Path) -> Result<(), NeuralError> {
        let (card, numbers) = self.to_files()?;
        let io = |path: &Path, source| NeuralError::Io {
            path: path.display().to_string(),
            source,
        };
        let bin = Self::numbers_path(path);
        std::fs::write(&bin, numbers).map_err(|e| io(&bin, e))?;
        std::fs::write(path, card).map_err(|e| io(path, e))
    }

    /// Lit `path` et `path.bin`.
    ///
    /// # Errors
    /// Fichier absent, ou voir [`Self::from_files`].
    pub fn load(path: &Path) -> Result<Self, NeuralError> {
        let read = |path: &Path| {
            std::fs::read(path).map_err(|source| NeuralError::Io {
                path: path.display().to_string(),
                source,
            })
        };
        let card = read(path)?;
        let numbers = read(&Self::numbers_path(path))?;
        Self::from_files(
            &path.display().to_string(),
            &String::from_utf8_lossy(&card),
            &numbers,
        )
    }
}
