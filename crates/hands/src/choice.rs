//! Quelle prise pour quel endroit : la taille, la forme, le poids et l'usage décident, comme
//! dans la taxonomie GRASP. L'usage se devine au nom de l'objet (« marteau », « key ») ; sans
//! nom connu, la forme et le poids suffisent.

use se_ecs::Grip;

use crate::sites::{Site, Survey};

/// Ce que l'on sait d'un objet en plus de sa forme.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Need {
    /// Masse (kg).
    pub mass: f32,
    /// Prise que son usage demande.
    pub wanted: Option<Grip>,
}

impl Need {
    /// Masse connue, usage deviné au nom.
    #[must_use]
    pub fn new(name: &str, mass: f32) -> Self {
        Self {
            mass,
            wanted: usage(name),
        }
    }
}

/// Prise que demande l'usage d'un objet de ce nom (français ou anglais).
#[must_use]
pub fn usage(name: &str) -> Option<Grip> {
    const WORDS: [(Grip, &[&str]); 17] = [
        (
            Grip::Key,
            &[
                "cle", "clef", "key", "carte", "card", "badge", "billet", "ticket",
            ],
        ),
        (
            Grip::Pen,
            &[
                "stylo", "crayon", "feutre", "pinceau", "craie", "pen", "pencil", "brush", "chalk",
            ],
        ),
        (
            Grip::IndexAlong,
            &["couteau", "scalpel", "telecommande", "knife", "remote"],
        ),
        (Grip::Scissors, &["ciseaux", "scissors"]),
        (Grip::BetweenFingers, &["cigarette", "cigare", "cigar"]),
        (Grip::Chopsticks, &["baguettes", "chopsticks"]),
        (
            Grip::Hammer,
            &[
                "marteau", "hammer", "hache", "axe", "raquette", "racket", "epee", "sword",
                "batte", "bat", "poele", "pan", "masse", "mace", "pioche", "pickaxe", "club",
                "torche", "torch", "matraque", "baton",
            ],
        ),
        (
            Grip::Hook,
            &[
                "valise",
                "suitcase",
                "seau",
                "bucket",
                "panier",
                "basket",
                "sac",
                "bag",
                "mallette",
                "briefcase",
            ],
        ),
        (Grip::Tray, &["plateau", "tray"]),
        (Grip::PlateEdge, &["assiette", "plate"]),
        (
            Grip::Flat,
            &[
                "livre", "book", "feuille", "paper", "cahier", "tablette", "tablet", "dossier",
            ],
        ),
        (Grip::PowerDisk, &["couvercle", "lid"]),
        (
            Grip::PrecisionDisk,
            &["bouchon-de-bocal", "disque", "cd", "bol", "bowl"],
        ),
        (Grip::LateralTripod, &["tasse", "teacup"]),
        (Grip::Fingertips, &["flute", "harmonica", "flageolet"]),
        (
            Grip::SmallWrap,
            &["mug", "chope", "tournevis", "screwdriver"],
        ),
        (
            Grip::LargeWrap,
            &[
                "bouteille",
                "verre",
                "bottle",
                "glass",
                "canette",
                "can",
                "gobelet",
                "cup",
            ],
        ),
    ];
    let plain: String = name
        .chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'à' | 'â' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' => 'i',
            'ô' | 'ö' => 'o',
            'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            c => c,
        })
        .collect();
    // Le premier mot connu l'emporte : « tasse sur plateau » est une tasse.
    plain
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .find_map(|w| {
            let single = w.strip_suffix('s').unwrap_or(w);
            WORDS
                .iter()
                .find(|(_, words)| words.contains(&w) || words.contains(&single))
                .map(|(grip, _)| *grip)
        })
}

/// Une prise possible à un endroit, et ce qu'elle coûte avant même d'essayer.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Wish {
    pub(crate) grip: Grip,
    pub(crate) site: Site,
    pub(crate) cost: f32,
}

/// Sortie d'une plage, en parts de sa largeur : 0 dedans.
fn off(value: f32, low: f32, high: f32) -> f32 {
    let span = (high - low).max(1e-3);
    ((low - value).max(value - high) / span).max(0.0)
}

/// Convenance de `grip` pour `site` : 0 parfaite, `None` impossible.
fn fits(grip: Grip, s: &Site, need: &Need, survey: &Survey) -> Option<f32> {
    let [long, middle, small] = survey.sizes;
    let round = off(s.depth / s.width.max(1e-3), 0.6, 1.7);
    let length = s.length();
    let looped = s.gap < 0.12;
    let blob = off(long / small.max(1e-3), 0.0, 1.45);
    let heavy = need.mass;
    let edge = s.rim.1;
    let cost = match grip {
        Grip::LargeWrap if s.bar() || length > 0.07 => {
            off(s.girth(), 0.050, 0.095) + round + off(length, 0.07, 9.0)
        }
        Grip::MediumWrap if s.bar() => {
            off(s.girth(), 0.028, 0.050) + round + off(length, 0.08, 9.0)
        }
        Grip::SmallWrap if s.bar() => {
            // Une anse courte se tient aussi, avec moins de doigts.
            let least = if looped { 0.045 } else { 0.08 };
            off(s.girth(), 0.008, 0.030)
                + round
                + off(length, least, 9.0)
                + off(heavy, 0.05, 99.0) * 0.5
        }
        Grip::PowerSphere if long < 0.13 => {
            3.0 * off(s.width, 0.061, 0.09) + 2.0 * blob + 0.5 * off(heavy, 0.05, 99.0)
        }
        Grip::PowerDisk if small < 0.45 * middle => {
            // Un couvercle : pris par le tour, la paume dessus.
            off(s.width, 0.06, 0.115) + off(long / middle, 0.0, 1.25) + 0.3
        }
        Grip::Hammer if s.bar() => {
            off(s.girth(), 0.016, 0.045) + round + off(length, 0.10, 9.0) + 0.5
        }
        Grip::Hook if s.bar() && s.gap > 0.022 => {
            off(s.girth(), 0.004, 0.035)
                + off(length, 0.075, 9.0)
                + if heavy > 1.5 { 0.0 } else { 0.7 }
                + if looped { 0.0 } else { 1.0 }
        }
        Grip::Tray if middle > 0.16 && small < 0.35 * middle => {
            let flat = 1.0 - s.across.dot(survey.axes[2]).abs();
            off(s.width, 0.0, 0.06) + 6.0 * flat + 0.25
        }
        Grip::IndexAlong if s.bar() => off(s.girth(), 0.010, 0.032) + off(length, 0.09, 9.0) + 0.6,
        Grip::Ring => {
            // Tube trop court pour toute la main.
            off(s.width, 0.03, 0.07)
                + round * 0.5
                + off(length, 0.015, 0.045) * 2.0
                + if long < 1.3 * small { 0.6 } else { 0.05 }
        }
        Grip::ThreeFingerSphere if long < 0.06 => off(s.width, 0.036, 0.046) * 3.0 + 2.0 * blob,
        Grip::FourFingerSphere if long < 0.11 => off(s.width, 0.046, 0.062) * 1.5 + 2.0 * blob,
        Grip::PlateEdge if small < 0.3 * middle && middle > 0.11 => {
            off(s.width, 0.0, 0.03) + off(edge, 0.02, 0.07) * 2.0 + 0.4
        }
        Grip::Flat if small < 0.45 * middle && middle > 0.05 => {
            off(s.width, 0.0, 0.05) + off(edge, 0.015, 0.075) * 2.0 + 0.1
        }
        Grip::Scissors if survey.holes.len() >= 2 => 0.0,
        Grip::BetweenFingers if s.bar() => off(s.girth(), 0.004, 0.012) * 0.5 + 1.2,
        Grip::Key if s.width < 0.016 => {
            off(s.width, 0.0, 0.006) * 0.5 + off(long, 0.03, 0.1) + 0.25
        }
        Grip::LateralTripod if looped && s.gap > 0.014 && s.width < 0.02 => {
            off(s.gap, 0.016, 0.045) + off(s.width, 0.002, 0.012) + 0.3
        }
        Grip::Chopsticks | Grip::Pen if s.bar() => {
            off(s.girth(), 0.004, 0.014)
                + off(length, 0.09, 9.0)
                + if grip == Grip::Pen { 0.2 } else { 0.9 }
        }
        Grip::Pinch if s.width < 0.05 => {
            off(s.width, 0.0, 0.012) + 4.0 * heavy + off(long, 0.0, 0.03) * 0.5
        }
        Grip::Tripod if s.width < 0.06 => {
            off(s.width, 0.012, 0.024) + 2.0 * heavy + off(long, 0.0, 0.035) * 0.5
        }
        Grip::Quadpod if s.width < 0.07 => {
            off(s.width, 0.024, 0.036)
                + heavy
                + 2.0 * off(s.width, 0.0, 0.043)
                + off(long, 0.0, 0.055)
                + 0.05
        }
        Grip::Fingertips if s.width < 0.08 => {
            off(s.width, 0.008, 0.05) + off(length, 0.075, 9.0) * 2.0 + heavy + 0.15
        }
        Grip::PrecisionDisk if small < 0.75 * middle => {
            off(s.width, 0.05, 0.1) + off(long / middle, 0.0, 1.25) + 0.5 * heavy + 0.5
        }
        _ => return None,
    };
    Some(cost)
}

/// Prises à essayer, avec leur coût de départ.
pub(crate) fn wishes(need: &Need, survey: &Survey) -> Vec<Wish> {
    let mut out = Vec::new();
    for site in &survey.sites {
        for grip in Grip::ALL {
            if grip == Grip::Scissors {
                continue;
            }
            let asked = need.wanted == Some(grip);
            let Some(cost) = fits(grip, site, need, survey) else {
                continue;
            };
            // L'usage l'emporte sur la forme, sans la nier.
            let cost = if asked {
                0.6 * cost
            } else {
                cost + if need.wanted.is_some() { 1.5 } else { 0.0 }
            };
            if cost < 3.5 {
                let mut own = *site;
                if matches!(grip, Grip::Flat | Grip::PlateEdge | Grip::Key) && !site.bar() {
                    // Pris par le bord : les doigts entrent tout droit, rangés le long de lui.
                    let along = site.across.cross(site.rim.0).normalize_or(site.along);
                    own.along = if grip == Grip::Key { site.rim.0 } else { along };
                    own.reach = [0.1; 2];
                    own.depth = 0.05;
                }
                out.push(Wish {
                    grip,
                    site: own,
                    cost: cost + place_cost(grip, site, survey),
                });
            }
        }
    }
    if let [a, b, ..] = survey.holes[..]
        && need.wanted.is_none_or(|w| w == Grip::Scissors)
    {
        let across = b.0 - a.0;
        let width = across.length();
        if (0.02..0.09).contains(&width) {
            out.push(Wish {
                grip: Grip::Scissors,
                site: Site {
                    at: a.0.midpoint(b.0),
                    across: across / width,
                    along: a.1,
                    width,
                    depth: a.2 * 2.0,
                    reach: [0.01; 2],
                    gap: f32::INFINITY,
                    rim: (a.1, 0.01),
                },
                cost: 0.0,
            });
        }
    }
    out
}

/// Préférence pour un endroit de l'objet : au milieu d'une anse, au bout d'un manche…
fn place_cost(grip: Grip, s: &Site, survey: &Survey) -> f32 {
    let off_center = s.at.distance(survey.center);
    let size = survey.sizes[0].max(0.02);
    match grip {
        // Le bout du manche, sans que la main dépasse.
        Grip::Hammer => {
            0.8 * (1.0 - (off_center / (0.5 * size)).min(1.0))
                + 8.0 * (0.05 - s.reach[0].min(s.reach[1])).max(0.0)
        }
        Grip::Hook | Grip::SmallWrap | Grip::MediumWrap => {
            (s.reach[0] - s.reach[1]).abs() / (s.length() + 0.02)
        }
        Grip::Pen | Grip::Chopsticks => {
            // À trois centimètres de la pointe, à deux tiers pour des baguettes.
            let wanted = if grip == Grip::Pen { 0.035 } else { 0.07 };
            8.0 * (s.reach[0].min(s.reach[1]) - wanted).abs()
        }
        _ => 0.0,
    }
}

/// Coût d'un centre de masse loin de la main (`lever`, m) : lourd, l'objet tourne dans la main.
pub(crate) fn lever_cost(grip: Grip, need: &Need, survey: &Survey, lever: f32) -> f32 {
    let size = survey.sizes[0].max(0.03);
    match grip {
        // Un outil se tient par le bout ; une assiette et un livre par le bord.
        Grip::Hammer | Grip::Pen | Grip::Chopsticks | Grip::Key | Grip::PlateEdge | Grip::Flat => {
            0.0
        }
        Grip::Hook | Grip::Scissors | Grip::LateralTripod | Grip::IndexAlong => 0.3 * lever / size,
        _ => 0.8 * lever / size + 0.8 * (need.mass * lever).min(2.0),
    }
}
