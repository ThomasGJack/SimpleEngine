//! Erreurs de `se_script`.

/// Erreurs du système de scripts. Les erreurs Luau donnent le fichier et la ligne.
#[derive(Debug, thiserror::Error)]
pub enum ScriptError {
    /// Fichier illisible.
    #[error("script « {path} » illisible : {message}")]
    Io {
        /// Chemin du script.
        path: String,
        /// Détail système.
        message: String,
    },

    /// Erreur Luau (syntaxe ou exécution), avec fichier et ligne quand ils sont connus.
    #[error("{0}")]
    Lua(String),

    /// Script demandé mais jamais chargé.
    #[error("script « {name} » non chargé ; scripts chargés : {loaded}")]
    NotLoaded {
        /// Script demandé.
        name: String,
        /// Scripts disponibles, ou « aucun ».
        loaded: String,
    },

    /// Fichier de tests Luau introuvable.
    #[error("fichier de tests « {name} » introuvable ; fichiers de tests : {available}")]
    TestFileNotFound {
        /// Fichier demandé.
        name: String,
        /// Fichiers `*.test.luau` existants, ou explication.
        available: String,
    },

    /// Chargement refusé par le filtre de l'hôte (ex. script serveur sur un client,
    /// ressource arrêtée).
    #[error("script « {name} » refusé : {reason}")]
    Denied {
        /// Script demandé.
        name: String,
        /// Raison donnée par le filtre.
        reason: String,
    },

    /// Débogueur : ligne sans instruction, aucun script arrêté…
    #[error("{0}")]
    Debug(String),

    /// Surveillance des fichiers impossible.
    #[error("surveillance du dossier « {path} » impossible : {message}")]
    Watch {
        /// Dossier surveillé.
        path: String,
        /// Détail donné par `notify`.
        message: String,
    },
}

impl From<mlua::Error> for ScriptError {
    fn from(e: mlua::Error) -> Self {
        Self::Lua(crate::log::clean_lua_error(&e))
    }
}
