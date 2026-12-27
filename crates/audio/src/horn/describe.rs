//! Une phrase donne un avertisseur : « klaxon de camion très grave », « sirène de paquebot »,
//! « klaxon de voiture batterie faible », « corne à air trois notes 440 Hz ».

use super::design::{HORN_PRESETS, Horn, HornKind, HornNote, MAX_NOTES};

/// Mots qui désignent un avertisseur prêt ; le premier trouvé décide.
const FAMILIES: [(&str, &[&str]); 7] = [
    (
        "ancien",
        &[
            "ancien",
            "ancienne",
            "vieille voiture",
            "tacot",
            "1910",
            "1920",
            "1930",
            "annees 20",
            "dents",
            "ahooga",
        ],
    ),
    (
        "paquebot",
        &[
            "paquebot",
            "navire",
            "bateau",
            "cargo",
            "ferry",
            "port",
            "corne de brume",
            "brume",
            "phare",
            "sous marin",
        ],
    ),
    (
        "train",
        &["train", "locomotive", "tgv", "metro", "tramway", "tram"],
    ),
    (
        "camion",
        &[
            "camion",
            "camions",
            "poids lourd",
            "semi remorque",
            "bus",
            "autocar",
            "tracteur",
            "pompiers",
            "corne a air",
            "trompe",
            "trompes",
            "a air",
        ],
    ),
    (
        "scooter",
        &[
            "scooter",
            "moto",
            "mobylette",
            "cyclomoteur",
            "deux roues",
            "quad",
        ],
    ),
    (
        "petite_voiture",
        &[
            "petite voiture",
            "citadine",
            "petite",
            "disque",
            "voiturette",
        ],
    ),
    (
        "voiture",
        &[
            "voiture",
            "auto",
            "berline",
            "break",
            "sportive",
            "escargot",
            "klaxon",
            "avertisseur",
        ],
    ),
];

/// Nombres écrits en lettres devant « notes ».
const COUNTS: [(&str, usize); 6] = [
    ("une", 1),
    ("deux", 2),
    ("trois", 3),
    ("quatre", 4),
    ("cinq", 5),
    ("six", 6),
];

/// Écarts d'un accord agréable, note par note, par rapport à la première.
const CHORD: [f32; MAX_NOTES] = [1.0, 1.25, 1.5, 1.25 * 1.2, 2.0, 2.5];

/// Avertisseur décrit par une phrase, et ce qui en a été compris.
#[derive(Debug, Clone, PartialEq)]
pub struct DescribedHorn {
    /// L'avertisseur.
    pub horn: Horn,
    /// Avertisseur prêt dont il part ([`HORN_PRESETS`]).
    pub preset: &'static str,
    /// Ce que la phrase a changé, en français.
    pub understood: Vec<String>,
}

/// Minuscules sans accent, un espace entre les mots et aux deux bouts. La virgule d'un nombre
/// devient un point.
fn plain(text: &str) -> String {
    let letters: Vec<char> = text.chars().flat_map(char::to_lowercase).collect();
    let digit = |i: Option<usize>| {
        i.and_then(|i| letters.get(i))
            .is_some_and(char::is_ascii_digit)
    };
    let mut out = String::from(" ");
    for (i, c) in letters.iter().enumerate() {
        let next = match c {
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'à' | 'â' => 'a',
            'î' | 'ï' => 'i',
            'ô' => 'o',
            'ù' | 'û' => 'u',
            'ç' => 'c',
            ',' | '.' if digit(i.checked_sub(1)) && digit(Some(i + 1)) => '.',
            c if c.is_ascii_alphanumeric() => *c,
            _ => ' ',
        };
        // « 440hz » se lit comme « 440 hz ».
        if next.is_ascii_alphabetic() && out.ends_with(|c: char| c.is_ascii_digit()) {
            out.push(' ');
        }
        if next != ' ' || !out.ends_with(' ') {
            out.push(next);
        }
    }
    if !out.ends_with(' ') {
        out.push(' ');
    }
    out
}

/// Nombre écrit juste avant l'un des mots de `units`.
fn number(text: &str, units: &[&str]) -> Option<f32> {
    let words: Vec<&str> = text.split_whitespace().collect();
    words.windows(2).find_map(|w| {
        units
            .contains(&w[1])
            .then(|| w[0].parse::<f32>().ok())
            .flatten()
    })
}

/// Hauteur multipliée par `by`, comme un avertisseur construit plus petit ou plus grand.
fn scale(horn: &mut Horn, by: f32) {
    for n in &mut horn.notes {
        n.hz *= by;
        n.length /= by;
    }
    if horn.kind == HornKind::Air {
        horn.air.mass /= by * by;
    }
}

/// Avertisseur décrit par `text`. Une phrase qui ne nomme rien de connu donne un klaxon de
/// voiture ; les mesures dites (Hz, volts, bars, secondes, mètres) l'emportent.
///
/// # Errors
/// Phrase vide.
pub fn describe_horn(text: &str) -> Result<DescribedHorn, String> {
    let text = plain(text);
    if text.trim().is_empty() {
        let names = HORN_PRESETS.map(|p| p.0).join(", ");
        return Err(format!(
            "phrase vide : décrire l'avertisseur, ex. « klaxon de camion grave » ; prêts : {names}"
        ));
    }
    let has = |word: &str| text.contains(&format!(" {word} "));
    let any = |words: &[&str]| words.iter().any(|w| has(w));
    let found = FAMILIES.iter().find(|(_, words)| any(words));
    let preset = found.map_or("voiture", |f| f.0);
    let mut horn = Horn::preset(preset)?;
    let mut understood = Vec::new();
    if found.is_none() {
        understood.push("sorte non reconnue : klaxon de voiture".to_owned());
    }

    let counted = COUNTS
        .iter()
        .find(|(word, _)| any(&[&format!("{word} note"), &format!("{word} notes")]))
        .map(|c| c.1)
        .or_else(|| number(&text, &["note", "notes"]).map(|n| n as usize));
    if let Some(count) = counted {
        let count = count.clamp(1, MAX_NOTES);
        let first = horn.notes.first().copied().unwrap_or_default();
        horn.notes.truncate(count);
        for ratio in CHORD.iter().take(count).skip(horn.notes.len()) {
            horn.notes.push(HornNote {
                hz: first.hz * ratio,
                length: first.length / ratio,
                ..first
            });
        }
        understood.push(format!("{count} note(s)"));
    }

    if let Some(hz) = number(&text, &["hz", "hertz"]).filter(|hz| *hz > 0.0) {
        let first = horn.notes.first().map_or(420.0, |n| n.hz);
        scale(&mut horn, hz / first);
        understood.push(format!("première note à {hz} Hz"));
    } else {
        let much = if any(&["tres", "ultra", "super"]) {
            1.45
        } else {
            1.2
        };
        if any(&["grave", "graves", "gros", "grosse", "profond", "enorme"]) {
            scale(&mut horn, 1.0 / much);
            understood.push("plus grave".to_owned());
        } else if any(&["aigu", "aigue", "aigus", "strident", "stridente", "percant"]) {
            scale(&mut horn, much);
            understood.push("plus aigu".to_owned());
        }
    }

    if any(&["batterie faible", "batterie a plat", "fatigue", "faiblard"]) {
        horn.voltage = 9.0;
        horn.air.pressure = 3.5;
        understood.push("batterie ou air faible".to_owned());
    }
    if let Some(volts) = number(&text, &["v", "volt", "volts"]) {
        horn.voltage = volts;
        understood.push(format!("{volts} V"));
    }
    if let Some(bars) = number(&text, &["bar", "bars"]) {
        horn.air.pressure = bars;
        understood.push(format!("{bars} bar"));
    }
    if any(&["sans echo", "sans traine", "sec", "en studio"]) {
        horn.tail = 0.0;
        horn.mounted = false;
        understood.push("sans écho".to_owned());
    } else if any(&["echo", "lointain", "traine", "montagne", "tunnel"]) {
        horn.tail = (horn.tail * 2.5).max(2.0);
        understood.push("longue traîne".to_owned());
    }
    if any(&["fort", "puissant", "puissante", "assourdissant"]) {
        horn.volume = 1.5;
        understood.push("plus fort".to_owned());
    } else if any(&["doux", "douce", "discret", "discrete", "faible"]) {
        horn.volume = 0.6;
        understood.push("moins fort".to_owned());
    }
    Ok(DescribedHorn {
        horn: horn.safe(),
        preset,
        understood,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(text: &str) -> DescribedHorn {
        describe_horn(text).unwrap()
    }

    #[test]
    fn a_sentence_names_the_horn() {
        for (text, preset) in [
            ("klaxon de camion grave", "camion"),
            ("Sirène de paquebot", "paquebot"),
            ("une corne de brume", "paquebot"),
            ("klaxon d'une petite voiture", "petite_voiture"),
            ("klaxon de voiture", "voiture"),
            ("trompes de train américain", "train"),
            ("klaxon de voiture ancienne des années 1920", "ancien"),
            ("un truc qui fait du bruit", "voiture"),
        ] {
            assert_eq!(of(text).preset, preset, "{text}");
        }
        assert!(describe_horn("  ").is_err());
        assert!(of("un truc").understood[0].contains("non reconnue"));
    }

    #[test]
    fn words_and_numbers_change_the_parts() {
        let truck = Horn::preset("camion").unwrap();
        let low = of("klaxon de camion très grave").horn;
        assert!(low.notes[0].hz < 0.75 * truck.notes[0].hz);
        assert!(low.notes[0].length > truck.notes[0].length);
        let three = of("corne à air trois notes 220Hz à 6,5 bars").horn;
        assert_eq!(three.notes.len(), 3);
        assert!((three.notes[0].hz - 220.0).abs() < 0.1);
        assert_eq!(three.air.pressure, 6.5);
        assert_eq!(of("klaxon de voiture batterie faible").horn.voltage, 9.0);
        assert_eq!(of("klaxon de voiture à 11 volts").horn.voltage, 11.0);
        assert_eq!(of("sirène de navire sans écho").horn.tail, 0.0);
    }

    #[test]
    fn a_described_horn_really_sounds_its_note() {
        for text in [
            "klaxon de camion très grave",
            "sirène de paquebot aigu",
            "corne à air trois notes 330 Hz",
            "klaxon de scooter très aigu",
            "klaxon de voiture très grave",
        ] {
            let horn = of(text).horn;
            let synth = super::super::HornSynth::new(&horn);
            for (heard, asked) in synth.heard().iter().zip(&horn.notes) {
                let off = (heard / asked.hz - 1.0).abs();
                assert!(off < 0.05, "{text} : {heard} Hz au lieu de {}", asked.hz);
            }
        }
    }
}
