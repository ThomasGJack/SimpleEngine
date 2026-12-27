//! Lois de l'usure, chacune avec sa source. Les choix faits sans mesure sont marqués « choix ».

use se_ecs::{Tarnish, WearPlace};
use se_matter::{Material, Property};

/// Jours d'une année.
pub const YEAR: f64 = 365.0;

/// Air d'un lieu : moyennes d'une année.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Air {
    /// Température (°C).
    pub temperature: f64,
    /// Humidité relative (%).
    pub humidity: f64,
    /// Dépôt de dioxyde de soufre (mg/m² par jour).
    pub sulfur: f64,
    /// Dépôt de chlorures, le sel de mer (mg/m² par jour).
    pub salt: f64,
    /// Part de la corrosion qui reste quand l'objet est chauffé et sec (1 dehors).
    pub damp: f64,
    /// Poussière déposée sur le dessus (g/m² par jour).
    pub dust: f64,
    /// Durée de vie d'une peinture dehors (années).
    pub paint_years: f64,
}

impl Air {
    /// Air type d'un lieu. Les dépôts restent dans les classes P0 à P3 et S0 à S3 de
    /// l'ISO 9223, annexe B ; la valeur dans la classe et la tenue des peintures sont des choix.
    #[must_use]
    pub fn of(place: WearPlace) -> Self {
        let air = |temperature, humidity, sulfur, salt, damp, dust, paint_years| Self {
            temperature,
            humidity,
            sulfur,
            salt,
            damp,
            dust,
            paint_years,
        };
        // Poussière : 0,02 g/m² par jour loin des sources, 0,06 à 0,1 près d'elles (agence
        // danoise de l'environnement).
        match place {
            WearPlace::Indoor => air(20.0, 45.0, 1.0, 0.5, 0.1, 0.01, 60.0),
            WearPlace::City => air(12.0, 75.0, 14.0, 3.0, 1.0, 0.04, 15.0),
            WearPlace::Coast => air(14.0, 80.0, 4.0, 120.0, 1.0, 0.02, 10.0),
            WearPlace::Industry => air(14.0, 80.0, 90.0, 120.0, 1.0, 0.08, 7.0),
            WearPlace::Auto | WearPlace::Countryside => air(11.0, 75.0, 2.5, 1.5, 1.0, 0.02, 25.0),
        }
    }
}

/// Perte de la première année (µm) : équations dose-réponse de l'ISO 9223:2012.
///
/// Le bois n'y est pas : il perd environ 6 mm par siècle au soleil et à la pluie.
#[must_use]
pub fn first_year(metal: Tarnish, air: &Air) -> f64 {
    let (t, rh) = (air.temperature, air.humidity);
    let (pd, sd) = (air.sulfur.max(0.0), air.salt.max(0.0));
    let around = |cold: f64, hot: f64| (t - 10.0) * if t <= 10.0 { cold } else { hot };
    let loss = match metal {
        Tarnish::None => 0.0,
        Tarnish::Rust => {
            1.77 * pd.powf(0.52) * (0.020 * rh + around(0.150, -0.054)).exp()
                + 0.102 * sd.powf(0.62) * (0.033 * rh + 0.040 * t).exp()
        }
        Tarnish::Zinc => {
            0.0129 * pd.powf(0.44) * (0.046 * rh + around(0.038, -0.071)).exp()
                + 0.0175 * sd.powf(0.57) * (0.008 * rh + 0.085 * t).exp()
        }
        Tarnish::Copper => {
            0.0053 * pd.powf(0.26) * (0.059 * rh + around(0.126, -0.080)).exp()
                + 0.01025 * sd.powf(0.27) * (0.036 * rh + 0.049 * t).exp()
        }
        Tarnish::Aluminium => {
            0.0042 * pd.powf(0.73) * (0.025 * rh + around(0.009, -0.043)).exp()
                + 0.0018 * sd.powf(0.60) * (0.020 * rh + 0.094 * t).exp()
        }
        Tarnish::Wood => 60.0,
    };
    loss * air.damp
}

/// Exposant `b` de l'ISO 9224 : la perte après `t` années vaut `r × t^b`.
#[must_use]
pub fn exponent(metal: Tarnish) -> f64 {
    match metal {
        Tarnish::Rust => 0.523,
        Tarnish::Zinc => 0.813,
        Tarnish::Copper => 0.667,
        Tarnish::Aluminium => 0.728,
        Tarnish::None | Tarnish::Wood => 1.0,
    }
}

/// Dose gagnée en une année : `r^(1/b)`. Une dose s'additionne, quels que soient les pas de temps
/// et les changements d'air ; la perte est sa puissance `b`.
#[must_use]
pub fn dose_per_year(metal: Tarnish, air: &Air) -> f64 {
    let rate = first_year(metal, air);
    if rate > 0.0 {
        rate.powf(1.0 / exponent(metal))
    } else {
        0.0
    }
}

/// Perte (µm) d'une surface nue qui a reçu `dose`.
#[must_use]
pub fn loss(metal: Tarnish, dose: f32) -> f32 {
    if metal == Tarnish::None {
        return 0.0;
    }
    dose.max(0.0).powf(exponent(metal) as f32)
}

/// Perte (µm) qui cache la matière aux deux tiers : quelques microns suffisent à rougir l'acier
/// (choix, comme les autres).
#[must_use]
pub fn visible_loss(metal: Tarnish) -> f32 {
    match metal {
        Tarnish::Rust => 6.0,
        Tarnish::Zinc => 3.0,
        Tarnish::Copper => 2.0,
        Tarnish::Aluminium => 1.5,
        Tarnish::Wood => 60.0,
        Tarnish::None => 1.0,
    }
}

/// Part cachée par un dépôt ou une corrosion dont l'épaisseur vaut `x` fois l'épaisseur visible.
#[must_use]
pub fn cover(x: f32) -> f32 {
    1.0 - (-x.max(0.0)).exp()
}

/// Lumière perdue par gramme de poussière au mètre carré : 6,8 % (mesures sur panneaux solaires).
pub const DUST_DIMMING: f32 = 0.068;
/// Boue sèche qui cache la surface aux deux tiers (g/m²) : 0,15 mm d'épaisseur (choix).
pub const MUD_COVER: f32 = 250.0;

/// Pluie (mm) qui emporte les deux tiers de la poussière. Un jour de 1 mm suffit à nettoyer un
/// panneau solaire ; l'exponentielle est un choix.
pub const DUST_RAIN: f32 = 1.0;
/// Pluie (mm) qui emporte les deux tiers de la boue sèche (choix).
pub const MUD_RAIN: f32 = 5.0;

/// Pluie reçue par une face, 1 pour le dessus, d'après la hauteur de sa normale.
#[must_use]
pub fn rain_on(up: f32) -> f32 {
    if up >= 0.0 {
        0.35 + 0.65 * up
    } else {
        0.35 * (1.0 + up)
    }
}

/// Poussière reçue par une face, 1 pour le dessus.
#[must_use]
pub fn dust_on(up: f32) -> f32 {
    if up >= 0.0 {
        0.25 + 0.75 * up
    } else {
        0.25 + 0.2 * up
    }
}

/// Poids d'un jour de pluie et d'un jour sec dans la dose : 1 en moyenne sur l'année, un métal
/// mouillé rouillant plus vite (choix : 1,6).
#[must_use]
pub fn wetness_weight(wet: bool, rainy_days: f64) -> f64 {
    let p = rainy_days.clamp(0.0, 0.6);
    if wet {
        1.6
    } else {
        (1.0 - 1.6 * p) / (1.0 - p)
    }
}

/// Dureté de la peinture d'une voiture (MPa) : trois fois la résistance d'un vernis (30 à
/// 66 MPa).
pub const PAINT_HARDNESS: f64 = 150.0;
/// Peinture d'une voiture (µm) : cataphorèse 20, apprêt 25, base 20, vernis 40.
pub const CAR_PAINT: f32 = 105.0;
/// Une couche de peinture au pinceau (µm, choix).
pub const BRUSH_PAINT: f32 = 60.0;

/// Dureté (MPa) d'une matière, ou `None` si elle s'écrase ou s'étire au lieu de se rayer.
///
/// Un métal : trois fois sa résistance à la traction (Tabor), sinon Vickers ou Brinell. Un
/// minéral : l'échelle de Mohs convertie en Vickers par `97 × M^2,43`.
#[must_use]
pub fn hardness(material: &Material) -> Option<f64> {
    let soft = [
        "rubber", "textile", "foam", "tissue", "liquid", "gas", "soil", "snow",
    ];
    if soft.iter().any(|t| material.is(t)) {
        return None;
    }
    let mohs = |m: f64| 97.0 * m.powf(2.43);
    if material.is("glass") {
        return Some(mohs(material.value(Property::HardnessMohs).unwrap_or(5.5)));
    }
    if let Some(janka) = material.value(Property::HardnessJanka) {
        // Force pour enfoncer une demi-bille de 11,28 mm, soit 1 cm² de surface projetée.
        return Some(janka / 100.0);
    }
    if ["metal", "plastic"].iter().any(|t| material.is(t)) {
        if let Some(s) = material.value(Property::TensileStrength) {
            return Some(3.0 * s);
        }
        let measured = [Property::HardnessVickers, Property::HardnessBrinell];
        if let Some(h) = measured.iter().find_map(|p| material.value(*p)) {
            return Some(h);
        }
        if let Some(s) = material.value(Property::YieldStrength) {
            return Some(3.0 * s);
        }
        // Nuance dont la fiche ne dit rien de la résistance : celle du métal le plus courant.
        return match tarnish_of(material) {
            Tarnish::Rust => Some(1080.0),
            Tarnish::Aluminium | Tarnish::Copper => Some(900.0),
            Tarnish::Zinc => Some(400.0),
            _ => None,
        };
    }
    if let Some(m) = material.value(Property::HardnessMohs) {
        return Some(mohs(m));
    }
    let limy = ["marble", "limestone", "chalk", "plaster", "gypsum"];
    if limy.iter().any(|t| material.id.contains(t)) {
        return Some(mohs(3.0));
    }
    // Grains de quartz ou de feldspath.
    let hard = ["stone", "concrete", "brick", "ceramic", "mineral"];
    if hard.iter().any(|t| material.is(t)) {
        return Some(mohs(6.0));
    }
    material.is("wood").then_some(35.0)
}

/// Un objet n'en raye un autre que s'il est au moins 1,2 fois plus dur (Tabor).
pub const HARDER: f64 = 1.2;

/// Rayure laissée par une pointe appuyée de `force` newtons sur une matière de dureté `soft`
/// (MPa) : largeur (mm) et profondeur (µm). Rien si la pointe n'est pas assez dure.
///
/// La pression sous la moitié avant de la pointe vaut la dureté : `w = √(8F / πH)`. La
/// profondeur est celle d'un cône dont le flanc monte de 20° (choix).
#[must_use]
pub fn groove(force: f64, tool: f64, soft: f64) -> Option<(f32, f32)> {
    if !(force > 0.0 && soft > 0.0 && tool >= HARDER * soft) {
        return None;
    }
    let width = (8.0 * force / (std::f64::consts::PI * soft * 1e6)).sqrt();
    let depth = 0.5 * width * 20.0f64.to_radians().tan();
    Some(((width * 1e3) as f32, (depth * 1e6) as f32))
}

/// Matière arrachée (m³) par un frottement de `work` joules (force × glissement) sur une surface
/// de dureté `soft` (MPa) : Archard, coefficient 10⁻³ d'une usure par abrasion.
#[must_use]
pub fn rubbed_off(work: f64, soft: f64) -> f64 {
    1e-3 * work.max(0.0) / (soft * 1e6)
}

/// Part de la surface dont la peinture a lâché, d'après sa vie passée `chalk` et la faiblesse
/// `weak` de l'endroit (1 : ordinaire).
#[must_use]
pub fn peeled(chalk: f32, weak: f32) -> f32 {
    let t = ((chalk * weak - FIRST_PEEL) / (2.5 - FIRST_PEEL)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Vie passée où la peinture commence à lâcher.
pub const FIRST_PEEL: f32 = 0.7;

/// Résistance qui reste à une pièce de `wall` mm rongée de `loss` µm sur ses deux faces.
#[must_use]
pub fn strength_left(loss: f32, wall: f32) -> f32 {
    if wall <= 0.0 {
        return 1.0;
    }
    (1.0 - 2.0 * loss / (wall * 1000.0)).clamp(0.05, 1.0)
}

/// Ce que devient une matière laissée à l'air.
#[must_use]
pub fn tarnish_of(material: &Material) -> Tarnish {
    let is = |t: &str| material.is(t);
    if is("stainless_steel") {
        Tarnish::None
    } else if is("steel") || is("cast_iron") || is("iron") || material.id == "wrought_iron" {
        Tarnish::Rust
    } else if is("copper") || is("copper_alloy") || is("bronze") || is("brass") {
        Tarnish::Copper
    } else if is("aluminium") {
        Tarnish::Aluminium
    } else if is("zinc") || material.id == "zinc_alloy" {
        Tarnish::Zinc
    } else if is("wood") {
        Tarnish::Wood
    } else {
        Tarnish::None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use se_matter::Library;

    const PLACES: [WearPlace; 5] = [
        WearPlace::Indoor,
        WearPlace::Countryside,
        WearPlace::City,
        WearPlace::Coast,
        WearPlace::Industry,
    ];

    #[test]
    fn each_place_falls_in_its_iso_9223_category() {
        // Tableau 2 de la norme : bornes C1 à C5 de la première année (µm).
        let table = [
            (Tarnish::Rust, [0.0, 1.3, 25.0, 50.0, 80.0, 200.0]),
            (Tarnish::Zinc, [0.0, 0.1, 0.7, 2.1, 4.2, 8.4]),
        ];
        for (metal, edges) in table {
            for (i, place) in PLACES.into_iter().enumerate() {
                let r = first_year(metal, &Air::of(place));
                assert!(
                    r > edges[i] && r <= edges[i + 1],
                    "{metal:?} {place:?} : {r} µm hors de {} à {}",
                    edges[i],
                    edges[i + 1]
                );
            }
        }
    }

    #[test]
    fn a_dose_adds_up_to_the_iso_9224_power_law() {
        let air = Air::of(WearPlace::Coast);
        let r = first_year(Tarnish::Rust, &air);
        let dose = dose_per_year(Tarnish::Rust, &air);
        let ten = f64::from(loss(Tarnish::Rust, (10.0 * dose) as f32));
        assert!((ten / (r * 10f64.powf(0.523)) - 1.0).abs() < 1e-3);
    }

    #[test]
    fn a_key_scratches_paint_and_aluminium_but_not_glass() {
        let library = Library::builtin().unwrap();
        let h = |id: &str| hardness(library.material(id).unwrap()).unwrap();
        let key = crate::scratch::Tool::Key.hardness();
        assert!(groove(10.0, key, PAINT_HARDNESS).is_some());
        assert!(groove(10.0, key, h("aluminium")).is_some());
        assert!(groove(10.0, key, h("aluminium_alloy")).is_some());
        assert!(groove(10.0, key, h("glass")).is_none());
        // Le quartz d'un caillou raye le verre, le verre raye l'acier doux.
        assert!(groove(10.0, h("granite"), h("glass")).is_some());
        assert!(groove(10.0, h("glass"), h("steel")).is_some());
        assert_eq!(hardness(library.material("rubber").unwrap()), None);
    }

    #[test]
    fn wet_days_do_not_change_the_year() {
        for p in [0.0, 0.2, 0.38, 0.55] {
            let mean = p * wetness_weight(true, p) + (1.0 - p) * wetness_weight(false, p);
            assert!((mean - 1.0).abs() < 1e-9 && wetness_weight(false, p) > 0.0);
        }
    }

    #[test]
    fn materials_tarnish_as_they_should() {
        let library = Library::builtin().unwrap();
        for (id, expected) in [
            ("steel", Tarnish::Rust),
            ("cast_iron", Tarnish::Rust),
            ("stainless_steel_304", Tarnish::None),
            ("copper", Tarnish::Copper),
            ("brass", Tarnish::Copper),
            ("aluminium_alloy", Tarnish::Aluminium),
            ("zinc", Tarnish::Zinc),
            ("wood_oak_white_white", Tarnish::Wood),
            ("glass", Tarnish::None),
        ] {
            assert_eq!(tarnish_of(library.material(id).unwrap()), expected, "{id}");
        }
    }
}
