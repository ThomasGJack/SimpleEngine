//! Phase 154 : chaleur et feu posés dans la scène.

use bevy_ecs::component::Component;
use serde::{Deserialize, Serialize};

/// Chaleur visible d'un objet ou d'une cuve. Décidée par le serveur et envoyée aux clients :
/// flammes, fumée et métal rouge se dessinent à partir d'elle seule.
///
/// Écrit à la main, seul `temperature` compte : c'est la température de départ.
///
/// ```json
/// "Heat": { "temperature": 900 }
/// ```
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Heat {
    /// Température moyenne (K).
    pub temperature: f32,
    /// Température la plus haute de la surface (K).
    pub surface: f32,
    /// Températures (K) le long du plus grand axe local, du côté négatif au côté positif,
    /// bouts compris.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub profile: Vec<f32>,
    /// Puissance dégagée par les flammes (W) ; 0 : pas de flamme.
    pub power: f32,
    /// Suie (kg/s).
    pub soot: f32,
    /// Vapeur d'eau (kg/s).
    pub steam: f32,
    /// Centre de la partie en flammes, dans le repère de l'objet (m, sans l'échelle).
    pub seat: [f32; 3],
    /// Demi-tailles de la partie en flammes, dans le repère de l'objet (m).
    pub extent: [f32; 3],
    /// Part de la surface noircie (0 à 1).
    pub char: f32,
    /// Part du combustible qui reste (0 à 1).
    pub remaining: f32,
    /// Part de la résistance à froid qui reste (0 à 1), dans la section la plus faible.
    pub strength: f32,
    /// Part fondue (0 à 1) ; dans une cuve, part liquide.
    pub melted: f32,
}

impl Default for Heat {
    fn default() -> Self {
        Self {
            temperature: Self::ROOM,
            surface: Self::ROOM,
            profile: Vec::new(),
            power: 0.0,
            soot: 0.0,
            steam: 0.0,
            seat: [0.0; 3],
            extent: [0.0; 3],
            char: 0.0,
            remaining: 1.0,
            strength: 1.0,
            melted: 0.0,
        }
    }
}

impl Heat {
    /// Température d'une pièce (K) : 20 °C.
    pub const ROOM: f32 = 293.15;

    /// `true` : l'objet est en flammes.
    #[must_use]
    pub fn burning(&self) -> bool {
        self.power > 0.0
    }
}

/// État complet du calcul, au serveur seulement (jamais envoyé), gardé dans les sauvegardes.
/// Sans [`Heat`], il est effacé.
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct HeatState {
    /// Matière du calcul : la même chaleur massique n'est pas la même température dans une autre.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub material: String,
    /// Nombre de cellules sur X, Y et Z ; pour une cuve, nombre de couches sur X.
    pub cells: [u16; 3],
    /// Chaleur massique de chaque cellule (J/kg).
    pub enthalpy: Vec<f64>,
    /// Écart de la surface de chaque face avec sa cellule : carré signé (K²).
    pub skin: Vec<f64>,
    /// Combustible qui reste dans chaque cellule (0 à 1).
    pub fuel: Vec<f64>,
    /// Eau dans la matière (kg par kg).
    pub water: Vec<f64>,
    /// Eau posée sur la surface (kg/m²).
    pub film: Vec<f64>,
    /// Durée (s) de la couche de mousse.
    pub foam: Vec<f64>,
    /// Avancée des flammes vers chaque cellule (1 : elle s'allume).
    pub creep: Vec<f64>,
    /// Cellules en flammes.
    pub burning: Vec<bool>,
    /// Cuve : masse (kg) de chaque couche au dernier calcul.
    pub mass: Vec<f64>,
    /// Cuve : liquide de chaque couche.
    pub liquids: Vec<String>,
}

/// Source de chaleur posée sur un objet ou une cuve.
///
/// ```json
/// "HeatSource": { "power": 1000 }
/// "HeatSource": { "temperature": 773.15, "face": "-x", "insulated": true }
/// "HeatSource": { "flame": true, "seconds": 60 }
/// ```
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct HeatSource {
    /// Puissance donnée à l'objet (W) ; négative : elle le refroidit.
    pub power: f32,
    /// Température imposée (K) sur la face, au lieu d'une puissance.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f32>,
    /// Face chauffée, dans le repère de l'objet : `+x`, `-x`, `+y`, `-y`, `+z`, `-z`.
    /// Absente : tout l'objet.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub face: Option<Face>,
    /// Petite flamme d'allumage tenue contre l'objet, jusqu'à ce qu'il prenne feu.
    pub flame: bool,
    /// Le reste de l'objet est calorifugé : aucune perte.
    pub insulated: bool,
    /// Durée qui reste (s) ; absente : sans fin.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seconds: Option<f32>,
}

impl Default for HeatSource {
    fn default() -> Self {
        Self {
            power: 0.0,
            temperature: None,
            face: None,
            flame: false,
            insulated: false,
            seconds: None,
        }
    }
}

/// Face d'une boîte dans son repère.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Face {
    /// Droite.
    #[serde(rename = "+x")]
    Right,
    /// Gauche.
    #[serde(rename = "-x")]
    Left,
    /// Dessus.
    #[serde(rename = "+y")]
    Top,
    /// Dessous.
    #[serde(rename = "-y")]
    Bottom,
    /// Avant.
    #[serde(rename = "+z")]
    Front,
    /// Arrière.
    #[serde(rename = "-z")]
    Back,
}

impl Face {
    /// Axe (0 : X, 1 : Y, 2 : Z) et côté positif.
    #[must_use]
    pub fn axis(self) -> (usize, bool) {
        match self {
            Self::Right => (0, true),
            Self::Left => (0, false),
            Self::Top => (1, true),
            Self::Bottom => (1, false),
            Self::Front => (2, true),
            Self::Back => (2, false),
        }
    }
}

/// Air d'une pièce fermée. Le `Transform3d` place le **centre du sol** ; les murs restent
/// alignés sur X et Z.
///
/// Un feu y consomme l'oxygène, et l'air chaud ressort par l'ouverture.
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoomAir {
    /// Taille X, hauteur, Z (m).
    pub size: [f32; 3],
    /// Largeur et hauteur de l'ouverture (porte, fenêtre), en mètres.
    #[serde(default)]
    pub opening: [f32; 2],
    /// `false` : porte fermée.
    #[serde(default = "RoomAir::default_open")]
    pub open: bool,
    /// Température de l'air (K).
    #[serde(default = "RoomAir::default_temperature")]
    pub temperature: f32,
    /// Part d'oxygène de l'air, en volume (0,2095 : air libre).
    #[serde(default = "RoomAir::default_oxygen")]
    pub oxygen: f32,
    /// Suie dans l'air (g/m³).
    #[serde(default)]
    pub smoke: f32,
}

impl RoomAir {
    /// Part d'oxygène de l'air libre.
    pub const FREE_OXYGEN: f32 = 0.2095;

    fn default_open() -> bool {
        true
    }
    fn default_temperature() -> f32 {
        Heat::ROOM
    }
    fn default_oxygen() -> f32 {
        Self::FREE_OXYGEN
    }

    /// `true` si `point` est dans la pièce dont le sol est centré en `floor`.
    #[must_use]
    pub fn contains(&self, floor: glam::Vec3, point: glam::Vec3) -> bool {
        let d = point - floor;
        d.x.abs() <= self.size[0] / 2.0
            && d.z.abs() <= self.size[2] / 2.0
            && (0.0..=self.size[1]).contains(&d.y)
    }
}

/// Ce que verse un extincteur.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SprayAgent {
    /// Eau : refroidit en s'évaporant.
    #[default]
    Water,
    /// Mousse : refroidit, et coupe l'air, même sur un liquide en feu.
    Foam,
}

/// Jet ou pluie d'eau ou de mousse : lance, tête d'arrosage, extincteur. Il mouille tout ce qui
/// est dans une sphère autour du `Transform3d`.
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Spray {
    /// Eau ou mousse.
    #[serde(default)]
    pub agent: SprayAgent,
    /// Débit (litres par minute).
    pub liters_per_minute: f32,
    /// Rayon mouillé (m).
    pub radius: f32,
    /// `false` : fermé.
    #[serde(default = "Spray::default_on")]
    pub on: bool,
    /// Litres qui restent ; à zéro, l'entité disparaît. Absent : sans fin.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub liters: Option<f32>,
}

impl Spray {
    fn default_on() -> bool {
        true
    }
}
