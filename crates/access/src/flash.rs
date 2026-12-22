//! Flashs dangereux : une image qui clignote peut déclencher une crise d'épilepsie.
//!
//! La règle est celle des WCAG 2.2 (critère 2.3.1), reprise des normes de télévision : pas plus
//! de trois flashs par seconde sur une zone assez grande. Un flash est une paire de changements
//! opposés de luminance d'au moins 10 %, dont le plus sombre est sous 0,8. Un passage au rouge
//! saturé compte aussi, même sans grand changement de luminance.
//!
//! L'image est réduite à une grille : chaque case suit ses propres changements, ce qui trouve
//! aussi un clignotement étalé sur plusieurs images. « Assez grande » : un quart d'une fenêtre
//! d'un tiers de l'image de côté, soit 10° du champ de vision devant un écran ordinaire.

use std::collections::VecDeque;

use serde::Serialize;

/// Colonnes et lignes de la grille d'analyse.
const GRID: (usize, usize) = (48, 27);
/// Fenêtre qui vaut 10° de champ de vision.
const WINDOW: (usize, usize) = (GRID.0 / 3, GRID.1 / 3);
/// Part de la fenêtre qui doit clignoter.
const AREA: f32 = 0.25;
/// Changement de luminance qui compte, et luminance au-dessus de laquelle il ne compte plus.
const LUMINANCE_STEP: f32 = 0.1;
const LUMINANCE_CEILING: f32 = 0.8;
/// Changement de rouge saturé qui compte (échelle 0 à 320 des WCAG).
const RED_STEP: f32 = 20.0;
const RED_RATIO: f32 = 0.8;
/// Changements admis en une seconde : trois flashs, de deux changements chacun.
const MAX_CHANGES: usize = 6;

/// Nature du flash.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FlashKind {
    /// Clair puis sombre.
    Luminance,
    /// Rouge saturé, le plus dangereux.
    Red,
}

/// Résultat d'une analyse.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FlashReport {
    /// Plus de trois flashs en une seconde sur une zone assez grande.
    pub dangerous: bool,
    /// Nature du pire passage.
    pub kind: Option<FlashKind>,
    /// Flashs par seconde du pire passage, sur la zone qui compte.
    pub flashes_per_second: f32,
    /// Part de l'image qui clignote trop vite au pire moment (0 à 1).
    pub area: f32,
    /// Centre de la zone, en part de l'image (gauche → droite, haut → bas).
    pub at: Option<[f32; 2]>,
    /// Premier moment dangereux, en secondes depuis le début.
    pub first_at: Option<f32>,
    /// Durée analysée (s).
    pub seconds: f32,
    /// Images analysées.
    pub frames: u32,
}

/// Suit une grandeur d'une case : garde le dernier extrême et compte les changements de sens.
#[derive(Debug, Clone, Default)]
struct Swing {
    low: (f32, bool),
    high: (f32, bool),
    /// Sens du dernier changement compté.
    rising: Option<bool>,
    changes: VecDeque<f32>,
    started: bool,
}

impl Swing {
    /// `strong` : l'état peut faire partie d'un changement qui compte (sombre, ou très rouge).
    /// `both` : il faut que ce soit vrai du plus bas ; sinon, d'un des deux.
    fn push(&mut self, time: f32, value: f32, strong: bool, step: f32, both: bool) {
        if !self.started {
            self.started = true;
            self.low = (value, strong);
            self.high = (value, strong);
        }
        while self.changes.front().is_some_and(|t| time - t >= 0.999) {
            self.changes.pop_front();
        }
        let counts = |low: bool, high: bool| if both { low } else { low || high };
        if value > self.high.0 {
            self.high = (value, strong);
        }
        if value < self.low.0 {
            self.low = (value, strong);
        }
        // Montée depuis le plus bas, puis descente depuis le plus haut, à tour de rôle.
        if self.rising != Some(true) && value - self.low.0 >= step && counts(self.low.1, strong) {
            self.changes.push_back(time);
            self.rising = Some(true);
            self.high = (value, strong);
        } else if self.rising != Some(false)
            && self.high.0 - value >= step
            && counts(strong, self.high.1)
        {
            self.changes.push_back(time);
            self.rising = Some(false);
            self.low = (value, strong);
        }
    }
}

/// Analyse une suite d'images. Donner les images dans l'ordre, à au moins 15 par seconde (un
/// clignotement plus rapide que la moitié de la cadence passe inaperçu).
#[derive(Debug, Clone)]
pub struct FlashAnalyzer {
    cells: Vec<[Swing; 2]>,
    report: FlashReport,
    start: Option<f32>,
}

impl Default for FlashAnalyzer {
    fn default() -> Self {
        Self::new()
    }
}

impl FlashAnalyzer {
    /// Analyse vide.
    #[must_use]
    pub fn new() -> Self {
        Self {
            cells: vec![<[Swing; 2]>::default(); GRID.0 * GRID.1],
            report: FlashReport {
                dangerous: false,
                kind: None,
                flashes_per_second: 0.0,
                area: 0.0,
                at: None,
                first_at: None,
                seconds: 0.0,
                frames: 0,
            },
            start: None,
        }
    }

    /// Ajoute une image sRGB (4 octets par pixel) prise à `time` secondes. Ignorée si sa taille
    /// ne correspond pas à ses données.
    pub fn push(&mut self, time: f32, width: u32, height: u32, rgba: &[u8]) {
        let (w, h) = (width as usize, height as usize);
        if w == 0 || h == 0 || rgba.len() < w * h * 4 || !time.is_finite() {
            return;
        }
        let start = *self.start.get_or_insert(time);
        let time = time - start;
        self.report.frames += 1;
        self.report.seconds = time;
        let linear = linear_table();
        for row in 0..GRID.1 {
            for col in 0..GRID.0 {
                let [r, g, b] = mean(rgba, (w, h), (col, row), &linear);
                let luminance = 0.2126 * r + 0.7152 * g + 0.0722 * b;
                let sum = r + g + b;
                let red = ((r - g - b) * 320.0).max(0.0);
                let saturated = sum > 0.0 && r / sum >= RED_RATIO;
                let [light, reds] = &mut self.cells[row * GRID.0 + col];
                let dark = luminance < LUMINANCE_CEILING;
                light.push(time, luminance, dark, LUMINANCE_STEP, true);
                reds.push(time, red, saturated, RED_STEP, false);
            }
        }
        self.judge(time);
    }

    /// Cherche la fenêtre qui clignote le plus.
    fn judge(&mut self, time: f32) {
        for (index, kind) in [FlashKind::Luminance, FlashKind::Red]
            .into_iter()
            .enumerate()
        {
            let counts: Vec<usize> = self.cells.iter().map(|c| c[index].changes.len()).collect();
            // Rien ne bouge : inutile de regarder les fenêtres.
            if counts.iter().all(|c| *c < 2) {
                continue;
            }
            let needed = (AREA * (WINDOW.0 * WINDOW.1) as f32).ceil() as usize;
            let mut window = Vec::with_capacity(WINDOW.0 * WINDOW.1);
            for top in 0..=GRID.1 - WINDOW.1 {
                for left in 0..=GRID.0 - WINDOW.0 {
                    window.clear();
                    for row in top..top + WINDOW.1 {
                        let from = row * GRID.0 + left;
                        window.extend_from_slice(&counts[from..from + WINDOW.0]);
                    }
                    // Le quart le plus agité de la fenêtre change au moins autant de fois.
                    let (_, changes, _) =
                        window.select_nth_unstable_by(needed - 1, |a, b| b.cmp(a));
                    let rate = *changes as f32 / 2.0;
                    if rate > self.report.flashes_per_second {
                        self.report.flashes_per_second = rate;
                        self.report.kind = Some(kind);
                        self.report.at = Some([
                            (left as f32 + WINDOW.0 as f32 / 2.0) / GRID.0 as f32,
                            (top as f32 + WINDOW.1 as f32 / 2.0) / GRID.1 as f32,
                        ]);
                    }
                    if *changes > MAX_CHANGES {
                        self.report.dangerous = true;
                        self.report.first_at.get_or_insert(time);
                    }
                }
            }
            let fast = counts.iter().filter(|c| **c > MAX_CHANGES).count();
            self.report.area = self.report.area.max(fast as f32 / counts.len() as f32);
        }
    }

    /// Résultat jusqu'ici.
    #[must_use]
    pub fn report(&self) -> &FlashReport {
        &self.report
    }
}

fn linear_table() -> [f32; 256] {
    std::array::from_fn(|i| {
        let c = i as f32 / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    })
}

/// Couleur moyenne (linéaire) d'une case ; une grande image n'est pas lue en entier.
fn mean(
    rgba: &[u8],
    (w, h): (usize, usize),
    (col, row): (usize, usize),
    linear: &[f32; 256],
) -> [f32; 3] {
    let span = |i: usize, n: usize, size: usize| {
        let from = (i * size / n).min(size - 1);
        (from, ((i + 1) * size / n).clamp(from + 1, size))
    };
    let (x0, x1) = span(col, GRID.0, w);
    let (y0, y1) = span(row, GRID.1, h);
    let (dx, dy) = (((x1 - x0) / 8).max(1), ((y1 - y0) / 8).max(1));
    let mut sum = [0.0_f32; 3];
    let mut count = 0.0_f32;
    for y in (y0..y1).step_by(dy) {
        for x in (x0..x1).step_by(dx) {
            let p = (y * w + x) * 4;
            for (s, v) in sum.iter_mut().zip(&rgba[p..p + 3]) {
                *s += linear[usize::from(*v)];
            }
            count += 1.0;
        }
    }
    sum.map(|s| s / count)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: (u32, u32) = (160, 90);

    /// Deux secondes à 30 images par seconde ; `pixel` donne la couleur à (temps, x, y), 0 à 1.
    fn run(pixel: impl Fn(f32, f32, f32) -> [u8; 3]) -> FlashReport {
        let mut a = FlashAnalyzer::new();
        for i in 0..60 {
            let t = i as f32 / 30.0;
            let mut rgba = Vec::new();
            for y in 0..SIZE.1 {
                for x in 0..SIZE.0 {
                    let (x, y) = (x as f32 / SIZE.0 as f32, y as f32 / SIZE.1 as f32);
                    rgba.extend_from_slice(&pixel(t, x, y));
                    rgba.push(255);
                }
            }
            a.push(t, SIZE.0, SIZE.1, &rgba);
        }
        a.report().clone()
    }

    fn blink(t: f32, hz: f32) -> bool {
        (t * hz + 0.001).fract() < 0.5
    }

    #[test]
    fn a_strobe_is_dangerous_and_a_slow_blink_is_not() {
        let bw = |on: bool| if on { [255; 3] } else { [0; 3] };
        let fast = run(|t, _, _| bw(blink(t, 5.0)));
        assert!(fast.dangerous, "{fast:?}");
        assert_eq!(fast.kind, Some(FlashKind::Luminance));
        assert!((fast.flashes_per_second - 5.0).abs() <= 0.5, "{fast:?}");
        assert!(fast.first_at.unwrap() < 1.0 && fast.area > 0.99);
        // Trois par seconde : la limite, admise.
        for hz in [1.0, 2.0, 3.0] {
            let slow = run(|t, _, _| bw(blink(t, hz)));
            assert!(!slow.dangerous, "{hz} Hz : {slow:?}");
        }
    }

    #[test]
    fn size_and_strength_matter() {
        // Un voyant qui clignote vite est trop petit pour être dangereux…
        let small = run(|t, x, y| {
            if x < 0.1 && y < 0.1 && blink(t, 8.0) {
                [255; 3]
            } else {
                [0; 3]
            }
        });
        assert!(!small.dangerous, "{small:?}");
        // … une zone d'un quart d'écran ne l'est pas, et on sait où elle est.
        let corner = run(|t, x, y| {
            if x > 0.5 && y > 0.5 && blink(t, 8.0) {
                [255; 3]
            } else {
                [0; 3]
            }
        });
        assert!(corner.dangerous);
        let [x, y] = corner.at.unwrap();
        assert!(x > 0.4 && y > 0.4, "{x} {y}");
        // Un scintillement léger, ou entre deux blancs, ne compte pas.
        assert!(!run(|t, _, _| if blink(t, 8.0) { [120; 3] } else { [110; 3] }).dangerous);
        assert!(!run(|t, _, _| if blink(t, 8.0) { [255; 3] } else { [236; 3] }).dangerous);
        // Des damiers qui s'inversent clignotent partout, à luminance moyenne constante.
        let checks = run(|t, x, y| {
            let odd = ((x * 8.0) as u32 + (y * 5.0) as u32).is_multiple_of(2);
            if odd == blink(t, 6.0) {
                [255; 3]
            } else {
                [0; 3]
            }
        });
        assert!(checks.dangerous);
    }

    #[test]
    fn saturated_red_counts_alone() {
        // Même luminance à moins de 10 % près : seul le rouge change.
        let red = run(|t, _, _| {
            if blink(t, 6.0) {
                [160, 0, 0]
            } else {
                [60, 60, 60]
            }
        });
        assert!(red.dangerous, "{red:?}");
        assert_eq!(red.kind, Some(FlashKind::Red));
        let blue = run(|t, _, _| {
            if blink(t, 6.0) {
                [0, 0, 200]
            } else {
                [30, 30, 30]
            }
        });
        assert!(!blue.dangerous, "{blue:?}");
    }

    #[test]
    fn a_gradual_pulse_is_found_too() {
        // Pulsation douce à 5 Hz : aucune image ne change de 10 % d'un coup.
        let pulse = run(|t, _, _| {
            let v = 0.5 + 0.5 * (t * 5.0 * std::f32::consts::TAU).sin();
            [(v * 200.0) as u8; 3]
        });
        assert!(pulse.dangerous, "{pulse:?}");
        let still = run(|_, x, _| [(x * 255.0) as u8; 3]);
        assert_eq!(still.flashes_per_second, 0.0);
        let mut bad = FlashAnalyzer::new();
        bad.push(0.0, 100, 100, &[0; 8]);
        assert_eq!(bad.report().frames, 0);
    }
}
