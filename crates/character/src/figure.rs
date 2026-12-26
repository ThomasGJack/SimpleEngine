//! Figure (phase 77) : créateur de personnage réaliste, sans GPU.
//!
//! Une [`Figure`] étend le [`Character`] modulaire de la phase 32 : morphologie complète
//! (curseurs du corps), visage par curseurs et mélanges de visages types, peau (pores, rides,
//! taches de rousseur, maquillage), cheveux par mèches, yeux et dents, tenue. Elle se convertit
//! en [`Character`] (pièces, blend shapes, proportions) pour le rendu existant
//! ([`Figure::to_character`]) et fournit les données « réalistes » calculées sur CPU :
//! niveaux de détail automatiques ([`Figure::lods`]), mèches de cheveux
//! ([`Figure::hair_strands`]) et carte de détail de la peau ([`Figure::skin_map`]).
//!
//! [`Figure::from_description`] crée une Figure depuis un texte en français (« vieille femme
//! rousse aux yeux verts, petite et mince ») : ce que le texte fixe est respecté, le reste est
//! tiré au hasard de façon déterministe depuis la graine et le texte.

use std::collections::BTreeMap;
use std::path::Path;

use se_ecs::component::Component;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    CHARACTER_VERSION, Catalog, Character, CharacterError, PROPORTION_RANGE, Proportions, Rng,
    parse_hex,
};

/// Version du format `.sefigure`.
pub const FIGURE_VERSION: u32 = 1;
/// Extension des fichiers de Figure.
pub const FIGURE_EXTENSION: &str = "sefigure";

/// Curseurs du corps (−1 à 1, 0 = moyenne).
pub const BODY_SLIDERS: [&str; 11] = [
    "taille",
    "poids",
    "muscles",
    "epaules",
    "poitrine",
    "taille_fine",
    "hanches",
    "ventre",
    "jambes",
    "bras",
    "cou",
];

/// Curseurs du visage (−1 à 1, 0 = moyenne).
pub const FACE_SLIDERS: [&str; 13] = [
    "front",
    "sourcils",
    "yeux_ecart",
    "yeux_taille",
    "nez_longueur",
    "nez_largeur",
    "pommettes",
    "joues",
    "levres",
    "bouche_largeur",
    "machoire",
    "menton",
    "oreilles",
];

/// Visages types mélangeables (`face.blend`) et leurs valeurs, dans l'ordre de
/// [`FACE_SLIDERS`].
pub const FACE_PRESETS: [(&str, [f32; 13]); 6] = [
    (
        "doux",
        [
            0.0, -0.2, 0.1, 0.3, -0.2, -0.1, 0.1, 0.4, 0.3, 0.0, -0.5, -0.3, 0.0,
        ],
    ),
    (
        "anguleux",
        [
            0.2, 0.3, 0.0, -0.2, 0.3, 0.0, 0.7, -0.5, -0.2, 0.1, 0.6, 0.5, 0.1,
        ],
    ),
    (
        "rond",
        [
            -0.2, 0.0, 0.2, 0.2, -0.3, 0.3, 0.0, 0.8, 0.2, 0.2, -0.3, -0.4, 0.0,
        ],
    ),
    (
        "long",
        [
            0.5, 0.1, -0.2, -0.1, 0.6, -0.2, 0.2, -0.4, -0.1, -0.2, 0.0, 0.6, 0.2,
        ],
    ),
    (
        "fin",
        [
            0.1, 0.0, 0.0, 0.2, 0.0, -0.6, 0.4, -0.3, -0.3, -0.3, -0.4, 0.1, -0.2,
        ],
    ),
    (
        "marque",
        [
            0.3, 0.6, -0.1, -0.3, 0.4, 0.5, 0.5, 0.0, 0.4, 0.3, 0.7, 0.3, 0.3,
        ],
    ),
];

/// Origines des traits du visage (`face.origines`).
pub const ORIGINS: [&str; 3] = ["africain", "asiatique", "europeen"];

/// Coiffures.
pub const HAIR_STYLES: [&str; 10] = [
    "chauve", "rase", "court", "mi_long", "long", "boucle", "afro", "chignon", "queue", "herisse",
];

/// Pilosité du visage.
pub const BEARD_STYLES: [&str; 5] = ["aucune", "courte", "longue", "moustache", "bouc"];

/// Emplacements de tenue (pièces du catalogue de la phase 32).
pub const OUTFIT_SLOTS: [&str; 5] = ["haut", "bas", "chaussures", "chapeau", "cape"];

const SKIN_TONES: [&str; 10] = [
    "#f7dccb", "#efc8ae", "#e0b08f", "#d09a74", "#bb8158", "#a06a45", "#855434", "#6a4029",
    "#4f2e1d", "#3a2115",
];
/// Clarté moyenne (0 à 255) sous laquelle une peau est foncée.
const DARK_SKIN: f32 = 125.0;
const HAIR_COLORS: [(&str, &str); 9] = [
    ("noir", "#17110d"),
    ("brun", "#3d2617"),
    ("chatain", "#6b4529"),
    ("blond", "#c9a35f"),
    ("platine", "#e6d8b0"),
    ("roux", "#a4552f"),
    ("gris", "#8f8c88"),
    ("blanc", "#e4e1dc"),
    ("bleu", "#3a55a8"),
];
const EYE_COLORS: [(&str, &str); 7] = [
    ("marron", "#4a2f1c"),
    ("noisette", "#7a5a2e"),
    ("vert", "#4b7a3c"),
    ("bleu", "#4a7db5"),
    ("gris", "#7f8b94"),
    ("noir", "#231a14"),
    ("ambre", "#a8742a"),
];
const NAMES_F: [&str; 16] = [
    "Alice", "Inès", "Léa", "Maya", "Nora", "Jade", "Zoé", "Rose", "Lina", "Clara", "Iris",
    "Margaux", "Salomé", "Elsa", "Anaïs", "Louise",
];
const NAMES_M: [&str; 16] = [
    "Hugo", "Malik", "Léon", "Arthur", "Nathan", "Yanis", "Théo", "Paul", "Adam", "Victor", "Sami",
    "Bastien", "Émile", "Gabin", "Oscar", "Rayan",
];

fn version() -> u32 {
    FIGURE_VERSION
}
fn half() -> f32 {
    0.5
}
fn oily() -> f32 {
    0.4
}
#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_oily(v: &f32) -> bool {
    *v == oily()
}
#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_dry(v: &f32) -> bool {
    *v == 0.0
}
fn default_age() -> u32 {
    30
}

/// Visage : curseurs + mélange de visages types.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Face {
    /// Curseurs (voir [`FACE_SLIDERS`]), ajoutés au mélange.
    #[serde(default)]
    pub sliders: BTreeMap<String, f32>,
    /// Poids des visages types (voir [`FACE_PRESETS`]), normalisés à l'usage.
    #[serde(default)]
    pub blend: BTreeMap<String, f32>,
    /// Origines des traits ([`ORIGINS`], 0 à 1) ; vide : tirées de la graine et de la teinte.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub origines: BTreeMap<String, f32>,
}

/// Maquillage.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Makeup {
    /// Rouge à lèvres « #rrggbb ».
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub levres: Option<String>,
    /// Fard à paupières « #rrggbb ».
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paupieres: Option<String>,
    /// Trait d'eye-liner (0 à 1).
    #[serde(default)]
    pub eyeliner: f32,
    /// Blush (0 à 1).
    #[serde(default)]
    pub blush: f32,
}

/// Peau.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Skin {
    /// Teinte « #rrggbb ».
    pub teinte: String,
    /// Film gras qui fait briller (0 à 1).
    #[serde(default = "oily", skip_serializing_if = "is_oily")]
    pub gras: f32,
    /// Sueur (0 à 1).
    #[serde(default, skip_serializing_if = "is_dry")]
    pub sueur: f32,
    /// Pores (0 à 1).
    #[serde(default = "half")]
    pub pores: f32,
    /// Rides (0 à 1).
    #[serde(default)]
    pub rides: f32,
    /// Taches de rousseur (0 à 1).
    #[serde(default)]
    pub rousseur: f32,
    /// Rougeurs (0 à 1).
    #[serde(default)]
    pub rougeurs: f32,
    /// Nombre de cicatrices (0 à 3).
    #[serde(default)]
    pub cicatrices: u8,
    /// Maquillage.
    #[serde(default)]
    pub maquillage: Makeup,
}

/// Cheveux (simulés par mèches, voir [`Figure::hair_strands`]).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hair {
    /// Coiffure (voir [`HAIR_STYLES`]).
    pub style: String,
    /// Couleur « #rrggbb ».
    pub couleur: String,
    /// Longueur des mèches en mètres (0 à 1).
    #[serde(default)]
    pub longueur: f32,
    /// Boucles (0 = raides, 1 = très frisés).
    #[serde(default)]
    pub boucles: f32,
    /// Densité (0 à 1).
    #[serde(default = "half")]
    pub densite: f32,
    /// Pilosité du visage (voir [`BEARD_STYLES`]).
    #[serde(default = "no_beard")]
    pub barbe: String,
}

/// Partie du corps que ce mot désigne : les adjectifs voisins s'y rapportent.
fn subject_of(w: &str) -> Option<&'static str> {
    const SUBJECTS: [&str; 13] = [
        "cheveux",
        "yeux",
        "barbe",
        "peau",
        "visage",
        "nez",
        "levres",
        "bouche",
        "machoire",
        "pommettes",
        "teint",
        "regard",
        "tete",
    ];
    if w == "chevelure" {
        return Some("cheveux");
    }
    SUBJECTS.into_iter().find(|s| *s == w)
}

/// Mot qui désigne une personne.
fn is_person(w: &str) -> bool {
    matches!(
        w,
        "homme"
            | "femme"
            | "garcon"
            | "fille"
            | "monsieur"
            | "madame"
            | "dame"
            | "enfant"
            | "ado"
            | "adolescent"
            | "adulte"
            | "personne"
    )
}

fn no_beard() -> String {
    "aucune".to_owned()
}

/// Yeux.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Eyes {
    /// Iris « #rrggbb ».
    pub iris: String,
    /// Iris de l'œil gauche s'il diffère (hétérochromie).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub iris_gauche: Option<String>,
    /// Dilatation de la pupille (0 à 1).
    #[serde(default = "half")]
    pub pupille: f32,
    /// Humidité, reflet de la cornée (0 à 1).
    #[serde(default = "half")]
    pub humidite: f32,
}

/// Dents.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Teeth {
    /// Blancheur (0 = jaunies, 1 = très blanches).
    #[serde(default = "half")]
    pub blancheur: f32,
    /// Alignement (0 = de travers, 1 = parfaites).
    #[serde(default = "half")]
    pub alignement: f32,
}

/// Personnage réaliste (composant ECS « Figure », contenu d'un `.sefigure`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Figure {
    /// Version du format.
    #[serde(default = "version")]
    pub version: u32,
    /// Nom affiché.
    #[serde(default)]
    pub name: String,
    /// Graine des détails tirés (mèches, pores).
    #[serde(default)]
    pub seed: u64,
    /// Âge en années (1 à 120).
    #[serde(default = "default_age")]
    pub age: u32,
    /// Traits féminins (0 = masculin, 1 = féminin).
    #[serde(default = "half")]
    pub feminite: f32,
    /// Curseurs du corps (voir [`BODY_SLIDERS`]).
    #[serde(default)]
    pub body: BTreeMap<String, f32>,
    /// Visage.
    #[serde(default)]
    pub face: Face,
    /// Peau.
    pub skin: Skin,
    /// Cheveux.
    pub hair: Hair,
    /// Yeux.
    pub eyes: Eyes,
    /// Dents.
    #[serde(default = "default_teeth")]
    pub teeth: Teeth,
    /// Tenue : pièce du catalogue par emplacement (voir [`OUTFIT_SLOTS`]).
    #[serde(default)]
    pub outfit: BTreeMap<String, String>,
    /// Couleur de chaque pièce de tenue « #rrggbb ».
    #[serde(default)]
    pub outfit_colors: BTreeMap<String, String>,
}

fn default_teeth() -> Teeth {
    Teeth {
        blancheur: 0.5,
        alignement: 0.5,
    }
}

/// Un niveau de détail, calculé automatiquement par [`Figure::lods`].
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FigureLod {
    /// Niveau (0 = le plus détaillé).
    pub level: u8,
    /// Distance caméra (m) à partir de laquelle ce niveau sert.
    pub distance: f32,
    /// Budget de triangles du corps et du visage.
    pub triangles: u32,
    /// Mèches de cheveux simulées (0 au-delà : cartes ou texture).
    pub hair_strands: u32,
    /// Points par mèche.
    pub strand_points: u32,
    /// Cheveux en cartes (plans texturés) plutôt qu'en mèches.
    pub hair_cards: bool,
    /// Côté de la carte de détail de la peau (pixels, 0 = aucune).
    pub skin_map: u32,
    /// Yeux : « refraction » (cornée + iris en relief), « simple » ou « texture ».
    pub eyes: &'static str,
    /// Dents dessinées.
    pub teeth: bool,
}

/// Une mèche : polyligne en mètres dans le repère de la tête (centre du crâne à l'origine,
/// Y vers le haut, visage vers −Z).
#[derive(Debug, Clone, PartialEq)]
pub struct HairStrand {
    /// Points, de la racine à la pointe.
    pub points: Vec<[f32; 3]>,
}

/// Ce que [`Figure::from_description`] a compris du texte.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct DescriptionReport {
    /// Mots compris, avec leur effet.
    pub understood: Vec<String>,
    /// Mots ignorés (ni compris ni mots outils).
    pub ignored: Vec<String>,
}

fn slider_vec(map: &BTreeMap<String, f32>, names: &[&str]) -> Vec<f32> {
    names
        .iter()
        .map(|n| map.get(*n).copied().unwrap_or(0.0))
        .collect()
}

fn fnv(text: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in text.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

fn round2(v: f32) -> f32 {
    (v * 100.0).round() / 100.0
}

fn hash2(seed: u64, x: i64, y: i64) -> f32 {
    let mut h = seed ^ (x as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    h ^= (y as u64).wrapping_mul(0xc2b2_ae3d_27d4_eb4f);
    h = (h ^ (h >> 31)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    h ^= h >> 29;
    (h >> 40) as f32 / (1u64 << 24) as f32
}

fn color_of(list: &[(&str, &str)], name: &str) -> Option<String> {
    list.iter()
        .find(|(n, _)| *n == name)
        .map(|(_, c)| (*c).to_owned())
}

fn shade(hex: &str, rng: &mut Rng, amount: f32) -> String {
    let Ok(c) = parse_hex(hex) else {
        return hex.to_owned();
    };
    let k = 1.0 + rng.range(-amount, amount);
    let to = |f: f32| ((f * k).clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{:02x}{:02x}{:02x}", to(c[0]), to(c[1]), to(c[2]))
}

impl Figure {
    /// Lit un `.sefigure`.
    ///
    /// # Errors
    /// [`CharacterError::File`] si le fichier est absent ou son JSON invalide.
    pub fn from_file(path: &Path) -> Result<Self, CharacterError> {
        let shown = path.display().to_string();
        let text = std::fs::read_to_string(path).map_err(|e| CharacterError::File {
            path: shown.clone(),
            message: format!("lecture impossible : {e}"),
        })?;
        serde_json::from_str(&text).map_err(|e| CharacterError::File {
            path: shown,
            message: format!("JSON invalide : {e}"),
        })
    }

    /// JSON indenté (contenu d'un `.sefigure`).
    #[must_use]
    pub fn to_pretty_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    /// Empreinte de l'apparence (tout sauf le nom) : deux Figures d'empreintes différentes
    /// ne se ressemblent pas exactement.
    #[must_use]
    pub fn fingerprint(&self) -> u64 {
        let mut copy = self.clone();
        copy.name.clear();
        fnv(&serde_json::to_string(&copy).unwrap_or_default())
    }

    /// Figure tirée au hasard (déterministe pour une graine).
    #[must_use]
    pub fn random(catalog: &Catalog, seed: u64) -> Self {
        Self::random_with(catalog, seed, None, None)
    }

    fn random_with(catalog: &Catalog, seed: u64, feminite: Option<f32>, age: Option<u32>) -> Self {
        let mut rng = Rng::new(seed ^ 0x5eed_f16e);
        let feminite = feminite.unwrap_or_else(|| {
            if rng.unit() < 0.5 {
                rng.range(0.0, 0.2)
            } else {
                rng.range(0.8, 1.0)
            }
        });
        let age = age.unwrap_or_else(|| (16.0 + rng.unit().powf(1.4) * 66.0) as u32);
        let fem = feminite >= 0.5;
        let mut body = BTreeMap::new();
        for name in BODY_SLIDERS {
            body.insert(name.to_owned(), round2(rng.range(-0.6, 0.6)));
        }
        let shift = |body: &mut BTreeMap<String, f32>, k: &str, d: f32| {
            if let Some(v) = body.get_mut(k) {
                *v = round2((*v + d).clamp(-1.0, 1.0));
            }
        };
        let s = feminite * 2.0 - 1.0;
        shift(&mut body, "hanches", 0.3 * s);
        shift(&mut body, "poitrine", 0.3 * s);
        shift(&mut body, "epaules", -0.3 * s);
        shift(&mut body, "taille_fine", 0.3 * s);
        let mut sliders = BTreeMap::new();
        for name in FACE_SLIDERS {
            sliders.insert(name.to_owned(), round2(rng.range(-0.4, 0.4)));
        }
        let mut blend = BTreeMap::new();
        for _ in 0..2 {
            if let Some((name, _)) = rng.pick(&FACE_PRESETS) {
                blend.insert((*name).to_owned(), round2(rng.range(0.2, 1.0)));
            }
        }
        let tone = (*rng.pick(&SKIN_TONES).unwrap_or(&"#d09a74")).to_owned();
        let old = age.saturating_sub(25) as f32 / 60.0;
        let skin = Skin {
            teinte: shade(&tone, &mut rng, 0.04),
            gras: oily(),
            sueur: 0.0,
            pores: round2(rng.range(0.2, 0.8)),
            rides: round2((old + rng.range(-0.1, 0.1)).clamp(0.0, 1.0)),
            rousseur: if rng.unit() < 0.15 {
                round2(rng.range(0.3, 0.9))
            } else {
                0.0
            },
            rougeurs: round2(rng.range(0.0, 0.4)),
            cicatrices: if rng.unit() < 0.1 { 1 } else { 0 },
            maquillage: if fem && rng.unit() < 0.5 {
                Makeup {
                    levres: Some(shade("#a83a4a", &mut rng, 0.25)),
                    paupieres: rng.unit().lt(&0.5).then(|| shade("#6a5a7a", &mut rng, 0.3)),
                    eyeliner: round2(rng.range(0.0, 0.8)),
                    blush: round2(rng.range(0.0, 0.5)),
                }
            } else {
                Makeup::default()
            },
        };
        let style = if fem {
            *rng.pick(&[
                "long", "mi_long", "chignon", "queue", "boucle", "court", "afro",
            ])
            .unwrap_or(&"long")
        } else {
            *rng.pick(&[
                "court", "court", "rase", "mi_long", "boucle", "herisse", "chauve",
            ])
            .unwrap_or(&"court")
        };
        let hair_name = if age > 60 && rng.unit() < 0.7 {
            *rng.pick(&["gris", "blanc"]).unwrap_or(&"gris")
        } else {
            *rng.pick(&[
                "noir", "brun", "brun", "chatain", "blond", "roux", "platine",
            ])
            .unwrap_or(&"brun")
        };
        let mut hair = Hair {
            style: style.to_owned(),
            couleur: shade(
                &color_of(&HAIR_COLORS, hair_name).unwrap_or_default(),
                &mut rng,
                0.1,
            ),
            longueur: 0.0,
            boucles: round2(rng.range(0.0, 0.3)),
            densite: round2((rng.range(0.5, 1.0) - old * 0.3).clamp(0.1, 1.0)),
            barbe: if fem {
                no_beard()
            } else {
                (*rng.pick(&BEARD_STYLES).unwrap_or(&"aucune")).to_owned()
            },
        };
        hair.longueur = round2(default_length(&hair.style, &mut rng));
        if hair.style == "boucle" || hair.style == "afro" {
            hair.boucles = round2(rng.range(0.6, 1.0));
        }
        let eye_name = rng.pick(&EYE_COLORS).map_or("marron", |(n, _)| *n);
        let eyes = Eyes {
            iris: shade(
                &color_of(&EYE_COLORS, eye_name).unwrap_or_default(),
                &mut rng,
                0.1,
            ),
            iris_gauche: None,
            pupille: round2(rng.range(0.3, 0.7)),
            humidite: round2(rng.range(0.4, 0.9)),
        };
        let teeth = Teeth {
            blancheur: round2((rng.range(0.5, 1.0) - old * 0.4).clamp(0.0, 1.0)),
            alignement: round2(rng.range(0.3, 1.0)),
        };
        let mut outfit = BTreeMap::new();
        let mut outfit_colors = BTreeMap::new();
        for slot in OUTFIT_SLOTS {
            let chance = match slot {
                "haut" | "bas" | "chaussures" => 1.0,
                "chapeau" => 0.3,
                _ => 0.1,
            };
            let ids: Vec<&str> = catalog.parts_in(slot).map(|p| p.id.as_str()).collect();
            if rng.unit() < chance
                && let Some(id) = rng.pick(&ids)
            {
                outfit.insert(slot.to_owned(), (*id).to_owned());
                outfit_colors.insert(slot.to_owned(), cloth_color(&mut rng));
            }
        }
        let names: &[&str] = if fem { &NAMES_F } else { &NAMES_M };
        Self {
            version: FIGURE_VERSION,
            name: (*rng.pick(names).unwrap_or(&"Sans nom")).to_owned(),
            seed,
            age,
            feminite: round2(feminite),
            body,
            face: Face {
                sliders,
                blend,
                origines: BTreeMap::new(),
            },
            skin,
            hair,
            eyes,
            teeth,
            outfit,
            outfit_colors,
        }
    }

    /// Crée une Figure depuis une description en français. Ce que le texte précise (genre,
    /// âge, corpulence, taille, cheveux, barbe, yeux, peau, visage, maquillage, tenue, nom)
    /// est appliqué ; le reste est tiré depuis `seed` et le texte.
    #[must_use]
    pub fn from_description(text: &str, seed: u64, catalog: &Catalog) -> (Self, DescriptionReport) {
        let words = tokenize(text);
        let mut report = DescriptionReport::default();
        // Premier passage : genre, âge et nom, dont dépend le tirage du reste.
        let mut feminite = None;
        let mut age = None;
        let mut name = None;
        for (i, w) in words.iter().enumerate() {
            let next = words.get(i + 1).map(String::as_str);
            let b = base(w);
            match b.as_str() {
                "homme" | "garcon" | "monsieur" | "papi" | "grand-pere" | "pere" => {
                    feminite = Some(0.05);
                }
                "femme" | "fille" | "madame" | "dame" | "mamie" | "mere" => feminite = Some(0.95),
                _ => {}
            }
            match b.as_str() {
                "enfant" => age = Some(10),
                "ado" | "adolescent" => age = Some(15),
                "jeune" => age = age.or(Some(22)),
                "adulte" => age = age.or(Some(35)),
                "vieux" | "vieil" | "age" | "ancien" | "papi" | "mamie" => age = Some(72),
                "trentaine" => age = Some(34),
                "quarantaine" => age = Some(44),
                "cinquantaine" => age = Some(54),
                "soixantaine" => age = Some(64),
                "nomme" | "appelle" | "prenom" => {
                    name = words.get(i + 1).map(|n| capitalize(n));
                }
                _ => {}
            }
            if let (Ok(n), Some("an" | "ans")) = (w.parse::<u32>(), next) {
                age = Some(n.clamp(1, 120));
            }
        }
        let seed = seed ^ fnv(text);
        let mut fig = Self::random_with(catalog, seed, feminite, age);
        if let Some(n) = name {
            fig.name = n;
        }
        let mut rng = Rng::new(seed ^ 0xde5c);
        let drawn_tone = fig.skin.teinte.clone();
        let drawn_colors = (fig.hair.couleur.clone(), fig.eyes.iris.clone());
        let mut red = false;
        let mut ctx: &'static str = "";
        let mut i = 0;
        while i < words.len() {
            let w = words[i].as_str();
            if w == "," {
                ctx = "";
                i += 1;
                continue;
            }
            let b = base(w);
            let next = words.get(i + 1).map(|n| base(n)).unwrap_or_default();
            if w == "sans"
                && let Some(effect) = fig.go_without(&next)
            {
                report.understood.push(effect);
                i += 2;
                continue;
            }
            // « longs cheveux », « grands yeux » : l'adjectif se rapporte au nom qui le suit.
            if ctx.is_empty()
                && matches!(
                    b.as_str(),
                    "long" | "court" | "grand" | "petit" | "gros" | "fin"
                )
                && let Some(subject) = subject_of(&next)
            {
                ctx = subject;
            }
            // « femme noire », « homme blanc » : la couleur dite d'une personne est celle de sa peau.
            let person = i > 0 && is_person(&base(&words[i - 1]));
            if person && matches!(b.as_str(), "noir" | "blanc") {
                let mut skin = "peau";
                let word = if b == "blanc" { "clair" } else { "noir" };
                if let Some(effect) = fig.apply_word(word, &next, &mut skin, &mut rng, catalog) {
                    report.understood.push(format!("{w} : {effect}"));
                }
                i += 1;
                continue;
            }
            red |= matches!(b.as_str(), "roux" | "rousseur");
            if let Some(effect) = fig.apply_word(&b, &next, &mut ctx, &mut rng, catalog) {
                report.understood.push(format!("{w} : {effect}"));
            } else if !is_stopword(&b) && w.parse::<u32>().is_err() {
                report.ignored.push(w.to_owned());
            }
            i += 1;
        }
        // Cheveux roux et taches de rousseur vont avec une peau claire, sauf si la phrase dit la peau.
        if red && fig.skin.teinte == drawn_tone {
            fig.skin.teinte = shade(SKIN_TONES[rng_index(&mut rng, 0, 2)], &mut rng, 0.03);
        }
        // Une peau foncée ou des traits d'Asie vont avec des cheveux et des yeux sombres, sauf si la
        // phrase les dit autrement. Passé soixante ans, les cheveux gris du tirage restent.
        let dark = tone_luma(&fig.skin.teinte) < DARK_SKIN;
        if dark || fig.face.origines.contains_key("asiatique") {
            if fig.hair.couleur == drawn_colors.0 && fig.age <= 60 {
                fig.hair.couleur = shade(HAIR_COLORS[rng_index(&mut rng, 0, 2)].1, &mut rng, 0.08);
            }
            if fig.eyes.iris == drawn_colors.1 {
                let (_, brown) = EYE_COLORS[[0, 5][rng_index(&mut rng, 0, 2)]];
                fig.eyes.iris = shade(brown, &mut rng, 0.08);
            }
        }
        (fig, report)
    }

    /// « sans chapeau », « sans barbe » : retire ce que le tirage avait pu mettre.
    fn go_without(&mut self, w: &str) -> Option<String> {
        match w {
            "chapeau" | "bonnet" | "casquette" => {
                self.outfit.remove("chapeau");
                self.outfit_colors.remove("chapeau");
            }
            "cape" => {
                self.outfit.remove("cape");
                self.outfit_colors.remove("cape");
            }
            "barbe" | "moustache" | "bouc" => self.hair.barbe = no_beard(),
            "maquillage" => self.skin.maquillage = Makeup::default(),
            "cheveu" | "cheveux" => self.hair.style = "chauve".to_owned(),
            _ => return None,
        }
        Some(format!("sans {w}"))
    }

    #[allow(clippy::too_many_lines)]
    fn apply_word(
        &mut self,
        w: &str,
        next: &str,
        ctx: &mut &'static str,
        rng: &mut Rng,
        catalog: &Catalog,
    ) -> Option<String> {
        let set = |fig: &mut Self, k: &str, v: f32| {
            fig.body.insert(k.to_owned(), v);
        };
        let face = |fig: &mut Self, k: &str, v: f32| {
            fig.face.sliders.insert(k.to_owned(), v);
        };
        // Sujets : les adjectifs suivants s'y rapportent.
        if let Some(subject) = subject_of(w) {
            *ctx = subject;
            return Some(format!("sujet {subject}"));
        }
        let out = match w {
            "homme" | "garcon" | "monsieur" | "pere" => "traits masculins".to_owned(),
            "femme" | "fille" | "madame" | "dame" | "mere" => "traits féminins".to_owned(),
            "papi" | "mamie" | "enfant" | "ado" | "adolescent" | "jeune" | "adulte" | "vieux"
            | "vieil" | "ancien" | "trentaine" | "quarantaine" | "cinquantaine" | "soixantaine"
            | "an" | "ans" => {
                format!("âge {}", self.age)
            }
            "age" if *ctx != "tete" => format!("âge {}", self.age),
            "nomme" | "appelle" | "prenom" => format!("nom {}", self.name),
            "grand" if ctx.is_empty() || *ctx == "tete" => {
                set(self, "taille", 0.75);
                "grande taille".to_owned()
            }
            "petit" if ctx.is_empty() => {
                set(self, "taille", -0.75);
                "petite taille".to_owned()
            }
            "mince" | "maigre" | "svelte" | "elance" if !matches!(*ctx, "levres" | "bouche") => {
                set(self, "poids", -0.75);
                set(self, "ventre", -0.6);
                "corps mince".to_owned()
            }
            "gros" | "corpulent" | "enrobe" | "rond" | "ronde" if *ctx != "visage" => {
                set(self, "poids", 0.8);
                set(self, "ventre", 0.75);
                "corps fort".to_owned()
            }
            "costaud" | "muscle" | "athletique" | "baraque" | "sportif" => {
                set(self, "muscles", 0.85);
                set(self, "epaules", 0.6);
                set(self, "ventre", -0.4);
                "corps musclé".to_owned()
            }
            "trapu" => {
                set(self, "taille", -0.5);
                set(self, "epaules", 0.6);
                "corps trapu".to_owned()
            }
            "chauve" => {
                self.hair.style = "chauve".to_owned();
                self.hair.longueur = 0.0;
                "chauve".to_owned()
            }
            "rase" if *ctx != "barbe" => {
                self.hair.style = "rase".to_owned();
                self.hair.longueur = 0.005;
                "crâne rasé".to_owned()
            }
            "court" | "long" | "mi-long" | "boucle" | "frise" | "afro" | "chignon" | "queue"
            | "herisse" | "crete" | "ondule"
                if *ctx == "cheveux" || ctx.is_empty() || matches!(w, "chignon" | "afro") =>
            {
                if ctx.is_empty() && matches!(w, "court" | "long") {
                    return None;
                }
                let style = match w {
                    "frise" | "ondule" => "boucle",
                    "crete" => "herisse",
                    "mi-long" => "mi_long",
                    other => other,
                };
                self.hair.style = style.to_owned();
                self.hair.longueur = round2(default_length(style, rng));
                if matches!(style, "boucle" | "afro") {
                    self.hair.boucles = round2(rng.range(0.65, 1.0));
                } else if w != "ondule" {
                    self.hair.boucles = round2(rng.range(0.0, 0.2));
                } else {
                    self.hair.boucles = 0.4;
                }
                format!("coiffure {style}")
            }
            "court" | "long" if *ctx == "barbe" => {
                self.hair.barbe = if w == "court" { "courte" } else { "longue" }.to_owned();
                format!("barbe {}", self.hair.barbe)
            }
            "barbe" | "barbu" => {
                *ctx = "barbe";
                if self.hair.barbe == "aucune" || self.hair.barbe == "moustache" {
                    self.hair.barbe = "courte".to_owned();
                }
                "barbe".to_owned()
            }
            "moustache" | "bouc" => {
                self.hair.barbe = w.to_owned();
                w.to_owned()
            }
            "imberbe" => {
                self.hair.barbe = no_beard();
                "sans barbe".to_owned()
            }
            "rousseur" => {
                self.skin.rousseur = round2(rng.range(0.6, 1.0));
                "taches de rousseur".to_owned()
            }
            "ride" | "rides" => {
                self.skin.rides = self.skin.rides.max(0.7);
                "rides marquées".to_owned()
            }
            "cicatrice" | "balafre" => {
                self.skin.cicatrices = self.skin.cicatrices.max(1);
                "cicatrice".to_owned()
            }
            "maquille" | "maquillage" | "rouge" if w != "rouge" || next == "a" => {
                self.skin.maquillage.levres = Some(shade("#a3283c", rng, 0.2));
                self.skin.maquillage.eyeliner = 0.6;
                self.skin.maquillage.blush = 0.3;
                "maquillage".to_owned()
            }
            "pale" | "clair" | "claire" if matches!(*ctx, "peau" | "teint" | "") => {
                self.skin.teinte = shade(SKIN_TONES[rng_index(rng, 0, 2)], rng, 0.03);
                "peau claire".to_owned()
            }
            "mat" | "bronze" | "halle" | "metisse" => {
                self.skin.teinte = shade(SKIN_TONES[rng_index(rng, 3, 6)], rng, 0.03);
                "peau mate".to_owned()
            }
            "fonce" | "ebene" => {
                self.skin.teinte = shade(SKIN_TONES[rng_index(rng, 7, 10)], rng, 0.03);
                "peau foncée".to_owned()
            }
            "noir" if matches!(*ctx, "peau" | "teint") => {
                self.skin.teinte = shade(SKIN_TONES[rng_index(rng, 8, 10)], rng, 0.03);
                "peau noire".to_owned()
            }
            "africain" | "asiatique" | "europeen" => {
                self.face.origines = BTreeMap::from([(w.to_owned(), 1.0)]);
                format!("traits {w}s")
            }
            "sueur" | "transpirant" | "sueurs" => {
                self.skin.sueur = 0.8;
                "sueur".to_owned()
            }
            "luisant" | "gras" | "brillant" if matches!(*ctx, "peau" | "teint" | "visage") => {
                self.skin.gras = 0.85;
                "peau grasse".to_owned()
            }
            "heterochrome" | "heterochromie" => {
                let other = EYE_COLORS[rng_index(rng, 0, EYE_COLORS.len())].1;
                self.eyes.iris_gauche = Some(other.to_owned());
                "yeux vairons".to_owned()
            }
            "anguleux" | "doux" | "fin" | "carre" | "allonge"
                if matches!(*ctx, "visage" | "machoire" | "") =>
            {
                let preset = match w {
                    "carre" => "marque",
                    "allonge" => "long",
                    other => other,
                };
                if *ctx == "machoire" || w == "carre" {
                    face(self, "machoire", 0.85);
                }
                self.face.blend.clear();
                self.face.blend.insert(preset.to_owned(), 1.0);
                format!("visage {preset}")
            }
            "rond" | "ronde" if *ctx == "visage" => {
                self.face.blend.clear();
                self.face.blend.insert("rond".to_owned(), 1.0);
                "visage rond".to_owned()
            }
            "long" | "grand" | "large" | "petit" | "fin" | "busque" | "aquilin"
                if *ctx == "nez" =>
            {
                match w {
                    "long" | "grand" | "busque" | "aquilin" => face(self, "nez_longueur", 0.8),
                    "large" => face(self, "nez_largeur", 0.8),
                    _ => {
                        face(self, "nez_longueur", -0.6);
                        face(self, "nez_largeur", -0.6);
                    }
                }
                format!("nez {w}")
            }
            "pulpeux" | "epais" | "plein" | "fin" | "mince"
                if matches!(*ctx, "levres" | "bouche") =>
            {
                let v = if matches!(w, "fin" | "mince") {
                    -0.7
                } else {
                    0.8
                };
                face(self, "levres", v);
                format!("lèvres {w}")
            }
            "haut" | "saillant" if *ctx == "pommettes" => {
                face(self, "pommettes", 0.85);
                "pommettes hautes".to_owned()
            }
            "grand" | "petit" | "ecarte" | "rapproche" if *ctx == "yeux" => {
                match w {
                    "grand" => face(self, "yeux_taille", 0.8),
                    "petit" => face(self, "yeux_taille", -0.7),
                    "ecarte" => face(self, "yeux_ecart", 0.8),
                    _ => face(self, "yeux_ecart", -0.7),
                }
                format!("yeux {w}")
            }
            "dents" | "sourire" if next == "blanc" || next == "parfait" => {
                self.teeth.blancheur = 0.95;
                self.teeth.alignement = 0.95;
                "dents parfaites".to_owned()
            }
            _ => match self.apply_color(w, ctx, rng) {
                Some(effect) => effect,
                None => self.apply_outfit(w, rng, catalog)?,
            },
        };
        Some(out)
    }

    fn apply_color(&mut self, w: &str, ctx: &str, rng: &mut Rng) -> Option<String> {
        let hair = color_of(&HAIR_COLORS, w);
        let eye = color_of(&EYE_COLORS, w);
        let target = match ctx {
            "yeux" | "regard" if eye.is_some() => "yeux",
            "cheveux" | "barbe" if hair.is_some() => "cheveux",
            _ if matches!(w, "noisette" | "vert" | "ambre") => "yeux",
            _ if matches!(w, "blond" | "roux" | "chatain" | "brun" | "platine") => "cheveux",
            _ => return None,
        };
        if target == "yeux" {
            self.eyes.iris = shade(&eye?, rng, 0.08);
            Some(format!("yeux {w}"))
        } else {
            self.hair.couleur = shade(&hair?, rng, 0.08);
            if w == "roux" && self.skin.rousseur == 0.0 && rng.unit() < 0.5 {
                self.skin.rousseur = round2(rng.range(0.3, 0.7));
            }
            Some(format!("cheveux {w}"))
        }
    }

    fn apply_outfit(&mut self, w: &str, rng: &mut Rng, catalog: &Catalog) -> Option<String> {
        let id = match w {
            "t-shirt" | "tshirt" | "tee-shirt" => "haut_tshirt",
            "pull" | "sweat" => "haut_pull",
            "debardeur" => "haut_debardeur",
            "pantalon" | "jean" => "bas_pantalon",
            "short" => "bas_short",
            "jupe" | "robe" => "bas_jupe",
            "basket" | "baskets" => "chaussures_baskets",
            "botte" | "bottes" => "chaussures_bottes",
            "haut-de-forme" | "chapeau" => "chapeau_haut_de_forme",
            "casquette" => "chapeau_casquette",
            "bonnet" => "chapeau_bonnet",
            "cape" => "cape_longue",
            _ => return None,
        };
        let part = catalog.part(id)?;
        self.outfit.insert(part.slot.clone(), id.to_owned());
        self.outfit_colors
            .insert(part.slot.clone(), cloth_color(rng));
        Some(format!("tenue {id}"))
    }

    /// Valeurs effectives du visage (mélange normalisé + curseurs), dans l'ordre de
    /// [`FACE_SLIDERS`], bornées à −1..1.
    #[must_use]
    pub fn face_values(&self) -> [f32; 13] {
        let mut out = [0.0; 13];
        let total: f32 = self.face.blend.values().filter(|w| **w > 0.0).sum();
        if total > 0.0 {
            for (name, preset) in FACE_PRESETS {
                let w = self.face.blend.get(name).copied().unwrap_or(0.0).max(0.0) / total;
                for (o, p) in out.iter_mut().zip(preset) {
                    *o += w * p;
                }
            }
        }
        for (o, s) in out
            .iter_mut()
            .zip(slider_vec(&self.face.sliders, &FACE_SLIDERS))
        {
            *o = (*o + s).clamp(-1.0, 1.0);
        }
        out
    }

    fn body_value(&self, name: &str) -> f32 {
        self.body.get(name).copied().unwrap_or(0.0)
    }

    /// Vérifie la Figure : curseurs et visages types connus, bornes, couleurs, coiffure,
    /// barbe, tenue présente dans le catalogue. Les erreurs listent les valeurs possibles.
    ///
    /// # Errors
    /// [`CharacterError::Invalid`] au premier problème trouvé.
    pub fn validate(&self, catalog: &Catalog) -> Result<(), CharacterError> {
        let bad = |m: String| Err(CharacterError::Invalid(m));
        if self.version != FIGURE_VERSION {
            return bad(format!(
                "Figure version {} ; version lue : {FIGURE_VERSION}",
                self.version
            ));
        }
        if !(1..=120).contains(&self.age) {
            return bad(format!("âge {} hors de 1 à 120", self.age));
        }
        let check = |what: &str, map: &BTreeMap<String, f32>, names: &[&str], lo: f32| {
            for (k, v) in map {
                if !names.contains(&k.as_str()) {
                    return Err(CharacterError::Invalid(format!(
                        "{what} « {k} » inconnu ; possibles : {}",
                        names.join(", ")
                    )));
                }
                if !(lo..=1.0).contains(v) {
                    return Err(CharacterError::Invalid(format!(
                        "{what} « {k} » = {v} hors de {lo} à 1"
                    )));
                }
            }
            Ok(())
        };
        check("curseur du corps", &self.body, &BODY_SLIDERS, -1.0)?;
        check("curseur du visage", &self.face.sliders, &FACE_SLIDERS, -1.0)?;
        let presets: Vec<&str> = FACE_PRESETS.iter().map(|(n, _)| *n).collect();
        check("visage type", &self.face.blend, &presets, 0.0)?;
        check("origine", &self.face.origines, &ORIGINS, 0.0)?;
        let unit = [
            ("feminite", self.feminite),
            ("skin.gras", self.skin.gras),
            ("skin.sueur", self.skin.sueur),
            ("skin.pores", self.skin.pores),
            ("skin.rides", self.skin.rides),
            ("skin.rousseur", self.skin.rousseur),
            ("skin.rougeurs", self.skin.rougeurs),
            ("skin.maquillage.eyeliner", self.skin.maquillage.eyeliner),
            ("skin.maquillage.blush", self.skin.maquillage.blush),
            ("hair.longueur", self.hair.longueur),
            ("hair.boucles", self.hair.boucles),
            ("hair.densite", self.hair.densite),
            ("eyes.pupille", self.eyes.pupille),
            ("eyes.humidite", self.eyes.humidite),
            ("teeth.blancheur", self.teeth.blancheur),
            ("teeth.alignement", self.teeth.alignement),
        ];
        for (k, v) in unit {
            if !(0.0..=1.0).contains(&v) {
                return bad(format!("« {k} » = {v} hors de 0 à 1"));
            }
        }
        if self.skin.cicatrices > 3 {
            return bad(format!(
                "skin.cicatrices = {} (0 à 3)",
                self.skin.cicatrices
            ));
        }
        if !HAIR_STYLES.contains(&self.hair.style.as_str()) {
            return bad(format!(
                "coiffure « {} » inconnue ; coiffures : {}",
                self.hair.style,
                HAIR_STYLES.join(", ")
            ));
        }
        if !BEARD_STYLES.contains(&self.hair.barbe.as_str()) {
            return bad(format!(
                "barbe « {} » inconnue ; possibles : {}",
                self.hair.barbe,
                BEARD_STYLES.join(", ")
            ));
        }
        let colors = [
            Some(&self.skin.teinte),
            Some(&self.hair.couleur),
            Some(&self.eyes.iris),
            self.eyes.iris_gauche.as_ref(),
            self.skin.maquillage.levres.as_ref(),
            self.skin.maquillage.paupieres.as_ref(),
        ];
        for c in colors
            .into_iter()
            .flatten()
            .chain(self.outfit_colors.values())
        {
            parse_hex(c).map_err(CharacterError::Invalid)?;
        }
        for slot in self.outfit.keys().chain(self.outfit_colors.keys()) {
            if !OUTFIT_SLOTS.contains(&slot.as_str()) {
                return bad(format!(
                    "emplacement de tenue « {slot} » inconnu ; emplacements : {}",
                    OUTFIT_SLOTS.join(", ")
                ));
            }
        }
        self.to_character(catalog).validate(catalog)
    }

    /// Modifie la Figure par un objet JSON partiel (fusion récursive), puis la valide.
    ///
    /// # Errors
    /// [`CharacterError::Invalid`] si le résultat n'est pas une Figure valide.
    pub fn patched(&self, patch: &Value, catalog: &Catalog) -> Result<Self, CharacterError> {
        let mut value = serde_json::to_value(self)
            .map_err(|e| CharacterError::Invalid(format!("Figure : {e}")))?;
        let mut patch = patch.clone();
        self.mix_tone(&mut patch)?;
        merge(&mut value, &patch);
        let next: Self = serde_json::from_value(value)
            .map_err(|e| CharacterError::Invalid(format!("modification invalide : {e}")))?;
        next.validate(catalog)?;
        Ok(next)
    }

    /// `skin.melanine` et `skin.sang` d'une modification : remplacés par la teinte que cette
    /// mélanine et ce sang donnent à la peau.
    fn mix_tone(&self, patch: &mut Value) -> Result<(), CharacterError> {
        let Some(skin) = patch.get_mut("skin").and_then(Value::as_object_mut) else {
            return Ok(());
        };
        let mut take = |key: &str, most: f32| match skin.remove(key) {
            None => Ok(None),
            Some(v) => match v.as_f64().map(|v| v as f32) {
                Some(v) if (0.0..=most).contains(&v) => Ok(Some(v)),
                _ => Err(CharacterError::Invalid(format!(
                    "« skin.{key} » = {v} hors de 0 à {most}"
                ))),
            },
        };
        let (melanine, sang) = (take("melanine", 0.5)?, take("sang", 0.12)?);
        if melanine.is_none() && sang.is_none() {
            return Ok(());
        }
        let now = parse_hex(&self.skin.teinte).map_err(CharacterError::Invalid)?;
        let (m, b) = se_living::skin::composition(now.map(crate::srgb_to_linear));
        let tint = se_living::skin::tone(melanine.unwrap_or(m), sang.unwrap_or(b));
        skin.insert("teinte".to_owned(), Value::String(crate::to_hex(tint)));
        Ok(())
    }

    /// Blend shapes des traits de la tête : sexe, âge, origines.
    #[must_use]
    pub fn traits(&self) -> BTreeMap<String, f32> {
        // Avant seize ans, les traits du sexe s'effacent.
        let grown = ((self.age as f32 - 8.0) / 10.0).clamp(0.0, 1.0);
        let mut out = crate::character::gender(0.5 + (self.feminite - 0.5) * grown);
        out.insert(
            "age".to_owned(),
            ((self.age as f32 - 30.0) / 55.0).clamp(0.0, 0.9),
        );
        if self.face.origines.is_empty() {
            let mut rng = Rng::new(self.seed ^ 0x0719);
            out.extend(crate::character::origins(&self.skin.teinte, &mut rng));
        } else {
            let sum: f32 = self.face.origines.values().sum();
            for (name, w) in &self.face.origines {
                out.insert(name.clone(), w / sum.max(1.0));
            }
        }
        out.values_mut().for_each(|w| *w = round2(*w));
        out
    }

    /// Personnage modulaire équivalent (phase 32) pour le rendu : pièces choisies d'après la
    /// morphologie, le visage et la coiffure ; blend shapes et proportions déduits des curseurs.
    #[must_use]
    pub fn to_character(&self, catalog: &Catalog) -> Character {
        let poids = self.body_value("poids");
        let muscles = self.body_value("muscles");
        let f = self.face_values();
        let fv = |name: &str| {
            FACE_SLIDERS
                .iter()
                .position(|n| *n == name)
                .map_or(0.0, |i| f[i])
        };
        let mut parts = BTreeMap::new();
        let corps = if poids < -0.35 {
            "corps_mince"
        } else if muscles > 0.4 || poids > 0.4 {
            "corps_costaud"
        } else {
            "corps_moyen"
        };
        parts.insert("corps".to_owned(), corps.to_owned());
        let tete = if fv("machoire") > 0.3 {
            "tete_carree"
        } else if fv("joues") > 0.3 {
            "tete_ronde"
        } else {
            "tete_ovale"
        };
        parts.insert("tete".to_owned(), tete.to_owned());
        let yeux = if fv("yeux_taille") > 0.35 {
            "yeux_grands"
        } else if fv("yeux_taille") < -0.2 {
            "yeux_amande"
        } else {
            "yeux_ronds"
        };
        parts.insert("yeux".to_owned(), yeux.to_owned());
        let cheveux = match self.hair.style.as_str() {
            "chauve" | "rase" => None,
            "long" | "mi_long" | "queue" => Some("cheveux_longs"),
            "herisse" => Some("cheveux_herisses"),
            "chignon" => Some("cheveux_chignon"),
            _ => Some("cheveux_courts"),
        };
        if let Some(c) = cheveux {
            parts.insert("cheveux".to_owned(), c.to_owned());
        }
        for (slot, id) in &self.outfit {
            parts.insert(slot.clone(), id.clone());
        }
        parts.retain(|slot, id| catalog.part(id).is_some_and(|p| p.slot == *slot));
        let mut colors = BTreeMap::new();
        colors.insert("peau".to_owned(), self.skin.teinte.clone());
        colors.insert("yeux".to_owned(), self.eyes.iris.clone());
        colors.insert("cheveux".to_owned(), self.hair.couleur.clone());
        for (slot, c) in &self.outfit_colors {
            colors.insert(slot.clone(), c.clone());
        }
        let unit = |v: f32| round2(((v + 1.0) / 2.0).clamp(0.0, 1.0));
        let mut morphs = BTreeMap::new();
        morphs.insert(
            "corpulence".to_owned(),
            unit(poids + muscles * 0.5 + self.body_value("ventre") * 0.3),
        );
        morphs.insert("nez".to_owned(), unit(fv("nez_longueur")));
        morphs.insert("machoire".to_owned(), unit(fv("machoire")));
        morphs.insert("sourire".to_owned(), 0.15);
        morphs.extend(self.traits());
        let mut character = Character {
            version: CHARACTER_VERSION,
            name: self.name.clone(),
            parts,
            colors,
            morphs,
            proportions: Proportions::default(),
        };
        let available = character.available_morphs(catalog);
        character.morphs.retain(|k, _| available.contains(k));
        let (lo, hi) = PROPORTION_RANGE;
        let child = if self.age < 16 {
            (16 - self.age) as f32 * 0.02
        } else {
            0.0
        };
        character.proportions = Proportions {
            taille: round2(
                (1.0 + self.body_value("taille") * 0.12 - (self.feminite - 0.5) * 0.06 - child)
                    .clamp(lo, hi),
            ),
            largeur: round2(
                (1.0 + (self.body_value("epaules") + poids + muscles) * 0.06).clamp(lo, hi),
            ),
            tete: round2((1.0 + child * 0.8 + fv("front") * 0.03).clamp(lo, hi)),
        };
        character
    }

    /// Nombre de mèches au niveau de détail 0 (0 pour chauve ou rasé).
    #[must_use]
    pub fn base_strands(&self) -> u32 {
        let base = match self.hair.style.as_str() {
            "chauve" | "rase" => 0.0,
            "court" | "herisse" => 18_000.0,
            "boucle" | "afro" => 30_000.0,
            "mi_long" => 35_000.0,
            _ => 45_000.0,
        };
        (base * (0.4 + self.hair.densite * 0.8)) as u32
    }

    /// Niveaux de détail automatiques : 5 niveaux de 0 à ~80 m (distances à l'échelle de la
    /// taille), budgets de triangles, mèches simulées puis cartes, carte de peau, yeux, dents.
    #[must_use]
    pub fn lods(&self) -> Vec<FigureLod> {
        let scale = 1.0 + self.body_value("taille") * 0.12;
        let strands = self.base_strands();
        let points = if self.hair.longueur > 0.25 { 16 } else { 8 };
        let table: [LodRow; 5] = [
            (
                0.0,
                60_000,
                strands,
                points,
                false,
                2048,
                "refraction",
                true,
            ),
            (
                3.0,
                22_000,
                strands / 4,
                points / 2,
                false,
                1024,
                "refraction",
                true,
            ),
            (10.0, 7_000, 0, 0, true, 512, "simple", true),
            (30.0, 1_800, 0, 0, true, 128, "simple", false),
            (80.0, 300, 0, 0, true, 0, "texture", false),
        ];
        table
            .iter()
            .enumerate()
            .map(
                |(i, &(d, tris, hs, sp, cards, map, eyes, teeth))| FigureLod {
                    level: i as u8,
                    distance: round2(d * scale),
                    triangles: tris,
                    hair_strands: hs,
                    strand_points: sp,
                    hair_cards: cards && strands > 0,
                    skin_map: map,
                    eyes,
                    teeth,
                },
            )
            .collect()
    }

    /// Mèches de cheveux du niveau `lod` (vide si ce niveau n'a pas de mèches), déterministes
    /// pour la graine. Racines sur le crâne (sphère de 0,1 m, hors visage), puis chaque mèche
    /// pousse selon la normale, retombe sous la gravité et s'enroule selon `boucles`.
    #[must_use]
    pub fn hair_strands(&self, lod: usize) -> Vec<HairStrand> {
        let Some(level) = self.lods().get(lod).cloned() else {
            return Vec::new();
        };
        let count = level.hair_strands as usize;
        let n = level.strand_points.max(2) as usize;
        let mut rng = Rng::new(self.seed ^ 0x4a12);
        let mut out = Vec::with_capacity(count);
        let r = 0.1_f32;
        while out.len() < count {
            // Point uniforme sur la sphère, gardé sur le haut et l'arrière du crâne.
            let y = rng.range(-1.0, 1.0);
            let a = rng.range(0.0, std::f32::consts::TAU);
            let s = (1.0 - y * y).sqrt();
            let normal = [s * a.cos(), y, s * a.sin()];
            let face_zone = normal[2] < -0.35 && normal[1] < 0.45;
            if normal[1] < -0.15 || face_zone {
                continue;
            }
            let len = self.hair.longueur.max(0.005) * rng.range(0.85, 1.1);
            let step = len / (n - 1) as f32;
            let phase = rng.range(0.0, std::f32::consts::TAU);
            let mut p = [normal[0] * r, normal[1] * r, normal[2] * r];
            // Gravité : la direction penche vers le bas au fil de la mèche ; une coiffure
            // hérissée ou afro résiste.
            let stiff = match self.hair.style.as_str() {
                "herisse" => 0.9,
                "afro" => 0.7,
                "chignon" => 0.5,
                _ => 0.15,
            };
            let mut dir = [normal[0], normal[1] - (1.0 - stiff) * 0.9, normal[2]];
            let mut points = Vec::with_capacity(n);
            points.push(p);
            for k in 1..n {
                dir[1] -= (1.0 - stiff) * 0.5;
                let t = k as f32 * 0.9 + phase;
                let curl = self.hair.boucles * 0.8;
                dir[0] += curl * t.cos();
                dir[2] += curl * t.sin();
                let l = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2])
                    .sqrt()
                    .max(1e-6);
                dir = [dir[0] / l, dir[1] / l, dir[2] / l];
                p = [
                    p[0] + dir[0] * step,
                    p[1] + dir[1] * step,
                    p[2] + dir[2] * step,
                ];
                // Les mèches ne traversent pas le crâne.
                let d = (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt();
                if d < r {
                    let k = r / d.max(1e-6);
                    p = [p[0] * k, p[1] * k, p[2] * k];
                }
                points.push(p);
            }
            out.push(HairStrand { points });
        }
        out
    }

    /// Carte de détail de la peau du visage (RGBA 8 bits, `size`×`size`, UV : u gauche →
    /// droite, v front → menton) : R = pores (128 = plat), G = rides, B = taches de rousseur,
    /// A = masque de maquillage (lèvres et paupières). Déterministe pour la graine.
    #[must_use]
    pub fn skin_map(&self, size: u32) -> Vec<u8> {
        let size = size.clamp(4, 4096);
        let mut out = Vec::with_capacity((size * size * 4) as usize);
        let seed = self.seed;
        let make = &self.skin.maquillage;
        let lips = make.levres.is_some();
        let lids = make.paupieres.is_some() || make.eyeliner > 0.0;
        for y in 0..size {
            for x in 0..size {
                let u = x as f32 / size as f32;
                let v = y as f32 / size as f32;
                let cell = i64::from(size / 4).max(1);
                let pore = hash2(seed, i64::from(x), i64::from(y)) - 0.5;
                let coarse = hash2(seed ^ 1, i64::from(x) / cell, i64::from(y) / cell) - 0.5;
                let r = 128.0 + (pore * 0.8 + coarse * 0.2) * self.skin.pores * 160.0;
                // Rides : lignes horizontales du front, pattes d'oie au coin des yeux.
                let forehead = if v < 0.3 {
                    ((v * 70.0).sin().abs().powf(12.0)) * (1.0 - v / 0.3)
                } else {
                    0.0
                };
                let crow = {
                    let du = (u - 0.5).abs() - 0.36;
                    let dv = v - 0.4;
                    if du.abs() < 0.06 && dv.abs() < 0.06 {
                        ((dv.atan2(du) * 9.0).sin().abs().powf(8.0))
                            * (1.0 - (du * du + dv * dv).sqrt() / 0.085).max(0.0)
                    } else {
                        0.0
                    }
                };
                let g = (forehead + crow).min(1.0) * self.skin.rides * 255.0;
                // Taches de rousseur : points sur le nez et les pommettes.
                let zone = (v - 0.52).abs() < 0.12 && (u - 0.5).abs() < 0.3;
                let spot = hash2(seed ^ 2, i64::from(x) * 3 / 2, i64::from(y) * 3 / 2);
                let b = if zone && spot > 1.0 - self.skin.rousseur * 0.12 {
                    220.0
                } else {
                    0.0
                };
                let lip = lips && (v - 0.78).abs() < 0.04 && (u - 0.5).abs() < 0.12;
                let lid = lids && (v - 0.36).abs() < 0.03 && ((u - 0.5).abs() - 0.2).abs() < 0.08;
                let a = if lip || lid { 255.0 } else { 0.0 };
                out.extend([r, g, b, a].map(|c| c.clamp(0.0, 255.0) as u8));
            }
        }
        out
    }
}

/// Ligne de la table des LOD : distance, triangles, mèches, points par mèche, cartes,
/// carte de peau, yeux, dents.
type LodRow = (f32, u32, u32, u32, bool, u32, &'static str, bool);

fn rng_index(rng: &mut Rng, lo: usize, hi: usize) -> usize {
    (lo + (rng.unit() * (hi - lo) as f32) as usize).min(hi.saturating_sub(1))
}

fn default_length(style: &str, rng: &mut Rng) -> f32 {
    match style {
        "chauve" => 0.0,
        "rase" => 0.005,
        "court" | "herisse" => rng.range(0.03, 0.08),
        "boucle" | "afro" => rng.range(0.08, 0.2),
        "mi_long" => rng.range(0.15, 0.28),
        "chignon" => rng.range(0.3, 0.45),
        _ => rng.range(0.3, 0.6),
    }
}

fn cloth_color(rng: &mut Rng) -> String {
    let base = [
        "#2b3a55", "#5a2e2e", "#3e5a3a", "#d8d2c4", "#1f1f22", "#7a6a4f", "#8a3b6e", "#c47a2c",
        "#4f6f8f", "#e2e2e2",
    ];
    shade(base[rng_index(rng, 0, base.len())], rng, 0.2)
}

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

fn fold(c: char) -> char {
    match c {
        'à' | 'â' | 'ä' => 'a',
        'é' | 'è' | 'ê' | 'ë' => 'e',
        'î' | 'ï' => 'i',
        'ô' | 'ö' => 'o',
        'ù' | 'û' | 'ü' => 'u',
        'ç' => 'c',
        other => other,
    }
}

fn tokenize(text: &str) -> Vec<String> {
    let lower: String = text
        .to_lowercase()
        .chars()
        .map(fold)
        .flat_map(|c| {
            // La ponctuation devient un mot « , » qui coupe le sujet en cours.
            if matches!(c, ',' | '.' | ';' | '!' | '?') {
                vec![' ', ',', ' ']
            } else {
                vec![c]
            }
        })
        .collect();
    lower
        .split(|c: char| !(c.is_alphanumeric() || c == '-' || c == ','))
        .map(|w| w.trim_matches('-'))
        .filter(|w| !w.is_empty())
        .flat_map(|w| {
            // « l'homme », « d'un » : l'apostrophe sépare déjà ; « mi-long » reste entier.
            if w.contains('-') && !KEEP_HYPHEN.contains(&w) {
                w.split('-').map(str::to_owned).collect::<Vec<_>>()
            } else {
                vec![w.to_owned()]
            }
        })
        .collect()
}

const KEEP_HYPHEN: [&str; 6] = [
    "mi-long",
    "mi-longs",
    "t-shirt",
    "tee-shirt",
    "haut-de-forme",
    "grand-pere",
];

/// Forme de base d'un mot (pluriel, féminin) pour la recherche.
fn base(w: &str) -> String {
    let special = match w {
        "longue" | "longues" | "longs" => Some("long"),
        "rousse" | "rousses" => Some("roux"),
        "vieille" | "vieilles" => Some("vieux"),
        "blanche" | "blanches" => Some("blanc"),
        "grosse" | "grosses" => Some("gros"),
        "grasse" | "grasses" => Some("gras"),
        "courte" | "courtes" | "courts" => Some("court"),
        "epaisse" | "epaisses" => Some("epais"),
        "chatains" | "chatin" => Some("chatain"),
        "mi-longs" => Some("mi-long"),
        "bleus" | "bleue" | "bleues" => Some("bleu"),
        "yeux" | "cheveux" | "gris" | "roux" | "vieux" | "gros" | "epais" | "pulpeux"
        | "anguleux" | "doux" | "levres" | "rides" | "dents" | "ans" | "baskets" | "bottes"
        | "pommettes" => Some(w),
        _ => None,
    };
    if let Some(s) = special {
        return s.to_owned();
    }
    let mut b = w.strip_suffix('s').filter(|s| s.len() >= 3).unwrap_or(w);
    if let Some(s) = b.strip_suffix("ee") {
        return format!("{s}e");
    }
    if FEMININE_E.contains(&b) {
        b = &b[..b.len() - 1];
    }
    b.to_owned()
}

const FEMININE_E: [&str; 13] = [
    "blonde",
    "brune",
    "grande",
    "petite",
    "noire",
    "verte",
    "claire",
    "fine",
    "mate",
    "haute",
    "saillante",
    "pleine",
    "grise",
];

fn is_stopword(w: &str) -> bool {
    matches!(
        w,
        "un" | "une"
            | "le"
            | "la"
            | "les"
            | "l"
            | "de"
            | "des"
            | "du"
            | "d"
            | "et"
            | "aux"
            | "au"
            | "a"
            | "avec"
            | "en"
            | "tres"
            | "plutot"
            | "assez"
            | "qui"
            | "s"
            | "se"
            | "son"
            | "sa"
            | "ses"
            | "il"
            | "elle"
            | "est"
            | "porte"
            | "portant"
            | "peu"
            | "bien"
            | "sur"
            | "dans"
            | "par"
            | "taches"
            | "tache"
            | "of"
    )
}

fn capitalize(w: &str) -> String {
    let mut c = w.chars();
    c.next()
        .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
        .unwrap_or_default()
}

/// Clarté moyenne d'une couleur `#rrggbb` (0 à 255).
fn tone_luma(hex: &str) -> f32 {
    let part = |i: usize| {
        let digits = hex.get(i..i + 2).unwrap_or("80");
        f32::from(u8::from_str_radix(digits, 16).unwrap_or(128))
    };
    0.3 * part(1) + 0.59 * part(3) + 0.11 * part(5)
}
