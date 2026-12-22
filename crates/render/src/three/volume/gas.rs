//! Phase 123 : grandeurs physiques du feu et de la fumée (unités SI).

use glam::Vec3;

/// Température de l'air ambiant (K).
pub const AIR_TEMPERATURE: f32 = 293.15;
/// Masse volumique de l'air ambiant (kg/m³).
pub const AIR_DENSITY: f32 = 1.204;
/// Capacité thermique massique de l'air à 20 °C (J/kg/K).
pub const AIR_HEAT_CAPACITY: f32 = 1005.0;
/// Chaleur de combustion d'un hydrocarbure courant (J/kg) : propane, 46,4 MJ/kg.
pub const FUEL_HEAT: f32 = 46.4e6;
/// Oxygène consommé par kg de combustible (kg) : propane, C₃H₈ + 5 O₂.
pub const FUEL_OXYGEN: f32 = 3.63;

/// Éclairement (en unités du moteur) d'un lux : un soleil d'intensité 3,5 vaut 110 000 lux.
pub const ENGINE_PER_LUX: f32 = 3.5 / 110_000.0;

/// Première température de la table de corps noir (K).
pub(super) const PLANCK_MIN: f32 = 700.0;
/// Pas de la table (K).
pub(super) const PLANCK_STEP: f32 = 40.0;
/// Entrées de la table.
pub(super) const PLANCK_COUNT: usize = 64;

/// Luminance énergétique spectrale d'un corps noir (W/m²/sr/m), loi de Planck.
fn planck(wavelength: f64, temperature: f64) -> f64 {
    const H: f64 = 6.626_070_15e-34;
    const C: f64 = 299_792_458.0;
    const K: f64 = 1.380_649e-23;
    2.0 * H * C * C / (wavelength.powi(5) * ((H * C / (wavelength * K * temperature)).exp() - 1.0))
}

/// Observateur standard CIE 1931, ajustement analytique de Wyman, Sloan et Shirley (2013).
fn cie(nm: f64) -> [f64; 3] {
    let g = |mean: f64, low: f64, high: f64| {
        let t = (nm - mean) * if nm < mean { low } else { high };
        (-0.5 * t * t).exp()
    };
    [
        0.362 * g(442.0, 0.0624, 0.0374) + 1.056 * g(599.8, 0.0264, 0.0323)
            - 0.065 * g(501.1, 0.0490, 0.0382),
        0.821 * g(568.8, 0.0213, 0.0247) + 0.286 * g(530.9, 0.0613, 0.0322),
        1.217 * g(437.0, 0.0845, 0.0278) + 0.681 * g(459.0, 0.0385, 0.0725),
    ]
}

/// Température de la suie qui éclaire une flamme (K) : d'autant plus basse que le feu fume
/// (1 800 K pour une bougie, 1 400 K pour un feu de pétrole). La boule de feu d'une explosion,
/// dont l'air est brassé par la détonation, est mesurée vers 1 900 K.
#[must_use]
pub fn soot_temperature(soot_yield: f32, burst: bool) -> f32 {
    if burst {
        return 1900.0;
    }
    1800.0 - 400.0 * (soot_yield / 0.1).clamp(0.0, 1.0)
}

/// Luminance d'un corps noir en cd/m², par canal du sRGB linéaire (les rouges trop saturés
/// pour l'écran sont ramenés au bord de ses couleurs, à luminance égale).
#[must_use]
pub fn black_body_luminance(temperature: f32) -> Vec3 {
    let t = f64::from(temperature.max(1.0));
    let mut xyz = [0.0f64; 3];
    let step = 5.0;
    let mut nm = 380.0;
    while nm <= 780.0 {
        let power = planck(nm * 1e-9, t) * step * 1e-9 * 683.0;
        for (sum, weight) in xyz.iter_mut().zip(cie(nm)) {
            *sum += power * weight;
        }
        nm += step;
    }
    let [x, y, z] = xyz;
    let rgb = Vec3::new(
        (3.240_97 * x - 1.537_38 * y - 0.498_61 * z) as f32,
        (-0.969_24 * x + 1.875_97 * y + 0.041_56 * z) as f32,
        (0.055_63 * x - 0.203_98 * y + 1.056_97 * z) as f32,
    )
    .max(Vec3::ZERO);
    let luminance = rgb.dot(Vec3::new(0.2126, 0.7152, 0.0722));
    if luminance <= 0.0 {
        return Vec3::ZERO;
    }
    rgb * (y as f32 / luminance)
}

/// Table de corps noir du shader, en unités du moteur.
pub(super) fn planck_table() -> [[f32; 4]; PLANCK_COUNT] {
    std::array::from_fn(|i| {
        let t = PLANCK_MIN + PLANCK_STEP * i as f32;
        (black_body_luminance(t) * ENGINE_PER_LUX)
            .extend(0.0)
            .to_array()
    })
}

/// Hauteur moyenne des flammes d'un foyer (m), corrélation de Heskestad (1983) :
/// L = 0,235 Q^(2/5) − 1,02 D, avec Q en kW et D le diamètre du foyer.
#[must_use]
pub fn flame_height(heat_kw: f32, diameter: f32) -> f32 {
    (0.235 * heat_kw.max(0.0).powf(0.4) - 1.02 * diameter).max(0.0)
}

/// Diamètre (m) et durée (s) de la boule de feu de `fuel` kg d'hydrocarbure :
/// D = 5,8 M^(1/3), t = 0,45 M^(1/3) (Roberts, 1981 ; CCPS).
#[must_use]
pub fn fireball(fuel: f32) -> (f32, f32) {
    let root = fuel.max(0.0).cbrt();
    (5.8 * root, 0.45 * root)
}

/// Vitesse au centre d'un panache (m/s) à la hauteur `z` au-dessus d'un foyer de
/// `heat_kw`, corrélations de McCaffrey (1979) : flamme, intermittence, panache.
#[must_use]
pub fn plume_velocity(heat_kw: f32, z: f32) -> f32 {
    let q = heat_kw.max(1e-3);
    let scaled = z / q.powf(0.4);
    let fifth = q.powf(0.2);
    if scaled < 0.08 {
        6.8 * scaled.sqrt() * fifth
    } else if scaled < 0.2 {
        1.9 * fifth
    } else {
        1.1 * scaled.powf(-1.0 / 3.0) * fifth
    }
}

/// Écart de température (K) correspondant à une enthalpie `e` = h / cp (K) : cp croît avec
/// la température (1005 + 0,4 ΔT). Même formule que `common.wgsl`.
#[must_use]
pub fn temperature_excess(e: f32) -> f32 {
    let cp = AIR_HEAT_CAPACITY;
    ((cp * cp + 0.8 * cp * e).max(0.0).sqrt() - cp) / 0.4
}

/// Inverse de [`temperature_excess`].
#[must_use]
pub fn enthalpy(excess: f32) -> f32 {
    excess + 0.2 * excess * excess / AIR_HEAT_CAPACITY
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn black_body_matches_known_values() {
        let luminance = |t: f32| black_body_luminance(t).dot(Vec3::new(0.2126, 0.7152, 0.0722));
        // Platine à son point de fusion (2042 K) : 60 cd/cm², ancienne définition de la candela.
        let platinum = luminance(2042.0);
        assert!((platinum / 600_000.0 - 1.0).abs() < 0.05, "{platinum}");
        // Orange à 1800 K : rouge > vert > bleu.
        let c = black_body_luminance(1800.0);
        assert!(c.x > 2.0 * c.y && c.y > 5.0 * c.z, "{c}");
        // Blanc neutre vers 6500 K.
        let w = black_body_luminance(6500.0);
        assert!(
            (w.x / w.y - 1.0).abs() < 0.08 && (w.z / w.y - 1.0).abs() < 0.12,
            "{w}"
        );
    }

    #[test]
    fn stoichiometric_flame_is_near_the_known_temperature() {
        // Fraction de mélange stœchiométrique du propane : 0,060.
        let z = 0.232 / (0.232 + FUEL_OXYGEN);
        assert!((z - 0.060).abs() < 0.001, "{z}");
        let t = AIR_TEMPERATURE + temperature_excess(z * FUEL_HEAT / AIR_HEAT_CAPACITY);
        // Flamme adiabatique propane-air : 2267 K.
        assert!((t - 2267.0).abs() < 80.0, "{t}");
        for x in [0.0, 300.0, 1900.0] {
            assert!((temperature_excess(enthalpy(x)) - x).abs() < 0.5);
        }
    }

    #[test]
    fn fire_correlations_are_plausible() {
        assert!((flame_height(1000.0, 1.0) - 2.7).abs() < 0.1);
        assert_eq!(flame_height(1.0, 5.0), 0.0);
        let (d, t) = fireball(8.0);
        assert!((d - 11.6).abs() < 1e-3 && (t - 0.9).abs() < 1e-3);
        assert!((plume_velocity(1000.0, 1.0) - 6.8).abs() < 0.1);
    }
}
