//! Bandes d'octave du son en relief (phase 129) : gains par bande, filtres qui les réalisent,
//! absorption de l'air.

use std::f32::consts::PI;

/// Centres des bandes d'octave (Hz).
pub const BAND_HZ: [f32; 8] = [63.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0];
/// Nombre de bandes.
pub const BANDS: usize = BAND_HZ.len();
/// Un nombre par bande d'octave, de 63 Hz à 8 kHz.
pub type Bands = [f32; BANDS];

/// Vitesse du son dans l'air à 20 °C (m/s).
pub const SPEED_IN_AIR: f32 = 343.0;
/// Vitesse du son dans l'eau douce à 20 °C (m/s).
pub const SPEED_IN_WATER: f32 = 1482.0;

/// Poids de chaque bande dans un niveau global : proche de l'oreille (pondération A) sur un
/// bruit dont l'énergie est la même à chaque octave.
const LOUDNESS_WEIGHT: Bands = [0.002, 0.012, 0.042, 0.115, 0.214, 0.28, 0.27, 0.065];

/// Décibels vers amplitude.
pub(crate) fn from_db(db: f32) -> f32 {
    10_f32.powf(db / 20.0)
}

/// Amplitude globale perçue de gains par bande.
#[must_use]
pub fn broadband(gains: &Bands) -> f32 {
    gains
        .iter()
        .zip(LOUDNESS_WEIGHT)
        .map(|(g, w)| g * g * w)
        .sum::<f32>()
        .sqrt()
}

/// Affaiblissement global perçu (dB) d'une perte par bande.
#[must_use]
pub fn broadband_loss_db(loss_db: &Bands) -> f32 {
    if loss_db.iter().all(|l| *l <= 0.0) {
        return 0.0;
    }
    -20.0 * broadband(&loss_db.map(|l| from_db(-l))).max(1e-12).log10()
}

/// Atténuation de l'air (dB par mètre) à la fréquence `hz` : ISO 9613-1, à 1 atmosphère.
#[must_use]
pub fn air_loss_db_per_meter(hz: f32, celsius: f32, humidity_percent: f32) -> f32 {
    let f = f64::from(hz);
    let t = f64::from(celsius) + 273.15;
    let ratio = t / 293.15;
    let saturation = 10_f64.powf(-6.8346 * (273.16 / t).powf(1.261) + 4.6151);
    let water = f64::from(humidity_percent) * saturation;
    let oxygen = 24.0 + 4.04e4 * water * (0.02 + water) / (0.391 + water);
    let nitrogen =
        ratio.powf(-0.5) * (9.0 + 280.0 * water * (-4.170 * (ratio.powf(-1.0 / 3.0) - 1.0)).exp());
    let loss = 8.686
        * f
        * f
        * (1.84e-11 * ratio.sqrt()
            + ratio.powf(-2.5)
                * (0.012_75 * (-2239.1 / t).exp() / (oxygen + f * f / oxygen)
                    + 0.1068 * (-3352.0 / t).exp() / (nitrogen + f * f / nitrogen)));
    loss as f32
}

/// Atténuation de l'air par bande (dB/m), à 20 °C et 50 % d'humidité.
pub(crate) fn air_loss() -> &'static Bands {
    static LOSS: std::sync::OnceLock<Bands> = std::sync::OnceLock::new();
    LOSS.get_or_init(|| BAND_HZ.map(|hz| air_loss_db_per_meter(hz, 20.0, 50.0)))
}

/// Filtres en plateau entre deux bandes voisines : un gain de base (63 Hz) puis, à chaque
/// frontière d'octave, un rapport appliqué à tout ce qui est au-dessus.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ShelfGains {
    pub base: f32,
    pub ratios: [f32; BANDS - 1],
}

impl Default for ShelfGains {
    fn default() -> Self {
        Self {
            base: 0.0,
            ratios: [1.0; BANDS - 1],
        }
    }
}

/// Frontière au-dessus de la bande `i` (Hz).
fn edge_hz(i: usize) -> f32 {
    BAND_HZ[i] * std::f32::consts::SQRT_2
}

/// Pôle (forme `tan(π f / fe)`) du plateau `i` de rapport `ratio`.
fn shelf_pole(i: usize, ratio: f32, rate: f32) -> f32 {
    let hz = (edge_hz(i) * ratio.sqrt()).min(rate * 0.45);
    (PI * hz / rate).tan()
}

impl ShelfGains {
    /// Rapports qui donnent `target` au centre de chaque bande, à la fréquence `rate`.
    pub(crate) fn fit(target: &Bands, rate: f32) -> Self {
        let top = target.iter().copied().fold(0.0_f32, f32::max);
        if top <= 1e-6 {
            return Self::default();
        }
        // Un plateau ne creuse pas sans fin : on borne l'écart demandé à 80 dB.
        let mut want = target.map(|g| g.max(top * 1e-4));
        // Au-delà de 14 dB par octave, un filtre du premier ordre ne suit plus : il abîmerait
        // les bandes voisines pour rien, la bande est déjà presque muette.
        for i in 1..BANDS {
            want[i] = want[i].max(want[i - 1] * 0.2);
        }
        let mut out = Self {
            base: want[0],
            ratios: std::array::from_fn(|i| want[i + 1] / want[i]),
        };
        if want.iter().all(|g| (g / top - 1.0).abs() < 1e-5) {
            out.ratios = [1.0; BANDS - 1];
            return out;
        }
        // Levenberg-Marquardt en décibels : chaque plateau y agit presque en proportion de son
        // rapport. L'amortissement garde une réponse sage quand la pente demandée dépasse ce que
        // des filtres du premier ordre savent faire (6 dB par octave).
        let tangent = BAND_HZ.map(|hz| (PI * hz.min(rate * 0.45) / rate).tan());
        let goal = want.map(f32::ln);
        let mut x: Bands = std::array::from_fn(|k| match k.checked_sub(1) {
            None => goal[0],
            Some(i) => out.ratios[i].ln().clamp(-MAX_LOG_RATIO, MAX_LOG_RATIO),
        });
        let (mut miss, mut slopes) = residual(&x, &goal, &tangent, rate);
        let mut damping = 1e-3_f32;
        for _ in 0..14 {
            let error: f32 = miss.iter().map(|m| m * m).sum();
            // Écart moyen de quelques millièmes de décibel : inaudible, on s'arrête.
            if error < 1e-6 {
                break;
            }
            let mut rows = [[0.0_f32; BANDS + 1]; BANDS];
            for (i, row) in rows.iter_mut().enumerate() {
                for (j, cell) in row.iter_mut().take(BANDS).enumerate() {
                    *cell = (0..BANDS).map(|b| slopes[b][i] * slopes[b][j]).sum();
                }
                row[i] += damping;
                row[BANDS] = (0..BANDS).map(|b| slopes[b][i] * miss[b]).sum();
            }
            let Some(step) = solve(rows) else {
                break;
            };
            let next: Bands = std::array::from_fn(|k| {
                let limit = if k == 0 { 20.0 } else { MAX_LOG_RATIO };
                (x[k] + step[k]).clamp(-limit, limit)
            });
            let (next_miss, next_slopes) = residual(&next, &goal, &tangent, rate);
            let next_error = next_miss.iter().map(|m| m * m).sum::<f32>();
            if next_error < error {
                (x, miss, slopes) = (next, next_miss, next_slopes);
                damping *= 0.1;
                if next_error > error * 0.98 {
                    break;
                }
            } else {
                damping *= 10.0;
            }
        }
        out.base = x[0].exp();
        out.ratios = std::array::from_fn(|i| x[i + 1].exp());
        out
    }
}

/// Écart à la cible par bande (néper), et effet de chaque réglage sur chaque bande. `x` : gain
/// de base puis rapports, en logarithme.
fn residual(x: &Bands, goal: &Bands, tangent: &Bands, rate: f32) -> (Bands, [Bands; BANDS]) {
    let mut miss = goal.map(|g| g - x[0]);
    let mut slopes = [[1.0; BANDS]; BANDS];
    for (i, ln) in x[1..].iter().enumerate() {
        let r = ln.exp();
        let pole = shelf_pole(i, r, rate);
        for b in 0..BANDS {
            let low = (tangent[b] / pole).powi(2);
            let high = r * r * low;
            miss[b] -= 0.5 * ((r * r - 1.0) * low / (1.0 + low)).ln_1p();
            slopes[b][i + 1] = 0.5 * (high / (1.0 + high) + low / (1.0 + low));
        }
    }
    (miss, slopes)
}

/// Rapport extrême d'un plateau, en néper (26 dB).
const MAX_LOG_RATIO: f32 = 3.0;

/// Résout un système linéaire (élimination de Gauss avec pivot).
fn solve(mut m: [[f32; BANDS + 1]; BANDS]) -> Option<Bands> {
    for k in 0..BANDS {
        let pivot = (k..BANDS).max_by(|a, b| m[*a][k].abs().total_cmp(&m[*b][k].abs()))?;
        if m[pivot][k].abs() < 1e-9 {
            return None;
        }
        m.swap(k, pivot);
        let lead = m[k];
        for row in m.iter_mut().skip(k + 1) {
            let f = row[k] / lead[k];
            for (x, l) in row.iter_mut().zip(lead) {
                *x -= f * l;
            }
        }
    }
    let mut out = [0.0; BANDS];
    for k in (0..BANDS).rev() {
        let known: f32 = (k + 1..BANDS).map(|i| m[k][i] * out[i]).sum();
        out[k] = (m[k][BANDS] - known) / m[k][k];
    }
    Some(out)
}

/// Banc de filtres en plateau, avec ses mémoires. Les réglages glissent vers la cible.
#[derive(Debug, Clone, Default)]
pub(crate) struct ShelfBank {
    current: ShelfGains,
    poles: [f32; BANDS - 1],
    memory: [f32; LANES],
    /// Échantillons en cours entre deux plateaux.
    line: [f32; LANES],
}

/// Plateaux calculés ensemble : le dernier ne fait que passer le son.
const LANES: usize = BANDS;

impl ShelfBank {
    /// Part directement des réglages donnés, mémoires vides.
    pub(crate) fn reset(&mut self, gains: ShelfGains, rate: f32) {
        self.current = gains;
        self.memory = [0.0; LANES];
        self.line = [0.0; LANES];
        self.update_poles(rate);
    }

    fn update_poles(&mut self, rate: f32) {
        for (i, r) in self.current.ratios.iter().enumerate() {
            let g = shelf_pole(i, *r, rate);
            self.poles[i] = g / (1.0 + g);
        }
    }

    /// Filtre `samples` sur place en glissant d'une part `slide` (0 à 1) vers `target`.
    pub(crate) fn process(
        &mut self,
        samples: &mut [f32],
        target: &ShelfGains,
        slide: f32,
        rate: f32,
    ) {
        let from = self.current.base;
        if self.current != *target {
            let toward = |a: f32, b: f32| {
                let next = a + (b - a) * slide;
                if (next - b).abs() <= 1e-4 * b.abs() {
                    b
                } else {
                    next
                }
            };
            self.current.base = toward(from, target.base);
            let mut moved = false;
            for (r, t) in self.current.ratios.iter_mut().zip(target.ratios) {
                if *r != t {
                    // En décibels : un rapport de 0,1 et un de 10 glissent pareil.
                    *r = toward(r.ln(), t.ln()).exp();
                    if (*r - t).abs() <= 1e-4 * t {
                        *r = t;
                    }
                    moved = true;
                }
            }
            if moved {
                self.update_poles(rate);
            }
        }
        #[allow(clippy::cast_precision_loss)]
        let step = (self.current.base - from) / samples.len().max(1) as f32;
        let mut gain = from;
        for s in samples.iter_mut() {
            gain += step;
            *s *= gain;
        }
        let mut poles = [0.0; LANES];
        poles[..BANDS - 1].copy_from_slice(&self.poles);
        let mut ratios = [1.0; LANES];
        ratios[..BANDS - 1].copy_from_slice(&self.current.ratios);
        let (mut memory, mut line) = (self.memory, self.line);
        // Travail à la chaîne : chaque plateau traite l'échantillon que le précédent a sorti au
        // tour d'avant. Tous avancent ainsi ensemble, en instructions vectorielles, pour un
        // retard fixe de 0,15 ms.
        for s in samples.iter_mut() {
            let out = line[BANDS - 1];
            line.copy_within(0..LANES - 1, 1);
            line[0] = *s;
            for i in 0..LANES {
                let v = (line[i] - memory[i]) * poles[i];
                let low = v + memory[i];
                memory[i] = low + v;
                line[i] = low + ratios[i] * (line[i] - low);
            }
            *s = out;
        }
        // Évite les nombres dénormalisés, très lents, dans les queues.
        let calm = |m: f32| if m.abs() < 1e-20 { 0.0 } else { m };
        self.memory = memory.map(calm);
        self.line = line.map(calm);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn measured(bank: &mut ShelfBank, gains: &ShelfGains, hz: f32, rate: f32) -> f32 {
        bank.reset(*gains, rate);
        let n = rate as usize;
        let mut s: Vec<f32> = (0..n)
            .map(|i| (2.0 * PI * hz * i as f32 / rate).sin())
            .collect();
        bank.process(&mut s, gains, 1.0, rate);
        let half = &s[n / 2..];
        (half.iter().map(|x| x * x).sum::<f32>() / half.len() as f32 * 2.0).sqrt()
    }

    #[test]
    fn shelves_hit_the_wanted_gain_in_every_band() {
        let targets: [Bands; 4] = [
            // Porte en bois : loi de masse, 6 dB par octave.
            BAND_HZ.map(|hz| 5.0 / hz),
            [1.0, 0.9, 0.7, 0.5, 0.3, 0.2, 0.1, 0.05],
            [0.05, 0.1, 0.2, 0.4, 0.5, 0.6, 0.7, 0.8],
            [0.8, 0.8, 0.75, 0.5, 0.5, 0.45, 0.4, 0.4],
        ];
        for rate in [44_100.0, 48_000.0, 96_000.0] {
            for target in &targets {
                let gains = ShelfGains::fit(target, rate);
                let mut bank = ShelfBank::default();
                for (hz, want) in BAND_HZ.iter().zip(target) {
                    let got = measured(&mut bank, &gains, *hz, rate);
                    let db = 20.0 * (got / want).log10();
                    assert!(
                        db.abs() < 1.0,
                        "{hz} Hz à {rate} : {db} dB d'écart, {target:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn steep_slopes_stay_close_and_never_ring() {
        // Air sur 300 m : plus de 6 dB par octave dans les aigus.
        let target = BAND_HZ.map(|hz| from_db(-300.0 * air_loss_db_per_meter(hz, 20.0, 50.0)));
        for rate in [44_100.0, 48_000.0, 192_000.0] {
            let gains = ShelfGains::fit(&target, rate);
            let mut bank = ShelfBank::default();
            for (hz, want) in BAND_HZ.iter().zip(target) {
                let got = measured(&mut bank, &gains, *hz, rate);
                let db = 20.0 * (got / want).log10();
                // À 8 kHz il ne reste presque rien à entendre : assez bas suffit.
                let quiet = *hz > 5000.0 && got < 0.2;
                assert!(
                    db.abs() < 3.0 || quiet,
                    "{hz} Hz à {rate} : {db} dB d'écart, {gains:?}"
                );
            }
        }
    }

    #[test]
    fn air_follows_the_iso_9613_table() {
        // ISO 9613-2, tableau 2 : 10 °C et 70 %, 20 °C et 70 % (dB/km, 63 Hz à 8 kHz).
        let table = [
            (10.0, [0.1, 0.4, 1.0, 1.9, 3.7, 9.7, 32.8, 117.0]),
            (20.0, [0.1, 0.3, 1.1, 2.8, 5.0, 9.0, 22.9, 76.6]),
        ];
        for (celsius, row) in table {
            for (hz, want) in BAND_HZ.iter().zip(row) {
                let got = air_loss_db_per_meter(*hz, celsius, 70.0) * 1000.0;
                assert!(
                    (got - want).abs() < 0.06 + want * 0.05,
                    "{celsius} °C, {hz} Hz : {got} dB/km, norme {want}"
                );
            }
        }
    }
}
