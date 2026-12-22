//! Rotor d'hélicoptère ou de drone : théorie des éléments de pale et de la quantité de
//! mouvement (Leishman, « Principles of Helicopter Aerodynamics », chapitres 2 à 5).
//!
//! La vitesse induite (l'air que le rotor pousse vers le bas) suit l'équilibre avec un court
//! retard. Le régime vient du couple moteur moins le couple des pales : quand la machine
//! descend moteur coupé, l'air remonte à travers le disque et entretient la rotation, c'est
//! l'autorotation, sans règle spéciale.

use std::f32::consts::PI;

use super::air::Air;

/// Pente de portance d'une pale (par radian).
const BLADE_SLOPE: f32 = 5.73;
/// Surcoût de la puissance induite d'un vrai rotor (pertes en bout, répartition inégale).
const INDUCED_LOSS: f32 = 1.15;
/// Charge de pale (Ct/σ) où les pales décrochent.
const BLADE_STALL: f32 = 0.16;
/// Charge de pale à la poussée maximale d'un rotor bien dimensionné.
const DESIGN_LOADING: f32 = 0.11;
/// Temps (s) que met l'air à prendre sa nouvelle vitesse.
const INFLOW_LAG: f32 = 0.08;

/// Rotor, en unités réelles.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rotor {
    /// Rayon (m).
    pub radius: f32,
    /// Nombre de pales.
    pub blades: f32,
    /// Corde d'une pale (m).
    pub chord: f32,
    /// Vrillage du pied au bout (rad), négatif : le bout est moins calé.
    pub twist: f32,
    /// Traînée de profil d'une pale.
    pub drag: f32,
    /// Régime nominal (rad/s).
    pub speed: f32,
    /// Inertie de rotation de toutes les pales (kg·m²).
    pub inertia: f32,
}

/// Air reçu par un rotor, dans son repère.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RotorAir {
    /// Vitesse du rotor dans l'air le long de son axe (m/s), positive en montée.
    pub climb: f32,
    /// Vitesse dans le plan du disque (m/s).
    pub edge: f32,
    /// Densité de l'air (kg/m³).
    pub density: f32,
    /// Hauteur du disque au-dessus du sol (m).
    pub height: f32,
}

impl Default for RotorAir {
    fn default() -> Self {
        Self {
            climb: 0.0,
            edge: 0.0,
            density: 1.225,
            height: f32::INFINITY,
        }
    }
}

/// Ce qui change d'un pas à l'autre.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct RotorState {
    /// Régime (rad/s).
    pub speed: f32,
    /// Vitesse induite (m/s), positive vers le bas.
    pub inflow: f32,
}

/// Efforts d'un rotor.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct RotorLoad {
    /// Poussée le long de l'axe (N).
    pub thrust: f32,
    /// Couple qui freine les pales (N·m) ; négatif quand l'air les entraîne.
    pub torque: f32,
    /// Force dans le plan du disque, opposée au déplacement (N).
    pub drag: f32,
    /// Part de la charge de décrochage des pales, de 0 à 1.
    pub stall: f32,
}

/// Vitesse induite rapportée à celle du stationnaire, selon la montée `x` et la vitesse dans le
/// plan `edge`, rapportées de même.
///
/// Montée et moulinet : quantité de mouvement exacte. Entre les deux, l'écoulement tourbillonne
/// et seul un ajustement des mesures existe (Leishman, équation 2.96).
pub fn induced_ratio(x: f32, edge: f32) -> f32 {
    let axial = if x >= 0.0 {
        -0.5 * x + (0.25 * x * x + 1.0).sqrt()
    } else if x > -2.0 {
        1.0 + x * (-1.125 + x * (-1.372 + x * (-1.718 - 0.655 * x)))
    } else {
        -0.5 * x - (0.25 * x * x - 1.0).max(0.0).sqrt()
    };
    let mix = {
        let t = edge.clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    if mix <= 0.0 {
        return axial;
    }
    // Glauert : v² (μ² + (x + v)²) = 1.
    let (mut low, mut high) = (0.0_f32, 1.0 / edge.max(1e-3));
    for _ in 0..18 {
        let v = 0.5 * (low + high);
        let flow = edge * edge + (x + v) * (x + v);
        if v * v * flow < 1.0 {
            low = v
        } else {
            high = v
        }
    }
    axial + (0.5 * (low + high) - axial) * mix
}

/// Poussée gagnée près du sol à puissance égale (Cheeseman et Bennett, 1955) :
/// `1 / (1 − (R / 4z)²)`, plafonnée à un demi-rayon du sol.
pub fn ground_cushion(height: f32, radius: f32, edge_ratio: f32) -> f32 {
    let ratio = radius / (4.0 * height.max(0.5 * radius));
    // En avançant, le rotor sort de son coussin d'air.
    1.0 / (1.0 - ratio * ratio / (1.0 + edge_ratio * edge_ratio))
}

impl Rotor {
    /// Rotor qui donne la poussée `thrust` (N) avec la figure de mérite `merit` au niveau de la
    /// mer, pales à mi-chemin du décrochage. `tip` : vitesse du bout des pales (m/s) ; `mass` :
    /// masse des pales (kg).
    pub fn sized(radius: f32, thrust: f32, merit: f32, tip: f32, mass: f32) -> Self {
        let density = Air::standard(0.0).density;
        let disc = PI * radius * radius;
        let press = density * disc * tip * tip;
        let solidity = (thrust / (DESIGN_LOADING * press)).clamp(0.005, 0.5);
        let inflow = (thrust / (2.0 * density * disc)).sqrt();
        // La figure de mérite dit ce que coûte le frottement des pales, la perte induite mise
        // à part.
        let friction = thrust * inflow * (1.0 / merit.clamp(0.1, 1.0) - INDUCED_LOSS);
        let drag = (friction * 8.0 / (solidity * press * tip)).clamp(0.004, 0.2);
        let blades = 2.0;
        Self {
            radius,
            blades,
            chord: solidity * PI * radius / blades,
            twist: -0.14,
            drag,
            speed: tip / radius,
            // Des barres tournant autour d'un bout.
            inertia: (mass * radius * radius / 3.0).max(1e-7),
        }
    }

    /// Surface du disque (m²).
    pub fn disc(&self) -> f32 {
        PI * self.radius * self.radius
    }

    /// Plénitude : surface des pales rapportée à celle du disque.
    pub fn solidity(&self) -> f32 {
        self.blades * self.chord / (PI * self.radius)
    }

    /// Vitesse induite en stationnaire pour une poussée (N) : `√(T / 2ρA)`.
    pub fn hover_inflow(&self, thrust: f32, density: f32) -> f32 {
        (thrust.abs() / (2.0 * density * self.disc()).max(1e-6)).sqrt()
    }

    /// Efforts à un régime, une vitesse induite et un pas collectif (rad, au pied des pales).
    pub fn load(&self, state: &RotorState, collective: f32, air: &RotorAir) -> RotorLoad {
        let tip = state.speed.abs() * self.radius;
        if tip < 1.0 {
            // Pales arrêtées : une croix dans le vent.
            let area = self.blades * self.chord * self.radius;
            let climb = air.climb;
            return RotorLoad {
                thrust: -0.5 * air.density * 1.2 * area * climb * climb.abs(),
                drag: 0.5 * air.density * 0.1 * area * air.edge * air.edge,
                ..RotorLoad::default()
            };
        }
        let sigma = self.solidity();
        let advance = (air.edge / tip).min(1.0);
        let through = air.climb + state.inflow;
        let lambda = through / tip;
        let mu2 = advance * advance;
        let loading = 0.5
            * BLADE_SLOPE
            * (collective / 3.0 * (1.0 + 1.5 * mu2) + 0.25 * self.twist * (1.0 + mu2)
                - 0.5 * lambda);
        // Charge de pale plafonnée en douceur : au-delà, les pales décrochent.
        let stall = (loading.abs() / BLADE_STALL).powi(6);
        let loading = loading / (1.0 + stall).powf(1.0 / 6.0);
        let press = air.density * self.disc() * tip * tip;
        let thrust = loading * sigma * press;
        // Pales décrochées : traînée de profil multipliée.
        let profile =
            sigma * self.drag / 8.0 * press * tip * (1.0 + 4.0 * (stall / (1.0 + stall)).powi(2));
        let induced = thrust * (air.climb + INDUCED_LOSS * state.inflow);
        RotorLoad {
            thrust,
            torque: (induced + profile * (1.0 + 3.0 * mu2)) / (tip / self.radius),
            // Le reste de la puissance de profil (4,65 μ²) est payé par l'avancement.
            drag: profile * 1.65 * advance / tip,
            stall: stall / (1.0 + stall),
        }
    }

    /// Vitesse induite d'équilibre pour une poussée (m/s).
    pub fn inflow_for(&self, thrust: f32, air: &RotorAir) -> f32 {
        let hover = self.hover_inflow(thrust, air.density);
        if hover < 1e-3 {
            return 0.0;
        }
        let sign = thrust.signum();
        let ratio = induced_ratio(sign * air.climb / hover, air.edge / hover);
        let cushion = if thrust > 0.0 {
            ground_cushion(air.height, self.radius, air.edge / hover)
        } else {
            1.0
        };
        sign * hover * ratio / cushion
    }

    /// Avance d'un pas : l'air prend sa vitesse, le régime suit le couple moteur (N·m).
    pub fn advance(
        &self,
        state: &RotorState,
        collective: f32,
        engine: f32,
        air: &RotorAir,
        dt: f32,
    ) -> (RotorState, RotorLoad) {
        let load = self.load(state, collective, air);
        let target = self.inflow_for(load.thrust, air);
        let inflow = state.inflow + (target - state.inflow) * (1.0 - (-dt / INFLOW_LAG).exp());
        let speed = state.speed + (engine - load.torque) / self.inertia.max(1e-4) * dt;
        let next = RotorState {
            speed: speed.clamp(0.0, 2.0 * self.speed),
            inflow,
        };
        (next, load)
    }

    /// Équilibre à un régime donné : vitesse induite et efforts.
    pub fn settle(&self, speed: f32, collective: f32, air: &RotorAir) -> (RotorState, RotorLoad) {
        let mut state = RotorState { speed, inflow: 0.0 };
        for _ in 0..200 {
            let load = self.load(&state, collective, air);
            state.inflow += 0.2 * (self.inflow_for(load.thrust, air) - state.inflow);
        }
        (state, self.load(&state, collective, air))
    }

    /// Pas collectif (rad) qui donne une poussée (N) à un régime, à l'équilibre.
    pub fn collective_for(&self, thrust: f32, speed: f32, air: &RotorAir) -> f32 {
        self.pitch_for(thrust, speed, self.inflow_for(thrust, air), air)
    }

    /// Comme [`Self::collective_for`], la vitesse induite étant connue.
    pub fn pitch_for(&self, thrust: f32, speed: f32, inflow: f32, air: &RotorAir) -> f32 {
        let tip = (speed * self.radius).max(1.0);
        let wanted = thrust / (air.density * self.disc() * tip * tip * self.solidity()).max(1e-6);
        // Inverse du plafond de décrochage.
        let share = (wanted.abs() / BLADE_STALL).min(0.98).powi(6);
        let wanted =
            wanted.clamp(-0.98 * BLADE_STALL, 0.98 * BLADE_STALL) / (1.0 - share).powf(1.0 / 6.0);
        let lambda = (air.climb + inflow) / tip;
        let mu2 = (air.edge / tip).min(1.0).powi(2);
        3.0 * (2.0 * wanted / BLADE_SLOPE + 0.5 * lambda - 0.25 * self.twist * (1.0 + mu2))
            / (1.0 + 1.5 * mu2)
    }

    /// Vitesse de l'air sous le rotor (m/s) à une distance (m) : le souffle double en se
    /// resserrant, puis s'étale en s'éloignant.
    pub fn wash(&self, inflow: f32, distance: f32) -> f32 {
        let far = distance.max(0.0) / self.radius;
        let contracted = inflow * (1.0 + far / (1.0 + far * far).sqrt());
        contracted / (1.0 + (far / 6.0).powi(2)).sqrt()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Rotor principal d'un Robinson R22 : 3,83 m, deux pales de 18 cm, 530 tr/min.
    fn r22() -> Rotor {
        Rotor {
            radius: 3.83,
            blades: 2.0,
            chord: 0.183,
            twist: -0.14,
            drag: 0.010,
            speed: 55.5,
            inertia: 230.0,
        }
    }
    const WEIGHT: f32 = 622.0 * 9.81;

    #[test]
    fn hover_power_is_the_one_of_the_formula() {
        let (r, air) = (r22(), RotorAir::default());
        let pitch = r.collective_for(WEIGHT, r.speed, &air);
        let (state, load) = r.settle(r.speed, pitch, &air);
        assert!((load.thrust / WEIGHT - 1.0).abs() < 0.01, "{load:?}");
        // vi = √(T/2ρA), P = κ T vi + ρ A (ΩR)³ σ Cd / 8.
        let vi = (WEIGHT / (2.0 * 1.225 * r.disc())).sqrt();
        assert!((state.inflow / vi - 1.0).abs() < 0.01, "{state:?} {vi}");
        let tip = r.speed * r.radius;
        let expected =
            1.15 * WEIGHT * vi + r.solidity() * 0.010 / 8.0 * 1.225 * r.disc() * tip.powi(3);
        let power = load.torque * r.speed;
        assert!((power / expected - 1.0).abs() < 0.01, "{power} {expected}");
        // Un vrai R22 demande environ 75 à 90 kW en stationnaire, pertes comprises.
        assert!((60_000.0..95_000.0).contains(&power), "{power}");
        assert!((0.05..0.35).contains(&pitch), "{pitch}");
    }

    #[test]
    fn near_the_ground_and_at_speed_less_power_is_needed() {
        let r = r22();
        let power = |air: RotorAir| {
            let pitch = r.collective_for(WEIGHT, r.speed, &air);
            r.settle(r.speed, pitch, &air).1.torque * r.speed
        };
        let free = power(RotorAir::default());
        let low = power(RotorAir {
            height: 3.0,
            ..RotorAir::default()
        });
        let cruise = power(RotorAir {
            edge: 25.0,
            ..RotorAir::default()
        });
        assert!(low < 0.95 * free, "{low} {free}");
        assert!(cruise < 0.75 * free, "{cruise} {free}");
        // Cheeseman et Bennett : à un rayon du sol, 6,7 % de poussée en plus.
        assert!((ground_cushion(3.83, 3.83, 0.0) - 1.066_7).abs() < 0.001);
    }

    #[test]
    fn the_inflow_curve_is_continuous_and_matches_the_books() {
        assert!((induced_ratio(0.0, 0.0) - 1.0).abs() < 1e-6);
        // Montée à 2 vh : √2 − 1 ; descente à −3 vh : 1,5 − √1,25.
        assert!((induced_ratio(2.0, 0.0) - 0.414).abs() < 0.001);
        assert!((induced_ratio(-3.0, 0.0) - 0.382).abs() < 0.001);
        // Vol rapide : v ≈ 1/μ.
        assert!((induced_ratio(0.0, 5.0) - 0.2).abs() < 0.001);
        let mut last = induced_ratio(-5.0, 0.0);
        for i in 1..=1000 {
            let next = induced_ratio(-5.0 + i as f32 * 0.01, 0.0);
            assert!((next - last).abs() < 0.11, "{i} {last} {next}");
            last = next;
        }
    }

    /// Chute verticale moteur coupé : le rotor se met à tourner seul et freine comme un
    /// parachute de même disque, Cx voisin de 1,1 (Leishman, 5.8).
    #[test]
    fn autorotation_settles_like_a_parachute_of_the_same_disc() {
        let r = r22();
        let mass = 622.0;
        let mut state = RotorState {
            speed: r.speed,
            inflow: 7.0,
        };
        let (mut fall, dt) = (0.0_f32, 1.0 / 400.0);
        for _ in 0..400 * 60 {
            let air = RotorAir {
                climb: -fall,
                ..RotorAir::default()
            };
            // Le pilote tient le régime avec le pas collectif.
            let pitch = 0.09 + 0.01 * (state.speed - r.speed);
            let (next, load) = r.advance(&state, pitch, 0.0, &air, dt);
            state = next;
            fall += (9.81 - load.thrust / mass) * dt;
        }
        assert!(
            state.speed > 0.7 * r.speed,
            "les pales tournent : {state:?}"
        );
        let cx = WEIGHT / (0.5 * 1.225 * fall * fall * r.disc());
        assert!(
            (0.95..1.4).contains(&cx),
            "Cx {cx}, chute {fall} m/s, {state:?}"
        );
    }
}
