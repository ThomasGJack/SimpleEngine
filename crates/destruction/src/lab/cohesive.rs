//! Poutre entaillée en flexion trois points : fissure cohésive dans une barre élastique.
//!
//! Le bout de la fissure avance cran par cran. À chaque cran, la force est celle qui ferme
//! exactement la contrainte infinie au bout (facteur d'intensité nul), et l'ouverture en chaque
//! point rend l'effort que le béton y transmet encore. Contrairement à une charnière, ce calcul
//! voit l'entaille concentrer l'effort : une grande poutre ne porte jamais plus que ce que
//! permet son énergie de fissuration.
//!
//! Facteurs d'intensité : Guinea, Pastor, Planas et Elices (1998) pour la charge ; Tada, Paris et
//! Irwin pour une force posée sur les bords de la fissure. Ouvertures : théorème de Castigliano.

use std::f64::consts::PI;

use super::fibre::{bridging, bridging_slope};
use super::trial::{Curve, Point};

/// Crans de fissure dans la hauteur qui reste. De 20 à 80, la force maximale ne change pas de
/// plus de 0,2 %.
const CELLS: usize = 40;
/// Pas d'intégration par cran.
const STEPS: usize = 3;
/// Points et poids de Gauss.
const GAUSS: [(f64, f64); 6] = [
    (-0.932_469_514_203_152, 0.171_324_492_379_170),
    (-0.661_209_386_466_265, 0.360_761_573_048_139),
    (-0.238_619_186_083_197, 0.467_913_934_572_691),
    (0.238_619_186_083_197, 0.467_913_934_572_691),
    (0.661_209_386_466_265, 0.360_761_573_048_139),
    (0.932_469_514_203_152, 0.171_324_492_379_170),
];

/// Poutre entaillée, en unités SI.
#[derive(Debug, Clone, Copy)]
pub(super) struct Notched {
    pub(super) young: f64,
    pub(super) tension: f64,
    pub(super) energy: f64,
    pub(super) poisson: f64,
    pub(super) width: f64,
    pub(super) height: f64,
    pub(super) span: f64,
    pub(super) notch: f64,
}

impl Notched {
    /// Facteur d'intensité (Pa·√m) d'une force de 1 N, la fissure profonde de `a`.
    fn load_factor(&self, a: f64) -> f64 {
        let x = a / self.height;
        let y = 1.0 - x;
        let four = 1.900 - x * (-0.089 + 0.603 * y - 0.441 * y * y + 1.223 * y.powi(3));
        let bent = 1.989 - x * y * (0.448 - 0.458 * x + 1.226 * x * x);
        let shape = bent + 4.0 * self.height / self.span * (four - bent);
        let factor = x.sqrt() / (y.powf(1.5) * (1.0 + 3.0 * x)) * shape;
        1.5 * self.span / (self.width * self.height * self.height) * self.height.sqrt() * factor
    }

    /// Facteur d'intensité d'un effort de 1 Pa réparti de `low` à `high` sur les bords d'une
    /// fissure profonde de `a`.
    fn patch_factor(&self, a: f64, low: f64, high: f64) -> f64 {
        let v = a / self.height;
        // En posant c = a − t², l'infini au bout disparaît.
        let (far, near) = ((a - low).max(0.0).sqrt(), (a - high).max(0.0).sqrt());
        let half = 0.5 * (far - near);
        let sum: f64 = GAUSS
            .iter()
            .map(|(z, weight)| {
                let t = 0.5 * (far + near) + half * z;
                let u = (a - t * t) / a;
                let edge = (1.0 - u * u).max(1e-12).sqrt();
                let shape = 3.52 * (1.0 - u) / (1.0 - v).powf(1.5)
                    - (4.35 - 5.28 * u) / (1.0 - v).sqrt()
                    + ((1.30 - 0.30 * u.powf(1.5)) / edge + 0.83 - 1.76 * u)
                        * (1.0 - (1.0 - u) * v);
                weight * half * 2.0 * t * shape
            })
            .sum();
        2.0 / (PI * a).sqrt() * sum
    }

    /// Flèche (m) sous 1 N de la barre sans entaille : flexion et cisaillement.
    fn whole(&self) -> f64 {
        let inertia = self.width * self.height.powi(3) / 12.0;
        let bend = self.span.powi(3) / (48.0 * self.young * inertia);
        let shear =
            0.3 * 2.0 * (1.0 + self.poisson) * self.span / (self.young * self.width * self.height);
        bend + shear
    }

    /// Force quand les deux moitiés tournent autour du haut de la barre, ouvertes de `turn` rad.
    fn hinge(&self, turn: f64) -> f64 {
        let step = (self.height - self.notch) / CELLS as f64;
        let moment: f64 = (0..CELLS)
            .map(|i| {
                let arm = (i as f64 + 0.5) * step;
                bridging(turn * arm, self.tension, self.energy) * arm * step
            })
            .sum();
        4.0 * self.width * moment / self.span
    }

    /// Fin de l'essai : la fissure a traversé, les moitiés pivotent, encore retenues par le béton
    /// qui s'arrache. Reprend à la force du dernier point.
    fn swing(&self, points: &mut Vec<Point>, peak: f64) {
        let Some(last) = points.last().copied().filter(|p| p.force > 0.0) else {
            return;
        };
        let ligament = self.height - self.notch;
        let unit = self.energy / self.tension / ligament;
        let (mut low, mut high) = (0.0, 1e4 * unit);
        for _ in 0..60 {
            let middle = 0.5 * (low + high);
            if self.hinge(middle) > last.force {
                low = middle;
            } else {
                high = middle;
            }
        }
        let start = 0.5 * (low + high);
        let mut turn = start;
        for _ in 0..60 {
            turn = (turn * 1.12).max(turn + 0.05 * unit);
            let force = self.hinge(turn).min(last.force);
            points.push(Point {
                force,
                travel: last.travel + (turn - start) * self.span / 4.0,
                crack: last.crack,
            });
            if force < 0.005 * peak {
                break;
            }
        }
    }

    /// Courbe entière, de la première charge à la séparation.
    pub(super) fn bend(&self) -> Curve {
        let cell = (self.height - self.notch) / CELLS as f64;
        // Zone où le béton se fissure sans être coupé (Hillerborg). Plus courte que 1,4 cran,
        // elle ne compte plus : la fissure est nette, comme dans le verre.
        let sharp = self.young * self.energy / (self.tension * self.tension) < 1.4 * cell;
        let part = 2.0 / self.young;
        // Flèche due à l'entaille seule, puis à la fissure.
        let mut soft = self.whole();
        const START: usize = 32;
        for i in 0..START {
            let a = self.notch * (i as f64 + 0.5) / START as f64;
            let k = self.load_factor(a);
            soft += part * self.width * k * k * self.notch / START as f64;
        }
        let mut points = vec![Point::default()];
        let mut state = Crack::default();
        let mut peak = 0.0_f64;
        for n in 1..CELLS {
            let tip = self.notch + n as f64 * cell;
            let force = if sharp {
                let tip = tip - cell;
                (self.young * self.energy).sqrt() / self.load_factor(tip)
            } else {
                state.grow();
                0.0
            };
            let step = cell / STEPS as f64;
            // Une fissure nette part de l'entaille : elle n'a encore rien ouvert.
            for j in 0..STEPS {
                if sharp && n == 1 {
                    break;
                }
                let back = if sharp { cell } else { 0.0 };
                let a = tip - back - cell + (j as f64 + 0.5) * step;
                let k = self.load_factor(a);
                soft += part * step * self.width * k * k;
                if !sharp {
                    let opens: Vec<f64> = (0..n)
                        .map(|i| {
                            let low = self.notch + i as f64 * cell;
                            self.patch_factor(a, low, (low + cell).min(a)) / cell
                        })
                        .collect();
                    state.open(&opens, k, part * step, cell);
                }
            }
            let point = if sharp {
                Point {
                    force,
                    travel: force * soft,
                    crack: (n - 1) as f64 * cell / self.height,
                }
            } else {
                let closes: Vec<f64> = (0..n)
                    .map(|i| {
                        let low = self.notch + i as f64 * cell;
                        self.patch_factor(tip, low, low + cell) / self.load_factor(tip)
                    })
                    .collect();
                let force = state.settle(&closes, self.tension, self.energy);
                let held: f64 = state
                    .opening
                    .iter()
                    .zip(&state.by_load)
                    .map(|(w, by)| bridging(*w, self.tension, self.energy) * by)
                    .sum();
                Point {
                    force: force.max(0.0),
                    travel: (force * soft - held * self.width * cell).max(0.0),
                    crack: n as f64 * cell / self.height,
                }
            };
            peak = peak.max(point.force);
            points.push(point);
            if point.force < 0.005 * peak {
                break;
            }
        }
        if !sharp {
            self.swing(&mut points, peak);
        }
        if let Some(last) = points.last().copied() {
            points.push(Point {
                force: 0.0,
                crack: 1.0 - self.notch / self.height,
                ..last
            });
        }
        Curve {
            points,
            broken: true,
        }
    }
}

/// Fissure en cours : une case par cran.
#[derive(Default)]
struct Crack {
    /// Ouverture moyenne de chaque cran (m).
    opening: Vec<f64>,
    /// Ouverture par newton de charge.
    by_load: Vec<f64>,
    /// Fermeture du cran `i` par pascal sur le cran `j`.
    by_stress: Vec<[f64; CELLS]>,
}

impl Crack {
    fn grow(&mut self) {
        self.opening.push(0.0);
        self.by_load.push(0.0);
        self.by_stress.push([0.0; CELLS]);
    }

    /// Ajoute ce que rend le passage du bout sur une petite longueur ; `part` : 2·longueur/E.
    fn open(&mut self, opens: &[f64], load: f64, part: f64, cell: f64) {
        for (i, a) in opens.iter().enumerate() {
            self.by_load[i] += part * a * load;
            for (sum, b) in self.by_stress[i].iter_mut().zip(opens) {
                *sum += part * a * b * cell;
            }
        }
    }

    /// Ouvertures et force en équilibre (méthode de Newton). `closes` : force que retient 1 Pa
    /// sur chaque cran.
    fn settle(&mut self, closes: &[f64], tension: f64, energy: f64) -> f64 {
        let n = self.opening.len();
        let force = |opening: &[f64]| -> f64 {
            closes
                .iter()
                .zip(opening)
                .map(|(c, w)| c * bridging(*w, tension, energy))
                .sum()
        };
        for _ in 0..60 {
            let load = force(&self.opening);
            let held: Vec<f64> = self
                .opening
                .iter()
                .map(|w| bridging(*w, tension, energy))
                .collect();
            let slopes: Vec<f64> = self
                .opening
                .iter()
                .map(|w| bridging_slope(*w, tension, energy))
                .collect();
            let mut rows = vec![[0.0; CELLS + 1]; n];
            for (i, row) in rows.iter_mut().enumerate() {
                let mut gap = load * self.by_load[i] - self.opening[i];
                for j in 0..n {
                    let shut = self.by_stress[i][j];
                    gap -= shut * held[j];
                    row[j] = (shut - self.by_load[i] * closes[j]) * slopes[j];
                }
                row[i] += 1.0;
                row[CELLS] = gap;
            }
            let more = solve(rows);
            let mut worst = 0.0_f64;
            for (w, d) in self.opening.iter_mut().zip(&more) {
                *w += d;
                worst = worst.max(d.abs());
            }
            if worst < 1e-7 * energy / tension {
                break;
            }
        }
        force(&self.opening)
    }
}

/// Système linéaire, second membre dans la dernière colonne (pivot de Gauss).
fn solve(mut rows: Vec<[f64; CELLS + 1]>) -> Vec<f64> {
    let n = rows.len();
    for k in 0..n {
        let best = (k..n)
            .max_by(|a, b| rows[*a][k].abs().total_cmp(&rows[*b][k].abs()))
            .unwrap_or(k);
        rows.swap(k, best);
        let pivot = rows[k];
        if pivot[k].abs() < 1e-300 {
            continue;
        }
        for row in &mut rows[k + 1..] {
            let share = row[k] / pivot[k];
            if share != 0.0 {
                for (a, b) in row[k..].iter_mut().zip(&pivot[k..]) {
                    *a -= share * b;
                }
            }
        }
    }
    let mut out = vec![0.0; n];
    for k in (0..n).rev() {
        let known: f64 = (k + 1..n).map(|j| rows[k][j] * out[j]).sum();
        if rows[k][k].abs() >= 1e-300 {
            out[k] = (rows[k][CELLS] - known) / rows[k][k];
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const BEAM: Notched = Notched {
        young: 30e9,
        tension: 3.5e6,
        energy: 70.0,
        poisson: 0.2,
        width: 0.1,
        height: 0.2,
        span: 0.8,
        notch: 0.05,
    };

    fn top(beam: &Notched) -> f64 {
        beam.bend().peak().force
    }

    /// Force à laquelle une fissure nette part de l'entaille.
    fn limit(beam: &Notched) -> f64 {
        (beam.young * beam.energy).sqrt() / beam.load_factor(beam.notch)
    }

    /// Une fissure qui se forme peu à peu ne porte jamais plus qu'une fissure nette, et la
    /// rejoint quand la poutre grandit (à 64, elle est calculée nette).
    #[test]
    fn a_big_beam_reaches_the_sharp_crack_and_never_passes_it() {
        let mut before = 0.0;
        for scale in [0.5, 1.0, 2.0, 4.0, 8.0, 16.0, 32.0, 64.0] {
            let beam = Notched {
                height: BEAM.height * scale,
                span: BEAM.span * scale,
                notch: BEAM.notch * scale,
                ..BEAM
            };
            let share = top(&beam) / limit(&beam);
            println!("{scale} : {share:.3}");
            assert!(share <= 1.03 && share >= before - 0.03, "{scale} : {share}");
            before = share;
        }
        assert!(before > 0.97, "{before}");
    }

    /// Le travail de la machine est celui que demande la fissure.
    #[test]
    fn the_work_pays_for_the_crack() {
        let area = BEAM.width * (BEAM.height - BEAM.notch);
        let share = BEAM.bend().work() / (area * BEAM.energy);
        println!("travail : {share:.3}");
        assert!((share - 1.0).abs() < 0.05, "{share}");
    }
}
