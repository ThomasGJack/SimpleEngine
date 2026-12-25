//! Modes de vibration d'un objet, d'après sa matière et sa forme.
//!
//! Un objet frappé vibre à des fréquences qui ne dépendent que de lui : ses modes. Leur
//! hauteur vient de la taille et de la rigidité, leur durée des pertes de la matière.

use std::f32::consts::PI;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex};

use glam::Vec3;
use serde::{Deserialize, Serialize};

use super::Substance;
use super::plate::free_plate;
use super::substance::TABLEWARE_LOSS;

/// Fréquences calculées (Hz).
pub(crate) const LOWEST: f32 = 25.0;
pub(crate) const HIGHEST: f32 = 16_000.0;
/// Modes gardés par tiers d'octave : au-delà, l'oreille ne les sépare plus. Les gardés portent
/// l'énergie des autres.
const PER_BAND: usize = 5;
/// Derniers objets calculés, du plus récent au plus ancien : une scène n'a que quelques sortes
/// d'objets qui se cognent, et les mêmes à chaque tick.
static KNOWN: Mutex<Vec<(SoundBody, Arc<[Mode]>)>> = Mutex::new(Vec::new());
const KNOWN_BODIES: usize = 64;
/// Célérité (m/s) et impédance (Pa·s/m) de l'air.
pub(crate) const AIR_SPEED: f32 = 343.0;
pub(crate) const AIR_IMPEDANCE: f32 = 413.0;
/// Côté sous lequel un objet est supposé plein (m).
const HOLLOW_SIDE: f32 = 0.2;
/// Écart entre les deux notes d'un récipient : moyenne de cinq paires mesurées sur un verre à
/// pied (*Acta Acustica*, 2026).
const UNROUND: f32 = 4e-3;
/// Plus grand morceau de sol ou de mur qui vibre d'un seul tenant (m).
const SPAN: f32 = 3.0;

/// Forme qui vibre.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Form {
    /// Plaque : dalle, planche, panneau (deux côtés et épaisseur, m).
    Plate {
        /// Grand côté.
        a: f32,
        /// Petit côté.
        b: f32,
        /// Épaisseur.
        t: f32,
    },
    /// Caisse creuse à six panneaux (trois côtés et épaisseur des parois, m).
    Crate {
        /// Côtés.
        size: Vec3,
        /// Épaisseur.
        t: f32,
    },
    /// Barre libre (longueur, épaisseur dans le sens de la flexion, m).
    Bar {
        /// Longueur.
        length: f32,
        /// Épaisseur.
        t: f32,
    },
    /// Boule pleine (rayon, m).
    Ball {
        /// Rayon.
        radius: f32,
    },
    /// Bloc plein (trois côtés, m).
    Block {
        /// Côtés.
        size: Vec3,
    },
    /// Tube ou bidon creux (rayon, longueur et épaisseur, m).
    Shell {
        /// Rayon.
        radius: f32,
        /// Longueur.
        length: f32,
        /// Épaisseur.
        t: f32,
    },
    /// Récipient ouvert : verre, tasse, bol, casserole (rayon, hauteur et épaisseur, m).
    Vessel {
        /// Rayon.
        radius: f32,
        /// Hauteur.
        height: f32,
        /// Épaisseur.
        t: f32,
    },
}

/// Ce qui tient l'objet au moment du choc.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Support {
    /// En l'air ou suspendu : rien ne freine sa vibration.
    #[default]
    Free,
    /// Lâché ou lancé : il retouche le sol en rebondissant, ce qui l'étouffe peu à peu.
    Dropped,
    /// Posé sur un autre objet.
    Resting,
    /// Tenu en main.
    Held,
}

impl Support {
    /// `true` pour un objet que rien ne tient.
    #[must_use]
    pub fn is_free(&self) -> bool {
        *self == Self::Free
    }
}

/// Résistance qu'oppose une main serrée à une vibration (N·s/m) : ordre de grandeur des mesures
/// d'impédance de la main au-dessus de 100 Hz.
const HAND: f32 = 60.0;
/// Extinction ajoutée par les fils d'un objet suspendu, ou l'air d'un objet qui tombe (1/s) :
/// ce qui reste des mesures sur la plaque d'aluminium de 2 mm une fois la chaleur et le son
/// rayonné retirés.
const HUNG: f32 = 0.3;

/// Forme de collision simplifiée.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outline {
    /// Boîte (trois côtés, m).
    Box(Vec3),
    /// Boule (rayon, m).
    Ball(f32),
    /// Cylindre ou capsule (rayon et longueur, m).
    Tube(f32, f32),
}

/// Côtés d'un objet qui sonne (m) : une feuille plus fine sonne comme une feuille d'un
/// millimètre, et rien ne dépasse un grand bâtiment.
const SIDES: [f32; 2] = [1e-3, 1000.0];

/// `v` entre deux bornes ; la plus basse si ce n'est pas un nombre.
pub(super) fn bounded(v: f32, [low, high]: [f32; 2]) -> f32 {
    if v.is_nan() { low } else { v.clamp(low, high) }
}

impl Outline {
    /// La même forme, aux côtés ramenés dans ce que le calcul sait faire sonner. Une taille
    /// nulle, négative ou illisible (échelle à zéro, réseau abîmé) ne l'arrête pas.
    #[must_use]
    fn sane(self) -> Self {
        let side = |v: f32| bounded(v.abs(), SIDES);
        match self {
            Self::Box(size) => Self::Box(Vec3::from_array(size.to_array().map(side))),
            Self::Ball(r) => Self::Ball(side(r)),
            Self::Tube(r, l) => Self::Tube(side(r), side(l)),
        }
    }

    /// Volume enfermé (m³).
    #[must_use]
    pub fn volume(&self) -> f32 {
        match *self {
            Self::Box(size) => size.abs().element_product(),
            Self::Ball(r) => 4.0 / 3.0 * PI * r.powi(3),
            Self::Tube(r, l) => PI * r * r * l,
        }
    }
}

/// Un objet prêt à sonner.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SoundBody {
    /// Matière.
    pub substance: Substance,
    /// Forme qui vibre.
    pub form: Form,
    /// Masse (kg) ; infinie pour le décor.
    pub mass: f32,
    /// Ce qui le tient.
    pub support: Support,
    /// Part de la hauteur remplie d'eau (0 à 1), pour un récipient.
    pub fill: f32,
}

/// Un mode de vibration.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mode {
    /// Fréquence (Hz).
    pub hz: f32,
    /// Extinction de l'amplitude (1/s).
    pub decay: f32,
    /// Masse modale (kg).
    pub mass: f32,
    /// Pression à 1 m pour une vibration de 1 m/s (Pa).
    pub radiation: f32,
    /// Part du son qui part droit devant et derrière une plaque (0 : pareil partout).
    pub beam: f32,
    /// Nombre de modes voisins que celui-ci représente.
    pub count: f32,
}

impl Mode {
    /// Temps mis pour perdre 60 dB (s).
    #[must_use]
    pub fn t60(&self) -> f32 {
        1000.0_f32.ln() / self.decay
    }
}

fn sorted(size: Vec3) -> [f32; 3] {
    let mut s = size.abs().max(Vec3::splat(1e-3)).to_array();
    s.sort_by(|a, b| b.total_cmp(a));
    s
}

/// Fréquences d'une plaque appuyée sur ses bords : (π/2)·√(D/ρt)·((m/a)² + (n/b)²).
pub(crate) fn plate_hz(s: &Substance, [a, b]: [f32; 2], t: f32, m: u32, n: u32) -> f32 {
    let speed = (s.bending(t) / (s.density * t)).sqrt();
    let (m, n) = (m as f32 / a, n as f32 / b);
    PI / 2.0 * speed * (m * m + n * n)
}

/// Fréquences d'une barre libre : (β²/2πL²)·√(EI/ρA), β ≈ (k + ½)·π.
pub(crate) fn bar_hz(s: &Substance, length: f32, t: f32, k: u32) -> f32 {
    // Première racine de cos β·cosh β = 1 ; les suivantes tombent sur (k + ½)·π.
    let beta = if k == 1 {
        4.730_041
    } else {
        (k as f32 + 0.5) * PI
    };
    let speed = (s.young / s.density).sqrt() * t / 12.0_f32.sqrt();
    beta * beta / (2.0 * PI * length * length) * speed
}

/// Efficacité d'un cylindre qui ondule en `n` lobes pour faire du son, `x` étant son tour sur
/// la longueur d'onde : 2 / (π·x·|Hₙ'(x)|²). Tant que l'onde est plus longue qu'un lobe, le
/// creux aspire ce que la bosse voisine pousse, et presque rien ne sort.
pub(super) fn lobed(x: f32, n: u8) -> f32 {
    let x = f64::from(x).max(1e-3);
    let n = usize::from(n);
    // J par récurrence descendante, Y par récurrence montante : les deux sens stables.
    let top = n.max(x as usize) + 24;
    let mut j = vec![0.0_f64; top + 2];
    j[top] = 1e-30;
    for k in (1..=top).rev() {
        j[k - 1] = 2.0 * k as f64 / x * j[k] - j[k + 1];
        if j[k - 1].abs() > 1e200 {
            for v in &mut j[k - 1..] {
                *v *= 1e-200;
            }
        }
    }
    let sum = j[0] + 2.0 * j.iter().skip(2).step_by(2).sum::<f64>();
    for v in &mut j {
        *v /= sum;
    }
    const EULER: f64 = std::f64::consts::EULER_GAMMA;
    let turn = std::f64::consts::FRAC_2_PI;
    let tail: f64 = (1..=top / 2)
        .map(|k| (if k % 2 == 1 { 1.0 } else { -1.0 }) * j[2 * k] / k as f64)
        .sum();
    let mut y = [turn * (((x / 2.0).ln() + EULER) * j[0] + 2.0 * tail), 0.0];
    // Wronskien : J₁·Y₀ − J₀·Y₁ = 2 / (π·x).
    y[1] = if j[0].abs() > 1e-3 {
        (j[1] * y[0] - turn / x) / j[0]
    } else {
        // Zéro de J₀ : le développement lointain y est déjà juste à un millième près.
        (turn / x).sqrt() * (x - 0.75 * std::f64::consts::PI).sin()
    };
    for k in 1..n {
        y = [y[1], 2.0 * k as f64 / x * y[1] - y[0]];
    }
    let slope = |before: f64, here: f64| before - n as f64 / x * here;
    let size = slope(j[n - 1], j[n]).powi(2) + slope(y[0], y[1]).powi(2);
    (turn / (x * size)).min(1.0) as f32
}

/// Boule élastique libre (Lamb) : ω·R/c des premiers modes, c étant la vitesse de cisaillement.
const BALL_MODES: [f32; 6] = [2.640, 3.424, 3.916, 4.440, 4.865, 5.009];

impl SoundBody {
    /// Objet d'après sa forme de collision. `mass` est celle que voit la physique : un objet
    /// plus léger que sa matière pleine est creux, et l'épaisseur de ses parois s'en déduit.
    /// `wall` impose cette épaisseur (m).
    #[must_use]
    pub fn new(
        substance: Substance,
        outline: Outline,
        mass: Option<f32>,
        wall: Option<f32>,
    ) -> Self {
        let outline = outline.sane();
        let wall = wall.filter(|w| w.is_finite());
        let Some(mass) = mass.filter(|m| m.is_finite()) else {
            return Self::scenery(substance, outline);
        };
        let (size, area) = match outline {
            Outline::Box(size) => {
                let [a, b, c] = sorted(size);
                (size, 2.0 * (a * b + b * c + a * c))
            }
            Outline::Ball(r) => (Vec3::splat(2.0 * r), 4.0 * PI * r * r),
            Outline::Tube(r, l) => (Vec3::new(2.0 * r, l, 2.0 * r), 2.0 * PI * r * (l + r)),
        };
        let thinnest = size.min_element();
        let full = substance.density * outline.volume();
        let rigid = substance.young > 5e8 && substance.grain <= 0.0;
        // Léger pour sa taille : creux. Massif mais grand : creux aussi, comme les vrais
        // meubles, sauf la pierre et le béton.
        let hollow = wall.is_some()
            || (rigid && mass < 0.8 * full)
            || (rigid && thinnest >= HOLLOW_SIDE && substance.wall < 0.05);
        let wall = wall.unwrap_or(if mass < 0.8 * full {
            mass / (substance.density * area)
        } else {
            substance.wall
        });
        let t = wall.clamp(5e-4, thinnest / 2.0);
        let form = match outline {
            Outline::Box(size) if hollow => Form::Crate { size, t },
            Outline::Box(size) => {
                let [a, b, c] = sorted(size);
                if b < a / 4.0 {
                    Form::Bar { length: a, t: c }
                } else if c < b / 4.0 {
                    Form::Plate { a, b, t: c }
                } else {
                    Form::Block { size }
                }
            }
            Outline::Ball(radius) if hollow => Form::Shell {
                radius,
                length: 2.0 * radius,
                t,
            },
            Outline::Ball(radius) => Form::Ball { radius },
            // Verre ou céramique, large pour sa hauteur : un verre, une tasse, un bol.
            Outline::Tube(radius, height)
                if hollow && height < 4.5 * radius && (substance.wall - 0.0055).abs() < 6e-4 =>
            {
                Form::Vessel { radius, height, t }
            }
            Outline::Tube(radius, length) if hollow => Form::Shell { radius, length, t },
            Outline::Tube(radius, length) if length > 6.0 * radius => Form::Bar {
                length,
                // Section ronde : même rayon de giration qu'une section carrée de ce côté.
                t: radius * 3.0_f32.sqrt(),
            },
            Outline::Tube(radius, length) => Form::Block {
                size: Vec3::new(2.0 * radius, length, 2.0 * radius),
            },
        };
        Self {
            substance,
            form,
            mass: mass.max(1e-4),
            support: Support::Free,
            fill: 0.0,
        }
    }

    /// Le même objet, tenu ou posé autrement.
    #[must_use]
    pub fn supported(self, support: Support) -> Self {
        Self { support, ..self }
    }

    /// Le même objet, plein d'eau jusqu'à cette part de sa hauteur.
    #[must_use]
    pub fn filled(self, fill: f32) -> Self {
        let fill = bounded(fill, [0.0, 1.0]);
        Self { fill, ..self }
    }

    /// Rayon de la boule d'air que l'objet pousse en changeant de vitesse d'un bloc (m).
    pub(crate) fn girth(&self) -> f32 {
        let volume = match self.form {
            Form::Plate { a, b, t } => a * b * t,
            Form::Bar { length, t } => length * t * t,
            Form::Block { size } | Form::Crate { size, .. } => size.abs().element_product(),
            Form::Ball { radius } => return radius,
            Form::Shell { radius, length, .. }
            | Form::Vessel {
                radius,
                height: length,
                ..
            } => PI * radius * radius * length,
        };
        (volume * 3.0 / (4.0 * PI)).cbrt()
    }

    /// Sol, mur, plateforme : seule vibre la plaque sous le choc.
    fn scenery(substance: Substance, outline: Outline) -> Self {
        let size = match outline {
            Outline::Box(size) => size,
            Outline::Ball(r) => Vec3::splat(2.0 * r),
            Outline::Tube(r, l) => Vec3::new(2.0 * r, l, 2.0 * r),
        };
        let [a, b, c] = sorted(size);
        // Un sol de métal ou de bois est une tôle ou un plancher sur des poutres, quelle que
        // soit l'épaisseur de sa boîte de collision.
        let floor = match substance.wall {
            w if w < 0.01 => 0.01,
            w if w < 0.05 => 0.025,
            _ => 0.2,
        };
        Self {
            substance,
            form: Form::Plate {
                a: a.min(SPAN),
                b: b.min(SPAN * 0.83),
                t: c.min(floor),
            },
            mass: f32::INFINITY,
            support: Support::Free,
            fill: 0.0,
        }
    }

    /// Masse que le choc met en mouvement avant que l'onde ait fait le tour de l'objet (kg).
    #[must_use]
    pub fn struck_mass(&self) -> f32 {
        let s = &self.substance;
        let local = match self.form {
            Form::Plate { a, b, t } => s.density * a * b * t / 4.0,
            Form::Crate { size, t } => {
                let [a, b, _] = sorted(size);
                s.density * a * b * t / 4.0
            }
            Form::Shell { radius, length, t }
            | Form::Vessel {
                radius,
                height: length,
                t,
            } => s.density * 2.0 * PI * radius * length * t / 4.0,
            _ => self.mass,
        };
        local.min(self.mass)
    }

    /// Rayon du bout qui touche (m) : celui d'une boule, sinon une arête émoussée.
    #[must_use]
    pub fn tip_radius(&self) -> f32 {
        match self.form {
            Form::Ball { radius } | Form::Shell { radius, .. } => radius,
            Form::Plate { .. } if self.mass.is_infinite() => f32::INFINITY,
            Form::Plate { t, .. } | Form::Bar { t, .. } | Form::Vessel { t, .. } => {
                (t / 4.0).min(0.01)
            }
            Form::Crate { .. } => 0.01,
            Form::Block { size } => (size.abs().min_element() / 8.0).min(0.01),
        }
    }

    /// Modes audibles, du plus grave au plus aigu.
    #[must_use]
    pub fn modes(&self) -> Arc<[Mode]> {
        // Verrou perdu par un fil arrêté : on recalcule, le résultat est le même.
        let Ok(mut known) = KNOWN.lock() else {
            return self.vibrations().into();
        };
        if let Some(place) = known.iter().position(|(body, _)| body == self) {
            known[..=place].rotate_right(1);
            return known[0].1.clone();
        }
        let modes: Arc<[Mode]> = self.vibrations().into();
        known.truncate(KNOWN_BODIES - 1);
        known.insert(0, (*self, modes.clone()));
        modes
    }

    fn vibrations(&self) -> Vec<Mode> {
        thin_out(self.all_modes())
    }

    /// Tous les modes, avant de réunir ceux que l'oreille ne sépare pas.
    #[must_use]
    pub(crate) fn all_modes(&self) -> Vec<Mode> {
        if self.substance.grain > 0.0 {
            return Vec::new();
        }
        let mut modes = Vec::new();
        match self.form {
            Form::Plate { a, b, t } if self.mass.is_finite() => {
                self.free_plate_modes(&mut modes, [a, b], t);
            }
            Form::Plate { a, b, t } => self.plate_modes(&mut modes, a, b, t, 1.0),
            Form::Crate { size, t } => {
                let [a, b, c] = sorted(size);
                // Le panneau frappé, puis ses voisins, ébranlés par les arêtes.
                self.plate_modes(&mut modes, a, b, t, 1.0);
                self.plate_modes(&mut modes, a, c, t, 0.4);
                self.plate_modes(&mut modes, b, c, t, 0.4);
            }
            Form::Bar { length, t } => {
                let area = 4.0 * length * t;
                for k in 1..64 {
                    let hz = bar_hz(&self.substance, length, t, k);
                    if hz > HIGHEST {
                        break;
                    }
                    // Une barre fine brasse mal l'air : il la contourne.
                    let around = (2.0 * PI * hz / AIR_SPEED * t).powi(3);
                    let sigma = around / (1.0 + around);
                    let mode = self.mode(hz, self.mass / 4.0, area, sigma, 1.0);
                    modes.push(self.heated(mode, t, 1.0));
                }
            }
            Form::Ball { radius } => {
                let s = &self.substance;
                let shear = (s.young / (2.0 * (1.0 + s.poisson) * s.density)).sqrt();
                for x in BALL_MODES {
                    let hz = x * shear / (2.0 * PI * radius);
                    modes.push(self.solid_mode(hz, 4.0 * PI * radius * radius));
                }
            }
            Form::Block { size } => {
                let [a, b, c] = sorted(size);
                let speed = (self.substance.young / self.substance.density).sqrt() / 2.0;
                let area = 2.0 * (a * b + b * c + a * c);
                for i in 0..6_u8 {
                    for j in 0..6_u8 {
                        for k in 0..6_u8 {
                            if i + j + k > 0 {
                                let n =
                                    Vec3::new(f32::from(i) / a, f32::from(j) / b, f32::from(k) / c);
                                modes.push(self.solid_mode(speed * n.length(), area));
                            }
                        }
                    }
                }
            }
            Form::Shell { radius, length, t } => self.shell_modes(&mut modes, radius, length, t),
            Form::Vessel { radius, height, t } => {
                self.vessel_modes(&mut modes, radius, height, t);
            }
        }
        modes.retain(|m| (LOWEST..=HIGHEST).contains(&m.hz));
        modes.sort_by(|a, b| a.hz.total_cmp(&b.hz));
        modes
    }

    fn solid_mode(&self, hz: f32, area: f32) -> Mode {
        let ka = 2.0 * PI * hz / AIR_SPEED * (area / (4.0 * PI)).sqrt();
        self.mode(hz, self.mass / 2.0, area, ka * ka / (1.0 + ka * ka), 1.0)
    }

    /// Ajoute la chaleur perdue par une paroi de `t` mètres qui fléchit.
    fn heated(&self, mode: Mode, t: f32, squeeze: f32) -> Mode {
        Mode {
            decay: mode.decay + PI * mode.hz * self.substance.heating(t, mode.hz) * squeeze,
            ..mode
        }
    }

    /// Plaque que rien ne tient par les bords.
    fn free_plate_modes(&self, modes: &mut Vec<Mode>, [a, b]: [f32; 2], t: f32) {
        let s = &self.substance;
        let area = a * b;
        let mass = s.density * area * t / 4.0;
        let critical = AIR_SPEED * AIR_SPEED / (2.0 * PI) * (s.density * t / s.bending(t)).sqrt();
        let edges = 2.0 * (a + b) * (AIR_SPEED / critical) / (PI * PI * area);
        let size = (area / (4.0 * PI)).sqrt();
        for note in free_plate(s, [a, b], t, HIGHEST) {
            let sigma = if note.hz >= critical {
                1.0
            } else {
                (edges * (note.hz / critical).sqrt()).min(1.0)
            };
            let ka = 2.0 * PI * note.hz / AIR_SPEED * size;
            // Sans cadre autour, l'air passe d'une face à l'autre : au carré.
            let sigma = sigma * (ka * ka / (1.0 + ka * ka)).powi(2);
            let mode = Mode {
                // Dans le plan de la plaque, le son des deux faces s'annule.
                beam: 1.0 / (1.0 + ka * ka),
                ..self.mode(note.hz, mass, area, sigma, 1.0)
            };
            modes.push(self.heated(mode, t, note.squeeze));
        }
    }

    /// Verre, tasse ou bol : le bord ondule en 2, 3, 4… lobes, le fond ne bouge pas (French,
    /// *Am. J. Phys.* 51, 1983). Aucun n'est parfaitement rond : chaque note est double, et
    /// les deux battent entre elles.
    fn vessel_modes(&self, modes: &mut Vec<Mode>, radius: f32, height: f32, t: f32) {
        let s = &self.substance;
        let area = 2.0 * PI * radius * height;
        let wall = s.density * area * t;
        let speed = (s.young / (12.0 * s.density * (1.0 - s.poisson * s.poisson))).sqrt() * t
            / (radius * radius);
        let water = 1000.0 * radius / (s.density * t) * self.fill.powi(4);
        for n in 2..40_u8 {
            let lobes = f32::from(n);
            let n2 = lobes * lobes;
            let ring = lobes * (n2 - 1.0) / (n2 + 1.0).sqrt();
            // Le fond raidit surtout les ondulations larges.
            let foot = 1.0 + 4.0 / 3.0 * (radius / height).powi(4) * (4.0 / n2).powi(2);
            // L'eau suit la paroi sur une épaisseur d'autant plus fine qu'il y a de lobes.
            let load = 1.0 + 0.5 * water / lobes;
            let hz = speed / (2.0 * PI) * ring * (foot / load).sqrt();
            if hz > HIGHEST {
                break;
            }
            let sigma = lobed(2.0 * PI * hz / AIR_SPEED * radius, n);
            // Amplitude en (hauteur)² : un cinquième de la paroi, sur la moitié du tour.
            let mass = wall * load / 10.0 * (1.0 + 1.0 / n2);
            for side in [-0.5, 0.5] {
                let own = hz * (1.0 + side * UNROUND);
                let mode = self.mode(own, mass, area / 5.0, sigma, 0.5_f32.sqrt());
                modes.push(self.heated(mode, t, 1.0));
            }
        }
    }

    fn plate_modes(&self, modes: &mut Vec<Mode>, a: f32, b: f32, t: f32, share: f32) {
        let s = &self.substance;
        let area = a * b;
        let mass = s.density * area * t / 4.0;
        // Fréquence critique : au-dessus, la plaque rayonne à plein (Maidanik).
        let critical = AIR_SPEED * AIR_SPEED / (2.0 * PI) * (s.density * t / s.bending(t)).sqrt();
        let edges = 2.0 * (a + b) * (AIR_SPEED / critical) / (PI * PI * area);
        let size = (area / (4.0 * PI)).sqrt();
        for m in 1..400 {
            if plate_hz(s, [a, b], t, m, 1) > HIGHEST {
                break;
            }
            for n in 1..400 {
                let hz = plate_hz(s, [a, b], t, m, n);
                if hz > HIGHEST {
                    break;
                }
                let sigma = if hz >= critical {
                    1.0
                } else {
                    (edges * (hz / critical).sqrt()).min(1.0)
                };
                let ka = 2.0 * PI * hz / AIR_SPEED * size;
                let sigma = sigma * ka * ka / (1.0 + ka * ka);
                modes.push(self.mode(hz, mass, area, sigma, share));
            }
        }
    }

    /// Cylindre mince (Donnell) : l'arrondi raidit les modes à peu de lobes.
    fn shell_modes(&self, modes: &mut Vec<Mode>, radius: f32, length: f32, t: f32) {
        let s = &self.substance;
        let nu2 = 1.0 - s.poisson * s.poisson;
        let speed = (s.young / (s.density * nu2)).sqrt();
        let area = 2.0 * PI * radius * length;
        let mass = s.density * area * t / 4.0;
        let k = t * t / (12.0 * radius * radius);
        let size = (area / (4.0 * PI)).sqrt();
        for m in 1..40 {
            let axial = (m as f32 * PI * radius / length).powi(2);
            for n in 2..60_u8 {
                let around = axial + f32::from(n).powi(2);
                let omega2 = nu2 * axial * axial / (around * around) + k * around * around;
                let hz = speed / (2.0 * PI * radius) * omega2.sqrt();
                if hz <= HIGHEST {
                    let ka = 2.0 * PI * hz / AIR_SPEED * size;
                    let sigma =
                        lobed(2.0 * PI * hz / AIR_SPEED * radius, n) * ka * ka / (1.0 + ka * ka);
                    modes.push(self.mode(hz, mass, area, sigma, 1.0));
                }
            }
        }
    }

    /// Mode de masse modale `mass`, qui rayonne par `area` avec l'efficacité `sigma`.
    fn mode(&self, hz: f32, mass: f32, area: f32, sigma: f32, share: f32) -> Mode {
        let s = &self.substance;
        // La matière, l'air mis en mouvement, puis l'appui au sol et les joints.
        let loss = match self.form {
            // Vaisselle : un verre plus pur qu'une vitre.
            Form::Vessel { .. } => s.loss.min(TABLEWARE_LOSS),
            _ => s.loss,
        };
        let inside = PI * hz * loss;
        let air = AIR_IMPEDANCE * area * sigma / (8.0 * mass);
        let hollow = matches!(self.form, Form::Crate { .. });
        let joints = s.jointed && (hollow || self.mass.is_infinite());
        let rest = match (joints, self.mass.is_infinite()) {
            (true, _) => 10.0 + PI * hz * 0.01,
            (false, true) => 8.0 + PI * hz * 0.003,
            (false, false) if hollow => 4.0,
            (false, false) => HUNG,
        };
        let held = match self.support {
            Support::Free => 0.0,
            Support::Dropped => 2.5,
            // Les points d'appui claquent et glissent un peu à chaque aller-retour.
            Support::Resting => 6.0 + PI * hz * 0.003,
            // La main prend sa part de la vitesse au carré, un quart en moyenne.
            Support::Held => HAND / (8.0 * mass),
        };
        Mode {
            hz,
            decay: inside + air + rest + held,
            mass,
            // W = Z·S·σ·⟨v²⟩, avec ⟨v²⟩ = v²/8 sur une plaque ; p² = W·Z / 4π à 1 m.
            radiation: share * AIR_IMPEDANCE * (area * sigma / (16.0 * PI)).sqrt(),
            count: share * share,
            beam: 0.0,
        }
    }
}

/// Garde [`PER_BAND`] modes par tiers d'octave, répartis, avec l'énergie de tous.
fn thin_out(modes: Vec<Mode>) -> Vec<Mode> {
    let band = |m: &Mode| (3.0 * (m.hz / LOWEST).log2()).floor() as i32;
    let mut kept = Vec::new();
    for group in modes.chunk_by(|a, b| band(a) == band(b)) {
        let count = group.len().min(PER_BAND);
        let each = group.len() as f32 / count as f32;
        for i in 0..count {
            let mode = group[(2 * i + 1) * group.len() / (2 * count)];
            kept.push(Mode {
                radiation: mode.radiation * each.sqrt(),
                count: mode.count * each,
                ..mode
            });
        }
    }
    kept
}

/// Ce que donnait le calcul d'avant la phase 195, bords tenus, sur une plaque libre : le point
/// de comparaison des essais.
#[cfg(test)]
pub(crate) fn supported_plate_modes(body: &SoundBody) -> Vec<Mode> {
    let mut modes = Vec::new();
    if let Form::Plate { a, b, t } = body.form {
        body.plate_modes(&mut modes, a, b, t, 1.0);
    }
    modes.retain(|m| (LOWEST..=HIGHEST).contains(&m.hz));
    modes.sort_by(|a, b| a.hz.total_cmp(&b.hz));
    modes
}

/// Empreinte d'un objet : deux objets de même empreinte sonnent pareil.
impl Hash for SoundBody {
    fn hash<H: Hasher>(&self, state: &mut H) {
        let s = &self.substance;
        (self.support, (self.fill * 16.0).round() as i32).hash(state);
        let mut put = |x: f32| ((x.abs().max(1e-9).log2() * 16.0).round() as i32).hash(state);
        for x in [s.density, s.young, s.loss, s.grain, self.mass] {
            put(x);
        }
        let numbers = match self.form {
            Form::Plate { a, b, t } => [1.0, a, b, t],
            Form::Crate { size, t } => {
                let [a, b, c] = sorted(size);
                put(t);
                [2.0, a, b, c]
            }
            Form::Bar { length, t } => [3.0, length, t, 1.0],
            Form::Ball { radius } => [4.0, radius, 1.0, 1.0],
            Form::Block { size } => {
                let [a, b, c] = sorted(size);
                [5.0, a, b, c]
            }
            Form::Shell { radius, length, t } => [6.0, radius, length, t],
            Form::Vessel { radius, height, t } => [7.0, radius, height, t],
        };
        for x in numbers {
            put(x);
        }
    }
}
