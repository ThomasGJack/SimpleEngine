//! Physique de l'air humide : à quelle hauteur un nuage commence, jusqu'où il monte, combien
//! d'eau il porte.

const DRY_AIR_GAS: f32 = 287.05;
const VAPOUR_GAS: f32 = 461.5;
/// Chaleur massique de l'air sec (J/kg/K).
const CP: f32 = 1005.0;
/// Chaleur latente de vaporisation vers 0 °C (J/kg).
const LATENT: f32 = 2.5e6;
const GRAVITY: f32 = 9.81;
const ZERO: f32 = 273.15;
/// Pression au niveau de la mer (hPa).
const SEA_LEVEL: f32 = 1013.25;
/// Début de la stratosphère (m), que les nuages ne traversent guère.
pub const TROPOPAUSE: f32 = 11_000.0;
/// Entraînement d'air sec : part mélangée par mètre, pour un panache d'un mètre de rayon
/// (mesures en cuve de Morton, Taylor et Turner : 0,2).
const ENTRAINMENT: f32 = 0.2;
/// Ce que l'élan d'un orage lui fait gagner au-dessus de la tropopause, au plus (m).
const OVERSHOOT: f32 = 2000.0;
/// Pas du calcul de l'ascension (m).
const STEP: f32 = 50.0;

/// Air au sol et son instabilité.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Air {
    /// Température au sol (°C).
    pub temperature: f32,
    /// Humidité relative au sol (0 à 1).
    pub humidity: f32,
    /// Instabilité (0 à 1).
    pub instability: f32,
}

/// Nuage qui monte dans cet air.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Updraft {
    /// Sommet (m).
    pub top: f32,
    /// Vitesse d'ascension la plus forte (m/s).
    pub speed: f32,
    /// Eau condensée la plus dense (g/m³).
    pub water: f32,
}

pub use se_ecs::saturation_pressure;

/// Vapeur que l'air peut porter (kg par kg) à `kelvin` sous `pressure` hPa.
fn saturation_mixing_ratio(kelvin: f32, pressure: f32) -> f32 {
    let e = saturation_pressure(kelvin - ZERO);
    0.622 * e / (pressure - e).max(1.0)
}

/// Vitesse du son (m/s) dans l'air à `celsius`.
#[must_use]
pub fn speed_of_sound(celsius: f32) -> f32 {
    331.3 * (1.0 + celsius / ZERO).max(0.1).sqrt()
}

impl Air {
    /// Perte de température avec l'altitude (K/m).
    fn lapse(&self) -> f32 {
        (5.6 + 2.0 * self.instability.clamp(0.0, 1.0)) * 1e-3
    }

    /// Température (K) à l'altitude `z`.
    #[must_use]
    pub fn temperature_at(&self, z: f32) -> f32 {
        self.temperature + ZERO - self.lapse() * z.clamp(0.0, TROPOPAUSE)
    }

    /// Pression (hPa) à l'altitude `z`.
    #[must_use]
    pub fn pressure_at(&self, z: f32) -> f32 {
        let ground = self.temperature + ZERO;
        let low = z.min(TROPOPAUSE);
        let p = SEA_LEVEL
            * (self.temperature_at(low) / ground).powf(GRAVITY / (DRY_AIR_GAS * self.lapse()));
        p * (-(z - low) * GRAVITY / (DRY_AIR_GAS * self.temperature_at(TROPOPAUSE))).exp()
    }

    /// Base des nuages (m) : hauteur où l'air du sol, refroidi en montant, est saturé
    /// (Bolton, 1980).
    #[must_use]
    pub fn cloud_base(&self) -> f32 {
        let t = self.temperature + ZERO;
        let humidity = self.humidity.clamp(0.02, 1.0);
        let saturated = 1.0 / (1.0 / (t - 55.0) - humidity.ln() / 2840.0) + 55.0;
        (CP / GRAVITY * (t - saturated)).clamp(50.0, 6000.0)
    }

    /// Altitude (m) où il gèle.
    #[must_use]
    pub fn freezing_level(&self) -> f32 {
        (self.temperature / self.lapse()).clamp(0.0, TROPOPAUSE)
    }

    /// Ascension d'une bulle d'air saturé de rayon `radius` (m) depuis la base des nuages. Plus
    /// elle est large, moins l'air sec d'à côté l'étouffe, et plus haut elle monte.
    #[must_use]
    pub fn updraft(&self, radius: f32) -> Updraft {
        self.rise(radius, 0.0)
    }

    /// Ascension d'un cumulus de beau temps : hors des averses, l'air qui redescend forme un
    /// couvercle plus chaud (inversion de subsidence) quelques centaines de mètres à deux
    /// kilomètres au-dessus de la base. Plus l'air est instable, plus il est haut et faible.
    #[must_use]
    pub fn fair_updraft(&self, radius: f32) -> Updraft {
        self.rise(radius, 6.0 * (1.0 - self.instability.clamp(0.0, 1.0)))
    }

    /// `lid` : force du couvercle (K).
    fn rise(&self, radius: f32, lid: f32) -> Updraft {
        let lid_height = 300.0 + 2000.0 * self.instability.clamp(0.0, 1.0);
        let base = self.cloud_base();
        let mix = ENTRAINMENT / radius.max(50.0);
        let mut z = base;
        // Un peu plus chaude que l'air autour : elle a été chauffée au sol.
        let mut t = self.temperature_at(z) + 0.6;
        let mut water = saturation_mixing_ratio(t, self.pressure_at(z));
        let (mut liquid, mut most, mut fastest) = (0.0f32, 0.0f32, 0.0f32);
        // Vitesse des thermiques à la base des cumulus.
        let mut energy = 0.5 * 1.5 * 1.5;
        while z < TROPOPAUSE + OVERSHOOT {
            z += STEP;
            let lid = lid * ((z - base - lid_height) / 400.0 + 0.5).clamp(0.0, 1.0);
            let (around, p) = (self.temperature_at(z) + lid, self.pressure_at(z));
            let vapour_around =
                saturation_mixing_ratio(around, p) * self.humidity.clamp(0.02, 1.0) * 0.8;
            // Refroidissement sec, puis mélange avec l'air d'à côté.
            let part = (mix * STEP).min(0.5);
            t += -GRAVITY / CP * STEP + (around - t) * part;
            water += (vapour_around - water) * part;
            liquid -= liquid * part;
            // Condensation : quelques pas de Newton suffisent.
            for _ in 0..4 {
                let capacity = saturation_mixing_ratio(t, p);
                let slope = LATENT * capacity / (VAPOUR_GAS * t * t);
                let over = (water - capacity) / (1.0 + LATENT / CP * slope);
                let change = over.max(-liquid);
                water -= change;
                liquid += change;
                t += LATENT / CP * change;
            }
            // La pluie qui se forme allège la bulle.
            liquid -= (liquid - 0.002).max(0.0) * 0.1;
            let warm = t * (1.0 + 0.61 * water - liquid);
            let cold = around * (1.0 + 0.61 * vapour_around);
            energy += (GRAVITY * (warm - cold) / cold / 1.5 - 2.0 * mix * energy) * STEP;
            if energy <= 0.0 {
                break;
            }
            fastest = fastest.max((2.0 * energy).sqrt());
            let density = p * 100.0 / (DRY_AIR_GAS * t);
            most = most.max(liquid * density * 1000.0);
        }
        Updraft {
            top: z,
            speed: fastest.max(1.5),
            water: most,
        }
    }
}

/// Buée (0 à 1) sur la face intérieure d'une vitre, quand il fait `outside` °C et `humidity`
/// dehors. Dedans il fait 21 °C ; l'air y est humide des vêtements mouillés quand il pleut. La
/// vitre simple prend aux trois quarts la température du dehors : elle s'embue si elle passe sous
/// le point de rosée de la pièce (formule de Magnus).
#[must_use]
pub fn window_mist(outside: f32, humidity: f32, rain: f32) -> f32 {
    const INSIDE: f32 = 21.0;
    let soaked = 0.3 * (rain / 2.0).clamp(0.0, 1.0);
    let damp = (0.25 + 0.2 * humidity.clamp(0.0, 1.0) + soaked).clamp(0.05, 1.0);
    let g = damp.ln() + 17.62 * INSIDE / (243.12 + INSIDE);
    let dew = 243.12 * g / (17.62 - g);
    let pane = INSIDE + 0.75 * (outside - INSIDE);
    ((dew - pane) / 8.0).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FAIR: Air = Air {
        temperature: 20.0,
        humidity: 0.55,
        instability: 0.5,
    };

    #[test]
    fn the_cloud_base_follows_the_known_rule() {
        // Règle d'Espy : 125 m par degré d'écart avec le point de rosée (10,7 °C ici).
        let base = FAIR.cloud_base();
        assert!((base - 125.0 * (20.0 - 10.7)).abs() < 40.0, "{base} m");
        let humid = Air {
            humidity: 0.9,
            ..FAIR
        };
        assert!(humid.cloud_base() < 300.0);
        assert!((saturation_pressure(20.0) - 23.37).abs() < 0.1);
        assert!((FAIR.pressure_at(5500.0) - 510.0).abs() < 15.0);
    }

    #[test]
    fn wide_and_unstable_clouds_climb_higher() {
        let small = FAIR.updraft(300.0);
        let wide = FAIR.updraft(3000.0);
        println!("base {} petit {small:?} large {wide:?}", FAIR.cloud_base());
        // Cumulus de beau temps : quelques centaines de mètres d'épaisseur, 0,2 à 1 g/m³.
        let depth = small.top - FAIR.cloud_base();
        assert!((200.0..2500.0).contains(&depth), "{depth} m");
        assert!((0.1..1.5).contains(&small.water), "{} g/m³", small.water);
        // Cumulonimbus : jusqu'à la tropopause, ascension de 10 à 60 m/s.
        let hot = Air {
            temperature: 27.0,
            humidity: 0.7,
            instability: 0.9,
        }
        .updraft(3000.0);
        println!("orage {hot:?}");
        assert!((9000.0..14_000.0).contains(&hot.top), "{hot:?}");
        assert!((10.0..70.0).contains(&hot.speed), "{hot:?}");
        assert!(wide.top > small.top);
    }

    #[test]
    fn sound_travels_at_its_speed() {
        assert!((speed_of_sound(20.0) - 343.2).abs() < 0.3);
        assert!((speed_of_sound(0.0) - 331.3).abs() < 0.01);
    }

    #[test]
    fn windows_mist_up_when_it_is_cold_and_wet() {
        assert_eq!(window_mist(20.0, 0.6, 10.0), 0.0);
        assert_eq!(window_mist(12.0, 0.6, 0.0), 0.0);
        assert!(window_mist(5.0, 0.9, 10.0) > 0.5);
        assert!(window_mist(5.0, 0.9, 0.0) < window_mist(5.0, 0.9, 10.0));
    }
}
