//! Règles de pluriel (formes CLDR simplifiées aux nombres entiers).
//!
//! Une clé au pluriel s'écrit avec des suffixes : `items.one`, `items.few`, `items.many`,
//! `items.other` (forme obligatoire, utilisée en secours). Voir [`crate::Translator::t_count`].

use serde::{Deserialize, Serialize};

/// Catégorie de pluriel CLDR.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PluralCategory {
    /// Zéro, quand la langue le distingue (arabe).
    Zero,
    /// Singulier (« 1 joueur », en français aussi « 0 joueur »).
    One,
    /// Duel (arabe, hébreu).
    Two,
    /// Petits nombres en russe / polonais (2 à 4, 22 à 24…) et en arabe (3 à 10).
    Few,
    /// Autres nombres en russe / polonais (5 à 20, 25…) et en arabe (11 à 99).
    Many,
    /// Forme générale (obligatoire).
    Other,
}

impl PluralCategory {
    /// Suffixe de clé : `zero`, `one`, `two`, `few`, `many`, `other`.
    #[must_use]
    pub fn suffix(self) -> &'static str {
        match self {
            Self::Zero => "zero",
            Self::One => "one",
            Self::Two => "two",
            Self::Few => "few",
            Self::Many => "many",
            Self::Other => "other",
        }
    }
}

/// Catégories utilisées par une langue (pour vérifier qu'une traduction est complète).
#[must_use]
pub fn plural_categories(language: &str) -> &'static [PluralCategory] {
    use PluralCategory::{Few, Many, One, Other, Two, Zero};
    match base(language) {
        "ja" | "zh" | "ko" => &[Other],
        "ar" => &[Zero, One, Two, Few, Many, Other],
        "he" => &[One, Two, Other],
        "ru" | "uk" | "pl" => &[One, Few, Many, Other],
        _ => &[One, Other],
    }
}

fn base(language: &str) -> &str {
    language.split(['-', '_']).next().unwrap_or(language)
}

/// Catégorie de pluriel de `n` dans `language` (code `fr`, `pt-BR`…).
#[must_use]
pub fn plural_category(language: &str, n: u64) -> PluralCategory {
    use PluralCategory::{Few, Many, One, Other, Two, Zero};
    let (m10, m100) = (n % 10, n % 100);
    match base(language) {
        // Pas de pluriel grammatical.
        "ja" | "zh" | "ko" => Other,
        "ar" => match (n, m100) {
            (0, _) => Zero,
            (1, _) => One,
            (2, _) => Two,
            (_, 3..=10) => Few,
            (_, 11..=99) => Many,
            _ => Other,
        },
        "he" => match n {
            1 => One,
            2 => Two,
            _ => Other,
        },
        // 0 et 1 au singulier (CLDR : fr, pt « i = 0,1 », hi « i = 0 »).
        "fr" | "pt" | "hi" => {
            if n <= 1 {
                One
            } else {
                Other
            }
        }
        "ru" | "uk" => {
            if m10 == 1 && m100 != 11 {
                One
            } else if (2..=4).contains(&m10) && !(12..=14).contains(&m100) {
                Few
            } else {
                Many
            }
        }
        "pl" => {
            if n == 1 {
                One
            } else if (2..=4).contains(&m10) && !(12..=14).contains(&m100) {
                Few
            } else {
                Many
            }
        }
        // en, de, es, it et la plupart des langues européennes.
        _ => {
            if n == 1 {
                One
            } else {
                Other
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::PluralCategory::{Few, Many, One, Other, Two, Zero};
    use super::*;

    #[test]
    fn rules_by_language() {
        assert_eq!(plural_category("fr", 0), One);
        assert_eq!(plural_category("fr", 1), One);
        assert_eq!(plural_category("fr", 2), Other);
        assert_eq!(plural_category("en", 0), Other);
        assert_eq!(plural_category("en", 1), One);
        assert_eq!(plural_category("de", 1), One);
        assert_eq!(plural_category("pt-BR", 0), One);
        assert_eq!(plural_category("ja", 1), Other);
        assert_eq!(plural_category("zh-CN", 5), Other);
        let ru: Vec<_> = [1, 2, 5, 11, 12, 21, 22, 25, 111, 104]
            .iter()
            .map(|n| plural_category("ru", *n))
            .collect();
        assert_eq!(ru, [One, Few, Many, Many, Many, One, Few, Many, Many, Few]);
        let pl: Vec<_> = [1, 2, 5, 12, 21, 22, 25]
            .iter()
            .map(|n| plural_category("pl", *n))
            .collect();
        assert_eq!(pl, [One, Few, Many, Many, Many, Few, Many]);
        let ar: Vec<_> = [0, 1, 2, 3, 10, 11, 99, 100, 102, 103, 111]
            .iter()
            .map(|n| plural_category("ar", *n))
            .collect();
        assert_eq!(
            ar,
            [
                Zero, One, Two, Few, Few, Many, Many, Other, Other, Few, Many
            ]
        );
        assert_eq!(plural_category("hi", 0), One);
        assert_eq!(plural_category("he", 2), Two);
        assert_eq!(plural_categories("pl").len(), 4);
        assert_eq!(plural_categories("ja"), &[Other]);
    }
}
