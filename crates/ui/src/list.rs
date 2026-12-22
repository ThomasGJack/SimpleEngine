//! Liste des écrans d'un jeu, pour qui ne peut pas lire son dossier (navigateur).

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::{ACCESSIBILITY_FILE, SEUI_EXTENSION, THEME_FILE};

/// Fichier de la liste, dans les assets de la page.
pub const SCREEN_LIST_FILE: &str = "ui/ecrans.json";

/// Fichiers d'interface d'un jeu, relatifs à ses assets.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScreenList {
    /// Version du format (1).
    pub version: u32,
    /// Écrans `.seui`.
    pub screens: Vec<String>,
    /// Thème du projet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme: Option<String>,
    /// Accessibilité choisie par le projet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accessibility: Option<String>,
}

impl ScreenList {
    /// Fichiers d'interface du dossier `assets`.
    #[must_use]
    pub fn of(assets: &Path) -> Self {
        let mut screens = Vec::new();
        let mut stack = vec![assets.join("ui")];
        while let Some(dir) = stack.pop() {
            for path in std::fs::read_dir(&dir)
                .into_iter()
                .flatten()
                .filter_map(|e| Some(e.ok()?.path()))
            {
                if path.is_dir() {
                    stack.push(path);
                } else if path.extension().is_some_and(|e| e == SEUI_EXTENSION)
                    && let Ok(relative) = path.strip_prefix(assets)
                {
                    screens.push(relative.to_string_lossy().replace('\\', "/"));
                }
            }
        }
        screens.sort();
        let present = |file: String| assets.join(&file).is_file().then_some(file);
        Self {
            version: 1,
            screens,
            theme: present(format!("ui/{THEME_FILE}")),
            accessibility: present(ACCESSIBILITY_FILE.to_owned()),
        }
    }

    /// Tous les fichiers de la liste.
    pub fn files(&self) -> impl Iterator<Item = &String> {
        self.screens
            .iter()
            .chain(&self.theme)
            .chain(&self.accessibility)
    }

    /// Rien à montrer.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.screens.is_empty()
    }
}
