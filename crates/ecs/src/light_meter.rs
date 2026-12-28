//! Phase 186 : demandes et lectures du luxmètre, entre ceux qui mesurent (éditeur, outils MCP,
//! scripts Luau) et le rendu qui sait suivre la lumière.
//!
//! Une demande attend dans [`LightMeter`] ; le rendu la prend, mesure et pose le relevé. Sans
//! demande, rien ne tourne.

use std::collections::BTreeMap;

use crate::prelude::Resource;
use crate::world::World;
use serde::{Deserialize, Serialize};

/// Ce qu'il faut mesurer.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LightProbeRequest {
    /// Point visé (m, dans le monde). Ignoré avec `object`.
    pub at: [f32; 3],
    /// Identifiant de l'objet sur lequel poser le luxmètre, au milieu de son dessus.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub object: Option<u64>,
    /// Direction vers laquelle le capteur est tourné, posé en `at`. Absente : le luxmètre se pose
    /// sur la première surface vue de `eye` vers `at`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub normal: Option<[f32; 3]>,
    /// Place de l'œil. Absente : la caméra de la scène.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eye: Option<[f32; 3]>,
}

/// Lecture du luxmètre et du luminancemètre.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LightReading {
    /// Point mesuré (m, dans le monde).
    pub position: [f32; 3],
    /// Direction vers laquelle la surface est tournée.
    pub normal: [f32; 3],
    /// Lumière reçue (lux).
    pub lux: f32,
    /// Part venue tout droit du soleil, du ciel et des lampes (lux).
    pub direct_lux: f32,
    /// Part venue après un rebond ou plus (lux).
    pub bounce_lux: f32,
    /// Lumière renvoyée vers l'œil (cd/m²).
    pub luminance: f32,
    /// Couleur de la lumière reçue (rouge, vert, bleu ; la plus forte vaut 1).
    pub color: [f32; 3],
    /// Incertitude de `lux` (erreur type, lux).
    pub uncertainty: f32,
}

/// Luxmètre : demandes en attente et derniers relevés, par nom.
#[derive(Resource, Debug, Clone, Default, PartialEq)]
pub struct LightMeter {
    /// Mesures demandées.
    pub wanted: BTreeMap<String, LightProbeRequest>,
    /// Derniers relevés, ou pourquoi la mesure est impossible.
    pub read: BTreeMap<String, Result<LightReading, String>>,
}

impl LightMeter {
    /// Relevés gardés au plus : au-delà, une demande nouvelle est refusée.
    pub const MOST: usize = 64;

    /// Demande une mesure sous le nom `name` ; l'ancien relevé reste lisible en attendant.
    ///
    /// # Errors
    /// Trop de mesures différentes, ou nombre invalide.
    pub fn ask(&mut self, name: &str, request: LightProbeRequest) -> Result<(), String> {
        let numbers = [Some(request.at), request.normal, request.eye];
        if !numbers.iter().flatten().flatten().all(|v| v.is_finite()) {
            return Err("position, normale ou œil invalide : trois nombres finis attendus".into());
        }
        if (request.normal).is_some_and(|n| n.iter().all(|v| v.abs() < 1e-6)) {
            return Err("normale nulle : donner une direction, par exemple [0, 1, 0]".into());
        }
        let known = self.wanted.contains_key(name) || self.read.contains_key(name);
        if !known && self.wanted.len() + self.read.len() >= Self::MOST {
            return Err(format!(
                "{} mesures au plus à la fois ; réutiliser un nom : {}",
                Self::MOST,
                self.read
                    .keys()
                    .take(8)
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        self.wanted.insert(name.to_owned(), request);
        Ok(())
    }

    /// Vrai si une mesure attend dans ce monde.
    #[must_use]
    pub fn waiting(world: &World) -> bool {
        (world.get_resource::<Self>()).is_some_and(|m| !m.wanted.is_empty())
    }

    /// Répond `why` à toutes les demandes en attente.
    pub fn give_up(&mut self, why: &str) {
        let names = std::mem::take(&mut self.wanted).into_keys();
        self.read
            .extend(names.map(|name| (name, Err(why.to_owned()))));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_meter_refuses_what_it_cannot_measure() {
        let mut meter = LightMeter::default();
        let on = |normal| LightProbeRequest {
            normal: Some(normal),
            ..LightProbeRequest::default()
        };
        assert!(meter.ask("a", on([0.0; 3])).unwrap_err().contains("nulle"));
        assert!(meter.ask("a", on([f32::NAN, 0.0, 0.0])).is_err());
        for i in 0..LightMeter::MOST {
            meter.ask(&i.to_string(), on([0.0, 1.0, 0.0])).unwrap();
        }
        assert!(meter.ask("a", on([0.0, 1.0, 0.0])).is_err());
        meter.ask("3", on([1.0, 0.0, 0.0])).unwrap();
    }
}
