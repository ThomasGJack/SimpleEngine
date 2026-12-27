//! Les vagues une à une, et la surface qu'elles font en un point.
//!
//! La mer est une somme de quelques dizaines de vagues prises dans une réserve fixe de
//! [`TOTAL`] : fréquence, direction et place de chacune ne dépendent ni du vent ni de l'heure.
//! Quand le vent change, seules leurs hauteurs changent : aucune vague ne saute. Leurs
//! fréquences n'ont pas de multiple commun, donc la surface ne se répète jamais.

use std::f64::consts::TAU;
use std::sync::{Arc, LazyLock};

use glam::{DVec2, Vec2, Vec3, Vec4};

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

/// Vagues d'un [`Patch`], quatre par quatre : c'est ce qu'un processeur calcule d'un coup, sans
/// dépendre de ce que le compilateur devine.
const QUADS: usize = ACTIVE / 4;
type Quads = [Vec4; QUADS];

fn quads(packs: &[Pack; PACKS]) -> Quads {
    let flat = packs.as_flattened();
    std::array::from_fn(|q| Vec4::from_slice(&flat[4 * q..]))
}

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
        let (mut kx, mut kz, mut amplitude) = (self.kx, self.kz, self.amplitude);
        let mut phase = [[0.0; LANES]; PACKS];
        for (p, pack) in phase.iter_mut().enumerate().take(self.used) {
            for (l, phase) in pack.iter_mut().enumerate() {
                *phase = within_turn(self.phase_at(p, l, centre)) as f32;
            }
        }
        let coast = self.coast.as_ref().filter(|c| c.matters(centre));
        if let Some(coast) = coast {
            let felt = coast.felt(centre);
            for p in 0..self.used {
                for l in 0..LANES {
                    let bend = felt.of(self.slots[p][l]);
                    phase[p][l] += bend.late;
                    kx[p][l] += bend.turn.x;
                    kz[p][l] += bend.turn.y;
                    amplitude[p][l] *= bend.gain;
                }
            }
        }
        const TURN: f32 = 1.0 / std::f32::consts::TAU;
        let (kx, kz, amplitude) = (quads(&kx), quads(&kz), quads(&amplitude));
        let used = self.used * LANES / 4;
        let energy: f32 = (amplitude[..used].iter()).map(|a| a.dot(*a)).sum();
        let (mut pull_x, mut pull_z) = ([Vec4::ZERO; QUADS], [Vec4::ZERO; QUADS]);
        for q in 0..used {
            let size = (kx[q] * kx[q] + kz[q] * kz[q] + 1e-12).map(f32::sqrt);
            let a = amplitude[q] / size;
            pull_x[q] = kx[q] * a;
            pull_z[q] = kz[q] * a;
        }
        Patch {
            sea: self,
            centre,
            kx,
            kz,
            amplitude,
            turn: quads(&phase).map(|p| p * TURN),
            turn_x: kx.map(|k| k * TURN),
            turn_z: kz.map(|k| k * TURN),
            pull_x,
            pull_z,
            used,
            whole: amplitude[..used].iter().sum::<Vec4>().element_sum(),
            spread: (energy / 2.0).sqrt(),
            shallow: coast.is_some(),
        }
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
    kx: Quads,
    kz: Quads,
    amplitude: Quads,
    /// Phase au centre et par mètre (X et Z), en tours.
    turn: Quads,
    turn_x: Quads,
    turn_z: Quads,
    /// Largeur du va-et-vient des grains d'eau (m, X et Z).
    pull_x: Quads,
    pull_z: Quads,
    used: usize,
    /// Somme des demi-hauteurs (m).
    whole: f32,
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

/// Ce qui reste de quatre angles (en tours) une fois ôtés les tours entiers : de −1/2 à 1/2.
#[inline(always)]
fn left_over(t: Vec4) -> Vec4 {
    /// Ajouté puis retiré, il arrondit à l'entier.
    const ROUND: Vec4 = Vec4::splat(12_582_912.0);
    t - ((t + ROUND) - ROUND)
}

/// Sinus de quatre angles donnés en tours, à 3·10⁻⁴ près.
#[inline(always)]
fn sine_of(t: Vec4) -> Vec4 {
    let h = left_over(t);
    let q = h * h;
    let high = Vec4::splat(77.930_35) + q * -56.086_388;
    h * (Vec4::splat(6.278_635_5) + q * (Vec4::splat(-41.093_73) + q * high))
}

/// Sinus et cosinus de la moitié de quatre angles, donnés en tours, à un demi-tour entier près, sans
/// appel ni branche. Le sinus de l'angle est `2 s c` et son cosinus `1 − 2 s²`, à 3·10⁻⁴ près : un
/// millimètre sur une mer de 5 m.
#[inline(always)]
fn half_turn(t: Vec4) -> (Vec4, Vec4) {
    let h = left_over(t);
    let q = h * h;
    // Polynômes de sin(πh) et cos(πh) entre −1/2 et 1/2, d'erreur la plus petite possible.
    let s = h * (Vec4::splat(3.140_64) + q * (Vec4::splat(-5.136_905) + q * 2.299_546_7));
    let c = Vec4::splat(-4.933_938) + q * (Vec4::splat(4.041_283_8) + q * -1.222_127);
    (s, Vec4::splat(0.999_993_3) + q * c)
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
        if !self.shallow {
            return (self.sum(rest), 0.0);
        }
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

    /// Phase de quatre vagues en `at`, en tours.
    #[inline(always)]
    fn turns(&self, q: usize, at: Vec2) -> Vec4 {
        self.turn[q] + self.turn_x[q] * at.x + self.turn_z[q] * at.y
    }

    /// Déplacement horizontal des grains d'eau.
    fn shift(&self, at: Vec2) -> Vec2 {
        let (mut x, mut z) = (Vec4::ZERO, Vec4::ZERO);
        for q in 0..self.used.min(QUADS) {
            let sine = sine_of(self.turns(q, at));
            x -= self.pull_x[q] * sine;
            z -= self.pull_z[q] * sine;
        }
        Vec2::new(x.element_sum(), z.element_sum())
    }

    /// Somme des vagues.
    fn sum(&self, at: Vec2) -> f32 {
        let mut less = Vec4::ZERO;
        for q in 0..self.used.min(QUADS) {
            let (s, _) = half_turn(self.turns(q, at));
            less += self.amplitude[q] * s * s;
        }
        self.whole - 2.0 * less.element_sum()
    }

    /// Somme des vagues, et la même avancée d'un quart de tour.
    fn sums(&self, at: Vec2) -> (f32, f32) {
        let (mut less, mut sine) = (Vec4::ZERO, Vec4::ZERO);
        for q in 0..self.used.min(QUADS) {
            let (s, c) = half_turn(self.turns(q, at));
            let a = self.amplitude[q] * s;
            less += a * s;
            sine += a * c;
        }
        (
            self.whole - 2.0 * less.element_sum(),
            2.0 * sine.element_sum(),
        )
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
        let omegas = self.sea.omega.as_flattened();
        for q in 0..self.used {
            let (half_s, half_c) = half_turn(self.turns(q, from));
            let (s, c) = (2.0 * half_s * half_c, Vec4::ONE - 2.0 * half_s * half_s);
            for l in 0..4 {
                let (kx, kz, a) = (self.kx[q][l], self.kz[q][l], self.amplitude[q][l]);
                let k = (kx * kx + kz * kz + 1e-12).sqrt();
                // Un grain d'eau tourne en rond au large, va et vient près du fond.
                let round = a * omegas[4 * q + l];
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
            let (s, c) = half_turn(Vec4::splat(x / std::f32::consts::TAU));
            let (sine, cosine) = (2.0 * s.y * c.y, 1.0 - 2.0 * s.w * s.w);
            let alone = sine_of(Vec4::splat(x / std::f32::consts::TAU)).z;
            assert!((sine - x.sin()).abs() < 3e-4, "{x} {sine} {}", x.sin());
            assert!((alone - x.sin()).abs() < 3e-4, "{x} {alone} {}", x.sin());
            assert!((cosine - x.cos()).abs() < 3e-4, "{x} {cosine} {}", x.cos());
        }
    }
}
