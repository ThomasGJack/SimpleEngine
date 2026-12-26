//! Forêts : essences (feuillus, conifères, mixte) ou arbres décrits d'une phrase, densité,
//! clairières et lisières. Les arbres sont ceux de `se_tree`.
//!
//! S'appuie sur le placement Poisson de `se_populate::scatter` (pente, altitude, distances
//! aux exclusions), puis : les clairières sont des disques vides, et sur la lisière (bande de
//! `edge` m au bord de la forêt, des clairières et du rivage) les arbres s'éclaircissent au
//! profit des buissons.

use glam::Vec2;
use se_nav::{Footprint, Ground, ObstacleShape};
use se_populate::{Instance, Kit, PieceKind, ScatterRules, Species, scatter};
use se_tree::{Recipe, Shape};
use serde::{Deserialize, Serialize};

use crate::ProcError;
use crate::rng::ProcRng;

/// Essences d'une forêt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Essence {
    /// Feuillus (chênes, hêtres).
    Broadleaf,
    /// Conifères (sapins).
    Conifer,
    /// Mélange.
    Mixed,
}

fn d_essence() -> Essence {
    Essence::Mixed
}
fn d_density() -> f32 {
    0.7
}
fn d_clearing_radius() -> f32 {
    18.0
}
fn d_edge() -> f32 {
    12.0
}

/// Réglages d'une forêt.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ForestParams {
    /// Coin minimal `[x, z]` ; absent = tout le terrain.
    #[serde(default)]
    pub min: Option<[f32; 2]>,
    /// Coin maximal `[x, z]`.
    #[serde(default)]
    pub max: Option<[f32; 2]>,
    /// Essences.
    #[serde(default = "d_essence")]
    pub essence: Essence,
    /// Arbres voulus, en mots (« un vieux chêne en automne ») ; vide = ceux de `essence`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub trees: Vec<String>,
    /// Densité 0-1.
    #[serde(default = "d_density")]
    pub density: f32,
    /// Clairières tirées au hasard (0 à 30).
    #[serde(default)]
    pub clearings: usize,
    /// Rayon des clairières (m).
    #[serde(default = "d_clearing_radius")]
    pub clearing_radius: f32,
    /// Largeur de la lisière (m, 0 = aucune).
    #[serde(default = "d_edge")]
    pub edge: f32,
    /// Altitude minimale au-dessus de l'eau (m).
    #[serde(default = "d_shore")]
    pub shore: f32,
    /// Altitude maximale (m) ; absente = sous la neige.
    #[serde(default)]
    pub max_altitude: Option<f32>,
}

fn d_shore() -> f32 {
    2.0
}

impl Default for ForestParams {
    fn default() -> Self {
        Self {
            min: None,
            max: None,
            essence: d_essence(),
            trees: Vec::new(),
            density: d_density(),
            clearings: 0,
            clearing_radius: d_clearing_radius(),
            edge: d_edge(),
            shore: d_shore(),
            max_altitude: None,
        }
    }
}

/// Forêt générée.
#[derive(Debug, Clone, PartialEq)]
pub struct Forest {
    /// Plantes placées.
    pub plants: Vec<Instance>,
    /// Espèces utilisées.
    pub species: Vec<Species>,
    /// Clairières (centre, rayon).
    pub clearings: Vec<(Vec2, f32)>,
}

/// Arbres du kit fourni avec le moteur, remplacés par ceux de `se_tree`.
const SIMPLE: [&str; 2] = ["arbre", "sapin"];

fn phrases(essence: Essence) -> &'static [&'static str] {
    match essence {
        Essence::Broadleaf => &["un chêne", "un hêtre", "un bouleau"],
        Essence::Conifer => &["un sapin", "un épicéa", "un pin"],
        Essence::Mixed => &["un sapin", "un épicéa", "un chêne", "un bouleau"],
    }
}

/// Un arbre d'une phrase, à sa vraie taille.
fn grown(phrase: &str, rank: usize, altitude: [f32; 2]) -> Result<Species, ProcError> {
    let wrong = |e: se_tree::TreeError| ProcError::Invalid(format!("forêt, « {phrase} » : {e}"));
    let recipe = Recipe::from_phrase(phrase, None).map_err(wrong)?;
    let kind = recipe.kind().map_err(wrong)?;
    let (height, trunk) = recipe.stature().map_err(wrong)?;
    let crown = height * (kind.crown_radius[0] + kind.crown_radius[1]) * 0.5;
    let name = match rank {
        0 => kind.name.to_owned(),
        n => format!("{}_{}", kind.name, n + 1),
    };
    Ok(Species {
        name,
        model: Shape::from(recipe).model(),
        weight: 1.0,
        // En forêt, les couronnes se touchent.
        spacing: (crown * 1.4).max(2.0),
        scale: [1.0, 1.0],
        max_slope: 35.0,
        altitude,
        obstacle_radius: Some(trunk * 0.5 + 0.1),
    })
}

/// Espèces d'une forêt : les arbres demandés, puis les buissons et rochers du kit. Un kit qui a
/// ses propres arbres les garde.
///
/// # Errors
/// Phrase qui ne nomme aucun arbre connu.
pub fn forest_species(
    kit: &Kit,
    params: &ForestParams,
    altitude: [f32; 2],
) -> Result<Vec<Species>, ProcError> {
    let essence = params.essence;
    let own = |id: &str| params.trees.is_empty() && !SIMPLE.contains(&id);
    let mut out: Vec<Species> = Vec::new();
    if !(kit.pieces.iter()).any(|p| p.kind == PieceKind::Tree && own(&p.id)) {
        let asked: Vec<&str> = if params.trees.is_empty() {
            phrases(essence).to_vec()
        } else {
            params.trees.iter().map(String::as_str).collect()
        };
        for phrase in asked {
            let mut species = grown(phrase, 0, altitude)?;
            let twins = out
                .iter()
                .filter(|s| tree_kind(&s.name) == tree_kind(&species.name));
            let rank = twins.count();
            if rank > 0 {
                species = grown(phrase, rank, altitude)?;
            }
            out.push(species);
        }
    }
    for piece in &kit.pieces {
        let (weight, spacing, max_slope, obstacle) = match piece.kind {
            PieceKind::Tree if own(&piece.id) => {
                let conifer = piece.id.contains("sapin");
                let w = match (essence, conifer) {
                    (Essence::Broadleaf, true) | (Essence::Conifer, false) => 0.05,
                    (Essence::Mixed, true) => 0.8,
                    _ => 1.0,
                };
                (w, 4.0, 35.0, Some(0.35))
            }
            PieceKind::Bush => (0.6, 2.0, 40.0, None),
            PieceKind::Rock => (0.12, 3.0, 60.0, Some(0.6)),
            _ => continue,
        };
        out.push(Species {
            name: piece.id.clone(),
            model: piece.model.clone(),
            weight,
            spacing,
            scale: [0.8, 1.3],
            max_slope,
            altitude,
            obstacle_radius: obstacle,
        });
    }
    Ok(out)
}

/// Arbre de `se_tree` que désigne le nom d'une plante ; `None` pour un buisson, un rocher ou un
/// arbre du kit.
#[must_use]
pub fn tree_kind(species: &str) -> Option<&'static str> {
    let name = species.trim_end_matches(|c: char| c.is_ascii_digit());
    se_tree::tree(name.strip_suffix('_').unwrap_or(species)).map(|k| k.name)
}

fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Génère une forêt sur `ground` dans `[min, max]`, hors des `exclusions`.
///
/// `water_level` sert au rivage, `bounds` est la zone par défaut (terrain entier).
///
/// # Errors
/// Réglages hors limites, erreur du placement.
#[allow(clippy::too_many_arguments)]
pub fn generate_forest(
    p: &ForestParams,
    kit: &Kit,
    ground: &dyn Ground,
    exclusions: &[Footprint],
    bounds: (Vec2, Vec2),
    water_level: f32,
    snow_line: f32,
    seed: u64,
) -> Result<Forest, ProcError> {
    if !(0.0..=1.0).contains(&p.density) || p.clearings > 30 || p.edge < 0.0 {
        return Err(ProcError::Invalid(format!(
            "forêt : density {} (0 à 1), clearings {} (0 à 30), edge {} (≥ 0) hors limites",
            p.density, p.clearings, p.edge
        )));
    }
    let min = p.min.map_or(bounds.0, Vec2::from);
    let max = p.max.map_or(bounds.1, Vec2::from);
    let mut rng = ProcRng::new(seed);
    let alt = [
        water_level + p.shore,
        p.max_altitude.unwrap_or(snow_line - 5.0),
    ];
    let species = forest_species(kit, p, alt)?;
    // Clairières : sur la terre ferme, hors exclusions.
    let mut clearings: Vec<(Vec2, f32)> = Vec::new();
    for _ in 0..p.clearings * 50 {
        if clearings.len() >= p.clearings {
            break;
        }
        let c = min + Vec2::new(rng.f32(), rng.f32()) * (max - min);
        let h = ground.height(c.x, c.y);
        if h > alt[0] + 2.0
            && h < alt[1]
            && clearings
                .iter()
                .all(|(o, r)| o.distance(c) > r + p.clearing_radius * 1.5)
        {
            clearings.push((c, p.clearing_radius));
        }
    }
    let mut excl: Vec<Footprint> = exclusions.to_vec();
    excl.extend(clearings.iter().map(|(c, r)| Footprint {
        center: *c,
        shape: ObstacleShape::Circle { radius: *r },
        yaw: 0.0,
        vertical: None,
    }));
    let rules = ScatterRules {
        species: species.clone(),
        min: min.to_array(),
        max: max.to_array(),
        density: p.density,
        clearance: 1.5,
        seed: rng.next_u64(),
    };
    let mut plants =
        scatter(&rules, ground, &excl).map_err(|e| ProcError::Invalid(format!("forêt : {e}")))?;
    if p.edge > 0.0 {
        let edge = p.edge;
        let mut keep_rng = rng.fork("lisiere");
        let tree_ids: Vec<&str> = kit
            .pieces
            .iter()
            .filter(|k| k.kind == PieceKind::Tree)
            .map(|k| k.id.as_str())
            .collect();
        plants.retain(|pl| {
            let pos = Vec2::new(pl.position.x, pl.position.z);
            let roll = keep_rng.f32();
            if !tree_ids.contains(&pl.species.as_str()) && tree_kind(&pl.species).is_none() {
                return true;
            }
            let border = (pos - min).min_element().min((max - pos).min_element());
            let clearing = clearings
                .iter()
                .map(|(c, r)| c.distance(pos) - r)
                .fold(f32::INFINITY, f32::min);
            let excl_d = exclusions
                .iter()
                .map(|f| {
                    let (lo, hi) = f.aabb(0.0);
                    let d = (lo - pos).max(pos - hi).max(Vec2::ZERO);
                    d.length()
                })
                .fold(f32::INFINITY, f32::min);
            let shore = (pl.position.y - alt[0]) * 3.0;
            let d = border.min(clearing).min(excl_d).min(shore);
            roll < 0.15 + 0.85 * smoothstep(0.0, edge, d)
        });
    }
    Ok(Forest {
        plants,
        species,
        clearings,
    })
}
