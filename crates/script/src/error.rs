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
