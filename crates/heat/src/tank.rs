//! Chaleur des cuves : chaque couche de liquide est à une seule température (elle se brasse).

use se_ecs::{HeatState, LiquidTank};
use se_matter::{AIR_OXYGEN, STEFAN_BOLTZMANN, Thermal, air_convection};

use crate::solid::{Around, Exposure, Source};

/// Flux d'un feu de nappe sur son liquide (W/m²) : petite, puis grande nappe.
const POOL_SMALL: f64 = 10_000.0;
const POOL_LARGE: f64 = 19_000.0;

/// Résultat d'un pas de cuve.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct TankBurn {
    /// Puissance des flammes (W).
    pub power: f64,
    /// Suie (kg/s).
    pub soot: f64,
    /// Vapeur (kg/s).
    pub steam: f64,
    /// Température moyenne (K).
    pub kelvin: f64,
    /// Part liquide.
    pub melted: f64,
}

/// État de départ : toutes les couches à `kelvin`.
#[must_use]
pub fn start(tank: &LiquidTank, thermals: &[Thermal], kelvin: f64) -> HeatState {
    let n = tank.layers.len();
    HeatState {
        cells: [n as u16, 1, 1],
        enthalpy: thermals.iter().map(|t| t.enthalpy(kelvin)).collect(),
        foam: vec![0.0],
        burning: vec![false],
        mass: tank
            .layers
            .iter()
            .zip(thermals)
            .map(|(l, t)| l.volume * t.density)
            .collect(),
        liquids: tank.layers.iter().map(|l| l.liquid.clone()).collect(),
        ..HeatState::default()
    }
}

/// Remet l'état d'accord avec le contenu : un liquide versé arrive à la température de l'air.
pub fn follow(state: &mut HeatState, tank: &LiquidTank, thermals: &[Thermal], air: f64) {
    let mut next = start(tank, thermals, air);
    for (i, liquid) in next.liquids.iter().enumerate() {
        let Some(old) = state.liquids.iter().position(|l| l == liquid) else {
            continue;
        };
        let (Some(h), Some(before)) = (state.enthalpy.get(old), state.mass.get(old)) else {
            continue;
        };
        let now = next.mass[i];
        next.enthalpy[i] = if now > *before {
            (h * before + next.enthalpy[i] * (now - before)) / now
        } else {
            *h
        };
    }
    next.foam[0] = state.foam.first().copied().unwrap_or(0.0);
    next.burning[0] = state.burning.first().copied().unwrap_or(false) && !tank.layers.is_empty();
    *state = next;
}

/// Avance une cuve de `dt` secondes : chauffage, pertes, ébullition et feu de nappe.
#[must_use]
pub fn step(
    state: &mut HeatState,
    tank: &mut LiquidTank,
    thermals: &[Thermal],
    exposure: &Exposure,
    around: &Around,
    source: Option<&Source>,
    dt: f64,
) -> TankBurn {
    let mut out = TankBurn::default();
    let n = thermals.len();
    if n == 0 {
        return out;
    }
    let area = tank.base_area();
    let mut heat = vec![0.0; n];
    let kelvin: Vec<f64> = (0..n)
        .map(|i| thermals[i].state(state.enthalpy[i]).0)
        .collect();
    // Entre deux couches : convection des deux côtés.
    for i in 1..n {
        let q = 100.0 * area * (kelvin[i - 1] - kelvin[i]) * dt;
        heat[i - 1] -= q;
        heat[i] += q;
    }
    let top = n - 1;
    let ts = kelvin[top];
    let insulated = source.is_some_and(|s| s.insulated);
    if !insulated {
        let thermal = &thermals[top];
        let sky = STEFAN_BOLTZMANN * (around.air.powi(4) - ts.powi(4));
        let q = thermal.emissivity.value * (sky + exposure.radiation)
            + air_convection(ts - around.air, around.wind) * (around.air - ts)
            + exposure.gas.1 * (exposure.gas.0 - ts);
        heat[top] += q * area * dt;
    }
    match source {
        Some(Source {
            temperature: Some(wanted),
            ..
        }) => heat[0] += 500.0 * area * (wanted - kelvin[0]) * dt,
        Some(s) => heat[0] += s.power * dt,
        None => {}
    }
    burn(
        state, tank, thermals, exposure, around, dt, &mut heat, &mut out,
    );

    let (mut joules, mut capacity, mut liquid, mut total) = (0.0, 0.0, 0.0, 0.0);
    for (i, thermal) in thermals.iter().enumerate() {
        let mass = state.mass[i];
        if mass <= 0.0 {
            continue;
        }
        state.enthalpy[i] = (state.enthalpy[i] + heat[i] / mass).max(0.0);
        if let Some(boiling) = thermal.boiling {
            let most = thermal.specific_heat.value * boiling
                + thermal.melting.map_or(0.0, |_| thermal.fusion.value);
            let spare = (state.enthalpy[i] - most) * mass;
            if spare > 0.0 {
                let gone = (spare / thermal.vaporization.value).min(mass);
                state.enthalpy[i] = most;
                state.mass[i] -= gone;
                out.steam += if thermal.fuel.is_none() {
                    gone / dt
                } else {
                    0.0
                };
            }
        }
        let (t, melted) = thermal.state(state.enthalpy[i]);
        let c = state.mass[i] * thermal.specific_heat.value;
        joules += c * t;
        capacity += c;
        total += state.mass[i];
        liquid += state.mass[i] * thermal.melting.map_or(1.0, |_| melted);
    }
    out.kelvin = if capacity > 0.0 {
        joules / capacity
    } else {
        around.air
    };
    out.melted = if total > 0.0 { liquid / total } else { 1.0 };
    for (layer, (mass, thermal)) in tank.layers.iter_mut().zip(state.mass.iter().zip(thermals)) {
        let volume = mass / thermal.density;
        if (volume - layer.volume).abs() > 1e-12 {
            layer.volume = volume;
        }
    }
    tank.layers.retain(|l| l.volume > 1e-9);
    out
}

/// Feu de nappe : le liquide du dessus s'évapore sous la chaleur de sa propre flamme.
#[allow(clippy::too_many_arguments)]
fn burn(
    state: &mut HeatState,
    tank: &LiquidTank,
    thermals: &[Thermal],
    exposure: &Exposure,
    around: &Around,
    dt: f64,
    heat: &mut [f64],
    out: &mut TankBurn,
) {
    let top = thermals.len() - 1;
    let thermal = &thermals[top];
    state.foam[0] = (state.foam[0] - dt).max(0.0);
    let Some(fuel) = &thermal.fuel else {
        state.burning[0] = false;
        return;
    };
    let kelvin = thermal.state(state.enthalpy[top]).0;
    let oxygen = ((around.oxygen - 0.14) / (AIR_OXYGEN - 0.14)).clamp(0.0, 1.0);
    let alive = oxygen > 0.0 && state.foam[0] <= 0.0 && state.mass[top] > 0.0;
    // La flamme voisine chauffe d'abord une fine couche : le point d'éclair est vite atteint.
    let skin = kelvin + (exposure.radiation / 500.0).min(300.0);
    let lights = exposure.pilot && skin >= fuel.ignition.value;
    state.burning[0] = alive && (state.burning[0] || lights || kelvin >= fuel.autoignition.value);
    if !state.burning[0] {
        return;
    }
    let area = tank.base_area();
    let width = (4.0 * area / std::f64::consts::PI).sqrt();
    let flux =
        ((POOL_SMALL + POOL_LARGE * (1.0 - (-2.0 * width).exp())) * oxygen) + exposure.radiation;
    // Le liquide qui monte vers la surface chauffe jusqu'à l'ébullition, puis s'évapore.
    let need = fuel.gasification.value
        + thermal.specific_heat.value
            * thermal
                .boiling
                .map_or(0.0, |t| (t - kelvin).clamp(0.0, 200.0));
    let gone = (flux * area / need * dt).min(state.mass[top]);
    state.mass[top] -= gone;
    // Un dixième du flux passe sous la surface et chauffe la nappe.
    heat[top] += 0.1 * flux * area * dt;
    out.power = gone / dt * fuel.combustion.value;
    out.soot = gone / dt * fuel.soot.value;
}
