//! Composant `Character` et fichier `.secharacter` (même JSON) : pièces par emplacement,
//! couleurs, blend shapes, proportions.

use std::collections::BTreeMap;
use std::path::Path;

use se_ecs::component::Component;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{Catalog, CharacterError, REQUIRED_SLOTS, SLOTS};

/// Version du format `.secharacter`.
pub const CHARACTER_VERSION: u32 = 1;
/// Extension des fichiers de personnage.
pub const CHARACTER_EXTENSION: &str = "secharacter";

/// Clés de couleur. Le corps et la tête prennent « peau » ; les autres pièces la couleur de
/// leur emplacement.
pub const COLOR_KEYS: [&str; 8] = [
    "peau",
    "yeux",
    "cheveux",
    "haut",
    "bas",
    "chaussures",
    "chapeau",
    "cape",
];

/// Blend shapes pilotés par le lip sync (jamais tirés au hasard).
pub const MOUTH_MORPHS: [&str; 5] = [
    "bouche_ouverte",
    "levres_rondes",
    "levres_etirees",
    "levres_fermees",
    "levres_dents",
];

/// Blend shapes des traits d'une tête : sexe, âge, origines, forme des yeux.
pub const TRAIT_MORPHS: [&str; 9] = [
    "feminin",
    "masculin",
    "age",
    "africain",
    "asiatique",
    "europeen",
    "paupieres",
    "yeux_grands",
    "yeux_amande",
];

/// Bornes des proportions.
pub const PROPORTION_RANGE: (f32, f32) = (0.8, 1.25);

fn default_version() -> u32 {
    CHARACTER_VERSION
}

fn one() -> f32 {
    1.0
}

/// Proportions du personnage (1 = modèle d'origine).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Proportions {
    /// Taille (échelle verticale).
    #[serde(default = "one")]
    pub taille: f32,
    /// Carrure (échelle horizontale).
    #[serde(default = "one")]
    pub largeur: f32,
    /// Taille de la tête (échelle de l'os « tete »).
    #[serde(default = "one")]
    pub tete: f32,
}

impl Default for Proportions {
    fn default() -> Self {
        Self {
            taille: 1.0,
            largeur: 1.0,
            tete: 1.0,
        }
    }
}

/// Personnage modulaire (composant ECS « Character », contenu d'un `.secharacter`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Character {
    /// Version du format.
    #[serde(default = "default_version")]
    pub version: u32,
    /// Nom affiché.
    #[serde(default)]
    pub name: String,
    /// Pièce choisie par emplacement (`corps`, `tete`, `yeux` obligatoires).
    pub parts: BTreeMap<String, String>,
    /// Couleurs sRGB « #rrggbb » par clé (voir [`COLOR_KEYS`]).
    #[serde(default)]
    pub colors: BTreeMap<String, String>,
    /// Poids des blend shapes (0 à 1), par nom.
    #[serde(default)]
    pub morphs: BTreeMap<String, f32>,
    /// Proportions.
    #[serde(default)]
    pub proportions: Proportions,
}

/// Une pièce à dessiner, prête pour le moteur de rendu.
#[derive(Debug, Clone, PartialEq)]
pub struct PartDraw {
    /// Emplacement.
    pub slot: String,
    /// Identifiant de la pièce.
    pub part: String,
    /// Modèle relatif aux assets.
    pub model: String,
    /// Teinte linéaire RVBA.
    pub tint: [f32; 4],
    /// Blend shapes de la pièce et leur poids.
    pub morphs: BTreeMap<String, f32>,
    /// Pièce souple : bouge dans le vent.
    pub soft: Option<crate::SoftPart>,
}

/// Couleur « #rrggbb » → RVB sRGB 0..1.
///
/// # Errors
/// Texte lisible si le format est faux.
pub fn parse_hex(text: &str) -> Result<[f32; 3], String> {
    let hex = text.strip_prefix('#').unwrap_or(text);
    if hex.len() != 6 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(format!("couleur « {text} » : format « #rrggbb » attendu"));
    }
    let byte =
        |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).map_or(0.0, |b| f32::from(b) / 255.0);
    Ok([byte(0), byte(2), byte(4)])
}

/// Composante sRGB (0 à 1) → linéaire.
#[must_use]
pub fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.040_45 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// Couleur linéaire → « #rrggbb ».
#[must_use]
pub fn to_hex(linear: [f32; 3]) -> String {
    let [r, g, b] = linear.map(|c| {
        let c = c.clamp(0.0, 1.0);
        let s = if c <= 0.003_130_8 {
            c * 12.92
        } else {
            1.055 * c.powf(1.0 / 2.4) - 0.055
        };
        (s * 255.0).round() as u8
    });
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// Clé de couleur d'un emplacement.
#[must_use]
pub fn color_key(slot: &str) -> &str {
    match slot {
        "corps" | "tete" => "peau",
        other => other,
    }
}

/// Fusionne `patch` dans `target` : objets fusionnés récursivement, `null` retire la clé.
fn merge(target: &mut Value, patch: &Value) {
    match (target, patch) {
        (Value::Object(t), Value::Object(p)) => {
            for (k, v) in p {
                if v.is_null() {
                    t.remove(k);
                } else {
                    merge(t.entry(k.clone()).or_insert(Value::Null), v);
                }
            }
        }
        (t, p) => *t = p.clone(),
    }
}

/// Générateur pseudo-aléatoire déterministe (SplitMix64) : même graine = même personnage.
#[derive(Debug, Clone)]
pub struct Rng(u64);

impl Rng {
    /// Nouveau générateur.
    #[must_use]
    pub fn new(seed: u64) -> Self {
        Self(seed ^ 0x9E37_79B9_7F4A_7C15)
    }

    /// Entier suivant.
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Flottant dans [0, 1).
    pub fn unit(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / (1u64 << 24) as f32
    }

    /// Flottant dans [a, b).
    pub fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.unit()
    }

    /// Élément au hasard (`None` si vide).
    pub fn pick<'a, T>(&mut self, items: &'a [T]) -> Option<&'a T> {
        if items.is_empty() {
            None
        } else {
            items.get((self.next_u64() % items.len() as u64) as usize)
        }
    }
}

const SKIN: [&str; 8] = [
    "#f6d7c3", "#eac2a5", "#d9a47f", "#c68863", "#a86b4a", "#8d5536", "#6b3e26", "#4a2a1a",
];
const HAIR: [&str; 9] = [
    "#1c1410", "#3b2416", "#6a4428", "#a5723f", "#d8b26a", "#e8d6a0", "#8c2f1e", "#9a9a9a",
    "#3a4fa0",
];
const EYES: [&str; 6] = [
    "#3b2a1e", "#6b4a2b", "#3f7a3a", "#3a6ea8", "#7a8a96", "#2a2a2a",
];
const NAMES: [&str; 24] = [
    "Alix",
    "Camille",
    "Sacha",
    "Noa",
    "Lou",
    "Eden",
    "Maxime",
    "Charlie",
    "Andréa",
    "Claude",
    "Dominique",
    "Morgan",
    "Elie",
    "Jules",
    "Robin",
    "Sasha",
    "Ange",
    "Lison",
    "Marin",
    "Swann",
    "Yaël",
    "Gaël",
    "Loan",
    "Nils",
];

/// Part de traits féminins (0 à 1) → blend shapes de la tête, neutre à 0,5.
pub(crate) fn gender(feminine: f32) -> BTreeMap<String, f32> {
    let side = (feminine.clamp(0.0, 1.0) - 0.5) * 2.0;
    BTreeMap::from([
        ("feminin".to_owned(), side.max(0.0)),
        ("masculin".to_owned(), (-side).max(0.0)),
    ])
}

/// Origines du visage tirées au hasard, plus souvent accordées à la peau `tint` (« #rrggbb »).
pub(crate) fn origins(tint: &str, rng: &mut Rng) -> BTreeMap<String, f32> {
    let color = parse_hex(tint).unwrap_or([0.75, 0.6, 0.5]);
    let (melanin, _) = se_living::skin::composition(color.map(srgb_to_linear));
    let dark = ((melanin - 0.10) / 0.18).clamp(0.0, 1.0);
    let african = dark * rng.range(0.6, 1.0);
    let split = rng.unit();
    let rest = 1.0 - african;
    BTreeMap::from([
        ("africain".to_owned(), african),
        ("asiatique".to_owned(), rest * split * split),
        ("europeen".to_owned(), rest * (1.0 - split * split)),
    ])
}

fn random_color(rng: &mut Rng) -> String {
    // Teinte au hasard, saturation et luminosité modérées (vêtements).
    let h = rng.unit() * 6.0;
    let s = rng.range(0.25, 0.85);
    let v = rng.range(0.3, 0.95);
    let c = v * s;
    let x = c * (1.0 - ((h % 2.0) - 1.0).abs());
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = v - c;
    let to = |f: f32| ((f + m).clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{:02x}{:02x}{:02x}", to(r), to(g), to(b))
}

impl Character {
    /// Lit un `.secharacter`.
    ///
    /// # Errors
    /// [`CharacterError::File`] si le fichier est absent ou son JSON invalide.
    pub fn from_file(path: &Path) -> Result<Self, CharacterError> {
        let shown = path.display().to_string();
        let text = std::fs::read_to_string(path).map_err(|e| CharacterError::File {
            path: shown.clone(),
            message: format!("lecture impossible ({e})"),
        })?;
        serde_json::from_str(&text).map_err(|e| CharacterError::File {
            path: shown,
            message: format!("JSON invalide : {e}"),
        })
    }

    /// JSON lisible (contenu d'un `.secharacter`).
    #[must_use]
    pub fn to_pretty_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    /// Personnage au hasard, déterministe pour une graine donnée.
    #[must_use]
    pub fn random(catalog: &Catalog, seed: u64) -> Self {
        let mut rng = Rng::new(seed);
        let mut parts = BTreeMap::new();
        for slot in SLOTS {
            let ids: Vec<&str> = catalog.parts_in(slot).map(|p| p.id.as_str()).collect();
            let chance = match slot {
                "corps" | "tete" | "yeux" => 1.0,
                "haut" | "bas" | "chaussures" => 0.95,
                "cheveux" => 0.85,
                "chapeau" => 0.35,
                _ => 0.3,
            };
            if rng.unit() < chance
                && let Some(id) = rng.pick(&ids)
            {
                parts.insert(slot.to_owned(), (*id).to_owned());
            }
        }
        let mut colors = BTreeMap::new();
        let pick =
            |rng: &mut Rng, list: &[&str]| (*rng.pick(list).unwrap_or(&"#ffffff")).to_owned();
        colors.insert("peau".to_owned(), pick(&mut rng, &SKIN));
        colors.insert("cheveux".to_owned(), pick(&mut rng, &HAIR));
        colors.insert("yeux".to_owned(), pick(&mut rng, &EYES));
        for key in ["haut", "bas", "chaussures", "chapeau", "cape"] {
            colors.insert(key.to_owned(), random_color(&mut rng));
        }
        let mut character = Self {
            version: CHARACTER_VERSION,
            name: (*rng.pick(&NAMES).unwrap_or(&"Sans nom")).to_owned(),
            parts,
            colors,
            morphs: BTreeMap::new(),
            proportions: Proportions {
                taille: rng.range(0.9, 1.1),
                largeur: rng.range(0.9, 1.15),
                tete: rng.range(0.92, 1.1),
            },
        };
        for name in character.available_morphs(catalog) {
            if !MOUTH_MORPHS.contains(&name.as_str()) && !TRAIT_MORPHS.contains(&name.as_str()) {
                let max = if name == "sourire" { 0.6 } else { 1.0 };
                character
                    .morphs
                    .insert(name, (rng.range(0.0, max) * 100.0).round() / 100.0);
            }
        }
        // Des traits qui vont ensemble : un sexe, un âge, des origines.
        let tint = character.colors.get("peau").cloned().unwrap_or_default();
        let feminine = rng.unit();
        let mut traits = origins(&tint, &mut rng);
        traits.extend(gender(feminine));
        traits.insert("age".to_owned(), rng.range(0.0, 0.5));
        let known = character.available_morphs(catalog);
        for (name, w) in traits.into_iter().filter(|(n, _)| known.contains(n)) {
            character.morphs.insert(name, (w * 100.0).round() / 100.0);
        }
        character
    }

    /// Blend shapes disponibles avec les pièces choisies (union, ordre du catalogue).
    #[must_use]
    pub fn available_morphs(&self, catalog: &Catalog) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for id in self.parts.values() {
            for m in catalog.part(id).map(|p| p.morphs.as_slice()).unwrap_or(&[]) {
                if !out.contains(m) {
                    out.push(m.clone());
                }
            }
        }
        out
    }

    /// Vérifie le personnage contre le catalogue.
    ///
    /// # Errors
    /// [`CharacterError::Invalid`] avec ce qui ne va pas et ce qui existe.
    pub fn validate(&self, catalog: &Catalog) -> Result<(), CharacterError> {
        let bad = |m: String| Err(CharacterError::Invalid(m));
        if self.version != CHARACTER_VERSION {
            return bad(format!(
                "version {} ; version lue : {CHARACTER_VERSION}",
                self.version
            ));
        }
        for (slot, id) in &self.parts {
            if !SLOTS.contains(&slot.as_str()) {
                return bad(format!(
                    "emplacement « {slot} » inconnu ; emplacements : {}",
                    SLOTS.join(", ")
                ));
            }
            match catalog.part(id) {
                Some(p) if p.slot == *slot => {}
                _ => {
                    return bad(format!(
                        "pièce « {id} » introuvable pour « {slot} » ; pièces : {}",
                        catalog.ids_in(slot)
                    ));
                }
            }
        }
        for slot in REQUIRED_SLOTS {
            if !self.parts.contains_key(slot) {
                return bad(format!(
                    "emplacement obligatoire « {slot} » vide ; pièces : {}",
                    catalog.ids_in(slot)
                ));
            }
        }
        for (key, value) in &self.colors {
            if !COLOR_KEYS.contains(&key.as_str()) {
                return bad(format!(
                    "couleur « {key} » inconnue ; clés : {}",
                    COLOR_KEYS.join(", ")
                ));
            }
            parse_hex(value).map_err(CharacterError::Invalid)?;
        }
        let available = self.available_morphs(catalog);
        for (name, w) in &self.morphs {
            if !available.contains(name) {
                return bad(format!(
                    "blend shape « {name} » absent des pièces choisies ; disponibles : {}",
                    available.join(", ")
                ));
            }
            if !(0.0..=1.0).contains(w) {
                return bad(format!(
                    "blend shape « {name} » = {w} : entre 0 et 1 attendu"
                ));
            }
        }
        let (lo, hi) = PROPORTION_RANGE;
        let p = self.proportions;
        for (name, v) in [
            ("taille", p.taille),
            ("largeur", p.largeur),
            ("tete", p.tete),
        ] {
            if !(lo..=hi).contains(&v) {
                return bad(format!(
                    "proportion « {name} » = {v} : entre {lo} et {hi} attendu"
                ));
            }
        }
        Ok(())
    }

    /// Applique une modification partielle (JSON fusionné ; `null` retire une pièce, une
    /// couleur ou un blend shape), puis vérifie le résultat.
    ///
    /// # Errors
    /// [`CharacterError::Invalid`] si le résultat est invalide (le personnage est inchangé).
    pub fn patched(&self, patch: &Value, catalog: &Catalog) -> Result<Self, CharacterError> {
        let mut value =
            serde_json::to_value(self).map_err(|e| CharacterError::Invalid(e.to_string()))?;
        merge(&mut value, patch);
        let next: Self = serde_json::from_value(value).map_err(|e| {
            CharacterError::Invalid(format!(
                "{e} ; champs : name, parts, colors, morphs, proportions (taille, largeur, tete)"
            ))
        })?;
        next.validate(catalog)?;
        Ok(next)
    }

    /// Pièces à dessiner, dans l'ordre de [`SLOTS`]. Les pièces inconnues sont ignorées
    /// (le personnage est validé à l'écriture).
    #[must_use]
    pub fn draw_parts(&self, catalog: &Catalog) -> Vec<PartDraw> {
        let mut out = Vec::new();
        let fit = self
            .parts
            .get("corps")
            .and_then(|id| catalog.part(id))
            .map(|body| body.fit.clone())
            .unwrap_or_default();
        for slot in SLOTS {
            let Some(part) = self.parts.get(slot).and_then(|id| catalog.part(id)) else {
                continue;
            };
            let rgb = self
                .colors
                .get(color_key(slot))
                .and_then(|c| parse_hex(c).ok())
                .unwrap_or([1.0; 3]);
            let eyes = self.parts.get("yeux");
            let morphs = part
                .morphs
                .iter()
                .map(|m| {
                    // Les paupières prennent la forme de la pièce « yeux ».
                    let extra = if slot == "tete" && eyes == Some(m) {
                        1.0
                    } else if slot == "corps" {
                        0.0
                    } else {
                        fit.get(m).copied().unwrap_or(0.0)
                    };
                    (
                        m.clone(),
                        self.morphs.get(m).copied().unwrap_or(0.0) + extra,
                    )
                })
                .collect();
            let mut color = rgb.map(srgb_to_linear);
            if color_key(slot) == "peau" {
                color = se_living::skin::plausible(color);
            }
            let [red, green, blue] = color;
            out.push(PartDraw {
                slot: slot.to_owned(),
                part: part.id.clone(),
                model: part.model_path(),
                tint: [red, green, blue, 1.0],
                morphs,
                soft: part.soft,
            });
        }
        out
    }
}
