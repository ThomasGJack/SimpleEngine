//! Recette de terrain : description JSON que l'IA peut écrire directement (taille, graine,
//! liste de reliefs), et génération déterministe du terrain correspondant.
//!
//! Repère : x vers l'est, z vers le sud (le nord est en -z), y vers le haut, 1 unité = 1 m.
//! Le terrain est centré sur l'origine : de -taille/2 à +taille/2 sur chaque axe.

use glam::Vec2;
use serde::{Deserialize, Serialize};

use crate::erosion::{ErosionSettings, erode};
use crate::layers::{PaintRules, default_layers};
use crate::noise::Fbm;
use crate::river::net::RiverWish;
use crate::river::valley::Country;
use crate::rock::land::{Landscape, RockLand};
use crate::rock::{SCREE, Subsoil, blocks};
use crate::spline::{SplineKind, TerrainSpline, cumulative_lengths, sample_curve};
use crate::{Cave, Heightmap, Layers, Terrain, TerrainError, exact};

/// Version du format de recette.
pub const RECIPE_VERSION: u32 = 1;

/// Côté de la carte.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    /// -z.
    North,
    /// +z.
    South,
    /// +x.
    East,
    /// -x.
    West,
}

impl Side {
    /// Direction unitaire (x, z) vers ce côté.
    #[must_use]
    pub fn dir(self) -> Vec2 {
        match self {
            Self::North => Vec2::new(0.0, -1.0),
            Self::South => Vec2::new(0.0, 1.0),
            Self::East => Vec2::new(1.0, 0.0),
            Self::West => Vec2::new(-1.0, 0.0),
        }
    }
}

fn default_sharpness() -> f32 {
    0.5
}
fn default_flatness() -> f32 {
    0.8
}
fn default_cave_radius() -> f32 {
    6.0
}
fn default_rain() -> f32 {
    RiverWish::default().rain
}
fn default_falls() -> u32 {
    RiverWish::default().falls
}
fn default_cave_length() -> f32 {
    120.0
}

/// Un relief de la recette. Positions (x, z) et tailles en mètres.
///
/// En JSON, un relief s'écrit `{"type": "mountain", "center": [0, -600], …}` (champ
/// `type`). Ce format est assuré par [`tagged_features`] : la dérivation serde « interne »
/// (`tag = "type"`) ne relit pas les nombres décimaux quand `serde_json` a la fonction
/// `arbitrary_precision` (activée dans tout le workspace).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Feature {
    /// Montagne : sommet de `height` m au centre, base de `radius` m.
    Mountain {
        /// Centre (x, z).
        center: [f32; 2],
        /// Rayon de la base.
        radius: f32,
        /// Hauteur au-dessus du terrain.
        height: f32,
        /// Sommet enneigé.
        #[serde(default)]
        snow: bool,
        /// 0 = douce, 1 = crêtes vives et falaises.
        #[serde(default = "default_sharpness")]
        sharpness: f32,
    },
    /// Colline douce.
    Hill {
        /// Centre (x, z).
        center: [f32; 2],
        /// Rayon.
        radius: f32,
        /// Hauteur.
        height: f32,
    },
    /// Plateau à bords raides.
    Plateau {
        /// Centre (x, z).
        center: [f32; 2],
        /// Rayon.
        radius: f32,
        /// Hauteur du dessus au-dessus du terrain.
        height: f32,
    },
    /// Vallée creusée le long d'une ligne.
    Valley {
        /// Points (x, z) de l'axe de la vallée.
        points: Vec<[f32; 2]>,
        /// Largeur totale.
        width: f32,
        /// Profondeur au centre.
        depth: f32,
    },
    /// Lac : cuvette sous le niveau de l'eau.
    Lake {
        /// Centre (x, z).
        center: [f32; 2],
        /// Rayon de la rive.
        radius: f32,
        /// Profondeur au centre sous le niveau de l'eau.
        depth: f32,
    },
    /// Île : tout ce qui est au-delà de `radius` s'enfonce sous l'eau.
    Island {
        /// Centre (x, z).
        center: [f32; 2],
        /// Rayon de la côte.
        radius: f32,
    },
    /// Côte : mer sur une bande de `width` m le long d'un côté.
    Coast {
        /// Côté de la mer.
        side: Side,
        /// Largeur de la mer depuis le bord.
        width: f32,
        /// Plage de pente régulière (0,04 : 4 m de fond à 100 m du bord), sans quoi la côte
        /// suit le relief.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        slope: Option<f32>,
    },
    /// Plaine : aplatit le relief vers l'altitude de base.
    Plain {
        /// Centre (x, z).
        center: [f32; 2],
        /// Rayon.
        radius: f32,
        /// 0 = inchangé, 1 = parfaitement plat.
        #[serde(default = "default_flatness")]
        flatness: f32,
    },
    /// Rivière (spline) : lit creusé, eau au rendu.
    River {
        /// Points (x, z), de la source vers l'embouchure.
        points: Vec<[f32; 2]>,
        /// Largeur.
        width: f32,
        /// Profondeur du lit.
        depth: f32,
    },
    /// Pays d'une rivière : montagne creusée par ses ruisseaux, plaine, côte, puis la rivière
    /// elle-même avec affluents, cascades, méandres et delta. Remplace le relief de fond.
    Watershed {
        /// Côté de la mer.
        sea: Side,
        /// Hauteur des sommets au-dessus de la mer.
        relief: f32,
        /// Largeur de la rivière à l'embouchure ; absente = selon la pluie et le bassin.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        width: Option<f32>,
        /// Pluie, rapportée à une montagne humide ordinaire.
        #[serde(default = "default_rain")]
        rain: f32,
        /// Nombre de cascades.
        #[serde(default = "default_falls")]
        falls: u32,
        /// Âge des méandres : 0 presque droite, 7 ordinaire, 15 très sinueuse.
        #[serde(default = "default_age")]
        age: f32,
        /// Sommets enneigés.
        #[serde(default)]
        snow: bool,
    },
    /// Pays de roche : montagne, canyon, falaise, buttes, dômes ou dunes, taillés dans un
    /// sous-sol en couches, avec leurs éboulis et leurs blocs. Remplace le relief de fond.
    Rockland {
        /// Forme.
        landscape: Landscape,
        /// Ce qu'il y a dessous.
        subsoil: Subsoil,
        /// Hauteur du relief (m).
        relief: f32,
        /// Côté de la mer, du bas de la falaise, ou de l'aval.
        #[serde(default = "default_open")]
        open: Side,
        /// Humidité : 0 désert nu, 1 pays vert et moussu.
        #[serde(default = "default_wet")]
        wet: f32,
        /// Sommets enneigés.
        #[serde(default)]
        snow: bool,
        /// Blocs au plus au pied des pentes.
        #[serde(default = "default_blocks")]
        blocks: u32,
    },
    /// Route (spline) : aplatit et peint.
    Road {
        /// Points (x, z).
        points: Vec<[f32; 2]>,
        /// Largeur.
        width: f32,
    },
    /// Grotte : `points` (x, y, z) explicites, ou placement automatique dans la pente la
    /// plus raide autour de `near` (centre de la carte si absent).
    Cave {
        /// Axe du tunnel, de l'entrée vers le fond (vide = automatique).
        #[serde(default)]
        points: Vec<[f32; 3]>,
        /// Placement automatique autour de ce point (x, z).
        #[serde(default)]
        near: Option<[f32; 2]>,
        /// Rayon du tunnel.
        #[serde(default = "default_cave_radius")]
        radius: f32,
        /// Longueur du tunnel automatique.
        #[serde(default = "default_cave_length")]
        length: f32,
    },
}

impl Feature {
    /// Nom court du type (`mountain`, `lake`…).
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Mountain { .. } => "mountain",
            Self::Hill { .. } => "hill",
            Self::Plateau { .. } => "plateau",
            Self::Valley { .. } => "valley",
            Self::Lake { .. } => "lake",
            Self::Island { .. } => "island",
            Self::Coast { .. } => "coast",
            Self::Plain { .. } => "plain",
            Self::River { .. } => "river",
            Self::Watershed { .. } => "watershed",
            Self::Rockland { .. } => "rockland",
            Self::Road { .. } => "road",
            Self::Cave { .. } => "cave",
        }
    }
}

fn default_open() -> Side {
    Side::South
}
fn default_wet() -> f32 {
    0.6
}
fn default_blocks() -> u32 {
    4000
}
fn default_age() -> f32 {
    RiverWish::default().age
}
fn default_name() -> String {
    "terrain".to_owned()
}
fn default_size() -> [f32; 2] {
    [2000.0, 2000.0]
}
fn default_resolution() -> f32 {
    2.0
}
fn default_seed() -> u32 {
    1
}
fn default_base() -> f32 {
    20.0
}
fn default_roughness() -> f32 {
    8.0
}
fn default_version() -> u32 {
    RECIPE_VERSION
}

/// Recette complète d'un terrain.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TerrainRecipe {
    /// Version du format ([`RECIPE_VERSION`]).
    #[serde(default = "default_version")]
    pub version: u32,
    /// Nom du terrain.
    #[serde(default = "default_name")]
    pub name: String,
    /// Taille (x, z) en mètres.
    #[serde(default = "default_size")]
    pub size: [f32; 2],
    /// Mètres par échantillon de hauteur.
    #[serde(default = "default_resolution")]
    pub resolution: f32,
    /// Graine du bruit.
    #[serde(default = "default_seed")]
    pub seed: u32,
    /// Altitude moyenne du sol (m).
    #[serde(default = "default_base")]
    pub base_height: f32,
    /// Amplitude (m) du relief de fond.
    #[serde(default = "default_roughness")]
    pub roughness: f32,
    /// Niveau de l'eau (lacs, mer).
    #[serde(default)]
    pub water_level: f32,
    /// Altitude de la neige ; absente = calculée d'après les montagnes enneigées.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snow_line: Option<f32>,
    /// Érosion.
    #[serde(default)]
    pub erosion: ErosionSettings,
    /// Reliefs, appliqués dans l'ordre (rivières, routes et grottes après l'érosion).
    #[serde(default, with = "tagged_features")]
    pub features: Vec<Feature>,
}

impl Default for TerrainRecipe {
    fn default() -> Self {
        Self {
            version: RECIPE_VERSION,
            name: default_name(),
            size: default_size(),
            resolution: default_resolution(),
            seed: default_seed(),
            base_height: default_base(),
            roughness: default_roughness(),
            water_level: 0.0,
            snow_line: None,
            erosion: ErosionSettings::default(),
            features: Vec::new(),
        }
    }
}

/// (Dé)sérialisation des reliefs au format `{"type": "<nom>", …champs}`, en passant par
/// `serde_json::Value` (forme externe `{"<nom>": {…}}` de [`Feature`] en interne).
pub mod tagged_features {
    use serde::de::Error as _;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    use serde_json::{Map, Value};

    use super::Feature;

    /// Types de reliefs connus (pour les messages d'erreur).
    pub const KINDS: &str = "mountain, hill, plateau, valley, lake, island, coast, plain, river, watershed, rockland, road, cave";

    /// Un relief → objet JSON avec champ `type`.
    ///
    /// # Errors
    /// Jamais en pratique (sérialisation JSON).
    pub fn to_tagged(f: &Feature) -> Result<Value, serde_json::Error> {
        match serde_json::to_value(f)? {
            Value::Object(outer) => {
                let mut obj = Map::new();
                for (kind, fields) in outer {
                    obj.insert("type".to_owned(), Value::String(kind));
                    if let Value::Object(fields) = fields {
                        obj.extend(fields);
                    }
                }
                Ok(Value::Object(obj))
            }
            Value::String(kind) => Ok(serde_json::json!({ "type": kind })),
            other => Err(serde_json::Error::custom(format!(
                "relief inattendu : {other}"
            ))),
        }
    }

    /// Objet JSON avec champ `type` → relief, erreurs lisibles.
    ///
    /// # Errors
    /// Pas un objet, `type` absent ou inconnu, champ manquant ou en trop.
    pub fn from_tagged(v: Value) -> Result<Feature, serde_json::Error> {
        let Value::Object(mut obj) = v else {
            return Err(serde_json::Error::custom(format!(
                "relief : objet {{\"type\": …}} attendu, reçu {v}"
            )));
        };
        let Some(Value::String(kind)) = obj.remove("type") else {
            return Err(serde_json::Error::custom(format!(
                "relief sans champ \"type\" (types possibles : {KINDS})"
            )));
        };
        let mut outer = Map::new();
        outer.insert(kind.clone(), Value::Object(obj));
        serde_json::from_value(Value::Object(outer))
            .map_err(|e| serde_json::Error::custom(format!("relief « {kind} » : {e}")))
    }

    /// Sérialise la liste.
    ///
    /// # Errors
    /// Erreur du sérialiseur.
    pub fn serialize<S: Serializer>(features: &[Feature], s: S) -> Result<S::Ok, S::Error> {
        let values = features
            .iter()
            .map(to_tagged)
            .collect::<Result<Vec<_>, _>>()
            .map_err(<S::Error as serde::ser::Error>::custom)?;
        values.serialize(s)
    }

    /// Désérialise la liste.
    ///
    /// # Errors
    /// Relief invalide (le message nomme son numéro).
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Feature>, D::Error> {
        let values = Vec::<Value>::deserialize(d)?;
        values
            .into_iter()
            .enumerate()
            .map(|(k, v)| {
                from_tagged(v).map_err(|e| D::Error::custom(format!("relief n° {k} : {e}")))
            })
            .collect()
    }
}

fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn check_positive(what: &str, v: f32) -> Result<(), TerrainError> {
    if v.is_finite() && v > 0.0 {
        Ok(())
    } else {
        Err(TerrainError::Invalid(format!(
            "{what} = {v} invalide (nombre > 0 attendu)"
        )))
    }
}

/// Distance de chaque échantillon à une polyligne (∞ au-delà de `reach`).
fn polyline_distance(map: &Heightmap, points: &[[f32; 2]], reach: f32) -> Vec<f32> {
    let pts: Vec<Vec2> = points.iter().map(|p| Vec2::from(*p)).collect();
    let line = sample_curve(&pts, map.spacing() * 4.0);
    let mut dist = vec![f32::INFINITY; map.cols() * map.rows()];
    for w in line.windows(2) {
        let (a, b) = (w[0], w[1]);
        let mid = (a + b) * 0.5;
        let Some((i0, j0, i1, j1)) = map.sample_rect(mid.x, mid.y, reach + a.distance(b) * 0.5)
        else {
            continue;
        };
        let ab = b - a;
        let len2 = ab.length_squared();
        for j in j0..=j1 {
            for i in i0..=i1 {
                let p = map.sample_pos(i, j);
                let t = if len2 > 0.0 {
                    ((p - a).dot(ab) / len2).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let d = p.distance(a + ab * t);
                let idx = j * map.cols() + i;
                dist[idx] = dist[idx].min(d);
            }
        }
    }
    dist
}

impl TerrainRecipe {
    /// Vérifie la recette (version, tailles, reliefs).
    ///
    /// # Errors
    /// Premier problème trouvé, avec le relief concerné.
    pub fn validate(&self) -> Result<(), TerrainError> {
        if self.version != RECIPE_VERSION {
            return Err(TerrainError::Invalid(format!(
                "recette version {} non prise en charge (attendue : {RECIPE_VERSION})",
                self.version
            )));
        }
        for (k, f) in self.features.iter().enumerate() {
            let what = |field: &str| format!("relief n° {k} ({}) : {field}", f.kind());
            match f {
                Feature::Mountain { radius, height, .. }
                | Feature::Hill { radius, height, .. }
                | Feature::Plateau { radius, height, .. } => {
                    check_positive(&what("radius"), *radius)?;
                    check_positive(&what("height"), *height)?;
                }
                Feature::Lake { radius, depth, .. } => {
                    check_positive(&what("radius"), *radius)?;
                    check_positive(&what("depth"), *depth)?;
                }
                Feature::Island { radius, .. } | Feature::Plain { radius, .. } => {
                    check_positive(&what("radius"), *radius)?;
                }
                Feature::Coast { width, slope, .. } => {
                    check_positive(&what("width"), *width)?;
                    if let Some(slope) = slope {
                        check_positive(&what("slope"), *slope)?;
                    }
                }
                Feature::Watershed {
                    relief,
                    width,
                    rain,
                    falls,
                    age,
                    ..
                } => {
                    if !(0.0..=30.0).contains(age) {
                        return Err(TerrainError::Invalid(what(&format!(
                            "age = {age} (de 0 à 30)"
                        ))));
                    }
                    check_positive(&what("relief"), *relief)?;
                    check_positive(&what("rain"), *rain)?;
                    if let Some(width) = width
                        && !(1.0..=300.0).contains(width)
                    {
                        return Err(TerrainError::Invalid(what(&format!(
                            "width = {width} (de 1 à 300 m)"
                        ))));
                    }
                    if *falls > 12 {
                        return Err(TerrainError::Invalid(what("falls : 12 cascades au plus")));
                    }
                }
                Feature::Rockland {
                    subsoil,
                    relief,
                    wet,
                    blocks: count,
                    ..
                } => {
                    check_positive(&what("relief"), *relief)?;
                    subsoil
                        .validate()
                        .map_err(|e| TerrainError::Invalid(what(&e)))?;
                    if !(0.0..=1.0).contains(wet) {
                        return Err(TerrainError::Invalid(what(&format!(
                            "wet = {wet} (de 0 à 1)"
                        ))));
                    }
                    if *count as usize > blocks::MOST {
                        return Err(TerrainError::Invalid(what(&format!(
                            "blocks = {count} ({} au plus)",
                            blocks::MOST
                        ))));
                    }
                }
                Feature::Valley {
                    points,
                    width,
                    depth,
                } => {
                    check_positive(&what("width"), *width)?;
                    check_positive(&what("depth"), *depth)?;
                    if points.len() < 2 {
                        return Err(TerrainError::Invalid(what("au moins 2 points attendus")));
                    }
                }
                Feature::River {
                    points,
                    width,
                    depth,
                } => TerrainSpline {
                    kind: SplineKind::River,
                    points: points.clone(),
                    width: *width,
                    depth: *depth,
                    water_levels: Vec::new(),
                    bed: None,
                }
                .validate()
                .map_err(|e| TerrainError::Invalid(what(&e.to_string())))?,
                Feature::Road { points, width } => TerrainSpline {
                    kind: SplineKind::Road,
                    points: points.clone(),
                    width: *width,
                    depth: 0.0,
                    water_levels: Vec::new(),
                    bed: None,
                }
                .validate()
                .map_err(|e| TerrainError::Invalid(what(&e.to_string())))?,
                Feature::Cave {
                    points,
                    radius,
                    length,
                    ..
                } => {
                    check_positive(&what("length"), *length)?;
                    if !points.is_empty() {
                        Cave {
                            points: points.clone(),
                            radius: *radius,
                        }
                        .validate()
                        .map_err(|e| TerrainError::Invalid(what(&e.to_string())))?;
                    } else if !(1.0..=50.0).contains(radius) {
                        return Err(TerrainError::Invalid(what("rayon de 1 à 50 m attendu")));
                    }
                }
            }
        }
        Ok(())
    }

    /// Génère le terrain décrit par la recette (déterministe).
    ///
    /// # Errors
    /// Recette invalide, grotte automatique impossible à placer.
    pub fn generate(&self) -> Result<Terrain, TerrainError> {
        self.validate()?;
        let size = Vec2::from(self.size);
        let mut map = Heightmap::flat(size, self.resolution, -size * 0.5, self.base_height)?;
        let seed = self.seed;
        let detail = Fbm {
            seed,
            octaves: 6,
            frequency: 1.0 / 420.0,
            lacunarity: 2.0,
            gain: 0.5,
        };
        let broad = Fbm {
            seed: seed ^ 0xB40A,
            octaves: 3,
            frequency: 1.0 / 1600.0,
            lacunarity: 2.0,
            gain: 0.5,
        };
        let (cols, rows) = (map.cols(), map.rows());
        // Une rivière ou un pays de roche apporte son propre relief.
        let bare = self.rockland().is_none()
            && !(self.features.iter()).any(|f| matches!(f, Feature::Watershed { .. }));
        for j in 0..if bare { rows } else { 0 } {
            for i in 0..cols {
                let p = map.sample_pos(i, j);
                let w = detail.warp(p, 120.0);
                let h =
                    self.base_height + self.roughness * (detail.sample(w) + broad.sample(p) * 1.5);
                map.set(i, j, h);
            }
        }
        let mut snow_heights = Vec::new();
        let watershed = self.features.iter().find_map(|f| match f {
            Feature::Watershed {
                sea,
                relief,
                width,
                rain,
                falls,
                age,
                snow,
            } => Some((*sea, *relief, *width, *rain, *falls, *age, *snow)),
            _ => None,
        });
        if let Some((sea, relief, .., snow)) = watershed {
            map = Country {
                size,
                resolution: self.resolution,
                sea,
                level: self.water_level,
                relief,
                seed,
            }
            .shape()?;
            if snow {
                snow_heights.push(relief * 1.3);
            }
        }
        let rockland = self.rockland();
        let mut scree = Vec::new();
        if let (Some(land), Some((_, true))) = (&rockland, self.rock_climate()) {
            snow_heights.push(land.relief * 1.35);
        }
        if let Some(land) = &rockland {
            let (shaped, fallen) = land.shape()?;
            map = shaped;
            scree = fallen.scree;
        }
        for (k, f) in self.features.iter().enumerate() {
            let fseed = seed.wrapping_add(k as u32 * 7_777);
            self.apply_shape(&mut map, f, fseed, &mut snow_heights);
        }
        // La montagne d'une rivière est déjà creusée par ses ruisseaux.
        if watershed.is_none() && rockland.is_none() {
            erode(&mut map, &self.erosion, u64::from(seed));
        }
        let rivers = match watershed {
            Some((_, relief, width, rain, falls, age, _)) => {
                let mut bare = Terrain::flat("", Vec2::ONE, 1.0, 0.0)?;
                bare.heights = map;
                bare.water_level = self.water_level;
                let wish = RiverWish {
                    rain,
                    width,
                    falls,
                    fall_height: (relief * 0.03).clamp(4.0, 25.0),
                    seed,
                    age,
                };
                let rivers = bare.dig_rivers(&wish)?;
                map = bare.heights;
                rivers.to_splines()
            }
            None => Vec::new(),
        };

        let mut splines = Vec::new();
        for f in &self.features {
            match f {
                Feature::River {
                    points,
                    width,
                    depth,
                } => splines.push(TerrainSpline {
                    kind: SplineKind::River,
                    points: points.clone(),
                    width: *width,
                    depth: *depth,
                    water_levels: Vec::new(),
                    bed: None,
                }),
                Feature::Road { points, width } => splines.push(TerrainSpline {
                    kind: SplineKind::Road,
                    points: points.clone(),
                    width: *width,
                    depth: 0.0,
                    water_levels: Vec::new(),
                    bed: None,
                }),
                _ => {}
            }
        }
        // Rivières d'abord, puis routes (elles passent par-dessus en remblai).
        splines.sort_by_key(|s| s.kind == SplineKind::Road);
        for s in &mut splines {
            s.apply(&mut map, None, self.water_level)?;
        }

        let mut caves = Vec::new();
        for f in &self.features {
            if let Feature::Cave {
                points,
                near,
                radius,
                length,
            } = f
            {
                caves.push(if points.is_empty() {
                    let near = near.map_or(Vec2::ZERO, Vec2::from);
                    Cave::auto_place(&map, near, size.max_element() * 0.3, *length, *radius)?
                } else {
                    Cave {
                        points: points.clone(),
                        radius: *radius,
                    }
                });
            }
        }

        let snow_line = self.snow_line.unwrap_or_else(|| {
            snow_heights
                .iter()
                .copied()
                .fold(None, |m: Option<f32>, h| Some(m.map_or(h, |m| m.min(h))))
                .map_or(10_000.0, |h| self.base_height + h * 0.45)
        });
        let rules = PaintRules {
            snow_line,
            // La plaine d'une rivière est basse sans être une plage.
            beach_height: if watershed.is_some() || rockland.is_some() {
                0.7
            } else {
                PaintRules::default().beach_height
            },
            ..PaintRules::default()
        };
        let mut layers = Layers::new(default_layers(), cols, rows)?;
        if rockland.is_some() {
            layers.ensure(SCREE, [0.5; 3])?;
            layers.set_share(SCREE, |at| smoothstep(0.15, 0.8, scree[at]))?;
        }
        let mut terrain = Terrain {
            name: self.name.clone(),
            heights: map,
            layers,
            holes: vec![false; cols * rows],
            water_level: self.water_level,
            rules,
            splines: rivers,
            caves: Vec::new(),
            rocks: Vec::new(),
            recipe: Some(self.clone()),
            live: None,
            revision: 0,
        };
        terrain.auto_paint();
        for s in splines {
            s.paint(&terrain.heights, &mut terrain.layers)?;
            terrain.splines.push(s);
        }
        for c in caves {
            terrain.add_cave(c)?;
        }
        if let (Some(land), Some(most)) = (&rockland, self.most_blocks()) {
            let wanted = (seed, self.water_level, most);
            let chosen = blocks::choose(&terrain.heights, land.subsoil, &scree, wanted);
            let ground = crate::terrain_colliders(&terrain);
            terrain.rocks = blocks::drop_all(&ground, &chosen).map_err(TerrainError::Invalid)?;
            terrain.rocks.truncate(most);
            terrain.clear_roads();
        }
        Ok(terrain)
    }

    /// Pays de roche de la recette, s'il y en a un.
    #[must_use]
    pub fn rockland(&self) -> Option<RockLand<'_>> {
        self.features.iter().find_map(|f| match f {
            Feature::Rockland {
                landscape,
                subsoil,
                relief,
                open,
                ..
            } => Some(RockLand {
                landscape: *landscape,
                subsoil,
                size: Vec2::from(self.size),
                resolution: self.resolution,
                open: *open,
                level: self.water_level,
                relief: *relief,
                seed: self.seed,
            }),
            _ => None,
        })
    }

    /// Humidité et neige du pays de roche.
    #[must_use]
    pub fn rock_climate(&self) -> Option<(f32, bool)> {
        self.features.iter().find_map(|f| match f {
            Feature::Rockland { wet, snow, .. } => Some((*wet, *snow)),
            _ => None,
        })
    }

    fn most_blocks(&self) -> Option<usize> {
        self.features.iter().find_map(|f| match f {
            Feature::Rockland { blocks, .. } => Some(*blocks as usize),
            _ => None,
        })
    }

    fn apply_shape(&self, map: &mut Heightmap, f: &Feature, fseed: u32, snow: &mut Vec<f32>) {
        let (cols, rows) = (map.cols(), map.rows());
        let warp = Fbm {
            seed: fseed,
            octaves: 3,
            frequency: 1.0 / 300.0,
            lacunarity: 2.0,
            gain: 0.5,
        };
        let ridges = Fbm {
            seed: fseed ^ 0x51DE,
            octaves: 6,
            frequency: 1.0 / 380.0,
            lacunarity: 2.05,
            gain: 0.5,
        };
        let bumps = Fbm {
            seed: fseed ^ 0xB0B,
            octaves: 4,
            frequency: 1.0 / 200.0,
            lacunarity: 2.0,
            gain: 0.5,
        };
        let mut for_disc =
            |center: [f32; 2], radius: f32, op: &mut dyn FnMut(f32, f32, Vec2) -> f32| {
                let c = Vec2::from(center);
                let Some((i0, j0, i1, j1)) = map.sample_rect(c.x, c.y, radius * 1.7) else {
                    return;
                };
                for j in j0..=j1 {
                    for i in i0..=i1 {
                        let p = map.sample_pos(i, j);
                        let q = warp.warp(p, radius * 0.25);
                        let t = q.distance(c) / radius;
                        let h = map.get(i as isize, j as isize);
                        map.set(i, j, op(h, t, p));
                    }
                }
            };
        match *f {
            Feature::Mountain {
                center,
                radius,
                height,
                snow: s,
                sharpness,
            } => {
                if s {
                    snow.push(height);
                }
                let sharp = sharpness.clamp(0.0, 1.0);
                for_disc(center, radius, &mut |h, t, p| {
                    if t >= 1.0 {
                        return h;
                    }
                    let bell = (1.0 - t * t).powi(2);
                    let r = ridges.ridged(p);
                    let shape =
                        bell * (1.0 - 0.45 * sharp) + exact::pow(bell, 0.6) * r * 0.45 * sharp;
                    h + height * shape
                });
            }
            Feature::Hill {
                center,
                radius,
                height,
            } => {
                for_disc(center, radius, &mut |h, t, p| {
                    if t >= 1.0 {
                        return h;
                    }
                    let bell = (1.0 - t * t).powi(2);
                    h + height * bell * (0.85 + 0.15 * bumps.sample(p))
                });
            }
            Feature::Plateau {
                center,
                radius,
                height,
            } => {
                for_disc(center, radius, &mut |h, t, p| {
                    let top = 1.0 - smoothstep(0.78, 1.0, t);
                    h + height * top * (0.95 + 0.05 * bumps.sample(p))
                });
            }
            Feature::Lake {
                center,
                radius,
                depth,
            } => {
                let wl = self.water_level;
                for_disc(center, radius, &mut |h, t, _| {
                    let bowl = if t < 1.0 {
                        wl - depth * (1.0 - t * t)
                    } else {
                        wl + (t - 1.0) * radius * 0.12
                    };
                    // Fondu vers le relief d'origine avant le bord de la zone traitée
                    // (sinon une marche apparaît au bord du carré).
                    let keep = smoothstep(1.1, 1.4, t);
                    let carved = h.min(bowl);
                    carved + (h - carved) * keep
                });
            }
            Feature::Plain {
                center,
                radius,
                flatness,
            } => {
                let base = self.base_height;
                for_disc(center, radius, &mut |h, t, _| {
                    let w = (1.0 - smoothstep(0.6, 1.0, t)) * flatness.clamp(0.0, 1.0);
                    h + (base - h) * w
                });
            }
            Feature::Island { center, radius } => {
                let floor = self.water_level - 12.0;
                let c = Vec2::from(center);
                for j in 0..rows {
                    for i in 0..cols {
                        let p = map.sample_pos(i, j);
                        let t = warp.warp(p, radius * 0.2).distance(c) / radius;
                        let keep = 1.0 - smoothstep(0.75, 1.05, t);
                        let h = map.get(i as isize, j as isize);
                        map.set(i, j, floor + (h - floor) * keep);
                    }
                }
            }
            Feature::Coast {
                side,
                width,
                slope: Some(slope),
            } => {
                // Du large au haut de la dune, la même pente ; le relief ne reprend qu'après.
                const DUNE: f32 = 4.0;
                let half = Vec2::from(self.size) * 0.5;
                let d = side.dir();
                let top = DUNE / slope;
                for j in 0..rows {
                    for i in 0..cols {
                        let p = map.sample_pos(i, j);
                        let q = warp.warp(p, (width * 0.05).min(top));
                        let inland = (half * d.abs()).dot(Vec2::ONE) - q.dot(d) - width;
                        let sand = self.water_level + (inland * slope).clamp(-60.0, DUNE);
                        let keep = 1.0 - smoothstep(top, 3.0 * top, inland);
                        let h = map.get(i as isize, j as isize).max(self.water_level + 1.0);
                        map.set(i, j, h + (sand - h) * keep);
                    }
                }
            }
            Feature::Coast { side, width, .. } => {
                let floor = self.water_level - 12.0;
                let half = Vec2::from(self.size) * 0.5;
                let d = side.dir();
                for j in 0..rows {
                    for i in 0..cols {
                        let p = map.sample_pos(i, j);
                        let q = warp.warp(p, width * 0.3);
                        // Distance au bord du côté choisi.
                        let edge = (half * d.abs()).dot(Vec2::ONE) - q.dot(d);
                        let keep = smoothstep(width * 0.8, width * 1.3, edge);
                        let h = map.get(i as isize, j as isize);
                        map.set(i, j, floor + (h - floor) * keep);
                    }
                }
            }
            Feature::Valley {
                ref points,
                width,
                depth,
            } => {
                let half = width * 0.5;
                let dist = polyline_distance(map, points, half);
                for (idx, d) in dist.iter().enumerate() {
                    if *d >= half {
                        continue;
                    }
                    let u = d / half;
                    let carve = depth * 0.5 * (1.0 + exact::cos(u * std::f32::consts::PI));
                    let h = map.data()[idx];
                    map.data_mut()[idx] = h - carve;
                }
            }
            Feature::River { .. }
            | Feature::Watershed { .. }
            | Feature::Rockland { .. }
            | Feature::Road { .. }
            | Feature::Cave { .. } => {}
        }
    }
}

/// Repousse les points d'une polyligne hors des disques `obstacles` (centre, rayon), en
/// insérant des points intermédiaires. Utilisé pour que les routes contournent les lacs.
#[must_use]
pub fn route_around(points: &[[f32; 2]], obstacles: &[(Vec2, f32)], prefer: Vec2) -> Vec<[f32; 2]> {
    let pts: Vec<Vec2> = points.iter().map(|p| Vec2::from(*p)).collect();
    let line = sample_curve(&pts, 1.0);
    let lengths = cumulative_lengths(&line);
    let total = lengths.last().copied().unwrap_or(0.0);
    if total <= 0.0 {
        return points.to_vec();
    }
    let n = 9;
    let mut out: Vec<Vec2> = (0..n)
        .map(|k| {
            let s = total * k as f32 / (n - 1) as f32;
            let idx = lengths.partition_point(|l| *l < s).min(line.len() - 1);
            line[idx]
        })
        .collect();
    for _ in 0..4 {
        for k in 1..n - 1 {
            for (c, r) in obstacles {
                let d = out[k] - *c;
                if d.length() < *r {
                    let dir = if d.length() > 1.0 {
                        d.normalize()
                    } else {
                        let along = (out[k + 1] - out[k - 1]).normalize_or(Vec2::X);
                        let perp = Vec2::new(-along.y, along.x);
                        if perp.dot(prefer) >= 0.0 { perp } else { -perp }
                    };
                    out[k] = *c + dir * *r;
                }
            }
        }
    }
    out.into_iter().map(|p| p.to_array()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn small() -> TerrainRecipe {
        TerrainRecipe {
            size: [600.0, 600.0],
            resolution: 4.0,
            seed: 3,
            features: vec![
                Feature::Mountain {
                    center: [0.0, -150.0],
                    radius: 200.0,
                    height: 200.0,
                    snow: true,
                    sharpness: 0.6,
                },
                Feature::Lake {
                    center: [0.0, 120.0],
                    radius: 80.0,
                    depth: 8.0,
                },
                Feature::Road {
                    points: vec![[-290.0, 0.0], [290.0, 0.0]],
                    width: 8.0,
                },
            ],
            ..TerrainRecipe::default()
        }
    }

    #[test]
    fn generation_is_deterministic_and_follows_recipe() {
        let r = small();
        let a = r.generate().unwrap();
        let b = r.generate().unwrap();
        assert_eq!(a.heights, b.heights);
        assert!(
            a.height_at(0.0, -150.0) > 150.0,
            "sommet {}",
            a.height_at(0.0, -150.0)
        );
        assert!(a.height_at(0.0, 120.0) < r.water_level);
        assert_eq!(a.splines.len(), 1);
        let json = serde_json::to_string(&r).unwrap();
        let back: TerrainRecipe = serde_json::from_str(&json).unwrap();
        assert_eq!(back, r);
    }

    #[test]
    fn validation_names_the_feature() {
        let mut r = small();
        r.features.push(Feature::Hill {
            center: [0.0, 0.0],
            radius: -3.0,
            height: 5.0,
        });
        let err = r.validate().unwrap_err().to_string();
        assert!(err.contains("relief n° 3 (hill) : radius"), "{err}");
        let err = serde_json::from_str::<TerrainRecipe>(r#"{"features": [{"type": "volcan"}]}"#)
            .unwrap_err()
            .to_string();
        assert!(err.contains("mountain"), "{err}");
    }

    #[test]
    fn roads_avoid_lakes() {
        let out = route_around(
            &[[-500.0, 0.0], [500.0, 0.0]],
            &[(Vec2::ZERO, 150.0)],
            Vec2::Y,
        );
        for p in &out {
            assert!(Vec2::from(*p).length() >= 149.0, "{p:?}");
        }
        assert!(out[4][1] > 0.0, "contourne côté sud");
    }
}
