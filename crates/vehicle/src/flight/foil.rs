//! Portance et traînée d'un profil d'aile, à tous les angles.
//!
//! - Avant le décrochage : droite de portance d'une aile d'envergure finie (Helmbold, 1942),
//!   arrondie jusqu'au coefficient maximal ; traînée de profil et traînée induite.
//! - Après : plaque plane inclinée (Viterna et Corrigan, 1982), jusqu'à l'aile en travers.
//! - Gouvernes et volets : théorie des profils minces (Glauert) avec un rendement mesuré.

use std::f32::consts::PI;

use super::section::Section;

/// Part du coefficient maximal où la courbe quitte la droite.
const ROUNDING: f32 = 0.85;
/// Angle (rad) sur lequel l'écoulement se décolle entièrement, après le maximum.
const SEPARATION: f32 = 0.14;
/// Rendement d'une gouverne réelle par rapport à la théorie (fente, frottement).
const FLAP_EFFICIENCY: f32 = 0.7;
/// Part du gain de portance d'un volet qui reste au coefficient maximal.
const FLAP_AT_STALL: f32 = 0.6;
/// Portance maximale perdue par une aile entièrement givrée (essais NASA : 30 à 50 %).
const ICE_LIFT_LOSS: f32 = 0.4;
/// Traînée de profil ajoutée par une aile entièrement givrée.
const ICE_DRAG: f32 = 0.03;

/// Profil d'une aile et ses limites.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Foil {
    /// Coefficient de portance à angle nul (0 pour un profil symétrique).
    pub camber_lift: f32,
    /// Coefficient de portance maximal, volets rentrés.
    pub max_lift: f32,
    /// Coefficient de traînée à portance nulle.
    pub drag: f32,
    /// Rendement d'envergure d'Oswald (0,7 à 0,95).
    pub oswald: f32,
    /// Profil essayé en soufflerie : sa pente et sa traînée remplacent la théorie.
    pub section: Section,
}

impl Default for Foil {
    /// Profil NACA 2412 d'un avion léger.
    fn default() -> Self {
        Self {
            camber_lift: 0.25,
            max_lift: 1.45,
            drag: 0.009,
            oswald: 0.8,
            section: Section::Thin,
        }
    }
}

/// État d'un morceau d'aile : allongement, gouverne braquée, givre, sol proche.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FoilSetting {
    /// Allongement de l'aile entière (envergure² / surface).
    pub aspect: f32,
    /// Part de la corde occupée par la gouverne ou le volet (0 à 1).
    pub flap_chord: f32,
    /// Braquage vers le bas (rad), positif quand il augmente la portance.
    pub flap_angle: f32,
    /// Givre, de 0 (propre) à 1.
    pub ice: f32,
    /// Part de la traînée induite qui reste près du sol (voir [`ground_effect`]).
    pub induced: f32,
}

impl Default for FoilSetting {
    fn default() -> Self {
        Self {
            aspect: 7.0,
            flap_chord: 0.0,
            flap_angle: 0.0,
            ice: 0.0,
            induced: 1.0,
        }
    }
}

/// Coefficients d'un morceau d'aile.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FoilCoefficients {
    /// Portance.
    pub lift: f32,
    /// Traînée, induite comprise.
    pub drag: f32,
    /// Moment de tangage au quart de la corde (positif : à cabrer).
    pub moment: f32,
    /// Part décollée de l'écoulement, de 0 (collé) à 1 (décroché).
    pub stalled: f32,
}

/// Pente de portance (par radian) d'une aile d'envergure finie : `2πA / (2 + √(4 + A²))`.
pub fn lift_slope(aspect: f32) -> f32 {
    let a = aspect.max(0.1);
    2.0 * PI * a / (2.0 + (4.0 + a * a).sqrt())
}

/// Pente de portance d'une aile finie dont le profil a `share` fois la pente d'une plaque mince :
/// la même formule, avec la pente du profil à la place de 2π.
pub fn section_slope(aspect: f32, share: f32) -> f32 {
    let a = aspect.max(0.1);
    2.0 * PI * share * a / (2.0 * share + (4.0 * share * share + a * a).sqrt())
}

/// Part de la traînée induite qui reste à `height` du sol, pour une envergure donnée
/// (McCormick) : `(16 h/b)² / (1 + (16 h/b)²)`.
pub fn ground_effect(height: f32, span: f32) -> f32 {
    let ratio = 16.0 * height.max(0.0) / span.max(0.01);
    let square = ratio * ratio;
    if square.is_finite() {
        (square / (1.0 + square)).max(0.1)
    } else {
        1.0
    }
}

/// Efficacité d'une gouverne occupant la part `chord` de la corde (Glauert) : un degré de
/// gouverne vaut autant de degrés d'aile.
pub fn flap_effectiveness(chord: f32) -> f32 {
    let theta = (2.0 * chord.clamp(0.0, 1.0) - 1.0).acos();
    1.0 - (theta - theta.sin()) / PI
}

/// Effet d'une vraie gouverne : la fente et le frottement en prennent une part, sauf quand
/// toute la surface tourne.
pub fn control_effect(chord: f32) -> f32 {
    let chord = chord.clamp(0.0, 1.0);
    flap_effectiveness(chord) * (FLAP_EFFICIENCY + (1.0 - FLAP_EFFICIENCY) * chord * chord)
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl Foil {
    /// Aile au profil mesuré ; `None` pour un profil quelconque.
    #[must_use]
    pub fn of(section: Section) -> Option<Self> {
        let data = section.data()?;
        Some(Self {
            camber_lift: data.camber,
            max_lift: data.max_lift,
            drag: data.drag.0,
            section,
            ..Self::default()
        })
    }

    /// Pente de portance (par radian) pour un allongement.
    #[must_use]
    pub fn slope(&self, aspect: f32) -> f32 {
        match self.section.data() {
            Some(data) => section_slope(aspect, data.slope),
            None => lift_slope(aspect),
        }
    }

    /// Coefficient maximal d'une aile ainsi réglée.
    pub fn max_lift_with(&self, setting: &FoilSetting) -> f32 {
        self.top(setting, self.flap_lift(setting))
    }

    /// Voir [`Self::max_lift_with`] ; `flap` : [`Self::flap_lift`], coûteuse à recalculer.
    fn top(&self, setting: &FoilSetting, flap: f32) -> f32 {
        let ice = 1.0 - ICE_LIFT_LOSS * setting.ice.clamp(0.0, 1.0);
        // Aucun gain si toute la surface tourne.
        let gain = FLAP_AT_STALL * (1.0 - setting.flap_chord.clamp(0.0, 1.0)) * flap;
        (self.max_lift + gain).max(0.05) * ice
    }

    /// Portance ajoutée par la gouverne, à angle égal.
    fn flap_lift(&self, setting: &FoilSetting) -> f32 {
        if setting.flap_chord <= 0.0 {
            return 0.0;
        }
        let turn = setting.flap_angle.clamp(-1.0, 1.0);
        // Au-delà d'une vingtaine de degrés, l'air se décolle de la gouverne.
        let useful = 0.45 * (turn / 0.45).tanh();
        self.slope(setting.aspect / setting.induced.max(0.1))
            * control_effect(setting.flap_chord)
            * useful
    }

    /// Angle d'attaque (rad) où la portance est maximale.
    pub fn stall_angle(&self, setting: &FoilSetting) -> f32 {
        let slope = self.slope(setting.aspect / setting.induced.max(0.1));
        let zero = self.camber_lift + self.flap_lift(setting);
        ((2.0 - ROUNDING) * self.max_lift_with(setting) - zero) / slope
    }

    /// Coefficients à un angle d'attaque (rad), de −π à π.
    pub fn coefficients(&self, angle: f32, setting: &FoilSetting) -> FoilCoefficients {
        let induced = setting.induced.clamp(0.1, 1.0);
        let aspect = setting.aspect.max(0.1);
        let slope = self.slope(aspect / induced);
        let turned = self.flap_lift(setting);
        let zero = self.camber_lift + turned;
        let ice = setting.ice.clamp(0.0, 1.0);
        let top = self.top(setting, turned);
        // Sur le dos, un profil cambré porte moins bien.
        let ice_loss = 1.0 - ICE_LIFT_LOSS * ice;
        let bottom =
            (self.max_lift - 1.2 * self.camber_lift - FLAP_AT_STALL * turned).max(0.05) * ice_loss;

        // Une droite, puis une parabole de même pente qui culmine au coefficient maximal.
        let linear = zero + slope * angle;
        let (sign, limit) = if linear >= 0.0 {
            (1.0, top)
        } else {
            (-1.0, bottom)
        };
        let size = linear.abs();
        let knee = ROUNDING * limit;
        let peak = (2.0 - ROUNDING) * limit;
        let attached = if size <= knee {
            size
        } else {
            let past = ((size - knee) / (peak - knee)).min(1.0);
            knee + (limit - knee) * past * (2.0 - past)
        } * sign;
        let stalled = smooth((size - peak) / slope / SEPARATION);

        // Plaque plane : portance ½ Cx sin 2α, traînée Cx sin² α.
        let broadside = (1.11 + 0.018 * aspect).min(2.0);
        // Une gouverne braquée incline la corde d'une aile même décrochée : c'est elle qui sort
        // un avion de vrille.
        let tilt = setting.flap_chord.clamp(0.0, 1.0) * setting.flap_angle;
        let (sin, cos) = (angle + tilt).sin_cos();
        let plate_lift = broadside * sin * cos;
        let plate_drag = self.drag + broadside * sin * sin;

        let flap = setting.flap_chord.clamp(0.0, 0.5) * setting.flap_angle.sin().powi(2);
        // La traînée d'un profil mesuré croît avec sa portance ; `drag` garde ce que l'aile
        // réelle ajoute (rivets, saleté).
        let shape = match self.section.data() {
            Some(data) => self.drag + data.drag_at(attached - turned) - data.drag.0,
            None => self.drag,
        };
        let attached_drag = shape
            + ICE_DRAG * ice
            + 0.9 * flap
            + induced * attached * attached / (PI * self.oswald.clamp(0.3, 1.0) * aspect);
        let lift = attached + (plate_lift - attached) * stalled;
        let drag = attached_drag + (plate_drag.max(attached_drag) - attached_drag) * stalled;

        // Collé : moment de cambrure. Décollé : la poussée recule vers le milieu de la corde.
        let camber = -0.2 * self.camber_lift - 0.2 * turned;
        let normal = lift * cos + drag * sin;
        let moment = camber * (1.0 - stalled) - 0.25 * normal * stalled;
        FoilCoefficients {
            lift,
            drag,
            moment,
            stalled,
        }
    }
}

/// Vitesse de décrochage (m/s) en palier : `√(2 m g / (ρ S Cz_max))`.
pub fn stall_speed(weight: f32, density: f32, area: f32, max_lift: f32) -> f32 {
    (2.0 * weight.max(0.0) / (density * area * max_lift).max(1e-6)).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_slope_is_the_one_of_the_formula() {
        // Aile infinie : 2π ; allongement 7 : 4,74 par radian (Helmbold).
        assert!((lift_slope(1e5) - 2.0 * PI).abs() < 0.01);
        assert!((lift_slope(7.0) - 4.735).abs() < 0.03);
        let (foil, set) = (Foil::default(), FoilSetting::default());
        let at = |a: f32| foil.coefficients(a, &set).lift;
        assert!(((at(0.05) - at(0.0)) / 0.05 - lift_slope(7.0)).abs() < 0.02);
    }

    #[test]
    fn lift_peaks_at_the_maximum_then_drops() {
        let (foil, set) = (Foil::default(), FoilSetting::default());
        let stall = foil.stall_angle(&set);
        assert!(
            (14.0..22.0).contains(&stall.to_degrees()),
            "{}",
            stall.to_degrees()
        );
        let best = (0..900)
            .map(|i| foil.coefficients((i as f32 * 0.1).to_radians(), &set).lift)
            .fold(0.0, f32::max);
        assert!((best - foil.max_lift).abs() < 0.01, "{best}");
        let after = foil.coefficients(stall + 0.14, &set);
        assert!(after.lift < 0.8 * best && after.stalled > 0.99, "{after:?}");
        // En travers, l'aile est une plaque : elle ne porte plus et freine à plein.
        let broadside = foil.coefficients(PI / 2.0, &set);
        assert!(broadside.lift.abs() < 0.01 && broadside.drag > 1.1);
    }

    #[test]
    fn flaps_ice_and_ground_change_the_wing_the_right_way() {
        let foil = Foil::default();
        let clean = FoilSetting::default();
        let flaps = FoilSetting {
            flap_chord: 0.25,
            flap_angle: 0.6,
            ..clean
        };
        let iced = FoilSetting { ice: 1.0, ..clean };
        assert!(foil.max_lift_with(&flaps) > foil.max_lift + 0.3);
        assert!(foil.stall_angle(&flaps) < foil.stall_angle(&clean));
        assert!(foil.max_lift_with(&iced) < 0.65 * foil.max_lift);
        assert!(foil.coefficients(0.1, &iced).drag > foil.coefficients(0.1, &clean).drag);
        // McCormick : à un dixième d'envergure, il reste 72 % de la traînée induite.
        assert!((ground_effect(1.0, 10.0) - 0.719).abs() < 0.002);
        assert!(ground_effect(100.0, 10.0) > 0.999);
        // Une gouverne de 25 % de la corde vaut 61 % de l'aile entière (Glauert).
        assert!((flap_effectiveness(0.25) - 0.609).abs() < 0.002);
        assert!((flap_effectiveness(1.0) - 1.0).abs() < 1e-4);
    }

    #[test]
    fn every_angle_gives_a_continuous_finite_answer() {
        let (foil, set) = (Foil::default(), FoilSetting::default());
        let mut last = foil.coefficients(-PI, &set);
        for i in 1..=7200 {
            let next = foil.coefficients(-PI + PI * i as f32 / 3600.0, &set);
            assert!(next.lift.is_finite() && next.drag > 0.0);
            assert!(
                (next.lift - last.lift).abs() < 0.03,
                "{i} {last:?} {next:?}"
            );
            last = next;
        }
    }
}
