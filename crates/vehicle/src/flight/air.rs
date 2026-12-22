//! Atmosphère standard internationale (ISO 2533), de la mer à 20 km.

/// Pression au niveau de la mer (Pa).
const SEA_PRESSURE: f32 = 101_325.0;
/// Température au niveau de la mer (K).
const SEA_TEMPERATURE: f32 = 288.15;
/// Baisse de température par mètre jusqu'à 11 km (K/m).
const LAPSE: f32 = 0.006_5;
/// Altitude de la tropopause (m), au-delà de laquelle la température ne baisse plus.
const TROPOPAUSE: f32 = 11_000.0;
/// Constante de l'air sec (J/(kg·K)).
const AIR_CONSTANT: f32 = 287.053;
/// Pesanteur standard (m/s²).
const STANDARD_GRAVITY: f32 = 9.806_65;
/// Rapport des chaleurs massiques de l'air.
const HEAT_RATIO: f32 = 1.4;

/// Air à un endroit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Air {
    /// Masse volumique (kg/m³).
    pub density: f32,
    /// Température (K).
    pub temperature: f32,
    /// Pression (Pa).
    pub pressure: f32,
}

impl Air {
    /// Air standard à une altitude (m), le niveau 0 du monde étant la mer.
    pub fn standard(altitude: f32) -> Self {
        Self::warmer(altitude, 0.0)
    }

    /// Air standard, plus chaud ou plus froid de `offset` kelvins à toute altitude.
    ///
    /// La pression reste celle du modèle standard : un jour chaud, l'air est moins dense et un
    /// avion a besoin de plus de piste.
    pub fn warmer(altitude: f32, offset: f32) -> Self {
        let altitude = if altitude.is_finite() {
            altitude.clamp(-1_000.0, 20_000.0)
        } else {
            0.0
        };
        let low = altitude.min(TROPOPAUSE);
        let standard = SEA_TEMPERATURE - LAPSE * low;
        let exponent = STANDARD_GRAVITY / (AIR_CONSTANT * LAPSE);
        let mut pressure = SEA_PRESSURE * (standard / SEA_TEMPERATURE).powf(exponent);
        if altitude > TROPOPAUSE {
            let above = altitude - TROPOPAUSE;
            pressure *= (-STANDARD_GRAVITY * above / (AIR_CONSTANT * standard)).exp();
        }
        let temperature = (standard + offset).max(150.0);
        Self {
            density: pressure / (AIR_CONSTANT * temperature),
            temperature,
            pressure,
        }
    }

    /// Densité rapportée à celle du niveau de la mer.
    pub fn density_ratio(&self) -> f32 {
        self.density / Self::standard(0.0).density
    }

    /// Vitesse du son (m/s).
    pub fn sound_speed(&self) -> f32 {
        (HEAT_RATIO * AIR_CONSTANT * self.temperature).sqrt()
    }

    /// Masse volumique du même air chauffé à `temperature` (K), à pression égale (kg/m³).
    pub fn density_at_temperature(&self, temperature: f32) -> f32 {
        self.pressure / (AIR_CONSTANT * temperature.max(1.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Table de l'atmosphère standard (ISO 2533).
    #[test]
    fn matches_the_standard_table() {
        for (altitude, density, temperature, sound) in [
            (0.0, 1.225_0, 288.15, 340.29),
            (1_000.0, 1.111_7, 281.65, 336.43),
            (5_000.0, 0.736_4, 255.65, 320.53),
            (11_000.0, 0.363_9, 216.65, 295.07),
            (15_000.0, 0.193_7, 216.65, 295.07),
        ] {
            let air = Air::standard(altitude);
            assert!(
                (air.density / density - 1.0).abs() < 0.005,
                "{altitude} : {air:?}"
            );
            assert!(
                (air.temperature - temperature).abs() < 0.1,
                "{altitude} : {air:?}"
            );
            assert!((air.sound_speed() - sound).abs() < 0.5, "{altitude}");
        }
    }

    #[test]
    fn a_hot_day_is_thinner_and_nonsense_stays_finite() {
        assert!(Air::warmer(0.0, 20.0).density < 1.15);
        assert!(Air::standard(f32::NAN).density.is_finite());
        assert!(Air::standard(1e9).density > 0.0);
    }
}
