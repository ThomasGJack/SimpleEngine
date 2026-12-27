//! Écoute au casque : filtres d'oreille (HRTF) mesurés sur le mannequin KEMAR du MIT
//! (Bill Gardner et Keith Martin, MIT Media Lab, 1994), phase 129.
//!
//! La table livrée (`data/kemar.sehrtf`, préparée par `tools/audio/hrtf_kemar.py`) donne pour
//! 710 directions le module du filtre et le retard d'arrivée de l'oreille gauche ; la droite
//! est son miroir. Pour chaque fréquence de sortie on en tire une grille de filtres courts à
//! phase minimale, interpolés entre directions voisines. Le retard entre les oreilles est
//! appliqué à part, au dixième d'échantillon près.

use std::collections::HashMap;
use std::f32::consts::{PI, TAU};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use glam::Vec3;

const DATA: &[u8] = include_bytes!("../data/kemar.sehrtf");
const MAGIC: &[u8] = b"SEHRTF1\0";
/// Longueur des filtres à 48 kHz (proportionnelle à la fréquence de sortie).
const TAPS_AT_48K: f32 = 64.0;
pub(crate) const MAX_TAPS: usize = 128;
const FFT: usize = 1024;
/// Pas de la grille (degrés).
const GRID_STEP: f32 = 5.0;
const AZIMUTHS: usize = 72;
/// Plus basse élévation mesurée.
const LOWEST: f32 = -40.0;
const ELEVATIONS: usize = 27;
/// Retard ajouté aux deux oreilles pour qu'aucun ne soit négatif (s).
pub(crate) const EAR_LEAD: f32 = 200e-6;
/// Plus grand retard d'une oreille, avance comprise (s).
pub(crate) const MAX_EAR_DELAY: f32 = 850e-6;

/// Une mesure.
struct Entry {
    azimuth: f32,
    delay: f32,
    db: Vec<f32>,
}

/// Mesures rangées par élévation croissante.
struct Table {
    rows: Vec<(f32, Vec<Entry>)>,
    max_hz: f32,
}

fn table() -> &'static Table {
    static TABLE: OnceLock<Table> = OnceLock::new();
    // Le fichier est compilé dans le moteur : s'il était abîmé, un test le dirait, et le son
    // retomberait sur une table vide (aucun effet de tête).
    TABLE.get_or_init(|| {
        read_table(DATA).unwrap_or(Table {
            rows: Vec::new(),
            max_hz: 0.0,
        })
    })
}

fn read_table(data: &[u8]) -> Option<Table> {
    let mut rest = data.strip_prefix(MAGIC)?;
    let mut word = || -> Option<[u8; 4]> {
        let (head, tail) = rest.split_first_chunk::<4>()?;
        rest = tail;
        Some(*head)
    };
    let count = u32::from_le_bytes(word()?) as usize;
    let points = u32::from_le_bytes(word()?) as usize;
    let max_hz = f32::from_le_bytes(word()?);
    let mut rows: Vec<(f32, Vec<Entry>)> = Vec::new();
    let size = 12 + points;
    if points < 2 || rest.len() != count * size {
        return None;
    }
    for record in rest.chunks_exact(size) {
        let number = |at: usize| -> Option<f32> {
            Some(f32::from_le_bytes(record.get(at..at + 4)?.try_into().ok()?))
        };
        let elevation = number(4)?.round();
        let entry = Entry {
            azimuth: number(0)?.rem_euclid(360.0),
            delay: number(8)? * 1e-6 + EAR_LEAD,
            db: record[12..]
                .iter()
                .map(|b| f32::from(*b) / 2.0 - 90.0)
                .collect(),
        };
        match rows.iter_mut().find(|(e, _)| *e == elevation) {
            Some((_, row)) => row.push(entry),
            None => rows.push((elevation, vec![entry])),
        }
    }
    rows.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (_, row) in &mut rows {
        row.sort_by(|a, b| a.azimuth.total_cmp(&b.azimuth));
    }
    Some(Table { rows, max_hz })
}

impl Table {
    /// Retard (s) et module (dB) de l'oreille gauche dans une direction, interpolés entre les
    /// quatre mesures voisines. Sous la plus basse mesure, elle est gardée telle quelle.
    fn left_ear(&self, azimuth: f32, elevation: f32) -> Option<(f32, Vec<f32>)> {
        let first = self.rows.first()?;
        let last = self.rows.last()?;
        let elevation = elevation.clamp(first.0, last.0);
        let above = self.rows.iter().position(|(e, _)| *e >= elevation)?.max(1);
        let (low, high) = (&self.rows[above - 1], &self.rows[above]);
        let t = (elevation - low.0) / (high.0 - low.0);
        let mut delay = 0.0;
        let mut db = vec![0.0; first.1.first()?.db.len()];
        for (row, weight) in [(&low.1, 1.0 - t), (&high.1, t)] {
            if weight <= 0.0 {
                continue;
            }
            let azimuth = azimuth.rem_euclid(360.0);
            let next = row.iter().position(|e| e.azimuth > azimuth).unwrap_or(0);
            let before = &row[(next + row.len() - 1) % row.len()];
            let after = &row[next];
            let span = (after.azimuth - before.azimuth).rem_euclid(360.0);
            let along = (azimuth - before.azimuth).rem_euclid(360.0);
            let s = if span > 0.0 { along / span } else { 0.0 };
            for (entry, share) in [(before, 1.0 - s), (after, s)] {
                delay += entry.delay * weight * share;
                for (out, v) in db.iter_mut().zip(&entry.db) {
                    *out += v * weight * share;
                }
            }
        }
        Some((delay, db))
    }
}

/// Azimut (degrés, positif à droite) et élévation d'une direction dans le repère de la tête :
/// x à droite, y en haut, z devant.
pub(crate) fn angles(direction: Vec3) -> (f32, f32) {
    let d = direction.normalize_or(Vec3::Z);
    (
        d.x.atan2(d.z).to_degrees(),
        d.y.clamp(-1.0, 1.0).asin().to_degrees(),
    )
}

/// Réponse des deux oreilles dans une direction, d'après la table : retards (s) et modules
/// (dB) aux fréquences demandées. Sert de gabarit aux vérifications.
pub(crate) fn reference(
    azimuth: f32,
    elevation: f32,
    hz: &[f32],
) -> Option<([f32; 2], [Vec<f32>; 2])> {
    let table = table();
    let (left_delay, left) = table.left_ear(azimuth, elevation)?;
    let (right_delay, right) = table.left_ear(-azimuth, elevation)?;
    let pick = |db: &[f32]| {
        hz.iter()
            .map(|f| lerp_table(db, f / table.max_hz))
            .collect::<Vec<_>>()
    };
    Some(([left_delay, right_delay], [pick(&left), pick(&right)]))
}

/// Lit un tableau régulier à la position `x` (0 = début, 1 = fin).
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]
fn lerp_table(values: &[f32], x: f32) -> f32 {
    let p = x.clamp(0.0, 1.0) * (values.len() - 1) as f32;
    let i = (p as usize).min(values.len() - 2);
    values[i] + (values[i + 1] - values[i]) * (p - i as f32)
}

/// Transformée de Fourier rapide sur place (longueur puissance de deux).
pub(crate) fn fft(re: &mut [f32], im: &mut [f32], inverse: bool) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut size = 2;
    while size <= n {
        #[allow(clippy::cast_precision_loss)]
        let angle = if inverse { TAU } else { -TAU } as f64 / size as f64;
        let half = size / 2;
        for k in 0..half {
            #[allow(clippy::cast_precision_loss)]
            let (sin, cos) = (angle * k as f64).sin_cos();
            let (sin, cos) = (sin as f32, cos as f32);
            for start in (k..n).step_by(size) {
                let other = start + half;
                let (tr, ti) = (
                    re[other] * cos - im[other] * sin,
                    re[other] * sin + im[other] * cos,
                );
                re[other] = re[start] - tr;
                im[other] = im[start] - ti;
                re[start] += tr;
                im[start] += ti;
            }
        }
        size *= 2;
    }
    if inverse {
        #[allow(clippy::cast_precision_loss)]
        let scale = 1.0 / n as f32;
        for v in re.iter_mut().chain(im.iter_mut()) {
            *v *= scale;
        }
    }
}

/// Filtre à phase minimale de module `db` (tableau régulier de 0 à `max_hz`), par le cepstre.
#[allow(clippy::cast_precision_loss)]
fn minimum_phase(db: &[f32], max_hz: f32, rate: f32, taps: usize) -> Vec<f32> {
    let mut re = vec![0.0_f32; FFT];
    let mut im = vec![0.0_f32; FFT];
    for i in 0..=FFT / 2 {
        let hz = i as f32 * rate / FFT as f32;
        let ln = lerp_table(db, hz / max_hz) * (10_f32.ln() / 20.0);
        re[i] = ln;
        re[(FFT - i) % FFT] = ln;
    }
    fft(&mut re, &mut im, true);
    im.fill(0.0);
    // Replie la partie anticausale du cepstre.
    for v in &mut re[1..FFT / 2] {
        *v *= 2.0;
    }
    re[FFT / 2 + 1..].fill(0.0);
    fft(&mut re, &mut im, false);
    for (r, i) in re.iter_mut().zip(im.iter_mut()) {
        let gain = r.exp();
        let (sin, cos) = i.sin_cos();
        (*r, *i) = (gain * cos, gain * sin);
    }
    fft(&mut re, &mut im, true);
    // Fenêtre douce sur le dernier quart.
    let fade = taps / 4;
    (0..taps)
        .map(|i| {
            let left = taps - i;
            let w = if left >= fade {
                1.0
            } else {
                0.5 - 0.5 * (PI * left as f32 / fade as f32).cos()
            };
            re[i] * w
        })
        .collect()
}

/// Grille de filtres prête pour une fréquence de sortie.
pub(crate) struct Filters {
    pub taps: usize,
    /// `[élévation][azimut][taps]` de l'oreille gauche, à la suite. Chaque filtre est rangé à
    /// l'envers, prêt à être multiplié par le son du plus ancien au plus récent.
    left: Vec<f32>,
    delays: Vec<f32>,
}

/// Filtres et retards des deux oreilles pour une direction.
#[derive(Clone)]
pub(crate) struct EarPair {
    pub taps: [[f32; MAX_TAPS]; 2],
    /// Retards (s).
    pub delays: [f32; 2],
}

impl Default for EarPair {
    fn default() -> Self {
        Self {
            taps: [[0.0; MAX_TAPS]; 2],
            delays: [0.0; 2],
        }
    }
}

impl Filters {
    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss
    )]
    fn build(rate: u32) -> Self {
        let table = table();
        let rate = rate as f32;
        let taps = ((TAPS_AT_48K * rate / 48_000.0) as usize).clamp(32, MAX_TAPS);
        let mut left = Vec::with_capacity(ELEVATIONS * AZIMUTHS * taps);
        let mut delays = Vec::with_capacity(ELEVATIONS * AZIMUTHS);
        for e in 0..ELEVATIONS {
            for a in 0..AZIMUTHS {
                let elevation = LOWEST + e as f32 * GRID_STEP;
                match table.left_ear(a as f32 * GRID_STEP, elevation) {
                    Some((delay, db)) => {
                        left.extend(minimum_phase(&db, table.max_hz, rate, taps).iter().rev());
                        delays.push(delay);
                    }
                    None => {
                        left.extend(std::iter::repeat_n(0.0, taps - 1));
                        left.push(1.0);
                        delays.push(EAR_LEAD);
                    }
                }
            }
        }
        Self { taps, left, delays }
    }

    /// Filtres prêts pour `rate`, calculés une fois par fréquence.
    pub(crate) fn get(rate: u32) -> Arc<Self> {
        let mut cache = cache().lock().unwrap_or_else(PoisonError::into_inner);
        cache
            .entry(rate)
            .or_insert_with(|| Arc::new(Self::build(rate)))
            .clone()
    }

    /// Comme [`Self::get`] mais n'attend jamais : pour le fil audio. S'ils ne sont pas prêts,
    /// un autre fil les prépare.
    pub(crate) fn try_get(rate: u32) -> Option<Arc<Self>> {
        if let Ok(cache) = cache().try_lock()
            && let Some(found) = cache.get(&rate)
        {
            return Some(found.clone());
        }
        static BUILDING: Mutex<Vec<u32>> = Mutex::new(Vec::new());
        if let Ok(mut building) = BUILDING.try_lock()
            && !building.contains(&rate)
        {
            building.push(rate);
            let build = move || {
                Self::get(rate);
                BUILDING
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .retain(|r| *r != rate);
            };
            // Sans fil (navigateur) : le son attend ses filtres une fois.
            if std::thread::Builder::new().spawn(build).is_err() {
                drop(building);
                build();
            }
        }
        None
    }

    /// Écrit dans `out` les filtres de `direction` (repère de la tête).
    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss
    )]
    pub(crate) fn lookup(&self, direction: Vec3, out: &mut EarPair) {
        let (azimuth, elevation) = angles(direction);
        for (ear, sign) in [(0, 1.0), (1, -1.0)] {
            let taps = &mut out.taps[ear][..self.taps];
            taps.fill(0.0);
            let mut delay = 0.0;
            let a = (azimuth * sign).rem_euclid(360.0) / GRID_STEP;
            let e = ((elevation - LOWEST) / GRID_STEP).clamp(0.0, (ELEVATIONS - 1) as f32);
            let (a0, e0) = (a as usize, (e as usize).min(ELEVATIONS - 2));
            let (ta, te) = (a - a0 as f32, e - e0 as f32);
            for (row, we) in [(e0, 1.0 - te), (e0 + 1, te)] {
                for (col, wa) in [(a0, 1.0 - ta), (a0 + 1, ta)] {
                    let w = we * wa;
                    if w <= 0.0 {
                        continue;
                    }
                    let cell = row * AZIMUTHS + col % AZIMUTHS;
                    delay += self.delays[cell] * w;
                    let from = &self.left[cell * self.taps..][..self.taps];
                    for (t, f) in taps.iter_mut().zip(from) {
                        *t += f * w;
                    }
                }
            }
            out.delays[ear] = delay;
        }
    }
}

fn cache() -> &'static Mutex<HashMap<u32, Arc<Filters>>> {
    static CACHE: OnceLock<Mutex<HashMap<u32, Arc<Filters>>>> = OnceLock::new();
    CACHE.get_or_init(Mutex::default)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shipped_table_is_complete() {
        let t = read_table(DATA).unwrap();
        assert_eq!(t.rows.iter().map(|(_, r)| r.len()).sum::<usize>(), 710);
        assert_eq!(t.rows.first().unwrap().0, LOWEST);
        assert_eq!(t.rows.last().unwrap().0, 90.0);
        assert!(read_table(&DATA[..DATA.len() - 1]).is_none());
        for (_, row) in &t.rows {
            for e in row {
                assert!((0.0..MAX_EAR_DELAY).contains(&e.delay), "{}", e.delay);
            }
        }
    }

    #[test]
    fn short_filters_keep_the_measured_response() {
        let hz: Vec<f32> = (0..60).map(|i| 400.0 * 1.06_f32.powi(i)).collect();
        for rate in [44_100_u32, 48_000, 96_000] {
            let filters = Filters::get(rate);
            let mut pair = EarPair::default();
            let (mut worst, mut sum, mut count) = (0.0_f32, 0.0, 0.0);
            for (az, el) in [
                (0.0, 0.0),
                (180.0, 0.0),
                (90.0, 0.0),
                (-35.0, 30.0),
                (140.0, -20.0),
            ] {
                let (a, e) = (f32::to_radians(az), f32::to_radians(el));
                filters.lookup(
                    Vec3::new(a.sin() * e.cos(), e.sin(), a.cos() * e.cos()),
                    &mut pair,
                );
                let (_, want) = reference(az, el, &hz).unwrap();
                for ear in 0..2 {
                    for (f, w) in hz.iter().zip(&want[ear]) {
                        let (mut re, mut im) = (0.0, 0.0);
                        for (n, t) in pair.taps[ear][..filters.taps].iter().rev().enumerate() {
                            let (s, c) = (TAU * f * n as f32 / rate as f32).sin_cos();
                            re += t * c;
                            im -= t * s;
                        }
                        // Au fond d'un creux l'oreille n'entend plus rien : on ne le compare pas.
                        if *w > -18.0 {
                            let miss = (10.0 * (re * re + im * im).log10() - w).abs();
                            worst = worst.max(miss);
                            sum += miss;
                            count += 1.0;
                        }
                    }
                }
            }
            assert!(
                worst < 4.0 && sum / count < 0.7,
                "{rate} Hz : pire {worst} dB, moyenne {}",
                sum / count
            );
        }
    }
}
