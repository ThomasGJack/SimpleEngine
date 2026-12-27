//! D'une phrase à un corps : « une araignée à six pattes, lourde devant ».
//!
//! Aucune phrase n'est refusée : ce qui n'est pas dit prend la valeur d'un animal de ce genre, et
//! ce qui a été compris est rendu avec le corps.

use glam::Vec3;

use crate::CreatureError;
use crate::plan::{Bend, CreaturePlan, Leg, MAX_LEGS, PLAN_VERSION};

/// Port des pattes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Gait {
    /// Deux jambes sous le tronc, avec des pieds.
    Upright,
    /// Pattes sous le corps, comme un mammifère.
    Under,
    /// Pattes pliées sur les côtés, comme un insecte.
    Spread,
}

/// Animal ou genre connu : mots, pattes, tronc (largeur, hauteur, longueur en m), hauteur des
/// hanches (m), masse (kg), tête et queue (m), couleur.
struct Kind {
    words: &'static [&'static str],
    label: &'static str,
    gait: Gait,
    legs: usize,
    body: [f32; 3],
    height: f32,
    mass: f32,
    head: f32,
    tail: f32,
    color: [f32; 3],
}

const fn kind(
    words: &'static [&'static str],
    (gait, legs): (Gait, usize),
    body: [f32; 3],
    [height, mass, head, tail]: [f32; 4],
    color: [f32; 3],
) -> Kind {
    Kind {
        words,
        label: words[0],
        gait,
        legs,
        body,
        height,
        mass,
        head,
        tail,
        color,
    }
}

const BROWN: [f32; 3] = [0.30, 0.19, 0.11];
const GREY: [f32; 3] = [0.33, 0.33, 0.34];
const DARK: [f32; 3] = [0.07, 0.06, 0.06];
const FAWN: [f32; 3] = [0.50, 0.33, 0.17];
const GREEN: [f32; 3] = [0.16, 0.27, 0.10];

/// Les bêtes minuscules sont agrandies : à leur vraie taille, elles seraient invisibles en jeu.
const KINDS: &[Kind] = &[
    kind(
        &["araignee", "spider", "tarentule", "mygale"],
        (Gait::Spread, 8),
        [0.30, 0.20, 0.46],
        [0.30, 12.0, 0.16, 0.0],
        DARK,
    ),
    kind(
        &["scorpion"],
        (Gait::Spread, 8),
        [0.28, 0.16, 0.55],
        [0.22, 14.0, 0.14, 0.6],
        [0.20, 0.12, 0.06],
    ),
    kind(
        &["crabe", "crab"],
        (Gait::Spread, 8),
        [0.55, 0.20, 0.36],
        [0.24, 14.0, 0.0, 0.0],
        [0.55, 0.14, 0.06],
    ),
    kind(
        &["mille-pattes", "millepattes", "scolopendre", "centipede"],
        (Gait::Spread, 12),
        [0.22, 0.16, 1.3],
        [0.20, 20.0, 0.17, 0.0],
        [0.28, 0.12, 0.06],
    ),
    kind(
        &["fourmi", "ant"],
        (Gait::Spread, 6),
        [0.22, 0.18, 0.60],
        [0.28, 9.0, 0.20, 0.0],
        DARK,
    ),
    kind(
        &["insecte", "scarabee", "cafard", "insect", "beetle"],
        (Gait::Spread, 6),
        [0.34, 0.20, 0.52],
        [0.26, 12.0, 0.17, 0.0],
        [0.09, 0.12, 0.08],
    ),
    kind(
        &["lezard", "lizard", "salamandre", "gecko"],
        (Gait::Spread, 4),
        [0.26, 0.18, 0.70],
        [0.20, 14.0, 0.18, 0.6],
        GREEN,
    ),
    kind(
        &["crocodile", "alligator"],
        (Gait::Spread, 4),
        [0.60, 0.36, 1.70],
        [0.36, 220.0, 0.42, 1.6],
        GREEN,
    ),
    kind(
        &["tortue", "turtle"],
        (Gait::Spread, 4),
        [0.56, 0.30, 0.70],
        [0.24, 40.0, 0.17, 0.1],
        [0.22, 0.22, 0.10],
    ),
    kind(
        &["chien", "dog"],
        (Gait::Under, 4),
        [0.24, 0.28, 0.66],
        [0.42, 28.0, 0.20, 0.30],
        FAWN,
    ),
    kind(
        &["loup", "wolf"],
        (Gait::Under, 4),
        [0.26, 0.32, 0.78],
        [0.52, 42.0, 0.23, 0.38],
        GREY,
    ),
    kind(
        &["chat", "cat"],
        (Gait::Under, 4),
        [0.15, 0.17, 0.42],
        [0.24, 5.0, 0.12, 0.28],
        GREY,
    ),
    kind(
        &["lion", "tigre", "tiger", "panthere"],
        (Gait::Under, 4),
        [0.42, 0.48, 1.25],
        [0.66, 180.0, 0.36, 0.8],
        FAWN,
    ),
    kind(
        &["ours", "bear"],
        (Gait::Under, 4),
        [0.66, 0.70, 1.35],
        [0.62, 300.0, 0.42, 0.0],
        BROWN,
    ),
    kind(
        &["cheval", "horse", "poney"],
        (Gait::Under, 4),
        [0.55, 0.64, 1.50],
        [1.05, 480.0, 0.42, 0.6],
        BROWN,
    ),
    kind(
        &["vache", "cow", "taureau", "boeuf", "bison"],
        (Gait::Under, 4),
        [0.72, 0.78, 1.60],
        [0.80, 650.0, 0.44, 0.6],
        [0.52, 0.42, 0.33],
    ),
    kind(
        &["cerf", "biche", "deer", "chevreuil"],
        (Gait::Under, 4),
        [0.36, 0.44, 1.05],
        [0.78, 110.0, 0.24, 0.12],
        FAWN,
    ),
    kind(
        &["mouton", "chevre", "sheep", "goat"],
        (Gait::Under, 4),
        [0.40, 0.42, 0.85],
        [0.40, 60.0, 0.22, 0.1],
        [0.62, 0.58, 0.50],
    ),
    kind(
        &["cochon", "sanglier", "pig"],
        (Gait::Under, 4),
        [0.40, 0.44, 0.95],
        [0.36, 90.0, 0.28, 0.1],
        [0.45, 0.29, 0.25],
    ),
    kind(
        &["elephant", "mammouth"],
        (Gait::Under, 4),
        [1.60, 1.70, 2.70],
        [1.55, 4500.0, 1.00, 0.8],
        GREY,
    ),
    kind(
        &["girafe", "giraffe"],
        (Gait::Under, 4),
        [0.70, 0.85, 1.55],
        [1.80, 900.0, 0.40, 0.7],
        FAWN,
    ),
    kind(
        &["dragon"],
        (Gait::Under, 4),
        [0.80, 0.80, 2.20],
        [0.90, 900.0, 0.55, 2.0],
        [0.32, 0.06, 0.05],
    ),
    kind(
        &["autruche", "ostrich", "emeu"],
        (Gait::Upright, 2),
        [0.42, 0.46, 0.72],
        [1.00, 105.0, 0.16, 0.2],
        DARK,
    ),
    kind(
        &["oiseau", "poule", "bird", "chicken", "echassier"],
        (Gait::Upright, 2),
        [0.24, 0.26, 0.40],
        [0.40, 12.0, 0.13, 0.2],
        [0.55, 0.45, 0.32],
    ),
    kind(
        &[
            "dinosaure",
            "raptor",
            "tyrannosaure",
            "t-rex",
            "trex",
            "dinosaur",
        ],
        (Gait::Upright, 2),
        [0.42, 0.50, 1.00],
        [0.85, 130.0, 0.34, 1.2],
        GREEN,
    ),
    kind(
        &[
            "humanoide",
            "bipede",
            "homme",
            "robot",
            "troll",
            "golem",
            "biped",
        ],
        (Gait::Upright, 2),
        [0.42, 0.62, 0.30],
        [0.88, 75.0, 0.24, 0.0],
        GREY,
    ),
];

const NUMBERS: &[(&str, usize)] = &[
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
    ("onze", 11),
    ("douze", 12),
    ("one", 1),
    ("two", 2),
    ("three", 3),
    ("four", 4),
    ("five", 5),
    ("seven", 7),
    ("eight", 8),
    ("nine", 9),
    ("ten", 10),
    ("twelve", 12),
];

const COLORS: &[(&str, [f32; 3])] = &[
    ("rouge", [0.50, 0.05, 0.04]),
    ("red", [0.50, 0.05, 0.04]),
    ("noir", DARK),
    ("black", DARK),
    ("blanc", [0.75, 0.74, 0.70]),
    ("white", [0.75, 0.74, 0.70]),
    ("gris", GREY),
    ("grey", GREY),
    ("gray", GREY),
    ("vert", [0.10, 0.34, 0.09]),
    ("green", [0.10, 0.34, 0.09]),
    ("bleu", [0.06, 0.16, 0.48]),
    ("blue", [0.06, 0.16, 0.48]),
    ("jaune", [0.62, 0.48, 0.06]),
    ("yellow", [0.62, 0.48, 0.06]),
    ("orange", [0.62, 0.25, 0.04]),
    ("violet", [0.26, 0.09, 0.40]),
    ("purple", [0.26, 0.09, 0.40]),
    ("brun", BROWN),
    ("marron", BROWN),
    ("brown", BROWN),
    ("rose", [0.65, 0.30, 0.34]),
];

/// Taille : mots et facteur.
const SIZES: &[(&[&str], f32)] = &[
    (&["minuscule", "tiny"], 0.45),
    (&["petit", "petite", "small", "little"], 0.7),
    (&["grand", "grande", "gros", "grosse", "big", "large"], 1.45),
    (
        &[
            "enorme",
            "geant",
            "geante",
            "gigantesque",
            "huge",
            "giant",
            "monstrueux",
            "monstrueuse",
        ],
        2.4,
    ),
];

/// Minuscules sans accents, ponctuation séparée.
fn words(text: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    for c in text.to_lowercase().chars() {
        let plain = match c {
            'à' | 'â' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' => 'i',
            'ô' | 'ö' => 'o',
            'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            '\'' | '’' => ' ',
            other => other,
        };
        let digit = |c: Option<char>| c.is_some_and(|c| c.is_ascii_digit());
        let last = out.last().and_then(|w| w.chars().last());
        if plain == 'œ' {
            if let Some(w) = out.last_mut() {
                w.push_str("oe");
            }
        } else if plain.is_alphanumeric()
            || plain == '-'
            || (matches!(plain, ',' | '.') && digit(last))
        {
            // « 80kg » : le nombre et son unité sont deux mots.
            if plain.is_alphabetic() && digit(last) {
                out.push(String::new());
            }
            if let Some(w) = out.last_mut() {
                w.push(if plain == ',' { '.' } else { plain });
            }
        } else {
            out.push(String::new());
            if matches!(plain, ',' | '.' | ';' | ':') {
                out.push(",".to_owned());
                out.push(String::new());
            }
        }
    }
    out.iter()
        .map(|w| w.trim_end_matches('.').trim_matches('-').to_owned())
        .filter(|w| !w.is_empty())
        .collect()
}

/// Le mot, au singulier ou au pluriel, au masculin ou au féminin.
fn is(word: &str, root: &str) -> bool {
    word == root
        || word
            .strip_prefix(root)
            .is_some_and(|end| matches!(end, "s" | "e" | "es" | "x" | "he" | "hes" | "te" | "tes"))
}

fn number(word: &str) -> Option<f32> {
    if word.starts_with(|c: char| c.is_ascii_digit()) {
        return word.parse().ok();
    }
    let known = NUMBERS.iter().find(|(n, _)| *n == word)?;
    Some(known.1 as f32)
}

fn is_leg(word: &str) -> bool {
    ["patte", "jambe", "leg", "pied"]
        .iter()
        .any(|w| is(word, w))
}

/// Ce que dit la phrase.
struct Read<'a> {
    words: &'a [String],
    understood: Vec<String>,
}

impl Read<'_> {
    fn has(&self, roots: &[&str]) -> bool {
        self.words.iter().any(|w| roots.iter().any(|r| is(w, r)))
    }

    /// Un mot de `first`, puis un de `then` au plus trois mots plus loin, sans virgule entre eux.
    fn near(&self, first: &[&str], then: &[&str]) -> bool {
        self.words.iter().enumerate().any(|(i, w)| {
            first.iter().any(|r| is(w, r))
                && self.words[i + 1..]
                    .iter()
                    .take(3)
                    .take_while(|w| *w != ",")
                    .any(|w| then.iter().any(|r| is(w, r)))
        })
    }

    /// Les deux, dans un sens ou dans l'autre.
    fn both(&self, a: &[&str], b: &[&str]) -> bool {
        self.near(a, b) || self.near(b, a)
    }

    fn note(&mut self, text: impl Into<String>) {
        self.understood.push(text.into());
    }
}

/// Corps tiré d'une phrase, et ce qui en a été compris.
#[derive(Debug, Clone, PartialEq)]
pub struct Described {
    /// Le corps.
    pub plan: CreaturePlan,
    /// Ce que la phrase a décidé, en clair.
    pub understood: Vec<String>,
}

/// Mesures d'un corps avant d'en dessiner les pattes.
struct Sketch {
    gait: Gait,
    /// Pattes à gauche, à droite.
    legs: [usize; 2],
    body: Vec3,
    height: f32,
    thickness: f32,
}

const LEG_WORDS: &[&str] = &["patte", "jambe", "leg"];

/// Dessine le corps décrit par `text`.
///
/// # Errors
/// Corps demandé impossible (0 patte, 40 pattes, masse absurde).
#[allow(clippy::too_many_lines)]
pub fn describe(text: &str) -> Result<Described, CreatureError> {
    let split = words(text);
    let mut read = Read {
        words: &split,
        understood: Vec::new(),
    };
    let known = KINDS
        .iter()
        .find(|k| split.iter().any(|w| k.words.iter().any(|r| is(w, r))));

    // Pattes : « à six pattes », « trois pattes à gauche et deux à droite ».
    let mut total = None;
    let mut sides = [None, None];
    for (i, w) in split.iter().enumerate() {
        let Some(n) = number(w) else { continue };
        let next = |k: usize| split.get(i + k).map_or("", String::as_str);
        let on = |k: usize| match next(k) {
            "a" => side_of(next(k + 1)),
            "left" | "right" => side_of(next(k)),
            _ => None,
        };
        let count = n as usize;
        if is_leg(next(1)) {
            // « une patte plus courte » parle d'une patte, pas du nombre de pattes.
            if let Some(side) = on(2) {
                sides[side] = Some(count);
            } else if count != 1 {
                total = Some(count);
            }
        } else if let Some(side) = on(1)
            && (sides[0].is_some() || sides[1].is_some())
        {
            sides[side] = Some(count);
        }
    }
    for (word, n) in [
        ("bipede", 2),
        ("quadrupede", 4),
        ("hexapode", 6),
        ("tripode", 3),
    ] {
        if read.has(&[word]) {
            total = total.or(Some(n));
        }
    }
    let count = match sides {
        [Some(l), Some(r)] => l + r,
        [Some(l), None] => total.map_or(2 * l, |t| t.max(l)),
        [None, Some(r)] => total.map_or(2 * r, |t| t.max(r)),
        _ => total.or(known.map(|k| k.legs)).unwrap_or(4),
    };
    if !(2..=MAX_LEGS).contains(&count) {
        return Err(CreatureError::Plan(
            text.to_owned(),
            format!("{count} patte(s) : une créature en a de 2 à {MAX_LEGS}"),
        ));
    }
    let mut legs = match sides {
        [Some(l), _] => [l, count - l],
        [None, Some(r)] => [count - r, r],
        _ => [count.div_ceil(2), count / 2],
    };
    let gait = match known {
        Some(k) if k.gait == Gait::Upright && count > 2 => Gait::Under,
        Some(k) if k.gait != Gait::Upright && count == 2 => Gait::Upright,
        Some(k) => k.gait,
        None if count == 2 => Gait::Upright,
        None if count <= 4 => Gait::Under,
        None => Gait::Spread,
    };
    let base = known.unwrap_or_else(|| {
        let like = match gait {
            Gait::Upright => "oiseau",
            Gait::Under => "chien",
            Gait::Spread => "insecte",
        };
        KINDS.iter().find(|k| k.label == like).unwrap_or(&KINDS[0])
    });
    read.note(match known {
        Some(k) => format!("corps de {}", k.label),
        None => format!("corps inventé, bâti comme {}", base.label),
    });

    let mut sketch = Sketch {
        gait,
        legs,
        body: Vec3::from(base.body),
        height: base.height,
        thickness: 1.0,
    };
    // Plus de pattes demandent un tronc plus long.
    if count > base.legs {
        sketch.body.z *= (count as f32 / base.legs as f32).sqrt().min(2.0);
    }
    if gait == Gait::Upright && base.gait != Gait::Upright {
        sketch.body.z = sketch.body.z.min(1.3 * sketch.height);
    }

    // Taille.
    let extent = |s: &Sketch| s.body.z.max(s.height + s.body.y);
    let mut size = 1.0;
    let parts = ["patte", "jambe", "tete", "queue", "leg", "head", "tail"];
    for (i, w) in split.iter().enumerate() {
        let about_part = |k: &str| parts.iter().any(|p| is(k, p));
        // « grosse tête » ne grossit pas le corps.
        if split.get(i + 1).is_some_and(|n| about_part(n)) || i > 0 && about_part(&split[i - 1]) {
            continue;
        }
        if let Some((names, factor)) = SIZES.iter().find(|(n, _)| n.contains(&w.as_str())) {
            size = *factor;
            read.note(format!("taille : {}", names[0]));
        }
    }
    let mut mass = None;
    for (i, w) in split.iter().enumerate() {
        let Some(n) = number(w) else { continue };
        match split.get(i + 1).map_or("", String::as_str) {
            "m" | "metre" | "metres" | "meter" | "meters" => {
                let tall = split[i + 2..]
                    .iter()
                    .take(3)
                    .any(|w| ["haut", "hauteur", "tall", "high"].iter().any(|r| is(w, r)));
                let now = if tall {
                    sketch.height + sketch.body.y
                } else {
                    extent(&sketch)
                };
                size = n / now;
                read.note(format!("{n} m de {}", if tall { "haut" } else { "long" }));
            }
            "cm" | "centimetres" => {
                size = n / 100.0 / extent(&sketch);
                read.note(format!("{n} cm"));
            }
            "kg" | "kilo" | "kilos" => mass = Some(n),
            "tonne" | "tonnes" | "t" => mass = Some(n * 1000.0),
            _ => {}
        }
    }
    sketch.body *= size;
    sketch.height *= size;
    let mut weight = base.mass * size.powi(3);

    // Proportions.
    if read.both(&["long", "longue", "haut"], LEG_WORDS) {
        sketch.height *= 1.35;
        read.note("longues pattes");
    }
    if !read.has(&["plus"]) && read.both(&["court"], LEG_WORDS) {
        sketch.height *= 0.75;
        read.note("pattes courtes");
    }
    if read.both(&["fin", "mince", "maigre", "thin"], LEG_WORDS) {
        sketch.thickness = 0.65;
        read.note("pattes fines");
    }
    if read.both(
        &["epais", "epaisse", "massif", "massive", "thick"],
        LEG_WORDS,
    ) || read.has(&["trapu"])
    {
        sketch.thickness = 1.5;
        read.note("pattes épaisses");
    }
    let mut head = base.head * size;
    let mut tail = base.tail * size;
    if read.near(&["sans", "no"], &["tete", "head"]) {
        head = 0.0;
        read.note("sans tête");
    } else if read.both(
        &["gros", "grosse", "enorme", "grande", "big"],
        &["tete", "head"],
    ) {
        head = head.max(0.3 * sketch.body.y) * 1.6;
        read.note("grosse tête");
    }
    if read.near(&["sans", "no"], &["queue", "tail"]) {
        tail = 0.0;
        read.note("sans queue");
    } else if read.has(&["queue", "tail"]) {
        let long = read.both(&["long", "longue", "grande"], &["queue", "tail"]);
        tail = tail.max(0.4 * sketch.body.z) * if long { 1.8 } else { 1.0 };
        read.note(if long { "longue queue" } else { "une queue" });
    }
    let front = read.both(
        &["lourd", "poids", "charge", "heavy"],
        &["devant", "avant", "front"],
    );
    let rear = read.both(
        &["lourd", "poids", "charge", "heavy"],
        &["derriere", "arriere", "back", "rear"],
    );
    let front_weight = match (front, rear) {
        (true, false) => 0.6,
        (false, true) => -0.6,
        _ => 0.0,
    };
    if front_weight != 0.0 {
        read.note(if front {
            "lourde devant"
        } else {
            "lourde derrière"
        });
    } else if read.has(&["lourd", "heavy"]) && mass.is_none() {
        weight *= 1.6;
        read.note("lourde");
    } else if read.has(&["leger", "legere", "light"]) && mass.is_none() {
        weight *= 0.6;
        read.note("légère");
    }
    if let Some(m) = mass {
        weight = m;
        read.note(format!("{m} kg"));
    }
    let mut strength = 1.0;
    if read.has(&["fort", "muscle", "puissant", "costaud", "strong"]) {
        strength = 1.5;
        read.note("muscles puissants");
    } else if read.has(&["faible", "fatigue", "weak"]) {
        strength = 0.8;
        read.note("muscles faibles");
    }
    let color = COLORS.iter().find(|(n, _)| read.has(&[n]));
    if let Some((name, _)) = color {
        read.note(format!("couleur : {name}"));
    }

    // Une patte en moins.
    if read.near(&["manque", "perdu", "missing"], LEG_WORDS)
        || read.near(&["patte", "leg"], &["manquante", "coupee", "missing"])
    {
        let side = usize::from(!read.has(&["gauche", "left"]));
        if legs[0] + legs[1] > 2 {
            legs[side] -= 1;
            sketch.legs = legs;
            read.note("une patte en moins");
        }
    }
    read.note(format!("{} pattes à gauche, {} à droite", legs[0], legs[1]));

    let mut plan = CreaturePlan {
        version: PLAN_VERSION,
        name: name_of(text, base.label),
        text: text.trim().to_owned(),
        mass: weight,
        body: sketch.body,
        front_weight,
        legs: Vec::new(),
        head,
        tail,
        strength,
        color: color.map_or(base.color, |(_, c)| *c),
    };
    plan.legs = draw_legs(&sketch, &plan);

    // Une patte plus courte : le corps penche ou se rattrape, le cerveau s'y fera.
    let limps = read.has(&[
        "asymetrique",
        "boiteux",
        "boiteuse",
        "bancal",
        "lopsided",
        "asymmetric",
    ]) || read.near(&["patte", "jambe"], &["plus"]) && read.has(&["court", "short"]);
    if limps {
        let left = !read.has(&["droit", "droite", "right"]);
        let back = read.has(&["arriere", "derriere", "back"]);
        shorten(&mut plan, left, back);
        read.note(format!(
            "patte {} {} plus courte",
            if back { "arrière" } else { "avant" },
            if left { "gauche" } else { "droite" }
        ));
    }
    plan.validate()?;
    let understood = read.understood;
    Ok(Described { plan, understood })
}

fn side_of(word: &str) -> Option<usize> {
    match word {
        "gauche" | "left" => Some(0),
        "droite" | "right" => Some(1),
        _ => None,
    }
}

/// Nom court : le genre et ce qui suit, sans l'article.
fn name_of(text: &str, fallback: &str) -> String {
    let name: String = text
        .trim()
        .split([',', '.', ';'])
        .next()
        .unwrap_or_default()
        .split_whitespace()
        .skip_while(|w| {
            ["une", "un", "le", "la", "des", "a", "an", "the"].contains(&w.to_lowercase().as_str())
        })
        .take(6)
        .collect::<Vec<_>>()
        .join(" ");
    if name.is_empty() {
        fallback.to_owned()
    } else {
        name
    }
}

/// Raccourcit de 15 % la patte la plus en avant (ou en arrière) d'un côté.
fn shorten(plan: &mut CreaturePlan, left: bool, back: bool) {
    let wanted = if left { -1.0 } else { 1.0 };
    let far = |l: &&mut Leg| if back { l.hip.z } else { -l.hip.z };
    let leg = plan
        .legs
        .iter_mut()
        .filter(|l| l.side() == wanted)
        .max_by(|a, b| far(a).total_cmp(&far(b)));
    if let Some(leg) = leg {
        let cut = 0.85;
        leg.upper *= cut;
        leg.lower *= cut;
        // Le bout reste au sol, la patte s'ouvre moins : il se rapproche sous la hanche.
        let line = leg.foot - leg.hip;
        let most = (leg.upper + leg.lower) * 0.97;
        let flat = line.with_y(0.0);
        let side = (most * most - line.y * line.y)
            .max(0.0)
            .sqrt()
            .min(flat.length());
        leg.foot = leg.hip + flat.normalize_or_zero() * side + Vec3::Y * line.y;
        if leg.foot.distance(leg.hip) > most {
            leg.foot = leg.hip + Vec3::NEG_Y * most;
        }
        // Trop courte pour toucher : les autres plient, comme chez un animal qui boite.
        let ground = leg.foot.y;
        for other in &mut plan.legs {
            other.foot.y = other.foot.y.max(ground);
        }
    }
}

fn draw_legs(s: &Sketch, plan: &CreaturePlan) -> Vec<Leg> {
    let half = s.body * 0.5;
    let count = (s.legs[0] + s.legs[1]) as f32;
    // Section d'un os portant ce poids : la force croît comme la section.
    let load = plan.mass / count;
    let radius = (0.0135 * load.powf(0.38) * s.thickness).clamp(0.05 * s.height, 0.16 * s.height);
    let mut legs = Vec::new();
    for (k, n) in s.legs.into_iter().enumerate() {
        let side = if k == 0 { -1.0 } else { 1.0 };
        for i in 0..n {
            // −1 à l'avant, 1 à l'arrière ; une patte seule de son côté est au milieu.
            let t = if n > 1 {
                2.0 * i as f32 / (n - 1) as f32 - 1.0
            } else {
                0.0
            };
            legs.push(match s.gait {
                Gait::Upright => {
                    // Les pieds sous le centre de masse.
                    let z = plan.trunk_centre().z;
                    let hip = Vec3::new(side * (0.55 * half.x).max(1.3 * radius), -0.6 * half.y, z);
                    Leg {
                        hip,
                        foot: hip + Vec3::new(0.02 * side * s.height, -s.height, 0.0),
                        upper: 0.54 * s.height,
                        lower: 0.54 * s.height,
                        radius: 0.8 * radius,
                        sole: 0.36 * s.height,
                        bend: Bend::Front,
                    }
                }
                Gait::Under => {
                    let hip = Vec3::new(side * 0.6 * half.x, -0.5 * half.y, t * 0.78 * half.z);
                    Leg {
                        hip,
                        foot: hip + Vec3::new(0.08 * side * s.height, -s.height, 0.0),
                        upper: 0.56 * s.height,
                        lower: 0.56 * s.height,
                        radius,
                        sole: 0.0,
                        bend: if t < 0.0 { Bend::Back } else { Bend::Front },
                    }
                }
                Gait::Spread => {
                    let fan = 0.95 * t * (1.0 - 1.0 / (n as f32 + 1.0));
                    let way = Vec3::new(side * fan.cos(), 0.0, fan.sin());
                    let out = 1.35 * s.height;
                    let hip = Vec3::new(side * 0.8 * half.x, 0.0, t * 0.7 * half.z);
                    let foot = hip + way * out + Vec3::NEG_Y * s.height;
                    let reach = foot.distance(hip);
                    Leg {
                        hip,
                        foot,
                        upper: 0.58 * reach,
                        lower: 0.72 * reach,
                        radius: 0.75 * radius,
                        sole: 0.0,
                        bend: Bend::Up,
                    }
                }
            });
        }
    }
    legs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sentences_become_bodies() {
        for (text, left, right) in [
            ("une araignée à six pattes, lourde devant", 3, 3),
            ("un oiseau à deux pattes", 1, 1),
            ("Un chien rouge de 40 kg", 2, 2),
            ("un crabe géant à 8 pattes", 4, 4),
            (
                "une bête bancale avec trois pattes à gauche et deux à droite",
                3,
                2,
            ),
            ("a small spider with six legs", 3, 3),
            ("un truc jamais vu", 2, 2),
            ("un loup à qui il manque une patte arrière gauche", 1, 2),
            ("un cheval boiteux", 2, 2),
            ("un mille-pattes de 2 m", 6, 6),
            ("un robot bipède de 1,80 m de haut", 1, 1),
        ] {
            let d = describe(text).unwrap_or_else(|e| panic!("{text} : {e}"));
            let on = |s: f32| d.plan.legs.iter().filter(|l| l.side() == s).count();
            assert_eq!(
                (on(-1.0), on(1.0)),
                (left, right),
                "{text} : {:?}",
                d.understood
            );
        }
    }

    #[test]
    fn words_change_the_body() {
        let plain = describe("un chien").unwrap().plan;
        assert_eq!(describe("un chien de 40kg").unwrap().plan.mass, 40.0);
        assert!(describe("un chien lourd devant").unwrap().plan.front_weight > 0.0);
        assert!(describe("un grand chien").unwrap().plan.mass > 2.0 * plain.mass);
        // Une grosse tête ne fait pas un gros chien.
        let headed = describe("un chien avec une grosse tête").unwrap().plan;
        assert_eq!(headed.mass, plain.mass);
        assert!(headed.head > plain.head);
        assert!(
            describe("un chien aux longues pattes")
                .unwrap()
                .plan
                .leg_length()
                > plain.leg_length()
        );
        let tall = describe("un robot de 2 m de haut").unwrap().plan;
        assert!((tall.stand_height() + 0.5 * tall.body.y - 2.0).abs() < 0.35);
        let limping = describe("un chien à la patte avant gauche plus courte")
            .unwrap()
            .plan;
        assert_ne!(limping.legs[0].upper, limping.legs[2].upper);
        assert_eq!(limping.legs[1].upper, plain.legs[1].upper);
        // Les autres pattes plient pour qu'elle touche le sol.
        assert_eq!(limping.legs[0].foot.y, limping.legs[1].foot.y);
    }

    #[test]
    fn impossible_bodies_are_explained() {
        let e = describe("une bête à 40 pattes").unwrap_err().to_string();
        assert!(e.contains("2 à 12"), "{e}");
    }
}
