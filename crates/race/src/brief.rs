//! D'une phrase à un jeu : mots reconnus en français et en anglais.
//!
//! L'IA peut aussi donner chaque réglage par son nom ; la phrase ne fixe que ce qu'elle dit,
//! tout le reste garde des valeurs qui marchent.

use se_gen::Rng;

use crate::layout::TrackRequest;
use crate::settings::{
    CarSpec, CarStyle, Difficulty, Handling, Landscape, MAX_CARS, RaceGame, RaceMode, default_cars,
    is_night,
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
}

/// Couleurs nommées.
pub const COLORS: [(&str, &str); 16] = [
    ("rouge", "#c8161d"),
    ("red", "#c8161d"),
    ("bleu", "#1f5fd0"),
    ("blue", "#1f5fd0"),
    ("vert", "#1c9b57"),
    ("green", "#1c9b57"),
    ("jaune", "#f2b01e"),
    ("yellow", "#f2b01e"),
    ("orange", "#ef6c12"),
    ("violet", "#7a35c4"),
    ("rose", "#e0559a"),
    ("noir", "#17191d"),
    ("black", "#17191d"),
    ("blanc", "#f4f4f2"),
    ("white", "#f4f4f2"),
    ("gris", "#8a939c"),
];

/// Couleur `#rrggbb` d'un nom (« rouge ») ou d'une valeur déjà écrite ainsi.
///
/// # Errors
/// Couleur inconnue, avec la liste des noms.
pub fn color_of(text: &str) -> Result<String, String> {
    let text = text.trim().to_lowercase();
    if text.starts_with('#') && text.len() == 7 {
        return Ok(text);
    }
    COLORS
        .iter()
        .find(|(name, _)| text.starts_with(name))
        .map(|(_, hex)| (*hex).to_owned())
        .ok_or_else(|| {
            format!(
                "couleur « {text} » inconnue ; écrire #rrggbb ou : {}",
                COLORS.map(|c| c.0).join(", ")
            )
        })
}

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
        ("huit", 8.0),
        ("eight", 8.0),
        ("neuf", 9.0),
        ("dix", 10.0),
        ("ten", 10.0),
        ("douze", 12.0),
        ("quinze", 15.0),
        ("seize", 16.0),
        ("vingt", 20.0),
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

/// Texte découpé en mots simples, en minuscules et sans accents.
struct Words(Vec<String>);

impl Words {
    fn new(text: &str) -> Self {
        let plain: String = fold(text)
            .chars()
            .map(|c| match c {
                c if c.is_alphanumeric() || c == ',' || c == '.' => c,
                _ => ' ',
            })
            .collect();
        Self(
            plain
                .split_whitespace()
                .map(|w| w.trim_matches([',', '.']).to_owned())
                .filter(|w| !w.is_empty())
                .collect(),
        )
    }

    /// Un des débuts de mot est présent. Un mot court (4 lettres au plus) doit être entier.
    fn any(&self, stems: &[&str]) -> bool {
        self.0.iter().any(|w| {
            stems.iter().any(|s| {
                if s.len() <= 4 {
                    w == s || w.strip_suffix(['s', 'x']) == Some(s)
                } else {
                    w.starts_with(s)
                }
            })
        })
    }

    /// Nom de couleur, accordé ou non (« noire », « blanches », « violette »).
    fn color(&self, name: &str) -> bool {
        self.0.iter().any(|w| {
            w.strip_prefix(name)
                .is_some_and(|end| ["", "s", "e", "es", "he", "hes", "te", "tes"].contains(&end))
        })
    }

    /// Nombre juste avant un mot qui commence par un de ces débuts (« 8 petites voitures »).
    fn count(&self, stems: &[&str]) -> Option<f32> {
        self.0.iter().enumerate().find_map(|(i, w)| {
            if !stems.iter().any(|s| w.starts_with(s)) {
                return None;
            }
            self.0[i.saturating_sub(2)..i]
                .iter()
                .rev()
                .find_map(|w| number(w))
        })
    }
}

impl Brief {
    /// Lit la phrase. Ne se trompe jamais : ce qui n'est pas dit prend une valeur sûre.
    #[must_use]
    pub fn from_text(description: &str) -> Self {
        let w = Words::new(description);
        let seed = Rng::seed_from(description.trim()) % 100_000;
        let landscape = if w.any(&["desert", "dune", "canyon", "sable", "cactus"]) {
            Landscape::Desert
        } else if w.any(&[
            "montagne", "mountain", "alpes", "alpin", "col", "neige", "snow",
        ]) {
            Landscape::Mountain
        } else if w.any(&["foret", "forest", "sapin", "bois", "campagne"]) {
            Landscape::Forest
        } else if w.any(&["ville", "city", "urbain", "rue", "immeuble", "street"]) {
            Landscape::City
        } else {
            Landscape::Island
        };
        let mode = if w.any(&["poursuit", "chase", "police", "echapp", "evad", "flic"]) {
            RaceMode::Pursuit
        } else if w.any(&["derap", "drift", "glisse"]) {
            RaceMode::Drift
        } else if w.any(&["chrono", "montre", "trial"]) {
            RaceMode::TimeTrial
        } else if w.any(&[
            "libre", "balade", "promen", "explor", "roam", "ouvert", "open",
        ]) {
            RaceMode::FreeRoam
        } else {
            RaceMode::Race
        };
        let players = w
            .count(&["joueur", "player", "ami", "personne"])
            .map_or(4, |n| n.clamp(1.0, MAX_CARS as f32) as u32);
        let solo = matches!(
            mode,
            RaceMode::TimeTrial | RaceMode::Drift | RaceMode::FreeRoam
        );
        let default = match mode {
            RaceMode::Pursuit => 4.0,
            _ if solo => 1.0,
            _ => 8.0,
        };
        let count = w
            .count(&[
                "voiture",
                "car",
                "pilote",
                "bolide",
                "adversaire",
                "concurrent",
            ])
            .unwrap_or(default)
            .clamp(1.0, MAX_CARS as f32) as usize;
        let mut cars = default_cars(count);
        style_cars(&w, mode, &mut cars);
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
        let game = RaceGame {
            title: title(mode, landscape),
            mode,
            laps: w
                .count(&["tour", "lap"])
                .map_or(3, |n| n.clamp(1.0, 99.0) as u32),
            difficulty: if w.any(&["difficile", "dur", "hard", "expert"]) {
                Difficulty::Hard
            } else if w.any(&["facile", "easy", "debutant", "enfant", "simple"]) {
                Difficulty::Easy
            } else {
                Difficulty::Normal
            },
            cars,
            traffic: if w.any(&["trafic", "traffic", "circulation"]) || mode == RaceMode::FreeRoam {
                10
            } else {
                0
            },
            closed,
            barriers: mode != RaceMode::FreeRoam,
            landscape,
            lit: is_night(time_of_day),
            seed,
            music: crate::sounds::default_music(),
            ..RaceGame::default()
        };
        let length = if let Some(km) = w.count(&["km", "kilometre"]) {
            km * 1000.0
        } else if w.any(&["court", "petit circuit", "short"]) {
            800.0
        } else if w.any(&["long", "grand circuit"]) || !closed {
            2600.0
        } else {
            1300.0
        };
        let snow = w.any(&["neige", "snow", "hiver"]);
        Self {
            description: description.trim().to_owned(),
            track: TrackRequest {
                length: length.clamp(300.0, 6000.0),
                twisty: if w.any(&["sinueu", "virage", "twist", "technique"]) {
                    0.85
                } else if w.any(&["rapide", "fast", "ovale", "vitesse"]) {
                    0.2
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
            weather: if snow {
                "snow"
            } else if w.any(&["pluie", "rain", "pleut"]) {
                "rain"
            } else if w.any(&["brouillard", "fog", "brume"]) {
                "fog"
            } else if w.any(&["orage", "tempete", "storm"]) {
                "storm"
            } else {
                "clear"
            }
            .to_owned(),
            players,
            game,
        }
    }
}

/// Voiture du joueur (style, couleur, conduite) et des autres d'après la phrase.
fn style_cars(w: &Words, mode: RaceMode, cars: &mut [CarSpec]) {
    let style = if w.any(&["muscle", "americaine"]) {
        Some(CarStyle::Muscle)
    } else if w.any(&["rallye", "rally"]) {
        Some(CarStyle::Rally)
    } else if w.any(&["citadine", "kart"]) {
        Some(CarStyle::City)
    } else if w.any(&["supercar", "gt"]) {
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
    let color = COLORS.iter().find(|(name, _)| w.color(name)).map(|c| c.1);
    for (i, car) in cars.iter_mut().enumerate() {
        car.handling = handling;
        if mode == RaceMode::Pursuit && i > 0 {
            *car = CarSpec {
                name: format!("Police {i}"),
                style: CarStyle::Police,
                color: "#f1f1ee".to_owned(),
                handling,
                ..CarSpec::default()
            };
        } else if let Some(style) = style {
            car.style = style;
        }
        if i == 0
            && let Some(color) = color
        {
            car.color = color.to_owned();
        }
    }
    // Pas deux voitures de la même couleur que celle du joueur.
    if let Some(color) = color
        && let Some(twin) = cars.iter_mut().skip(1).find(|c| c.color == color)
    {
        twin.color = "#2aa7a0".to_owned();
    }
}

fn title(mode: RaceMode, landscape: Landscape) -> String {
    let place = match landscape {
        Landscape::Island => "de l'île",
        Landscape::Forest => "de la forêt",
        Landscape::Desert => "du désert",
        Landscape::Mountain => "de la montagne",
        Landscape::City => "de la ville",
    };
    match mode {
        RaceMode::Race => format!("Grand Prix {place}"),
        RaceMode::TimeTrial => format!("Chrono {place}"),
        RaceMode::Drift => format!("Dérapage {place}"),
        RaceMode::Pursuit => format!("Fugitif {place}"),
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
