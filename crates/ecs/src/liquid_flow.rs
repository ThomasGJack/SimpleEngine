//! Phase 161 : liquide qui coule sur le sol, ses sources et ses vannes.

use crate::component::Component;
use serde::{Deserialize, Serialize};

use crate::EntityId;

/// Bord d'une étendue qui coule.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FlowEdge {
    /// Le liquide s'en va, comme au bout d'une carte ouverte.
    #[default]
    Open,
    /// Mur : rien ne sort.
    Wall,
    /// Mer ou grand lac : le niveau (altitude dans le monde, m) reste fixe.
    Level(f32),
    /// Mer avec sa houle : les vagues entrent par ce bord, montent et se brisent sur le rivage.
    /// Celles qui reviennent du rivage repartent au large.
    Swell(FlowSwell),
}

/// Houle qui entre par un bord ([`FlowEdge::Swell`]).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FlowSwell {
    /// Niveau de la mer au repos (altitude dans le monde, m).
    #[serde(default)]
    pub level: f32,
    /// Hauteur des plus grandes vagues, du creux à la crête (m).
    #[serde(default = "FlowSwell::default_height")]
    pub height: f32,
    /// Temps entre deux vagues (s) : 4 pour un lac venté, 8 pour une mer, 14 pour l'océan.
    #[serde(default = "FlowSwell::default_period")]
    pub period: f32,
}

impl FlowSwell {
    fn default_height() -> f32 {
        1.0
    }
    fn default_period() -> f32 {
        8.0
    }
}

/// Liquide déjà présent au départ : tout ce qui est sous `level` dans le rectangle.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FlowPool {
    /// Altitude de la surface dans le monde (m).
    pub level: f32,
    /// Coin le plus petit (X, Z) dans le monde.
    pub min: [f32; 2],
    /// Coin le plus grand (X, Z).
    pub max: [f32; 2],
}

/// Étendue où un liquide coule, remplit, déborde et inonde, centrée sur le `Transform3d` de
/// l'entité. Le sol et les murs viennent de la scène : terrain, bâtiments, barrages.
///
/// ```json
/// "LiquidFlow": { "size": [200, 200], "cell": 1, "pools": [ { "level": 6, "min": [-100, -100], "max": [-60, 100] } ] }
/// ```
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LiquidFlow {
    /// Taille (X, Z) en mètres.
    pub size: [f32; 2],
    /// Côté d'une case de calcul (m) : 0,1 pour un ruisseau, 1 pour un quartier, 2 pour une ville.
    #[serde(default = "LiquidFlow::default_cell")]
    pub cell: f32,
    /// Liquide de la bibliothèque `se_matter` (`water`, `honey`, `crude_oil_light`…).
    #[serde(default = "LiquidFlow::default_liquid")]
    pub liquid: String,
    /// Liquide présent au départ.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pools: Vec<FlowPool>,
    /// Bords −X, +X, −Z, +Z.
    #[serde(default)]
    pub edges: [FlowEdge; 4],
    /// Rugosité du sol (Manning, s/m^⅓) : 0,015 béton, 0,03 terre, 0,05 herbe haute.
    #[serde(default = "LiquidFlow::default_roughness")]
    pub roughness: f32,
    /// Contrainte sous laquelle rien ne coule (Pa) : 0, celle du liquide choisi (aucune pour l'eau,
    /// 38 pour la boue de la bibliothèque) ; 80 lave qui refroidit, 1000 boue épaisse.
    #[serde(default)]
    pub yield_stress: f32,
    /// Pluie ajoutée à celle de la météo (mm/h ; une averse forte : 20).
    #[serde(default)]
    pub rain: f32,
    /// Eau bue par le sol et évaporée (mm/h ; argile : 1, terre : 10, sable : 50).
    #[serde(default)]
    pub absorption: f32,
    /// Vitesse à laquelle le courant creuse et dépose le terrain : 0 jamais, 1 comme dans la
    /// réalité, 60 une heure de rivière en une minute.
    #[serde(default)]
    pub erosion: f32,
    /// Sol creusé (`dirt`, `sand`, `gravel`, `clay`, `grass`, `rock`). Absent : celui que dit la
    /// couche peinte du terrain.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub soil: Option<String>,
    /// L'étendue porte les rivières du terrain : elles sont pleines au départ, et l'eau devenue
    /// régulière ne coûte plus que son dessin jusqu'à ce que quelque chose la dérange.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub river: bool,
}

impl LiquidFlow {
    fn default_cell() -> f32 {
        1.0
    }
    fn default_liquid() -> String {
        "water".to_owned()
    }
    fn default_roughness() -> f32 {
        0.03
    }

    /// Étendue vide de `size` mètres, prête à recevoir de l'eau.
    #[must_use]
    pub fn new(size: [f32; 2], cell: f32) -> Self {
        Self {
            size,
            cell,
            liquid: Self::default_liquid(),
            pools: Vec::new(),
            edges: [FlowEdge::Open; 4],
            roughness: Self::default_roughness(),
            yield_stress: 0.0,
            rain: 0.0,
            absorption: 0.0,
            erosion: 0.0,
            soil: None,
            river: false,
        }
    }
}

/// Source, tuyau percé ou pompe posée dans une étendue [`LiquidFlow`].
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LiquidSource {
    /// Débit (m³/s) : positif, elle verse ; négatif, elle pompe.
    pub rate: f32,
    /// Rayon où le liquide arrive ou part (m).
    #[serde(default = "LiquidSource::default_radius")]
    pub radius: f32,
    /// `false` : arrêtée.
    #[serde(default = "LiquidSource::default_open")]
    pub open: bool,
    /// Pompe : entité près de laquelle elle rejette, ou cuve qu'elle remplit. Absente : ce
    /// qu'elle aspire quitte le monde.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub into: Option<EntityId>,
    /// Le liquide sort en jet à cette vitesse (X, Y, Z en m/s) : robinet, tuyau percé, gouttière.
    /// Il tombe en gouttes, puis rejoint ce qu'il touche. Absent : il arrive droit au sol.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jet: Option<[f32; 3]>,
    /// Cuve percée d'où sort le jet : la hauteur du liquide au-dessus du trou donne le débit et
    /// la vitesse, `jet` seulement la direction.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<EntityId>,
    /// Liquide d'un jet (eau par défaut).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub liquid: Option<String>,
    /// Température d'un jet (°C) ; absente : celle où le liquide est connu. Un miel chaud coule
    /// bien plus vite qu'un miel froid.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub celsius: Option<f32>,
}

impl LiquidSource {
    /// Source de `rate` m³/s, ouverte.
    #[must_use]
    pub fn new(rate: f32) -> Self {
        Self {
            rate,
            radius: Self::default_radius(),
            open: true,
            into: None,
            jet: None,
            from: None,
            liquid: None,
            celsius: None,
        }
    }

    fn default_radius() -> f32 {
        0.5
    }
    fn default_open() -> bool {
        true
    }
}

/// Crue d'une source ([`LiquidSource`]) : son débit monte, tient, puis redescend. Retirée quand
/// elle est finie.
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LiquidSurge {
    /// Débit au plus fort (m³/s).
    pub peak: f32,
    /// Montée (s).
    #[serde(default = "LiquidSurge::default_rise")]
    pub rise: f32,
    /// Plus fort de la crue (s).
    #[serde(default = "LiquidSurge::default_hold")]
    pub hold: f32,
    /// Décrue (s).
    #[serde(default = "LiquidSurge::default_fall")]
    pub fall: f32,
    /// Combien de fois plus vite que nature la crue creuse et dépose : quelques minutes de jeu
    /// valent les heures d'une vraie crue.
    #[serde(default = "LiquidSurge::default_wear")]
    pub wear: f32,
    /// Temps passé depuis le début (s).
    #[serde(default)]
    pub age: f32,
}

impl LiquidSurge {
    fn default_rise() -> f32 {
        20.0
    }
    fn default_hold() -> f32 {
        60.0
    }
    fn default_fall() -> f32 {
        60.0
    }
    fn default_wear() -> f32 {
        60.0
    }

    /// Crue de `peak` m³/s, à la durée ordinaire.
    #[must_use]
    pub fn new(peak: f32) -> Self {
        Self {
            peak,
            rise: Self::default_rise(),
            hold: Self::default_hold(),
            fall: Self::default_fall(),
            wear: Self::default_wear(),
            age: 0.0,
        }
    }

    /// Débit du moment, pour une source qui donne `usual` d'habitude.
    #[must_use]
    pub fn rate(&self, usual: f32) -> f32 {
        let up = (self.age / self.rise.max(0.1)).min(1.0);
        let past = self.age - self.rise.max(0.1) - self.hold.max(0.0);
        let down = 1.0 - (past / self.fall.max(0.1)).clamp(0.0, 1.0);
        usual + (self.peak - usual) * up.min(down).max(0.0)
    }

    /// `true` quand la décrue est finie.
    #[must_use]
    pub fn is_over(&self) -> bool {
        self.age >= self.rise.max(0.1) + self.hold.max(0.0) + self.fall.max(0.1)
    }
}

/// Vanne ou barrage mobile : une plaque de `width` × `height` m debout sur le sol, dans le plan
/// X de son `Transform3d` (tourné autour de Y). Elle se lève : l'eau passe dessous.
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LiquidGate {
    /// Largeur (m).
    pub width: f32,
    /// Hauteur (m), à partir du `Transform3d`.
    pub height: f32,
    /// Ouverture, de 0 (fermée) à 1 (levée entièrement).
    #[serde(default)]
    pub opening: f32,
}
