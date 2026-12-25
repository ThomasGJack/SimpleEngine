//! Grandeurs réelles d'un liquide, telles que l'écoulement les lit.

use se_matter::Fluid;

/// Viscosité (Pa.s) selon la température.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Thickness {
    Constant(f32),
    /// `η = a · exp(e / RT)` (Arrhenius) : miel, huile, eau autour de l'ambiante.
    Arrhenius {
        /// Viscosité mesurée (Pa.s), et sa température (K).
        measured: f32,
        kelvin: f32,
        /// Énergie d'activation (J/mol).
        energy: f32,
    },
    /// `log₁₀ η = a + b / (T − c)` (Vogel, Fulcher et Tammann) : verres et laves.
    Vogel {
        a: f32,
        b: f32,
        c: f32,
    },
}

impl Thickness {
    /// Au-delà, le liquide est figé à l'échelle d'une partie (Pa.s).
    pub const SOLID: f32 = 1e6;

    #[must_use]
    pub fn at(self, kelvin: f32) -> f32 {
        let value = match self {
            Self::Constant(v) => v,
            Self::Arrhenius {
                measured,
                kelvin: known,
                energy,
            } => measured * (energy / 8.314_46 * (1.0 / kelvin.max(1.0) - 1.0 / known)).exp(),
            Self::Vogel { a, b, c } => {
                if kelvin <= c + 1.0 {
                    Self::SOLID
                } else {
                    10.0_f32.powf(a + b / (kelvin - c))
                }
            }
        };
        value.clamp(0.0, Self::SOLID)
    }
}

/// Refroidissement à l'air libre.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cooling {
    /// Chaleur massique (J/(kg.K)).
    pub heat: f32,
    /// Part du rayonnement d'un corps noir.
    pub emissivity: f32,
    /// Échange avec l'air (W/(m².K)).
    pub air: f32,
}

impl Cooling {
    /// Flux perdu par une surface à `kelvin` (W/m²).
    #[must_use]
    pub fn flux(&self, kelvin: f32, room: f32) -> f32 {
        let fourth = |t: f32| t.powi(4);
        5.670_374e-8 * self.emissivity * (fourth(kelvin) - fourth(room))
            + self.air * (kelvin - room)
    }
}

/// Liquide à faire couler.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Liquid {
    /// Masse volumique (kg/m³).
    pub density: f32,
    pub thickness: Thickness,
    /// Contrainte sous laquelle il ne coule pas (Pa).
    pub yield_stress: f32,
    /// Tension de surface (N/m).
    pub tension: f32,
    /// Angle de contact avec les parois (rad).
    pub contact: f32,
    /// Température à la sortie du bec (K).
    pub kelvin: f32,
    pub cooling: Option<Cooling>,
}

/// Température (K) au-dessus de laquelle le refroidissement est calculé, et échange avec l'air
/// d'une surface brûlante (W/(m².K)).
const HOT: f32 = 500.0;
const AIR: f32 = 30.0;

impl Liquid {
    /// Le liquide `fluid` de la bibliothèque, à `kelvin` ou à sa température habituelle.
    #[must_use]
    pub fn of(fluid: &Fluid, kelvin: Option<f32>) -> Self {
        let kelvin = kelvin.unwrap_or(fluid.kelvin as f32);
        // Seul un liquide brûlant refroidit assez vite pour que cela se voie.
        let heat = fluid.specific_heat.filter(|_| kelvin > HOT);
        Self {
            density: fluid.density as f32,
            thickness: Thickness::Arrhenius {
                measured: fluid.viscosity.value as f32,
                kelvin: fluid.viscosity_kelvin as f32,
                energy: fluid.viscosity_activation as f32,
            },
            yield_stress: fluid.yield_stress as f32,
            tension: fluid.surface_tension.unwrap_or(0.05) as f32,
            contact: 0.8,
            kelvin,
            cooling: heat.map(|heat| Cooling {
                heat: heat as f32,
                emissivity: fluid.emissivity.unwrap_or(0.9) as f32,
                air: AIR,
            }),
        }
    }
}
