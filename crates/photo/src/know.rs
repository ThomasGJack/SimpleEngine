//! Ce que montre la photo : la matière, le genre d'objet, et ce qui mérite un avertissement.

use std::sync::OnceLock;

use serde::Deserialize;

use crate::PhotoError;
use crate::nn::weights::half_to_f32;

const DIM: usize = 768;
/// Échelle des ressemblances de SigLIP 2 (`logit_scale` du modèle publié).
const SCALE: f32 = 112.67;

/// Combien de fois plus probable est une matière courante pour le genre d'objet reconnu.
const USED: f32 = 8.0;

/// Une matière proposée.
#[derive(Debug, Clone, Deserialize)]
pub struct Matter {
    /// Identifiant dans la bibliothèque des matériaux réels.
    pub id: String,
    /// Nom à proposer.
    pub name: String,
    /// Épaisseur courante, en mètres, quand un objet creux est fait de cette matière.
    #[serde(default)]
    pub wall: Option<f64>,
    /// Masse volumique estimée (kg/m³), quand la bibliothèque n'en a pas.
    #[serde(default)]
    pub density: Option<f64>,
    texts: Vec<String>,
}

/// Un genre d'objet.
#[derive(Debug, Clone, Deserialize)]
pub struct Kind {
    /// Nom.
    pub id: String,
    /// Part du volume visible qui est de la matière.
    pub fill: f64,
    /// Taille courante du plus grand côté, en mètres.
    pub size: f64,
    /// Récipient ouvert.
    #[serde(default)]
    pub hollow: bool,
    /// A le plus souvent des portes ou des tiroirs.
    #[serde(default)]
    pub doors: bool,
    /// Le plus souvent creux et fermé : son poids suit l'épaisseur de sa matière.
    #[serde(default)]
    pub cased: bool,
    /// Matières courantes de ce genre d'objet.
    #[serde(default)]
    pub made_of: Vec<String>,
    texts: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct Warning {
    id: String,
    say: String,
    texts: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct Book {
    material: Vec<Matter>,
    kind: Vec<Kind>,
    warning: Vec<Warning>,
}

/// Les phrases et leurs nombres.
#[derive(Debug)]
pub struct Knowledge {
    book: Book,
    words: Vec<f32>,
}

/// Ce qui a été reconnu.
#[derive(Debug, Clone)]
pub struct Seen {
    /// Matières, de la plus à la moins probable, avec leur probabilité.
    pub matters: Vec<(Matter, f32)>,
    /// Genres d'objet, de même.
    pub kinds: Vec<(Kind, f32)>,
    /// Avertissements, en clair.
    pub warnings: Vec<String>,
}

impl Knowledge {
    /// Les phrases livrées avec le moteur.
    ///
    /// # Errors
    /// [`PhotoError::Request`] si les deux fichiers ne vont pas ensemble.
    pub fn builtin() -> Result<&'static Self, PhotoError> {
        static BOOK: OnceLock<Result<Knowledge, String>> = OnceLock::new();
        BOOK.get_or_init(|| {
            let book: Book = toml::from_str(include_str!("../data/phrases.toml"))
                .map_err(|e| format!("phrases.toml : {e}"))?;
            let words: Vec<f32> = include_bytes!("../data/phrases.bin")
                .as_chunks::<2>()
                .0
                .iter()
                .map(|b| half_to_f32(u16::from_le_bytes(*b)))
                .collect();
            let n: usize = book.material.iter().map(|m| m.texts.len()).sum::<usize>()
                + book.kind.iter().map(|m| m.texts.len()).sum::<usize>()
                + book.warning.iter().map(|m| m.texts.len()).sum::<usize>();
            if words.len() != n * DIM {
                return Err(format!(
                    "phrases.bin a {} phrases, phrases.toml {n} : relancez tools/photo/phrases.py",
                    words.len() / DIM
                ));
            }
            Ok(Self { book, words })
        })
        .as_ref()
        .map_err(|e| PhotoError::Request(e.clone()))
    }

    /// Reconnaît, d'après ce que SigLIP a vu de chaque photo (768 nombres chacune).
    #[must_use]
    pub fn read(&self, looks: &[Vec<f32>]) -> Seen {
        // Ressemblance moyenne de chaque phrase.
        let like: Vec<f32> = self
            .words
            .as_chunks::<DIM>()
            .0
            .iter()
            .map(|w| {
                looks
                    .iter()
                    .map(|l| l.iter().zip(w).map(|(a, b)| a * b).sum::<f32>())
                    .sum::<f32>()
                    / looks.len().max(1) as f32
            })
            .collect();
        let mut at = 0;
        // Meilleure phrase de chaque entrée, puis probabilités.
        let mut group = |counts: Vec<usize>| -> Vec<f32> {
            let best: Vec<f32> = counts
                .into_iter()
                .map(|n| {
                    at += n;
                    like[at - n..at].iter().copied().fold(f32::MIN, f32::max) * SCALE
                })
                .collect();
            let top = best.iter().copied().fold(f32::MIN, f32::max);
            let all: Vec<f32> = best.iter().map(|b| (b - top).exp()).collect();
            let sum: f32 = all.iter().sum();
            all.into_iter().map(|v| v / sum).collect()
        };
        fn sorted<T: Clone>(items: &[T], p: Vec<f32>) -> Vec<(T, f32)> {
            let mut all: Vec<(T, f32)> = items.iter().cloned().zip(p).collect();
            all.sort_by(|a, b| b.1.total_cmp(&a.1));
            all
        }
        let b = &self.book;
        let mut matter = group(b.material.iter().map(|m| m.texts.len()).collect());
        let kind = group(b.kind.iter().map(|m| m.texts.len()).collect());
        // Le genre d'objet départage deux matières qui se ressemblent en photo.
        for (p, m) in matter.iter_mut().zip(&b.material) {
            let used = b
                .kind
                .iter()
                .zip(&kind)
                .filter(|(k, _)| k.made_of.contains(&m.id));
            *p *= 1.0 + (USED - 1.0) * used.map(|(_, q)| q).sum::<f32>();
        }
        let sum: f32 = matter.iter().sum();
        matter.iter_mut().for_each(|p| *p /= sum);
        let matters = sorted(&b.material, matter);
        let kinds = sorted(&b.kind, kind);
        let risk = group(b.warning.iter().map(|m| m.texts.len()).collect());
        let warnings = b
            .warning
            .iter()
            .zip(risk)
            .filter(|(w, p)| !w.id.is_empty() && *p > 0.3)
            .map(|(w, _)| w.say.clone())
            .collect();
        Seen {
            matters,
            kinds,
            warnings,
        }
    }

    /// Matières connues.
    #[must_use]
    pub fn matters(&self) -> &[Matter] {
        &self.book.material
    }

    /// Genre d'objet par son nom.
    #[must_use]
    pub fn kind(&self, id: &str) -> Option<&Kind> {
        self.book.kind.iter().find(|k| k.id == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phrases_match_their_numbers_and_the_library() {
        let k = Knowledge::builtin().unwrap();
        let library = se_matter::Library::builtin().unwrap();
        for m in k.matters() {
            // Sans masse volumique, l'objet n'aurait pas de poids.
            let real = library.material(&m.id).unwrap();
            let known = real.value(se_matter::Property::Density).or(m.density);
            assert!(known.is_some_and(|d| d > 0.0), "{}", m.id);
        }
        for (kind, m) in k
            .book
            .kind
            .iter()
            .flat_map(|o| o.made_of.iter().map(move |m| (o, m)))
        {
            assert!(k.matters().iter().any(|o| o.id == *m), "{} : {m}", kind.id);
        }
        for w in k.words.as_chunks::<DIM>().0 {
            let n: f32 = w.iter().map(|v| v * v).sum();
            assert!((n - 1.0).abs() < 0.01, "{n}");
        }
        // Une phrase se reconnaît elle-même.
        let seen = k.read(&[k.words[..DIM].to_vec()]);
        assert_eq!(seen.matters[0].0.id, "wood_english_oak");
    }
}
