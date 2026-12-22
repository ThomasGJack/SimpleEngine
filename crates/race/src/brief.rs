//! D'une phrase à un jeu : mots reconnus en français et en anglais.
//!
//! L'IA peut aussi donner chaque réglage par son nom ; la phrase ne fixe que ce qu'elle dit,
//! tout le reste garde des valeurs qui marchent.

use se_gen::Rng;

use crate::layout::TrackRequest;
use crate::settings::{
    CarSpec, CarStyle, Difficulty, Family, Handling, Landscape, MAX_CARS, RaceGame, RaceMode,
    WATER_WIDTH, default_grid, is_night,
};

/// Jeu demandé : réglages, tracé, ciel et nombre de joueurs en réseau.
#[derive(Debug, Clone, PartialEq)]
pub struct Brief {
    /// Phrase d'origine.
    pub description: String,
    /// Réglages du jeu.
    pub game: RaceGame,
    /// Tracé demandé.
    pub track: TrackRequest,
    /// Heure (0 à 24).
    pub time_of_day: f32,
    /// Météo (nom du composant `Environment`).
    pub weather: String,
    /// Joueurs en réseau au plus.
    pub players: u32,
    /// Ce que la phrase demande et que le jeu créé ne fait pas, ou fait autrement.
    pub notes: Vec<String>,
}

pub use se_vehicle::paint::{COLORS, color_of};

fn number(word: &str) -> Option<f32> {
    if let Ok(n) = word.replace(',', ".").parse::<f32>() {
        return Some(n);
    }
    let words = [
        ("un", 1.0),
        ("une", 1.0),
        ("deux", 2.0),
        ("two", 2.0),
        ("trois", 3.0),
        ("three", 3.0),
        ("quatre", 4.0),
        ("four", 4.0),
        ("cinq", 5.0),
        ("five", 5.0),
        ("six", 6.0),
        ("sept", 7.0),
        ("seven", 7.0),
        ("huit", 8.0),
        ("eight", 8.0),
        ("neuf", 9.0),
        ("nine", 9.0),
        ("dix", 10.0),
        ("dizaine", 10.0),
        ("ten", 10.0),
        ("onze", 11.0),
        ("douze", 12.0),
        ("douzaine", 12.0),
        ("twelve", 12.0),
        ("treize", 13.0),
        ("quatorze", 14.0),
        ("quinze", 15.0),
        ("quinzaine", 15.0),
        ("seize", 16.0),
        ("vingt", 20.0),
        ("vingtaine", 20.0),
        ("twenty", 20.0),
        ("trente", 30.0),
    ];
    words.iter().find(|(w, _)| *w == word).map(|(_, n)| *n)
}

/// Texte en minuscules, sans accents.
pub(crate) fn fold(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .map(|c| match c {
            'à' | 'â' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' => 'i',
            'ô' | 'ö' => 'o',
            'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            c => c,
        })
        .collect()
}

/// Unités qui prennent le nombre placé devant elles : « 3 tours, voitures rouges » ne donne pas
/// trois voitures.
const UNITS: &[&str] = &[
    "tour", "lap", "voiture", "car", "joueur", "player", "km", "m", "metre", "minute", "min",
    "seconde", "kmh", "h", "heure", "degre", "kg", "ch", "chevaux", "moto", "bateau", "boat",
    "scooter",
];

/// Mots qui désignent les autres pilotes.
const OPPONENTS: &[&str] = &[
    "adversaire",
    "concurrent",
    "opponent",
    "rival",
    "rivaux",
    "ennemi",
    "autre",
    "other",
];

/// Mots qui désignent un véhicule de la course.
const CARS: &[&str] = &[
    "voiture",
    "car",
    "bolide",
    "pilote",
    "caisse",
    "auto",
    "kart",
    "moto",
    "motard",
    "motocross",
    "motorbike",
    "motorcycle",
    "scooter",
    "vespa",
    "bateau",
    "boat",
    "speedboat",
    "vedette",
    "yacht",
    "hors",
    "jet",
    "jetski",
];

/// Mots d'une moto ou d'un bateau, et l'allure qu'ils demandent. « hors » et « jet » ne comptent
/// que devant « bord » et « ski ».
const RIDES: &[(&str, CarStyle)] = &[
    ("moto", CarStyle::Moto),
    ("motard", CarStyle::Moto),
    ("motorbike", CarStyle::Moto),
    ("motorcycle", CarStyle::Moto),
    ("motogp", CarStyle::MotoSport),
    ("superbike", CarStyle::MotoSport),
    ("motocross", CarStyle::MotoCross),
    ("scooter", CarStyle::Scooter),
    ("vespa", CarStyle::Scooter),
    ("bateau", CarStyle::Speedboat),
    ("boat", CarStyle::Speedboat),
    ("speedboat", CarStyle::Speedboat),
    ("offshore", CarStyle::Speedboat),
    ("hors", CarStyle::Speedboat),
    ("vedette", CarStyle::Launch),
    ("yacht", CarStyle::Launch),
    ("jet", CarStyle::JetSki),
    ("jetski", CarStyle::JetSki),
];

/// Le mot commence par ce début. Un début court (4 lettres au plus) doit être le mot entier,
/// au pluriel ou non : « car » n'est pas dans « carte ».
fn matches(word: &str, stem: &str) -> bool {
    if stem.len() <= 4 {
        word == stem || word.strip_suffix(['s', 'x']) == Some(stem)
    } else {
        word.starts_with(stem)
    }
}

/// Texte découpé en mots simples, en minuscules et sans accents.
struct Words {
    all: Vec<String>,
    /// Mot refusé par la phrase : « barrières » dans « sans barrières ».
    refused: Vec<bool>,
}

impl Words {
    fn new(text: &str) -> Self {
        let plain: String = fold(text)
            .replace("km/h", "kmh")
            .chars()
            .map(|c| match c {
                c if c.is_alphanumeric() || c == ',' || c == '.' => c,
                _ => ' ',
            })
            .collect();
        let mut all = Vec::new();
        for word in plain.split_whitespace() {
            let word = word.trim_matches([',', '.']);
            if word.is_empty() {
                continue;
            }
            // Unité collée au nombre : « 8km », « 15m ».
            let digits = word.trim_end_matches(char::is_alphabetic);
            let unit = &word[digits.len()..];
            if !digits.is_empty() && number(digits).is_some() && UNITS.contains(&unit) {
                all.extend([digits.to_owned(), unit.to_owned()]);
            } else {
                all.push(word.to_owned());
            }
        }
        // Le refus porte sur le premier mot plein qui suit.
        let mut refused = vec![false; all.len()];
        let mut open = false;
        for (word, refused) in all.iter().zip(&mut refused) {
            match word.as_str() {
                "sans" | "pas" | "aucun" | "aucune" | "ni" | "without" | "no" | "zero" | "0" => {
                    open = true;
                }
                "de" | "d" | "des" | "du" | "la" | "le" | "les" | "l" | "un" | "une" | "a"
                | "any" | "the" | "trop" | "tres" | "autre" | "autres" | "other" => {}
                _ => *refused = std::mem::take(&mut open),
            }
        }
        Self { all, refused }
    }

    /// Place du premier mot demandé qui commence par un de ces débuts.
    fn find(&self, stems: &[&str]) -> Option<usize> {
        (0..self.all.len())
            .find(|&i| !self.refused[i] && stems.iter().any(|s| matches(&self.all[i], s)))
    }

    /// Un de ces mots est demandé.
    fn any(&self, stems: &[&str]) -> bool {
        self.find(stems).is_some()
    }

    /// Un de ces mots est refusé (« sans … », « pas de … »).
    fn without(&self, stems: &[&str]) -> bool {
        self.all
            .iter()
            .zip(&self.refused)
            .any(|(w, refused)| *refused && stems.iter().any(|s| matches(w, s)))
    }

    /// Ces mots se suivent.
    fn sequence(&self, words: &[&str]) -> bool {
        self.all
            .windows(words.len())
            .any(|w| w.iter().zip(words).all(|(a, b)| a == b))
    }

    /// Couleur nommée la plus proche après la place `from` (et avant `to`), accordée ou non
    /// (« noire », « blanches », « violette »).
    fn color(&self, from: usize, to: usize) -> Option<(usize, &'static str)> {
        let to = to.min(self.all.len());
        (from.min(to)..to).find_map(|i| Some((i, se_vehicle::paint::color_word(&self.all[i])?)))
    }

    /// Nombres placés juste avant un de ces mots (« 8 petites voitures »), avec la place du mot
    /// et si le nombre n'est que l'article « un », « une ».
    fn counts<'a>(&'a self, stems: &'a [&str]) -> impl Iterator<Item = (f32, usize, bool)> + 'a {
        self.all.iter().enumerate().filter_map(move |(i, w)| {
            if !stems.iter().any(|s| matches(w, s)) {
                return None;
            }
            self.all[i.saturating_sub(2)..i]
                .iter()
                .rev()
                .take_while(|w| !UNITS.iter().any(|u| matches(w, u)))
                .find_map(|w| Some((number(w)?, i, matches!(w.as_str(), "un" | "une"))))
        })
    }

    /// Premier véhicule nommé entre deux places : une allure précise, ou `None` pour « une
    /// voiture » et « des motos », dont la grille varie.
    fn ride(&self, from: usize, to: usize) -> Option<(Family, Option<CarStyle>)> {
        let to = to.min(self.all.len());
        for i in from.min(to)..to {
            if self.refused[i] {
                continue;
            }
            let word = &self.all[i];
            let next = self.all.get(i + 1).map_or("", String::as_str);
            if ["voiture", "car", "bolide", "auto", "kart"]
                .iter()
                .any(|s| matches(word, s))
            {
                return Some((Family::Car, None));
            }
            let Some((stem, style)) = RIDES.iter().find(|(s, _)| matches(word, s)) else {
                continue;
            };
            let style = match *stem {
                "hors" if next.starts_with("bord") => Some(CarStyle::Speedboat),
                "jet" if next.starts_with("ski") => Some(CarStyle::JetSki),
                "hors" | "jet" => continue,
                "moto" | "motard" | "motorbike" | "motorcycle" => match next {
                    "cross" | "crosses" => Some(CarStyle::MotoCross),
                    "gp" | "sport" | "sportive" | "sportives" => Some(CarStyle::MotoSport),
                    _ => None,
                },
                "bateau" | "boat" => None,
                _ => Some(*style),
            };
            let family = style.unwrap_or(match *stem {
                "bateau" | "boat" => CarStyle::Speedboat,
                _ => CarStyle::Moto,
            });
            return Some((family.family(), style));
        }
        None
    }

    /// Premier de ces nombres.
    fn count(&self, stems: &[&str]) -> Option<f32> {
        self.counts(stems).next().map(|(n, ..)| n)
    }
}

/// Paysage nommé en premier ; la neige seule fait penser à la montagne.
fn landscape_of(w: &Words) -> Landscape {
    [
        (
            Landscape::Desert,
            &["desert", "dune", "canyon", "sable", "cactus"][..],
        ),
        (
            Landscape::Mountain,
            &["montagne", "mountain", "alpes", "alpin", "col"],
        ),
        (
            Landscape::Forest,
            &["foret", "forest", "sapin", "bois", "campagne"],
        ),
        (
            Landscape::City,
            &["ville", "city", "urbain", "rue", "immeuble", "street"],
        ),
        (
            Landscape::Island,
            &["ile", "island", "plage", "beach", "mer", "tropi"],
        ),
    ]
    .into_iter()
    .filter_map(|(landscape, stems)| Some((w.find(stems)?, landscape)))
    .min_by_key(|(place, _)| *place)
    .map_or_else(
        || {
            if w.any(&["neige", "enneige", "snow"]) {
                Landscape::Mountain
            } else {
                Landscape::Island
            }
        },
        |(_, landscape)| landscape,
    )
}

/// Nombre de voitures demandé, celle du joueur comprise.
fn car_count(w: &Words, mode: RaceMode) -> usize {
    let solo = matches!(
        mode,
        RaceMode::TimeTrial | RaceMode::Drift | RaceMode::FreeRoam
    );
    let police = &["policier", "flic", "police"];
    // « contre 5 adversaires » : cinq en plus du joueur.
    let others = w.count(OPPONENTS).or_else(|| {
        (mode == RaceMode::Pursuit)
            .then(|| {
                w.count(police).or_else(|| {
                    w.sequence(&["voitures", "de", "police"])
                        .then(|| w.count(&["voiture"]))
                        .flatten()
                })
            })
            .flatten()
    });
    // « contre 3 voitures » : trois en plus du joueur.
    let others = others.or_else(|| {
        w.all.windows(2).find_map(|p| {
            ["contre", "against", "vs"]
                .contains(&p[0].as_str())
                .then(|| number(&p[1]).filter(|n| *n >= 2.0))
                .flatten()
        })
    });
    // « une voiture rouge » décrit celle du joueur, « une course de 6 voitures » compte.
    let cars = w.counts(CARS).find(|(_, _, article)| !article);
    if let Some(n) = others {
        n + 1.0
    } else if let Some((n, ..)) = cars {
        n
    } else if w.without(OPPONENTS) || w.without(&["concurrence", "ia", "bot"]) {
        1.0
    } else if mode == RaceMode::Pursuit {
        4.0
    } else if solo {
        1.0
    } else {
        8.0
    }
    .clamp(1.0, MAX_CARS as f32) as usize
}

/// Un véhicule nommé par la phrase.
type Ride = (Family, Option<CarStyle>);

/// Véhicules demandés : celui du joueur et ceux des autres. « une moto contre des voitures »
/// mélange ; un bateau court toujours contre des bateaux.
fn rides_of(w: &Words) -> (Ride, Ride) {
    let end = w.all.len();
    let against = w.find(&["contre", "against", "versus", "vs"]);
    let split = against.or_else(|| w.find(OPPONENTS)).unwrap_or(end);
    let water = w.sequence(&["sur", "l", "eau"]) || w.sequence(&["on", "water"]);
    let own = w
        .ride(0, split)
        .or_else(|| w.ride(split, end))
        .unwrap_or(if water {
            (Family::Boat, None)
        } else {
            (Family::Car, None)
        });
    let others = w.ride(split, end).unwrap_or(own);
    if (own.0 == Family::Boat) == (others.0 == Family::Boat) {
        (own, others)
    } else {
        (own, own)
    }
}

/// Largeur de la route, ou du chenal d'un circuit sur l'eau (m).
fn width_of(w: &Words, water: bool) -> f32 {
    let wide = |i: usize| {
        let near = &w.all[i.saturating_sub(3)..(i + 4).min(w.all.len())];
        near.iter().any(|w| w.starts_with("large") || w == "wide")
    };
    if let Some((n, ..)) = w
        .counts(&["m", "metre", "meter"])
        .find(|(_, i, _)| wide(*i))
    {
        n.clamp(if water { 16.0 } else { 6.0 }, 30.0)
    } else if w.any(&["large", "wide"]) {
        if water { 30.0 } else { 18.0 }
    } else if w.any(&["etroit", "narrow"]) {
        if water { 18.0 } else { 8.0 }
    } else if water {
        WATER_WIDTH
    } else {
        12.0
    }
}

/// Longueur du tracé (m).
fn length_of(w: &Words, closed: bool, water: bool) -> f32 {
    let metres = w
        .counts(&["m", "metre", "meter"])
        .find(|(n, ..)| *n >= 100.0);
    let small = |size: &[&str]| {
        w.all.windows(2).any(|p| {
            size.contains(&p[0].as_str()) && ["circuit", "tour", "piste"].contains(&p[1].as_str())
        })
    };
    if let Some(km) = w.count(&["km", "kilometre"]) {
        km * 1000.0
    } else if let Some((m, ..)) = metres {
        m
    } else if w.any(&["court", "short"]) || small(&["petit", "petite", "mini", "small"]) {
        800.0
    } else if w.any(&["long", "longue"]) || small(&["grand", "grande", "immense", "big"]) || !closed
    {
        2600.0
    } else if water {
        1800.0
    } else {
        1300.0
    }
}

/// Demandes que le jeu créé ne suit pas : dites, jamais ignorées en silence.
fn notes_of(w: &Words, asked_cars: Option<f32>, (length, shortest): (f32, f32)) -> Vec<String> {
    let mut notes = Vec::new();
    let mut note = |found: bool, text: &str| {
        if found {
            notes.push(text.to_owned());
        }
    };
    note(
        w.any(&[
            "camion",
            "truck",
            "quad",
            "velo",
            "avion",
            "helico",
            "bus",
            "voilier",
            "pirogue",
            "sousmarin",
        ]),
        "les courses se font en voiture, en moto ou en bateau à moteur ; un autre véhicule se crée avec vehicle_design et se conduit hors course",
    );
    note(
        w.any(&["kart", "mario"]),
        "pas de carrosserie de kart : des citadines courent à la place ; race_cars accepte un modèle .glb (`model`)",
    );
    note(
        w.any(&["f1", "monoplace"]) || w.sequence(&["formule", "1"]),
        "pas de carrosserie de monoplace : des GT courent à la place ; race_cars accepte un modèle .glb (`model`)",
    );
    note(
        w.sequence(&["ecran", "partage"]) || w.sequence(&["split", "screen"]),
        "pas d'écran partagé : chaque joueur a son écran et rejoint la partie en réseau",
    );
    note(
        w.any(&["volcan", "lune", "espace", "jungle", "mars", "savane"]),
        "paysage demandé absent : choisir île, forêt, désert, montagne ou ville avec race_scenery",
    );
    if let Some(n) = asked_cars.filter(|n| *n > MAX_CARS as f32) {
        notes.push(format!("{n:.0} voitures demandées : {MAX_CARS} au plus"));
    }
    if !(shortest..=6000.0).contains(&length) {
        notes.push(format!(
            "longueur de {length:.0} m demandée : de {shortest:.0} à 6000 m pour cette largeur de route"
        ));
    }
    notes
}

impl Brief {
    /// Lit la phrase. Ne se trompe jamais : ce qui n'est pas dit prend une valeur sûre.
    #[must_use]
    pub fn from_text(description: &str) -> Self {
        let w = Words::new(description);
        let seed = Rng::seed_from(description.trim()) % 100_000;
        let landscape = landscape_of(&w);
        let mode = if w.any(&["poursuit", "chase", "police", "echapp", "evad", "flic"]) {
            RaceMode::Pursuit
        } else if w.any(&["derap", "drift", "glisse"]) {
            RaceMode::Drift
        } else if w.any(&["chrono", "trial"]) || w.sequence(&["la", "montre"]) {
            RaceMode::TimeTrial
        } else if w.any(&[
            "libre", "balade", "promen", "explor", "roam", "ouvert", "open",
        ]) {
            RaceMode::FreeRoam
        } else {
            RaceMode::Race
        };
        let asked_players = w
            .count(&["joueur", "player", "ami", "personne"])
            .map(|n| n.clamp(1.0, MAX_CARS as f32) as usize);
        // Une voiture par joueur annoncé, et jamais plus de places que de voitures.
        let count = car_count(&w, mode).max(asked_players.unwrap_or(1));
        let players = asked_players.unwrap_or(4).min(count) as u32;
        let (own, others) = rides_of(&w);
        let water = own.0 == Family::Boat;
        let mut cars = default_grid(count, own.0);
        if others.0 != own.0 {
            cars.truncate(1);
            cars.extend(default_grid(count, others.0).into_iter().skip(1));
        }
        style_cars(&w, mode, (own.1, others.1), &mut cars);
        let closed = !w.any(&["rallye", "speciale", "sprint", "rally"])
            && mode != RaceMode::Pursuit
            || w.any(&["circuit", "tour", "boucle", "lap"]);
        let time_of_day = if w.any(&["nuit", "night", "nocturne"]) {
            22.0
        } else if w.any(&["coucher", "crepuscule", "sunset", "soir"]) {
            17.1
        } else if w.any(&["aube", "lever", "matin", "sunrise"]) {
            7.2
        } else {
            14.5
        };
        let traffic = ["trafic", "traffic", "circulation"];
        let game = RaceGame {
            title: title(mode, landscape, own.0),
            mode,
            laps: w
                .count(&["tour", "lap"])
                .map_or(3, |n| n.clamp(1.0, 99.0) as u32),
            // Seule la poursuite se joue à la durée.
            duration: w
                .count(&["minute", "min"])
                .map(|n| n * 60.0)
                .or_else(|| w.count(&["seconde", "second"]))
                .map_or(120.0, |s| s.clamp(10.0, 3600.0)),
            difficulty: if w.any(&["difficile", "dur", "hard", "expert", "impossible"]) {
                Difficulty::Hard
            } else if w.any(&["facile", "easy", "debutant", "enfant", "simple"]) {
                Difficulty::Easy
            } else {
                Difficulty::Normal
            },
            cars,
            traffic: if w.any(&traffic) || mode == RaceMode::FreeRoam && !w.without(&traffic) {
                10
            } else {
                0
            },
            closed,
            width: width_of(&w, water),
            barriers: mode != RaceMode::FreeRoam
                && !w.without(&["barrier", "glissiere", "rail", "mur"]),
            landscape,
            lit: is_night(time_of_day),
            seed,
            music: if w.without(&["musique", "music"]) {
                String::new()
            } else {
                crate::sounds::default_music()
            },
            ..RaceGame::default()
        };
        // Une route large demande des virages larges, donc un tracé assez long.
        let shortest = 25.0 * game.width;
        let asked = length_of(&w, closed, water);
        let length = asked.max(shortest.max(300.0));
        let asked_cars = w.counts(CARS).map(|(n, ..)| n).reduce(f32::max);
        Self {
            description: description.trim().to_owned(),
            track: TrackRequest {
                length: length.min(6000.0),
                twisty: if w.any(&["sinueu", "virage", "twist", "technique"]) {
                    0.85
                } else if w.any(&["rapide", "fast", "ovale", "vitesse"]) {
                    0.2
                } else if water {
                    0.35
                } else {
                    0.5
                },
                relief: if w.any(&["plat", "flat"]) {
                    0.05
                } else if landscape == Landscape::Mountain
                    || w.any(&["relief", "colline", "vallon"])
                {
                    0.8
                } else {
                    0.45
                },
                seed,
            },
            time_of_day,
            weather: if w.any(&["neige", "enneige", "snow", "hiver"]) {
                "snow"
            } else if w.any(&["orage", "tempete", "storm"]) {
                "storm"
            } else if w.any(&["pluie", "rain", "pleut"]) {
                "rain"
            } else if w.any(&["brouillard", "fog", "brume"]) {
                "fog"
            } else {
                "clear"
            }
            .to_owned(),
            players,
            notes: notes_of(&w, asked_cars, (asked, shortest.max(300.0))),
            game,
        }
    }
}

/// Voiture du joueur (style, couleur, conduite) et des autres d'après la phrase.
fn style_cars(
    w: &Words,
    mode: RaceMode,
    (own_ride, other_rides): (Option<CarStyle>, Option<CarStyle>),
    cars: &mut [CarSpec],
) {
    let water = cars
        .first()
        .is_some_and(|c| c.style.family() == Family::Boat);
    let style = if w.any(&["muscle", "americaine"]) {
        Some(CarStyle::Muscle)
    } else if w.any(&["rallye", "rally"]) {
        Some(CarStyle::Rally)
    } else if w.any(&["citadine", "kart"]) {
        Some(CarStyle::City)
    } else if w.any(&["supercar", "gt", "f1", "monoplace"]) || w.sequence(&["formule", "1"]) {
        Some(CarStyle::Gt)
    } else if w.any(&["sportive", "sport"]) {
        Some(CarStyle::Sport)
    } else {
        None
    };
    let handling = if w.any(&["derap", "drift", "glisse"]) {
        Handling::Slippery
    } else if w.any(&["simulation", "simulateur", "realiste"]) {
        Handling::Realistic
    } else if w.any(&["exigeant"]) {
        Handling::Normal
    } else {
        Handling::Easy
    };
    let end = w.all.len();
    // « ma voiture est bleue, les autres sont jaunes » : une couleur pour chacun.
    let others_at = w.find(OPPONENTS).unwrap_or(end);
    let others = w.color(others_at, end).map(|c| c.1);
    let own = w.color(0, others_at);
    // « trois voitures rouges » : toutes ; « une voiture rouge » : la sienne.
    let all = own.filter(|(i, _)| {
        w.all[*i].ends_with('s') && !w.all[*i].starts_with("gris")
            || w.all[*i].starts_with("grises")
    });
    let color = own.map(|c| c.1);
    let others = others.or(all.map(|c| c.1));
    for (i, car) in cars.iter_mut().enumerate() {
        car.handling = handling;
        if mode == RaceMode::Pursuit && i > 0 {
            *car = CarSpec {
                name: format!("Police {i}"),
                style: if water {
                    CarStyle::Speedboat
                } else {
                    CarStyle::Police
                },
                color: "#f1f1ee".to_owned(),
                handling,
                ..CarSpec::default()
            };
            continue;
        }
        let ride = if i == 0 { own_ride } else { other_rides };
        let sporty = matches!(style, Some(CarStyle::Sport | CarStyle::Gt));
        match car.style.family() {
            Family::Car => car.style = style.unwrap_or(car.style),
            Family::Bike if ride.is_none() && sporty => car.style = CarStyle::MotoSport,
            Family::Bike | Family::Boat => {
                if let Some(ride) = ride {
                    // Une allure précise garde sa propre vitesse de pointe.
                    car.style = ride;
                    car.max_speed_kmh = None;
                }
            }
        }
        if let Some(color) = if i == 0 { color } else { others } {
            car.color = color.to_owned();
        }
    }
    // Pas deux voitures de la même couleur que celle du joueur, sauf si c'est demandé.
    if let Some(color) = color
        && others.is_none()
        && let Some(twin) = cars.iter_mut().skip(1).find(|c| c.color == color)
    {
        twin.color = "#2aa7a0".to_owned();
    }
}

/// Titre donné d'office à un jeu de ce mode dans ce paysage, pour ces véhicules.
#[must_use]
pub fn title(mode: RaceMode, landscape: Landscape, family: Family) -> String {
    let place = match landscape {
        Landscape::Island => "de l'île",
        Landscape::Forest => "de la forêt",
        Landscape::Desert => "du désert",
        Landscape::Mountain => "de la montagne",
        Landscape::City => "de la ville",
    };
    match mode {
        RaceMode::Race => match family {
            Family::Car => format!("Grand Prix {place}"),
            Family::Bike => format!("Grand Prix moto {place}"),
            Family::Boat => format!("Régate à moteur {place}"),
        },
        RaceMode::TimeTrial => format!("Chrono {place}"),
        RaceMode::Drift => format!("Dérapage {place}"),
        RaceMode::Pursuit => format!("Fugitif {place}"),
        RaceMode::FreeRoam if family == Family::Boat => format!("Les eaux {place}"),
        RaceMode::FreeRoam => format!("Les routes {place}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_roadmap_sentence_gives_the_expected_game() {
        let b = Brief::from_text("fais-moi un jeu de course avec 8 voitures sur une île");
        assert_eq!(b.game.mode, RaceMode::Race);
        assert_eq!(b.game.cars.len(), 8);
        assert_eq!(b.game.laps, 3);
        assert!(b.game.closed);
        assert_eq!(b.game.landscape, Landscape::Island);
        b.game.validate().unwrap();
        b.track.validate().unwrap();
    }

    #[test]
    fn sentences_change_what_they_mention() {
        let b = Brief::from_text(
            "Un contre-la-montre de nuit dans le désert, une petite sportive rouge facile à conduite, 5 tours",
        );
        assert_eq!(b.game.mode, RaceMode::TimeTrial);
        assert_eq!(b.game.landscape, Landscape::Desert);
        assert_eq!(b.game.laps, 5);
        assert_eq!(b.game.cars.len(), 1);
        assert_eq!(b.game.cars[0].color, "#c8161d");
        assert_eq!(b.time_of_day, 22.0);
        let b = Brief::from_text("échapper à la police en ville sous la pluie avec du trafic");
        assert_eq!(b.game.mode, RaceMode::Pursuit);
        assert!(!b.game.closed && b.game.traffic > 0);
        assert_eq!(b.weather, "rain");
        assert_eq!(b.game.cars[1].style, CarStyle::Police);
        let b = Brief::from_text("a drift game in the mountains with four players and 12 cars");
        assert_eq!((b.game.mode, b.players), (RaceMode::Drift, 4));
        assert_eq!(b.game.cars.len(), 12);
        assert_eq!(b.game.cars[0].handling, Handling::Slippery);
    }

    #[test]
    fn what_the_sentence_refuses_is_left_out() {
        let game = |text: &str| Brief::from_text(text).game;
        assert_eq!(game("une course sans adversaires").cars.len(), 1);
        assert_eq!(game("une course sans autres voitures").mode, RaceMode::Race);
        assert!(!game("une course sans barrières").barriers);
        assert_eq!(game("balade libre sans circulation").traffic, 0);
        assert!(game("une course sans musique").music.is_empty());
        let b = Brief::from_text("une course sans pluie, la nuit, pas trop difficile");
        assert_eq!((b.weather.as_str(), b.time_of_day), ("clear", 22.0));
        assert_eq!(b.game.difficulty, Difficulty::Normal);
        assert_eq!(game("course sans police en ville").mode, RaceMode::Race);
    }

    #[test]
    fn numbers_go_to_the_word_they_count() {
        let cars = |text: &str| Brief::from_text(text).game.cars.len();
        assert_eq!(cars("une voiture rouge contre 5 adversaires"), 6);
        assert_eq!(cars("un jeu de course avec une voiture de sport"), 8);
        assert_eq!(cars("course en 3 tours, voitures rapides"), 8);
        assert_eq!(cars("course sur 2 cartes"), 8);
        assert_eq!(cars("échapper à 6 voitures de police"), 7);
        assert_eq!(cars("course pour 12 joueurs"), 12);
        assert_eq!(cars("contre la montre à 3 joueurs"), 3);
        assert_eq!(Brief::from_text("contre la montre").players, 1);
        assert_eq!(cars("a race with twelve cars"), 12);
        let b = Brief::from_text("circuit de 2 km, route de 15 m de large");
        assert_eq!((b.track.length, b.game.width), (2000.0, 15.0));
        let b = Brief::from_text("circuit de 8km avec des voitures à 200 km/h");
        assert_eq!(b.track.length, 6000.0);
        assert_eq!(b.notes.len(), 1, "{:?}", b.notes);
        let b = Brief::from_text("des voitures à 200 km/h");
        assert_eq!(b.track.length, 1300.0);
        assert_eq!(Brief::from_text("un petit circuit").track.length, 800.0);
        let b = Brief::from_text("poursuite de 3 minutes");
        assert_eq!(b.game.duration, 180.0);
    }

    #[test]
    fn each_car_gets_its_own_color() {
        let colors = |text: &str| {
            let cars = Brief::from_text(text).game.cars;
            [cars[0].color.clone(), cars[1].color.clone()]
        };
        assert_eq!(
            colors("ma voiture est bleue et les autres sont jaunes"),
            ["#1f5fd0", "#f2b01e"]
        );
        assert_eq!(colors("trois voitures vertes"), ["#1c9b57", "#1c9b57"]);
        // La première couleur dite, pas la première de la liste.
        assert_eq!(colors("une voiture noire, course rouge")[0], "#17191d");
        let [mine, other] = colors("une voiture grise");
        assert_eq!(mine, "#8a939c");
        assert_ne!(other, mine);
    }

    #[test]
    fn a_landscape_wins_over_the_weather_and_polite_words_change_nothing() {
        let b = Brief::from_text("une ville sous la neige");
        assert_eq!(b.game.landscape, Landscape::City);
        assert_eq!(b.weather, "snow");
        let b = Brief::from_text("montre-moi un jeu de course");
        assert_eq!(b.game.mode, RaceMode::Race);
    }

    #[test]
    fn what_cannot_be_done_is_said() {
        for text in [
            "une course de camions",
            "un jeu de kart",
            "course de F1",
            "2 joueurs en écran partagé",
            "course sur un volcan",
            "course de 100 voitures",
        ] {
            assert_eq!(Brief::from_text(text).notes.len(), 1, "{text}");
        }
        assert!(Brief::from_text("8 voitures sur une île").notes.is_empty());
    }

    #[test]
    fn bikes_and_boats_are_asked_by_name() {
        let race = |text: &str| {
            let b = Brief::from_text(text);
            assert!(b.notes.is_empty(), "{text} : {:?}", b.notes);
            b.game.validate().unwrap();
            b.track.validate().unwrap();
            b.game
        };
        let family = |g: &RaceGame, i: usize| g.cars[i].style.family();
        let g = race("une course de 6 motos en montagne");
        assert_eq!((g.cars.len(), family(&g, 5)), (6, Family::Bike));
        assert_eq!(g.width, 12.0);
        assert_eq!(
            race("course de moto-cross").cars[3].style,
            CarStyle::MotoCross
        );
        assert_eq!(
            race("des scooters en ville").cars[0].style,
            CarStyle::Scooter
        );
        assert_eq!(
            race("une moto sportive rouge").cars[0].style,
            CarStyle::MotoSport
        );
        let g = race("une moto noire contre 3 voitures");
        assert_eq!(g.cars.len(), 4);
        assert_eq!((family(&g, 0), family(&g, 1)), (Family::Bike, Family::Car));
        let g = race("course de voitures contre des motos");
        assert_eq!((family(&g, 0), family(&g, 1)), (Family::Car, Family::Bike));
        let g = race("échapper à la police à moto");
        assert_eq!(family(&g, 0), Family::Bike);
        assert_eq!(g.cars[1].style, CarStyle::Police);

        let g = race("une course de bateaux autour d'une île");
        assert!(g.on_water() && g.cars.len() == 8 && g.width == WATER_WIDTH);
        assert_eq!(race("5 jet-skis à la plage").cars.len(), 5);
        assert_eq!(
            race("5 jet-skis à la plage").cars[4].style,
            CarStyle::JetSki
        );
        assert_eq!(
            race("course de hors-bord").cars[0].style,
            CarStyle::Speedboat
        );
        assert!(race("a boat race with four boats").cars.len() == 4);
        assert!(race("une course sur l'eau").on_water());
        assert!(race("fuir la police en bateau").on_water());
        assert!(!race("une course au bord de l'eau").on_water());
        assert!(!race("une course hors du commun").on_water());
    }

    #[test]
    fn a_color_agrees_with_its_noun_and_a_night_is_lit() {
        let b = Brief::from_text("du drift la nuit avec une muscle car noire");
        assert_eq!(b.game.cars[0].color, "#17191d");
        assert!(b.game.lit);
        let b = Brief::from_text("une petite citadine blanche");
        assert_eq!(b.game.cars[0].color, "#f4f4f2");
        assert!(!b.game.lit);
        // « vertigineux » n'est pas une couleur.
        let b = Brief::from_text("un circuit vertigineux");
        assert_eq!(b.game.cars[0].color, "#c8161d");
    }

    #[test]
    fn colors_have_names() {
        assert_eq!(color_of("Bleue").unwrap(), "#1f5fd0");
        assert_eq!(color_of("#112233").unwrap(), "#112233");
        assert!(color_of("arc-en-ciel").unwrap_err().contains("rouge"));
    }
}
