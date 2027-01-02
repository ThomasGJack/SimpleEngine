//! Volumes de gaz reliés par des ouvertures : masse et énergie, pas à pas.

use se_matter::{GAS_CONSTANT, GasMix, GasState, Library};

use crate::flow::{Jet, Upstream, exchange, gas_flow};

/// Échange de chaleur d'une paroi avec l'air des deux côtés (W/(m².K)) : 8 dedans, 23 dehors.
pub(crate) const WALL_EXCHANGE: f64 = 5.9;
/// Part de l'écart de pression rattrapée au plus en un sous-pas : l'équilibre n'est jamais
/// dépassé, quel que soit le débit.
const APPROACH: f64 = 0.5;
/// Part d'un volume qui peut partir en un sous-pas.
const MOST: f64 = 0.5;
/// Départ d'une flamme (part du combustible).
const SPARK: f64 = 1e-6;
/// Rayon (m) à partir duquel une flamme se plisse et accélère, et accélération la plus forte.
const WRINKLES: (f64, f64) = (0.5, 3.0);

/// Flamme en cours.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Flame {
    /// Part brûlée.
    pub burnt: f64,
    /// Part de la chaleur gardée par les gaz.
    pub kept: f64,
    /// Dilatation des gaz brûlés.
    pub expansion: f64,
}

impl Flame {
    /// Allume un mélange ; `None` s'il ne peut pas brûler.
    #[must_use]
    pub fn light(mix: &GasMix, library: &Library, volume: f64, kelvin: f64) -> Option<Self> {
        if !mix.explosive() {
            return None;
        }
        let full = mix.burn(library, volume, kelvin).ok()??;
        // À pression constante, la flamme est moins chaude qu'en volume fermé.
        let rise = (full.temperature - kelvin) / full.products.gamma(full.temperature);
        Some(Self {
            burnt: SPARK,
            kept: full.kept.clamp(0.1, 1.0),
            expansion: 1.0 + rise / kelvin,
        })
    }
}

/// Un volume, ou l'air de dehors (`infinite`).
#[derive(Debug, Clone)]
pub struct Cell {
    /// Gaz présents.
    pub mix: GasMix,
    /// Température (K).
    pub kelvin: f64,
    /// Énergie interne (J).
    pub energy: f64,
    /// Volume (m³).
    pub volume: f64,
    /// Volume une fois plein (m³).
    pub capacity: f64,
    /// Enveloppe souple.
    pub flexible: bool,
    /// Dehors : rien ne le change.
    pub infinite: bool,
    /// Un liquide : il pousse, mais rien n'en sort.
    pub liquid: bool,
    /// Pression et part condensée.
    pub state: GasState,
    /// Pression autour (Pa).
    pub around: f64,
    /// Température autour (K) et surface des parois (m²) ; `None` : calorifugé.
    pub wall: Option<(f64, f64)>,
    /// Chauffage (W).
    pub heating: f64,
    /// Flamme.
    pub flame: Option<Flame>,
}

impl Cell {
    /// Volume fermé.
    #[must_use]
    pub fn new(mix: GasMix, kelvin: f64, volume: f64) -> Self {
        let mut cell = Self {
            energy: mix.energy(kelvin),
            mix,
            kelvin,
            volume,
            capacity: volume,
            flexible: false,
            infinite: false,
            liquid: false,
            state: GasState::default(),
            around: 0.0,
            wall: None,
            heating: 0.0,
            flame: None,
        };
        cell.settle();
        cell
    }

    /// Air ou liquide de dehors, à cette pression.
    #[must_use]
    pub fn outside(mix: GasMix, kelvin: f64, pressure: f64, liquid: bool) -> Self {
        let mut cell = Self::new(mix, kelvin, 1.0);
        cell.infinite = true;
        cell.liquid = liquid;
        cell.state.pressure = pressure;
        cell
    }

    /// Pression (Pa).
    #[must_use]
    pub fn pressure(&self) -> f64 {
        self.state.pressure
    }

    /// Densité de la partie gazeuse (kg/m³).
    #[must_use]
    pub fn density(&self) -> f64 {
        let wet: f64 = self.state.liquid.iter().map(|(_, m)| m).sum();
        (self.mix.mass() - wet) / (self.volume - self.state.liquid_volume).max(1e-12)
    }

    /// Recalcule température, volume et pression après un changement.
    pub fn settle(&mut self) {
        if self.infinite {
            return;
        }
        if !self.mix.parts().is_empty() {
            self.kelvin = self.mix.temperature(self.energy, self.kelvin);
        }
        if self.flexible {
            self.volume = self.capacity;
            self.state = self.mix.state(self.volume, self.kelvin);
            if self.state.pressure < self.around {
                let moles = self.mix.moles();
                let mut volume = moles * GAS_CONSTANT * self.kelvin / self.around;
                for _ in 0..4 {
                    let p = self.mix.state(volume, self.kelvin).pressure;
                    volume *= p / self.around;
                }
                self.volume = volume.min(self.capacity).max(1e-9);
                self.state = self.mix.state(self.volume, self.kelvin);
                self.state.pressure = self.around;
            }
        } else {
            self.state = self.mix.state(self.volume, self.kelvin);
        }
    }

    /// Change la place laissée au gaz : il fournit le travail qui repousse un piston.
    pub fn stretch(&mut self, volume: f64) {
        let volume = volume.max(1e-9);
        let gamma = self.mix.gamma(self.kelvin);
        // Détente adiabatique exacte, même pour un grand pas.
        let kelvin = self.kelvin * (self.volume / volume).powf(gamma - 1.0);
        self.energy = self.mix.energy(kelvin);
        self.kelvin = kelvin;
        self.volume = volume;
        self.capacity = volume;
        self.settle();
    }

    /// Hausse de pression par mole ajoutée (Pa/mol).
    fn stiffness(&self) -> f64 {
        if self.infinite || self.flexible && self.volume < self.capacity {
            return 0.0;
        }
        self.mix.gamma(self.kelvin) * GAS_CONSTANT * self.kelvin / self.volume
    }

    fn upstream(&self) -> Upstream {
        Upstream {
            pressure: self.pressure(),
            density: self.density(),
            gamma: self.mix.gamma(self.kelvin),
            viscosity: self.mix.viscosity(self.kelvin),
        }
    }

    /// Prend `moles` de vapeur : gaz et enthalpie.
    fn take(&mut self, moles: f64) -> (GasMix, f64) {
        let mut vapour = self.mix.clone();
        for (id, mass) in &self.state.liquid {
            if let Some((gas, _)) = self.mix.parts().iter().find(|(g, _)| g.id == *id) {
                vapour.add(gas, -mass / gas.molar_mass);
            }
        }
        let share = moles / vapour.moles().max(f64::MIN_POSITIVE);
        let out = vapour.scaled(if self.infinite { share } else { share.min(1.0) });
        let enthalpy = out.energy(self.kelvin) + out.moles() * GAS_CONSTANT * self.kelvin;
        if !self.infinite {
            for (gas, n) in out.parts() {
                self.mix.add(gas, -n);
            }
            self.energy -= enthalpy;
            if self.mix.parts().is_empty() {
                self.energy = 0.0;
            }
        }
        (out, enthalpy)
    }

    fn give(&mut self, mix: &GasMix, enthalpy: f64) {
        if self.infinite {
            return;
        }
        for (gas, n) in mix.parts() {
            self.mix.add(gas, *n);
        }
        self.energy += enthalpy;
    }

    /// Chauffage, parois et flamme pendant `h` secondes.
    fn react(&mut self, library: &Library, h: f64) {
        if self.infinite {
            return;
        }
        self.energy += self.heating * h;
        if let Some((outside, area)) = self.wall {
            let heat = self.mix.heat(self.kelvin);
            if heat > 0.0 {
                let share = 1.0 - (-WALL_EXCHANGE * area * h / heat).exp();
                self.energy += (outside - self.kelvin) * heat * share;
            }
        }
        // Un gaz ne descend pas sous quelques kelvins.
        self.energy = self.energy.max(self.mix.energy(2.0));
        if let Some(flame) = self.flame {
            self.flame = self.burn(library, flame, h);
        }
    }

    /// Fait avancer la flamme : une boule qui grandit depuis l'étincelle.
    fn burn(&mut self, library: &Library, mut flame: Flame, h: f64) -> Option<Flame> {
        let radius = (self.volume * 0.75 / std::f64::consts::PI).cbrt();
        let x = flame.burnt;
        let filled = x * flame.expansion / (1.0 + x * (flame.expansion - 1.0));
        let squeeze = (self.pressure() / self.around.max(1e4)).max(1.0);
        let gamma = self.mix.gamma(self.kelvin);
        let wrinkle = (filled.cbrt() * radius / WRINKLES.0)
            .cbrt()
            .clamp(1.0, WRINKLES.1);
        let speed = self.mix.burning_velocity().max(0.01) * wrinkle;
        let rate = 3.0 * speed / radius * squeeze.powf(1.0 / gamma) * filled.powf(2.0 / 3.0);
        // Le départ, trop petit pour un sous-pas, suit la solution exacte.
        let grown = (x.cbrt() + rate * h / (3.0 * x.powf(2.0 / 3.0))).powi(3);
        flame.burnt = grown.min(1.0);
        let share = if flame.burnt > 0.999 {
            1.0
        } else {
            (flame.burnt - x) / (1.0 - x)
        };
        let (products, heat) = self.mix.react(library, share).ok()??;
        // Les énergies partent de 0 K : la différence entre avant et après compte aussi.
        let shift = products.energy(298.15) - self.mix.energy(298.15);
        self.energy += heat * flame.kept + shift;
        self.mix = products;
        (share < 1.0).then_some(flame)
    }
}

/// Ouverture entre deux volumes de la liste.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Opening {
    /// Départ et arrivée.
    pub ends: (usize, usize),
    /// Diamètre laissé par la vanne (m).
    pub diameter: f64,
    /// Longueur (m).
    pub length: f64,
    /// Clapet anti-retour.
    pub one_way: bool,
    /// Pompe : débit (m³/s) et écart de pression maximal (Pa). Arrêtée, elle bloque tout.
    pub pump: Option<(f64, f64)>,
}

/// Ce qui est passé par une ouverture pendant un pas.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Passed {
    /// Jet moyen ; débit et vitesse négatifs : le gaz revient en arrière.
    pub jet: Jet,
    /// Volume échangé à pression égale (m³/s), dans chaque sens.
    pub mixing: f64,
}

/// Avance tous les volumes de `dt` secondes en `steps` sous-pas. `watch` est appelé après
/// chacun et peut changer un volume (paroi qui cède).
pub fn advance(
    cells: &mut [Cell],
    openings: &[Opening],
    library: &Library,
    gravity: f64,
    dt: f64,
    steps: usize,
    mut watch: impl FnMut(&mut [Cell]),
) -> Vec<Passed> {
    let mut passed = vec![Passed::default(); openings.len()];
    let h = dt / steps.max(1) as f64;
    for _ in 0..steps.max(1) {
        for cell in cells.iter_mut() {
            cell.react(library, h);
        }
        for (opening, total) in openings.iter().zip(&mut passed) {
            let now = cross(cells, opening, gravity, h);
            let share = h / dt;
            total.jet.mass_flow += now.jet.mass_flow * share;
            total.jet.speed += now.jet.speed * share;
            total.jet.thrust += now.jet.thrust * share;
            total.jet.sonic |= now.jet.sonic;
            total.mixing += now.mixing * share;
        }
        for cell in cells.iter_mut() {
            cell.settle();
        }
        watch(cells);
    }
    passed
}

fn cross(cells: &mut [Cell], opening: &Opening, gravity: f64, h: f64) -> Passed {
    let (a, b) = opening.ends;
    if a == b || cells.len() <= a.max(b) || opening.diameter <= 0.0 {
        return Passed::default();
    }
    if let Some((flow, most)) = opening.pump {
        return pump(cells, (a, b), flow, most, h);
    }
    let forward = cells[a].pressure() >= cells[b].pressure();
    let (up, down) = if forward { (a, b) } else { (b, a) };
    let gap = cells[up].pressure() - cells[down].pressure();
    let mut out = Passed::default();
    if gap > 0.0 && !cells[up].liquid && (forward || !opening.one_way) {
        let source = cells[up].upstream();
        let mut jet = gas_flow(
            &source,
            cells[down].pressure(),
            opening.diameter,
            opening.length,
        );
        let vapour = cells[up].state.vapour;
        let molar = source.density * (cells[up].volume - cells[up].state.liquid_volume)
            / vapour.max(f64::MIN_POSITIVE);
        let wanted = jet.mass_flow * h / molar.max(1e-6);
        let stiff = cells[up].stiffness() + cells[down].stiffness();
        let mut most = f64::MAX;
        if stiff > 0.0 {
            most = most.min(APPROACH * gap / stiff);
        }
        if !cells[up].infinite {
            most = most.min(MOST * vapour);
        }
        let moles = wanted.min(most);
        if moles > 0.0 {
            let share = moles / wanted;
            jet.mass_flow *= share;
            jet.speed *= share;
            jet.thrust *= share * share;
            let (mix, enthalpy) = cells[up].take(moles);
            cells[down].give(&mix, enthalpy);
        } else {
            jet = Jet::default();
        }
        if !forward {
            jet.mass_flow = -jet.mass_flow;
            jet.speed = -jet.speed;
        }
        out.jet = jet;
    }
    if !opening.one_way && !cells[a].liquid && !cells[b].liquid {
        out.mixing = mix(cells, opening, gravity, h, out.jet.speed.abs());
    }
    out
}

/// Mélange de deux volumes à la même pression. Un courant d'air l'empêche de remonter.
fn mix(cells: &mut [Cell], opening: &Opening, gravity: f64, h: f64, speed: f64) -> f64 {
    let (a, b) = opening.ends;
    let (pa, pb) = (cells[a].pressure(), cells[b].pressure());
    let mean = f64::midpoint(pa, pb);
    if mean <= 0.0 || (pa - pb).abs() > 0.05 * mean {
        return 0.0;
    }
    let area = std::f64::consts::FRAC_PI_4 * opening.diameter * opening.diameter;
    let free = exchange(
        opening.diameter,
        opening.length,
        (cells[a].density(), cells[b].density()),
        gravity,
    );
    let flow = free - speed * area / 2.0;
    let room = |c: &Cell| if c.infinite { f64::MAX } else { c.volume };
    let volume = (flow * h).min(0.2 * room(&cells[a]).min(room(&cells[b])));
    if volume <= 0.0 {
        return 0.0;
    }
    let moles = |c: &Cell| volume * mean / (GAS_CONSTANT * c.kelvin);
    let (na, nb) = (moles(&cells[a]), moles(&cells[b]));
    let from_a = cells[a].take(na);
    let from_b = cells[b].take(nb);
    cells[b].give(&from_a.0, from_a.1);
    cells[a].give(&from_b.0, from_b.1);
    volume / h
}

/// Pompe : elle prend un volume fixe à l'aspiration et chauffe le gaz en le comprimant.
fn pump(cells: &mut [Cell], (a, b): (usize, usize), flow: f64, most: f64, h: f64) -> Passed {
    let (low, high) = (cells[a].pressure(), cells[b].pressure());
    if flow <= 0.0 || low <= 0.0 || cells[a].liquid {
        return Passed::default();
    }
    // Près de sa limite, le débit tombe.
    let ease = ((most - (high - low)) / (0.05 * most).max(1.0)).clamp(0.0, 1.0);
    let volume = cells[a].volume - cells[a].state.liquid_volume;
    let density = cells[a].state.vapour / volume.max(1e-12);
    let mut moles = flow * ease * h * density;
    if !cells[a].infinite {
        moles = moles.min(MOST * cells[a].state.vapour);
    }
    let stiff = cells[b].stiffness();
    if stiff > 0.0 {
        moles = moles.min(APPROACH * (most - (high - low)).max(0.0) / stiff);
    }
    if moles <= 0.0 {
        return Passed::default();
    }
    let gamma = cells[a].mix.gamma(cells[a].kelvin);
    let kelvin = cells[a].kelvin;
    let (mix, enthalpy) = cells[a].take(moles);
    let ratio = (high / low).max(1.0);
    let work = gamma / (gamma - 1.0)
        * GAS_CONSTANT
        * kelvin
        * mix.moles()
        * (ratio.powf((gamma - 1.0) / gamma) - 1.0);
    cells[b].give(&mix, enthalpy + work);
    Passed {
        jet: Jet {
            mass_flow: mix.mass() / h,
            ..Jet::default()
        },
        mixing: 0.0,
    }
}
