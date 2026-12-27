//! Une phrase, en français ou en anglais, donne une recette.

use crate::math::scramble;
use crate::recipe::{Recipe, Season, TreeError};
use crate::species::{TREES, TreeKind};

/// Minuscules, sans accent, un mot par case, sans pluriel.
fn words(text: &str) -> Vec<String> {
    let plain: String = text
        .to_lowercase()
        .replace('œ', "oe")
        .chars()
        .map(|c| match c {
            'à' | 'â' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' => 'i',
            'ô' | 'ö' => 'o',
            'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            '.' | ',' if text.chars().any(|c| c.is_ascii_digit()) => '.',
            c if c.is_alphanumeric() => c,
            _ => ' ',
        })
        .collect();
    plain
        .split_whitespace()
        .map(|w| w.trim_matches('.').to_owned())
        .filter(|w| !w.is_empty())
        .collect()
}

fn singular(word: &str) -> &str {
    if word.len() > 3 {
        word.trim_end_matches(['s', 'x'])
    } else {
        word
    }
}

/// Un des débuts de mot est-il dans la phrase ?
fn has(words: &[String], starts: &[&str]) -> bool {
    words
        .iter()
        .any(|w| starts.iter().any(|s| w.starts_with(s)))
}

/// Un des mots entiers est-il dans la phrase ?
fn says(words: &[String], whole: &[&str]) -> bool {
    words
        .iter()
        .any(|w| whole.contains(&singular(w)) || whole.contains(&w.as_str()))
}

/// Nombre suivi d'une des unités (« 12 m », « 80 ans », « 80-year »).
fn measure(words: &[String], units: &[&str]) -> Option<f32> {
    words.iter().enumerate().find_map(|(i, w)| {
        let end = w
            .find(|c: char| !c.is_ascii_digit() && c != '.')
            .unwrap_or(w.len());
        let value: f32 = w[..end].parse().ok()?;
        let unit = if end < w.len() {
            &w[end..]
        } else {
            words.get(i + 1)?.as_str()
        };
        units
            .iter()
            .any(|u| singular(unit) == *u || unit == *u)
            .then_some(value)
    })
}

/// Espèce nommée dans la phrase.
fn species(words: &[String]) -> Option<&'static TreeKind> {
    // « pomme de pin » n'est pas un pommier, « red pine » n'est pas un sapin : le mot entier.
    if words
        .windows(2)
        .any(|w| w[0] == "christmas" && w[1].starts_with("tree"))
    {
        return TREES.iter().find(|t| t.name == "fir");
    }
    words.iter().find_map(|w| {
        TREES
            .iter()
            .find(|t| t.words.contains(&singular(w)) || t.words.contains(&w.as_str()))
    })
}

impl Recipe {
    /// Lit une phrase : « un vieux sapin enneigé », « a young birch bent by the wind ».
    ///
    /// Ce qui n'est pas dit prend une valeur crédible. Sans `seed`, la graine vient de la phrase.
    ///
    /// # Errors
    /// Aucune espèce reconnue.
    pub fn from_phrase(phrase: &str, seed: Option<u64>) -> Result<Self, TreeError> {
        let words = words(phrase);
        let kind = species(&words).ok_or_else(|| TreeError::NoSpecies(phrase.trim().to_owned()))?;
        let seed = seed.unwrap_or_else(|| {
            let mix = |h: u64, b: u8| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
            // Les accents et les majuscules ne changent pas l'arbre. Les nombres d'un fichier JSON
            // restent exacts jusqu'à 2^53.
            scramble(words.join(" ").bytes().fold(0xcbf2_9ce4_8422_2325, mix)) >> 32
        });
        let mut recipe = Self::new(kind.name, seed)?;
        phrase.trim().clone_into(&mut recipe.phrase);

        let [young, adult, old] = kind.ages;
        if has(
            &words,
            &[
                "centenaire",
                "centuries",
                "ancient",
                "millenaire",
                "venerable",
            ],
        ) {
            recipe.age = (old * 1.25).max(100.0).min(kind.oldest);
        } else if says(
            &words,
            &[
                "vieux", "vieil", "vieille", "vieu", "old", "age", "agee", "aged",
            ],
        ) {
            recipe.age = old;
        } else if has(
            &words,
            &["pousse", "sapling", "arbrisseau", "arbuste", "seedling"],
        ) {
            recipe.age = (young * 0.45).max(3.0);
        } else if says(
            &words,
            &["jeune", "young", "petit", "petite", "small", "little"],
        ) {
            recipe.age = young;
        } else if says(
            &words,
            &[
                "grand", "grande", "immense", "enorme", "big", "tall", "huge", "giant", "geant",
            ],
        ) {
            recipe.age = (adult + old) * 0.5;
        }
        if let Some(years) = measure(&words, &["an", "ans", "annee", "year", "yr", "yrs"]) {
            recipe.age = years.clamp(1.0, kind.oldest);
        }
        if let Some(meters) = measure(&words, &["m", "metre", "meter"]) {
            recipe.height = Some(meters.clamp(0.3, 120.0));
        }

        let snowy = has(&words, &["enneig", "neige", "snow"]);
        recipe.season = if has(&words, &["automn", "autumn", "fall"]) {
            Season::Autumn
        } else if has(
            &words,
            &[
                "printemps",
                "printan",
                "spring",
                "fleuri",
                "blossom",
                "bloom",
            ],
        ) || says(&words, &["fleur", "flower"])
        {
            Season::Spring
        } else if snowy
            || has(&words, &["hiver", "winter", "givr", "denud", "leafless"])
            || says(&words, &["nu", "bare"])
        {
            Season::Winter
        } else {
            Season::Summer
        };
        if snowy {
            recipe.snow = if has(
                &words,
                &["legerement", "peu", "lightly", "saupoudr", "dusted"],
            ) {
                4.0
            } else if has(
                &words,
                &[
                    "tres", "lourd", "charge", "croul", "heav", "beaucoup", "laden", "epais",
                ],
            ) {
                40.0
            } else {
                20.0
            };
            if let Some(cm) = measure(&words, &["cm", "centimetre", "centimeter"]) {
                recipe.snow = cm.clamp(0.0, 100.0);
            }
        }

        if says(&words, &["mort", "morte", "dead"]) {
            recipe.health = 0.0;
        } else if has(
            &words,
            &["malade", "sick", "mourant", "dying", "deperi", "diseased"],
        ) {
            recipe.health = 0.35;
        } else if has(
            &words,
            &["fatigu", "chetif", "weak", "abime", "sec", "dry", "drought"],
        ) {
            recipe.health = 0.6;
        }

        let windy = has(&words, &["vent", "wind"]);
        if has(
            &words,
            &[
                "pench", "bent", "leaning", "courb", "tordu", "twisted", "incline", "battu",
                "swept",
            ],
        ) {
            recipe.wind = 0.7;
        } else if windy {
            recipe.wind = 0.45;
        }
        if recipe.wind > 0.0 {
            let from = |w: &[&str]| says(&words, w);
            recipe.wind_from = if from(&["nord", "north"]) {
                0.0
            } else if from(&["est", "east"]) {
                90.0
            } else if from(&["sud", "south"]) {
                180.0
            } else {
                // Vent d'ouest, le plus courant en Europe.
                270.0
            };
        }
        recipe.validate()?;
        Ok(recipe)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Recipe {
        Recipe::from_phrase(text, None).unwrap()
    }

    #[test]
    fn the_roadmap_phrases_are_understood() {
        let fir = read("un vieux sapin enneigé");
        assert_eq!((fir.species.as_str(), fir.season), ("fir", Season::Winter));
        assert!(fir.age >= 140.0 && fir.snow > 10.0 && fir.wind == 0.0);
        assert_eq!(read("un sapin sous 35 cm de neige").snow, 35.0);
        let birch = read("un jeune bouleau penché par le vent");
        assert_eq!(birch.species, "birch");
        assert!(birch.age <= 15.0 && birch.wind > 0.5 && birch.snow == 0.0);
        let english = read("a young birch bent by the wind");
        assert_eq!((english.age, english.wind), (birch.age, birch.wind));
    }

    #[test]
    fn every_species_is_known_in_both_languages_and_in_plural() {
        for kind in &TREES {
            for word in kind.words {
                assert_eq!(read(&format!("un {word}")).species, kind.name, "{word}");
                assert_eq!(read(&format!("des {word}s")).species, kind.name, "{word}");
            }
            assert_eq!(read(&format!("un {}", kind.label)).species, kind.name);
        }
    }

    #[test]
    fn numbers_seasons_and_health() {
        let r = read("Un chêne mort de 80 ans et 12,5 m en automne");
        assert_eq!((r.age, r.height, r.health), (80.0, Some(12.5), 0.0));
        assert_eq!(r.season, Season::Autumn);
        assert_eq!(read("pommier en fleurs").season, Season::Spring);
        assert_eq!(read("a 30-year-old maple").age, 30.0);
    }

    #[test]
    fn a_plain_request_is_credible_and_an_unknown_one_lists_the_trees() {
        let r = read("un chêne");
        assert_eq!((r.season, r.health, r.snow), (Season::Summer, 1.0, 0.0));
        let e = Recipe::from_phrase("une licorne", None)
            .unwrap_err()
            .to_string();
        assert!(e.contains("oak") && e.contains("fir"), "{e}");
    }

    #[test]
    fn accents_do_not_change_the_tree() {
        assert_eq!(read("Un Vieux Chêne").seed, read("un vieux chene").seed);
        assert_ne!(read("un vieux chene").seed, read("un jeune chene").seed);
    }
}
