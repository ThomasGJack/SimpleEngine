//! Section d'une poutre, découpée en couches : pour un angle donné entre ses deux faces, le
//! moment qu'elle porte et la hauteur de sa fissure.

use serde::Serialize;

use super::fibre::{Behaviour, Ductile, Memory};

/// Couches d'une section. Le pic change de moins de 1 % au-delà.
pub const LAYERS: usize = 48;

/// Barre d'acier noyée dans la section.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Bar {
    /// Hauteur au-dessus du milieu (m) ; négative : côté tendu.
    pub at: f64,
    /// Aire (m²).
    pub area: f64,
    /// Acier.
    pub steel: Ductile,
    /// Longueur (m) sur laquelle elle s'étire de part et d'autre d'une fissure.
    pub bond: f64,
}

/// Section rectangulaire au milieu de l'éprouvette, côté tendu en bas.
#[derive(Debug, Clone, PartialEq)]
pub struct Section {
    behaviour: Behaviour,
    /// Largeur et hauteur (m), entaille retirée.
    pub width: f64,
    /// Hauteur (m).
    pub height: f64,
    /// Longueur (m) de la zone qui se fissure.
    pub zone: f64,
    /// Contrainte de trempe de chaque couche (Pa).
    residual: Vec<f64>,
    /// Compression de surface d'un verre trempé (Pa).
    temper: f64,
    /// Verre trempé éclaté : plus rien ne tient.
    burst: bool,
    memory: Vec<Memory>,
    bars: Vec<(Bar, Memory)>,
    /// Déformation du milieu au dernier calcul.
    middle: f64,
}

/// État d'une section pour un angle donné.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize)]
pub struct Held {
    /// Moment (N·m).
    pub moment: f64,
    /// Part de la hauteur fissurée, depuis le bas.
    pub crack: f64,
    /// Ouverture de la fissure au bord tendu (m).
    pub opening: f64,
}

impl Section {
    /// Section neuve. `temper` : compression de surface du verre trempé (Pa).
    #[must_use]
    pub fn new(
        behaviour: Behaviour,
        (width, height): (f64, f64),
        zone: f64,
        temper: f64,
        bars: Vec<Bar>,
    ) -> Self {
        let place = |i: usize| (i as f64 + 0.5) / LAYERS as f64 - 0.5;
        // Trempe : −σ à la surface, +σ/2 au milieu, somme nulle.
        let mut residual: Vec<f64> = (0..LAYERS)
            .map(|i| 0.5 * temper * (1.0 - 12.0 * place(i) * place(i)))
            .collect();
        let mean = residual.iter().sum::<f64>() / LAYERS as f64;
        residual.iter_mut().for_each(|s| *s -= mean);
        Self {
            behaviour,
            width,
            height,
            zone,
            residual,
            temper,
            burst: false,
            memory: vec![Memory::default(); LAYERS],
            bars: bars.into_iter().map(|b| (b, Memory::default())).collect(),
            middle: 0.0,
        }
    }

    /// Hauteur du milieu de la couche `i`.
    fn place(&self, i: usize) -> f64 {
        ((i as f64 + 0.5) / LAYERS as f64 - 0.5) * self.height
    }

    /// Moment d'inertie (m⁴).
    #[must_use]
    pub fn inertia(&self) -> f64 {
        self.width * self.height.powi(3) / 12.0
    }

    /// Effort normal et moment pour une courbure et une déformation du milieu.
    fn sum(&self, curve: f64, middle: f64) -> (f64, f64) {
        let young = self.behaviour.young();
        if self.temper > 0.0 {
            // Verre trempé : élastique jusqu'à ce que sa surface cède. Son cœur, tendu en
            // permanence, n'a pas les rayures d'où partent les fissures.
            let hold = if self.burst { 0.0 } else { young };
            return (
                hold * middle * self.width * self.height,
                hold * curve * self.inertia(),
            );
        }
        let area = self.width * self.height / LAYERS as f64;
        let (mut push, mut moment) = (0.0, 0.0);
        for (i, memory) in self.memory.iter().enumerate() {
            let y = self.place(i);
            let strain = middle - curve * y + self.residual[i] / young;
            let force = self.behaviour.stress(strain, self.zone, memory).0 * area;
            push += force;
            moment -= force * y;
        }
        for (bar, memory) in &self.bars {
            let strain = (middle - curve * bar.at) * self.zone / bar.bond.max(self.zone);
            // La barre s'amincit en s'étirant : son volume ne change pas.
            let force = bar.steel.stress(strain, memory).0 * bar.area * (-strain).exp();
            push += force;
            moment -= force * bar.at;
        }
        (push, moment)
    }

    /// Plie la section jusqu'à l'angle `turn` (rad) entre ses faces.
    pub fn bend(&mut self, turn: f64) -> Held {
        let curve = turn / self.zone;
        // Équilibre : la somme des efforts est nulle.
        let mut reach = (curve.abs() * self.height * 0.02).max(1e-9);
        let (mut lo, mut hi) = (self.middle - reach, self.middle + reach);
        for _ in 0..40 {
            if self.sum(curve, lo).0 <= 0.0 {
                break;
            }
            lo -= reach;
            reach *= 2.0;
        }
        for _ in 0..40 {
            if self.sum(curve, hi).0 >= 0.0 {
                break;
            }
            hi += reach;
            reach *= 2.0;
        }
        for _ in 0..34 {
            let mid = 0.5 * (lo + hi);
            if self.sum(curve, mid).0 < 0.0 {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        self.middle = 0.5 * (lo + hi);
        let (_, moment) = self.sum(curve, self.middle);
        self.remember(curve);
        Held {
            moment,
            crack: self.crack(),
            opening: self.memory[0].opened,
        }
    }

    fn remember(&mut self, curve: f64) {
        let young = self.behaviour.young();
        if self.temper > 0.0 {
            if let Behaviour::Cracking { tension, .. } = self.behaviour {
                let edge = young * (self.middle + 0.5 * curve.abs() * self.height) - self.temper;
                self.burst |= edge > tension;
            }
            // La trempe se relâche d'un coup : tout éclate ensemble.
            for memory in &mut self.memory {
                memory.torn = self.burst;
            }
            return;
        }
        for i in 0..LAYERS {
            let strain = self.middle - curve * self.place(i) + self.residual[i] / young;
            self.memory[i] = self.behaviour.stress(strain, self.zone, &self.memory[i]).1;
        }
        for (bar, memory) in &mut self.bars {
            let strain = (self.middle - curve * bar.at) * self.zone / bar.bond.max(self.zone);
            *memory = bar.steel.stress(strain, memory).1;
        }
    }

    /// Part de la hauteur fissurée ou déchirée.
    #[must_use]
    pub fn crack(&self) -> f64 {
        let cut = self.memory.iter().filter(|m| m.opened > 0.0 || m.torn);
        cut.count() as f64 / LAYERS as f64
    }

    /// Plus rien ne tient les deux moitiés.
    #[must_use]
    pub fn parted(&self) -> bool {
        let gone = self.memory.iter().filter(|m| m.torn).count();
        gone * 10 >= LAYERS * 9 && self.bars.iter().all(|(_, m)| m.torn)
    }
}
