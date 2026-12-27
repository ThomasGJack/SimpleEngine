//! D'une phrase à des animaux : espèces, nombres, humeur, lieu, et espèces inventées.
//! « Un troupeau de cerfs à l'orée du bois », « une meute de six loups chasse des moutons »,
//! « des gloutons géants à six pattes de 300 kg, rouges ».

use se_ecs::Breed;

use crate::animals::{ANIMALS, Animal};
use crate::flock::{FLOCKS, FlockKind};

/// Humeur d'un groupe.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mood {
    /// Comme à son habitude.
    #[default]
    Usual,
    /// Habitué aux gens : il ne s'en va que si on lui court dessus.
    Tame,
    /// Craintif : il écoute et part de deux fois plus loin.
    Wary,
}

impl Mood {
    /// Multiplie les distances d'écoute et de fuite.
    #[must_use]
    pub fn shyness(self) -> f32 {
        match self {
            Self::Usual => 1.0,
            Self::Tame => 0.35,
            Self::Wary => 2.0,
        }
    }

    /// Nom français.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Usual => "habituelle",
            Self::Tame => "apprivoisée",
            Self::Wary => "craintive",
        }
    }
}

/// Endroit cité par la phrase.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Spot {
    /// Au bord des arbres.
    WoodEdge,
    /// Au bord de l'eau.
    Water,
}

/// Animaux demandés.
#[derive(Debug, Clone, PartialEq)]
pub enum Asked {
    /// Un groupe qui marche.
    Herd {
        /// Espèce, ou celle dont une espèce inventée tient sa vie.
        kind: &'static Animal,
        /// Nombre.
        count: u32,
        /// Espèce inventée.
        breed: Option<Breed>,
    },
    /// Une nuée, un vol ou un banc.
    Flock {
        /// Espèce.
        kind: &'static FlockKind,
        /// Nombre.
        count: u32,
    },
}

/// Ce qu'une phrase demande.
#[derive(Debug, Clone, PartialEq)]
pub struct AnimalScene {
    /// Groupes, dans l'ordre de la phrase.
    pub groups: Vec<Asked>,
    /// Humeur.
    pub mood: Mood,
    /// Endroit.
    pub spot: Option<Spot>,
}

/// Mots qui nomment une espèce qui marche.
const NAMES: [(&str, &[&str]); 7] = [
    (
        "deer",
        &["cerf", "biche", "chevreuil", "faon", "daim", "deer", "stag"],
    ),
    (
        "sheep",
        &["mouton", "brebis", "agneau", "belier", "sheep", "lamb"],
    ),
    (
        "cow",
        &["vache", "boeuf", "taureau", "veau", "cow", "cattle"],
    ),
    (
        "horse",
        &["cheval", "chevaux", "jument", "poulain", "horse"],
    ),
    ("rabbit", &["lapin", "lievre", "rabbit", "hare"]),
    ("wolf", &["loup", "louve", "wolf", "wolves"]),
    ("goose", &["oie", "goose", "geese"]),
];
const FLYING: [(&str, &[&str]); 3] = [
    (
        "starling",
        &[
            "etourneau",
            "oiseau",
            "starling",
            "bird",
            "nuee",
            "murmuration",
        ],
    ),
    ("gull", &["mouette", "goeland", "gull"]),
    ("sardine", &["sardine", "poisson", "banc", "fish", "school"]),
];
/// Nombre d'animaux que dit un mot.
const COUNTS: [(&str, u32); 39] = [
    ("un", 1),
    ("une", 1),
    ("deux", 2),
    ("trois", 3),
    ("quatre", 4),
    ("cinq", 5),
    ("six", 6),
    ("sept", 7),
    ("huit", 8),
    ("neuf", 9),
    ("dix", 10),
    ("douze", 12),
    ("quinze", 15),
    ("vingt", 20),
    ("trente", 30),
    ("cent", 100),
    ("mille", 1000),
    ("couple", 2),
    ("quelques", 5),
    ("dizaine", 10),
    ("douzaine", 12),
    ("vingtaine", 20),
    ("centaine", 100),
    ("millier", 1000),
    ("troupeau", 14),
    ("harde", 10),
    ("meute", 6),
    ("famille", 5),
    ("one", 1),
    ("two", 2),
    ("three", 3),
    ("four", 4),
    ("five", 5),
    ("ten", 10),
    ("twenty", 20),
    ("some", 5),
    ("herd", 14),
    ("pack", 6),
    ("hundred", 100),
];
const COLOURS: [(&str, u32); 12] = [
    ("rouge", 0xa8_20_18),
    ("bleu", 0x2a_48_a0),
    ("vert", 0x3c_78_30),
    ("jaune", 0xd8_b0_30),
    ("orange", 0xd0_70_20),
    ("violet", 0x70_38_90),
    ("rose", 0xe0_90_a8),
    ("blanc", 0xe8_e4_da),
    ("noir", 0x20_1c_1a),
    ("gris", 0x80_7c_78),
    ("brun", 0x6a_44_28),
    ("roux", 0x9c_50_20),
];

/// Minuscules sans accents.
fn plain(text: &str) -> String {
    (text.to_lowercase().chars())
        .map(|c| match c {
            'à' | 'â' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' => 'i',
            'ô' | 'ö' => 'o',
            'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            '’' => '\'',
            _ => c,
        })
        .collect::<String>()
        .replace('œ', "oe")
}

/// `true` si `word` est `name`, au singulier ou au pluriel.
fn is(word: &str, name: &str) -> bool {
    word.strip_prefix(name)
        .is_some_and(|rest| matches!(rest, "" | "s" | "x" | "es"))
}

/// Nombre écrit en chiffres au début de `word` et ce qui suit (« 300kg », « 1,5 »).
fn figures(word: &str) -> Option<(f32, &str)> {
    let end = (word.char_indices())
        .find(|(_, c)| !c.is_ascii_digit() && *c != '.')
        .map_or(word.len(), |(i, _)| i);
    let value = word[..end].trim_end_matches('.').parse::<f32>().ok()?;
    Some((value, &word[end..]))
}

/// Ce que la phrase dit du corps.
#[derive(Default)]
struct Looks {
    height: Option<f32>,
    mass: Option<f32>,
    legs: Option<u32>,
    coat: Option<u32>,
    scale: f32,
}

/// Lit une phrase. Les nombres précèdent l'espèce ; tailles, pattes et couleurs changent le
/// corps du premier groupe.
///
/// # Errors
/// Aucun animal reconnu : le message liste ceux qui existent et comment en inventer un.
pub fn describe(text: &str) -> Result<AnimalScene, String> {
    let text: String = text.chars().take(400).collect();
    let mut flat = plain(&text);
    // « 1,5 m » et « 2 000 » s'écrivent d'un seul mot.
    let digits: Vec<char> = flat.chars().collect();
    flat = (0..digits.len())
        .filter_map(|i| {
            let near = |k: usize| digits.get(k).is_some_and(char::is_ascii_digit);
            let inside = i > 0 && near(i - 1) && near(i + 1);
            match digits[i] {
                ',' if inside => Some('.'),
                ' ' | '\u{202f}' | '\u{a0}'
                    if inside && near(i + 2) && near(i + 3) && !near(i + 4) =>
                {
                    None
                }
                c => Some(c),
            }
        })
        .collect();
    let words: Vec<&str> = flat
        .split(|c: char| !(c.is_alphanumeric() || c == '.'))
        .map(|w| w.trim_matches('.'))
        .filter(|w| !w.is_empty())
        .collect();
    let mut looks = Looks {
        scale: 1.0,
        ..Looks::default()
    };
    let has = |list: &[&str]| words.iter().any(|w| list.iter().any(|n| w.starts_with(n)));
    let aloft = has(&["vol", "ciel", "formation", "migr", "fly", "sky"]);
    let mut groups: Vec<Asked> = Vec::new();
    let (mut pending, mut said) = (None::<u32>, false);
    // Un mot de groupe (« une nuée ») attend le nom de ses oiseaux.
    let mut gathered = false;
    let mut skip = 0;
    for (i, word) in words.iter().enumerate() {
        if skip > 0 {
            skip -= 1;
            continue;
        }
        let next = words.get(i + 1).copied().unwrap_or("");
        let number = figures(word)
            .map(|(v, unit)| (v, unit.to_owned()))
            .or_else(|| {
                let known = COUNTS.iter().find(|c| is(word, c.0))?;
                Some((known.1 as f32, String::new()))
            });
        if let Some((value, unit)) = number {
            let (unit, used) = if unit.is_empty() {
                (next.to_owned(), 1)
            } else {
                (unit, 0)
            };
            let body = match unit.as_str() {
                "m" | "metre" | "metres" | "meters" => {
                    looks.height = Some(value);
                    true
                }
                "cm" => {
                    looks.height = Some(value / 100.0);
                    true
                }
                "kg" | "kilos" => {
                    looks.mass = Some(value);
                    true
                }
                "t" | "tonne" | "tonnes" => {
                    looks.mass = Some(value * 1000.0);
                    true
                }
                "patte" | "pattes" | "legs" | "jambes" => {
                    looks.legs = Some(value as u32);
                    true
                }
                _ => false,
            };
            if body {
                skip = used;
                continue;
            }
            let value = value.clamp(1.0, 100_000.0) as u32;
            let collective = matches!(
                *word,
                "troupeau" | "harde" | "meute" | "famille" | "herd" | "pack"
            );
            // « Un troupeau » n'est pas un animal ; « une meute de six loups » en compte six ;
            // « deux cents » se multiplie.
            pending = Some(match pending {
                Some(p) if p > 1 && matches!(value, 100 | 1000) => p * value,
                Some(p) if collective && p > 1 => p * value,
                _ => value,
            });
            said = true;
            continue;
        }
        if let Some((_, colour)) = COLOURS.iter().find(|c| word.starts_with(c.0)) {
            looks.coat = Some(*colour);
            continue;
        }
        let size = match *word {
            w if w.starts_with("geant") || w.starts_with("giant") => 2.0,
            w if w.starts_with("enorme") || w.starts_with("immense") => 1.7,
            "grand" | "grands" | "grande" | "grandes" | "big" => 1.3,
            w if w.starts_with("minuscule") || w.starts_with("tiny") => 0.35,
            w if w.starts_with("petit") || w.starts_with("small") => 0.65,
            w if w.starts_with("nain") => 0.5,
            _ => 1.0,
        };
        looks.scale *= size;
        // « Grands comme un cheval » compare, ce n'est pas un cheval de plus.
        let compared = words[i.saturating_sub(3)..i]
            .iter()
            .any(|w| matches!(*w, "comme" | "like"));
        let walks = NAMES
            .iter()
            .find(|(_, list)| list.iter().any(|n| is(word, n)));
        let flies = FLYING
            .iter()
            .find(|(_, list)| list.iter().any(|n| is(word, n)));
        if let Some((name, _)) = walks {
            let Some(kind) = ANIMALS.iter().find(|k| k.name == *name) else {
                continue;
            };
            if compared {
                looks.height = looks.height.or(Some(kind.shoulder));
                continue;
            }
            let plural = word.ends_with('s') || word.ends_with('x');
            let count = pending.take().unwrap_or(if plural { 8 } else { 1 });
            if *name == "goose" && aloft {
                let kind = &FLOCKS[3];
                groups.push(Asked::Flock {
                    kind,
                    count: if said && count > 1 { count } else { 17 },
                });
            } else {
                groups.push(Asked::Herd {
                    kind,
                    count,
                    breed: None,
                });
            }
        } else if let Some((name, _)) = flies {
            let Some(kind) = FLOCKS.iter().find(|k| k.name == *name) else {
                continue;
            };
            let default = if kind.swims { 1200 } else { 1500 };
            let given = pending.take().filter(|c| *c > 6);
            let count = given.unwrap_or(default);
            // « Une nuée de 2 000 étourneaux » ne nomme qu'un groupe.
            let gathering = matches!(*word, "nuee" | "murmuration" | "banc" | "vol" | "flock");
            if let Some((
                Asked::Flock {
                    kind: last,
                    count: n,
                },
                true,
            )) = groups.last_mut().map(|g| (g, gathered))
            {
                *last = kind;
                *n = given.unwrap_or(*n);
                gathered = false;
                continue;
            }
            gathered = gathering;
            groups.push(Asked::Flock { kind, count });
        }
    }
    let invented = looks.height.is_some()
        || looks.mass.is_some()
        || looks.legs.is_some()
        || looks.coat.is_some()
        || (looks.scale - 1.0).abs() > 0.01;
    if groups.is_empty() && (looks.height.is_some() || looks.mass.is_some() || looks.legs.is_some())
    {
        groups.push(Asked::Herd {
            kind: &ANIMALS[0],
            count: pending.unwrap_or(if words.first() == Some(&"des") { 8 } else { 1 }),
            breed: None,
        });
    }
    if groups.is_empty() {
        return Err(format!(
            "aucun animal reconnu dans « {text} ». Espèces : {} ; nuées et bancs : {}. Pour en inventer une, donne sa taille, sa masse ou ses pattes : « des gloutons de 2 m et 300 kg à six pattes »",
            ANIMALS.map(|a| a.label).join(", "),
            FLOCKS.map(|f| f.label).join(", ")
        ));
    }
    if invented
        && let Some(Asked::Herd { kind, breed, .. }) =
            groups.iter_mut().find(|g| matches!(g, Asked::Herd { .. }))
    {
        *breed = Some(invent(kind, &looks, &words));
    }
    let mood = if has(&["apprivois", "docile", "familier", "tame"]) {
        Mood::Tame
    } else if has(&[
        "craintif", "craintiv", "farouche", "nerveu", "mefiant", "peur", "shy",
    ]) {
        Mood::Wary
    } else {
        Mood::Usual
    };
    let spot = if has(&[
        "bois", "foret", "oree", "lisiere", "arbre", "wood", "forest",
    ]) {
        Some(Spot::WoodEdge)
    } else if has(&["lac", "riviere", "eau", "mare", "etang", "water", "lake"]) {
        Some(Spot::Water)
    } else {
        None
    };
    Ok(AnimalScene { groups, mood, spot })
}

/// Corps d'une espèce inventée : la taille dite, ou celle de sa masse, et le reste à l'échelle.
fn invent(kind: &'static Animal, looks: &Looks, words: &[&str]) -> Breed {
    let base = kind.shoulder;
    let by_mass = looks.mass.map(|m| base * (m / kind.mass).cbrt());
    let height = (looks.height.or(by_mass).unwrap_or(base) * looks.scale).clamp(0.08, 8.0);
    let k = height / base;
    let mass = looks
        .mass
        .unwrap_or(kind.mass * k * k * k)
        .clamp(0.02, 80_000.0);
    // À taille égale, un corps plus lourd est plus épais et un peu plus long.
    let stout = (mass / (kind.mass * k * k * k)).sqrt().clamp(0.6, 1.8);
    let [length, girth] = kind.trunk;
    let legs = looks.legs.unwrap_or(4).clamp(2, 8) / 2 * 2;
    let long = if legs > 4 {
        1.0 + 0.12 * (legs - 4) as f32
    } else {
        1.0
    };
    let coat = looks.coat.unwrap_or(0x6a_4a_30);
    // Le mot qui suit « des » ou « un » nomme l'espèce, si on ne la connaît pas.
    let named = (words.windows(2))
        .find(|w| matches!(w[0], "des" | "un" | "une" | "de" | "d"))
        .map(|w| w[1])
        .filter(|w| w.len() > 3 && !COUNTS.iter().any(|c| is(w, c.0)) && figures(w).is_none());
    let label = named.map_or(kind.label, |w| w.trim_end_matches(['s', 'x']));
    let base_model = kind.model.trim_start_matches('@');
    Breed {
        label: label.to_owned(),
        model: format!(
            "@bete:{base_model}:{height:.3}:{:.3}:{:.3}:{legs}:{coat:06x}",
            length * k * long * stout.sqrt(),
            girth * k * stout
        ),
        shoulder: height,
        mass,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn herds(text: &str) -> Vec<(&'static str, u32)> {
        let scene = describe(text).unwrap_or_else(|e| panic!("{e}"));
        (scene.groups.iter())
            .map(|g| match g {
                Asked::Herd { kind, count, .. } => (kind.name, *count),
                Asked::Flock { kind, count } => (kind.name, *count),
            })
            .collect()
    }

    #[test]
    fn a_sentence_names_who_how_many_and_where() {
        assert_eq!(
            herds("un troupeau de cerfs à l'orée du bois"),
            [("deer", 14)]
        );
        assert_eq!(
            herds("Une meute de six loups chasse trois moutons"),
            [("wolf", 6), ("sheep", 3)]
        );
        assert_eq!(herds("une nuée de 2 000 étourneaux"), [("starling", 2000)]);
        assert_eq!(herds("un banc de sardines"), [("sardine", 1200)]);
        assert_eq!(herds("un vol d'oies sauvages"), [("wild_goose", 17)]);
        assert_eq!(
            herds("deux chevaux et des lapins"),
            [("horse", 2), ("rabbit", 8)]
        );
        assert_eq!(herds("trois cents oiseaux"), [("starling", 300)]);
        let scene = describe("des biches craintives près des arbres");
        assert!(scene.is_ok_and(|s| s.mood == Mood::Wary && s.spot == Some(Spot::WoodEdge)));
    }

    #[test]
    fn a_new_species_comes_from_size_mass_and_legs() {
        let scene = describe("des gloutouks rouges de 2,5 m et 900 kg à six pattes");
        let Ok(AnimalScene { groups, .. }) = scene else {
            panic!("{scene:?}");
        };
        let Asked::Herd {
            breed: Some(b),
            count,
            ..
        } = &groups[0]
        else {
            panic!("{groups:?}");
        };
        assert_eq!((b.label.as_str(), *count, b.mass), ("gloutouk", 8, 900.0));
        assert!(
            (b.shoulder - 2.5).abs() < 1e-4 && b.model.ends_with(":6:a82018"),
            "{b:?}"
        );
        let error = describe("une armoire").err().unwrap_or_default();
        assert!(
            error.contains("cerf") && error.contains("pattes"),
            "{error}"
        );
    }
}
