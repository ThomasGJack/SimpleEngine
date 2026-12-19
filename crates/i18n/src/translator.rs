use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::I18nError;

/// Version actuelle du format des fichiers de langue.
pub const LOCALE_VERSION: u32 = 1;
/// Extension des fichiers de langue.
pub const LOCALE_EXTENSION: &str = "json";

/// Contenu d'un fichier de langue.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LocaleFile {
    /// Version du format.
    pub version: u32,
    /// Code de langue (`fr`, `en`…).
    pub language: String,
    /// Nom affiché de la langue (« Français »).
    pub name: String,
    /// Clé → texte. `{nom}` est remplacé par les arguments de [`Translator::t_args`].
    pub strings: BTreeMap<String, String>,
}

/// Toutes les langues chargées, la langue active et la langue de secours.
#[derive(Debug, Clone)]
pub struct Translator {
    locales: BTreeMap<String, LocaleFile>,
    current: String,
    fallback: String,
}

impl Translator {
    /// Construit un traducteur à partir de langues déjà lues. La langue active est `fallback`.
    ///
    /// # Errors
    /// [`I18nError::UnknownLanguage`] si `fallback` ne fait pas partie des langues.
    pub fn new(locales: Vec<LocaleFile>, fallback: &str) -> Result<Self, I18nError> {
        let locales: BTreeMap<_, _> = locales
            .into_iter()
            .map(|l| (l.language.clone(), l))
            .collect();
        let tr = Self {
            locales,
            current: fallback.to_owned(),
            fallback: fallback.to_owned(),
        };
        tr.check_language(fallback)?;
        Ok(tr)
    }

    /// Lit tous les `*.json` d'un dossier (un fichier par langue).
    ///
    /// # Errors
    /// [`I18nError`] si un fichier est illisible ou si `fallback` est absent.
    pub fn load_dir(dir: impl AsRef<Path>, fallback: &str) -> Result<Self, I18nError> {
        let dir = dir.as_ref();
        let io = |reason: String| I18nError::Io {
            path: dir.to_path_buf(),
            reason,
        };
        let mut paths: Vec<_> = std::fs::read_dir(dir)
            .map_err(|e| io(e.to_string()))?
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == LOCALE_EXTENSION))
            .collect();
        paths.sort();
        let locales = paths
            .iter()
            .map(Self::read_file)
            .collect::<Result<Vec<_>, _>>()?;
        Self::new(locales, fallback)
    }

    /// Lit un fichier de langue.
    ///
    /// # Errors
    /// [`I18nError::Io`], [`I18nError::Parse`] ou [`I18nError::Version`].
    pub fn read_file(path: impl AsRef<Path>) -> Result<LocaleFile, I18nError> {
        let path = path.as_ref();
        let text = std::fs::read_to_string(path).map_err(|e| I18nError::Io {
            path: path.to_path_buf(),
            reason: e.to_string(),
        })?;
        let file: LocaleFile = serde_json::from_str(&text).map_err(|e| I18nError::Parse {
            path: path.to_path_buf(),
            reason: e.to_string(),
        })?;
        if file.version != LOCALE_VERSION {
            return Err(I18nError::Version {
                path: path.to_path_buf(),
                found: file.version,
                expected: LOCALE_VERSION,
            });
        }
        Ok(file)
    }

    fn check_language(&self, language: &str) -> Result<(), I18nError> {
        if self.locales.contains_key(language) {
            Ok(())
        } else {
            Err(I18nError::UnknownLanguage {
                wanted: language.to_owned(),
                available: self.languages().join(", "),
            })
        }
    }

    /// Change la langue active.
    ///
    /// # Errors
    /// [`I18nError::UnknownLanguage`] avec la liste des langues chargées.
    pub fn set_language(&mut self, language: &str) -> Result<(), I18nError> {
        self.check_language(language)?;
        language.clone_into(&mut self.current);
        Ok(())
    }

    /// Passe à la langue suivante (ordre alphabétique des codes), en boucle.
    pub fn cycle_language(&mut self) {
        let langs = self.languages();
        if let Some(pos) = langs.iter().position(|l| *l == self.current)
            && let Some(next) = langs.get((pos + 1) % langs.len())
        {
            next.clone_into(&mut self.current);
        }
    }

    /// Langue active.
    #[must_use]
    pub fn language(&self) -> &str {
        &self.current
    }

    /// Nom affiché de la langue active (« Français »).
    #[must_use]
    pub fn language_name(&self) -> &str {
        self.locales
            .get(&self.current)
            .map_or(self.current.as_str(), |l| l.name.as_str())
    }

    /// Codes des langues chargées, triés.
    #[must_use]
    pub fn languages(&self) -> Vec<String> {
        self.locales.keys().cloned().collect()
    }

    /// Texte brut d'une clé, s'il existe (langue active puis secours).
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&str> {
        [&self.current, &self.fallback]
            .into_iter()
            .filter_map(|lang| self.locales.get(lang.as_str()))
            .find_map(|l| l.strings.get(key))
            .map(String::as_str)
    }

    /// Traduit une clé. Clé absente partout : renvoie la clé elle-même, visible à l'écran.
    #[must_use]
    pub fn t(&self, key: &str) -> String {
        self.get(key).unwrap_or(key).to_owned()
    }

    /// Traduit une clé et remplace chaque `{nom}` par sa valeur.
    #[must_use]
    pub fn t_args(&self, key: &str, args: &[(&str, &str)]) -> String {
        let mut text = self.t(key);
        for (name, value) in args {
            text = text.replace(&format!("{{{name}}}"), value);
        }
        text
    }

    /// Clés présentes dans la langue de secours mais absentes de `language` (pour les tests de traduction).
    #[must_use]
    pub fn missing_keys(&self, language: &str) -> Vec<String> {
        let Some(reference) = self.locales.get(&self.fallback) else {
            return Vec::new();
        };
        let have: BTreeSet<&String> = self
            .locales
            .get(language)
            .map(|l| l.strings.keys().collect())
            .unwrap_or_default();
        reference
            .strings
            .keys()
            .filter(|k| !have.contains(k))
            .cloned()
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn locale(lang: &str, pairs: &[(&str, &str)]) -> LocaleFile {
        LocaleFile {
            version: LOCALE_VERSION,
            language: lang.to_owned(),
            name: lang.to_uppercase(),
            strings: pairs
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
        }
    }

    fn sample() -> Translator {
        Translator::new(
            vec![
                locale(
                    "en",
                    &[("play", "Play"), ("quit", "Quit"), ("score", "{a} - {b}")],
                ),
                locale("fr", &[("play", "Jouer"), ("score", "{a} à {b}")]),
            ],
            "en",
        )
        .unwrap()
    }

    #[test]
    fn translate_with_fallback() {
        let mut tr = sample();
        assert_eq!(tr.t("play"), "Play");
        tr.set_language("fr").unwrap();
        assert_eq!(tr.t("play"), "Jouer");
        assert_eq!(tr.t("quit"), "Quit", "secours anglais");
        assert_eq!(tr.t("absent"), "absent");
        assert_eq!(tr.t_args("score", &[("a", "3"), ("b", "1")]), "3 à 1");
        assert_eq!(tr.missing_keys("fr"), vec!["quit".to_owned()]);
    }

    #[test]
    fn unknown_language_lists_available() {
        let mut tr = sample();
        let err = tr.set_language("de").unwrap_err().to_string();
        assert!(err.contains("« de »") && err.contains("en, fr"), "{err}");
        tr.cycle_language();
        assert_eq!(tr.language(), "fr");
        tr.cycle_language();
        assert_eq!(tr.language(), "en");
    }
}
