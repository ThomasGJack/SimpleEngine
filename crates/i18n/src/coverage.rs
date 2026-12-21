//! Rapport de couverture des traductions : clés manquantes, en trop, arguments `{…}` oubliés,
//! formes de pluriel absentes. Sert aux tests (100 % exigé) et à l'IA qui traduit via MCP.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use crate::LocaleFile;
use crate::plural::{PluralCategory, plural_categories};

/// Arguments `{nom}` d'un texte.
#[must_use]
pub fn placeholders(text: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut rest = text;
    while let Some(start) = rest.find('{') {
        let after = &rest[start + 1..];
        let Some(end) = after.find('}') else { break };
        let name = &after[..end];
        if !name.is_empty()
            && name
                .chars()
                .all(|c| c.is_alphanumeric() || c == '_' || c == '-')
        {
            out.insert(name.to_owned());
        }
        rest = &after[end + 1..];
    }
    out
}

const PLURAL_SUFFIXES: [&str; 4] = ["one", "few", "many", "other"];

/// Clé de base d'une forme de pluriel (`items.few` → `items`), si c'en est une.
fn plural_base(key: &str) -> Option<&str> {
    let (base, suffix) = key.rsplit_once('.')?;
    PLURAL_SUFFIXES.contains(&suffix).then_some(base)
}

/// Une clé attendue dans une langue, avec le texte source de référence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RequiredKey {
    /// Clé attendue (avec suffixe de pluriel le cas échéant).
    pub key: String,
    /// Texte source (langue de référence) à traduire.
    pub source: String,
    /// Note de contexte pour le traducteur (champ `context` de la langue de référence).
    pub context: Option<String>,
    /// Arguments `{…}` à garder tels quels.
    pub placeholders: Vec<String>,
}

/// Clés attendues dans `language` d'après la langue de référence (formes de pluriel adaptées).
#[must_use]
pub fn required_keys(reference: &LocaleFile, language: &str) -> Vec<RequiredKey> {
    let plural_bases: BTreeSet<&str> = reference
        .strings
        .keys()
        .filter_map(|k| plural_base(k))
        .filter(|b| reference.strings.contains_key(&format!("{b}.other")))
        .collect();
    let context = |key: &str, base: Option<&str>| {
        reference
            .context
            .get(key)
            .or_else(|| base.and_then(|b| reference.context.get(b)))
            .cloned()
    };
    let make = |key: String, source: &str, base: Option<&str>| RequiredKey {
        context: context(&key, base),
        placeholders: placeholders(source).into_iter().collect(),
        source: source.to_owned(),
        key,
    };
    let mut out = Vec::new();
    for (key, text) in &reference.strings {
        if plural_base(key).is_some_and(|b| plural_bases.contains(b)) {
            continue;
        }
        out.push(make(key.clone(), text, None));
    }
    for base in plural_bases {
        for cat in plural_categories(language) {
            let key = format!("{base}.{}", cat.suffix());
            // Source : même forme dans la référence si elle existe, sinon `other`.
            let source = reference
                .strings
                .get(&key)
                .or_else(|| {
                    let one = (*cat == PluralCategory::One).then(|| format!("{base}.one"));
                    one.and_then(|k| reference.strings.get(&k))
                })
                .or_else(|| reference.strings.get(&format!("{base}.other")))
                .map_or("", String::as_str);
            out.push(make(key, source, Some(base)));
        }
    }
    out.sort_by(|a, b| a.key.cmp(&b.key));
    out
}

/// Couverture d'une langue.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LanguageCoverage {
    /// Code de langue.
    pub language: String,
    /// Nom affiché.
    pub name: String,
    /// Clés attendues.
    pub total: usize,
    /// Clés traduites (présentes, arguments corrects).
    pub translated: usize,
    /// Pourcentage traduit (0 à 100).
    pub percent: f64,
    /// Clés attendues absentes.
    pub missing: Vec<String>,
    /// Clés présentes mais inconnues de la référence (fautes de frappe, clés supprimées).
    pub extra: Vec<String>,
    /// Clé → arguments attendus mais absents ou inattendus (ex. « {player} manquant »).
    pub placeholder_errors: BTreeMap<String, String>,
}

impl LanguageCoverage {
    /// Vrai si tout est traduit, sans erreur d'argument.
    #[must_use]
    pub fn is_complete(&self) -> bool {
        self.missing.is_empty() && self.placeholder_errors.is_empty()
    }
}

/// Couverture de `locale` par rapport à `reference`.
#[must_use]
pub fn language_coverage(reference: &LocaleFile, locale: &LocaleFile) -> LanguageCoverage {
    let required = required_keys(reference, &locale.language);
    let required_set: BTreeSet<&str> = required.iter().map(|r| r.key.as_str()).collect();
    let mut missing = Vec::new();
    let mut placeholder_errors = BTreeMap::new();
    for req in &required {
        match locale.strings.get(&req.key) {
            None => missing.push(req.key.clone()),
            Some(text) => {
                let want: BTreeSet<String> = req.placeholders.iter().cloned().collect();
                let have = placeholders(text);
                if want != have {
                    let absent: Vec<_> =
                        want.difference(&have).map(|p| format!("{{{p}}}")).collect();
                    let unknown: Vec<_> =
                        have.difference(&want).map(|p| format!("{{{p}}}")).collect();
                    let mut msg = Vec::new();
                    if !absent.is_empty() {
                        msg.push(format!("manquant : {}", absent.join(", ")));
                    }
                    if !unknown.is_empty() {
                        msg.push(format!("inconnu : {}", unknown.join(", ")));
                    }
                    placeholder_errors.insert(req.key.clone(), msg.join(" ; "));
                }
            }
        }
    }
    let extra = locale
        .strings
        .keys()
        .filter(|k| !required_set.contains(k.as_str()))
        // Une forme de pluriel en plus (ex. `.few` en français) n'est pas une erreur.
        .filter(|k| {
            plural_base(k).is_none_or(|b| !required_set.contains(format!("{b}.other").as_str()))
        })
        .cloned()
        .collect();
    let total = required.len();
    let translated = total - missing.len() - placeholder_errors.len();
    LanguageCoverage {
        language: locale.language.clone(),
        name: locale.name.clone(),
        total,
        translated,
        percent: if total == 0 {
            100.0
        } else {
            (translated as f64 * 1000.0 / total as f64).round() / 10.0
        },
        missing,
        extra,
        placeholder_errors,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(lang: &str, pairs: &[(&str, &str)]) -> LocaleFile {
        LocaleFile {
            version: crate::LOCALE_VERSION,
            language: lang.to_owned(),
            name: lang.to_owned(),
            strings: pairs
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
            context: BTreeMap::new(),
        }
    }

    #[test]
    fn placeholders_and_plurals() {
        assert_eq!(
            placeholders("{a} gagne contre {b} {} {pas fini"),
            ["a".to_owned(), "b".to_owned()].into()
        );
        let en = file(
            "en",
            &[
                ("hello", "Hello {name}"),
                ("items.one", "{count} item"),
                ("items.other", "{count} items"),
            ],
        );
        let ru_keys: Vec<_> = required_keys(&en, "ru")
            .into_iter()
            .map(|r| r.key)
            .collect();
        assert_eq!(
            ru_keys,
            [
                "hello",
                "items.few",
                "items.many",
                "items.one",
                "items.other"
            ]
        );
        let ja = file(
            "ja",
            &[
                ("hello", "こんにちは {nom}"),
                ("items.other", "{count} 個"),
                ("old", "x"),
            ],
        );
        let cov = language_coverage(&en, &ja);
        assert_eq!(cov.total, 2);
        assert_eq!(cov.translated, 1);
        assert!(cov.placeholder_errors["hello"].contains("{name}"));
        assert_eq!(cov.extra, ["old"]);
        assert!((cov.percent - 50.0).abs() < 1e-9);
        let fr = file(
            "fr",
            &[
                ("hello", "Bonjour {name}"),
                ("items.one", "{count} objet"),
                ("items.other", "{count} objets"),
                ("items.few", "inutile"),
            ],
        );
        let cov = language_coverage(&en, &fr);
        assert!(cov.is_complete() && cov.extra.is_empty(), "{cov:?}");
    }
}
