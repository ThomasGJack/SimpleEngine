//! Une phrase : « abandonnée depuis vingt ans au bord de la mer ».

use se_ecs::WearPlace;
use serde::Serialize;

use crate::age::Shelter;

/// Ce qu'une phrase raconte d'un objet.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize)]
pub struct Story {
    /// Années passées.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub years: Option<f64>,
    /// Lieu.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub place: Option<WearPlace>,
    /// Abri.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shelter: Option<Shelter>,
    /// La peinture a déjà lâché par endroits.
    pub rusty: bool,
    /// Boue (g/m² là où elle se dépose).
    pub mud: f32,
    /// Poussière (g/m²).
    pub dust: f32,
    /// Rayures.
    pub scratches: usize,
}

impl Story {
    /// La phrase ne parle pas d'usure.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.years.is_none()
            && !self.rusty
            && self.mud == 0.0
            && self.dust == 0.0
            && self.scratches == 0
    }
}

/// Minuscules, sans accents ni ponctuation, un seul espace entre les mots et aux deux bouts.
fn plain(text: &str) -> String {
    let mut out = String::from(" ");
    for c in text.to_lowercase().chars() {
        let c = match c {
            'à' | 'â' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' => 'i',
            'ô' | 'ö' => 'o',
            'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            c if c.is_alphanumeric() || c == '.' || c == ',' => c,
            _ => ' ',
        };
        if c != ' ' || !out.ends_with(' ') {
            out.push(c);
        }
    }
    if !out.ends_with(' ') {
        out.push(' ');
    }
    out
}

/// Nombre écrit en chiffres ou en lettres (français et anglais), jusqu'à 999.
fn number(word: &str) -> Option<f64> {
    if let Ok(n) = word.trim_matches(',').replace(',', ".").parse::<f64>() {
        return n.is_finite().then_some(n);
    }
    Some(match word {
        "un" | "une" | "one" | "a" | "an" => 1.0,
        "demi" | "half" => 0.5,
        "deux" | "two" => 2.0,
        "trois" | "three" => 3.0,
        "quatre" | "four" => 4.0,
        "cinq" | "five" => 5.0,
        "six" => 6.0,
        "sept" | "seven" => 7.0,
        "huit" | "eight" => 8.0,
        "neuf" | "nine" => 9.0,
        "dix" | "ten" => 10.0,
        "onze" | "eleven" => 11.0,
        "douze" | "twelve" => 12.0,
        "quinze" | "fifteen" => 15.0,
        "vingt" | "twenty" => 20.0,
        "trente" | "thirty" => 30.0,
        "quarante" | "forty" => 40.0,
        "cinquante" | "fifty" => 50.0,
        "soixante" | "sixty" => 60.0,
        "cent" | "hundred" => 100.0,
        _ => return None,
    })
}

/// Durée citée (années) : « vingt cinq ans », « 6 mois », « un siècle », « 2.5 years ».
fn span(words: &[&str]) -> Option<f64> {
    for (i, word) in words.iter().enumerate() {
        let unit = match *word {
            "an" if i > 0 && words[i - 1] != "1" && number(words[i - 1]) == Some(1.0) => 1.0,
            "an" | "ans" | "annee" | "annees" | "year" | "years" => 1.0,
            "mois" | "month" | "months" => 1.0 / 12.0,
            "semaine" | "semaines" | "week" | "weeks" => 7.0 / 365.0,
            "jour" | "jours" | "day" | "days" => 1.0 / 365.0,
            "siecle" | "siecles" | "century" | "centuries" => 100.0,
            "decennie" | "decennies" | "decade" | "decades" => 10.0,
            _ => continue,
        };
        let mut said: Vec<f64> = Vec::new();
        for w in words[..i].iter().rev().take(6) {
            match number(w) {
                // « il y a un an » : ce « a » n'est pas un nombre.
                Some(_) if !said.is_empty() && matches!(*w, "a" | "an") => break,
                Some(n) => said.push(n),
                None if *w == "et" || *w == "and" => {}
                None => break,
            }
        }
        let found = !said.is_empty();
        let sum = said.iter().rev().fold(0.0, |sum, n| {
            // « quatre-vingts », « deux cents » : le petit devant multiplie.
            let times = (*n == 20.0 && sum == 4.0) || (*n == 100.0 && (2.0..10.0).contains(&sum));
            if times { sum * n } else { sum + n }
        });
        if found {
            return Some(sum * unit);
        }
        if *word == "decennies" || *word == "decades" {
            return Some(30.0);
        }
    }
    None
}

/// Lit une phrase en français ou en anglais.
#[must_use]
pub fn read(text: &str) -> Story {
    let text = plain(text);
    let words: Vec<&str> = text.split_whitespace().collect();
    // Un mot commence par l'une des racines.
    let word = |roots: &[&str]| words.iter().any(|w| roots.iter().any(|r| w.starts_with(r)));
    let has = |parts: &[&str]| parts.iter().any(|p| text.contains(p));

    let mut story = Story {
        years: span(&words),
        ..Story::default()
    };
    if has(&[
        " bord de mer",
        " bord de la mer",
        " la cote ",
        " plage",
        " ocean",
        " littoral",
        " port de peche",
        " seaside",
        " beach",
        " coast",
        " by the sea",
        " near the sea",
    ]) {
        story.place = Some(WearPlace::Coast);
    } else if word(&["usine", "industri", "raffinerie", "factory"]) {
        story.place = Some(WearPlace::Industry);
    } else if has(&[" ville ", " city ", " town ", " rue ", " street "]) {
        story.place = Some(WearPlace::City);
    } else if word(&[
        "campagne",
        "champ",
        "foret",
        "ferme",
        "countryside",
        "field",
        "forest",
    ]) {
        story.place = Some(WearPlace::Countryside);
    }
    if has(&[
        " dans une grange",
        " dans un hangar",
        " dans un garage",
        " sous un abri",
        " sous abri",
        " sous un toit",
        " in a barn",
        " in a garage",
        " in a shed",
        " under a roof",
        " a l abri",
    ]) {
        story.shelter = Some(Shelter::Roof);
    } else if has(&[
        " a l interieur",
        " dans une maison",
        " au grenier",
        " au musee",
        " indoors",
    ]) {
        story.shelter = Some(Shelter::Indoor);
    }
    story.rusty = word(&["rouill", "rust", "corrod", "epave", "wreck"]);
    if word(&["boue", "mud"]) {
        story.mud = 400.0;
    }
    if word(&["poussier", "dust"]) {
        story.dust = 20.0;
    }
    if word(&["raye", "rayur", "scratch", "griff"]) {
        story.scratches = 4;
    }
    let old = word(&[
        "vieil", "vieux", "ancien", "antique", "delabr", "use", "old", "aged",
    ]) || has(&[" worn "]);
    let left = word(&[
        "abandon",
        "oubli",
        "epave",
        "wreck",
        "derelict",
        "forgotten",
    ]);
    if story.years.is_none() {
        story.years = if left {
            Some(20.0)
        } else if old || story.rusty {
            Some(15.0)
        } else {
            None
        };
    }
    if left && story.scratches == 0 {
        story.scratches = 2;
    }
    story
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sentences_become_facts() {
        let s = read("abandonnée depuis vingt ans au bord de la mer");
        assert_eq!((s.years, s.place), (Some(20.0), Some(WearPlace::Coast)));
        let s = read("Une vieille voiture rouillée");
        assert_eq!((s.years, s.rusty, s.place), (Some(15.0), true, None));
        let s = read("vieillis cette grange de vingt-cinq ans");
        assert_eq!((s.years, s.shelter), (Some(25.0), None));
        let s = read("oubliée 6 mois dans un garage, couverte de poussière");
        assert_eq!((s.years, s.shelter), (Some(0.5), Some(Shelter::Roof)));
        assert!(s.dust > 0.0);
        for (text, years) in [
            ("il y a un an", 1.0),
            ("quatre-vingt-dix ans", 90.0),
            ("un siècle", 100.0),
            ("trois mois", 0.25),
            ("left for two hundred years", 200.0),
            ("soixante et onze ans", 71.0),
        ] {
            assert_eq!(read(text).years, Some(years), "{text}");
        }
    }

    #[test]
    fn a_sentence_without_wear_says_nothing() {
        for text in [
            "",
            "une voiture rouge",
            "un camion de pompiers",
            "a fast blue car",
        ] {
            assert!(read(text).is_empty(), "{text} : {:?}", read(text));
        }
    }
}
