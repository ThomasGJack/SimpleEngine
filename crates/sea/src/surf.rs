//! Forme des vagues près du bord : creux longs et crêtes raides, déferlement, montée sur le sable.
//!
//! Une vague est suivie par son enveloppe et sa phase, tirées de la somme des vagues : les
//! grandes d'une série se brisent donc plus loin du bord que les petites.

use std::f32::consts::{FRAC_PI_2, PI};

use crate::GRAVITY;
use crate::waves::SeaNow;

/// Fond sous un point de la mer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shore {
    /// Profondeur d'eau calme (m) ; négative sur la terre.
    pub depth: f32,
    /// Pente du fond (tangente), lissée.
    pub slope: f32,
}

impl Shore {
    /// Le large.
    pub const DEEP: Self = Self {
        depth: 1e4,
        slope: 0.0,
    };
}

/// Façon dont une vague se brise.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Breaker {
    /// Glissant : la crête mousse et coule sur l'avant.
    Spilling,
    /// Plongeant : la crête se jette en avant, en rouleau.
    Plunging,
    /// Gonflant : la vague monte sur la pente sans se retourner.
    Surging,
}

impl Breaker {
    /// Selon le nombre d'Iribarren au large (Battjes, 1974).
    #[must_use]
    pub fn of(iribarren: f32) -> Self {
        if iribarren < 0.5 {
            Self::Spilling
        } else if iribarren <= 3.3 {
            Self::Plunging
        } else {
            Self::Surging
        }
    }

    /// Nom français.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Spilling => "glissant",
            Self::Plunging => "plongeant",
            Self::Surging => "gonflant",
        }
    }
}

/// Nombre d'Iribarren ξ₀ : pente du fond, hauteur et longueur de la vague au large.
#[must_use]
pub fn iribarren(slope: f32, height: f32, length: f32) -> f32 {
    slope / (height / length.max(1e-3)).max(1e-9).sqrt()
}

/// Hauteur sur profondeur où une vague se brise (Battjes, 1974), mesurée pour ξ₀ de 0,05 à 2.
#[must_use]
pub fn breaker_index(iribarren: f32) -> f32 {
    1.06 + 0.14 * iribarren.clamp(0.05, 2.0).ln()
}

/// Montée de l'eau sur la plage au-dessus du niveau calme (Stockdon et al., 2006) : niveau moyen
/// et amplitude du va-et-vient, crête à creux (m).
#[must_use]
pub fn run_up(slope: f32, height: f32, length: f32) -> (f32, f32) {
    // Loi relevée sur dix plages, de pente 0,01 à 0,16 ; au-delà, elle s'envolerait.
    let slope = slope.clamp(0.0, 0.2);
    let size = height * length;
    (
        0.35 * slope * size.sqrt(),
        (size * (0.563 * slope * slope + 0.004)).sqrt(),
    )
}

/// Hauteur atteinte par 2 % des vagues (m), même source.
#[must_use]
pub fn run_up_2(slope: f32, height: f32, length: f32) -> f32 {
    let (mean, swash) = run_up(slope, height, length);
    1.1 * (mean + swash / 2.0)
}

/// Part de la mer du large couverte d'écume, vent à 10 m en m/s (Monahan et O'Muircheartaigh,
/// 1980).
#[must_use]
pub fn whitecaps(wind: f32) -> f32 {
    (3.84e-6 * wind.max(0.0).powf(3.41)).min(1.0)
}

/// Hauteur d'enveloppe dépassée par 2 % des vagues, rapportée à la hauteur significative.
const RARE: f32 = 1.4;
/// Une vague dépasse d'autant sa limite avant de céder (exposant du raccord).
const HOLD: i32 = 16;

/// Épaisseur d'eau (m) que le sol boit au sec : sans elle, un film restait sur un sol plat posé au
/// niveau de la mer.
const SOAK: f32 = 0.03;

/// Loi de la surface en un endroit : tout ce qui ne dépend pas de la vague qui passe.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Form {
    depth: f32,
    /// Demi-hauteur où une vague se brise (m).
    limit: f32,
    /// Demi-hauteur du va-et-vient, par unité d'enveloppe (sans unité) ; plafond.
    swash: f32,
    /// Montée du niveau moyen (m).
    setup: f32,
    /// Nombre d'onde de la vague moyenne (rad/m).
    number: f32,
    shallow: bool,
}

impl Form {
    /// `spread` : écart type de la hauteur ici, avant déferlement.
    #[must_use]
    pub fn new(sea: &SeaNow, shore: Shore, spread: f32) -> Self {
        let soaked = (SOAK - shore.depth.max(0.0)).max(0.0);
        // Sur plus d'une longueur d'onde d'eau, une vague ignore le fond.
        if shore.depth > sea.length() || spread < 1e-4 {
            return Self {
                depth: shore.depth,
                limit: 1e6,
                swash: 0.0,
                setup: -soaked,
                number: sea.middle * sea.middle / GRAVITY,
                shallow: false,
            };
        }
        let length = sea.length();
        let index = breaker_index(iribarren(shore.slope, sea.height, length));
        // Derrière un cap, il n'arrive qu'une part de la mer.
        let share = (4.0 * spread / sea.height.max(1e-4)).min(1.0);
        let height = sea.height * share;
        let (mean, swash) = run_up(shore.slope, height, length);
        let breaks = height / index;
        let wet = shore.depth.max(0.0);
        Self {
            depth: shore.depth,
            limit: index * wet / 2.0,
            // 2 % des vagues dépassent 1,4 fois la hauteur significative (Rayleigh) : elles
            // montent là où Stockdon les a vues.
            swash: 0.55 / RARE * swash / (2.0 * spread),
            setup: 1.1 * mean * (1.0 - wet / breaks.max(1e-3)).clamp(0.0, 1.0) - soaked,
            number: guo(sea.middle, wet.max(0.1)),
            shallow: true,
        }
    }

    /// Profondeur d'eau calme (m).
    #[must_use]
    pub fn depth(&self) -> f32 {
        self.depth
    }

    /// Part du mouvement horizontal du large encore libre : près du bord, la forme de la vague
    /// est donnée par [`Self::surface`].
    #[must_use]
    pub fn loose(&self) -> f32 {
        if !self.shallow {
            return 1.0;
        }
        1.0 - (bend(self.ursell(self.limit.min(1e3) * 0.5)).0 / MOST).min(1.0)
    }

    /// Nombre d'Ursell d'une vague de demi-hauteur `a`.
    fn ursell(&self, a: f32) -> f32 {
        let kh = self.number * self.depth.max(0.1);
        0.75 * a * self.number / kh.powi(3)
    }

    /// Hauteur de l'eau et part de la vague qui se brise, d'après la somme des vagues (`cosine`)
    /// et la même avancée d'un quart de tour (`sine`).
    #[must_use]
    pub fn surface(&self, cosine: f32, sine: f32) -> (f32, f32) {
        if !self.shallow {
            return (cosine + self.setup, 0.0);
        }
        let size = cosine.hypot(sine);
        if size < 1e-5 {
            return (self.setup, 0.0);
        }
        let limit = self.limit.hypot(self.swash * size).max(1e-4);
        let over = size / limit;
        let kept = size / (1.0 + over.powi(HOLD)).powf(1.0 / HOLD as f32);
        let shape = profile(self.ursell(kept), cosine / size, sine / size);
        (self.setup + kept * shape, step(0.9, 1.3, over))
    }

    /// Demi-hauteur d'une vague ordinaire ici (m).
    #[must_use]
    pub fn crest(&self) -> f32 {
        self.limit.clamp(0.05, 50.0)
    }

    /// Part gardée de la vitesse des grains d'eau, et vitesse (m/s) dont une vague brisée
    /// pousse l'eau vers la plage.
    #[must_use]
    pub fn motion(&self, breaking: f32) -> (f32, f32) {
        if !self.shallow {
            return (1.0, 0.0);
        }
        // Une vague plafonnée par le fond n'a plus que la vitesse de sa hauteur.
        let bore = 0.5 * (GRAVITY * self.depth.max(0.1)).sqrt();
        (1.0 - 0.6 * breaking, bore * breaking)
    }
}

fn step(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Nombre d'onde (rad/m), à 0,75 % près (Guo, 2002).
fn guo(omega: f32, depth: f32) -> f32 {
    let x = omega * (depth / GRAVITY).sqrt();
    omega * omega / GRAVITY * (1.0 - (-x.powf(2.5)).exp()).max(1e-6).powf(-0.4)
}

/// Plus forte déformation relevée.
const MOST: f32 = 0.857;

/// Déformation d'une vague et part de dissymétrie avant-arrière (rad), selon son nombre
/// d'Ursell : 25 000 mesures en mer (Ruessink et al., 2012).
fn bend(ursell: f32) -> (f32, f32) {
    let u = ursell.max(1e-6);
    let much = MOST / (1.0 + ((-0.471 - u.log10()) / 0.297).exp());
    let lean = -FRAC_PI_2 + FRAC_PI_2 * (0.815 / u.powf(0.672)).tanh();
    (much, lean)
}

/// Forme d'une vague de demi-hauteur 1 (Abreu et al., 2010) : `cosine` et `sine` sont ceux de sa
/// phase, nulle à la crête et positive devant elle.
fn profile(ursell: f32, cosine: f32, sine: f32) -> f32 {
    let (much, lean) = bend(ursell);
    let b2 = 2.0 * much * much / (9.0 + 2.0 * much * much);
    let r = 2.0 * b2.sqrt() / (1.0 + b2);
    let phi = -lean - FRAC_PI_2;
    let f = (1.0 - r * r).sqrt();
    // Le temps de la formule part du passage à zéro et avance : sin = `cosine`, cos = `sine`.
    let (sp, cp) = phi.sin_cos();
    f * (cosine + r * sp / (1.0 + f)) / (1.0 - r * (sine * cp - cosine * sp))
}

/// Avance (rad) de la crête de la formule sur la phase nulle : elle dit à l'image où est l'avant
/// de la vague.
#[must_use]
pub fn crest_phase(ursell: f32) -> f32 {
    let mut best = (0.0, f32::MIN);
    for i in -64..64 {
        let a = i as f32 / 64.0 * PI;
        let h = profile(ursell, a.cos(), a.sin());
        if h > best.1 {
            best = (a, h);
        }
    }
    best.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_waves_are_sines_and_big_ones_lean_forward() {
        for i in 0..32 {
            let a = i as f32 * 0.2;
            let flat = profile(1e-5, a.cos(), a.sin());
            assert!((flat - a.cos()).abs() < 0.02, "{a} {flat}");
        }
        // Crête à creux : deux, quelle que soit la déformation.
        for u in [0.01, 0.1, 1.0, 10.0, 100.0] {
            let all: Vec<f32> = (0..720)
                .map(|i| (i as f32).to_radians() / 2.0)
                .map(|a| profile(u, a.cos(), a.sin()))
                .collect();
            let (low, high) =
                (all.iter()).fold((9.0f32, -9.0f32), |m, h| (m.0.min(*h), m.1.max(*h)));
            assert!((high - low - 2.0).abs() < 0.1, "{u} : {low} {high}");
            let mean = all.iter().sum::<f32>() / 720.0;
            assert!(mean.abs() < 0.02, "{u} {mean}");
        }
        // Brisée, elle est plus raide devant (phase positive) que derrière.
        let steepest = |sign: f32| {
            (0..314)
                .map(|i| i as f32 * 0.01 * sign)
                .map(|a| {
                    let next = a + 0.01 * sign;
                    (profile(50.0, a.cos(), a.sin()) - profile(50.0, next.cos(), next.sin())).abs()
                })
                .fold(0.0f32, f32::max)
        };
        let (front, back) = (steepest(1.0), steepest(-1.0));
        assert!(front > 1.4 * back, "{front} {back}");
    }
}
