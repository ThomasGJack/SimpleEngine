//! Chaleur et combustion : profil d'un matériau et lois qui servent à la simulation (phase 154).

use serde::Serialize;

use crate::{Library, Material, MatterError, Origin, Property, Sourced};

/// Constante de Stefan-Boltzmann (W/(m².K⁴)).
pub const STEFAN_BOLTZMANN: f64 = 5.670_374_419e-8;
/// Zéro Celsius en kelvins.
pub const CELSIUS: f64 = 273.15;
/// Chaleur dégagée par kilogramme d'oxygène consommé (J/kg), presque la même pour tous les
/// combustibles organiques (Huggett, 1980 ; 13,1 MJ/kg d'après le Wood Handbook).
pub const HEAT_PER_OXYGEN: f64 = 13.1e6;
/// Part d'oxygène de l'air libre (en volume).
pub const AIR_OXYGEN: f64 = 0.2095;
/// Humidité du bois sec à l'air (masse d'eau par masse de bois sec).
const WOOD_MOISTURE: f64 = 0.10;

/// Ce qu'il faut pour brûler.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Fuel {
    /// Température (K) d'allumage par une flamme voisine : surface d'un solide, point d'éclair
    /// d'un liquide.
    pub ignition: Sourced,
    /// Température (K) où il s'allume seul, sans flamme.
    pub autoignition: Sourced,
    /// Chaleur dégagée (J/kg).
    pub combustion: Sourced,
    /// Chaleur à fournir pour le changer en gaz (J/kg).
    pub gasification: Sourced,
    /// Part de la masse qui ne brûle pas (charbon, cendre).
    pub residue: Sourced,
    /// Suie (kg par kg brûlé).
    pub soot: Sourced,
    /// Part de la chaleur des flammes rayonnée.
    pub radiant: Sourced,
}

/// Profil thermique d'un matériau, toujours complet : chaque nombre dit d'où il vient.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Thermal {
    /// Identifiant du matériau.
    pub id: String,
    /// Densité (kg/m³).
    pub density: f64,
    /// Capacité thermique (J/(kg.K)).
    pub specific_heat: Sourced,
    /// Conductivité (W/(m.K)).
    pub conductivity: Sourced,
    /// Émissivité infrarouge.
    pub emissivity: Sourced,
    /// Point de fusion (K), `None` s'il ne fond pas ou n'est pas connu.
    pub melting: Option<f64>,
    /// Chaleur latente de fusion (J/kg).
    pub fusion: Sourced,
    /// Point d'ébullition (K).
    pub boiling: Option<f64>,
    /// Chaleur latente de vaporisation (J/kg).
    pub vaporization: Sourced,
    /// Combustible ; `None` : ne brûle pas.
    pub fuel: Option<Fuel>,
    /// Eau contenue dans la matière à l'air libre (kg par kg).
    pub moisture: f64,
    /// Comment la résistance baisse quand la matière chauffe.
    pub weakening: Weakening,
}

/// Perte de résistance à chaud.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Weakening {
    /// Acier : facteurs de l'Eurocode 3 (EN 1993-1-2, table 3.1).
    Steel,
    /// Béton et pierre : facteurs de l'Eurocode 2 (EN 1992-1-2, granulats siliceux).
    Concrete,
    /// Autre métal : proportionnelle au chemin vers le point de fusion.
    Metal,
    /// Le reste perd sa résistance avec sa matière.
    Burning,
}

const STEEL: [(f64, f64); 12] = [
    (20.0, 1.0),
    (400.0, 1.0),
    (500.0, 0.78),
    (600.0, 0.47),
    (700.0, 0.23),
    (800.0, 0.11),
    (900.0, 0.06),
    (1000.0, 0.04),
    (1100.0, 0.02),
    (1200.0, 0.0),
    (1300.0, 0.0),
    (1400.0, 0.0),
];
const CONCRETE: [(f64, f64); 12] = [
    (20.0, 1.0),
    (100.0, 1.0),
    (200.0, 0.95),
    (300.0, 0.85),
    (400.0, 0.75),
    (500.0, 0.60),
    (600.0, 0.45),
    (700.0, 0.30),
    (800.0, 0.15),
    (900.0, 0.08),
    (1000.0, 0.04),
    (1200.0, 0.0),
];

fn table(rows: &[(f64, f64)], x: f64) -> f64 {
    let first = rows.first().map_or(1.0, |r| r.1);
    let last = rows.last().map_or(0.0, |r| r.1);
    if rows.first().is_some_and(|r| x <= r.0) {
        return first;
    }
    rows.windows(2).find(|w| x <= w[1].0).map_or(last, |w| {
        let t = (x - w[0].0) / (w[1].0 - w[0].0);
        w[0].1 + t * (w[1].1 - w[0].1)
    })
}

impl Thermal {
    /// Part de la résistance à froid qui reste à `kelvin` (0 à 1), sans compter la matière brûlée.
    #[must_use]
    pub fn strength(&self, kelvin: f64) -> f64 {
        let celsius = kelvin - CELSIUS;
        match self.weakening {
            Weakening::Steel => table(&STEEL, celsius),
            Weakening::Concrete => table(&CONCRETE, celsius),
            Weakening::Metal => self.melting.map_or(1.0, |melting| {
                let cold = 293.15_f64.min(melting * 0.5);
                (1.0 - (kelvin - cold) / (melting - cold)).clamp(0.0, 1.0)
            }),
            Weakening::Burning => 1.0,
        }
    }

    /// Diffusivité thermique (m²/s) : vitesse à laquelle la chaleur avance.
    #[must_use]
    pub fn diffusivity(&self) -> f64 {
        self.conductivity.value / (self.density * self.specific_heat.value)
    }

    /// Chaleur massique (J/kg) à `kelvin`, comptée depuis 0 K ; au point de fusion, solide.
    #[must_use]
    pub fn enthalpy(&self, kelvin: f64) -> f64 {
        let latent = match self.melting {
            Some(melting) if kelvin > melting => self.fusion.value,
            _ => 0.0,
        };
        self.specific_heat.value * kelvin + latent
    }

    /// Température (K) et part fondue (0 à 1) pour une chaleur massique (J/kg).
    #[must_use]
    pub fn state(&self, enthalpy: f64) -> (f64, f64) {
        let c = self.specific_heat.value;
        let Some(melting) = self.melting else {
            return (enthalpy / c, 0.0);
        };
        let excess = enthalpy - c * melting;
        if excess <= 0.0 {
            (enthalpy / c, 0.0)
        } else if excess < self.fusion.value {
            (melting, excess / self.fusion.value)
        } else {
            ((enthalpy - self.fusion.value) / c, 1.0)
        }
    }
}

/// Valeurs d'une classe quand rien n'a été mesuré sur le matériau même :
/// allumage (K), chaleur (MJ/kg), gazéification (MJ/kg), résidu, suie.
fn fuel_class(m: &Material) -> Option<(&'static str, [f64; 5])> {
    const CELLULOSE: (&str, [f64; 5]) = ("coton et bois", [579.0, 14.5, 3.22, 0.2, 0.019]);
    const POLYMER: (&str, [f64; 5]) = ("plastiques courants", [650.0, 25.0, 2.2, 0.05, 0.1]);
    const OIL: (&str, [f64; 5]) = ("gazole", [330.0, 42.0, 0.28, 0.0, 0.1]);
    const EDIBLE: (&str, [f64; 5]) = ("huile de colza", [600.0, 37.0, 0.6, 0.0, 0.05]);
    const VEGETABLE: [&str; 5] = [
        "corn_oil",
        "olive_oil",
        "rapeseed_oil",
        "soybean_oil",
        "sunflower_oil",
    ];
    if (m.is_liquid() || m.is_gas()) && m.value(Property::BoilingPoint).is_some_and(|t| t < 260.0) {
        // Gaz liquéfié : il s'allume dès qu'il s'évapore.
        return m
            .value(Property::HeatOfCombustion)
            .map(|_| ("gaz liquéfiés", [200.0, 45.0, 0.45, 0.0, 0.05]));
    }
    let mineral = ["mineral_wool", "glass_wool", "asbestos"];
    if mineral.contains(&m.id.as_str()) {
        return None;
    }
    if ["wood", "paper", "textile", "leather"].contains(&m.family.as_str())
        || m.id.starts_with("coal_")
    {
        Some(CELLULOSE)
    } else if ["plastic", "rubber"].contains(&m.family.as_str())
        || ["bitumen", "wax"].contains(&m.id.as_str())
    {
        Some(POLYMER)
    } else if VEGETABLE.contains(&m.id.as_str()) {
        Some(EDIBLE)
    } else if m.is_liquid() && (m.is("oil") || m.is("hydrocarbon")) {
        Some(OIL)
    } else {
        // Un corps qui brûle a au moins un pouvoir calorifique mesuré.
        m.value(Property::HeatOfCombustion)
            .map(|_| ("alcools et solvants", [330.0, 30.0, 0.5, 0.0, 0.03]))
    }
}

impl Library {
    /// Profil thermique d'un matériau.
    ///
    /// # Errors
    /// Matériau inconnu.
    pub fn thermal(&self, name: &str) -> Result<Thermal, MatterError> {
        let m = self.material(name)?;
        let density = match m.value(Property::Density) {
            Some(density) => density,
            // Un rideau de 0,5 kg/m² épais de 2 mm.
            None if m.family == "textile" => 250.0,
            None => self.physics(m, false).density.value,
        };
        let metal = m.family == "metal" || m.is("liquid_metal");
        let steel = metal && (m.is("steel") || m.is("iron") || m.is("cast_iron"));
        let measured = |p: Property, factor: f64| {
            m.get(p)
                .map(|q| Sourced::new(q.value * factor, Origin::Measured, q.source.clone()))
        };
        let or = |p: Property, factor: f64, value: f64, why: &str| {
            measured(p, factor).unwrap_or_else(|| Sourced::new(value, Origin::Estimated, why))
        };
        let (heat, conduction) = if metal {
            (450.0, 50.0)
        } else if m.is_liquid() {
            (2000.0, 0.15)
        } else if m.is_gas() {
            (1000.0, 0.025)
        } else {
            (1300.0, if density < 300.0 { 0.04 } else { 0.2 })
        };
        let melting = m
            .value(Property::MeltingPoint)
            .or_else(|| (m.family == "ice").then_some(CELSIUS))
            .or_else(|| steel.then_some(1790.0));
        let fuel = fuel_class(m).map(
            |(class, [ignition, combustion, gasification, residue, soot])| {
                let why = format!("valeur de la classe « {class} »");
                let autoignition = if m.is_liquid() || m.is_gas() {
                    or(Property::IgnitionTemperature, 1.0, 520.0, &why)
                } else {
                    Sourced::new(
                        873.15,
                        Origin::Measured,
                        "usda-fire : cellulose sans flamme pilote, environ 600 °C",
                    )
                };
                let pilot = if m.is_liquid() {
                    or(Property::FlashPoint, 1.0, ignition, &why)
                } else {
                    or(Property::IgnitionTemperature, 1.0, ignition, &why)
                };
                let latent = if m.is_liquid() {
                    Property::HeatOfVaporization
                } else {
                    Property::HeatOfGasification
                };
                Fuel {
                    ignition: pilot,
                    autoignition,
                    combustion: or(Property::HeatOfCombustion, 1e6, combustion * 1e6, &why),
                    gasification: or(
                        latent,
                        if m.is_liquid() { 1e3 } else { 1e6 },
                        gasification * 1e6,
                        &why,
                    ),
                    residue: or(Property::CharYield, 1.0, residue, &why),
                    soot: or(Property::SootYield, 1.0, soot, &why),
                    radiant: or(
                        Property::RadiantFraction,
                        1.0,
                        0.3,
                        "feux de nappe : 0,25 à 0,35",
                    ),
                }
            },
        );
        Ok(Thermal {
            id: m.id.clone(),
            density,
            specific_heat: or(Property::SpecificHeat, 1.0, heat, "matières voisines"),
            conductivity: or(
                Property::ThermalConductivity,
                1.0,
                conduction,
                "matières voisines",
            ),
            emissivity: or(
                Property::Emissivity,
                1.0,
                if metal { 0.7 } else { 0.9 },
                if metal {
                    "métal oxydé, comme dans l'Eurocode 3"
                } else {
                    "la plupart des matières non métalliques"
                },
            ),
            melting,
            fusion: or(
                Property::HeatOfFusion,
                1e3,
                if m.family == "ice" {
                    333_600.0
                } else {
                    247_000.0
                },
                if m.family == "ice" { "glace" } else { "fer" },
            ),
            boiling: m.value(Property::BoilingPoint),
            vaporization: or(Property::HeatOfVaporization, 1e3, 1e6, "matières voisines"),
            fuel,
            moisture: if m.family == "wood" {
                WOOD_MOISTURE
            } else {
                0.0
            },
            weakening: if steel {
                Weakening::Steel
            } else if metal {
                Weakening::Metal
            } else if ["concrete", "stone", "ceramic"].contains(&m.family.as_str()) {
                Weakening::Concrete
            } else {
                Weakening::Burning
            },
        })
    }
}

/// Hauteur moyenne des flammes (m) d'un feu de `power` W et de diamètre `diameter`
/// (corrélation de Heskestad, 1983).
#[must_use]
pub fn flame_height(power: f64, diameter: f64) -> f64 {
    (0.235 * (power.max(0.0) / 1000.0).powf(0.4) - 1.02 * diameter).max(0.0)
}

/// Convection naturelle (W/(m².K)) d'une surface dans l'air, écart `delta` en kelvins, plus le
/// vent (m/s).
#[must_use]
pub fn air_convection(delta: f64, wind: f64) -> f64 {
    1.31 * delta.abs().cbrt() + 3.8 * wind.max(0.0) + 1.0
}

/// Couleur (sRVB linéaire, luminance 1) et luminance (cd/m²) d'un corps noir.
///
/// Loi de Planck pesée par l'œil standard CIE 1931 (approximation de Wyman et al., 2013).
#[must_use]
pub fn blackbody(kelvin: f64) -> ([f32; 3], f64) {
    const C1: f64 = 1.191_042_972e-16;
    const C2: f64 = 1.438_776_877e-2;
    if kelvin < 500.0 {
        return ([0.0; 3], 0.0);
    }
    let bell = |x: f64, center: f64, low: f64, high: f64| {
        let width = if x < center { low } else { high };
        (-0.5 * ((x - center) / width).powi(2)).exp()
    };
    let mut xyz = [0.0_f64; 3];
    for i in 0..=80 {
        let nm = 380.0 + 5.0 * f64::from(i);
        let w = nm * 1e-9;
        let radiance = C1 / w.powi(5) / ((C2 / (w * kelvin)).exp() - 1.0) * 5e-9;
        xyz[0] += radiance
            * (1.056 * bell(nm, 599.8, 37.9, 31.0) + 0.362 * bell(nm, 442.0, 16.0, 26.7)
                - 0.065 * bell(nm, 501.1, 20.4, 26.2));
        xyz[1] +=
            radiance * (0.821 * bell(nm, 568.8, 46.9, 40.5) + 0.286 * bell(nm, 530.9, 16.3, 31.1));
        xyz[2] +=
            radiance * (1.217 * bell(nm, 437.0, 11.8, 36.0) + 0.681 * bell(nm, 459.0, 26.0, 13.8));
    }
    let [x, y, z] = xyz;
    let luminance = 683.0 * y;
    let rgb = [
        3.2406 * x - 1.5372 * y - 0.4986 * z,
        -0.9689 * x + 1.8758 * y + 0.0415 * z,
        0.0557 * x - 0.2040 * y + 1.0570 * z,
    ];
    (rgb.map(|c| (c / y).max(0.0) as f32), luminance)
}
