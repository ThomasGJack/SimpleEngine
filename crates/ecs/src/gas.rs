//! Phase 156 : gaz enfermés, ouvertures, tuyaux et vérins.

use bevy_ecs::component::Component;
use serde::{Deserialize, Serialize};

use crate::EntityId;

/// Un gaz dans un volume.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GasPart {
    /// Gaz de la bibliothèque `se_matter` (`air`, `helium_gas`, `propane`).
    pub gas: String,
    /// Masse (kg), partie liquéfiée comprise.
    pub mass: f64,
}

/// Forme d'un volume de gaz : elle donne sa contenance et l'effort dans ses parois.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GasShape {
    /// Pièce, cabine, caisse.
    #[default]
    Box,
    /// Bouteille, cuve : cylindre debout (axe Y).
    Cylinder,
    /// Ballon, sphère.
    Sphere,
}

impl GasShape {
    /// Nom dans les fichiers et les outils.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Box => "box",
            Self::Cylinder => "cylinder",
            Self::Sphere => "sphere",
        }
    }
}

/// Paroi d'un volume : sa matière et son épaisseur décident quand elle cède.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GasShell {
    /// Matériau de la bibliothèque (`steel`, `glass`, `rubber`).
    pub material: String,
    /// Épaisseur (m).
    pub thickness: f32,
    /// Température (K) d'une paroi chauffée par un feu ; absente : celle de l'air autour.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f32>,
}

/// Charge explosive : elle part au premier tick de jeu, puis ce composant disparaît.
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GasBlast {
    /// Masse de TNT de même énergie (kg).
    pub tnt: f32,
    /// L'objet entier disparaît une fois la boule de feu éteinte : une charge seule, sans rien
    /// d'autre à garder.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub vanish: bool,
}

/// Flamme qui parcourt un mélange de gaz et d'air.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GasFlame {
    /// Part du combustible déjà brûlée (0 à 1).
    pub burnt: f64,
    /// Part de la chaleur qui chauffe les gaz ; le reste les casse (très haute température).
    pub yield_share: f64,
    /// Température (K) des gaz brûlés divisée par celle des gaz frais.
    pub expansion: f64,
}

/// Gaz enfermé : pièce, réservoir, cabine ou ballon, centré sur le `Transform3d`.
///
/// ```json
/// "GasVolume": { "size": [4, 2.5, 5], "contents": [ { "gas": "air", "mass": 60.2 } ] }
/// ```
///
/// La pression se déduit de la masse, de la température et de la place ; `pressure` ne sert
/// qu'à la lire.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GasVolume {
    /// Taille intérieure X, Y, Z (m) ; l'échelle du `Transform3d` n'y change rien. Pour un
    /// ballon : une fois plein.
    pub size: [f32; 3],
    /// Forme.
    #[serde(default)]
    pub shape: GasShape,
    /// Gaz présents.
    #[serde(default)]
    pub contents: Vec<GasPart>,
    /// Température (K).
    #[serde(default = "GasVolume::room")]
    pub temperature: f64,
    /// Puissance de chauffage du gaz (W) ; négative : il est refroidi.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub heating: f32,
    /// Calorifugé : aucun échange de chaleur par les parois.
    #[serde(default, skip_serializing_if = "is_false")]
    pub insulated: bool,
    /// Paroi ; absente : elle ne cède jamais.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shell: Option<GasShell>,
    /// Enveloppe souple : elle se gonfle à la pression de dehors jusqu'à sa taille pleine.
    #[serde(default, skip_serializing_if = "is_false")]
    pub flexible: bool,
    /// Pression absolue (Pa), écrite par la simulation.
    #[serde(default, skip_serializing_if = "is_zero64")]
    pub pressure: f64,
    /// La paroi a cédé : le volume est ouvert à l'air de dehors.
    #[serde(default, skip_serializing_if = "is_false")]
    pub burst: bool,
    /// Combustion en cours.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flame: Option<GasFlame>,
}

fn is_zero(v: &f32) -> bool {
    *v == 0.0
}
fn is_zero64(v: &f64) -> bool {
    *v == 0.0
}
fn is_false(v: &bool) -> bool {
    !*v
}

impl GasVolume {
    fn room() -> f64 {
        293.15
    }

    /// Volume vide de cette taille, à 20 °C.
    #[must_use]
    pub fn new(shape: GasShape, size: [f32; 3]) -> Self {
        Self {
            size,
            shape,
            contents: Vec::new(),
            temperature: Self::room(),
            heating: 0.0,
            insulated: false,
            shell: None,
            flexible: false,
            pressure: 0.0,
            burst: false,
            flame: None,
        }
    }

    /// Contenance (m³).
    #[must_use]
    pub fn capacity(&self) -> f64 {
        let box_volume: f64 = self.size.iter().map(|v| f64::from(*v)).product();
        box_volume
            * match self.shape {
                GasShape::Box => 1.0,
                GasShape::Cylinder => std::f64::consts::FRAC_PI_4,
                GasShape::Sphere => std::f64::consts::FRAC_PI_6,
            }
    }

    /// Surface des parois (m²).
    #[must_use]
    pub fn area(&self) -> f64 {
        let [x, y, z] = self.size.map(f64::from);
        match self.shape {
            GasShape::Box => 2.0 * (x * y + y * z + z * x),
            GasShape::Cylinder => {
                let d = f64::midpoint(x, z);
                std::f64::consts::PI * d * (y + d / 2.0)
            }
            GasShape::Sphere => std::f64::consts::PI * ((x + y + z) / 3.0).powi(2),
        }
    }

    /// Masse de gaz (kg).
    #[must_use]
    pub fn mass(&self) -> f64 {
        self.contents.iter().map(|p| p.mass).sum()
    }
}

/// Pompe, compresseur ou ventilateur dans un tuyau.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GasPump {
    /// Volume aspiré par seconde (m³/s).
    pub flow: f32,
    /// Écart de pression (Pa) qu'elle ne dépasse pas.
    pub max_pressure: f32,
    /// En marche.
    #[serde(default = "yes")]
    pub on: bool,
}

fn yes() -> bool {
    true
}

/// Trou, porte, tuyau, vanne ou pompe entre deux volumes. Le `Transform3d` place l'ouverture ;
/// son axe +Z va de `from` vers `to`.
///
/// ```json
/// "GasLink": { "from": 4, "to": 7, "diameter": 0.02, "length": 3 }
/// ```
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GasLink {
    /// Volume de départ ; absent : l'air autour de l'ouverture.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<EntityId>,
    /// Volume d'arrivée ; absent : l'air autour de l'ouverture, celui de la pièce où elle se
    /// trouve ou l'air libre.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<EntityId>,
    /// Diamètre (m).
    pub diameter: f32,
    /// Longueur (m) ; 0 : un simple trou.
    #[serde(default)]
    pub length: f32,
    /// Ouverture de la vanne, de 0 (fermée) à 1.
    #[serde(default = "full")]
    pub open: f32,
    /// Clapet : le gaz ne revient jamais en arrière.
    #[serde(default, skip_serializing_if = "is_false")]
    pub one_way: bool,
    /// Pompe.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pump: Option<GasPump>,
}

fn full() -> f32 {
    1.0
}

/// Tige de vérin. Elle est portée par l'objet mobile, à côté d'une glissière (`Joints3d`) qui
/// donne son axe, sa course et le corps du vérin.
///
/// Trois montages : un gaz (`chamber`), l'air d'un réseau (`pressure`), l'huile d'une pompe
/// (`pressure` et `flow`).
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GasPiston {
    /// Diamètre du piston (m).
    pub diameter: f32,
    /// Diamètre de la tige (m) : en rentrant, elle prend de la place au fluide.
    #[serde(default)]
    pub rod: f32,
    /// Course (m).
    pub stroke: f32,
    /// Volume de gaz qui pousse le piston ; il s'agrandit quand la tige sort.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chamber: Option<EntityId>,
    /// Pression du réseau ou de la pompe (Pa, au-dessus de l'air).
    #[serde(default)]
    pub pressure: f32,
    /// Débit de la pompe hydraulique (m³/s) : il fixe la vitesse. Absent : de l'air comprimé.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flow: Option<f32>,
    /// Commande : 1 sort la tige, −1 la rentre, 0 la relâche (huile : elle reste bloquée).
    #[serde(default = "full")]
    pub drive: f32,
    /// Force (N) sur la tige, écrite par la simulation.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub force: f32,
}

impl GasPiston {
    /// Surface poussée (m²) quand la tige sort, ou rentre.
    #[must_use]
    pub fn area(&self, out: bool) -> f64 {
        let square = |d: f32| std::f64::consts::FRAC_PI_4 * f64::from(d) * f64::from(d);
        square(self.diameter) - if out { 0.0 } else { square(self.rod) }
    }
}
