//! Effort d'un pneu au sol.
//!
//! Les glissements long et travers sont ramenés à celui qui donne le maximum d'adhérence,
//! puis combinés (`σ` = 1 au maximum) : un pneu qui freine à fond ne tient plus le virage.
//! Jusqu'au maximum, la courbe est celle du modèle à brosse (raideur 1,5 × adhérence) ;
//! au-delà, elle redescend vers l'adhérence de glissement du revêtement.

use super::params::RealCarParams;
use super::state::AIR_TEMPERATURE;
use crate::surface::SurfaceGrip;

/// Température (°C) à laquelle un pneu éclate.
pub const BURST_TEMPERATURE: f32 = 180.0;
/// Capacité thermique de la bande de roulement (J/K).
const TREAD_HEAT: f32 = 8000.0;
/// Énergie de glissement (J) qui use un pneu ordinaire jusqu'à la corde.
const WEAR_ENERGY: f32 = 4.0e7;

/// Pneu à un instant donné : ce qui ne change pas pendant un pas.
#[derive(Debug, Clone, Copy)]
pub struct Tyre {
    /// Adhérence maximale à la charge nominale.
    pub mu: f32,
    /// Part restante en plein glissement.
    pub slide: f32,
    /// Glissement longitudinal au maximum.
    pub peak_ratio: f32,
    /// Tangente de l'angle de dérive au maximum.
    pub peak_angle: f32,
    /// Résistance au roulement.
    pub rolling: f32,
    /// Charge nominale (N).
    pub nominal: f32,
}

/// Effort calculé par [`Tyre::force`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TyreForce {
    /// Vers l'avant de la roue (N).
    pub long: f32,
    /// Vers la droite de la roue (N).
    pub lat: f32,
    /// Raideur longitudinale (N par unité de glissement), pour l'intégration de la roue.
    pub stiffness: f32,
}

/// Pression à chaud (bar) : gaz parfait à volume constant.
#[must_use]
pub fn hot_pressure(cold: f32, temperature: f32) -> f32 {
    cold * (temperature + 273.0) / (AIR_TEMPERATURE + 273.0)
}

/// Adhérence selon la température de la gomme : 1 à la meilleure, 0,96 un `range` plus loin.
#[must_use]
pub fn heat_factor(temperature: f32, best: f32, range: f32) -> f32 {
    let x = (temperature - best) / range.max(1.0);
    1.0 / (1.0 + 0.04 * x * x)
}

/// Vitesse (m/s) à laquelle un pneu se met à flotter sur une route inondée : relation de
/// Horne, 63 km/h × √pression (bar).
#[must_use]
pub fn aquaplaning_speed(pressure: f32) -> f32 {
    17.6 * pressure.max(0.1).sqrt()
}

impl Tyre {
    /// Pneu dans son état du moment, sur un revêtement donné.
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        p: &RealCarParams,
        on: SurfaceGrip,
        wet: f32,
        speed: f32,
        temperature: f32,
        wear: f32,
        burst: bool,
        nominal: f32,
    ) -> Self {
        let pressure = hot_pressure(p.tyre_pressure, temperature);
        // Trop ou trop peu gonflé : moins de gomme au sol.
        let inflated = pressure / (p.tyre_best_pressure * 1.1).max(0.1);
        let gap = inflated - 1.0;
        let inflation = (1.0 - 0.25 * gap * gap).max(0.6);
        let worn = 1.0 - 0.2 * ((wear - 0.8) / 0.2).clamp(0.0, 1.0) - 0.3 * wear * wet;
        let float = ((speed / aquaplaning_speed(pressure) - 0.8) / 0.4).clamp(0.0, 1.0);
        let water = 1.0 - 0.7 * float * wet * wet;
        let mut mu = p.tyre_grip
            * on.grip
            * heat_factor(temperature, p.tyre_best_temp, p.tyre_temp_range)
            * inflation
            * worn
            * water;
        let soft = on.softness * (1.0 / inflated).clamp(0.3, 3.0).powf(0.3);
        let mut rolling = p.rolling_resistance * on.rolling * (1.0 / inflated).clamp(0.3, 4.0);
        let mut peak_angle = p.tyre_peak_angle * soft;
        if burst {
            mu *= 0.45;
            rolling += 0.12;
            peak_angle *= 2.5;
        }
        Self {
            mu: mu.max(0.01),
            slide: on.slide,
            peak_ratio: p.tyre_peak_ratio * soft,
            peak_angle,
            rolling,
            nominal: nominal.max(1.0),
        }
    }

    /// Adhérence sous une charge (N) : un pneu surchargé adhère un peu moins par newton.
    #[must_use]
    pub fn grip_at(&self, load: f32) -> f32 {
        self.mu * (1.0 - 0.08 * (load / self.nominal - 1.0)).clamp(0.6, 1.1)
    }

    /// Effort pour un glissement longitudinal `ratio` et une dérive de tangente `angle`,
    /// sous `load` newtons. `lean` : écart de la roue à la verticale (rad), qui fait perdre
    /// de l'adhérence en travers.
    #[must_use]
    pub fn force(&self, ratio: f32, angle: f32, load: f32, lean: f32) -> TyreForce {
        if load <= 0.0 {
            return TyreForce {
                long: 0.0,
                lat: 0.0,
                stiffness: 0.0,
            };
        }
        let x = ratio / self.peak_ratio;
        let y = angle / self.peak_angle;
        let sigma = (x * x + y * y).sqrt();
        // Effort divisé par σ : se calcule aussi à glissement nul.
        let secant = if sigma < 1.0 {
            1.5 - 0.5 * sigma * sigma
        } else {
            let past = sigma - 1.0;
            (self.slide + (1.0 - self.slide) / (1.0 + 0.5 * past * past)) / sigma
        };
        let max = self.grip_at(load) * load;
        TyreForce {
            long: max * secant * x,
            lat: -max * secant * y * (1.0 - 2.5 * lean * lean).max(0.5),
            stiffness: max * secant / self.peak_ratio,
        }
    }
}

/// Température et usure après `dt` secondes : `slip_power` (W) perdue en glissement,
/// `rolling_power` (W) perdue à déformer le pneu, vitesse de l'air en m/s.
#[must_use]
pub fn heat_and_wear(
    p: &RealCarParams,
    (temperature, wear): (f32, f32),
    slip_power: f32,
    rolling_power: f32,
    speed: f32,
    wet: f32,
    dt: f32,
) -> (f32, f32) {
    // La moitié de la chaleur du glissement part dans la route.
    let cooling = (10.0 + 2.0 * speed) * (1.0 + 2.0 * wet);
    let heat = 0.5 * slip_power + rolling_power - cooling * (temperature - AIR_TEMPERATURE);
    let temperature = (temperature + heat * dt / TREAD_HEAT).clamp(AIR_TEMPERATURE - 5.0, 400.0);
    let over = ((temperature - p.tyre_best_temp) / p.tyre_temp_range.max(1.0)).max(0.0);
    let rate = p.tyre_wear_rate * (0.5 + p.tyre_softness) * (1.0 + over * over);
    let wear = (wear + slip_power * rate * dt / WEAR_ENERGY).min(1.0);
    (temperature, wear)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::surface::Surface;

    fn tyre(surface: Surface) -> Tyre {
        let p = RealCarParams::default();
        let on = surface.grip(0.0, 0.0, 0.0);
        Tyre::new(&p, on, 0.0, 20.0, p.tyre_best_temp, 0.0, false, 3500.0)
    }

    #[test]
    fn the_curve_peaks_at_its_slip_then_falls() {
        let t = tyre(Surface::Asphalt);
        let f = |r: f32| t.force(r, 0.0, 3500.0, 0.0).long;
        let peak = f(t.peak_ratio);
        assert!((peak / 3500.0 - t.mu).abs() < 1e-3);
        for k in 1..60 {
            assert!(f(k as f32 * 0.02) <= peak + 0.5);
        }
        assert!(f(3.0) < 0.82 * peak && f(3.0) > 0.7 * peak);
        // Raideur à l'origine : celle du modèle à brosse.
        let slope = f(1e-4) / 1e-4;
        assert!((slope - 1.5 * peak / t.peak_ratio).abs() < 0.01 * slope);
    }

    #[test]
    fn braking_and_cornering_share_the_same_grip() {
        let t = tyre(Surface::Asphalt);
        for (r, a) in [(0.1, 0.1), (-0.3, 0.05), (0.02, -0.4)] {
            let f = t.force(r, a, 4000.0, 0.0);
            let total = f.long.hypot(f.lat);
            assert!(total <= t.grip_at(4000.0) * 4000.0 + 0.5, "{total}");
        }
        let alone = t.force(0.0, t.peak_angle, 4000.0, 0.0).lat.abs();
        let locked = t.force(-1.0, t.peak_angle, 4000.0, 0.0).lat.abs();
        assert!(
            locked < 0.3 * alone,
            "roue bloquée : {locked} contre {alone}"
        );
    }

    #[test]
    fn heat_pressure_wear_and_water_change_the_grip() {
        let p = RealCarParams::default();
        let dry = Surface::Asphalt.grip(0.0, 0.0, 0.0);
        let mu = |temp, wear, burst| Tyre::new(&p, dry, 0.0, 20.0, temp, wear, burst, 3500.0).mu;
        assert!(mu(p.tyre_best_temp, 0.0, false) > mu(150.0, 0.0, false));
        assert!(mu(70.0, 0.0, false) > mu(70.0, 1.0, false));
        assert!(mu(70.0, 0.0, true) < 0.5 * mu(70.0, 0.0, false));
        assert!((hot_pressure(2.3, 93.0) / 2.3 - 366.0 / 293.0).abs() < 1e-3);
        // Aquaplanage : 2,3 bar, environ 95 km/h.
        assert!((aquaplaning_speed(2.3) * 3.6 - 96.0).abs() < 2.0);
        let wet = Surface::Asphalt.grip(1.0, 0.0, 0.0);
        let at = |v| Tyre::new(&p, wet, 1.0, v, 40.0, 0.0, false, 3500.0).mu;
        assert!(at(35.0) < 0.5 * at(15.0));
    }

    #[test]
    fn a_spinning_wheel_heats_and_wears_its_tyre() {
        let p = RealCarParams::default();
        let mut s = (20.0, 0.0);
        for _ in 0..200 {
            s = heat_and_wear(&p, s, 40_000.0, 200.0, 5.0, 0.0, 0.05);
        }
        assert!(s.0 > 40.0 && s.1 > 0.0, "{s:?}");
        for _ in 0..20_000 {
            s = heat_and_wear(&p, s, 0.0, 0.0, 20.0, 0.0, 0.05);
        }
        assert!((s.0 - 20.0).abs() < 1.0, "{s:?}");
    }
}
