//! Mécanique des liquides et des gaz : traînée d'un corps et écoulement dans un tube,
//! calculés depuis la densité et la viscosité, sans réglage.

use serde::Serialize;

use crate::{Library, Material, MatterError, Origin, Property, Sourced};

/// Perte de charge à l'entrée du tube (arête vive) plus l'énergie emportée par le jet.
const ENTRANCE_AND_EXIT: f64 = 1.5;
/// Nombre de Reynolds au-dessus duquel un écoulement en tube cesse d'être laminaire.
const LAMINAR_LIMIT: f64 = 2300.0;
/// Nombre de Reynolds au-dessus duquel il est pleinement turbulent.
const TURBULENT_LIMIT: f64 = 4000.0;

/// Ce que la physique lit d'un liquide ou d'un gaz.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Fluid {
    /// Identifiant dans la bibliothèque.
    pub id: String,
    /// Densité (kg/m³).
    pub density: f64,
    /// Viscosité dynamique (Pa.s).
    pub viscosity: Sourced,
    /// Température où cette viscosité a été mesurée (K).
    pub viscosity_kelvin: f64,
    /// Énergie d'activation de la viscosité (J/mol) ; 0 si inconnue : elle ne change pas alors avec
    /// la température.
    pub viscosity_activation: f64,
    /// Chaleur massique (J/(kg.K)) et émissivité, si elles sont connues.
    pub specific_heat: Option<f64>,
    pub emissivity: Option<f64>,
    /// Tension de surface (N/m), `None` si inconnue ou pour un gaz.
    pub surface_tension: Option<f64>,
    /// Contrainte sous laquelle il ne coule pas (Pa) : 0 pour un vrai liquide, 38 pour une boue.
    pub yield_stress: f64,
    /// Température où il coule (K) : celle de sa densité, 1 300 K et plus pour une lave.
    pub kelvin: f64,
}

impl Fluid {
    /// Viscosité (Pa.s) à `kelvin` : loi d'Arrhenius à partir de la mesure.
    #[must_use]
    pub fn viscosity_at(&self, kelvin: f64) -> f64 {
        const GAS: f64 = 8.314_462_6;
        let change = 1.0 / kelvin.max(1.0) - 1.0 / self.viscosity_kelvin;
        self.viscosity.value * (self.viscosity_activation / GAS * change).exp()
    }
}

impl Library {
    /// Fluide prêt pour la physique.
    ///
    /// Une viscosité jamais mesurée est remplacée par celle de l'eau et signalée par
    /// [`Origin::EngineDefault`].
    ///
    /// # Errors
    /// Matériau inconnu, solide, ou de densité inconnue.
    pub fn fluid(&self, name: &str) -> Result<Fluid, MatterError> {
        let material = self.material(name)?;
        if !material.is_liquid() && !material.is_gas() {
            return Err(MatterError::NotLiquid(material.name_fr.clone()));
        }
        let density = material
            .value(Property::Density)
            .ok_or_else(|| MatterError::Unknown {
                material: material.name_fr.clone(),
                property: Property::Density.label().to_owned(),
            })?;
        Ok(Fluid {
            id: material.id.clone(),
            density,
            viscosity: self.viscosity(material),
            viscosity_kelvin: (material.get(Property::Viscosity)).map_or(293.15, |q| q.temperature),
            viscosity_activation: material
                .value(Property::ViscosityActivation)
                .map_or(0.0, |kj| kj * 1000.0),
            specific_heat: material.value(Property::SpecificHeat),
            emissivity: material.value(Property::Emissivity),
            surface_tension: material.value(Property::SurfaceTension),
            yield_stress: material.value(Property::YieldStress).unwrap_or(0.0),
            kelvin: material
                .get(Property::Density)
                .map_or(293.15, |q| q.temperature),
        })
    }

    fn viscosity(&self, material: &Material) -> Sourced {
        const WATER: f64 = 1.0016e-3;
        match material.get(Property::Viscosity) {
            Some(q) => Sourced::new(q.value, Origin::Measured, q.source.clone()),
            None => Sourced::new(
                WATER,
                Origin::EngineDefault,
                "viscosité jamais mesurée : celle de l'eau",
            ),
        }
    }
}

/// Coefficient de traînée d'une sphère lisse selon le nombre de Reynolds, valable de
/// l'écoulement rampant (loi de Stokes, 24/Re) à 300 000 (Clift et Gauvin, 1971).
#[must_use]
pub fn drag_coefficient(reynolds: f64) -> f64 {
    let re = reynolds.max(1e-9);
    24.0 / re * (1.0 + 0.15 * re.powf(0.687)) + 0.42 / (1.0 + 42_500.0 * re.powf(-1.16))
}

/// Régime d'un écoulement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Regime {
    /// Rien ne coule.
    Still,
    /// Filets parallèles : le débit est inversement proportionnel à la viscosité.
    Laminar,
    /// Entre les deux.
    Transitional,
    /// Tourbillons : la viscosité compte peu.
    Turbulent,
}

/// Écoulement dans un tube.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct PipeFlow {
    /// Vitesse moyenne (m/s).
    pub speed: f64,
    /// Débit (m³/s).
    pub volume_per_second: f64,
    /// Nombre de Reynolds.
    pub reynolds: f64,
    /// Régime.
    pub regime: Regime,
}

/// Coefficient de Darcy à tout régime (Churchill, 1977), tube lisse : 64/Re en laminaire.
fn darcy(reynolds: f64) -> f64 {
    let re = reynolds.max(1e-12);
    let laminar = 8.0 / re;
    if re < 100.0 {
        // Les puissances 12 et 16 ci-dessous n'y changent rien et déborderaient.
        return 8.0 * laminar;
    }
    let a = (2.457 * ((7.0 / re).powf(0.9)).recip().ln()).powi(16);
    let b = (37_530.0 / re).powi(16);
    8.0 * (laminar.powi(12) + (a + b).powf(-1.5)).powf(1.0 / 12.0)
}

/// Écoulement d'un fluide poussé par `pressure` (Pa) dans un tube lisse de longueur `length`
/// et de diamètre `diameter` (m) : `pression = (f L/D + 1,5) ρ v²/2`.
///
/// En régime laminaire dans un tube long, c'est la loi de Poiseuille : à pression égale, deux
/// liquides coulent dans le rapport inverse de leurs viscosités.
#[must_use]
pub fn pipe_flow(
    density: f64,
    viscosity: f64,
    pressure: f64,
    length: f64,
    diameter: f64,
) -> PipeFlow {
    let still = PipeFlow {
        speed: 0.0,
        volume_per_second: 0.0,
        reynolds: 0.0,
        regime: Regime::Still,
    };
    let valid = [density, viscosity, pressure, diameter]
        .iter()
        .all(|v| v.is_finite() && *v > 0.0);
    if !valid {
        return still;
    }
    let loss = |speed: f64| {
        let reynolds = density * speed * diameter / viscosity;
        (darcy(reynolds) * length.max(0.0) / diameter + ENTRANCE_AND_EXIT) * density * speed * speed
            / 2.0
    };
    // La perte croît avec la vitesse, et la vitesse ne peut dépasser celle d'un orifice parfait.
    let mut low = 0.0;
    let mut high = (2.0 * pressure / (density * ENTRANCE_AND_EXIT)).sqrt();
    // Bissection sur les ordres de grandeur puis sur la valeur : exacte même pour la lave.
    for _ in 0..200 {
        let middle = if low == 0.0 {
            high * 0.5
        } else {
            f64::midpoint(low, high)
        };
        if loss(middle) > pressure {
            high = middle;
        } else {
            low = middle;
        }
        if high - low <= 1e-12 * high {
            break;
        }
    }
    let speed = f64::midpoint(low, high);
    let reynolds = density * speed * diameter / viscosity;
    PipeFlow {
        speed,
        volume_per_second: speed * std::f64::consts::PI * diameter * diameter / 4.0,
        reynolds,
        regime: if reynolds < LAMINAR_LIMIT {
            Regime::Laminar
        } else if reynolds < TURBULENT_LIMIT {
            Regime::Transitional
        } else {
            Regime::Turbulent
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_thin_tube_follows_poiseuille() {
        let (rho, mu, dp, l, d) = (998.2, 1.0016e-3, 500.0, 2.0, 1e-3);
        let flow = pipe_flow(rho, mu, dp, l, d);
        let poiseuille = std::f64::consts::PI * dp * d.powi(4) / (128.0 * mu * l);
        assert!((flow.volume_per_second / poiseuille - 1.0).abs() < 2e-3);
        assert_eq!(flow.regime, Regime::Laminar);
    }

    #[test]
    fn wide_short_tube_is_turbulent_and_close_to_torricelli() {
        let flow = pipe_flow(998.2, 1.0016e-3, 9810.0, 0.05, 0.05);
        assert_eq!(flow.regime, Regime::Turbulent);
        let torricelli = (2.0 * 9810.0_f64 / 998.2).sqrt();
        assert!(flow.speed > 0.7 * torricelli && flow.speed < torricelli);
    }

    #[test]
    fn drag_joins_stokes_and_newton() {
        assert!((drag_coefficient(1e-4) * 1e-4 / 24.0 - 1.0).abs() < 1e-3);
        assert!((0.38..0.5).contains(&drag_coefficient(1e5)));
        assert_eq!(
            pipe_flow(1000.0, 1e-3, 0.0, 1.0, 0.01).regime,
            Regime::Still
        );
    }
}
