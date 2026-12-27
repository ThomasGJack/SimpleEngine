//! Les vagues une à une, et la surface qu'elles font en un point.
//!
//! La mer est une somme de quelques dizaines de vagues prises dans une réserve fixe de
//! [`TOTAL`] : fréquence, direction et place de chacune ne dépendent ni du vent ni de l'heure.
//! Quand le vent change, seules leurs hauteurs changent : aucune vague ne saute. Leurs
//! fréquences n'ont pas de multiple commun, donc la surface ne se répète jamais.

use std::f64::consts::TAU;
use std::sync::{Arc, LazyLock};

use glam::{DVec2, Vec2, Vec3};

use crate::coast::{Coast, Slot};
use crate::spectrum::{SeaKey, Shape, Train, WindSea};
use crate::surf::{Form, Shore};

/// Vagues calculées à un instant.
pub const ACTIVE: usize = LANES * PACKS;
/// Vagues calculées ensemble par le processeur.
const LANES: usize = 8;
const PACKS: usize = 12;
/// Tranches de fréquence de la réserve.
const RINGS: usize = 32;
/// Directions par tranche.
const WAYS: usize = 24;
/// Vagues de la réserve.
pub const TOTAL: usize = RINGS * WAYS;
/// Fréquences de la réserve (Hz) : de la plus longue houle du large à une vague de 1,3 m.
const SLOWEST: f64 = 0.035;
const FASTEST: f64 = 1.1;

type Pack = [f32; LANES];

/// Une vague de la réserve.
#[derive(Debug, Clone, Copy)]
struct Wave {
    /// Place dans la réserve.
    id: u16,
    /// Fréquence (Hz).
    frequency: f64,
    toward: Vec2,
    phase: f64,
}

/// Nombre de [0, 1[ tiré de `n`, toujours le même.
fn draw(n: u32) -> f64 {
    let mut x = n.wrapping_mul(0x9E37_79B9) ^ 0x5EA5_1DE5;
    x = (x ^ (x >> 16)).wrapping_mul(0x85EB_CA6B);
    x = (x ^ (x >> 13)).wrapping_mul(0xC2B2_AE35);
    f64::from(x ^ (x >> 16)) / 4_294_967_296.0
}

fn ring(i: usize) -> f64 {
    SLOWEST * (FASTEST / SLOWEST).powf(i as f64 / RINGS as f64)
}

static STOCK: LazyLock<Vec<Wave>> = LazyLock::new(|| {
    let mut waves = Vec::with_capacity(TOTAL);
    for r in 0..RINGS {
        let (low, high) = (ring(r), ring(r + 1));
        for w in 0..WAYS {
            let n = (r * WAYS + w) as u32;
            // Une place par direction dans la tranche, dans le désordre : deux vagues de même
            // fréquence dessineraient un quadrillage immobile.
            let place = (w * 7 + r * 5) % WAYS;
            let u = (place as f64 + draw(3 * n)) / WAYS as f64;
            let angle = (w as f64 + draw(3 * n + 1)) * TAU / WAYS as f64;
            waves.push(Wave {
                id: n as u16,
                frequency: low * (high / low).powf(u),
                toward: Vec2::new(angle.cos() as f32, angle.sin() as f32),
                phase: draw(3 * n + 2) * TAU,
            });
        }
    }
    waves
});

/// Hauteur de chaque vague de la réserve.
#[derive(Debug, Clone, PartialEq)]
pub struct Spread {
    /// Énergie (m²) de chaque vague.
    energy: Vec<f32>,
    /// Hauteur significative (m).
    height: f32,
    /// Période du pic du train le plus fort (s).
    period: f32,
}

impl Spread {
    /// Répartit des trains de vagues dans la réserve.
    #[must_use]
    pub fn of(shapes: &[Shape]) -> Self {
        let stock = &*STOCK;
        let mut energy = vec![0.0f64; TOTAL];
        for shape in shapes.iter().filter(|s| s.energy() > 1e-8) {
            let bands: Vec<f64> = (0..RINGS)
                .map(|r| shape.sum(ring(r), ring(r + 1)))
                .collect();
            // Les vagues plus courtes que la réserve sont des rides, laissées à l'image.
            let whole = shape.sum(0.0, f64::INFINITY).max(1e-30);
            for (r, band) in bands.iter().enumerate() {
                if *band <= 0.0 {
                    continue;
                }
                let ways = r * WAYS..(r + 1) * WAYS;
                let share: Vec<f64> = stock[ways.clone()]
                    .iter()
                    .map(|w| shape.spread(w.frequency, w.toward))
                    .collect();
                let total: f64 = share.iter().sum();
                if total <= 0.0 {
                    continue;
                }
                for (slot, s) in energy[ways].iter_mut().zip(share) {
                    *slot += shape.energy() * band / whole * s / total;
                }
            }
        }
        let height = 4.0 * shapes.iter().map(Shape::energy).sum::<f64>().sqrt();
        let period = shapes
            .iter()
            .max_by(|a, b| a.energy().total_cmp(&b.energy()))
            .map_or(1.0, |s| s.train().period);
        Self {
            energy: energy.into_iter().map(|e| e as f32).collect(),
            height: height as f32,
            period: period.max(0.1),
        }
    }

    /// Mer d'un état et de houles venues de loin.
    #[must_use]
    pub fn of_key(key: &SeaKey, swells: &[Train]) -> Self {
        let mut shapes = vec![Shape::of_wind(&key.wind), Shape::of_old(key.old)];
        shapes.extend(swells.iter().copied().map(Shape::of_swell));
        Self::of(&shapes)
    }

    /// Mer du vent seule.
    #[must_use]
    pub fn of_wind(sea: &WindSea) -> Self {
        Self::of(&[Shape::of_wind(sea)])
    }

    /// Hauteur significative (m).
    #[must_use]
    pub fn height(&self) -> f32 {
        self.height
    }

    /// Entre deux mers : `t` de 0 (`self`) à 1 (`next`). Les hauteurs de vague glissent.
    #[must_use]
    pub fn toward(&self, next: &Self, t: f32) -> Self {
        let slide = |a: f32, b: f32| {
            let h = a.sqrt() + (b.sqrt() - a.sqrt()) * t;
            h * h
        };
        Self {
            energy: self
                .energy
                .iter()
                .zip(&next.energy)
                .map(|(a, b)| slide(*a, *b))
                .collect(),
            height: slide(self.height * self.height, next.height * next.height).sqrt(),
            period: self.period + (next.period - self.period) * t,
        }
    }
}

/// La mer à un instant, prête à être lue partout.
#[derive(Debug, Clone, PartialEq)]
pub struct SeaNow {
    kx: [Pack; PACKS],
    kz: [Pack; PACKS],
    amplitude: [Pack; PACKS],
    omega: [Pack; PACKS],
    /// Où lire chaque vague dans la carte de la côte.
    slots: [[Slot; LANES]; PACKS],
    /// Place dans la réserve.
    id: [[u16; LANES]; PACKS],
    /// Phase à l'origine du monde, à cet instant (rad).
    phase: [[f64; LANES]; PACKS],
    used: usize,
    /// Vent à 10 m (X, Z).
    pub wind: Vec2,
    /// Hauteur significative au large (m).
    pub height: f32,
    /// Période du pic (s).
    pub period: f32,
    /// Pulsation moyenne, pondérée par l'énergie (rad/s).
    pub middle: f32,
    /// Sens moyen de la marche (unitaire).
    pub toward: Vec2,
    /// Fond autour de la mer.
    pub coast: Option<Arc<Coast>>,
}

/// Une vague telle que la dessine la carte graphique.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Row {
    /// Place dans la réserve : la même vague la garde d'un instant à l'autre.
    pub id: u16,
    /// Nombre d'onde au large (rad/m, X et Z).
    pub number: Vec2,
    /// Demi-hauteur au large (m).
    pub amplitude: f32,
    /// Phase (rad) au point demandé, à l'instant de la mer.
    pub phase: f32,
    /// Pulsation (rad/s).
    pub omega: f32,
    /// Place dans la carte de la côte.
    pub slot: Slot,
}

/// Ce que la surface fait en un point.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Point {
    /// Hauteur au-dessus de l'eau calme (m).
    pub rise: f32,
    /// Pente (X, Z).
    pub slope: Vec2,
    /// Vitesse de l'eau à la surface (m/s).
    pub velocity: Vec3,
    /// Le mouvement s'éteint avec la profondeur comme e^(−fade·z) (1/m).
    pub fade: f32,
    /// Part de la vague qui se brise (0 à 1).
    pub breaking: f32,
}

impl SeaNow {
    /// La mer `spread` à l'instant `time` (s).
    #[must_use]
    pub fn new(spread: &Spread, wind: Vec2, time: f64, coast: Option<Arc<Coast>>) -> Self {
        let mut order: Vec<u16> = (0..TOTAL as u16).collect();
        let of = |i: &u16| spread.energy.get(usize::from(*i)).copied().unwrap_or(0.0);
        order.select_nth_unstable_by(ACTIVE, |a, b| of(b).total_cmp(&of(a)).then(a.cmp(b)));
        // La première vague laissée de côté : retirée des autres, celle qui sort de la liste
        // s'éteint au lieu de disparaître.
        let least = order.get(ACTIVE).map_or(0.0, of);
        order.truncate(ACTIVE);
        order.sort_unstable();
        let kept: f32 = order.iter().map(|i| of(i) - least).sum();
        let whole: f32 = spread.energy.iter().sum();
        let gain = if kept > 0.0 { whole / kept } else { 0.0 };
        let mut waves = Vec::with_capacity(ACTIVE);
        for i in &order {
            let energy = (of(i) - least) * gain;
            if energy > 1e-9 {
                waves.push((STOCK[usize::from(*i)], (2.0 * energy).sqrt()));
            }
        }
        Self::of_waves(&waves, spread.height, spread.period, wind, time, coast)
    }

    /// Une seule vague régulière de hauteur `height` (crête à creux), pour les bancs.
    #[must_use]
    pub fn regular(train: Train, time: f64, coast: Option<Arc<Coast>>) -> Self {
        let wave = Wave {
            id: 0,
            frequency: 1.0 / f64::from(train.period.max(0.1)),
            toward: train.toward.normalize_or(Vec2::X),
            phase: 0.0,
        };
        let waves = [(wave, train.height / 2.0)];
        Self::of_waves(&waves, train.height, train.period, Vec2::ZERO, time, coast)
    }

    fn of_waves(
        waves: &[(Wave, f32)],
        height: f32,
        period: f32,
        wind: Vec2,
        time: f64,
        coast: Option<Arc<Coast>>,
    ) -> Self {
        let mut out = Self {
            kx: [[0.0; LANES]; PACKS],
            kz: [[0.0; LANES]; PACKS],
            amplitude: [[0.0; LANES]; PACKS],
            omega: [[1.0; LANES]; PACKS],
            slots: [[Slot::default(); LANES]; PACKS],
            id: [[0; LANES]; PACKS],
            phase: [[0.0; LANES]; PACKS],
            used: waves.len().div_ceil(LANES),
            wind,
            height,
            period,
            middle: 1.0,
            toward: Vec2::X,
            coast,
        };
        let (mut energy, mut turning, mut way) = (0.0f32, 0.0f32, Vec2::ZERO);
        for (i, (wave, a)) in waves.iter().enumerate() {
            let (p, l) = (i / LANES, i % LANES);
            let omega = TAU * wave.frequency;
            let k = omega * omega / f64::from(crate::GRAVITY);
            out.kx[p][l] = (k * f64::from(wave.toward.x)) as f32;
            out.kz[p][l] = (k * f64::from(wave.toward.y)) as f32;
            out.amplitude[p][l] = *a;
            out.omega[p][l] = omega as f32;
            out.slots[p][l] = Slot::of(omega as f32, wave.toward);
            out.id[p][l] = wave.id;
            out.phase[p][l] = (wave.phase - omega * time).rem_euclid(TAU);
            energy += a * a;
            turning += a * a * omega as f32;
            way += wave.toward * a * a;
        }
        if energy > 0.0 {
            out.middle = turning / energy;
            out.toward = way.normalize_or(Vec2::X);
        }
        out
    }

    /// Longueur d'onde au large de la vague de pic (m).
    #[must_use]
    pub fn length(&self) -> f32 {
        crate::GRAVITY * self.period * self.period / std::f32::consts::TAU
    }

    /// Les vagues une à une, de la plus longue à la plus courte, vues depuis `origin` : pour la
    /// carte graphique.
    #[must_use]
    pub fn rows(&self, origin: DVec2) -> Vec<Row> {
        let mut rows = Vec::with_capacity(self.used * LANES);
        for p in 0..self.used {
            for l in 0..LANES {
                if self.amplitude[p][l] <= 0.0 {
                    continue;
                }
                rows.push(Row {
                    id: self.id[p][l],
                    number: Vec2::new(self.kx[p][l], self.kz[p][l]),
                    amplitude: self.amplitude[p][l],
                    phase: within_turn(self.phase_at(p, l, origin)) as f32,
                    omega: self.omega[p][l],
                    slot: self.slots[p][l],
                });
            }
        }
        rows
    }

    /// Phase de la vague au point `at`, fond profond. Le nombre d'onde est refait en double
    /// précision : à 100 km, un arrondi vaudrait des vagues entières.
    fn phase_at(&self, p: usize, l: usize, at: DVec2) -> f64 {
        let k = DVec2::new(f64::from(self.kx[p][l]), f64::from(self.kz[p][l]));
        self.phase[p][l] + k.dot(at)
    }

    /// La mer autour de `centre` (X, Z du monde) : à garder pour lire plusieurs points proches,
    /// comme ceux d'une coque.
    #[must_use]
    pub fn around(&self, centre: DVec2) -> Patch<'_> {
        let mut patch = Patch {
            sea: self,
            centre,
            kx: self.kx,
            kz: self.kz,
            amplitude: self.amplitude,
            phase: [[0.0; LANES]; PACKS],
            spread: 0.0,
            shallow: false,
        };
        for (p, pack) in patch.phase.iter_mut().enumerate().take(self.used) {
            for (l, phase) in pack.iter_mut().enumerate() {
                *phase = within_turn(self.phase_at(p, l, centre)) as f32;
            }
        }
        if let Some(coast) = self.coast.as_ref().filter(|c| c.matters(centre)) {
            patch.shallow = true;
            let felt = coast.felt(centre);
            for p in 0..self.used {
                for l in 0..LANES {
                    let bend = felt.of(self.slots[p][l]);
                    patch.phase[p][l] += bend.late;
                    patch.kx[p][l] += bend.turn.x;
                    patch.kz[p][l] += bend.turn.y;
                    patch.amplitude[p][l] *= bend.gain;
                }
            }
        }
        let energy: f32 = patch.amplitude[..self.used]
            .iter()
            .flatten()
            .map(|a| a * a)
            .sum();
        patch.spread = (energy / 2.0).sqrt();
        patch
    }

    /// Surface en un point.
    #[must_use]
    pub fn at(&self, p: DVec2) -> Point {
        self.around(p).point(Vec2::ZERO)
    }
}

/// La mer autour d'un point : phases et vagues déjà courbées par le fond.
#[derive(Debug, Clone)]
pub struct Patch<'a> {
    sea: &'a SeaNow,
    centre: DVec2,
    kx: [Pack; PACKS],
    kz: [Pack; PACKS],
    amplitude: [Pack; PACKS],
    phase: [Pack; PACKS],
    /// Écart type de la hauteur ici (m), avant déferlement.
    spread: f32,
    shallow: bool,
}

/// Le même angle, entre −π et π, sans appel ni branche.
#[inline]
fn within_turn(x: f64) -> f64 {
    const ROUND: f64 = 6_755_399_441_055_744.0;
    let turns = (x * (1.0 / TAU) + ROUND) - ROUND;
    x - turns * TAU
}

/// Sinus et cosinus de huit angles (rad), à 2·10⁻⁵ près sur dix tours, sans appel ni branche.
#[inline]
fn sin_cos(x: &Pack) -> (Pack, Pack) {
    const TURN: f32 = 1.0 / std::f32::consts::TAU;
    /// Ajouté puis retiré, il arrondit à l'entier.
    const ROUND: f32 = 12_582_912.0;
    let (mut s, mut c) = ([0.0; LANES], [0.0; LANES]);
    for l in 0..LANES {
        let t = x[l] * TURN;
        // Moitié de l'angle, dans [−π/2, π/2].
        let h = (t - ((t + ROUND) - ROUND)) * std::f32::consts::PI;
        let q = h * h;
        let half_s = h
            * (1.0
                + q * (-0.166_666_67 + q * (0.008_333_33 + q * (-0.000_198_409 + q * 2.752_6e-6))));
        let half_c = 1.0
            + q * (-0.5
                + q * (0.041_666_67 + q * (-0.001_388_889 + q * (2.480_16e-5 + q * -2.755_7e-7))));
        s[l] = 2.0 * half_s * half_c;
        c[l] = 1.0 - 2.0 * half_s * half_s;
    }
    (s, c)
}

fn total(sums: &Pack) -> f32 {
    sums.iter().sum()
}

impl Patch<'_> {
    /// Hauteur au-dessus de l'eau calme (m) à `from` mètres (X, Z) du centre.
    #[must_use]
    pub fn height(&self, from: Vec2) -> f32 {
        self.level(from).0
    }

    /// Hauteur (m) au-dessus de l'eau calme, part de la vague qui se brise et profondeur d'eau
    /// calme (m) : ce que demandent les embruns, sans les pentes ni les vitesses.
    #[must_use]
    pub fn crest(&self, from: Vec2) -> (f32, f32, f32) {
        let (rise, breaking) = self.level(from);
        (rise, breaking, self.form(from).depth())
    }

    /// Hauteur et part qui se brise.
    fn level(&self, from: Vec2) -> (f32, f32) {
        let form = self.form(from);
        // La surface est tirée vers ses crêtes : le point au repos qui arrive ici est un peu
        // plus loin.
        let rest = from - self.shift(from) * form.loose();
        let (cosine, sine) = self.sums(rest);
        form.surface(cosine, sine)
    }

    /// Loi de la surface à cet endroit.
    fn form(&self, from: Vec2) -> Form {
        let shore = match (&self.sea.coast, self.shallow) {
            (Some(coast), true) => coast.ground(self.centre + from.as_dvec2()),
            _ => Shore::DEEP,
        };
        Form::new(self.sea, shore, self.spread)
    }

    /// Déplacement horizontal des grains d'eau.
    fn shift(&self, at: Vec2) -> Vec2 {
        let (mut x, mut z) = ([0.0f32; LANES], [0.0f32; LANES]);
        for p in 0..self.sea.used {
            let mut turn = [0.0; LANES];
            for l in 0..LANES {
                turn[l] = self.phase[p][l] + self.kx[p][l] * at.x + self.kz[p][l] * at.y;
            }
            let (s, _) = sin_cos(&turn);
            for l in 0..LANES {
                let (kx, kz) = (self.kx[p][l], self.kz[p][l]);
                let size = (kx * kx + kz * kz + 1e-12).sqrt();
                let a = self.amplitude[p][l] * s[l] / size;
                x[l] -= kx * a;
                z[l] -= kz * a;
            }
        }
        Vec2::new(total(&x), total(&z))
    }

    /// Somme des vagues, et la même avancée d'un quart de tour.
    fn sums(&self, at: Vec2) -> (f32, f32) {
        let (mut cosine, mut sine) = ([0.0f32; LANES], [0.0f32; LANES]);
        for p in 0..self.sea.used {
            let mut turn = [0.0; LANES];
            for l in 0..LANES {
                turn[l] = self.phase[p][l] + self.kx[p][l] * at.x + self.kz[p][l] * at.y;
            }
            let (s, c) = sin_cos(&turn);
            for l in 0..LANES {
                cosine[l] += self.amplitude[p][l] * c[l];
                sine[l] += self.amplitude[p][l] * s[l];
            }
        }
        (total(&cosine), total(&sine))
    }

    /// Tout ce que la surface fait à `from` mètres du centre.
    #[must_use]
    pub fn point(&self, from: Vec2) -> Point {
        const E: f32 = 0.1;
        let (rise, breaking) = self.level(from);
        let slope = Vec2::new(
            self.level(from + Vec2::X * E).0 - self.level(from - Vec2::X * E).0,
            self.level(from + Vec2::Y * E).0 - self.level(from - Vec2::Y * E).0,
        ) / (2.0 * E);
        let form = self.form(from);
        let depth = form.depth().max(0.05);
        let mut velocity = Vec3::ZERO;
        let (mut energy, mut number) = (1e-9, 0.0);
        for p in 0..self.sea.used {
            let mut turn = [0.0; LANES];
            for l in 0..LANES {
                turn[l] = self.phase[p][l] + self.kx[p][l] * from.x + self.kz[p][l] * from.y;
            }
            let (s, c) = sin_cos(&turn);
            for l in 0..LANES {
                let (kx, kz, a) = (self.kx[p][l], self.kz[p][l], self.amplitude[p][l]);
                let k = (kx * kx + kz * kz + 1e-12).sqrt();
                // Un grain d'eau tourne en rond au large, va et vient près du fond.
                let round = a * self.sea.omega[p][l];
                let flat = round * c[l] / (k * depth).tanh().max(1e-3) / k;
                velocity += Vec3::new(kx * flat, round * s[l], kz * flat);
                energy += a * a;
                number += a * a * k;
            }
        }
        let (scale, push) = form.motion(breaking);
        velocity *= scale;
        let crest = (rise / form.crest()).clamp(0.0, 1.0);
        velocity += Vec3::new(self.sea.toward.x, 0.0, self.sea.toward.y) * push * crest;
        Point {
            rise,
            slope,
            velocity,
            fade: number / energy,
            breaking,
        }
    }

    /// Écart type de la hauteur avant déferlement (m).
    #[must_use]
    pub fn deviation(&self) -> f32 {
        self.spread
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fast_sine_is_a_sine() {
        for i in -4000..4000 {
            let x = i as f32 * 0.0131;
            let (s, c) = sin_cos(&[x; LANES]);
            assert!((s[3] - x.sin()).abs() < 2e-5, "{x} {} {}", s[3], x.sin());
            assert!((c[5] - x.cos()).abs() < 2e-5, "{x} {} {}", c[5], x.cos());
        }
    }
}
