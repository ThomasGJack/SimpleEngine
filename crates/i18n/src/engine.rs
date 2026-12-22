//! Textes du moteur (écran de mise à jour, réseau, menus communs, accessibilité), livrés dans
//! les 13 langues et intégrés au binaire : toujours disponibles, même sans dossier d'assets.
//!
//! Sources : `crates/i18n/locales/<code>.json`. Un jeu peut les compléter ou les surcharger
//! avec ses propres fichiers ([`Translator::merge_missing`]).

use std::path::Path;

use crate::{I18nError, LocaleFile, Translator};

/// Fichiers de langue du moteur (code, JSON).
pub const ENGINE_LOCALES: [(&str, &str); 13] = [
    ("ar", include_str!("../locales/ar.json")),
    ("de", include_str!("../locales/de.json")),
    ("en", include_str!("../locales/en.json")),
    ("es", include_str!("../locales/es.json")),
    ("fr", include_str!("../locales/fr.json")),
    ("he", include_str!("../locales/he.json")),
    ("hi", include_str!("../locales/hi.json")),
    ("it", include_str!("../locales/it.json")),
    ("ja", include_str!("../locales/ja.json")),
    ("pl", include_str!("../locales/pl.json")),
    ("pt-BR", include_str!("../locales/pt-BR.json")),
    ("ru", include_str!("../locales/ru.json")),
    ("zh-CN", include_str!("../locales/zh-CN.json")),
];

/// Lit les fichiers de langue du moteur.
///
/// # Errors
/// [`I18nError::Parse`] si un fichier intégré est invalide (bogue de build, couvert par les tests).
pub fn engine_locales() -> Result<Vec<LocaleFile>, I18nError> {
    ENGINE_LOCALES
        .iter()
        .map(|(code, json)| {
            LocaleFile::from_json(json, Path::new(&format!("se_i18n/locales/{code}.json")))
        })
        .collect()
}

/// Traducteur des textes du moteur, langue de secours `en`, langue active `language`
/// (ou `en` si elle n'est pas livrée).
///
/// # Errors
/// Voir [`engine_locales`].
pub fn engine_translator(language: &str) -> Result<Translator, I18nError> {
    let mut tr = Translator::new(engine_locales()?, "en")?;
    if tr.set_language(language).is_err() {
        tr.set_language("en")?;
    }
    Ok(tr)
}

impl Translator {
    /// Ajoute les clés de `other` absentes de ce traducteur, langue par langue (langues en plus
    /// incluses). Sert à donner les textes du moteur à un jeu sans écraser les siens.
    pub fn merge_missing(&mut self, other: &Translator) {
        for lang in other.languages() {
            let Some(source) = other.locale(&lang) else {
                continue;
            };
            let mut target = self
                .locale(&lang)
                .cloned()
                .unwrap_or_else(|| LocaleFile::new(&lang, &source.name));
            for (k, v) in &source.strings {
                target.strings.entry(k.clone()).or_insert_with(|| v.clone());
            }
            self.insert_locale(target);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SUPPORTED_LANGUAGES;

    #[test]
    fn engine_strings_cover_all_languages() {
        let tr = engine_translator("fr").unwrap();
        assert_eq!(tr.languages().len(), SUPPORTED_LANGUAGES.len());
        for lang in SUPPORTED_LANGUAGES {
            assert!(tr.locale(lang.code).is_some(), "{}", lang.code);
        }
        for cov in tr.coverage() {
            assert!(
                cov.is_complete() && cov.extra.is_empty(),
                "{} : {:?}",
                cov.language,
                cov
            );
            let native = crate::language_info(&cov.language).map(|l| l.native_name);
            assert_eq!(Some(cov.name.as_str()), native);
        }
        assert_eq!(tr.t("a11y.title"), "Accessibilité");
        assert_eq!(tr.t_count("engine.players", 0, &[]), "0 joueur");
        let mut ru = engine_translator("ru").unwrap();
        assert_eq!(ru.t_count("engine.players", 3, &[]), "3 игрока");
        assert_eq!(ru.t_count("engine.players", 5, &[]), "5 игроков");
        assert_eq!(ru.t_count("engine.players", 21, &[]), "21 игрок");
        ru.set_language("ja").unwrap();
        assert_eq!(ru.t_count("engine.players", 1, &[]), "1 人のプレイヤー");
        ru.set_language("ar").unwrap();
        assert_eq!(ru.t_count("engine.players", 3, &[]), "3 لاعبين");
        assert_eq!(ru.t_count("engine.players", 11, &[]), "11 لاعبًا");
        assert_eq!(engine_translator("xx").unwrap().language(), "en");
    }
}
