//! Gaz réels (phase 156) : pression d'un mélange, condensation et combustion.
//!
//! - Pression : équation de Peng et Robinson (1976), avec ses règles de mélange. Comparée aux
//!   tables de référence, elle suit un gaz chauffé à volume constant à moins de 2 % jusqu'à
//!   200 bars (100 pour le méthane) ; le gaz parfait s'en écarte alors de 15 %.
//! - Condensation : pression de vapeur saturante de Lee et Kesler (1975), volume du liquide de
//!   Rackett. Une bouteille de propane à 20 °C reste ainsi à 8 bars tant qu'il y a du liquide.
//! - Combustion : à volume constant, avec la dissociation du CO₂ et de l'eau au-dessus de 2000 K.

use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};

use serde::{Deserialize, Serialize};

use crate::{Library, MatterError, Property};

/// Constante des gaz parfaits (J/(mol.K)).
pub const GAS_CONSTANT: f64 = 8.314_462_618;
/// Part d'oxygène dans l'air, en volume.
pub const AIR_OXYGEN_SHARE: f64 = 0.2095;
/// Le reste de l'air : azote et argon.
const AIR_REST: [(&str, f64); 2] = [("nitrogen_gas", 0.7812), ("argon_gas", 0.0093)];
/// Sous cette part d'oxygène, aucun mélange ne brûle.
const LEAST_OXYGEN: f64 = 0.10;
/// Raideur d'un liquide sans plus aucune place (Pa).
const LIQUID_STIFFNESS: f64 = 5.0e8;
const SQRT_2: f64 = std::f64::consts::SQRT_2;

/// Combustion d'une mole dans l'air.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GasFuel {
    /// Limite inférieure d'explosivité (part du volume).
    pub lower: f64,
    /// Limite supérieure.
    pub upper: f64,
    /// Pouvoir calorifique inférieur (J/mol).
    pub heat: f64,
    /// Vitesse de combustion laminaire maximale (m/s).
    pub burning_velocity: f64,
    /// Oxygène consommé (mol).
    pub oxygen: f64,
    carbon_dioxide: f64,
    water: f64,
    nitrogen: f64,
    sulfur_dioxide: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    id: String,
    molar_mass: f64,
    critical_temperature: f64,
    critical_pressure: f64,
    acentric: f64,
    heat: Vec<f64>,
    #[allow(dead_code)]
    heat_source: String,
    fuel: Option<GasFuel>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(dead_code)]
struct File {
    version: u32,
    temperatures: Vec<f64>,
    state_source: String,
    fuel_source: String,
    burning_velocity_source: String,
    gas: Vec<Entry>,
}

/// Un gaz pur, ou l'air.
#[derive(Debug, Clone, PartialEq)]
pub struct Gas {
    /// Identifiant dans la bibliothèque.
    pub id: String,
    /// Nom français.
    pub name: String,
    /// Masse molaire (kg/mol).
    pub molar_mass: f64,
    /// Température critique (K) : au-dessus, il ne se liquéfie plus.
    pub critical_temperature: f64,
    /// Pression critique (Pa).
    pub critical_pressure: f64,
    /// Viscosité (Pa.s) à 20 °C.
    pub viscosity: f64,
    /// Combustible, s'il l'est.
    pub fuel: Option<GasFuel>,
    acentric: f64,
    /// Chaleur molaire à volume constant selon la température.
    heat: Vec<(f64, f64)>,
}

struct Table {
    gases: BTreeMap<String, Entry>,
    temperatures: Vec<f64>,
}

fn table() -> Result<&'static Table, MatterError> {
    const FILE: &str = "gas_state.toml";
    static TABLE: OnceLock<Result<Table, MatterError>> = OnceLock::new();
    TABLE
        .get_or_init(|| {
            let file: File = toml::from_str(include_str!("../data/gas_state.toml"))
                .map_err(|e| MatterError::data(FILE, e.to_string()))?;
            if let Some(bad) = file
                .gas
                .iter()
                .find(|g| g.heat.len() != file.temperatures.len())
            {
                return Err(MatterError::data(
                    FILE,
                    format!("« {} » : une chaleur par température attendue", bad.id),
                ));
            }
            Ok(Table {
                gases: file.gas.into_iter().map(|g| (g.id.clone(), g)).collect(),
                temperatures: file.temperatures,
            })
        })
        .as_ref()
        .map_err(Clone::clone)
}

impl Library {
    /// Gaz prêt pour le calcul de pression.
    ///
    /// # Errors
    /// Matériau inconnu, ou qui n'est pas un gaz.
    pub fn gas(&self, name: &str) -> Result<Arc<Gas>, MatterError> {
        let material = self.material(name)?;
        let table = table()?;
        let entry = table
            .gases
            .get(&material.id)
            .ok_or_else(|| MatterError::NotGas(material.name_fr.clone()))?;
        Ok(Arc::new(Gas {
            id: entry.id.clone(),
            name: material.name_fr.clone(),
            molar_mass: entry.molar_mass,
            critical_temperature: entry.critical_temperature,
            critical_pressure: entry.critical_pressure,
            viscosity: material.value(Property::Viscosity).unwrap_or(1.8e-5),
            fuel: entry.fuel,
            acentric: entry.acentric,
            heat: table
                .temperatures
                .iter()
                .copied()
                .zip(entry.heat.iter().copied())
                .collect(),
        }))
    }
}

impl Gas {
    /// Chaleur molaire à volume constant (J/(mol.K)).
    #[must_use]
    pub fn heat(&self, kelvin: f64) -> f64 {
        let after = self.heat.partition_point(|(t, _)| *t < kelvin);
        match (
            after.checked_sub(1).and_then(|i| self.heat.get(i)),
            self.heat.get(after),
        ) {
            (Some((t0, c0)), Some((t1, c1))) => c0 + (c1 - c0) * (kelvin - t0) / (t1 - t0),
            (Some((_, c)), None) | (None, Some((_, c))) => *c,
            (None, None) => 2.5 * GAS_CONSTANT,
        }
    }

    /// Énergie interne d'une mole (J), nulle à 0 K.
    #[must_use]
    pub fn energy(&self, kelvin: f64) -> f64 {
        let (mut total, mut from) = (0.0, (0.0, self.heat(0.0)));
        for point in &self.heat {
            if point.0 >= kelvin {
                break;
            }
            total += (point.0 - from.0) * f64::midpoint(point.1, from.1);
            from = *point;
        }
        total + (kelvin - from.0) * f64::midpoint(self.heat(kelvin), from.1)
    }

    /// Pression (Pa) au-dessus de laquelle il se liquéfie ; `None` au-delà du point critique.
    #[must_use]
    pub fn saturation_pressure(&self, kelvin: f64) -> Option<f64> {
        let t = kelvin / self.critical_temperature;
        // Au-delà, le liquide et la vapeur ne se distinguent presque plus.
        if !(0.2..0.998).contains(&t) {
            return None;
        }
        let (ln, six) = (t.ln(), t.powi(6));
        let simple = 5.927_14 - 6.096_48 / t - 1.288_62 * ln + 0.169_347 * six;
        let shape = 15.2518 - 15.6875 / t - 13.4721 * ln + 0.435_77 * six;
        Some(self.critical_pressure * (simple + self.acentric * shape).exp())
    }

    /// Volume d'une mole de liquide (m³), équation de Rackett.
    fn liquid_volume(&self, kelvin: f64) -> f64 {
        let z = 0.290_56 - 0.087_75 * self.acentric;
        let t = (kelvin / self.critical_temperature).min(1.0);
        GAS_CONSTANT * self.critical_temperature / self.critical_pressure
            * z.powf(1.0 + (1.0 - t).powf(2.0 / 7.0))
    }

    /// Attraction (racine) et volume propre de Peng et Robinson.
    fn cubic(&self, kelvin: f64) -> (f64, f64) {
        let w = self.acentric;
        let k = 0.374_64 + 1.542_26 * w - 0.269_92 * w * w;
        let rt = GAS_CONSTANT * self.critical_temperature;
        // Bien au-dessus du point critique, l'attraction s'annule sans changer de signe.
        let alpha = (1.0 + k * (1.0 - (kelvin / self.critical_temperature).sqrt())).max(0.0);
        (
            (0.457_24 / self.critical_pressure).sqrt() * rt * alpha,
            0.077_80 * rt / self.critical_pressure,
        )
    }
}

/// Pression de Peng et Robinson pour une mole dans `v` m³.
fn cubic_pressure((root, b): (f64, f64), kelvin: f64, v: f64) -> f64 {
    let v = v.max(b * 1.02);
    GAS_CONSTANT * kelvin / (v - b)
        - root * root / ((v + b * (1.0 + SQRT_2)) * (v + b * (1.0 - SQRT_2)))
}

/// Moles par m³ de vapeur sous `pressure` : la racine la plus légère.
fn vapour_density(cubic: (f64, f64), kelvin: f64, pressure: f64) -> f64 {
    let mut density = 0.0;
    let mut step = pressure / (GAS_CONSTANT * kelvin) / 8.0;
    // On monte depuis le vide : la première fois que la pression est atteinte est la vapeur.
    for _ in 0..400 {
        let next: f64 = density + step;
        if next * cubic.1 > 0.97 || cubic_pressure(cubic, kelvin, 1.0 / next) >= pressure {
            step /= 2.0;
            if step <= 1e-10 * next {
                break;
            }
        } else {
            density = next;
        }
    }
    density
}

/// Mélange de gaz dans un volume, en moles.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct GasMix {
    parts: Vec<(Arc<Gas>, f64)>,
}

/// État d'un mélange enfermé.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct GasState {
    /// Pression absolue (Pa).
    pub pressure: f64,
    /// Moles à l'état gazeux.
    pub vapour: f64,
    /// Volume du liquide condensé (m³).
    pub liquid_volume: f64,
    /// Masse condensée (kg) de chaque gaz qui se liquéfie.
    pub liquid: Vec<(String, f64)>,
}

/// Résultat d'une combustion à volume constant.
#[derive(Debug, Clone, PartialEq)]
pub struct Combustion {
    /// Gaz brûlés.
    pub products: GasMix,
    /// Température (K).
    pub temperature: f64,
    /// Chaleur dégagée (J).
    pub heat: f64,
    /// Part de cette chaleur qui chauffe les gaz ; le reste les casse.
    pub kept: f64,
}

impl GasMix {
    /// Gaz et moles, dans l'ordre des identifiants.
    #[must_use]
    pub fn parts(&self) -> &[(Arc<Gas>, f64)] {
        &self.parts
    }

    /// Ajoute des moles (négatif : en retire, sans passer sous zéro).
    pub fn add(&mut self, gas: &Arc<Gas>, moles: f64) {
        match self.parts.binary_search_by(|(g, _)| g.id.cmp(&gas.id)) {
            Ok(i) => {
                let left = self.parts[i].1 + moles;
                if left > 0.0 {
                    self.parts[i].1 = left;
                } else {
                    self.parts.remove(i);
                }
            }
            Err(i) if moles > 0.0 => self.parts.insert(i, (Arc::clone(gas), moles)),
            Err(_) => {}
        }
    }

    /// Moles en tout.
    #[must_use]
    pub fn moles(&self) -> f64 {
        self.parts.iter().map(|(_, n)| n).sum()
    }

    /// Masse (kg).
    #[must_use]
    pub fn mass(&self) -> f64 {
        self.parts.iter().map(|(g, n)| g.molar_mass * n).sum()
    }

    /// Même mélange, multiplié par `k`.
    #[must_use]
    pub fn scaled(&self, k: f64) -> Self {
        Self {
            parts: self
                .parts
                .iter()
                .map(|(g, n)| (Arc::clone(g), n * k))
                .collect(),
        }
    }

    /// Chaleur à volume constant du tout (J/K).
    #[must_use]
    pub fn heat(&self, kelvin: f64) -> f64 {
        self.parts.iter().map(|(g, n)| g.heat(kelvin) * n).sum()
    }

    /// Énergie interne (J).
    #[must_use]
    pub fn energy(&self, kelvin: f64) -> f64 {
        self.parts.iter().map(|(g, n)| g.energy(kelvin) * n).sum()
    }

    /// Température (K) où le mélange contient `energy` J.
    #[must_use]
    pub fn temperature(&self, energy: f64, guess: f64) -> f64 {
        let mut kelvin = guess.clamp(10.0, 6000.0);
        for _ in 0..30 {
            let heat = self.heat(kelvin);
            if heat <= 0.0 {
                break;
            }
            let step = (energy - self.energy(kelvin)) / heat;
            kelvin = (kelvin + step).clamp(1.0, 6000.0);
            if step.abs() < 1e-9 * kelvin {
                break;
            }
        }
        kelvin
    }

    /// Rapport des chaleurs massiques (1,4 pour l'air).
    #[must_use]
    pub fn gamma(&self, kelvin: f64) -> f64 {
        let (heat, moles) = (self.heat(kelvin), self.moles());
        if heat > 0.0 {
            1.0 + GAS_CONSTANT * moles / heat
        } else {
            1.4
        }
    }

    /// Viscosité (Pa.s), qui croît avec la température.
    #[must_use]
    pub fn viscosity(&self, kelvin: f64) -> f64 {
        let moles = self.moles();
        if moles <= 0.0 {
            return 1.8e-5;
        }
        let cold: f64 = self.parts.iter().map(|(g, n)| g.viscosity * n).sum::<f64>() / moles;
        cold * (kelvin / 293.15).powf(0.7)
    }

    fn cubic(&self, kelvin: f64) -> (f64, f64) {
        let moles = self.moles().max(f64::MIN_POSITIVE);
        self.parts.iter().fold((0.0, 0.0), |(a, b), (gas, n)| {
            let (root, own) = gas.cubic(kelvin);
            (a + root * n / moles, b + own * n / moles)
        })
    }

    /// Pression et part condensée dans `volume` m³ à `kelvin`.
    #[must_use]
    pub fn state(&self, volume: f64, kelvin: f64) -> GasState {
        if self.parts.is_empty() || !(volume > 0.0 && kelvin > 0.0) {
            return GasState::default();
        }
        let limits: Vec<Option<(f64, f64, f64)>> = self
            .parts
            .iter()
            .map(|(gas, _)| {
                let pressure = gas.saturation_pressure(kelvin)?;
                Some((
                    vapour_density(gas.cubic(kelvin), kelvin, pressure),
                    gas.liquid_volume(kelvin),
                    pressure,
                ))
            })
            .collect();
        let condensed = |free: f64| -> f64 {
            self.parts
                .iter()
                .zip(&limits)
                .filter_map(|((_, n), l)| l.map(|(d, v, _)| (n - d * free).max(0.0) * v))
                .sum()
        };
        // Place laissée par le liquide : la fonction est monotone, on encadre.
        let mut free = volume;
        if condensed(volume) > 0.0 {
            let (mut low, mut high) = (0.0, volume);
            for _ in 0..60 {
                free = f64::midpoint(low, high);
                if free + condensed(free) > volume {
                    high = free;
                } else {
                    low = free;
                }
            }
        }
        let mut out = GasState::default();
        let mut vapour = Self::default();
        let mut saturated = 0.0;
        for ((gas, n), limit) in self.parts.iter().zip(&limits) {
            let most = limit.map_or(f64::MAX, |(d, ..)| d * free);
            vapour.add(gas, n.min(most));
            if let Some((_, own, pressure)) = limit
                && *n > most
            {
                out.liquid_volume += (n - most) * own;
                out.liquid
                    .push((gas.id.clone(), (n - most) * gas.molar_mass));
                saturated += pressure;
            }
        }
        out.vapour = vapour.moles();
        let squeezed = (out.liquid_volume / volume - 1.0).max(0.0);
        // Moins d'un millième de place : le calcul de la vapeur n'a plus de sens.
        out.pressure = if free > volume * 1e-3 && out.vapour > 0.0 {
            cubic_pressure(vapour.cubic(kelvin), kelvin, free / out.vapour)
        } else {
            saturated + LIQUID_STIFFNESS * squeezed
        }
        .max(0.0);
        out
    }

    /// Multiplie ce mélange pour qu'il ait la pression demandée dans `volume`.
    ///
    /// # Errors
    /// Mélange vide, ou pression qu'il ne peut pas atteindre sans devenir liquide.
    pub fn filled(&self, volume: f64, kelvin: f64, pressure: f64) -> Result<Self, MatterError> {
        let moles = self.moles();
        let refused = |message: String| MatterError::Pressure(message);
        if moles <= 0.0 {
            return Err(refused("aucun gaz".to_owned()));
        }
        let unit = self.scaled(volume / moles);
        let highest = 1.0 / unit.cubic(kelvin).1.max(1e-9) * 0.9;
        let state = |density: f64| unit.scaled(density).state(volume, kelvin);
        let ideal = pressure / (GAS_CONSTANT * kelvin);
        let (mut low, mut high) = (0.0, ideal);
        while state(high).pressure < pressure {
            low = high;
            high *= 1.5;
            let now = state(high.min(highest));
            if let Some((id, _)) = now.liquid.first() {
                let top = self
                    .parts
                    .iter()
                    .find(|(g, _)| g.id == *id)
                    .and_then(|(g, n)| Some(g.saturation_pressure(kelvin)? * moles / n));
                if now.pressure < pressure {
                    return Err(refused(format!(
                        "« {} » se liquéfie à {:.1} °C au-dessus de {:.2} bars : donnez une masse au lieu d'une pression",
                        self.parts
                            .iter()
                            .find(|(g, _)| g.id == *id)
                            .map_or(id.as_str(), |(g, _)| g.name.as_str()),
                        kelvin - 273.15,
                        top.unwrap_or(now.pressure) / 1e5
                    )));
                }
            }
            if high > highest {
                return Err(refused(format!(
                    "{:.0} bars : trop pour un gaz",
                    pressure / 1e5
                )));
            }
        }
        for _ in 0..60 {
            let middle = f64::midpoint(low, high);
            if state(middle).pressure < pressure {
                low = middle;
            } else {
                high = middle;
            }
        }
        Ok(unit.scaled(f64::midpoint(low, high)))
    }

    /// Moles d'oxygène, celui de l'air compris.
    #[must_use]
    pub fn oxygen(&self) -> f64 {
        self.parts
            .iter()
            .map(|(g, n)| match g.id.as_str() {
                "oxygen_gas" => *n,
                "air" => n * AIR_OXYGEN_SHARE,
                _ => 0.0,
            })
            .sum()
    }

    fn fuels(&self) -> impl Iterator<Item = (&GasFuel, f64)> {
        self.parts
            .iter()
            .filter_map(|(g, n)| g.fuel.as_ref().map(|f| (f, *n)))
    }

    /// Part de combustible, et limites d'explosivité du mélange (loi de Le Chatelier).
    #[must_use]
    pub fn flammability(&self) -> Option<(f64, f64, f64)> {
        let fuel: f64 = self.fuels().map(|(_, n)| n).sum();
        if fuel <= 0.0 {
            return None;
        }
        let limit =
            |f: fn(&GasFuel) -> f64| fuel / self.fuels().map(|(g, n)| n / f(g)).sum::<f64>();
        Some((fuel / self.moles(), limit(|g| g.lower), limit(|g| g.upper)))
    }

    /// `true` : une étincelle l'enflamme.
    #[must_use]
    pub fn explosive(&self) -> bool {
        let Some((share, lower, upper)) = self.flammability() else {
            return false;
        };
        let oxygen = self.oxygen();
        let fuel = share * self.moles();
        share >= lower
            && fuel / (fuel + oxygen / AIR_OXYGEN_SHARE) <= upper
            && oxygen / self.moles() >= LEAST_OXYGEN
    }

    /// Vitesse (m/s) de la flamme dans ce mélange au repos : maximale au mélange exact, un
    /// cinquième au bord des limites.
    #[must_use]
    pub fn burning_velocity(&self) -> f64 {
        let (mut velocity, mut need, mut fuel) = (0.0, 0.0, 0.0);
        for (g, n) in self.fuels() {
            velocity += g.burning_velocity * n;
            need += g.oxygen * n;
            fuel += n;
        }
        if fuel <= 0.0 {
            return 0.0;
        }
        let ratio = need / self.oxygen().max(1e-12);
        let away = if ratio < 1.0 {
            1.0 - ratio
        } else {
            1.0 - 1.0 / ratio
        };
        velocity / fuel * (1.0 - 1.6 * away * away).max(0.2)
    }

    /// Transforme la part `share` de ce que l'oxygène permet de brûler. Rend les gaz obtenus et
    /// la chaleur dégagée (J, à volume constant et 25 °C) ; `None` : rien ne peut brûler.
    ///
    /// # Errors
    /// Fichier de données illisible (couvert par les tests).
    pub fn react(&self, library: &Library, share: f64) -> Result<Option<(Self, f64)>, MatterError> {
        let need: f64 = self.fuels().map(|(g, n)| g.oxygen * n).sum();
        let oxygen = self.oxygen();
        if need <= 0.0 || oxygen <= 0.0 {
            return Ok(None);
        }
        let share = (oxygen / need).min(1.0) * share.clamp(0.0, 1.0);
        let mut products = Self::default();
        let mut put = |id: &str, n: f64| -> Result<(), MatterError> {
            if n > 0.0 {
                products.add(&library.gas(id)?, n);
            }
            Ok(())
        };
        let (mut heat, mut change) = (0.0, 0.0);
        for (gas, n) in &self.parts {
            if let Some(fuel) = &gas.fuel {
                let burnt = n * share;
                heat += burnt * fuel.heat;
                change += burnt
                    * (fuel.carbon_dioxide + fuel.water + fuel.nitrogen + fuel.sulfur_dioxide
                        - fuel.oxygen
                        - 1.0);
                put("carbon_dioxide", burnt * fuel.carbon_dioxide)?;
                put("steam", burnt * fuel.water)?;
                put("nitrogen_gas", burnt * fuel.nitrogen)?;
                put("sulfur_dioxide", burnt * fuel.sulfur_dioxide)?;
                put(&gas.id, n - burnt)?;
            } else if gas.id == "air" {
                for (id, part) in AIR_REST {
                    put(id, n * part)?;
                }
            } else if gas.id != "oxygen_gas" {
                put(&gas.id, *n)?;
            }
        }
        put("oxygen_gas", oxygen - need * share)?;
        // Le pouvoir calorifique est donné à pression constante.
        let released = heat + change * GAS_CONSTANT * 298.15;
        Ok(Some((products, released)))
    }

    /// Brûle tout ce que l'oxygène permet, à volume constant et sans perte.
    ///
    /// # Errors
    /// Fichier de données illisible (couvert par les tests).
    pub fn burn(
        &self,
        library: &Library,
        volume: f64,
        kelvin: f64,
    ) -> Result<Option<Combustion>, MatterError> {
        let Some((products, heat)) = self.react(library, 1.0)? else {
            return Ok(None);
        };
        let energy = self.energy(kelvin) + heat - (self.energy(298.15) - products.energy(298.15));
        let split = |t: f64| dissociation(&products, volume, t);
        let (mut low, mut high) = (kelvin, 6000.0);
        for _ in 0..60 {
            let middle = f64::midpoint(low, high);
            if products.energy(middle) + split(middle) < energy {
                low = middle;
            } else {
                high = middle;
            }
        }
        let temperature = f64::midpoint(low, high);
        Ok(Some(Combustion {
            kept: 1.0 - split(temperature) / heat,
            temperature,
            products,
            heat,
        }))
    }
}

/// Enthalpie (J/mol) et entropie (J/(mol.K)) de chaque réaction, droites passant par les
/// constantes d'équilibre des tables JANAF à 2500 et 3000 K.
const SPLIT_DIOXIDE: (f64, f64) = (274_200.0, 82.1);
const SPLIT_WATER: (f64, f64) = (252_000.0, 58.3);

/// Énergie (J) prise par la dissociation à cette température.
///
/// CO₂ → CO + ½ O₂ et H₂O → H₂ + ½ O₂ : à très haute température, une part de la chaleur sert à
/// casser les gaz brûlés.
fn dissociation(mix: &GasMix, volume: f64, kelvin: f64) -> f64 {
    let amount = |id: &str| {
        mix.parts
            .iter()
            .find(|(g, _)| g.id == id)
            .map_or(0.0, |(_, n)| *n)
    };
    let (dioxide, water, oxygen) = (
        amount("carbon_dioxide"),
        amount("steam"),
        amount("oxygen_gas"),
    );
    let constant = |(h, s): (f64, f64)| (-(h - kelvin * s) / (GAS_CONSTANT * kelvin)).exp();
    let (kc, kw) = (constant(SPLIT_DIOXIDE), constant(SPLIT_WATER));
    // Bars par mole d'oxygène.
    let bar = GAS_CONSTANT * kelvin / volume / 1e5;
    let split = |free: f64| {
        let root = (free * bar).sqrt().max(1e-12);
        let share = |k: f64| k / root / (1.0 + k / root);
        (dioxide * share(kc), water * share(kw))
    };
    let (mut low, mut high) = (0.0, oxygen + (dioxide + water) / 2.0);
    for _ in 0..50 {
        let middle = f64::midpoint(low, high);
        let (c, w) = split(middle);
        if oxygen + (c + w) / 2.0 > middle {
            low = middle;
        } else {
            high = middle;
        }
    }
    let (c, w) = split(f64::midpoint(low, high));
    // À volume constant : l'enthalpie moins le travail de la demi-mole créée.
    c * (SPLIT_DIOXIDE.0 - GAS_CONSTANT * kelvin / 2.0)
        + w * (SPLIT_WATER.0 - GAS_CONSTANT * kelvin / 2.0)
}
