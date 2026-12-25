//! Les quatre essais classiques : l'éprouvette, la machine et la courbe entière, de la
//! première charge à la séparation.

use std::f64::consts::PI;

use serde::{Deserialize, Serialize};

use super::fibre::{Behaviour, Memory};
use super::section::{Bar, Held, Section};

/// Essai.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Trial {
    /// Barre tirée par ses deux bouts.
    Tension,
    /// Bloc écrasé entre deux plateaux.
    Compression,
    /// Barre posée sur deux appuis, poussée en son milieu.
    #[default]
    Bending,
    /// Masse lancée au milieu d'une barre posée sur deux appuis.
    Impact,
}

impl Trial {
    /// Nom de l'essai, en français.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Tension => "traction",
            Self::Compression => "compression",
            Self::Bending => "flexion",
            Self::Impact => "choc",
        }
    }
}

/// Éprouvette, en unités SI.
#[derive(Debug, Clone, PartialEq)]
pub struct Specimen {
    /// Matière.
    pub behaviour: Behaviour,
    /// Largeur (m).
    pub width: f64,
    /// Hauteur (m), dans le sens de la poussée en flexion.
    pub height: f64,
    /// Longueur entre les appuis ou les mors (m).
    pub span: f64,
    /// Profondeur de l'entaille, au milieu du côté tendu (m).
    pub notch: f64,
    /// Compression de surface d'un verre trempé (Pa).
    pub temper: f64,
    /// Armatures.
    pub bars: Vec<Bar>,
    /// Coefficient de Poisson.
    pub poisson: f64,
}

/// Point d'une courbe d'essai.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize)]
pub struct Point {
    /// Course de la machine (m).
    pub travel: f64,
    /// Force (N).
    pub force: f64,
    /// Part de la section fissurée, 0 à 1.
    pub crack: f64,
}

/// Courbe d'un essai.
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct Curve {
    /// Points, dans l'ordre de l'essai.
    pub points: Vec<Point>,
    /// L'éprouvette est en deux, ou ne porte plus rien.
    pub broken: bool,
}

impl Curve {
    /// Point le plus chargé.
    #[must_use]
    pub fn peak(&self) -> Point {
        let first = Point::default();
        self.points
            .iter()
            .fold(first, |a, b| if b.force > a.force { *b } else { a })
    }

    /// Travail de la machine (J) sur toute la courbe.
    #[must_use]
    pub fn work(&self) -> f64 {
        work(&self.points)
    }

    /// Travail de la machine (J) jusqu'à la charge maximale.
    #[must_use]
    pub fn work_to_peak(&self) -> f64 {
        let top = self.peak().force;
        let end = self.points.iter().position(|p| p.force >= top);
        work(&self.points[..=end.unwrap_or(0).min(self.points.len().saturating_sub(1))])
    }

    /// Course où la première fissure apparaît, et sa force.
    #[must_use]
    pub fn first_crack(&self) -> Option<Point> {
        self.points.iter().copied().find(|p| p.crack > 0.0)
    }
}

fn work(points: &[Point]) -> f64 {
    points
        .windows(2)
        .map(|w| 0.5 * (w[0].force + w[1].force) * (w[1].travel - w[0].travel))
        .sum()
}

/// Barre en flexion trois points, pliée pas à pas.
#[derive(Debug, Clone)]
pub struct Beam {
    specimen: Specimen,
    section: Section,
    /// Angle entre les faces de la zone du milieu (rad).
    turn: f64,
    /// Courbure atteinte pour chaque moment, tant que la charge monte.
    climb: Vec<(f64, f64)>,
    last: Point,
}

/// Coefficient de cisaillement d'une section rectangulaire.
const SHEAR: f64 = 5.0 / 6.0;

impl Beam {
    /// Barre posée, sans charge.
    #[must_use]
    pub fn new(specimen: Specimen) -> Self {
        let height = specimen.height - specimen.notch;
        // Zone fissurée : la moitié de la hauteur (Ulfkjær, Krenk et Brincker, 1995 ;
        // Olesen, 2001). Un métal ou un bois plie sur une longueur égale à la hauteur.
        let zone = if specimen.behaviour.localises() {
            0.5 * height
        } else {
            height
        };
        let section = Section::new(
            specimen.behaviour.clone(),
            (specimen.width, height),
            zone,
            specimen.temper,
            specimen.bars.clone(),
        );
        Self {
            specimen,
            section,
            turn: 0.0,
            climb: vec![(0.0, 0.0)],
            last: Point::default(),
        }
    }

    /// Angle élastique (rad) de la zone du milieu quand le bord tendu atteint sa résistance :
    /// l'unité de pas de l'essai.
    #[must_use]
    pub fn unit(&self) -> f64 {
        let strain = match &self.specimen.behaviour {
            Behaviour::Cracking { young, tension, .. } => (tension + self.specimen.temper) / young,
            Behaviour::Ductile(d) => d.yields / d.young,
        };
        2.0 * strain * self.section.zone / self.section.height
    }

    /// Dernier point.
    #[must_use]
    pub fn last(&self) -> Point {
        self.last
    }

    /// Coupée en deux.
    #[must_use]
    pub fn parted(&self) -> bool {
        self.section.parted()
    }

    /// Plie de `more` (rad) et donne le nouveau point.
    pub fn advance(&mut self, more: f64) -> Point {
        self.turn = (self.turn + more).max(0.0);
        let held = self.section.bend(self.turn);
        self.last = Point {
            force: (4.0 * held.moment / self.specimen.span).max(0.0),
            travel: self.deflection(held),
            crack: self.notched(held.crack),
        };
        self.last
    }

    /// Part fissurée de la hauteur entière.
    fn notched(&self, crack: f64) -> f64 {
        crack * self.section.height / self.specimen.height
    }

    /// Flèche au milieu (m) : cisaillement, flexion de la barre et angle de la zone fissurée.
    fn deflection(&mut self, held: Held) -> f64 {
        let s = &self.specimen;
        let young = s.behaviour.young();
        let inertia = s.width * s.height.powi(3) / 12.0;
        let moment = held.moment;
        let shear = 2.0 * (1.0 + s.poisson) * moment / (SHEAR * young * s.width * s.height);
        let zone = self.section.zone;
        let elastic = |m: f64| m / (young * inertia);
        let middle = self.turn * s.span / 4.0;
        if s.behaviour.localises() {
            let whole = moment * s.span * s.span / (12.0 * young * inertia);
            return shear + whole + middle - elastic(moment) * zone * s.span / 4.0;
        }
        // Hors du milieu, la courbure suit celle déjà vue au milieu sous le même moment.
        let curve = self.turn / zone;
        if moment > self.climb[self.climb.len() - 1].0 {
            self.climb.push((moment, curve));
        }
        let peak = self.climb[self.climb.len() - 1].0;
        let half = 0.5 * (s.span - zone);
        const STEPS: usize = 32;
        let mut sum = 0.0;
        for i in 0..STEPS {
            let x = (i as f64 + 0.5) / STEPS as f64 * half;
            let at = peak * x / (0.5 * s.span);
            let i = self.climb.partition_point(|(m, _)| *m < at).max(1);
            let bent = match self.climb.get(i) {
                Some(b) => {
                    let a = self.climb[i - 1];
                    a.1 + (b.1 - a.1) * (at - a.0) / (b.0 - a.0).max(1e-12)
                }
                None => elastic(at),
            };
            sum += (bent - elastic(at * (1.0 - moment / peak.max(1e-12)))) * x;
        }
        let rest = sum * half / STEPS as f64;
        shear + rest + middle
    }
}

impl Specimen {
    /// Essai de flexion jusqu'à la séparation, ou jusqu'à une flèche du dixième de la portée
    /// quand la matière plie sans casser.
    #[must_use]
    pub fn bend(&self) -> Curve {
        let mut beam = Beam::new(self.clone());
        let unit = beam.unit();
        let mut points = vec![Point::default()];
        let (mut step, mut peak) = (0.02 * unit, 0.0_f64);
        let far = 0.1 * self.span;
        for i in 0..2000 {
            let p = beam.advance(step);
            points.push(p);
            peak = peak.max(p.force);
            if beam.parted() || p.force < 0.01 * peak {
                return Curve {
                    points,
                    broken: true,
                };
            }
            if p.travel > far {
                break;
            }
            if i > 100 {
                step *= 1.02;
            }
        }
        Curve {
            points,
            broken: false,
        }
    }

    /// Montée de la charge jusqu'à son maximum.
    #[must_use]
    pub fn rise(&self) -> Vec<Point> {
        let mut beam = Beam::new(self.clone());
        let step = 0.04 * beam.unit();
        let mut points = vec![Point::default()];
        for _ in 0..400 {
            let p = beam.advance(step);
            if p.force < points[points.len() - 1].force {
                break;
            }
            points.push(p);
        }
        points
    }

    /// Aire de la section (m²).
    #[must_use]
    pub fn area(&self) -> f64 {
        self.width * self.height
    }

    /// Essai de traction, jusqu'à la séparation.
    #[must_use]
    pub fn pull(&self) -> Curve {
        let area = self.width * (self.height - self.notch);
        let mut points = vec![Point::default()];
        match &self.behaviour {
            Behaviour::Cracking { young, tension, .. } => {
                let limit = tension + self.temper;
                for i in 1..=40 {
                    let stress = limit * f64::from(i) / 40.0;
                    points.push(Point {
                        travel: stress / young * self.span,
                        force: stress * area,
                        crack: 0.0,
                    });
                }
                let open = self.behaviour.open();
                for i in 1..=200 {
                    let w = open * (f64::from(i) / 200.0).powi(2);
                    let stress = match &self.behaviour {
                        // Le verre trempé libère tout d'un coup.
                        Behaviour::Cracking {
                            tension, energy, ..
                        } if self.temper <= 0.0 => super::fibre::bridging(w, *tension, *energy),
                        _ => 0.0,
                    };
                    points.push(Point {
                        travel: stress / young * self.span + w,
                        force: stress * area,
                        crack: 1.0,
                    });
                }
            }
            Behaviour::Ductile(d) => {
                let mut memory = Memory::default();
                let end = d.uniform.ln_1p();
                for i in 1..=200 {
                    let t = f64::from(i) / 200.0;
                    let strain = end * t * t;
                    let (stress, next) = d.stress(strain, &memory);
                    memory = next;
                    points.push(Point {
                        travel: strain.exp_m1() * self.span,
                        force: stress * area * (-strain).exp(),
                        crack: 0.0,
                    });
                }
                let top = points[points.len() - 1];
                let neck = NECK * area.sqrt();
                for i in 1..=100 {
                    let strain = end + (d.tears - end) * f64::from(i) / 100.0;
                    let force = d.hardened(strain).0 * area * (-strain).exp();
                    // Hors de la striction, la barre se détend.
                    let relaxed = (top.force - force) / (area * d.young) * self.span;
                    points.push(Point {
                        travel: top.travel + neck * (strain.exp() - end.exp()) - relaxed,
                        force,
                        crack: 0.0,
                    });
                }
                points.push(Point {
                    travel: points[points.len() - 1].travel,
                    force: 0.0,
                    crack: 1.0,
                });
            }
        }
        Curve {
            points,
            broken: true,
        }
    }

    /// Essai de compression, jusqu'à l'écrasement ou 30 % de raccourcissement.
    #[must_use]
    pub fn squash(&self) -> Curve {
        let area = self.area();
        let slim = self.width.min(self.height);
        let young = self.behaviour.young();
        let euler = PI * PI * young * area * slim * slim / 12.0 / (0.25 * self.span * self.span);
        // La matière s'écrase sur une hauteur proche de la largeur ; le reste se détend.
        let zone = slim.min(self.span);
        let rest = self.span - zone;
        let mut memory = Memory::default();
        let mut points = vec![Point::default()];
        let first = match &self.behaviour {
            Behaviour::Cracking {
                young, compression, ..
            } => compression / young,
            Behaviour::Ductile(d) => d.yields / d.young,
        };
        let (mut strain, mut peak, mut broken) = (0.0, 0.0_f64, false);
        while strain < 0.3 {
            strain += (0.02 * first).max(0.02 * strain);
            let (stress, next) = self.behaviour.stress(-strain, zone, &memory);
            memory = next;
            let wide = match self.behaviour {
                Behaviour::Ductile(_) => strain.exp(),
                Behaviour::Cracking { .. } => 1.0,
            };
            // Un poteau élancé flambe d'abord (Rankine).
            let force = 1.0 / (1.0 / (-stress * area * wide).max(1e-9) + 1.0 / euler);
            peak = peak.max(force);
            let shut = if matches!(self.behaviour, Behaviour::Ductile(_)) {
                strain * self.span
            } else {
                strain * zone + force / (area * young) * rest
            };
            let fragile = matches!(self.behaviour, Behaviour::Cracking { packs: None, .. });
            let lost =
                fragile && -stress < 0.25 * stress_limit(&self.behaviour) && strain > 2.0 * first;
            points.push(Point {
                travel: shut,
                force,
                crack: if fragile {
                    (1.0 - force / peak).clamp(0.0, 1.0)
                } else {
                    0.0
                },
            });
            if lost {
                broken = true;
                break;
            }
        }
        Curve { points, broken }
    }

    /// Masse `mass` (kg) lancée à `speed` (m/s) au milieu de la barre.
    #[must_use]
    pub fn strike(&self, mass: f64, speed: f64) -> Struck {
        let curve = self.bend();
        let energy = 0.5 * mass * speed * speed;
        let (mut taken, mut far, mut time, mut worst) = (0.0, 0.0_f64, 0.0, 0.0_f64);
        let mut history = vec![[0.0, 0.0]];
        for w in curve.points.windows(2) {
            // Quand la barre rend son énergie plus vite que la masse n'avance, la fissure court
            // toute seule : la masse n'y est pour rien.
            let step = w[1].travel - far;
            if step <= 0.0 {
                continue;
            }
            let force = 0.5 * (w[0].force + w[1].force);
            let next = taken + force * step;
            if next >= energy {
                // Elle s'arrête : la barre a tenu.
                return Struck {
                    breaks: false,
                    energy,
                    absorbed: energy,
                    left: 0.0,
                    force: worst.max(force),
                    history,
                };
            }
            let pace = (2.0 * (energy - 0.5 * (taken + next)) / mass).sqrt();
            time += step / pace.max(1e-9);
            (taken, far, worst) = (next, w[1].travel, worst.max(w[1].force));
            history.push([time, w[1].force]);
        }
        Struck {
            breaks: curve.broken,
            energy,
            absorbed: taken,
            left: (2.0 * (energy - taken) / mass).sqrt(),
            force: worst,
            history,
        }
    }
}

/// Longueur qui s'étrangle, en part de la racine de la section. Réglée pour que l'allongement
/// à la rupture suive la loi de Barba (`A = Ag + 0,56·√S/L`), écart habituel d'un acier doux
/// entre la mesure sur cinq diamètres et l'allongement réparti (valeur estimée).
const NECK: f64 = 0.38;

fn stress_limit(behaviour: &Behaviour) -> f64 {
    match behaviour {
        Behaviour::Cracking { compression, .. } => *compression,
        Behaviour::Ductile(d) => d.yields,
    }
}

/// Résultat d'un choc.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Struck {
    /// La barre a cassé.
    pub breaks: bool,
    /// Énergie de la masse avant le choc (J).
    pub energy: f64,
    /// Énergie prise par la barre (J).
    pub absorbed: f64,
    /// Vitesse gardée par la masse (m/s).
    pub left: f64,
    /// Force la plus forte (N).
    pub force: f64,
    /// Force au cours du temps : secondes, newtons.
    pub history: Vec<[f64; 2]>,
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::super::fibre::Ductile;
    use super::*;

    fn concrete((e, ft, gf): (f64, f64, f64), h: f64, span: f64, b: f64, notch: f64) -> Specimen {
        Specimen {
            behaviour: Behaviour::Cracking {
                young: e,
                tension: ft,
                energy: gf,
                compression: 50e6,
                packs: None,
            },
            width: b,
            height: h,
            span,
            notch,
            temper: 0.0,
            bars: Vec::new(),
            poisson: 0.2,
        }
    }

    /// Hoover et Bažant (2013), poutres de 4 cm de large, portée 2,176·H : contrainte nominale
    /// `3PL/(2bH²)` (MPa) pour des entailles de 0,3, 0,15 et 0,075·H.
    const HOOVER: [(f64, [f64; 3]); 4] = [
        (0.040, [3.68, 5.38, 6.69]),
        (0.093, [3.04, 4.54, 5.49]),
        (0.215, [2.55, 3.68, 4.59]),
        (0.500, [1.88, 2.93, 3.63]),
    ];

    #[test]
    fn published_concrete_beams_break_at_their_measured_load() {
        let mut mean = 0.0;
        for (h, known) in HOOVER {
            for (a, known) in [0.3, 0.15, 0.075].into_iter().zip(known) {
                let span = 2.176 * h;
                let curve = concrete((41.24e9, 4.1e6, 72.5), h, span, 0.04, a * h).bend();
                let found = 1.5 * curve.peak().force * span / (0.04 * h * h) / 1e6;
                let gap = found / known - 1.0;
                assert!(gap.abs() < 0.15, "H {h}, entaille {a} : {found} / {known}");
                mean += gap / 12.0;
                // Tout le travail de la machine a servi à ouvrir la fissure.
                let paid = curve.work() / (0.04 * h * (1.0 - a));
                assert!((paid / 72.5 - 1.0).abs() < 0.1, "{paid} J/m²");
            }
        }
        assert!(mean.abs() < 0.06, "{mean}");
        // García-Álvarez, Gettu et Carol (2012), entaille au milieu.
        for (h, known) in [(0.080, 3.61), (0.160, 2.66), (0.320, 2.36)] {
            let curve = concrete((33.8e9, 3.5e6, 80.0), h, 2.5 * h, 0.05, 0.25 * h).bend();
            let found = 1.5 * curve.peak().force * 2.5 / (0.05 * h) / 1e6;
            assert!((found / known - 1.0).abs() < 0.15, "{found} / {known}");
        }
    }

    #[test]
    fn a_bar_keeps_the_energy_of_the_blow() {
        let bar = concrete((30e9, 3e6, 90.0), 0.1, 0.4, 0.1, 0.0);
        let soft = bar.strike(5.0, 0.2);
        assert!(!soft.breaks && soft.left == 0.0);
        let hard = bar.strike(5.0, 3.0);
        assert!(hard.breaks);
        let kept = 0.5 * 5.0 * hard.left * hard.left;
        assert!((hard.energy - kept - hard.absorbed).abs() < 1e-6 * hard.energy);
        // Autant que la fissure en demande.
        let paid = 90.0 * 0.01;
        assert!(
            (hard.absorbed / paid - 1.0).abs() < 0.1,
            "{}",
            hard.absorbed
        );
    }

    #[test]
    fn steel_stretches_thins_and_tears() {
        let bar = Specimen {
            behaviour: Behaviour::Ductile(Ductile::new(210e9, 235e6, 360e6, 1.0)),
            width: 0.01,
            height: 0.01,
            span: 0.0565,
            notch: 0.0,
            temper: 0.0,
            bars: Vec::new(),
            poisson: 0.3,
        };
        let pulled = bar.pull();
        assert!((pulled.peak().force / 36e3 - 1.0).abs() < 0.01);
        let long = pulled.points[pulled.points.len() - 1].travel / bar.span;
        // EN 10025-2 demande au moins 26 % à un S235.
        assert!((0.26..0.40).contains(&long), "{long}");
        // Plié, il dépasse son moment plastique sans casser.
        let bent = Specimen { span: 0.2, ..bar }.bend();
        assert!(!bent.broken);
        assert!(bent.peak().force > 235e6 * 1e-6 / 4.0 * 4.0 / 0.2);
    }
}
