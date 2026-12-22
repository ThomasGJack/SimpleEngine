use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::I18nError;
use crate::coverage::{LanguageCoverage, language_coverage};
use crate::format::{format_integer, format_number, format_percent};
use crate::plural::plural_category;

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
    /// Pluriel : `clé.one`, `clé.few`, `clé.many`, `clé.other` (voir [`Translator::t_count`]).
    pub strings: BTreeMap<String, String>,
    /// Clé → note de contexte pour le traducteur (humain ou IA) : où le texte apparaît, longueur
    /// maximale, ton… Facultatif, en général dans la langue de référence.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub context: BTreeMap<String, String>,
}

impl LocaleFile {
    /// Fichier vide pour une langue.
    #[must_use]
    pub fn new(language: &str, name: &str) -> Self {
        Self {
            version: LOCALE_VERSION,
            language: language.to_owned(),
            name: name.to_owned(),
            strings: BTreeMap::new(),
            context: BTreeMap::new(),
        }
    }

    /// Lit un fichier de langue depuis du texte JSON (`origin` pour les messages).
    ///
    /// # Errors
    /// [`I18nError::Parse`] ou [`I18nError::Version`].
    pub fn from_json(text: &str, origin: &Path) -> Result<Self, I18nError> {
        let text = text.trim_start_matches('\u{feff}');
        let file: Self = serde_json::from_str(text).map_err(|e| I18nError::Parse {
            path: origin.to_path_buf(),
            reason: e.to_string(),
        })?;
        if file.version != LOCALE_VERSION {
            return Err(I18nError::Version {
                path: origin.to_path_buf(),
                found: file.version,
                expected: LOCALE_VERSION,
            });
        }
        Ok(file)
    }

    /// Texte JSON indenté (avec retour à la ligne final).
    #[must_use]
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default() + "\n"
    }
}

/// Toutes les langues chargées, la langue active et la langue de secours.
#[derive(Debug, Clone)]
pub struct Translator {
    locales: BTreeMap<String, LocaleFile>,
    current: String,
    fallback: String,
    revision: u64,
}

/// Numéro d'un état jamais vu, unique dans le programme.
fn next_revision() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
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
            revision: next_revision(),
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
        LocaleFile::from_json(&text, path)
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
        self.revision = next_revision();
        Ok(())
    }

    /// Passe à la langue suivante, en boucle : ordre des langues livrées
    /// ([`crate::SUPPORTED_LANGUAGES`] : fr, en, es…), puis les autres par code.
    pub fn cycle_language(&mut self) {
        self.cycle_language_by(1);
    }

    /// Avance de `step` langues (négatif : en arrière), en boucle (voir [`Self::cycle_language`]).
    pub fn cycle_language_by(&mut self, step: i32) {
        let langs = self.languages_in_menu_order();
        let n = langs.len() as i32;
        if let Some(pos) = langs.iter().position(|l| *l == self.current)
            && let Some(next) = langs.get(((pos as i32 + step).rem_euclid(n.max(1))) as usize)
        {
            next.clone_into(&mut self.current);
            self.revision = next_revision();
        }
    }

    /// Codes des langues chargées dans l'ordre des menus (langues livrées d'abord).
    #[must_use]
    pub fn languages_in_menu_order(&self) -> Vec<String> {
        let rank = |code: &str| {
            crate::SUPPORTED_LANGUAGES
                .iter()
                .position(|l| l.code == code)
                .unwrap_or(usize::MAX)
        };
        let mut langs = self.languages();
        langs.sort_by(|a, b| rank(a).cmp(&rank(b)).then_with(|| a.cmp(b)));
        langs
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

    /// Change à chaque modification (langue, textes, fichiers relus) : évite de redonner les
    /// mêmes textes à l'interface à chaque image.
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Tous les textes de la langue active, complétés par la langue de secours.
    #[must_use]
    pub fn strings(&self) -> std::collections::BTreeMap<String, String> {
        let mut out = std::collections::BTreeMap::new();
        for lang in [&self.fallback, &self.current] {
            if let Some(l) = self.locales.get(lang.as_str()) {
                out.extend(l.strings.iter().map(|(k, v)| (k.clone(), v.clone())));
            }
        }
        out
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

    /// Traduit une clé au pluriel selon `count` et la langue active : cherche `clé.one`,
    /// `clé.few`, `clé.many` (selon les règles de la langue) puis `clé.other`, puis `clé`.
    /// `{count}` est remplacé par le nombre formaté (séparateurs de la langue).
    #[must_use]
    pub fn t_count(&self, key: &str, count: u64, args: &[(&str, &str)]) -> String {
        let category = plural_category(&self.current, count);
        let candidates = [
            format!("{key}.{}", category.suffix()),
            format!("{key}.other"),
            key.to_owned(),
        ];
        let text = candidates
            .iter()
            .find_map(|k| self.get(k))
            .unwrap_or(key)
            .to_owned();
        let n = format_integer(&self.current, i64::try_from(count).unwrap_or(i64::MAX));
        let mut text = text.replace("{count}", &n);
        for (name, value) in args {
            text = text.replace(&format!("{{{name}}}"), value);
        }
        text
    }

    /// Nombre formaté dans la langue active.
    #[must_use]
    pub fn number(&self, value: f64, decimals: usize) -> String {
        format_number(&self.current, value, decimals)
    }

    /// Pourcentage formaté dans la langue active (0.5 → « 50 % »).
    #[must_use]
    pub fn percent(&self, fraction: f64) -> String {
        format_percent(&self.current, fraction)
    }

    /// Langue de secours (référence des traductions).
    #[must_use]
    pub fn fallback(&self) -> &str {
        &self.fallback
    }

    /// Fichier d'une langue chargée.
    #[must_use]
    pub fn locale(&self, language: &str) -> Option<&LocaleFile> {
        self.locales.get(language)
    }

    /// Ajoute ou remplace une langue entière.
    pub fn insert_locale(&mut self, locale: LocaleFile) {
        self.locales.insert(locale.language.clone(), locale);
        self.revision = next_revision();
    }

    /// Écrit le texte d'une clé dans une langue chargée.
    ///
    /// # Errors
    /// [`I18nError::UnknownLanguage`].
    pub fn set_string(&mut self, language: &str, key: &str, text: &str) -> Result<(), I18nError> {
        self.check_language(language)?;
        if let Some(l) = self.locales.get_mut(language) {
            l.strings.insert(key.to_owned(), text.to_owned());
            self.revision = next_revision();
        }
        Ok(())
    }

    /// Couverture de chaque langue par rapport à la langue de secours.
    #[must_use]
    pub fn coverage(&self) -> Vec<LanguageCoverage> {
        let Some(reference) = self.locales.get(&self.fallback) else {
            return Vec::new();
        };
        self.locales
            .values()
            .map(|l| language_coverage(reference, l))
            .collect()
    }

    /// Clés attendues (pluriels adaptés à la langue) absentes de `language`.
    #[must_use]
    pub fn missing_keys(&self, language: &str) -> Vec<String> {
        let Some(reference) = self.locales.get(&self.fallback) else {
            return Vec::new();
        };
        self.locales
            .get(language)
            .map(|l| language_coverage(reference, l).missing)
            .unwrap_or_else(|| reference.strings.keys().cloned().collect())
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
            context: BTreeMap::new(),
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
