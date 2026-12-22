//! Phase 155 : comment une matière conduit le courant.

use crate::{Library, MatterError, Property, Sourced, Thermal};

/// Résistivité (Ω·m) sous laquelle une matière solide conduit assez pour être dangereuse.
pub const CONDUCTS: f64 = 1e-3;

/// Matière traversée par un courant.
#[derive(Debug, Clone, PartialEq)]
pub struct Conductor {
    /// Résistivité à 20 °C (Ω·m).
    pub resistivity: f64,
    /// Hausse relative de la résistivité par kelvin.
    pub coefficient: Sourced,
    /// Densité, chaleur massique et point de fusion.
    pub thermal: Thermal,
}

impl Conductor {
    /// Résistivité (Ω·m) à `kelvin`.
    #[must_use]
    pub fn at(&self, kelvin: f64) -> f64 {
        let change = 1.0 + self.coefficient.value * (kelvin - 293.15);
        self.resistivity * change.max(0.05)
    }

    /// Résistance (Ω) d'un fil de `length` mètres et de `section` mm² à `kelvin`.
    #[must_use]
    pub fn wire(&self, length: f64, section: f64, kelvin: f64) -> f64 {
        self.at(kelvin) * length / (section * 1e-6)
    }

    /// `true` : un métal ou assimilé, pas un isolant ni un liquide.
    #[must_use]
    pub fn conducts(&self) -> bool {
        self.resistivity < CONDUCTS
    }
}

/// Résistance (Ω) d'une électrode de rayon `radius` (m) plongée dans un milieu de `resistivity`
/// (Ω·m) : le courant s'en éloigne dans toutes les directions.
#[must_use]
pub fn electrode(resistivity: f64, radius: f64) -> f64 {
    resistivity / (4.0 * std::f64::consts::PI * radius)
}

impl Library {
    /// Conduction électrique de `name`.
    ///
    /// # Errors
    /// Matériau inconnu, ou résistivité absente des sources : elle n'est jamais devinée.
    pub fn conductor(&self, name: &str) -> Result<Conductor, MatterError> {
        let material = self.material(name)?;
        let Some(resistivity) = material.value(Property::ElectricalResistivity) else {
            return Err(MatterError::data(
                &material.id,
                format!(
                    "résistivité inconnue pour « {} » ; essayez cuivre, aluminium, acier, argent ou or",
                    material.name_fr
                ),
            ));
        };
        let coefficient = material
            .get(Property::ResistivityTemperatureCoefficient)
            .map_or_else(
                || {
                    Sourced::new(
                        0.0,
                        crate::Origin::Estimated,
                        "inconnu : résistivité supposée constante",
                    )
                },
                |q| Sourced::new(q.value, crate::Origin::Measured, q.source.clone()),
            );
        Ok(Conductor {
            resistivity,
            coefficient,
            thermal: self.thermal(name)?,
        })
    }

    /// `true` : attiré par un aimant : fer, fonte, nickel, cobalt et aciers, sauf les inox
    /// austénitiques (304, 316).
    #[must_use]
    pub fn is_magnetic(&self, name: &str) -> bool {
        self.material(name).is_ok_and(|m| {
            ["iron", "cast_iron", "nickel", "cobalt"].contains(&m.id.as_str())
                || m.is("cast_iron")
                || (m.is("steel")
                    && (!m.is("stainless_steel") || m.id.starts_with("stainless_steel_4")))
        })
    }
}
