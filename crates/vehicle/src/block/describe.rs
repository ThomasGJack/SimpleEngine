//! Une phrase donne un moteur : « un V8 6,2 L avec double sortie sport », « un bicylindre en V de
//! moto à 45° », « un six cylindres diesel turbo de camion de 12,8 L ». Ce qui n'est pas dit prend la
//! valeur habituelle de ce genre de moteur.

use serde::Serialize;

use se_audio::motor::{EngineLayout, EngineSound, Exhaust};

use super::{Figures, HORSE, title, with_outlets};
use crate::workshop::describe::{has, plain, quantities};

/// Sorte de véhicule que pousse un moteur.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Family {
    /// Voiture.
    Car,
    /// Moto.
    Moto,
    /// Camion.
    Truck,
}

impl Family {
    /// Nom en français.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Car => "voiture",
            Self::Moto => "moto",
            Self::Truck => "camion",
        }
    }
}

/// Moteur complet.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Block {
    /// Pour quel véhicule.
    pub family: Family,
    /// Nom d'usage : « V8 6,2 L ».
    pub title: String,
    /// Réglages, d'où viennent le son et la pièce 3D.
    pub engine: EngineSound,
    /// Couple, puissance et poids calculés.
    pub figures: Figures,
    /// Puissance demandée dans la phrase (kW), à la place de celle calculée.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub power_kw: Option<f32>,
    /// Démarre à froid.
    pub cold: bool,
    /// Ce qui a été compris, en clair.
    pub understood: Vec<String>,
}

impl Block {
    /// Couple et puissance : ceux de la phrase, sinon ceux du calcul.
    #[must_use]
    pub fn output(&self) -> Figures {
        let Some(kw) = self.power_kw else {
            return self.figures;
        };
        let ratio = kw / self.figures.power_kw.max(0.01);
        Figures {
            power_kw: kw,
            torque_nm: self.figures.torque_nm * ratio,
            ..self.figures
        }
    }
}

/// Blocs tout prêts : nom, sorte de véhicule, et la phrase qui les décrit.
pub const BLOCKS: [(&str, Family, &str); 19] = [
    ("trois-cylindres", Family::Car, "3 cylindres 1,0 L turbo"),
    ("quatre-cylindres", Family::Car, "4 cylindres 2,0 L"),
    (
        "quatre-turbo-sport",
        Family::Car,
        "4 cylindres 2,0 L turbo sport",
    ),
    (
        "quatre-diesel",
        Family::Car,
        "4 cylindres 2,0 L turbo diesel",
    ),
    ("six-en-ligne", Family::Car, "6 cylindres en ligne 3,0 L"),
    ("v6", Family::Car, "V6 3,5 L double sortie"),
    (
        "six-a-plat",
        Family::Car,
        "6 cylindres à plat 4,0 L sport double sortie",
    ),
    ("v8", Family::Car, "V8 5,0 L double sortie"),
    ("v8-sport", Family::Car, "V8 6,2 L avec double sortie sport"),
    (
        "v8-compresseur",
        Family::Car,
        "V8 6,2 L à compresseur double sortie sport",
    ),
    ("v10", Family::Car, "V10 5,2 L sport double sortie"),
    ("v12", Family::Car, "V12 6,5 L sport double sortie"),
    ("moto-mono", Family::Moto, "monocylindre de moto 450 cm3"),
    (
        "moto-bicylindre",
        Family::Moto,
        "bicylindre en ligne de moto 700 cm3",
    ),
    ("moto-v2", Family::Moto, "V2 de moto 1,2 L à 45 degrés"),
    (
        "moto-quatre",
        Family::Moto,
        "4 cylindres en ligne de moto 1000 cm3 sport",
    ),
    (
        "camion-quatre",
        Family::Truck,
        "4 cylindres diesel turbo de camion 5,1 L",
    ),
    (
        "camion-six",
        Family::Truck,
        "6 cylindres diesel turbo de camion 12,8 L",
    ),
    (
        "camion-v8",
        Family::Truck,
        "V8 diesel turbo de camion 16,4 L",
    ),
];

/// Bloc tout prêt `name` ([`BLOCKS`]).
///
/// # Errors
/// Nom inconnu : le message donne les noms.
pub fn block(name: &str) -> Result<Block, String> {
    let Some((_, family, phrase)) = BLOCKS.iter().find(|b| b.0 == name) else {
        let names = BLOCKS.map(|b| b.0).join(", ");
        return Err(format!("bloc moteur « {name} » inconnu ; blocs : {names}"));
    };
    describe_engine(phrase, Some(*family))
}

const NUMBERS: [(&str, u32); 14] = [
    ("deux", 2),
    ("trois", 3),
    ("quatre", 4),
    ("cinq", 5),
    ("six", 6),
    ("sept", 7),
    ("huit", 8),
    ("dix", 10),
    ("douze", 12),
    ("seize", 16),
    ("two", 2),
    ("three", 3),
    ("four", 4),
    ("eight", 8),
];

/// Cylindres et disposition dits par la phrase.
fn shape(text: &str, words: &[&str]) -> (Option<u32>, Option<EngineLayout>) {
    use EngineLayout::{APlat, EnLigne, V};
    let mut cylinders = None;
    let mut layout = None;
    for word in words {
        // « V8 », « L4 », « W16 », « flat-6 ».
        let (start, digits) = word
            .split_at(word.len() - word.trim_start_matches(|c: char| !c.is_ascii_digit()).len());
        let Ok(n) = digits.parse::<u32>() else {
            continue;
        };
        let found = match start {
            "v" | "w" | "vr" => V,
            "l" | "i" => EnLigne,
            "flat-" | "flat" | "boxer" | "b" | "f" | "h" => APlat,
            _ => continue,
        };
        if (1..=16).contains(&n) && cylinders.is_none() {
            (cylinders, layout) = (Some(n), Some(found));
        }
    }
    if has(text, &["monocylindre", "single cylinder"]) {
        cylinders = Some(1);
    } else if has(text, &["bicylindre", "twin-cylinder"]) {
        cylinders = Some(2);
    } else if cylinders.is_none() {
        cylinders = NUMBERS
            .iter()
            .find(|(w, _)| {
                [" cylindre", " cylinder", " en ligne", " a plat"]
                    .iter()
                    .any(|after| text.contains(&format!("{w}{after}")))
            })
            .map(|n| n.1);
    }
    if has(text, &["a plat", "boxer", "flat"]) && !has(text, &["vilebrequin a plat"]) {
        layout = Some(APlat);
    } else if has(text, &["en ligne", "inline", "straight"]) {
        layout = Some(EnLigne);
    } else if has(text, &["en v ", "en v,", "v-twin", "v twin"]) || text.ends_with("en v") {
        layout = Some(V);
    }
    (cylinders, layout)
}

/// Angle du V (degrés) : « à 90° ».
fn angle(text: &str) -> Option<f32> {
    let text = text.replace('°', " degres ");
    quantities(&text)
        .into_iter()
        .find(|(v, unit)| matches!(unit.as_str(), "degres" | "degre" | "deg") && *v <= 180.0)
        .map(|q| q.0)
}

/// Ordre d'allumage : « 1-8-4-3-6-5-7-2 ».
fn order(words: &[&str]) -> Vec<u8> {
    (words.iter())
        .filter(|w| w.matches('-').count() >= 2)
        .find_map(|w| {
            w.split('-')
                .map(|n| n.parse().ok())
                .collect::<Option<Vec<u8>>>()
        })
        .unwrap_or_default()
}

/// Moteur décrit par la phrase `text`. `family` : le véhicule qui le recevra, si la phrase ne dit
/// rien d'autre.
///
/// # Errors
/// Ni cylindres ni cylindrée reconnus, ou demande impossible : le message dit quoi écrire.
#[allow(clippy::too_many_lines)]
pub fn describe_engine(text: &str, family: Option<Family>) -> Result<Block, String> {
    let said = text;
    let text = plain(text);
    let words: Vec<&str> = text
        .split(|c: char| !c.is_alphanumeric() && c != '-')
        .filter(|w| !w.is_empty())
        .collect();
    let (mut cylinders, mut layout) = shape(&text, &words);
    let (mut litres, mut power, mut redline) = (None, None, None);
    for (value, unit) in quantities(&text) {
        match unit.as_str() {
            "l" | "litre" | "litres" | "liter" | "liters" => litres = Some(value),
            "cm" | "cc" => litres = Some(value / 1000.0),
            "ch" | "cv" | "chevaux" | "hp" => power = Some(value * HORSE),
            "kw" => power = Some(value),
            "tr/min" | "tr/mn" | "rpm" | "tours/minute" => redline = Some(value),
            "cylindres" | "cylindre" | "cylinders" | "cylinder" if value.fract() == 0.0 => {
                cylinders = Some(value as u32);
            }
            _ => {}
        }
    }
    if has(&text, &["electrique", "electric"]) {
        return Err(
            "un moteur électrique n'a ni cylindres ni échappement : le demander au véhicule (« une berline électrique »)".into(),
        );
    }
    let diesel = has(&text, &["diesel", "gazole"]);
    let family = if has(&text, &["moto", "scooter"]) {
        Family::Moto
    } else if has(&text, &["camion", "poids lourd", "truck", "tracteur"]) {
        Family::Truck
    } else {
        family.unwrap_or(Family::Car)
    };
    if cylinders.is_none() && litres.is_none() && layout.is_none() {
        return Err(format!(
            "moteur non reconnu dans « {said} » : dire ses cylindres et sa cylindrée (ex. « un V8 6,2 L avec double sortie sport »), ou un bloc tout prêt : {}",
            BLOCKS.map(|b| b.0).join(", ")
        ));
    }
    let n = cylinders.unwrap_or_else(|| match (family, litres) {
        (Family::Moto, Some(l)) if l < 0.5 => 1,
        (Family::Moto, _) => 2,
        (Family::Truck, _) => 6,
        (Family::Car, Some(l)) => match l {
            l if l < 1.3 => 3,
            l if l < 2.6 => 4,
            l if l < 4.2 => 6,
            _ => 8,
        },
        (Family::Car, None) => 4,
    });
    if !(1..=16).contains(&n) {
        return Err(format!("{n} cylindres : de 1 à 16"));
    }
    let layout = *layout.get_or_insert(match (family, n) {
        (Family::Car, 8..) => EngineLayout::V,
        (Family::Car, 6) if diesel => EngineLayout::EnLigne,
        (Family::Car, 6) => EngineLayout::V,
        (Family::Truck | Family::Moto, 8..) => EngineLayout::V,
        _ => EngineLayout::EnLigne,
    });
    let turbo = has(&text, &["turbo"]);
    let blown = has(&text, &["compresseur", "supercharge", "kompressor"])
        && !has(&text, &["sans compresseur"]);
    let free = has(
        &text,
        &[
            "sans silencieux",
            "echappement libre",
            "straight pipe",
            "course",
            "racing",
        ],
    );
    let sport = has(&text, &["sport", "gros son", "mechant"]);
    let quiet = !free && !sport && has(&text, &["discret", "silencieux", "quiet", "etouffe"]);
    let litres = match litres {
        Some(l) if (0.05..=60.0).contains(&l) => l,
        Some(l) => return Err(format!("{l} L de cylindrée : de 0,05 à 60 L")),
        None => {
            let each = match family {
                Family::Car if diesel || n <= 6 => 0.5,
                Family::Car => 0.6,
                Family::Moto => 0.3,
                Family::Truck => 2.1,
            };
            (each * n as f32 * 10.0).round() / 10.0
        }
    };
    let each = litres / n as f32;
    let usual = match family {
        Family::Truck => 2200.0,
        _ if diesel => 4600.0,
        // Un petit cylindre a des pièces légères : il monte plus haut.
        Family::Moto => (13_500.0 - 12_500.0 * each).clamp(5500.0, 13_500.0),
        Family::Car => (7000.0 - 900.0 * (each - 0.5)).clamp(5200.0, 7400.0),
    };
    let quick = if sport || free {
        match family {
            Family::Truck => 1.0,
            _ if diesel => 1.04,
            Family::Moto => 1.28,
            _ if n >= 10 => 1.22,
            _ if layout == EngineLayout::APlat => 1.2,
            _ => 1.07,
        }
    } else {
        1.0
    };
    let redline = match redline {
        Some(r) if (1000.0..=22_000.0).contains(&r) => r,
        Some(r) => return Err(format!("{r} tr/min : de 1000 à 22000")),
        None => (usual * quick / 100.0_f32).round() * 100.0,
    };
    let flat_plane = has(
        &text,
        &[
            "vilebrequin plat",
            "vilebrequin a plat",
            "flat plane",
            "flat-plane",
        ],
    );
    let preset = match family {
        Family::Moto => "moto",
        Family::Truck => "camion",
        _ if diesel => "diesel",
        _ if n >= 10 => "gt",
        _ if n == 8 => "muscle",
        _ if sport && turbo => "rallye",
        _ if sport => "sportive",
        _ if n <= 3 => "citadine",
        _ => "berline",
    };
    let base = EngineSound::preset(preset)?;
    let muffler = match () {
        () if free => 0.0,
        () if quiet => 0.9,
        () if sport => 0.38,
        () => 0.68,
    };
    let wear = if has(
        &text,
        &["tres use", "a bout de souffle", "epave", "worn out"],
    ) {
        1.0
    } else if words.iter().any(|w| {
        matches!(
            *w,
            "use" | "usee" | "fatigue" | "vieux" | "vieille" | "worn" | "old"
        )
    }) {
        0.6
    } else {
        0.0
    };
    let mut engine = EngineSound {
        cylinders: n,
        layout,
        cross_plane: layout == EngineLayout::V && n == 8 && !flat_plane && redline < 8000.0,
        displacement: litres,
        redline_rpm: redline,
        idle_rpm: match family {
            Family::Truck => 600.0,
            Family::Moto => 1150.0,
            Family::Car => 780.0 + 40.0 * quick,
        },
        exhaust_length: match family {
            Family::Car => 3.4,
            Family::Moto => 1.4,
            Family::Truck => 3.6,
        },
        turbo: if turbo { base.turbo.max(0.7) } else { 0.0 },
        supercharger: if blown { 0.9 } else { 0.0 },
        diesel: if diesel { base.diesel.max(0.85) } else { 0.0 },
        crackle: if diesel {
            0.0
        } else if sport || free {
            base.crackle.max(0.45)
        } else {
            base.crackle.min(0.2)
        },
        muffler,
        wear,
        bank_angle: angle(&text)
            .filter(|_| layout == EngineLayout::V)
            .unwrap_or(0.0),
        firing_order: order(&words),
        exhaust: None,
        ..base
    };
    if !engine.order_fits() {
        return Err(format!(
            "ordre d'allumage {:?} : nommer une fois chacun des {n} cylindres, de 1 à {n}",
            engine.firing_order
        ));
    }
    let mut line = Exhaust::suited(&engine);
    let double = has(
        &text,
        &[
            "double sortie",
            "deux sorties",
            "double echappement",
            "dual exhaust",
            "twin exhaust",
        ],
    );
    let single = has(
        &text,
        &[
            "simple sortie",
            "une sortie",
            "sortie unique",
            "single exhaust",
        ],
    );
    if double || single {
        line = with_outlets(line, if double { 2 } else { 1 }, engine.rows());
    }
    engine.exhaust = Some(line);
    let engine = engine.safe();
    let figures = Figures::of(&engine).ok_or("moteur sans cylindres")?;
    if let Some(kw) = power {
        let (low, high) = (0.25 * figures.power_kw, 6.0 * figures.power_kw);
        if !(low..=high).contains(&kw) {
            return Err(format!(
                "{:.0} ch pour {litres} L : ce moteur en donne {:.0}, demander de {:.0} à {:.0} ch ou changer la cylindrée",
                kw / HORSE,
                figures.horsepower(),
                low / HORSE,
                high / HORSE
            ));
        }
    }
    let mut understood = vec![title(&engine)];
    if engine.rows() == 2 && engine.layout == EngineLayout::V {
        understood.push(format!("V à {:.0}°", engine.vee()));
    }
    let numbers = |v: &[u8]| {
        v.iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("-")
    };
    if !engine.firing_order.is_empty() {
        understood.push(format!(
            "ordre d'allumage {}",
            numbers(&engine.firing_order)
        ));
    }
    understood.push(
        match (free, sport, quiet) {
            (true, ..) => "échappement libre, sans silencieux",
            (_, true, _) => "échappement sport",
            (.., true) => "échappement discret",
            _ => "échappement d'usine",
        }
        .to_owned(),
    );
    understood.push(
        if line.outlets == 2 {
            "double sortie"
        } else {
            "simple sortie"
        }
        .to_owned(),
    );
    if wear > 0.0 {
        understood.push("moteur usé".to_owned());
    }
    let cold = has(&text, &["froid", "cold"]);
    if cold {
        understood.push("démarre à froid".to_owned());
    }
    Ok(Block {
        family,
        title: title(&engine),
        engine,
        figures,
        power_kw: power,
        cold,
        understood,
    })
}
