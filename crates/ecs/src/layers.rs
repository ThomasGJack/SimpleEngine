//! Phase 74 — Alliage : matériaux en couches.
//!
//! Un [`crate::Material3d`] porte une pile de [`MaterialLayer`] (de bas en haut) : vernis,
//! rouille, poussière, neige, peinture écaillée, mouillé, boue, peinture. Chaque couche a
//! une couleur, une quantité et un **masque** qui dit où elle se pose (partout, sur le bas,
//! sur les faces tournées vers le ciel, par taches, sur les arêtes, sur le haut). Le
//! mélange est calculé par pixel dans `pbr.wgsl` : une couche couvre celles qui sont
//! dessous (la poussière éteint le vernis, l'écaillage révèle la base…).
//!
//! [`layered_material_from_text`] transforme « voiture rouge vernie, rouillée sur le bas,
//! couverte de poussière » en matériau de base + couches, sans IA (mots-clés FR/EN).

use serde::{Deserialize, Serialize};

use crate::material::{Material3d, named_enum};
use crate::material_text::{Parsed, material_from_text, named_color};

/// Nombre maximal de couches par matériau (limite du tampon GPU).
pub const MAX_MATERIAL_LAYERS: usize = 4;

named_enum!(
    /// Nature d'une couche : définit son aspect (rugosité, métal, vernis) et sa couleur
    /// par défaut.
    LayerKind, "couche", {
        /// Peinture opaque (couleur au choix, satinée).
        #[default]
        Paint = "paint",
        /// Vernis : couche transparente très brillante par-dessus (clear coat).
        Varnish = "varnish",
        /// Rouille : taches orangées, mates, non métalliques.
        Rust = "rust",
        /// Poussière : voile clair et mat, éteint le vernis.
        Dust = "dust",
        /// Neige : blanc, légèrement scintillant.
        Snow = "snow",
        /// Peinture écaillée : peinture qui laisse voir la base par éclats nets.
        ChippedPaint = "chipped_paint",
        /// Mouillé : couleurs assombries, surface brillante.
        Wet = "wet",
        /// Boue, saleté brune.
        Dirt = "dirt",
    }
);

named_enum!(
    /// Où une couche se pose.
    LayerMask, "masque", {
        /// Partout.
        #[default]
        Uniform = "uniform",
        /// Sur le bas de l'objet : sous la part `scale` (0 à 1) de sa hauteur.
        Bottom = "bottom",
        /// Sur les faces tournées vers le ciel (accumulation).
        Top = "top",
        /// Par taches de bruit (`scale` = taches par mètre).
        Noise = "noise",
        /// Sur les arêtes et les zones courbes (usure).
        Edges = "edges",
        /// Sur le haut de l'objet : au-dessus de la part `scale` (0 à 1) de sa hauteur.
        Above = "above",
        /// Éclaboussures : seulement les faces tournées vers le dehors, serrées près du sol puis de
        /// plus en plus rares jusqu'à `scale` mètres au-dessus de l'origine de l'objet.
        Splash = "splash",
    }
);

impl LayerKind {
    /// Couleur RGB linéaire par défaut de la couche.
    #[must_use]
    pub fn default_color(self) -> [f32; 3] {
        match self {
            Self::Paint => [0.8, 0.8, 0.8],
            Self::Varnish => [1.0, 1.0, 1.0],
            Self::Rust => [0.35, 0.12, 0.04],
            Self::Dust => [0.55, 0.5, 0.42],
            Self::Snow => [0.92, 0.94, 0.97],
            Self::ChippedPaint => [0.75, 0.75, 0.72],
            Self::Wet => [1.0, 1.0, 1.0],
            Self::Dirt => [0.18, 0.11, 0.05],
        }
    }

    /// Masque par défaut (là où la couche se pose naturellement).
    #[must_use]
    pub fn default_mask(self) -> LayerMask {
        match self {
            Self::Rust | Self::Dirt => LayerMask::Noise,
            Self::Snow => LayerMask::Top,
            Self::ChippedPaint => LayerMask::Edges,
            _ => LayerMask::Uniform,
        }
    }
}

/// Une couche du matériau.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaterialLayer {
    /// Nature de la couche.
    #[serde(default)]
    pub kind: LayerKind,
    /// Couleur RGB linéaire ; absente = couleur par défaut de la couche.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<[f32; 3]>,
    /// Quantité, 0 (rien) à 1 (couvre toute la zone du masque).
    #[serde(default = "MaterialLayer::default_amount")]
    pub amount: f32,
    /// Où la couche se pose.
    #[serde(default)]
    pub mask: LayerMask,
    /// Part de la hauteur de l'objet (`bottom`, `above`, 0 à 1), hauteur en mètres (`splash`) ou taches par mètre
    /// (`noise`, et le grain des autres masques).
    #[serde(default = "MaterialLayer::default_scale")]
    pub scale: f32,
    /// Douceur du bord du masque, 0 (net) à 1 (très fondu).
    #[serde(default = "MaterialLayer::default_softness")]
    pub softness: f32,
}

impl Default for MaterialLayer {
    fn default() -> Self {
        Self::new(LayerKind::Paint)
    }
}

impl MaterialLayer {
    fn default_amount() -> f32 {
        1.0
    }
    fn default_scale() -> f32 {
        3.0
    }
    fn default_softness() -> f32 {
        0.3
    }

    /// Couche de cette nature avec son masque par défaut.
    #[must_use]
    pub fn new(kind: LayerKind) -> Self {
        Self {
            kind,
            color: None,
            amount: Self::default_amount(),
            mask: kind.default_mask(),
            scale: Self::default_scale(),
            softness: Self::default_softness(),
        }
    }

    /// Couleur effective (choisie ou par défaut).
    #[must_use]
    pub fn effective_color(&self) -> [f32; 3] {
        self.color.unwrap_or_else(|| self.kind.default_color())
    }

    /// Vérifie les valeurs.
    ///
    /// # Errors
    /// Message qui dit quel champ est hors bornes.
    pub fn validate(&self) -> Result<(), String> {
        if !(0.0..=1.0).contains(&self.amount) {
            return Err(format!(
                "« amount » doit être entre 0 et 1 (reçu {})",
                self.amount
            ));
        }
        if !(0.0..=1.0).contains(&self.softness) {
            return Err(format!(
                "« softness » doit être entre 0 et 1 (reçu {})",
                self.softness
            ));
        }
        if !(self.scale > 0.0 && self.scale <= 1000.0) {
            return Err(format!(
                "« scale » doit être entre 0 (exclu) et 1000 (reçu {})",
                self.scale
            ));
        }
        if matches!(self.mask, LayerMask::Bottom | LayerMask::Above) && self.scale > 1.0 {
            return Err(format!(
                "« scale » est une part de la hauteur de l'objet pour le masque « {} » : entre 0 et 1 (reçu {})",
                self.mask.name(),
                self.scale
            ));
        }
        if let Some(c) = self.color
            && !c.iter().all(|v| v.is_finite() && *v >= 0.0)
        {
            return Err(format!(
                "« color » doit être positive et finie (reçu {c:?})"
            ));
        }
        Ok(())
    }
}

/// Vérifie une pile de couches (nombre et valeurs).
///
/// # Errors
/// Trop de couches, ou couche invalide (avec son indice).
pub(crate) fn validate_layers(layers: &[MaterialLayer]) -> Result<(), String> {
    if layers.len() > MAX_MATERIAL_LAYERS {
        return Err(format!(
            "{} couches, {MAX_MATERIAL_LAYERS} au plus",
            layers.len()
        ));
    }
    for (i, layer) in layers.iter().enumerate() {
        layer.validate().map_err(|e| format!("couche {i} : {e}"))?;
    }
    Ok(())
}

/// Résultat de [`layered_material_from_text`].
pub type Layered = Parsed<Material3d>;

/// Minuscules sans accents, découpé en segments (virgules, points-virgules) puis en mots.
fn segments(text: &str) -> Vec<Vec<String>> {
    let folded: String = text
        .to_lowercase()
        .chars()
        .map(|c| match c {
            'à' | 'â' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' => 'i',
            'ô' | 'ö' => 'o',
            'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            ',' | ';' | '.' | '+' => ',',
            c if c.is_alphanumeric() => c,
            _ => ' ',
        })
        .collect();
    folded
        .split(',')
        .map(|s| s.split_whitespace().map(str::to_owned).collect::<Vec<_>>())
        .filter(|s| !s.is_empty())
        .collect()
}

fn layer_kind(word: &str) -> Option<LayerKind> {
    Some(match word {
        "vernis" | "verni" | "vernie" | "vernies" | "vernit" | "laque" | "laquee" | "varnish"
        | "varnished" | "lacquer" | "lacquered" | "clearcoat" => LayerKind::Varnish,
        "rouille" | "rouillee" | "rouilles" | "rouillees" | "rust" | "rusty" | "rusted" => {
            LayerKind::Rust
        }
        "poussiere" | "poussieres" | "poussiereux" | "poussiereuse" | "dust" | "dusty" => {
            LayerKind::Dust
        }
        "neige" | "enneige" | "enneigee" | "snow" | "snowy" => LayerKind::Snow,
        "ecaille" | "ecaillee" | "ecaillees" | "ecailles" | "chipped" | "peeling" => {
            LayerKind::ChippedPaint
        }
        "mouille" | "mouillee" | "humide" | "trempe" | "trempee" | "wet" | "damp" => LayerKind::Wet,
        "boue" | "boueux" | "boueuse" | "sale" | "salie" | "crasse" | "mud" | "muddy" | "dirt"
        | "dirty" => LayerKind::Dirt,
        _ => return None,
    })
}

fn mask_word(words: &[String], i: usize) -> Option<LayerMask> {
    Some(match words[i].as_str() {
        "bas" | "bottom" | "dessous" | "pied" | "pieds" | "lower" => LayerMask::Bottom,
        "haut" | "sommet" | "upper" => LayerMask::Above,
        "dessus" | "top" | "toit" => LayerMask::Top,
        "eclaboussure" | "eclaboussures" | "eclabousse" | "eclaboussee" | "splash" | "splashed"
        | "splashes" => LayerMask::Splash,
        "bord" | "bords" | "arete" | "aretes" | "angles" | "coins" | "edges" | "edge"
        | "corners" | "usee" | "worn" => LayerMask::Edges,
        "tache" | "taches" | "endroits" | "plaques" | "patches" | "patchy" | "spots" => {
            LayerMask::Noise
        }
        "couvert" | "couverte" | "couverts" | "couvertes" | "partout" | "recouvert"
        | "recouverte" | "covered" | "everywhere" | "entierement" => LayerMask::Uniform,
        _ => return None,
    })
}

fn amount_word(word: &str) -> Option<f32> {
    Some(match word {
        "peu" | "legerement" | "leger" | "legere" | "slightly" | "light" | "bit" => 0.35,
        "moyennement" | "assez" | "somewhat" => 0.6,
        "tres" | "beaucoup" | "completement" | "totalement" | "very" | "heavily" | "fully" => 1.0,
        _ => return None,
    })
}

/// Mots qui ne disent rien (objets décrits, liaisons).
const FILLERS: &[&str] = &[
    "sur",
    "le",
    "la",
    "les",
    "de",
    "du",
    "des",
    "au",
    "aux",
    "un",
    "une",
    "et",
    "en",
    "par",
    "a",
    "on",
    "the",
    "with",
    "at",
    "of",
    "and",
    "in",
    "by",
    "its",
    "voiture",
    "car",
    "objet",
    "object",
    "vehicule",
    "vehicle",
    "camion",
    "truck",
    "porte",
    "door",
    "caisse",
    "crate",
    "baril",
    "barrel",
    "mur",
    "wall",
    "statue",
    "machine",
    "robot",
    "carrosserie",
    "body",
    "peinture",
    "paint",
    "painted",
    "peint",
    "peinte",
    "couche",
    "layer",
];

/// Matériau en couches décrit en texte libre.
///
/// Chaque segment séparé par une virgule peut ajouter une couche : sa nature (verni,
/// rouillé, poussière, neige, écaillé, mouillé, boue), son masque (« sur le bas », « sur
/// le dessus », « sur les bords », « par taches », « couvert de ») et sa quantité (« un
/// peu », « très »). Les autres mots décrivent le matériau de base (phase 23 :
/// couleurs, métal, brillant…). Exemple : « voiture rouge vernie, rouillée sur le bas,
/// couverte de poussière ».
#[must_use]
pub fn layered_material_from_text(text: &str) -> Layered {
    let mut base_words: Vec<String> = Vec::new();
    let mut layers: Vec<MaterialLayer> = Vec::new();
    let mut recognized = Vec::new();
    let mut ignored = Vec::new();
    for words in segments(text) {
        let kinds: Vec<(usize, LayerKind)> = words
            .iter()
            .enumerate()
            .filter_map(|(i, w)| layer_kind(w).map(|k| (i, k)))
            .collect();
        if kinds.is_empty() {
            base_words.extend(words);
            continue;
        }
        let mut mask = None;
        let mut amount = None;
        let mut paint_color = None;
        let mut used = vec![false; words.len()];
        for (i, _) in &kinds {
            used[*i] = true;
        }
        for i in 0..words.len() {
            if used[i] {
                continue;
            }
            if let Some(m) = mask_word(&words, i) {
                mask = Some(m);
                used[i] = true;
            } else if let Some(a) = amount_word(&words[i]) {
                amount = Some(a);
                used[i] = true;
            } else if kinds.iter().any(|(_, k)| *k == LayerKind::ChippedPaint)
                && let Some(c) = named_color(&words[i])
            {
                paint_color = Some(c);
                used[i] = true;
            }
        }
        for (i, kind) in &kinds {
            if layers.len() >= MAX_MATERIAL_LAYERS {
                ignored.push(words[*i].clone());
                continue;
            }
            let mut layer = MaterialLayer::new(*kind);
            if let Some(m) = mask {
                layer.mask = m;
            }
            match layer.mask {
                LayerMask::Bottom => layer.scale = 0.35,
                LayerMask::Above => layer.scale = 0.7,
                LayerMask::Splash => layer.scale = 0.8,
                _ => {}
            }
            if let Some(a) = amount {
                layer.amount = a;
            } else if *kind == LayerKind::Rust || *kind == LayerKind::Dust {
                layer.amount = 0.85;
            }
            if *kind == LayerKind::ChippedPaint {
                layer.color = paint_color;
                layer.amount = amount.unwrap_or(0.7);
            }
            recognized.push(words[*i].clone());
            layers.push(layer);
        }
        for (i, w) in words.into_iter().enumerate() {
            if used[i] {
                if layer_kind(&w).is_none() {
                    recognized.push(w);
                }
            } else {
                base_words.push(w);
            }
        }
    }
    let base_words: Vec<String> = base_words
        .into_iter()
        .filter(|w| !FILLERS.contains(&w.as_str()))
        .collect();
    let base = material_from_text(&base_words.join(" "));
    recognized.extend(base.recognized);
    ignored.extend(base.ignored);
    let mut value = base.value;
    value.layers = layers;
    Parsed {
        value,
        recognized,
        ignored,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn red_varnished_rusty_dusty_car() {
        let p = layered_material_from_text(
            "voiture rouge vernie, rouillée sur le bas, couverte de poussière",
        );
        let m = p.value;
        assert!(m.base_color[0] > 0.5 && m.base_color[1] < 0.2, "{m:?}");
        let kinds: Vec<LayerKind> = m.layers.iter().map(|l| l.kind).collect();
        assert_eq!(
            kinds,
            [LayerKind::Varnish, LayerKind::Rust, LayerKind::Dust]
        );
        assert_eq!(m.layers[1].mask, LayerMask::Bottom);
        assert_eq!(m.layers[2].mask, LayerMask::Uniform);
        assert!(p.ignored.is_empty(), "{:?}", p.ignored);
        m.validate().unwrap();
    }

    #[test]
    fn english_and_amounts() {
        let p = layered_material_from_text("blue metal, slightly dusty, snow on top");
        let m = p.value;
        assert_eq!(m.metallic, 1.0);
        assert_eq!(m.layers.len(), 2);
        assert!((m.layers[0].amount - 0.35).abs() < 1e-6);
        assert_eq!(m.layers[1].kind, LayerKind::Snow);
        assert_eq!(m.layers[1].mask, LayerMask::Top);
    }

    #[test]
    fn chipped_paint_takes_its_color() {
        let m = layered_material_from_text("métal, peinture verte écaillée sur les bords").value;
        assert_eq!(m.layers[0].kind, LayerKind::ChippedPaint);
        assert_eq!(m.layers[0].mask, LayerMask::Edges);
        assert!(m.layers[0].color.unwrap()[1] > 0.4);
    }

    #[test]
    fn validation_errors_are_readable() {
        let mut m = Material3d {
            layers: vec![MaterialLayer::new(LayerKind::Dust); 5],
            ..Material3d::default()
        };
        assert!(m.validate().unwrap_err().contains("4 au plus"));
        m.layers = vec![MaterialLayer {
            amount: 2.0,
            ..MaterialLayer::new(LayerKind::Dust)
        }];
        let e = m.validate().unwrap_err();
        assert!(e.contains("couche 0") && e.contains("amount"), "{e}");
    }

    #[test]
    fn mud_splashes_have_a_height_in_metres() {
        let m = layered_material_from_text("voiture rouge, éclaboussures de boue").value;
        let l = m.layers.last().unwrap();
        assert_eq!((l.kind, l.mask), (LayerKind::Dirt, LayerMask::Splash));
        assert_eq!(l.scale, 0.8);
        m.validate().unwrap();
    }

    #[test]
    fn old_scenes_still_load() {
        let m: Material3d = serde_json::from_str(r#"{"base_color":[1,0,0,1]}"#).unwrap();
        assert!(m.layers.is_empty());
        let json = serde_json::to_string(&m).unwrap();
        assert!(!json.contains("layers"));
        let l: MaterialLayer = serde_json::from_str(r#"{"kind":"snow"}"#).unwrap();
        assert_eq!(l.mask, LayerMask::Uniform);
    }
}
