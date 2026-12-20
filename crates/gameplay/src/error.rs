//! Erreurs du gameplay, rédigées pour être comprises par une IA : ce qui manque et ce qui existe.

use thiserror::Error;

/// Erreur d'une action de gameplay. Aucune action en erreur ne modifie le monde.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum GameplayError {
    /// Argument manquant ou mal typé.
    #[error("argument « {name} » manquant ou invalide : {expected}")]
    BadArgument {
        /// Nom de l'argument.
        name: String,
        /// Ce qui est attendu.
        expected: String,
    },
    /// Entité inexistante.
    #[error("entité {id} introuvable")]
    NoEntity {
        /// ID demandé.
        id: u64,
    },
    /// Composant absent d'une entité.
    #[error("l'entité {id} n'a pas de composant « {component} » ({hint})")]
    MissingComponent {
        /// Entité.
        id: u64,
        /// Composant attendu.
        component: String,
        /// Comment l'ajouter.
        hint: String,
    },
    /// Identifiant inconnu dans les données (objet, recette, quête…).
    #[error("{kind} « {id} » inconnu(e) ; existant(e)s : {known}")]
    Unknown {
        /// Genre (objet, recette…).
        kind: String,
        /// Identifiant demandé.
        id: String,
        /// Identifiants existants.
        known: String,
    },
    /// Action refusée par une règle du jeu (pas assez d'objets, de place, d'argent…).
    #[error("{0}")]
    Refused(String),
    /// Fichier de données illisible.
    #[error("données « {path} » : {message}")]
    Data {
        /// Fichier.
        path: String,
        /// Détail.
        message: String,
    },
}

impl GameplayError {
    /// Raccourci pour [`GameplayError::Refused`].
    pub fn refused(message: impl Into<String>) -> Self {
        Self::Refused(message.into())
    }

    /// Raccourci pour [`GameplayError::BadArgument`].
    pub fn arg(name: &str, expected: &str) -> Self {
        Self::BadArgument {
            name: name.to_owned(),
            expected: expected.to_owned(),
        }
    }

    /// Identifiant inconnu, avec la liste des identifiants existants (30 au plus).
    pub fn unknown<'a>(kind: &str, id: &str, known: impl IntoIterator<Item = &'a String>) -> Self {
        let mut list: Vec<&str> = known.into_iter().map(String::as_str).take(31).collect();
        let more = list.len() > 30;
        list.truncate(30);
        let mut known = if list.is_empty() {
            "aucun".to_owned()
        } else {
            list.join(", ")
        };
        if more {
            known.push_str(", …");
        }
        Self::Unknown {
            kind: kind.to_owned(),
            id: id.to_owned(),
            known,
        }
    }
}

/// Résultat des actions de gameplay.
pub type GameResult<T> = Result<T, GameplayError>;
