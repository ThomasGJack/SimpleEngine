//! Parachute et montgolfière.

use super::air::Air;

/// Pesanteur (m/s²).
const GRAVITY: f32 = 9.81;
/// Chaleur massique de l'air à pression constante (J/(kg·K)).
const AIR_HEAT: f32 = 1_005.0;
/// Diamètres parcourus par une voile avant d'être pleine (Knacke).
const FILL_DISTANCE: f32 = 8.0;

/// Parachute rond ou aile de secours.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Parachute {
    /// Surface de toile (m²).
    pub area: f32,
    /// Coefficient de traînée (0,75 à 0,8 pour un rond).
    pub drag: f32,
}

impl Parachute {
    /// Diamètre de la toile (m).
    pub fn diameter(&self) -> f32 {
        (4.0 * self.area.max(0.0) / std::f32::consts::PI).sqrt()
    }

    /// Ouverture (0 à 1) après `dt` secondes : la voile se remplit en huit diamètres parcourus.
    pub fn opened(&self, open: f32, speed: f32, dt: f32) -> f32 {
        let distance = FILL_DISTANCE * self.diameter().max(0.1);
        (open + speed.abs() * dt / distance).clamp(0.0, 1.0)
    }

    /// Force de freinage (N) à une vitesse d'air (m/s).
    pub fn force(&self, open: f32, speed: f32, density: f32) -> f32 {
        // La surface croît comme le carré du temps de remplissage.
        0.5 * density * self.drag * self.area * open * open * speed * speed
    }

    /// Vitesse de chute stable (m/s) d'une masse (kg).
    pub fn descent_speed(&self, mass: f32, density: f32) -> f32 {
        (2.0 * mass.max(0.0) * GRAVITY / (density * self.drag * self.area).max(1e-6)).sqrt()
    }
}

/// Enveloppe de montgolfière.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Balloon {
    /// Volume (m³).
    pub volume: f32,
    /// Puissance du brûleur (W).
    pub burner: f32,
    /// Chaleur perdue par la toile (W/K).
    pub loss: f32,
    /// Température que la toile supporte (K).
    pub limit: f32,
}

impl Default for Balloon {
    /// Ballon de loisir de 2 200 m³, trois personnes.
    fn default() -> Self {
        Self {
            volume: 2_200.0,
            burner: 2_500_000.0,
            loss: 4_500.0,
            limit: 393.0,
        }
    }
}

impl Balloon {
    /// Portance nette de l'air chaud (N) : `(ρ dehors − ρ dedans) V g`.
    pub fn lift(&self, inside: f32, air: &Air) -> f32 {
        (air.density - air.density_at_temperature(inside)) * self.volume * GRAVITY
    }

    /// Température intérieure (K) qui porte une masse (kg), si la toile la supporte.
    pub fn temperature_for(&self, mass: f32, air: &Air) -> Option<f32> {
        let inside = air.density - mass / self.volume.max(1e-3);
        if inside <= 0.0 {
            return None;
        }
        let temperature = air.temperature * air.density / inside;
        (temperature <= self.limit).then_some(temperature)
    }

    /// Température intérieure après `dt` secondes ; `burn` de 0 à 1, `vent` (soupape) de 0 à 1.
    pub fn heated(&self, inside: f32, burn: f32, vent: f32, air: &Air, dt: f32) -> f32 {
        let mass = air.density_at_temperature(inside) * self.volume;
        let excess = inside - air.temperature;
        // La soupape vide l'air chaud en une vingtaine de secondes.
        let vented = vent.clamp(0.0, 1.0) * mass * AIR_HEAT / 20.0;
        let power = burn.clamp(0.0, 1.0) * self.burner - (self.loss + vented) * excess;
        (inside + power / (mass * AIR_HEAT).max(1.0) * dt).clamp(air.temperature, self.limit)
    }

    /// Masse d'air entraînée par l'enveloppe quand elle accélère (kg) : celle de l'intérieur,
    /// plus la moitié du volume déplacé (sphère).
    pub fn carried_air(&self, inside: f32, air: &Air) -> f32 {
        (air.density_at_temperature(inside) + 0.5 * air.density) * self.volume
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_parachutist_lands_at_a_survivable_speed() {
        let chute = Parachute {
            area: 50.0,
            drag: 0.75,
        };
        // 100 kg sous 50 m² : environ 6,5 m/s.
        let expected = chute.descent_speed(100.0, 1.225);
        assert!((expected - 6.54).abs() < 0.05, "{expected}");
        let (mut open, mut fall, dt) = (0.0, 50.0_f32, 0.005);
        for _ in 0..4000 {
            open = chute.opened(open, fall, dt);
            fall += (GRAVITY - chute.force(open, fall, 1.225) / 100.0) * dt;
        }
        assert!((fall / expected - 1.0).abs() < 0.01, "{fall}");
    }

    #[test]
    fn a_balloon_floats_when_the_air_is_hot_enough() {
        let (balloon, air) = (Balloon::default(), Air::standard(0.0));
        // Règle des aérostiers : à 100 °C, un mètre cube porte environ 0,28 kg.
        let per = balloon.lift(373.15, &air) / GRAVITY / balloon.volume;
        assert!((per - 0.279).abs() < 0.005, "{per}");
        let need = balloon.temperature_for(550.0, &air).unwrap();
        assert!((balloon.lift(need, &air) / GRAVITY - 550.0).abs() < 0.5);
        assert!(balloon.temperature_for(5_000.0, &air).is_none());
        // Le brûleur chauffe, la soupape refroidit, la toile ne fond pas.
        let mut inside = need;
        for _ in 0..600 {
            inside = balloon.heated(inside, 1.0, 0.0, &air, 0.1);
        }
        assert!(inside > need + 10.0 && inside <= balloon.limit);
        let vented = balloon.heated(inside, 0.0, 1.0, &air, 5.0);
        assert!(vented < inside - 5.0, "{inside} {vented}");
    }
}
