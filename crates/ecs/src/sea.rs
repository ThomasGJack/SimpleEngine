//! Mer réelle (phase 196) : ce qui borne les vagues d'une étendue [`crate::Water`]. Leur hauteur
//! ne se règle pas, elle vient du vent de l'[`crate::Environment`] (crate `se_sea`).

use crate::component::Component;
use serde::{Deserialize, Serialize};

/// Mer réelle, sur la même entité que [`crate::Water`] : `wave_height` ne sert alors plus.
#[derive(Component, Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Sea {
    /// Distance d'eau libre au vent (km) : largeur du lac ou de la baie. Absente : le grand
    /// large.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fetch_km: Option<f32>,
    /// Heures depuis lesquelles le vent souffle au début de la partie. Absent : assez pour que
    /// la mer soit établie.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wind_hours: Option<f32>,
    /// Houles venues de tempêtes lointaines, comme un bulletin de mer les donne.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub swells: Vec<SeaTrain>,
}

/// Un train de vagues : hauteur significative (moyenne du tiers le plus haut), période du pic et
/// direction.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct SeaTrain {
    /// Hauteur significative (m).
    pub height: f32,
    /// Période du pic (s).
    pub period: f32,
    /// Direction (X, Z) où vont les vagues.
    pub toward: [f32; 2],
}

impl Default for SeaTrain {
    fn default() -> Self {
        Self {
            height: 0.0,
            period: 10.0,
            toward: [1.0, 0.0],
        }
    }
}

/// La mer à un instant : le vent qui la lève, et ce que le vent d'avant a laissé.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct SeaMoment {
    /// Vent à 10 m (X, Z), en m/s.
    pub wind: [f32; 2],
    /// Distance de vent équivalente (m).
    pub reach: f32,
    /// Mer d'un vent passé.
    pub old: SeaTrain,
}

/// État de la mer, tenu par le serveur : deux instants entre lesquels elle glisse. Les joueurs
/// ne reçoivent que lui et en déduisent toute la surface.
#[derive(Component, Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct SeaState {
    /// Mer à `start`.
    pub from: SeaMoment,
    /// Mer à `end`.
    pub to: SeaMoment,
    /// Début (s de l'horloge des vagues).
    pub start: f64,
    /// Fin.
    pub end: f64,
}
