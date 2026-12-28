//! Comportement d'une couche mince de matière qu'on étire ou qu'on écrase, avec sa mémoire :
//! une fissure ouverte ne se referme pas toute seule, un métal plié garde son pli.
//!
//! - Matière qui se fissure (béton, brique, pierre, bois tiré) : modèle de la fissure
//!   cohésive (Hillerborg, 1976). La fissure transmet encore un effort qui baisse quand elle
//!   s'ouvre, selon la loi à deux pentes de Petersson (1981), et l'aire sous cette loi est
//!   l'énergie de rupture mesurée.
//! - Métal : palier, écrouissage puis striction. Courbe de Yun et Gardner (2017) pour les
//!   aciers laminés, puis droite tangente au point de Considère.
//! - Verre trempé : contrainte de trempe parabolique, qui s'ajoute à celle de la charge.

use serde::Serialize;

/// Loi à deux pentes de Petersson : ouverture (en `GF/ft`) et part de la traction au coude,
/// puis ouverture où plus rien ne passe.
const KNEE: (f64, f64) = (0.8, 1.0 / 3.0);
const OPEN: f64 = 3.6;

/// Comportement d'une matière le long d'un axe (Pa, J/m²).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum Behaviour {
    /// Se fissure en traction, s'écrase en compression.
    Cracking {
        /// Module d'Young.
        young: f64,
        /// Traction qui ouvre la fissure.
        tension: f64,
        /// Énergie pour ouvrir 1 m² de fissure.
        energy: f64,
        /// Compression maximale.
        compression: f64,
        /// Le bois écrasé garde presque toute sa force ; le béton la perd.
        packs: Option<f64>,
    },
    /// Plie, durcit puis se déchire.
    Ductile(Ductile),
}

/// Courbe d'un métal, en contrainte et allongement vrais.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Ductile {
    /// Module d'Young.
    pub young: f64,
    /// Limite élastique.
    pub yields: f64,
    /// Contrainte maximale de l'essai de traction (force sur section de départ).
    pub breaks: f64,
    /// Allongement (de l'essai) où la striction commence.
    pub uniform: f64,
    /// Allongement vrai où la matière se déchire, au plus mince.
    pub tears: f64,
    /// Courbe : déformation plastique vraie, contrainte vraie.
    #[serde(skip)]
    curve: Vec<(f64, f64)>,
}

impl Ductile {
    /// Courbe d'un métal d'après sa limite élastique et sa résistance.
    ///
    /// Yun et Gardner, « Stress-strain curves for hot-rolled steels », J. Constr. Steel Res. 133
    /// (2017), équations 11 à 15. `tears` : allongement vrai à la rupture, `ln(1/(1 − Z))`.
    #[must_use]
    pub fn new(young: f64, yields: f64, breaks: f64, tears: f64) -> Self {
        let breaks = breaks.max(1.001 * yields);
        let ratio = yields / breaks;
        let uniform = (0.6 * (1.0 - ratio)).max(0.06);
        let plateau = (0.1 * ratio - 0.055).clamp(0.015, 0.03).min(0.5 * uniform);
        let mut curve = vec![(0.0, yields)];
        let mut point = |strain: f64, stress: f64| {
            let real = stress * (1.0 + strain);
            curve.push((((1.0 + strain).ln() - real / young).max(0.0), real));
        };
        point(plateau, yields);
        const STEPS: u32 = 24;
        for i in 1..=STEPS {
            // Plus de points au départ, où la courbe tourne.
            let t = f64::from(i) / f64::from(STEPS);
            let t = t * t;
            let rise = 0.4 * t + 2.0 * t / (1.0 + 400.0 * t.powi(5)).powf(0.2);
            point(
                plateau + t * (uniform - plateau),
                yields + (breaks - yields) * rise.min(1.0),
            );
        }
        Self {
            young,
            yields,
            breaks,
            uniform,
            tears: tears.max(uniform.ln_1p()),
            curve,
        }
    }

    /// Contrainte vraie après une déformation plastique `p`, et sa pente.
    #[must_use]
    pub fn hardened(&self, p: f64) -> (f64, f64) {
        for w in self.curve.windows(2) {
            if p <= w[1].0 {
                let slope = (w[1].1 - w[0].1) / (w[1].0 - w[0].0).max(1e-12);
                return (w[0].1 + slope * (p - w[0].0), slope);
            }
        }
        // Considère : la striction part quand la pente égale la contrainte. Au-delà, droite.
        let (from, stress) = self.curve[self.curve.len() - 1];
        (stress * (1.0 + p - from), stress)
    }

    /// Contrainte sous une déformation totale `strain`, et la mémoire du métal après.
    #[must_use]
    pub fn stress(&self, strain: f64, before: &Memory) -> (f64, Memory) {
        let trial = self.young * (strain - before.set);
        if before.torn {
            // Une déchirure se referme et porte encore en compression.
            return (trial.min(0.0), *before);
        }
        let limit = self.hardened(before.worked).0;
        if trial.abs() <= limit {
            return (trial, *before);
        }
        let mut flow = 0.0;
        for _ in 0..30 {
            let (at, slope) = self.hardened(before.worked + flow);
            let gap = trial.abs() - self.young * flow - at;
            if gap.abs() < 1e-6 * limit {
                break;
            }
            flow = (flow + gap / (self.young + slope)).max(0.0);
        }
        let worked = before.worked + flow;
        let memory = Memory {
            set: before.set + flow * trial.signum(),
            worked,
            torn: trial > 0.0 && worked >= self.tears,
            ..*before
        };
        if memory.torn {
            return (0.0, memory);
        }
        (self.hardened(worked).0 * trial.signum(), memory)
    }
}

/// Mémoire d'une couche.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize)]
pub struct Memory {
    /// Plus grande ouverture de fissure (m).
    pub opened: f64,
    /// Déformation qui reste (signée).
    pub set: f64,
    /// Déformation plastique cumulée.
    pub worked: f64,
    /// Plus grand écrasement (positif).
    pub crushed: f64,
    /// Plus rien ne passe en traction.
    pub torn: bool,
}

impl Behaviour {
    /// Module d'Young.
    #[must_use]
    pub fn young(&self) -> f64 {
        match self {
            Self::Cracking { young, .. } => *young,
            Self::Ductile(d) => d.young,
        }
    }

    /// La déformation se concentre en une fissure (sinon, elle s'étale).
    #[must_use]
    pub fn localises(&self) -> bool {
        matches!(self, Self::Cracking { packs: None, .. })
    }

    /// Ouverture (m) où une fissure ne transmet plus rien.
    #[must_use]
    pub fn open(&self) -> f64 {
        match self {
            Self::Cracking {
                tension, energy, ..
            } => OPEN * energy / tension.max(1.0),
            Self::Ductile(_) => f64::MAX,
        }
    }

    /// Contrainte (Pa) d'une couche de longueur `length` (m) déformée de `strain`, et sa
    /// mémoire après.
    #[must_use]
    pub fn stress(&self, strain: f64, length: f64, before: &Memory) -> (f64, Memory) {
        match self {
            Self::Cracking {
                young,
                tension,
                energy,
                compression,
                packs,
            } => {
                let elastic = strain - before.set;
                if elastic >= 0.0 {
                    cracked(elastic, length, (*young, *tension, *energy), before)
                } else {
                    crushed(strain, (*young, *compression, *packs), before)
                }
            }
            Self::Ductile(d) => d.stress(strain, before),
        }
    }
}

/// Effort encore transmis par une fissure ouverte de `w`.
#[must_use]
pub fn bridging(w: f64, tension: f64, energy: f64) -> f64 {
    let unit = energy / tension;
    let (knee, share) = (KNEE.0 * unit, KNEE.1 * tension);
    if w <= 0.0 {
        tension
    } else if w < knee {
        tension + (share - tension) * w / knee
    } else if w < OPEN * unit {
        share * (OPEN * unit - w) / (OPEN * unit - knee)
    } else {
        0.0
    }
}

/// Pente de [`bridging`].
pub(super) fn bridging_slope(w: f64, tension: f64, energy: f64) -> f64 {
    let unit = energy / tension;
    let (knee, share) = (KNEE.0 * unit, KNEE.1 * tension);
    if w <= 0.0 || w >= OPEN * unit {
        0.0
    } else if w < knee {
        (share - tension) / knee
    } else {
        -share / (OPEN * unit - knee)
    }
}

fn cracked(
    strain: f64,
    length: f64,
    (young, tension, energy): (f64, f64, f64),
    before: &Memory,
) -> (f64, Memory) {
    if before.torn {
        return (0.0, *before);
    }
    let opened = before.opened;
    if opened <= 0.0 && young * strain <= tension {
        return (young * strain, *before);
    }
    // Fissure qui se referme : elle suit la droite qui ramène à zéro.
    if opened > 0.0 {
        let slope = bridging(opened, tension, energy) / opened;
        let w = young * strain / (slope + young / length);
        if w <= opened {
            return (slope * w, *before);
        }
    }
    // Fissure qui s'ouvre : σ = E(ε − w/l) et σ = f(w), un côté de la loi à la fois.
    let unit = energy / tension;
    let corners = [
        (0.0, tension),
        (KNEE.0 * unit, KNEE.1 * tension),
        (OPEN * unit, 0.0),
    ];
    for pair in corners.windows(2) {
        let ((a, fa), (b, fb)) = (pair[0], pair[1]);
        let slope = (fb - fa) / (b - a);
        let stiff = young / length;
        if stiff + slope <= 0.0 {
            continue;
        }
        let w = (young * strain - fa + slope * a) / (stiff + slope);
        if w >= a.max(opened) && w <= b {
            return (
                fa + slope * (w - a),
                Memory {
                    opened: w,
                    ..*before
                },
            );
        }
    }
    (
        0.0,
        Memory {
            opened: (strain * length).max(OPEN * unit),
            torn: true,
            ..*before
        },
    )
}

fn crushed(
    strain: f64,
    (young, compression, packs): (f64, f64, Option<f64>),
    before: &Memory,
) -> (f64, Memory) {
    let push = -strain;
    // Courbe d'un premier écrasement.
    let envelope = |e: f64| {
        let first = compression / young;
        if let Some(drop) = packs {
            // Bois : droite, puis les fibres flambent et la force retombe un peu.
            let rest = ((e - first) / (2.0 * first)).clamp(0.0, 1.0);
            (young * e).min(compression * (1.0 - drop * rest))
        } else {
            // Béton : parabole de Hognestad, puis descente.
            let peak = 2.0 * first;
            if e <= peak {
                let t = e / peak;
                compression * (2.0 * t - t * t)
            } else {
                compression * (1.0 - 0.8 * (e - peak) / (1.5 * peak)).max(0.2)
            }
        }
    };
    if push >= before.crushed {
        let stress = envelope(push);
        let memory = Memory {
            crushed: push,
            // Ce qui reste une fois déchargé.
            set: -(push - stress / young).max(0.0),
            ..*before
        };
        (-stress, memory)
    } else {
        ((young * (strain - before.set)).min(0.0), *before)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONCRETE: Behaviour = Behaviour::Cracking {
        young: 30e9,
        tension: 3e6,
        energy: 100.0,
        compression: 40e6,
        packs: None,
    };

    #[test]
    fn opening_a_crack_costs_the_measured_energy() {
        let mut memory = Memory::default();
        let (mut work, mut last, length) = (0.0, 0.0, 0.05);
        let step = 1e-6;
        for i in 1..5000 {
            let (stress, next) = CONCRETE.stress(f64::from(i) * step, length, &memory);
            work += 0.5 * (stress + last) * step * length;
            (last, memory) = (stress, next);
        }
        assert!(memory.torn);
        assert!((work / 100.0 - 1.0).abs() < 0.01, "{work} J/m²");
    }

    #[test]
    fn a_crack_stops_when_the_load_goes_away() {
        let mut memory = Memory::default();
        for i in 1..=60 {
            memory = CONCRETE.stress(f64::from(i) * 5e-6, 0.05, &memory).1;
        }
        let opened = memory.opened;
        assert!(opened > 0.0 && !memory.torn);
        for i in (0..60).rev() {
            memory = CONCRETE.stress(f64::from(i) * 5e-6, 0.05, &memory).1;
        }
        assert!((memory.opened - opened).abs() < 1e-15);
    }

    #[test]
    fn a_metal_keeps_its_bend() {
        let steel = Behaviour::Ductile(Ductile::new(210e9, 235e6, 360e6, 1.0));
        let (stress, memory) = steel.stress(0.01, 1.0, &Memory::default());
        assert!((stress / 235e6 - 1.0).abs() < 0.02, "{stress}");
        let rest = memory.set;
        assert!((rest - (0.01 - stress / 210e9)).abs() < 1e-6);
        assert!(steel.stress(rest, 1.0, &memory).0.abs() < 1e3);
    }
}
