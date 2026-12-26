//! Effort d'un pneu au sol.
//!
//! Les glissements long et travers sont ramenés à celui qui donne le maximum d'adhérence,
//! puis combinés (`σ` = 1 au maximum) : un pneu qui freine à fond ne tient plus le virage.
//! Jusqu'au maximum, la courbe est celle du modèle à brosse (raideur 1,5 × adhérence) ;
//! au-delà, elle redescend vers l'adhérence de glissement du revêtement.

use super::params::RealCarParams;
use super::rubber::{capacity, cornering_stiffness, rolling_warmth, warmth};
use super::state::{AIR_TEMPERATURE, CarState};
use crate::surface::SurfaceGrip;

/// Rayon des pneus de voiture sur lesquels la chaleur est calée (m) ; un plus petit garde leurs
/// valeurs.
const CAR_TYRE_RADIUS: f32 = 0.36;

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
    /// Part de [`Self::rolling`] perdue à déformer le pneu, sans l'eau qu'il pousse.
    pub flex: f32,
    /// Raideur de dérive mesurée ([`Self::angle_at`]).
    pub(crate) stiff: Option<Stiff>,
}

/// Raideur de dérive d'un pneu mesuré.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Stiff {
    /// Charge maximale du pneu (N).
    capacity: f32,
    /// Raideurs restantes en travers et en long : réglage de la voiture, sol, pneu à plat.
    left: [f32; 2],
}

impl Stiff {
    fn ratio(&self, grip: f32) -> f32 {
        (1.5 * grip / (SLIP_STIFFNESS * self.left[1])).clamp(5e-3, 1.0)
    }

    fn angle(&self, grip: f32, load: f32) -> f32 {
        let load = load.max(1.0);
        let stiffness = cornering_stiffness(load, self.capacity) * self.left[0];
        (1.5 * grip * load / stiffness).clamp(5e-3, 1.5)
    }
}

/// Raideur en long d'un pneu, par newton de charge : 26 à 28 pour un 215/55 R16 sous 4 000 N, mesures
/// de la route d'essai suédoise ajustées par le même modèle à brosse, presque sans effet du sol.
const SLIP_STIFFNESS: f32 = 27.0;

/// Raideur de dérive gardée par un pneu à plat, et résistance au roulement qu'il ajoute : les
/// valeurs des reconstitutions d'accident (EDC, SAE 970954).
const BURST_STIFFNESS: f32 = 0.1;
const BURST_ROLLING: f32 = 0.3;
/// Adhérence d'une jante nue sur la route. Choix, sans mesure en face.
const RIM_GRIP: f32 = 0.3;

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

/// Pression de l'air autour (bar).
const OUTSIDE: f32 = 1.013;
/// Une carcasse éclate vers quatre fois sa pression de service.
const BURST_RATIO: f32 = 4.0;
/// Raideur verticale d'un pneu (N/m) par bar de gonflage, et celle de la gomme seule.
const AIR_STIFFNESS: f32 = 80_000.0;
const CARCASS_STIFFNESS: f32 = 15_000.0;

/// Raideur verticale (N/m) d'un pneu gonflé à `pressure` bars.
#[must_use]
pub fn vertical_stiffness(pressure: f32) -> f32 {
    AIR_STIFFNESS * pressure + CARCASS_STIFFNESS
}

/// Pression à chaud (bar, au manomètre) : gaz parfait à volume constant. `cold` : pression à
/// froid ; `air` : part de l'air de départ encore dans le pneu.
#[must_use]
pub fn hot_pressure(cold: f32, air: f32, temperature: f32) -> f32 {
    let absolute = (cold + OUTSIDE) * air * (temperature + 273.0) / (AIR_TEMPERATURE + 273.0);
    (absolute - OUTSIDE).max(0.0)
}

/// Part d'air ([`hot_pressure`]) qui donne `pressure` bars à froid dans un pneu réglé à `cold`.
#[must_use]
pub fn air_for(cold: f32, pressure: f32) -> f32 {
    (pressure.max(0.0) + OUTSIDE) / (cold + OUTSIDE)
}

/// Volume d'air d'un pneu (m³) : 30 litres pour un 205/55 R16, de rayon 0,316 m.
#[must_use]
pub fn air_volume(radius: f32) -> f32 {
    0.03 * (radius / 0.316).powi(3)
}

/// Part d'air qui reste après `dt` secondes de fuite par un trou de `hole` millimètres : loi de
/// Barré de Saint-Venant, comme `se_gas::gas_flow`.
#[must_use]
pub fn leak(p: &RealCarParams, air: f32, hole: f32, temperature: f32, dt: f32) -> f32 {
    let kelvin = temperature + 273.0;
    let inside = (p.tyre_pressure + OUTSIDE) * air * kelvin / (AIR_TEMPERATURE + 273.0);
    if hole <= 0.0 || inside <= OUTSIDE {
        return air;
    }
    // Au-delà de ce rapport, l'air sort à la vitesse du son. γ = 1,4.
    let ratio = (OUTSIDE / inside).max(0.528_28);
    let flux = (7.0 * (ratio.powf(1.428_571) - ratio.powf(1.714_286)).max(0.0)).sqrt();
    let area = 0.61 * std::f32::consts::FRAC_PI_4 * (hole * 1e-3).powi(2);
    let rate = area * flux * (287.05 * kelvin).sqrt() / air_volume(p.wheel_radius);
    air * (-rate * dt).exp()
}

/// Écrasement d'un pneu sous-gonflé : 0 au réglage de la voiture, 1 sur la jante.
#[must_use]
pub fn flatness(p: &RealCarParams, air: f32, temperature: f32, load: f32) -> f32 {
    let sink = |pressure: f32| load / vertical_stiffness(pressure);
    let normal = sink(hot_pressure(p.tyre_pressure, 1.0, temperature));
    let sunk = sink(hot_pressure(p.tyre_pressure, air, temperature)) - normal;
    (sunk / (FLAT_DROP * p.wheel_radius - normal).max(0.01)).clamp(0.0, 1.0)
}

/// `true` si la pression fait éclater la carcasse.
#[must_use]
pub fn over_inflated(p: &RealCarParams, air: f32, temperature: f32) -> bool {
    hot_pressure(p.tyre_pressure, air, temperature) > BURST_RATIO * p.tyre_pressure
}

/// Hauteur perdue par une roue à plat, en part de son rayon.
pub const FLAT_DROP: f32 = 0.25;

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

/// Eau (mm) au-delà de laquelle un pneu flotte à la vitesse de Horne ; plus mince, l'eau a le
/// temps de s'échapper et la vitesse monte (Huebner et al., 1986 : hauteur à la puissance −0,259).
const FLOODED: f32 = 2.5;
/// Profondeur (mm) des sculptures d'un pneu neuf, et d'un pneu usé jusqu'à la corde du témoin.
const NEW_TREAD: f32 = 8.0;
const BALD_TREAD: f32 = 1.6;

/// Profondeur (mm) des sculptures d'un pneu usé à `wear`.
#[must_use]
pub fn tread_depth(wear: f32) -> f32 {
    NEW_TREAD - (NEW_TREAD - BALD_TREAD) * wear.clamp(0.0, 1.0)
}

/// Vitesse (m/s) à laquelle un pneu gonflé à `pressure` bar perd le contact dans `depth` mm d'eau.
/// Au-dessus des sculptures, la relation de Horne ; en dessous, les sculptures évacuent une part
/// de l'eau (Gallaway et al., 1979 : leur profondeur à la puissance 0,06).
#[must_use]
pub fn floating_speed(pressure: f32, depth: f32, tread: f32) -> f32 {
    let thin = (FLOODED / depth.max(0.01)).max(1.0).powf(0.259);
    // Trente-deuxièmes de pouce, l'unité de la relation.
    let grooves = (tread.max(0.0) / 0.794 + 1.0).powf(0.06);
    let room = (1.0 - depth / tread.max(0.1)).clamp(0.0, 1.0);
    aquaplaning_speed(pressure) * thin * (1.0 + (grooves - 1.0) * room)
}

/// Freinage (N) de l'eau qu'un pneu large de `width` m pousse devant lui.
#[must_use]
pub fn water_drag(width: f32, depth: f32, speed: f32) -> f32 {
    0.5 * 1000.0 * width * depth.max(0.0) * 0.001 * speed * speed
}

/// Eau sous une roue.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct UnderWheel {
    /// Route mouillée (0 sèche, 1 trempée).
    pub wet: f32,
    /// Hauteur d'eau (mm), si elle est connue.
    pub depth: Option<f32>,
}

impl From<f32> for UnderWheel {
    fn from(wet: f32) -> Self {
        Self { wet, depth: None }
    }
}

/// Largeur (m) d'un pneu de voiture.
const TYRE_WIDTH: f32 = 0.2;

impl Tyre {
    /// Pneu dans son état du moment, sur un revêtement donné. `air` : voir [`hot_pressure`] ;
    /// `flat` : voir [`flatness`], 1 pour un pneu éclaté.
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        p: &RealCarParams,
        on: SurfaceGrip,
        water: impl Into<UnderWheel>,
        speed: f32,
        temperature: f32,
        wear: f32,
        (air, flat): (f32, f32),
        nominal: f32,
    ) -> Self {
        let warmth = heat_factor(temperature, p.tyre_best_temp, p.tyre_temp_range);
        let pressure = hot_pressure(p.tyre_pressure, air, temperature);
        let state = (warmth, pressure, wear, flat);
        Self::build(p, on, water.into(), speed, state, nominal)
    }

    /// Pneu mesuré de la roue `wheel` ([`super::rubber`]). `flat` : voir [`flatness`].
    #[must_use]
    pub fn measured(
        p: &RealCarParams,
        on: SurfaceGrip,
        water: impl Into<UnderWheel>,
        speed: f32,
        (car, wheel): (&CarState, usize),
        (air, flat): (f32, f32),
        nominal: f32,
    ) -> Self {
        let r = &car.rubber;
        let pressure = hot_pressure(p.tyre_pressure, air, r.air[wheel]);
        let state = (warmth(car.tyre_temp[wheel]), pressure, r.wear(wheel), flat);
        let mut tyre = Self::build(p, on, water.into(), speed, state, nominal);
        let pushed = tyre.rolling - tyre.flex;
        tyre.flex =
            (tyre.flex - 0.12 * flat) * rolling_warmth(r.core[wheel]) + BURST_ROLLING * flat;
        if r.on_rim(wheel) {
            tyre.mu = tyre.mu.min(RIM_GRIP * on.grip);
            tyre.flex = 0.1;
        }
        tyre.rolling = tyre.flex + pushed;
        let usual = RealCarParams::default();
        let left = (1.0 + (BURST_STIFFNESS - 1.0) * flat) / on.softness.max(0.1);
        tyre.stiff = Some(Stiff {
            capacity: capacity(p),
            left: [
                left * usual.tyre_peak_angle / p.tyre_peak_angle,
                left * usual.tyre_peak_ratio / p.tyre_peak_ratio,
            ],
        });
        tyre.peak_angle = tyre.angle_at(tyre.nominal);
        tyre.peak_ratio = tyre.ratio_at(tyre.nominal);
        tyre
    }

    fn build(
        p: &RealCarParams,
        on: SurfaceGrip,
        UnderWheel { wet, depth }: UnderWheel,
        speed: f32,
        (warmth, pressure, wear, flat): (f32, f32, f32, f32),
        nominal: f32,
    ) -> Self {
        // Trop ou trop peu gonflé : moins de gomme au sol.
        let inflated = pressure / (p.tyre_best_pressure * 1.1).max(0.1);
        let gap = inflated - 1.0;
        let inflation = (1.0 - 0.25 * gap * gap).max(0.6);
        let worn = 1.0 - 0.2 * ((wear - 0.8) / 0.2).clamp(0.0, 1.0) - 0.3 * wear * wet;
        let past = |floating: f32| ((speed / floating - 0.8) / 0.4).clamp(0.0, 1.0);
        let water = match depth {
            // Une mince pellicule laisse toujours toucher les grains du bitume.
            Some(mm) => {
                let lost = 0.7 + 0.2 * (mm / FLOODED).min(1.0);
                1.0 - lost * past(floating_speed(pressure, mm, tread_depth(wear)))
            }
            None => 1.0 - 0.7 * past(aquaplaning_speed(pressure)) * wet * wet,
        };
        let pushed = depth.map_or(0.0, |mm| {
            water_drag(TYRE_WIDTH, mm, speed) / nominal.max(1.0)
        });
        let blend = |full: f32, empty: f32| full + (empty - full) * flat;
        let mu = p.tyre_grip * on.grip * warmth * blend(inflation, 0.45) * worn * water;
        let soft = on.softness * (1.0 / inflated.max(0.01)).clamp(0.3, 3.0).powf(0.3);
        let flex = p.rolling_resistance * on.rolling * (1.0 / inflated.max(0.01)).clamp(0.3, 4.0)
            + 0.12 * flat;
        let peak_angle = p.tyre_peak_angle * soft * blend(1.0, 2.5);
        Self {
            mu: mu.max(0.01),
            slide: on.slide,
            peak_ratio: p.tyre_peak_ratio * soft,
            peak_angle,
            rolling: flex + pushed,
            nominal: nominal.max(1.0),
            flex,
            stiff: None,
        }
    }

    /// Tangente de la dérive qui donne le plus d'effort sous `load` newtons. Un pneu mesuré garde
    /// sa raideur quand le sol glisse : il arrive à son maximum d'autant plus tôt.
    #[must_use]
    pub fn angle_at(&self, load: f32) -> f32 {
        self.under(load).angle
    }

    /// Glissement en long qui donne le plus d'effort sous `load` newtons ([`Self::angle_at`]).
    #[must_use]
    pub fn ratio_at(&self, load: f32) -> f32 {
        self.under(load).ratio
    }

    /// Adhérence sous une charge (N) : un pneu surchargé adhère un peu moins par newton.
    #[must_use]
    pub fn grip_at(&self, load: f32) -> f32 {
        self.mu * (1.0 - 0.08 * (load / self.nominal - 1.0)).clamp(0.6, 1.1)
    }

    /// Ce pneu sous `load` newtons : ce qui ne dépend que de la charge, calculé une fois.
    #[must_use]
    pub fn under(&self, load: f32) -> LoadedTyre {
        let grip = self.grip_at(load);
        let (ratio, angle) = self.stiff.map_or((self.peak_ratio, self.peak_angle), |s| {
            (s.ratio(grip), s.angle(grip, load))
        });
        LoadedTyre {
            slide: self.slide,
            load,
            most: grip * load,
            ratio,
            angle,
        }
    }

    /// [`LoadedTyre::force`] sous `load` newtons.
    #[must_use]
    pub fn force(&self, ratio: f32, angle: f32, load: f32, lean: f32) -> TyreForce {
        self.under(load).force(ratio, angle, lean)
    }
}

/// Pneu sous une charge donnée ([`Tyre::under`]).
#[derive(Debug, Clone, Copy)]
pub struct LoadedTyre {
    slide: f32,
    load: f32,
    /// Plus grand effort (N).
    pub most: f32,
    /// Glissement en long, et tangente de la dérive, qui le donnent.
    pub ratio: f32,
    pub angle: f32,
}

impl LoadedTyre {
    /// Effort pour un glissement longitudinal `ratio` et une dérive de tangente `angle`.
    /// `lean` : écart de la roue à la verticale (rad), qui fait perdre de l'adhérence en travers.
    #[must_use]
    pub fn force(&self, ratio: f32, angle: f32, lean: f32) -> TyreForce {
        if self.load <= 0.0 {
            return TyreForce {
                long: 0.0,
                lat: 0.0,
                stiffness: 0.0,
            };
        }
        let x = ratio / self.ratio;
        let y = angle / self.angle;
        let sigma = (x * x + y * y).sqrt();
        // Effort divisé par σ : se calcule aussi à glissement nul.
        let secant = if sigma < 1.0 {
            1.5 - 0.5 * sigma * sigma
        } else {
            let past = sigma - 1.0;
            (self.slide + (1.0 - self.slide) / (1.0 + 0.5 * past * past)) / sigma
        };
        let max = self.most;
        TyreForce {
            long: max * secant * x,
            lat: -max * secant * y * (1.0 - 2.5 * lean * lean).max(0.5),
            stiffness: max * secant / self.ratio,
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
    // Un pneu de camion a plus de surface à l'air et plus de gomme à chauffer.
    let area = (p.wheel_radius / CAR_TYRE_RADIUS).powi(2).max(1.0);
    let cooling = (10.0 + 2.0 * speed) * (1.0 + 2.0 * wet) * area;
    let heat = 0.5 * slip_power + rolling_power - cooling * (temperature - AIR_TEMPERATURE);
    let temperature =
        (temperature + heat * dt / (TREAD_HEAT * area)).clamp(AIR_TEMPERATURE - 5.0, 400.0);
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
        Tyre::new(&p, on, 0.0, 20.0, p.tyre_best_temp, 0.0, (1.0, 0.0), 3500.0)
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
        let mu =
            |temp, wear, flat| Tyre::new(&p, dry, 0.0, 20.0, temp, wear, (1.0, flat), 3500.0).mu;
        assert!(mu(p.tyre_best_temp, 0.0, 0.0) > mu(150.0, 0.0, 0.0));
        assert!(mu(70.0, 0.0, 0.0) > mu(70.0, 1.0, 0.0));
        assert!(mu(70.0, 0.0, 1.0) < 0.5 * mu(70.0, 0.0, 0.0));
        // C'est la pression absolue qui suit la température.
        assert!((hot_pressure(2.3, 1.0, 93.0) - 3.125).abs() < 0.01);
        assert!((hot_pressure(2.3, air_for(2.3, 1.2), 20.0) - 1.2).abs() < 1e-4);
        // Aquaplanage : 2,3 bar, environ 95 km/h.
        assert!((aquaplaning_speed(2.3) * 3.6 - 96.0).abs() < 2.0);
        let wet = Surface::Asphalt.grip(1.0, 0.0, 0.0);
        let at = |v| Tyre::new(&p, wet, 1.0, v, 40.0, 0.0, (1.0, 0.0), 3500.0).mu;
        assert!(at(35.0) < 0.5 * at(15.0));
    }

    #[test]
    fn a_hole_empties_the_tyre_like_the_gas_simulation() {
        let p = RealCarParams::default();
        let volume = f64::from(air_volume(p.wheel_radius));
        let (gas, kelvin, outside) = (287.05, 293.0, 101_300.0);
        let mut mass = (f64::from(p.tyre_pressure) * 1e5 + outside) * volume / (gas * kelvin);
        let full = mass;
        let mut air = 1.0;
        for _ in 0..1200 {
            let up = se_gas::Upstream {
                pressure: mass * gas * kelvin / volume,
                density: mass / volume,
                gamma: 1.4,
                viscosity: 1.8e-5,
            };
            mass -= se_gas::gas_flow(&up, outside, 2e-3, 0.0).mass_flow * 0.05;
            air = leak(&p, air, 2.0, 20.0, 0.05);
        }
        assert!((f64::from(air) - mass / full).abs() < 2e-3, "{air}");
        // Un trou de 2 mm vide un pneu en quelques minutes, jamais sous la pression de l'air.
        assert!(air < 0.65 && air > 0.29);
        for _ in 0..20_000 {
            air = leak(&p, air, 2.0, 20.0, 0.05);
        }
        assert!(hot_pressure(p.tyre_pressure, air, 20.0) < 0.01);
        assert_eq!(flatness(&p, 1.0, 60.0, 3500.0), 0.0);
        let half = flatness(&p, air_for(p.tyre_pressure, 1.0), 20.0, 3500.0);
        assert!(half > 0.1 && half < 0.6, "{half}");
        assert!(flatness(&p, air, 20.0, 3500.0) > 0.95);
        assert!(!over_inflated(&p, 2.0, 100.0) && over_inflated(&p, 4.0, 20.0));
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

    #[test]
    fn depth_tread_and_pressure_decide_when_a_tyre_floats() {
        let kmh = |bar, mm, tread| floating_speed(bar, mm, tread) * 3.6;
        // Route inondée : Horne, quelle que soit la sculpture.
        assert!((kmh(2.3, 10.0, 8.0) - 96.0).abs() < 2.0);
        assert!((kmh(2.3, 10.0, 1.6) - 96.0).abs() < 2.0);
        assert!(kmh(2.3, 0.5, 8.0) > 130.0);
        assert!(kmh(2.3, 3.0, 8.0) > kmh(2.3, 3.0, 1.6) + 2.0);
        assert!(kmh(1.6, 3.0, 8.0) < kmh(2.3, 3.0, 8.0) - 10.0);
        // 1 cm d'eau à 72 km/h : 400 N par roue.
        assert!((water_drag(0.2, 10.0, 20.0) - 400.0).abs() < 1.0);
    }
}
