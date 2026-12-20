//! Erreurs du streaming de monde, lisibles par une IA : elles disent ce qui manque et ce
//! qui existe.

use std::path::PathBuf;

/// Erreur de `se_world`.
#[derive(Debug, thiserror::Error)]
pub enum WorldError {
    /// Lecture ou écriture de fichier impossible.
    #[error("impossible {action} « {path} » : {source}")]
    Io {
        /// « de lire », « d'écrire »…
        action: &'static str,
        /// Fichier concerné.
        path: PathBuf,
        /// Erreur système.
        source: std::io::Error,
    },
    /// Fichier `.seworld` ou tuile mal formé.
    #[error("fichier « {origin} » invalide : {message}")]
    Format {
        /// Fichier ou origine du texte.
        origin: String,
        /// Détail.
        message: String,
    },
    /// Version de fichier non prise en charge.
    #[error(
        "« {origin} » en version {found}, non prise en charge : ce moteur lit les versions 1 à {supported}"
    )]
    UnsupportedVersion {
        /// Fichier.
        origin: String,
        /// Version trouvée.
        found: u64,
        /// Version maximale lue.
        supported: u32,
    },
    /// Carte inconnue.
    #[error("carte « {name} » introuvable ; cartes ouvertes : {known}")]
    UnknownMap {
        /// Nom ou ID demandé.
        name: String,
        /// Cartes connues.
        known: String,
    },
    /// Instance inconnue.
    #[error("instance {id} introuvable ; instances existantes : {known}")]
    UnknownInstance {
        /// ID demandé.
        id: u32,
        /// Instances connues.
        known: String,
    },
    /// Modèle d'instance inconnu.
    #[error("modèle d'instance « {name} » introuvable dans la carte « {map} » ; modèles : {known}")]
    UnknownTemplate {
        /// Nom demandé.
        name: String,
        /// Carte qui devait le déclarer.
        map: String,
        /// Modèles déclarés.
        known: String,
    },
    /// Intérieur inconnu.
    #[error("intérieur « {name} » introuvable dans la carte « {map} » ; intérieurs : {known}")]
    UnknownInterior {
        /// Nom demandé.
        name: String,
        /// Carte.
        map: String,
        /// Intérieurs déclarés.
        known: String,
    },
    /// Source de streaming inconnue.
    #[error("source de streaming « {name} » introuvable ; sources : {known}")]
    UnknownSource {
        /// Nom demandé.
        name: String,
        /// Sources existantes.
        known: String,
    },
    /// Conflit (ID de carte, plage d'IDs, nom déjà pris…).
    #[error("{0}")]
    Conflict(String),
    /// Paramètre invalide.
    #[error("{0}")]
    Invalid(String),
}

/// Liste lisible (« aucun » si vide, 30 éléments au plus).
pub(crate) fn list<I, T>(items: I) -> String
where
    I: IntoIterator<Item = T>,
    T: std::fmt::Display,
{
    let all: Vec<String> = items.into_iter().map(|i| i.to_string()).collect();
    if all.is_empty() {
        return "aucun".to_owned();
    }
    let mut out: Vec<String> = all.iter().take(30).cloned().collect();
    if all.len() > 30 {
        out.push(format!("… ({} au total)", all.len()));
    }
    out.join(", ")
}
