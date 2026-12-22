//! Hélices et réacteurs : poussée selon la vitesse et la densité de l'air.

use std::f32::consts::PI;

use super::air::Air;

/// Hélice entraînée par un arbre.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Propeller {
    /// Diamètre (m).
    pub diameter: f32,
    /// Part de la puissance qui n'est pas perdue en frottement des pales (0,8 à 0,9).
    pub efficiency: f32,
}

impl Propeller {
    /// Surface du disque (m²).
    pub fn disc(&self) -> f32 {
        0.25 * PI * self.diameter * self.diameter
    }

    /// Poussée (N) et vitesse induite dans le disque (m/s), pour une puissance à l'arbre (W) et
    /// une vitesse d'avancement (m/s) : `P η = T (V + v)`, `T = 2 ρ A v (V + v)`.
    pub fn thrust(&self, power: f32, speed: f32, density: f32) -> (f32, f32) {
        let useful = power * self.efficiency;
        let k = 2.0 * density * self.disc();
        if useful <= 0.0 || k <= 0.0 {
            return (0.0, 0.0);
        }
        let speed = speed.max(0.0);
        // Racine unique de k v (V + v)² = P, par Newton depuis la valeur à l'arrêt.
        let mut v = (useful / k).cbrt();
        for _ in 0..12 {
            let flow = speed + v;
            let error = k * v * flow * flow - useful;
            v = (v - error / (k * flow * (flow + 2.0 * v))).max(0.0);
        }
        (k * v * (speed + v), v)
    }

    /// Traînée (N) d'une hélice qui tourne à vide, poussée par l'air ; 0 en drapeau.
    pub fn windmill_drag(&self, speed: f32, density: f32) -> f32 {
        0.5 * density * 0.1 * self.disc() * speed * speed.abs()
    }
}

/// Part de la puissance d'un moteur à pistons sans compresseur, selon la densité rapportée à
/// celle du sol (Gagg et Ferrar, 1934).
pub fn piston_power(density_ratio: f32) -> f32 {
    (density_ratio - (1.0 - density_ratio) / 7.55).clamp(0.0, 1.2)
}

/// Réacteur à double flux.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Jet {
    /// Poussée au sol, à l'arrêt (N).
    pub thrust: f32,
    /// Temps de montée en régime (s).
    pub spool: f32,
    /// Consommation (kg de carburant par newton et par seconde).
    pub burn: f32,
}

impl Jet {
    /// Poussée (N) à un régime de 0 à 1 (Mattingly) :
    /// `T₀ (0,568 + 0,25 (1,2 − M)³) (ρ/ρ₀)^0,6`.
    pub fn thrust(&self, level: f32, speed: f32, air: &Air) -> f32 {
        let mach = (speed / air.sound_speed()).clamp(0.0, 1.2);
        let ram = 0.568 + 0.25 * (1.2 - mach).powi(3);
        self.thrust * level.clamp(0.0, 1.0) * ram * air.density_ratio().powf(0.6)
    }

    /// Régime après `dt` secondes, vers celui que demande la manette.
    pub fn spooled(&self, level: f32, wanted: f32, dt: f32) -> f32 {
        level + (wanted.clamp(0.0, 1.0) - level) * (1.0 - (-dt / self.spool.max(0.01)).exp())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_propeller_follows_momentum_theory() {
        let p = Propeller {
            diameter: 1.9,
            efficiency: 0.85,
        };
        // À l'arrêt : T = (2 ρ A P²)^(1/3).
        let (static_thrust, _) = p.thrust(120_000.0, 0.0, 1.225);
        let ideal = (2.0 * 1.225 * p.disc() * (120_000.0_f32 * 0.85).powi(2)).cbrt();
        assert!((static_thrust / ideal - 1.0).abs() < 0.001);
        // En croisière, le rendement approche celui des pales ; la poussée baisse avec la vitesse.
        let (cruise, v) = p.thrust(120_000.0, 60.0, 1.225);
        assert!(cruise < 0.5 * static_thrust);
        assert!((cruise * (60.0 + v) / 102_000.0 - 1.0).abs() < 0.001);
        assert!((0.78..0.85).contains(&(cruise * 60.0 / 120_000.0)));
        assert_eq!(p.thrust(0.0, 30.0, 1.225), (0.0, 0.0));
    }

    #[test]
    fn engines_lose_strength_with_altitude() {
        let ratio = Air::standard(3_000.0).density_ratio();
        // Un moteur atmosphérique garde environ 70 % de sa puissance à 3 000 m.
        assert!((piston_power(ratio) - 0.71).abs() < 0.03);
        let jet = Jet {
            thrust: 120_000.0,
            spool: 3.0,
            burn: 1.0e-5,
        };
        let ground = jet.thrust(1.0, 0.0, &Air::standard(0.0));
        assert!((ground / 120_000.0 - 1.0).abs() < 0.001);
        let high = Air::standard(11_000.0);
        let cruise = jet.thrust(1.0, 0.8 * high.sound_speed(), &high);
        assert!((0.2..0.4).contains(&(cruise / ground)), "{cruise}");
        assert!((jet.spooled(0.0, 1.0, 3.0) - 0.632).abs() < 0.001);
    }
}
