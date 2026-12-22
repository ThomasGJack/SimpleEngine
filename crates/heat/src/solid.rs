//! Un pas de calcul d'un objet solide : conduction, pertes, fusion et feu.
//!
//! Chaque cellule garde sa chaleur massique, donc la fusion et le séchage prennent le temps
//! qu'il faut. Une cellule est trop épaisse pour dire quand la surface s'allume : chaque face
//! garde l'écart θ entre la surface et la cellule, avec
//! `d(θ²)/dt = 4q²/(π k ρ c) − θ²/τ` et `τ = π d²/(16 α)`, exact au début (solide épais) et une
//! fois le régime établi (`θ = q d / 2k`).

use se_ecs::HeatState;
use se_matter::{AIR_OXYGEN, CELSIUS, STEFAN_BOLTZMANN, Thermal, air_convection};

use crate::grid::Grid;

/// Chaleur de l'eau : capacité (J/(kg.K)), vaporisation (J/kg) et ébullition (K).
const WATER_HEAT: f64 = 4184.0;
const WATER_VAPOR: f64 = 2.256e6;
const BOILING: f64 = CELSIUS + 100.0;
/// Eau qui tient sur une surface avant de couler (kg/m²).
const FILM_MOST: f64 = 0.5;
/// Film qui suffit à éteindre : ce que la flamme évapore en une seconde environ (kg/m²).
const WET_ENOUGH: f64 = 0.01;
/// Séchage à l'air (kg/(m².s)).
const DRYING: f64 = 1e-4;
/// Flux des flammes d'un objet sur sa propre surface (W/m²) : 25 à 35 kW/m² mesurés sur les
/// petites flammes de paroi, la part rayonnée montant avec la largeur du feu.
const FLAME_CONVECTION: f64 = 24_000.0;
const FLAME_RADIATION: f64 = 10_000.0;
/// En dessous de cette puissance (W/m²), la flamme ne tient plus.
const WEAKEST_FLAME: f64 = 26_000.0;
/// Part d'oxygène où une flamme s'éteint.
const LEAST_OXYGEN: f64 = 0.14;
/// Chauffage de la matière juste devant la flamme qui avance de côté (W²/m³), bois et plastiques
/// (Quintiere, « Fundamentals of Fire Phenomena » : 1 à 15 kW²/m³).
const CREEP_HEATING: f64 = 10.0e6;

/// Ce que reçoit une face.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Exposure {
    /// Rayonnement des flammes et des objets chauds (W/m²).
    pub radiation: f64,
    /// Gaz chaud ou objet en contact : température (K) et échange (W/(m².K)).
    pub gas: (f64, f64),
    /// Une flamme touche la face : elle peut allumer ses gaz.
    pub pilot: bool,
    /// Face collée contre un objet dont le calcul compte déjà l'échange.
    pub covered: bool,
    /// Face plongée dans une lave ou un métal fondu, à la température de `gas` : sans air, rien
    /// n'y brûle.
    pub immersed: bool,
}

/// Ce qui entoure l'objet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Around {
    /// Air (K).
    pub air: f64,
    /// Part d'oxygène.
    pub oxygen: f64,
    /// Vent (m/s).
    pub wind: f64,
    /// Part de l'objet plongée dans un liquide.
    pub submerged: f64,
}

/// Source de chaleur, déjà répartie.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Source {
    /// Puissance par cellule touchée (W).
    pub power: f64,
    /// Température imposée (K).
    pub temperature: Option<f64>,
    /// Face touchée ; `None` : toutes les cellules.
    pub face: Option<(usize, bool)>,
    /// Aucune perte ailleurs.
    pub insulated: bool,
}

/// Tout ce qui agit sur un objet pendant un pas.
#[derive(Debug, Clone, Copy)]
pub struct Input<'a> {
    /// Vraie surface divisée par celle de la boîte.
    pub area_ratio: f64,
    /// Une entrée par face, dans l'ordre de [`Grid::sides`].
    pub exposures: &'a [Exposure],
    /// Air ou liquide autour.
    pub around: &'a Around,
    /// Source posée sur l'objet.
    pub source: Option<&'a Source>,
    /// Diamètre du feu (m).
    pub flame_size: f64,
}

/// Résultat d'un pas.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Burn {
    /// Puissance des flammes (W).
    pub power: f64,
    /// Suie (kg/s).
    pub soot: f64,
    /// Vapeur (kg/s).
    pub steam: f64,
    /// Chaleur prise (J) à la cellule touchée par chaque face, dans l'ordre des faces.
    pub given: Vec<f64>,
    /// Température de surface la plus haute (K).
    pub hottest: f64,
    /// Une cellule vient de prendre feu.
    pub ignited: bool,
}

/// État de départ d'un objet à température uniforme.
#[must_use]
pub fn start(grid: &Grid, thermal: &Thermal, kelvin: f64, soaked: bool) -> HeatState {
    let n = grid.len();
    let water = thermal.moisture + if soaked { 5.0 * thermal.moisture } else { 0.0 };
    HeatState {
        material: thermal.id.clone(),
        cells: grid.cells.map(|c| c as u16),
        enthalpy: vec![thermal.enthalpy(kelvin); n],
        skin: vec![0.0; grid.sides().count()],
        fuel: vec![1.0; n],
        water: vec![if kelvin < BOILING { water } else { 0.0 }; n],
        film: vec![if soaked { 0.1 } else { 0.0 }; n],
        foam: vec![0.0; n],
        creep: vec![0.0; n],
        burning: vec![false; n],
        ..HeatState::default()
    }
}

/// `true` si l'état correspond bien à ce découpage.
#[must_use]
pub fn matches(state: &HeatState, grid: &Grid) -> bool {
    let n = grid.len();
    state.cells.map(usize::from) == grid.cells
        && state.skin.len() == grid.sides().count()
        && state.enthalpy.len() == n
        && [
            &state.fuel,
            &state.water,
            &state.film,
            &state.foam,
            &state.creep,
        ]
        .iter()
        .all(|v| v.len() == n)
        && state.burning.len() == n
}

/// Flux net (W/m²) d'une face à la température `ts`.
fn gain(ts: f64, e: &Exposure, around: &Around, emissivity: f64, burning: bool) -> f64 {
    let sky = STEFAN_BOLTZMANN * (around.air.powi(4) - ts.powi(4));
    // Une surface en feu baigne dans ses flammes, pas dans l'air frais.
    let air = if burning {
        0.0
    } else {
        air_convection(ts - around.air, around.wind) * (around.air - ts)
    };
    emissivity * (e.radiation + sky) + air + e.gas.1 * (e.gas.0 - ts)
}

/// Zéro de `miss(t) = g(t) − t` où `g` décroît, à partir d'une estimation : il est toujours
/// entre `t` et `t + miss(t)`. Fausse position (Illinois), quelques évaluations suffisent.
fn balance(guess: f64, miss: impl Fn(f64) -> f64) -> f64 {
    const CLOSE: f64 = 1e-3;
    let (mut a, mut fa) = (guess, miss(guess));
    if fa.abs() < CLOSE {
        return a;
    }
    let mut b = (a + fa).clamp(1.0, 4000.0);
    let mut fb = miss(b);
    for _ in 0..40 {
        if fb.abs() < CLOSE || (a - b).abs() < CLOSE {
            break;
        }
        let next = (a * fb - b * fa) / (fb - fa);
        let found = miss(next);
        if found * fb < 0.0 {
            (a, fa) = (b, fb);
        } else {
            fa *= 0.5;
        }
        (b, fb) = (next, found);
    }
    b
}

/// Avance un objet de `dt` secondes.
#[must_use]
pub fn step(
    state: &mut HeatState,
    grid: &Grid,
    thermal: &Thermal,
    input: &Input<'_>,
    dt: f64,
) -> Burn {
    let Input {
        area_ratio,
        exposures,
        around,
        source,
        flame_size,
    } = *input;
    let n = grid.len();
    let mass = thermal.density * grid.volume();
    let k = thermal.conductivity.value;
    let c = thermal.specific_heat.value;
    let kelvin: Vec<f64> = state.enthalpy.iter().map(|h| thermal.state(*h).0).collect();
    // Chaleur reçue par chaque cellule (J).
    let mut heat = vec![0.0; n];

    for axis in 0..3 {
        let stride = grid.stride(axis);
        let flow = k * grid.area(axis) / grid.step[axis] * dt;
        for a in 0..n {
            if grid.place(a)[axis] + 1 < grid.cells[axis] {
                let b = a + stride;
                let q = flow * (kelvin[a] - kelvin[b]);
                heat[a] -= q;
                heat[b] += q;
            }
        }
    }

    let mut out = Burn {
        given: Vec::with_capacity(exposures.len()),
        ..Burn::default()
    };
    let oxygen = ((around.oxygen - LEAST_OXYGEN) / (AIR_OXYGEN - LEAST_OXYGEN)).clamp(0.0, 1.0);
    let flame = (FLAME_CONVECTION + FLAME_RADIATION * (1.0 - (-2.0 * flame_size).exp())) * oxygen;
    let mut gas = vec![0.0; n];
    let mut burning_area = vec![0.0; n];
    let mut lit = vec![false; n];
    let drowned = around.submerged > 0.9;

    let root = |s: f64| s.signum() * s.abs().sqrt();
    for (i, (side, e)) in grid.sides().zip(exposures).enumerate() {
        let cell = side.cell;
        let tc = kelvin[cell];
        let area = grid.area(side.axis) * area_ratio;
        let thick = grid.step[side.axis];
        let across = 2.0 * k / thick;
        out.given.push(0.0);
        let imposed = source.filter(|s| s.face.is_none_or(|f| f == (side.axis, side.positive)));
        if let Some(ts) = imposed.and_then(|s| s.temperature) {
            heat[cell] += across * (ts - tc) * area * dt;
            state.skin[i] = 0.0;
            out.hottest = out.hottest.max(ts);
            continue;
        }
        if e.immersed {
            let q = (e.gas.0 - tc) / (1.0 / e.gas.1 + 1.0 / across);
            heat[cell] += q * area * dt;
            state.skin[i] = 0.0;
            out.hottest = out.hottest.max(tc + q / across);
            continue;
        }
        if e.covered || source.is_some_and(|s| s.insulated) {
            state.skin[i] = 0.0;
            out.hottest = out.hottest.max(tc);
            continue;
        }
        // La matière humide doit aussi chauffer et vaporiser son eau.
        let wet_heat = c + state.water[cell] * (WATER_HEAT + WATER_VAPOR / 350.0);
        let inertia = k * thermal.density * wet_heat;
        let rate = 4.0 / (std::f64::consts::PI * inertia);
        let settle = std::f64::consts::PI * thick * thick * thermal.density * wet_heat / (16.0 * k);
        let keep = (-dt / settle).exp();
        // Flux retourné : l'écart s'efface dans l'épaisseur au rythme du premier mode de la
        // plaque, d²/(π² α), donc θ² en π³/8 ≈ 3,9 fois moins de temps que τ.
        let fade = (-dt * std::f64::consts::PI.powi(3) / (8.0 * settle)).exp();
        let old = state.skin[i];
        let skin = |q: f64| {
            old * if q * old < 0.0 { fade } else { keep }
                + q * q.abs() * rate * settle * (1.0 - keep)
        };
        // Une face brûle si elle est restée à la température où elle se change en gaz.
        let ignition = thermal
            .fuel
            .as_ref()
            .map_or(f64::INFINITY, |f| f.ignition.value);
        let burning = state.burning[cell] && tc + root(old) >= ignition - 2.0;
        let emissivity = thermal.emissivity.value;
        let mut own = *e;
        if burning {
            own.radiation += flame;
        }
        if drowned {
            // L'eau emporte la chaleur bien mieux que l'air (environ 1000 W/(m².K)).
            let q = (around.air - tc) / (1.0 / 1000.0 + 1.0 / across);
            heat[cell] += q * area * dt;
            state.skin[i] = 0.0;
            out.hottest = out.hottest.max(tc.min(BOILING));
            continue;
        }

        // Température de surface : l'unique point où le flux reçu à `ts` donne bien `ts`.
        let mut ts = balance(tc + root(old), |ts| {
            tc + root(skin(gain(ts, &own, around, emissivity, burning))) - ts
        });
        let mut q = gain(ts, &own, around, emissivity, burning);
        if q < 0.0 && ts > around.air && tc <= around.air {
            // Une surface tiède ne refroidit jamais l'objet sous la température de l'air.
            state.skin[i] = 0.0;
            out.hottest = out.hottest.max(tc);
            continue;
        }
        if state.film[cell] > 0.0 && ts > BOILING {
            // Mouillée, la surface ne dépasse pas 100 °C : le reste évapore l'eau.
            let into = (across * (BOILING - tc)).max(-1.0e6);
            let q = gain(BOILING, &own, around, emissivity, burning);
            let gone = ((q - into).max(0.0) * dt / WATER_VAPOR).min(state.film[cell]);
            state.film[cell] -= gone;
            out.steam += gone * area / dt;
            heat[cell] += into * area * dt;
            state.skin[i] = 0.0;
            burning_area[cell] += area;
            out.hottest = out.hottest.max(BOILING);
            continue;
        }

        if let Some(fuel) = &thermal.fuel
            && state.fuel[cell] > 0.0
            && state.foam[cell] <= 0.0
            && oxygen > 0.0
        {
            if burning && ts >= ignition - 1.0 {
                // La surface se change en gaz : elle ne chauffe plus, elle brûle.
                ts = ignition;
                let received = gain(ts, &own, around, emissivity, burning);
                let inward = across * (ts - tc);
                gas[cell] += ((received - inward).max(0.0) / fuel.gasification.value) * area;
                q = inward;
                burning_area[cell] += area;
            } else if (ts >= ignition && (e.pilot || state.burning[cell]))
                || ts >= fuel.autoignition.value
            {
                lit[cell] = true;
            }
        }
        state.skin[i] = if burning && ts == ignition {
            (ts - tc) * (ts - tc).abs()
        } else {
            skin(q)
        };
        heat[cell] += q * area * dt;
        out.hottest = out.hottest.max(ts);
        out.given[i] = e.gas.1 * (e.gas.0 - ts) * area * dt;
    }

    if let Some(s) = source.filter(|s| s.temperature.is_none() && s.power != 0.0) {
        for (cell, joules) in heat.iter_mut().enumerate() {
            let hit = s.face.is_none_or(|(axis, positive)| {
                grid.place(cell)[axis] == if positive { grid.cells[axis] - 1 } else { 0 }
            });
            if hit {
                *joules += s.power * dt;
            }
        }
    }

    burn(state, thermal, mass, &gas, &burning_area, dt, &mut out);
    for cell in 0..n {
        state.foam[cell] = (state.foam[cell] - dt).max(0.0);
        state.film[cell] = (state.film[cell] - DRYING * dt).max(0.0);
        let alive = state.fuel[cell] > 0.0
            && state.film[cell] < WET_ENOUGH
            && state.foam[cell] <= 0.0
            && !drowned
            && oxygen > 0.0;
        if state.burning[cell] {
            state.burning[cell] = alive;
        } else if alive && (lit[cell] || state.creep[cell] >= 1.0) {
            state.burning[cell] = true;
            out.ignited = true;
            if !lit[cell]
                && let Some(fuel) = &thermal.fuel
            {
                // Les flammes voisines viennent d'arriver : la surface est à point.
                for (skin, side) in state.skin.iter_mut().zip(grid.sides()) {
                    if side.cell == cell {
                        let gap = fuel.ignition.value - kelvin[cell];
                        *skin = gap * gap.abs();
                    }
                }
            }
        }
        let solid = state.fuel[cell] * (1.0 - residue(thermal)) + residue(thermal);
        let own = mass * solid.max(0.05);
        let mut joules = heat[cell];
        // L'eau de la matière bout avant que la cellule dépasse 100 °C.
        if state.water[cell] > 0.0 {
            let next = kelvin[cell] + joules / (own * c);
            if next > BOILING && joules > 0.0 {
                let spare = (next - BOILING) * own * c;
                let dried = (spare / WATER_VAPOR).min(state.water[cell] * own);
                state.water[cell] -= dried / own;
                if state.water[cell] < 1e-6 {
                    state.water[cell] = 0.0;
                }
                joules -= dried * WATER_VAPOR;
                out.steam += dried / dt;
            }
        }
        state.enthalpy[cell] = (state.enthalpy[cell] + joules / own).max(0.0);
    }
    creep(state, grid, thermal, &kelvin, oxygen, dt);
    out
}

fn residue(thermal: &Thermal) -> f64 {
    thermal.fuel.as_ref().map_or(1.0, |f| f.residue.value)
}

/// Brûle les gaz de chaque cellule et éteint celles qui n'en donnent plus assez.
fn burn(
    state: &mut HeatState,
    thermal: &Thermal,
    mass: f64,
    gas: &[f64],
    area: &[f64],
    dt: f64,
    out: &mut Burn,
) {
    let Some(fuel) = &thermal.fuel else {
        return;
    };
    let combustible = mass * (1.0 - fuel.residue.value);
    for cell in 0..gas.len() {
        if !state.burning[cell] {
            continue;
        }
        let flow = gas[cell].min(state.fuel[cell] * combustible / dt);
        let power = flow * fuel.combustion.value;
        if state.film[cell] <= 0.0 && (area[cell] <= 0.0 || power < WEAKEST_FLAME * area[cell]) {
            state.burning[cell] = false;
            state.creep[cell] = 0.0;
        }
        state.fuel[cell] = (state.fuel[cell] - flow * dt / combustible).max(0.0);
        if state.fuel[cell] < 1e-6 {
            state.fuel[cell] = 0.0;
        }
        out.power += power;
        out.soot += flow * fuel.soot.value;
    }
}

/// Les flammes avancent de proche en proche sur la surface, même de côté et vers le bas.
fn creep(
    state: &mut HeatState,
    grid: &Grid,
    thermal: &Thermal,
    kelvin: &[f64],
    oxygen: f64,
    dt: f64,
) {
    let Some(fuel) = &thermal.fuel else {
        return;
    };
    let k = thermal.conductivity.value;
    let thin = (0..3)
        .filter(|i| grid.cells[*i] == 1)
        .map(|i| grid.step[i])
        .fold(f64::INFINITY, f64::min);
    for axis in 0..3 {
        let stride = grid.stride(axis);
        for a in 0..grid.len() {
            if grid.place(a)[axis] + 1 >= grid.cells[axis] {
                continue;
            }
            let b = a + stride;
            for (from, to) in [(a, b), (b, a)] {
                if !state.burning[from] || state.burning[to] || state.film[to] > 0.0 {
                    continue;
                }
                let wet = thermal.specific_heat.value
                    + state.water[to] * (WATER_HEAT + WATER_VAPOR / 350.0);
                let gap = (fuel.ignition.value - kelvin[to]).max(20.0);
                let volumic = thermal.density * wet;
                let thick = CREEP_HEATING / (k * volumic * gap * gap);
                let speed = thick.max((2.0 * k / volumic * thick / thin).sqrt());
                state.creep[to] += speed * oxygen * dt / grid.step[axis];
            }
        }
    }
}

/// Verse de l'eau (kg/m²) sur une cellule ; la mousse tient `foam` secondes.
pub fn wet(state: &mut HeatState, cell: usize, water: f64, foam: f64) {
    state.film[cell] = (state.film[cell] + water).min(FILM_MOST);
    state.foam[cell] = state.foam[cell].max(foam);
}
