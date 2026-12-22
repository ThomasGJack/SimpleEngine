//! Lecture des fichiers : chaque erreur nomme le fichier, l'entrée et la clé.

use std::collections::BTreeMap;

use toml::{Table, Value};

use crate::contact::{FrictionPair, ReboundPair, Surface};
use crate::element::{Element, State};
use crate::library::Source;
use crate::material::{BandAbsorption, Coefficients, Color, Material};
use crate::optics::{Observer, SAMPLES, Spectrum};
use crate::{Check, Finish, MatterError, Property, Quantity};

const VERSION: i64 = 1;
const SHADINGS: [&str; 5] = ["standard", "glass", "cloth", "subsurface", "hair"];
const PATTERNS: [&str; 4] = ["none", "wood", "marble", "noise"];

type Result<T> = std::result::Result<T, String>;

/// Table lue clé par clé : ce qui reste à la fin est une faute de frappe.
struct Reader {
    what: String,
    table: Table,
}

impl Reader {
    fn new(what: impl Into<String>, value: Value) -> Result<Self> {
        let what = what.into();
        match value {
            Value::Table(table) => Ok(Self { what, table }),
            other => Err(format!(
                "{what} : table attendue, reçu {}",
                other.type_str()
            )),
        }
    }

    fn opt<T: serde::de::DeserializeOwned>(&mut self, key: &str) -> Result<Option<T>> {
        self.table
            .remove(key)
            .map(|v| {
                v.try_into()
                    .map_err(|e| format!("{}, « {key} » : {e}", self.what))
            })
            .transpose()
    }

    fn need<T: serde::de::DeserializeOwned>(&mut self, key: &str) -> Result<T> {
        self.opt(key)?
            .ok_or_else(|| format!("{} : clé « {key} » manquante", self.what))
    }

    fn finish(self, known: &[&str]) -> Result<()> {
        match self.table.keys().next() {
            None => Ok(()),
            Some(key) => Err(format!(
                "{} : clé « {key} » inconnue ; possibles : {}",
                self.what,
                known.join(", ")
            )),
        }
    }

    fn list(&mut self, key: &str) -> Result<Vec<Value>> {
        Ok(self.opt(key)?.unwrap_or_default())
    }
}

/// Contenu d'un fichier, avant fusion dans la bibliothèque.
#[derive(Default)]
pub(crate) struct Parsed {
    pub sources: BTreeMap<String, Source>,
    pub elements: Vec<Element>,
    pub materials: Vec<Material>,
    pub finishes: Vec<Finish>,
    pub spectra: Vec<Spectrum>,
    pub friction: Vec<FrictionPair>,
    pub rebound: Vec<ReboundPair>,
    pub heat: Vec<Extra>,
}

/// Grandeurs ajoutées à un matériau, ou à tous ceux d'une classe.
pub(crate) struct Extra {
    pub target: String,
    pub properties: BTreeMap<Property, Quantity>,
}

const FILE_KEYS: [&str; 12] = [
    "version",
    "family",
    "temperature",
    "wavelength_nm",
    "source",
    "element",
    "material",
    "finish",
    "spectrum",
    "friction",
    "rebound",
    "heat",
];

pub(crate) fn parse_file(file: &str, text: &str) -> std::result::Result<Parsed, MatterError> {
    read_file(text).map_err(|message| MatterError::data(file, message))
}

fn root(text: &str) -> Result<Reader> {
    let table: Table = text.parse().map_err(|e: toml::de::Error| e.to_string())?;
    let mut root = Reader {
        what: "fichier".to_owned(),
        table,
    };
    let version: i64 = root.need("version")?;
    if version == VERSION {
        Ok(root)
    } else {
        Err(format!(
            "version {version} non prise en charge (attendu : {VERSION})"
        ))
    }
}

fn read_file(text: &str) -> Result<Parsed> {
    let mut root = root(text)?;
    let family: Option<String> = root.opt("family")?;
    let temperature: f64 = root.opt("temperature")?.unwrap_or(293.15);
    if let Some(waves) = root.opt::<Value>("wavelength_nm")? {
        let mut waves = Reader::new("wavelength_nm", waves)?;
        let grid: (f64, f64, usize) = (
            waves.need("start")?,
            waves.need("step")?,
            waves.need("count")?,
        );
        if grid != (380.0, 10.0, SAMPLES) {
            return Err(
                "wavelength_nm : seule la grille 380 à 780 nm tous les 10 nm est lue".to_owned(),
            );
        }
    }
    let mut out = Parsed::default();
    for (id, value) in root.opt::<Table>("source")?.unwrap_or_default() {
        let mut r = Reader::new(format!("source « {id} »"), value)?;
        let source = Source {
            title: r.need("title")?,
            url: r.need("url")?,
            licence: r.need("licence")?,
        };
        r.finish(&["title", "url", "licence"])?;
        out.sources.insert(id, source);
    }
    for value in root.list("element")? {
        out.elements.push(element(value, temperature)?);
    }
    for value in root.list("material")? {
        out.materials
            .push(material(value, family.as_deref(), temperature)?);
    }
    for value in root.list("finish")? {
        out.finishes.push(finish(value)?);
    }
    for (id, value) in root.opt::<Table>("spectrum")?.unwrap_or_default() {
        out.spectra.push(spectrum(id, value)?);
    }
    for value in root.list("friction")? {
        out.friction.push(friction(value)?);
    }
    for value in root.list("rebound")? {
        out.rebound.push(rebound(value)?);
    }
    for value in root.list("heat")? {
        let mut r = Reader::new("heat", value)?;
        let target: String = r.need("for")?;
        r.what = format!("heat « {target} »");
        let properties = quantities(&mut r, temperature)?;
        let known: Vec<_> = Property::ALL.iter().map(|p| p.key()).collect();
        r.finish(&known)?;
        out.heat.push(Extra { target, properties });
    }
    root.finish(&FILE_KEYS)?;
    Ok(out)
}

pub(crate) fn parse_observer(file: &str, text: &str) -> std::result::Result<Observer, MatterError> {
    let read = || -> Result<Observer> {
        let mut root = root(text)?;
        let _: String = root.need("source")?;
        let mut curve = |key: &str| -> Result<Vec<f64>> { samples(root.need(key)?, key) };
        Ok(Observer {
            x: curve("x")?,
            y: curve("y")?,
            z: curve("z")?,
            d65: curve("d65")?,
        })
    };
    read().map_err(|message| MatterError::data(file, message))
}

fn samples(values: Vec<f64>, what: &str) -> Result<Vec<f64>> {
    if values.len() != SAMPLES {
        return Err(format!(
            "{what} : {} valeurs au lieu de {SAMPLES} (380 à 780 nm tous les 10 nm)",
            values.len()
        ));
    }
    match values.iter().find(|v| !v.is_finite() || **v < 0.0) {
        Some(bad) => Err(format!("{what} : valeur {bad} interdite")),
        None => Ok(values),
    }
}

fn quantity(
    what: &str,
    property: Property,
    value: Value,
    default_temperature: f64,
) -> Result<Quantity> {
    let what = format!("{what}, {}", property.key());
    let mut r = Reader::new(what.clone(), value)?;
    let unit: String = r.need("unit")?;
    if unit != property.unit() {
        return Err(format!(
            "{what} : unité « {unit} », attendu « {} »",
            property.unit()
        ));
    }
    let (low, high) = property.bounds();
    let plausible = |v: f64| -> Result<f64> {
        if v.is_finite() && (low..=high).contains(&v) {
            Ok(v)
        } else {
            Err(format!(
                "{what} : {v} {unit} hors des bornes physiques {low} à {high}"
            ))
        }
    };
    let number = plausible(r.need("value")?)?;
    let range: Option<[f64; 2]> = r.opt("range")?;
    if let Some([a, b]) = range {
        plausible(a)?;
        plausible(b)?;
        if !(a..=b).contains(&number) {
            return Err(format!(
                "{what} : la valeur {number} sort de sa marge [{a}, {b}]"
            ));
        }
    }
    let check = match r.opt::<Value>("check")? {
        None => None,
        Some(v) => {
            let mut c = Reader::new(format!("{what}, check"), v)?;
            let check = Check {
                value: plausible(c.need("value")?)?,
                source: c.need("source")?,
            };
            c.finish(&["value", "source"])?;
            Some(check)
        }
    };
    let q = Quantity {
        value: number,
        unit: property.unit(),
        source: r.need("source")?,
        temperature: r.opt("temperature")?.unwrap_or(default_temperature),
        range,
        check,
        note: r.opt("note")?,
    };
    r.finish(&[
        "value",
        "unit",
        "source",
        "range",
        "temperature",
        "check",
        "note",
    ])?;
    Ok(q)
}

fn quantities(r: &mut Reader, temperature: f64) -> Result<BTreeMap<Property, Quantity>> {
    let mut out = BTreeMap::new();
    for property in Property::ALL.iter().copied() {
        if let Some(value) = r.table.remove(property.key()) {
            out.insert(property, quantity(&r.what, property, value, temperature)?);
        }
    }
    Ok(out)
}

fn identifier(id: String) -> Result<String> {
    let valid = !id.is_empty()
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
    if valid {
        Ok(id)
    } else {
        Err(format!(
            "identifiant « {id} » : minuscules, chiffres et _ seulement"
        ))
    }
}

fn element(value: Value, temperature: f64) -> Result<Element> {
    let mut r = Reader::new("élément", value)?;
    let number: u8 = r.need("number")?;
    r.what = format!("élément {number}");
    let state: String = r.need("state")?;
    let element = Element {
        number,
        symbol: r.need("symbol")?,
        id: identifier(r.need("id")?)?,
        name_fr: r.need("name_fr")?,
        name_en: r.need("name_en")?,
        period: r.need("period")?,
        group: r.opt("group")?,
        state: State::parse(&state)
            .ok_or_else(|| format!("{} : état « {state} » inconnu", r.what))?,
        radioactive: r.need("radioactive")?,
        spectrum: r.opt("spectrum")?,
        properties: quantities(&mut r, temperature)?,
    };
    r.finish(&[
        "number",
        "symbol",
        "id",
        "name_fr",
        "name_en",
        "period",
        "group",
        "state",
        "radioactive",
        "spectrum",
    ])?;
    Ok(element)
}

fn one_of(what: &str, value: String, known: &[&str]) -> Result<String> {
    if known.contains(&value.as_str()) {
        Ok(value)
    } else {
        Err(format!(
            "{what} : « {value} » inconnu ; possibles : {}",
            known.join(", ")
        ))
    }
}

fn unit_values(what: &str, values: &[f32]) -> Result<()> {
    match values.iter().find(|v| !(0.0..=1.0).contains(*v)) {
        Some(bad) => Err(format!("{what} : {bad} doit être entre 0 et 1")),
        None => Ok(()),
    }
}

fn coefficients(r: &mut Reader, key: &str) -> Result<Option<Coefficients>> {
    let Some(value) = r.opt::<Value>(key)? else {
        return Ok(None);
    };
    let mut c = Reader::new(format!("{}, {key}", r.what), value)?;
    let unit: String = c.need("unit")?;
    one_of(&c.what, unit, &["1/m"])?;
    let found = Coefficients {
        value: c.need("value")?,
        source: c.need("source")?,
        estimated: c.opt("estimated")?.unwrap_or(false),
        note: c.opt("note")?,
    };
    if let Some(bad) = found.value.iter().find(|v| !v.is_finite() || **v < 0.0) {
        return Err(format!("{} : {bad} doit être positif", c.what));
    }
    c.finish(&["value", "unit", "source", "estimated", "note"])?;
    Ok(Some(found))
}

fn material(value: Value, family: Option<&str>, temperature: f64) -> Result<Material> {
    let mut r = Reader::new("matériau", value)?;
    let id = identifier(r.need("id")?)?;
    r.what = format!("matériau « {id} »");
    let what = r.what.clone();
    let temperature = r.opt("temperature")?.unwrap_or(temperature);
    let color = match r.opt::<Value>("color")? {
        None => None,
        Some(v) => {
            let mut c = Reader::new(format!("{what}, color"), v)?;
            let unit: String = c.need("unit")?;
            one_of(&c.what, unit, &["sRGB linear"])?;
            let color = Color {
                value: c.need("value")?,
                source: c.need("source")?,
                estimated: c.opt("estimated")?.unwrap_or(false),
                note: c.opt("note")?,
            };
            unit_values(&c.what, &color.value)?;
            c.finish(&["value", "unit", "source", "estimated", "note"])?;
            Some(color)
        }
    };
    let sound_absorption = match r.opt::<Value>("sound_absorption")? {
        None => None,
        Some(v) => {
            let mut s = Reader::new(format!("{what}, sound_absorption"), v)?;
            let _: String = s.need("unit")?;
            let bands = BandAbsorption {
                value: s.need("value")?,
                source: s.need("source")?,
                note: s.opt("note")?,
            };
            unit_values(&s.what, &bands.value)?;
            if !(6..=7).contains(&bands.value.len()) {
                return Err(format!(
                    "{} : 6 ou 7 bandes attendues, de 125 Hz à 4 ou 8 kHz",
                    s.what
                ));
            }
            s.finish(&["value", "unit", "source", "note"])?;
            Some(bands)
        }
    };
    let absorption = coefficients(&mut r, "absorption")?;
    let scattering = coefficients(&mut r, "scattering")?;
    let material = Material {
        family: match r.opt("family")?.or_else(|| family.map(str::to_owned)) {
            Some(family) => family,
            None => return Err(format!("{what} : clé « family » manquante")),
        },
        name_fr: r.need("name_fr")?,
        name_en: r.need("name_en")?,
        aliases: r.opt("aliases")?.unwrap_or_default(),
        latin: r.opt("latin")?,
        element: r.opt("element")?,
        tags: r.opt("tags")?.unwrap_or_default(),
        finish: r.opt("finish")?.unwrap_or_else(|| "raw".to_owned()),
        shading: one_of(
            &what,
            r.opt("shading")?.unwrap_or_else(|| "standard".to_owned()),
            &SHADINGS,
        )?,
        pattern: one_of(
            &what,
            r.opt("pattern")?.unwrap_or_else(|| "none".to_owned()),
            &PATTERNS,
        )?,
        spectrum: r.opt("spectrum")?,
        spectrum_note: r.opt("spectrum_note")?,
        color,
        absorption,
        scattering,
        sound_absorption,
        properties: quantities(&mut r, temperature)?,
        id,
    };
    let mut known = vec![
        "id",
        "family",
        "name_fr",
        "name_en",
        "aliases",
        "latin",
        "element",
        "tags",
        "temperature",
        "finish",
        "shading",
        "pattern",
        "spectrum",
        "spectrum_note",
        "color",
        "absorption",
        "scattering",
        "sound_absorption",
    ];
    known.extend(Property::ALL.iter().map(|p| p.key()));
    r.finish(&known)?;
    Ok(material)
}

fn finish(value: Value) -> Result<Finish> {
    let mut r = Reader::new("finition", value)?;
    let finish = Finish {
        id: identifier(r.need("id")?)?,
        name_fr: r.need("name_fr")?,
        name_en: r.need("name_en")?,
        aliases: r.opt("aliases")?.unwrap_or_default(),
        roughness: r.need("roughness")?,
    };
    unit_values(&format!("finition « {} »", finish.id), &[finish.roughness])?;
    r.finish(&["id", "name_fr", "name_en", "aliases", "roughness"])?;
    Ok(finish)
}

fn spectrum(id: String, value: Value) -> Result<Spectrum> {
    let mut r = Reader::new(format!("spectre « {id} »"), value)?;
    let (n, k) = (format!("{}, n", r.what), format!("{}, k", r.what));
    let spectrum = Spectrum {
        id: identifier(id)?,
        source: r.need("source")?,
        page: r.opt("page")?.unwrap_or_default(),
        reference: r.need("reference")?,
        extinction_measured: r.opt("extinction_measured")?.unwrap_or(true),
        n: samples(r.need("n")?, &n)?,
        k: samples(r.need("k")?, &k)?,
        scattering: r
            .opt("scattering")?
            .map(|values| samples(values, &format!("{}, scattering", r.what)))
            .transpose()?,
        scattering_note: r.opt("scattering_note")?,
    };
    r.finish(&[
        "source",
        "page",
        "reference",
        "extinction_measured",
        "n",
        "k",
        "scattering",
        "scattering_note",
    ])?;
    Ok(spectrum)
}

fn interval(what: &str, range: [f64; 2], max: f64) -> Result<[f64; 2]> {
    if 0.0 <= range[0] && range[0] <= range[1] && range[1] <= max {
        Ok(range)
    } else {
        Err(format!(
            "{what} : [{}, {}] doit être croissant, entre 0 et {max}",
            range[0], range[1]
        ))
    }
}

fn friction(value: Value) -> Result<FrictionPair> {
    let mut r = Reader::new("friction", value)?;
    let (a, b): (String, String) = (r.need("a")?, r.need("b")?);
    r.what = format!("frottement {a}/{b}");
    let state: String = r.need("state")?;
    let mut coefficient = |key: &str| -> Result<Option<[f64; 2]>> {
        let range: Option<[f64; 2]> = r.opt(key)?;
        range.map(|v| interval(&r.what, v, 10.0)).transpose()
    };
    let (static_friction, kinetic_friction) = (coefficient("static")?, coefficient("kinetic")?);
    if static_friction.is_none() && kinetic_friction.is_none() {
        return Err(format!("{} : il faut « static » ou « kinetic »", r.what));
    }
    let pair = FrictionPair {
        surface: Surface::parse(&state).ok_or_else(|| {
            format!(
                "{} : état « {state} » inconnu ; possibles : dry, wet, lubricated",
                r.what
            )
        })?,
        static_friction,
        kinetic_friction,
        source: r.need("source")?,
        a,
        b,
    };
    r.finish(&["a", "b", "state", "static", "kinetic", "source"])?;
    Ok(pair)
}

fn rebound(value: Value) -> Result<ReboundPair> {
    let mut r = Reader::new("rebond", value)?;
    let pair = ReboundPair {
        ball: r.need("ball")?,
        target: r.need("target")?,
        restitution: interval("rebond", r.need("restitution")?, 1.0)?,
        speed: r.need("speed")?,
        source: r.need("source")?,
    };
    r.finish(&["ball", "target", "restitution", "speed", "source"])?;
    Ok(pair)
}
