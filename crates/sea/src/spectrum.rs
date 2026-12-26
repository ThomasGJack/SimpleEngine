//! Hauteur, période et répartition de l'énergie des vagues selon le vent.

use std::f64::consts::TAU;

use glam::Vec2;

const G: f64 = crate::GRAVITY as f64;

/// Hauteur significative d'une mer pleinement levée, en U²/g (Pierson et Moskowitz, 1964, vent
/// à 10 m).
const FULL_HEIGHT: f64 = 0.22;
/// Croissance de la hauteur avec la distance de vent (Hasselmann et al., 1973, JONSWAP).
const GROWTH: f64 = 0.0016;
/// Pulsation du pic d'une mer pleinement levée, en g/U.
const FULL_PEAK: f64 = 0.855;
/// Distance de vent (en U²/g) où la mer JONSWAP atteint la hauteur de Pierson-Moskowitz.
const FULL_FETCH: f64 = (FULL_HEIGHT / GROWTH) * (FULL_HEIGHT / GROWTH);
/// Resserrement du pic d'une mer jeune (moyenne de JONSWAP).
const YOUNG: f64 = 3.3;
/// En dessous, le vent ne lève que des rides (m/s).
const CALM: f32 = 0.5;

/// Ce qui borne la mer du vent.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Limits {
    /// Distance d'eau libre au vent (m) ; `None` : le grand large.
    pub fetch: Option<f32>,
    /// Durée du vent (s) ; `None` : il souffle depuis assez longtemps.
    pub duration: Option<f32>,
}

/// Mer levée par un vent, au bout d'une distance de vent équivalente.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WindSea {
    /// Vent à 10 m (X, Z), en m/s ; les vagues vont où il va.
    pub wind: Vec2,
    /// Distance de vent équivalente (m) : celle qui donnerait cette mer sous ce vent.
    pub reach: f32,
}

/// Un train de vagues : hauteur significative, période de pic, sens de la marche.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Train {
    /// Hauteur significative (m).
    pub height: f32,
    /// Période du pic (s).
    pub period: f32,
    /// Direction où vont les vagues, unitaire (X, Z).
    pub toward: Vec2,
}

/// État de la mer du vent à un instant : la mer que ce vent lève, et celle qu'un vent passé a
/// laissée.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SeaKey {
    /// Mer du vent actuel.
    pub wind: WindSea,
    /// Mer d'avant, devenue houle.
    pub old: Train,
}

/// Une mer d'un vent passé perd la moitié de sa hauteur en ce temps (s). Ordre de grandeur
/// choisi : une tempête du large se calme en une journée.
const HALF_LIFE: f64 = 8.0 * 3600.0;
/// Au-delà de cet angle, un nouveau vent lève sa propre mer.
const TURNED: f32 = 0.6;

/// Distance équivalente (m) à un vent `u` (m/s) qui souffle depuis `seconds` (Shore Protection
/// Manual, 1984).
#[must_use]
pub fn reach_after(u: f32, seconds: f32) -> f32 {
    let u = f64::from(u.max(CALM));
    let x = f64::from(seconds.max(0.0)) * u.powf(0.34) * G.powf(0.33) / 77.23;
    x.powf(1.0 / 0.67) as f32
}

/// Inverse de [`reach_after`] : durée (s) qu'il faut au vent `u` pour lever la mer de `reach` m.
#[must_use]
pub fn time_to(u: f32, reach: f32) -> f32 {
    let u = f64::from(u.max(CALM));
    (77.23 * f64::from(reach.max(0.0)).powf(0.67) / (u.powf(0.34) * G.powf(0.33))) as f32
}

/// Distance où la mer du vent `u` est pleinement levée (m).
fn full_reach(u: f32) -> f32 {
    (FULL_FETCH * f64::from(u).powi(2) / G) as f32
}

impl WindSea {
    /// Mer établie sous ce vent, dans ces limites.
    #[must_use]
    pub fn settled(wind: Vec2, limits: Limits) -> Self {
        let u = wind.length();
        let full = full_reach(u);
        let by_place = limits.fetch.map_or(full, |f| f.max(0.0).min(full));
        let by_time = limits.duration.map_or(full, |t| reach_after(u, t));
        Self {
            wind,
            reach: by_place.min(by_time),
        }
    }

    /// Distance de vent sans unité, bornée à la mer pleinement levée.
    fn fetch(&self) -> f64 {
        let u = f64::from(self.wind.length());
        (G * f64::from(self.reach) / (u * u)).clamp(1e-3, FULL_FETCH)
    }

    /// Le train de vagues équivalent.
    #[must_use]
    pub fn train(&self) -> Train {
        let u = self.wind.length();
        if u < CALM || self.reach <= 0.0 {
            return Train {
                toward: Vec2::X,
                ..Train::default()
            };
        }
        let speed = f64::from(u);
        let x = self.fetch();
        // Les deux lois se rejoignent là où la mer est pleinement levée.
        let peak = (TAU * 3.5 * x.powf(-0.33)).max(FULL_PEAK);
        Train {
            height: (GROWTH * x.sqrt() * speed * speed / G) as f32,
            period: (TAU * speed / (G * peak)) as f32,
            toward: self.wind / u,
        }
    }

    /// Resserrement du pic : 3,3 pour une mer jeune, 1 (Pierson-Moskowitz) une fois établie.
    fn sharpness(&self) -> f64 {
        let age = (FULL_FETCH / self.fetch()).ln() / 4.0;
        1.0 + (YOUNG - 1.0) * age.clamp(0.0, 1.0)
    }
}

impl SeaKey {
    /// Mer établie.
    #[must_use]
    pub fn settled(wind: Vec2, limits: Limits) -> Self {
        Self {
            wind: WindSea::settled(wind, limits),
            old: Train {
                toward: Vec2::X,
                ..Train::default()
            },
        }
    }

    /// La même mer `seconds` plus tard, sous le vent `wind`.
    #[must_use]
    pub fn after(&self, wind: Vec2, limits: Limits, seconds: f32) -> Self {
        let mut old = self.old;
        old.height *= 0.5f64.powf(f64::from(seconds) / HALF_LIFE) as f32;
        let before = self.wind.train();
        let turned = self.wind.wind.angle_to(wind).abs() > TURNED;
        let full = WindSea::settled(
            wind,
            Limits {
                duration: None,
                ..limits
            },
        );
        let most = full.train().height;
        // Part de la mer que le nouveau vent continue de pousser.
        let kept = if turned { 0.0 } else { before.height.min(most) };
        let lost = (before.height.powi(2) - kept.powi(2)).max(0.0).sqrt();
        if lost > 0.01 {
            old = merge(
                old,
                Train {
                    height: lost,
                    ..before
                },
            );
        }
        let u = wind.length();
        // Distance qui donne la même hauteur sous ce vent.
        let share = f64::from(kept) * G / (GROWTH * f64::from(u.max(CALM)).powi(2));
        let start = (share * share * f64::from(u).powi(2) / G) as f32;
        let reach = reach_after(u, time_to(u, start) + seconds).min(full.reach);
        Self {
            wind: WindSea { wind, reach },
            old,
        }
    }

    /// `true` si la mer ne changera plus sous ce vent.
    #[must_use]
    pub fn is_settled(&self, wind: Vec2, limits: Limits) -> bool {
        let full = WindSea::settled(
            wind,
            Limits {
                duration: None,
                ..limits
            },
        );
        self.old.height < 0.02
            && self.wind.wind.distance(wind) < 0.05
            && self.wind.reach > 0.995 * full.reach
    }

    /// Hauteur significative de l'ensemble (m).
    #[must_use]
    pub fn height(&self) -> f32 {
        self.wind.train().height.hypot(self.old.height)
    }
}

/// Deux trains en un, l'énergie conservée.
fn merge(a: Train, b: Train) -> Train {
    let (ea, eb) = (a.height * a.height, b.height * b.height);
    let sum = (ea + eb).max(1e-12);
    let strongest = if ea > eb { a.toward } else { b.toward };
    Train {
        height: sum.sqrt(),
        period: (a.period * ea + b.period * eb) / sum,
        toward: (a.toward * ea + b.toward * eb).normalize_or(strongest),
    }
}

/// Répartition de l'énergie d'un train : par fréquence, puis par direction.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shape {
    train: Train,
    sharpness: f64,
    /// Étalement en direction au pic (Mitsuyasu et al., 1975).
    focus: f64,
}

impl Shape {
    /// Mer du vent.
    #[must_use]
    pub fn of_wind(sea: &WindSea) -> Self {
        let train = sea.train();
        let peak = TAU / f64::from(train.period.max(1e-3));
        let age = f64::from(sea.wind.length()) * peak / G;
        Self {
            train,
            sharpness: sea.sharpness(),
            focus: (11.5 * age.max(1e-3).powf(-2.5)).clamp(1.0, 25.0),
        }
    }

    /// Houle venue de loin : le voyage a trié ses vagues par longueur et par direction.
    #[must_use]
    pub fn of_swell(train: Train) -> Self {
        Self {
            train,
            sharpness: 7.0,
            focus: 60.0,
        }
    }

    /// Mer d'un vent tombé.
    #[must_use]
    pub fn of_old(train: Train) -> Self {
        Self {
            train,
            sharpness: YOUNG,
            focus: 17.0,
        }
    }

    /// Le train décrit.
    #[must_use]
    pub fn train(&self) -> Train {
        self.train
    }

    /// Densité à la fréquence `f` (Hz), sans unité de hauteur : à ramener à la hauteur voulue.
    #[must_use]
    pub fn density(&self, f: f64) -> f64 {
        let peak = 1.0 / f64::from(self.train.period.max(1e-3));
        let r = f / peak;
        if r < 0.3 {
            return 0.0;
        }
        let width = if r <= 1.0 { 0.07 } else { 0.09 };
        let bump = (-0.5 * ((r - 1.0) / width).powi(2)).exp();
        r.powi(-5) * (-1.25 * r.powi(-4)).exp() * self.sharpness.powf(bump) / peak
    }

    /// Part (non normée) de l'énergie qui va dans la direction `toward` à la fréquence `f`.
    #[must_use]
    pub fn spread(&self, f: f64, toward: Vec2) -> f64 {
        let r = f * f64::from(self.train.period);
        let power = if r < 1.0 { r.powi(5) } else { r.powf(-2.5) };
        let s = (self.focus * power).max(0.5);
        // cos²(θ/2) = (1 + cos θ) / 2.
        let half = f64::midpoint(1.0, f64::from(self.train.toward.dot(toward)));
        half.max(0.0).powf(s)
    }

    /// Moment d'ordre zéro (m²) : le carré de la hauteur sur 16.
    #[must_use]
    pub fn energy(&self) -> f64 {
        f64::from(self.train.height).powi(2) / 16.0
    }

    /// Spectre en m²/Hz à la fréquence `f`.
    #[must_use]
    pub fn at(&self, f: f64) -> f64 {
        self.density(f) * self.energy() / self.sum(0.0, f64::INFINITY)
    }

    /// Intégrale de [`Self::density`] de `from` à `to` (Hz).
    #[must_use]
    pub fn sum(&self, from: f64, to: f64) -> f64 {
        let peak = 1.0 / f64::from(self.train.period.max(1e-3));
        let (from, to) = (from.max(0.3 * peak), to.min(30.0 * peak));
        if to <= from {
            return 0.0;
        }
        // Pas d'un pour cent en fréquence : le pic en a sept de large.
        let steps = ((to / from).ln() / 0.01).ceil().max(4.0) as usize;
        let ratio = (to / from).powf(1.0 / steps as f64);
        let mut total = 0.0;
        let mut f = from;
        for _ in 0..steps {
            let next = f * ratio;
            total += self.density((f * next).sqrt()) * (next - f);
            f = next;
        }
        total
    }
}

/// Nombre d'onde (rad/m) d'une vague de pulsation `omega` (rad/s) sur `depth` mètres d'eau :
/// ω² = g k tanh(k h).
#[must_use]
pub fn dispersion(omega: f64, depth: f64) -> f64 {
    let deep = omega * omega / G;
    if deep <= 0.0 {
        return 0.0;
    }
    let depth = depth.max(1e-3);
    // Départ : Guo (2002), à 0,75 % près ; deux pas de Newton suffisent ensuite.
    let x = omega * (depth / G).sqrt();
    let mut k = deep * (1.0 - (-x.powf(2.5)).exp()).powf(-0.4);
    for _ in 0..3 {
        let t = (k * depth).tanh();
        let f = k * t - deep;
        let slope = t + k * depth * (1.0 - t * t);
        k -= f / slope;
    }
    k
}

/// Vitesse d'une crête (m/s) : longueur d'onde (m) et profondeur (m).
#[must_use]
pub fn wave_speed(length: f64, depth: f64) -> f64 {
    let k = TAU / length;
    (G / k * (k * depth).tanh()).sqrt()
}

/// Vitesse de l'énergie (m/s) d'une vague de pulsation `omega` et de nombre d'onde `k`.
#[must_use]
pub fn group_speed(omega: f64, k: f64, depth: f64) -> f64 {
    let kh = (k * depth).max(1e-6);
    let spare = if kh > 300.0 {
        0.0
    } else {
        2.0 * kh / (2.0 * kh).sinh()
    };
    0.5 * omega / k * (1.0 + spare)
}
