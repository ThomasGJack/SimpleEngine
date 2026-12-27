//! Une phrase donne un véhicule : « une berline de 1 500 kg à traction », « un hélicoptère
//! de 2 tonnes », « un bateau de 8 m et 300 ch ». Ce qui n'est pas dit garde la valeur de
//! l'exemple le plus proche.

use super::design::Design;
use super::examples::{CarSpec, EXAMPLES, car, example};
use super::part::PartKind;

/// Mots qui désignent un exemple ; le premier trouvé dans la phrase gagne.
const WORDS: &[(&str, &str)] = &[
    ("sous-marin", "sous-marin"),
    ("sous marin", "sous-marin"),
    ("submersible", "sous-marin"),
    ("submarine", "sous-marin"),
    ("helico", "helicoptere"),
    ("drone", "drone"),
    ("quadri", "drone"),
    ("vaisseau", "vaisseau"),
    ("navette", "vaisseau"),
    ("fusee", "vaisseau"),
    ("spaceship", "vaisseau"),
    ("planeur", "planeur"),
    ("glider", "planeur"),
    ("montgolfiere", "montgolfiere"),
    ("ballon", "montgolfiere"),
    ("balloon", "montgolfiere"),
    ("parachut", "parachute"),
    ("parapente", "parachute"),
    ("avion de ligne", "avion-de-ligne"),
    ("avion-de-ligne", "avion-de-ligne"),
    ("airliner", "avion-de-ligne"),
    ("avion de chasse", "chasseur"),
    ("avion de combat", "chasseur"),
    ("chasseur", "chasseur"),
    ("f-16", "chasseur"),
    ("fighter", "chasseur"),
    ("petrolier", "petrolier"),
    ("tanker", "petrolier"),
    ("porte-conteneurs", "cargo"),
    ("cargo", "cargo"),
    ("jet ski", "bateau"),
    ("jet-ski", "bateau"),
    ("scooter des mers", "bateau"),
    ("jet", "avion-de-ligne"),
    ("avion d'ecole", "avion-ecole"),
    ("avion ecole", "avion-ecole"),
    ("cessna", "avion-ecole"),
    ("avion", "avion"),
    ("ulm", "avion"),
    ("aircraft", "avion"),
    ("plane", "avion"),
    ("voilier", "voilier"),
    ("sailboat", "voilier"),
    ("bateau à voile", "voilier"),
    ("bateau", "bateau"),
    ("vedette", "bateau"),
    ("yacht", "bateau"),
    ("hors-bord", "bateau"),
    ("boat", "bateau"),
    ("semi-remorque", "camion-remorque"),
    ("camion remorque", "camion-remorque"),
    ("camion avec remorque", "camion-remorque"),
    ("train de marchandises", "train-marchandises"),
    ("train", "train"),
    ("locomotive", "train"),
    ("tgv", "train"),
    ("pelleteuse", "pelleteuse"),
    ("pelle", "pelleteuse"),
    ("excavator", "pelleteuse"),
    ("bulldozer", "bulldozer"),
    ("bouteur", "bulldozer"),
    ("chargeuse", "chargeuse"),
    ("chargeur", "chargeuse"),
    ("caravane", "voiture-caravane"),
    ("quad", "quad"),
    ("moto sport", "moto-sport"),
    ("moto de course", "moto-sport"),
    ("moto-cross", "moto-cross"),
    ("motocross", "moto-cross"),
    ("moto cross", "moto-cross"),
    ("scooter", "scooter"),
    ("moto", "moto"),
    ("vtt", "vtt"),
    ("velo", "velo"),
    ("bicyclette", "velo"),
    ("bicycle", "velo"),
    ("monster truck", "tout-terrain"),
    ("camionnette", "camionnette"),
    ("fourgon", "camionnette"),
    ("utilitaire", "camionnette"),
    ("camion", "camion"),
    ("poids lourd", "camion"),
    ("bus", "camion"),
    ("truck", "camion"),
    ("kart", "kart"),
    ("citadine", "citadine"),
    ("petite voiture", "citadine"),
    ("sportive", "sportive"),
    ("voiture de sport", "sportive"),
    ("voiture de course", "sportive"),
    ("supercar", "sportive"),
    ("sports car", "sportive"),
    ("sport car", "sportive"),
    ("race car", "sportive"),
    ("racing car", "sportive"),
    ("bolide", "sportive"),
    ("ferrari", "sportive"),
    ("lamborghini", "sportive"),
    ("porsche", "sportive"),
    ("tout-terrain", "tout-terrain"),
    ("tout terrain", "tout-terrain"),
    ("4x4", "tout-terrain"),
    ("suv", "tout-terrain"),
    ("jeep", "tout-terrain"),
    ("berline", "berline"),
    ("limousine", "berline"),
    ("taxi", "berline"),
    ("voiture", "berline"),
    ("sedan", "berline"),
    ("car", "berline"),
];

/// Ce que la phrase a donné.
#[derive(Debug, Clone, PartialEq)]
pub struct Described {
    /// Exemple de départ.
    pub example: &'static str,
    /// Plan.
    pub design: Design,
    /// Ce qui a été compris, en clair.
    pub understood: Vec<String>,
    /// Places demandées, ou celles de l'exemple si sa famille en a un autre nombre.
    pub seats: Option<u8>,
}

/// Minuscules sans accents.
pub(crate) fn plain(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .map(|c| match c {
            'à' | 'â' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' => 'i',
            'ô' | 'ö' => 'o',
            'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            '×' => 'x',
            '’' => '\'',
            '\u{a0}' | '\u{202f}' | '\u{2009}' => ' ',
            c => c,
        })
        .collect()
}

/// Nombres suivis de leur mot : « 1 500 kg » donne (1500, "kg").
pub(crate) fn quantities(text: &str) -> Vec<(f32, String)> {
    let mut out = Vec::new();
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if !chars[i].is_ascii_digit() || (i > 0 && chars[i - 1].is_alphanumeric()) {
            i += 1;
            continue;
        }
        let mut digits = String::new();
        while i < chars.len() {
            let c = chars[i];
            let digit = |k: usize| chars.get(k).is_some_and(char::is_ascii_digit);
            if c.is_ascii_digit() {
                digits.push(c);
            } else if (c == ',' || c == '.') && digit(i + 1) {
                digits.push('.');
            } else if c == ' '
                && (1..=3).all(|k| digit(i + k))
                && !digit(i + 4)
                && !digits.contains('.')
            {
                // Espace des milliers.
            } else {
                break;
            }
            i += 1;
        }
        while chars.get(i) == Some(&' ') {
            i += 1;
        }
        let mut unit = String::new();
        while let Some(c) = chars.get(i).filter(|c| c.is_alphabetic() || **c == '/') {
            unit.push(*c);
            i += 1;
        }
        if let Ok(value) = digits.parse() {
            out.push((value, unit));
        }
    }
    out
}

pub(crate) fn has(text: &str, words: &[&str]) -> bool {
    words.iter().any(|w| text.contains(w))
}

/// Plan d'après la phrase `text`.
///
/// # Errors
/// Aucune famille reconnue, ou demande impossible : le message dit quoi écrire.
pub fn describe(text: &str) -> Result<Described, String> {
    let text = plain(text);
    let words: Vec<&str> = text
        .split(|c: char| !c.is_alphanumeric() && c != '-')
        .collect();
    let base = WORDS
        .iter()
        .filter_map(|(word, base)| {
            // Un mot court se cherche entier : « car » n'est pas dans « carburant ».
            let found = if word.len() <= 5 && !word.contains(' ') {
                words.iter().any(|w| w == word || *w == format!("{word}s"))
            } else {
                text.contains(word)
            };
            found.then_some(*base)
        })
        .next()
        .ok_or_else(|| {
            format!(
                "famille non reconnue dans « {text} » ; nommer un de ces véhicules : {} (ex. « une berline de 1 500 kg à traction »)",
                EXAMPLES.iter().map(|e| e.name).collect::<Vec<_>>().join(", ")
            )
        })?;
    let mut understood = vec![format!("point de départ : {base}")];
    let mut mass = None;
    let mut power = None;
    let mut length = None;
    let mut speed = None;
    let mut seats = None;
    for (value, unit) in quantities(&text) {
        match unit.as_str() {
            "kg" | "kilos" | "kilo" | "kilogrammes" => mass = Some(value),
            "t" | "tonne" | "tonnes" => mass = Some(value * 1000.0),
            "ch" | "cv" | "chevaux" | "hp" => power = Some(value * 0.7355),
            "kw" => power = Some(value),
            "m" | "metre" | "metres" => length = Some(value),
            "km/h" | "kmh" => speed = Some(value / 3.6),
            "places" | "place" | "sieges" => seats = Some(value),
            _ => {}
        }
    }
    let electric = has(&text, &["electrique", "electric"]);
    let mut design = if let Some(mut spec) = CarSpec::named(base) {
        let old = spec.mass;
        if let Some(m) = mass {
            let (low, high) = ((old * 0.3).floor().max(120.0), (old * 6.0).ceil());
            if !(low..=high).contains(&m) {
                return Err(format!(
                    "{m:.0} kg demandés : un véhicule « {base} » pèse de {low:.0} à {high:.0} kg"
                ));
            }
            // Une voiture plus lourde grandit peu : surtout de la matière.
            let ratio = (m / old).powf(0.25).clamp(0.7, 1.5);
            spec.size = spec.size.map(|v| v * ratio);
            spec.wheel *= ratio;
            spec.mass = m;
            spec.power_kw *= m / old;
        }
        if let Some(l) = length {
            let ratio = l / spec.size[0];
            spec.size = [l, spec.size[1] * ratio.sqrt(), spec.size[2] * ratio.sqrt()];
        }
        if let Some(p) = power {
            spec.power_kw = p;
        }
        if electric {
            spec.electric = true;
            spec.redline = 14_000.0;
        }
        let front = has(&text, &["traction", "front-wheel", "roues avant motrices"]);
        let rear = has(
            &text,
            &["propulsion", "rear-wheel", "roues arriere motrices"],
        );
        let all = has(
            &text,
            &[
                "4x4",
                "quatre roues motrices",
                "4 roues motrices",
                "integrale",
                "all-wheel",
            ],
        );
        if all {
            spec.drive = (true, true);
            understood.push("quatre roues motrices".into());
        } else if front {
            spec.drive = (true, false);
            understood.push("traction : roues avant motrices".into());
        } else if rear {
            spec.drive = (false, true);
            understood.push("propulsion : roues arrière motrices".into());
        }
        car(&spec)
    } else {
        let mut design = example(base)?;
        let now = design.masses()?;
        // Longueur de la plus longue pièce, l'usage pour un bateau ou un avion.
        // Un planeur se nomme par son envergure.
        let long = if base == "planeur" || has(&text, &["envergure", "wingspan"]) {
            design.assemble()?.size.x
        } else {
            design.parts.iter().map(|p| p.size[2]).fold(0.0, f32::max)
        };
        match (length, mass) {
            (Some(l), Some(m)) => design = design.stretched(l / long, m / now.mass),
            (Some(l), None) => design = design.scaled((l / long).powi(3)),
            (None, Some(m)) => design = design.scaled(m / now.mass),
            (None, None) => {}
        }
        let engines: f32 = design.parts.iter().map(engine_power).sum();
        for p in &mut design.parts {
            if p.kind != PartKind::Engine {
                continue;
            }
            if let Some(wanted) = power {
                let share = engine_power(p) * wanted / engines;
                p.settings.insert("power_kw".into(), share);
            }
            if electric {
                p.settings.insert("electric".into(), 1.0);
            }
        }
        if electric {
            for p in &mut design.parts {
                if p.kind == PartKind::Tank && p.get("density") > 0.0 {
                    // Même masse, en batterie : 6 kg par kWh.
                    let mass = p.get("capacity") * p.get("density") + p.mass.unwrap_or(0.0);
                    p.mass = Some(mass);
                    p.settings.insert("capacity".into(), mass / 6.0);
                    p.settings.insert("density".into(), 0.0);
                }
            }
        }
        design
    };
    if let Some(m) = mass {
        understood.push(format!("masse : {m:.0} kg"));
    }
    if let Some(l) = length {
        understood.push(format!("longueur : {l} m"));
    }
    if electric {
        understood.push("moteur électrique et batterie".into());
    }
    if let Some(p) = power {
        understood.push(format!("puissance : {:.0} ch ({p:.0} kW)", p / 0.7355));
        if design.parts.iter().all(|p| p.kind != PartKind::Engine) {
            return Err("ce véhicule avance par ses propulseurs : donner leur poussée (`thrust`) plutôt qu'une puissance".into());
        }
    } else if let Some(v) = speed {
        super::convert::tune_speed(&mut design, v)?;
        let reached = design.assemble()?.top_speed();
        understood.push(if reached < v * 0.95 {
            format!(
                "vitesse de pointe : {:.0} km/h, {:.0} km/h hors d'atteinte avec cette forme",
                reached * 3.6,
                v * 3.6
            )
        } else {
            format!("vitesse de pointe : {:.0} km/h", v * 3.6)
        });
    }
    // Ce que l'atelier ne sait pas faire d'une phrase est dit, jamais ignoré en silence.
    for (words, note) in [
        (
            &["qui vole", "volante", "flying"][..],
            "non fait : une voiture ne vole pas ; partir d'un avion ou d'un helicoptere, ou ajouter des pièces avec vehicle_part",
        ),
        (
            &["amphibie", "amphibious"],
            "non fait : pas de coque amphibie toute faite ; ajouter des flotteurs et une hélice avec vehicle_part",
        ),
        (
            &["6 roues", "six roues", "8 roues", "huit roues"],
            "non fait : le plan a quatre roues ; en ajouter avec vehicle_part",
        ),
        (
            &["avion de chasse", "fighter"],
            "approché : pas d'avion de chasse tout fait, le plan part d'un avion léger",
        ),
        (
            &["jet ski", "jet-ski", "scooter des mers"],
            "approché : pas de scooter des mers tout fait, le plan part d'un bateau",
        ),
    ] {
        if has(&text, words) {
            understood.push(note.into());
        }
    }
    if let Some(word) = words.iter().find(|w| crate::paint::color_word(w).is_some()) {
        design.color = crate::paint::color_of(word)?;
        understood.push(format!("couleur : {word}"));
    }
    if let Some(n) = seats {
        let kept = n.clamp(1.0, 16.0);
        understood.push(if kept == n {
            format!("{n:.0} places")
        } else {
            format!("{n:.0} places demandées : {kept:.0} (de 1 à 16)")
        });
    }
    if has(&text, &["facile", "arcade"]) {
        design.assist = 1.0;
    } else if has(&text, &["simulation", "sans aide", "difficile"]) {
        design.assist = 0.3;
        understood.push("aide au pilotage réduite".into());
    }
    design.assemble()?;
    Ok(Described {
        example: base,
        design,
        understood,
        seats: seats
            .map(|n| n.clamp(1.0, 16.0) as u8)
            .or_else(|| usual_seats(base)),
    })
}

/// Places d'un exemple quand elles ne sont pas celles de sa famille.
#[must_use]
pub fn usual_seats(example: &str) -> Option<u8> {
    match example {
        "kart" => Some(1),
        "sportive" => Some(2),
        "camion" | "camionnette" => Some(3),
        _ => None,
    }
}

fn engine_power(p: &super::part::Part) -> f32 {
    if p.kind == PartKind::Engine {
        p.get("power_kw")
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everyday_words_find_their_family() {
        for (text, base) in [
            ("a red sports car", "sportive"),
            ("une Ferrari", "sportive"),
            ("un taxi", "berline"),
            ("un monster truck", "tout-terrain"),
            ("un ULM", "avion"),
            ("un jet privé", "avion-de-ligne"),
            ("un jet ski", "bateau"),
        ] {
            assert_eq!(describe(text).unwrap().example, base, "{text}");
        }
    }

    #[test]
    fn a_color_and_seats_are_kept() {
        let d = describe("une voiture rouge 7 places").unwrap();
        assert_eq!((d.design.color.as_str(), d.seats), ("#c8161d", Some(7)));
        assert_eq!(describe("un kart").unwrap().seats, Some(1));
        assert_eq!(describe("un bus de 50 places").unwrap().seats, Some(16));
        // Une autre couleur, un autre modèle dessiné.
        let blue = describe("une voiture bleue").unwrap().design;
        let path = crate::workshop::model_path;
        assert_ne!(path(&d.design), path(&blue));
        assert!(
            describe("un camion vertical")
                .unwrap()
                .design
                .color
                .is_empty()
        );
    }

    #[test]
    fn a_weight_in_the_announced_range_always_works() {
        for name in [
            "berline",
            "citadine",
            "sportive",
            "tout-terrain",
            "camionnette",
            "camion",
            "kart",
        ] {
            let mass = CarSpec::named(name).unwrap().mass;
            for ratio in [0.3, 0.75, 2.0, 4.0, 6.0] {
                let text = format!("{name} de {:.0} kg", (mass * ratio).max(120.0));
                describe(&text).unwrap_or_else(|e| panic!("{text} : {e}"));
            }
        }
        describe("un camion de 40 tonnes").unwrap();
    }

    #[test]
    fn an_impossible_request_is_explained() {
        for text in ["une voiture de 1 kg", "un camion de 500 tonnes"] {
            let error = describe(text).unwrap_err();
            assert!(error.contains("pèse de"), "{error}");
        }
        for text in ["une voiture qui vole", "une voiture à 6 roues"] {
            let understood = describe(text).unwrap().understood;
            assert!(understood.iter().any(|u| u.contains("non fait")), "{text}");
        }
    }
}
