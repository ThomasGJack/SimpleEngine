//! Résistance de vagues d'une carène, par l'intégrale de Michell (1898) : chaque facette pousse ou
//! aspire l'eau selon sa pente, et la résistance est l'énergie que les vagues emportent. La théorie
//! suppose une coque mince ; ce qu'une vraie coque en fait vient des bassins ([`TANK`]). Deux coques côte à côte mêlent leurs vagues, comme en vrai.

use glam::Vec3;

use super::hull::HullForm;
use super::{Machine, WATER_DENSITY};
use crate::physics::GRAVITY;

/// Tranches en long et en profondeur.
const LONG: usize = 64;
const DEEP: usize = 10;
/// Nombres de Froude du tableau : de `FIRST` à `FIRST + STEP × (SPEEDS − 1)`.
const SPEEDS: usize = 40;
const FIRST: f32 = 0.1;
const STEP: f32 = 0.025;
/// Une facette plus en travers que cela, à l'arrière, est un tableau : l'eau s'en décolle.
const FLAT: f32 = 0.9;

/// Part des vagues de Michell que mesure le bassin de Delft, tous les 0,025 de Froude depuis 0,125 :
/// médiane de 11 des 22 carènes de voilier de la série (Gerritsma et autres, UCI « Yacht
/// Hydrodynamics », doi:10.24432/C5XG7R, CC BY 4.0). Les 11 autres jugent.
const TANK: [f32; 14] = [
    0.74, 0.82, 0.72, 0.54, 0.43, 0.37, 0.34, 0.34, 0.29, 0.26, 0.27, 0.31, 0.38, 0.46,
];
/// Longueur sur largeur de ces carènes, et ce qu'une coque plus fine en garde : la théorie suppose
/// une coque mince, et la carène de Wigley (dix fois plus longue que large) la suit au bassin.
const TANK_SLENDER: f32 = 3.15;
const SLENDER_POWER: f32 = 1.3;
/// Largeur de la fenêtre (Froude) qui adoucit les creux et les bosses de la théorie, que l'eau
/// réelle montre à peine.
const SMOOTH: f32 = 0.04;

/// Part des vagues de Michell que fait une vraie coque. `slender` : longueur sur largeur ; `block` :
/// volume immergé en part de sa boîte. Une carène pleine ne fait presque rien jusqu'à 0,2, comme
/// les pétroliers.
fn measured_part(froude: f32, slender: f32, block: f32) -> f32 {
    let at = ((froude - 0.125) / 0.025).clamp(0.0, (TANK.len() - 1) as f32);
    let i = (at as usize).min(TANK.len() - 2);
    let tank = TANK[i] + (TANK[i + 1] - TANK[i]) * (at - i as f32);
    let thin = (tank * (slender / TANK_SLENDER).powf(SLENDER_POWER)).min(1.0);
    let full = thin * ((froude - 0.2) / 0.1).clamp(0.0, 1.0);
    let t = ((block - 0.6) / 0.15).clamp(0.0, 1.0);
    thin + (full - thin) * t
}

/// Résistance de vagues selon la vitesse, calculée une fois à l'assemblage.
#[derive(Debug, Clone, PartialEq)]
pub struct WaveDrag {
    /// Longueur à la flottaison (m).
    length: f32,
    /// Aire équivalente (m²) : résistance ÷ ½ ρ V².
    areas: [f32; SPEEDS],
}

/// Débits d'une coque, rangés par place et par profondeur.
struct Sources {
    /// Écart au plan de symétrie (m).
    side: f64,
    flux: Vec<[f64; DEEP]>,
}

impl WaveDrag {
    fn of(hulls: &[Sources], length: f32, bottom: f32, slender: f32, block: f32) -> Self {
        let froude = |i: usize| FIRST + STEP * i as f32;
        let thin: [f32; SPEEDS] = std::array::from_fn(|i| {
            radiated(
                hulls,
                f64::from(froude(i)),
                f64::from(length),
                f64::from(bottom),
            ) as f32
        });
        let areas = std::array::from_fn(|i| {
            let (mut sum, mut all) = (0.0, 0.0);
            for (j, area) in thin.iter().enumerate() {
                let near = (-0.5 * ((froude(j) - froude(i)) / SMOOTH).powi(2)).exp();
                sum += area * near;
                all += near;
            }
            sum / all * measured_part(froude(i), slender, block)
        });
        Self { length, areas }
    }

    /// Aire équivalente (m²) à la vitesse `speed` (m/s).
    #[must_use]
    pub fn area(&self, speed: f32) -> f32 {
        let at = (speed.abs() / (GRAVITY * self.length).sqrt() - FIRST) / STEP;
        if at <= 0.0 {
            // Plus lentement, les vagues s'éteignent très vite.
            return self.areas[0] * (1.0 + at * STEP / FIRST).max(0.0).powi(4);
        }
        let last = SPEEDS - 1;
        if at >= last as f32 {
            // Loin devant sa vague, la coque en fait de moins en moins.
            return self.areas[last] * (last as f32 / at).powi(2);
        }
        let i = at as usize;
        self.areas[i] + (self.areas[i + 1] - self.areas[i]) * at.fract()
    }

    /// Résistance (N) à la vitesse `speed` (m/s).
    #[must_use]
    pub fn force(&self, speed: f32) -> f32 {
        0.5 * WATER_DENSITY * speed * speed * self.area(speed)
    }
}

impl Machine {
    /// Vagues que font les coques, l'eau à `level` m au-dessus du centre de gravité.
    pub(super) fn wave_drag(&self, level: f32) -> WaveDrag {
        let mut ends = (f32::MAX, f32::MIN);
        let (mut bottom, mut beam) = (0.0f32, 0.0f32);
        for (at, _, h) in self.hulls() {
            let mut sides = (f32::MAX, f32::MIN);
            h.form.under(level - at.y, |corners, _| {
                for p in corners {
                    ends = (ends.0.min(p.z + at.z), ends.1.max(p.z + at.z));
                    sides = (sides.0.min(p.x), sides.1.max(p.x));
                    bottom = bottom.max(level - at.y - p.y);
                }
            });
            beam = beam.max(sides.1 - sides.0);
        }
        let length = (ends.1 - ends.0).max(0.1);
        let hulls: Vec<Sources> = self
            .hulls()
            .map(|(at, _, h)| {
                Sources::of(
                    &h.form,
                    level - at.y,
                    at,
                    (ends.0, length),
                    bottom.max(1e-3),
                )
            })
            .collect();
        let block = self.wet(glam::Quat::IDENTITY, level).volume
            / (length * beam * bottom * hulls.len() as f32).max(1e-6);
        let slender = length / beam.max(1e-3);
        WaveDrag::of(&hulls, length, bottom, slender, block)
    }
}

impl HullForm {
    /// Facettes sous le niveau `level` : coins et normale × aire.
    fn under(&self, level: f32, mut each: impl FnMut([Vec3; 3], Vec3)) {
        let depth: Vec<f32> = self.points.iter().map(|p| level - p.y).collect();
        self.wetted(&depth, |f| each(f.corners, f.normal));
    }
}

impl Sources {
    fn of(form: &HullForm, level: f32, at: Vec3, (bow, length): (f32, f32), bottom: f32) -> Self {
        let mut flux = vec![[0.0; DEEP]; LONG];
        form.under(level, |corners, normal| {
            // L'avant regarde vers −Z.
            if normal.z > FLAT * normal.length() {
                return;
            }
            split(
                corners,
                length / LONG as f32,
                bottom / DEEP as f32,
                &mut |p, share| {
                    // Partagé entre les deux tranches voisines : rien ne saute d'une case à l'autre.
                    let x = ((p.z + at.z - bow) / length * LONG as f32 - 0.5)
                        .clamp(0.0, LONG as f32 - 1.0);
                    let y =
                        ((level - p.y) / bottom * DEEP as f32 - 0.5).clamp(0.0, DEEP as f32 - 1.0);
                    let (i, j) = ((x as usize).min(LONG - 2), (y as usize).min(DEEP - 2));
                    let (s, t) = (x - i as f32, y - j as f32);
                    let amount = -normal.z * share;
                    for (k, a) in [(i, 1.0 - s), (i + 1, s)] {
                        for (l, b) in [(j, 1.0 - t), (j + 1, t)] {
                            flux[k][l] += f64::from(amount * a * b);
                        }
                    }
                },
            );
        });
        Self {
            side: f64::from(at.x),
            flux,
        }
    }
}

/// Découpe un triangle jusqu'à ce qu'il tienne dans une tranche ; `each` : centre et part.
fn split(corners: [Vec3; 3], long: f32, deep: f32, each: &mut impl FnMut(Vec3, f32)) {
    fn go(p: [Vec3; 3], share: f32, unit: Vec3, left: u32, each: &mut impl FnMut(Vec3, f32)) {
        let size = |a: Vec3, b: Vec3| ((a - b) * unit).abs().max_element();
        let sides = [size(p[0], p[1]), size(p[1], p[2]), size(p[2], p[0])];
        let i = (0..3).fold(0, |m, i| if sides[i] > sides[m] { i } else { m });
        if left == 0 || sides[i] <= 1.0 {
            return each((p[0] + p[1] + p[2]) / 3.0, share);
        }
        let (a, b, c) = (p[i], p[(i + 1) % 3], p[(i + 2) % 3]);
        let middle = 0.5 * (a + b);
        go([a, middle, c], 0.5 * share, unit, left - 1, each);
        go([middle, b, c], 0.5 * share, unit, left - 1, each);
    }
    let unit = Vec3::new(0.0, 1.0 / deep, 1.0 / long);
    go(corners, 1.0, unit, 14, each);
}

/// Aire équivalente (m²) des vagues emportées au nombre de Froude `froude`.
fn radiated(hulls: &[Sources], froude: f64, length: f64, bottom: f64) -> f64 {
    // Nombre d'onde de la vague qui suit la coque.
    let k = 1.0 / (froude * froude * length);
    let step = length / LONG as f64;
    const RAYS: usize = 128;
    const WIDE: f64 = 3.0;
    let mut sum = 0.0;
    for ray in 0..RAYS {
        // Direction de la vague : cosh u = 1 ÷ cos θ, des deux bords.
        let u = WIDE * (2.0 * (ray as f64 + 0.5) / RAYS as f64 - 1.0);
        let (long, wide) = (k * u.cosh(), k * u.cosh() * u.sinh());
        let fade: [f64; DEEP] = std::array::from_fn(|j| {
            (-long * u.cosh() * bottom * (j as f64 + 0.5) / DEEP as f64).exp()
        });
        let turn = (long * step).sin_cos();
        let (mut re, mut im) = (0.0, 0.0);
        for hull in hulls {
            let (mut s, mut c) = (wide * hull.side).sin_cos();
            for slice in &hull.flux {
                let a: f64 = slice.iter().zip(&fade).map(|(m, f)| m * f).sum();
                re += a * c;
                im += a * s;
                (s, c) = (s * turn.1 + c * turn.0, c * turn.1 - s * turn.0);
            }
        }
        sum += (re * re + im * im) * u.cosh().powi(2);
    }
    // R = ρ g² ÷ (2π V²) ∫ |A|² cosh² u du, divisé par ½ ρ V².
    sum * (2.0 * WIDE / RAYS as f64) * k * k / std::f64::consts::PI
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Carène de Wigley (L/B = 10, B/T = 1,6), l'étalon des bassins.
    fn wigley() -> Sources {
        let (l, half, t) = (1.0f64, 0.05, 0.0625);
        let mut flux = vec![[0.0; DEEP]; LONG];
        for (i, slice) in flux.iter_mut().enumerate() {
            let x = 2.0 * (i as f64 + 0.5) / LONG as f64 - 1.0;
            for (j, m) in slice.iter_mut().enumerate() {
                let z = (j as f64 + 0.5) / DEEP as f64;
                // Pente de la demi-largeur, des deux bords, par la surface de la case.
                let slope = -4.0 * x * half / l * (1.0 - z * z);
                *m = 2.0 * slope * (l / LONG as f64) * (t / DEEP as f64);
            }
        }
        Sources { side: 0.0, flux }
    }

    #[test]
    fn a_wigley_hull_makes_the_waves_of_the_towing_tank() {
        // Surface mouillée de la carène, en part de L (B + 2T).
        let wet = 0.661 * (0.1 + 2.0 * 0.0625);
        // Même carène, même intégrale, publiée par « SIREN » (arXiv 2610.14027, tableau de la
        // carène de Wigley) ; le bassin de Kajitani et autres (1983) lit 3,29 et 3,70 aux deux
        // dernières vitesses.
        for (froude, published) in [
            (0.25, 1.064),
            (0.267, 0.976),
            (0.316, 1.831),
            (0.354, 1.284),
            (0.408, 3.030),
            (0.45, 4.154),
        ] {
            let c = 1e3 * radiated(&[wigley()], froude, 1.0, 0.0625) / wet;
            println!("Fn {froude} : Cw {c:.3} e-3 pour {published}");
            assert!((c / published - 1.0).abs() < 0.03);
        }
    }

    /// Voilier de Delft, mis à l'échelle d'un mètre : flottaison en puissance 2,1, quille arrondie
    /// et sections ajustées sur le coefficient prismatique et le volume.
    fn sysser([prismatic, light, flat, slender]: [f64; 4]) -> (Sources, f64, f64) {
        let (beam, depth) = (1.0 / slender, 1.0 / slender / flat);
        let volume = light.powi(-3);
        let water = |x: f64| 1.0 - x.abs().powf(2.1);
        let mean = |keel: f64| -> f64 {
            (0..500)
                .map(|i| (i as f64 + 0.5) / 500.0)
                .map(|x| water(x) * (1.0 - x.powf(keel)) / 500.0)
                .sum()
        };
        let (mut low, mut high) = (0.3, 60.0);
        for _ in 0..40 {
            let keel = 0.5 * (low + high);
            if mean(keel) < prismatic {
                low = keel;
            } else {
                high = keel;
            }
        }
        let middle = volume / (beam * depth * prismatic);
        let round = middle / (1.0 - middle);
        let half = |x: f64, z: f64| {
            let keel = (depth * (1.0 - x.abs().powf(low))).max(1e-9);
            0.5 * beam * water(x) * (1.0 - (z / keel).powf(round)).max(0.0)
        };
        let mut flux = vec![[0.0; DEEP]; LONG];
        // Dix fois plus fin que les cases, comme le découpage d'une vraie coque.
        const FINER: usize = 10;
        for (i, slice) in flux.iter_mut().enumerate() {
            let ends = [i, i + 1].map(|i| 2.0 * i as f64 / LONG as f64 - 1.0);
            for (j, m) in slice.iter_mut().enumerate() {
                for k in 0..FINER {
                    let z = (j as f64 + (k as f64 + 0.5) / FINER as f64) / DEEP as f64 * depth;
                    let gain = half(ends[1], z) - half(ends[0], z);
                    *m += 2.0 * gain * depth / (DEEP * FINER) as f64;
                }
            }
        }
        (Sources { side: 0.0, flux }, depth, volume)
    }

    #[test]
    fn delft_yachts_never_seen_keep_the_resistance_of_the_tank() {
        // Prismatique, L ÷ ∇^⅓, B ÷ T, L ÷ B ; résistance résiduelle ÷ poids (millièmes) aux nombres
        // de Froude 0,30, 0,35, 0,40 et 0,45. Aucune de ces carènes n'a servi à `TANK`.
        const HULLS: [([f64; 4], [f32; 4]); 11] = [
            ([0.569, 4.78, 3.04, 3.64], [3.29, 7.11, 21.09, 51.8]),
            ([0.564, 5.1, 3.95, 3.53], [3.99, 8.03, 21.51, 50.36]),
            ([0.568, 4.34, 2.98, 3.15], [3.43, 6.86, 20.63, 54.23]),
            ([0.585, 4.78, 3.84, 3.32], [4.35, 8.04, 19.18, 44.38]),
            ([0.565, 4.77, 3.99, 3.15], [4.14, 9.07, 24.13, 55.44]),
            ([0.565, 5.1, 3.94, 3.51], [3.76, 8.76, 23.05, 51.99]),
            ([0.53, 5.11, 3.69, 3.51], [2.98, 7.84, 24.14, 55.17]),
            ([0.53, 4.34, 2.81, 3.15], [2.73, 7.19, 25.18, 62.42]),
            ([0.6, 4.78, 4.24, 3.15], [4.34, 8.62, 20.41, 50.94]),
            ([0.53, 4.78, 3.75, 3.15], [3.69, 7.95, 23.55, 55.87]),
            ([0.6, 4.34, 4.23, 2.73], [4.15, 8.47, 19.59, 46.66]),
        ];
        let mut gaps = Vec::new();
        for (shape, measured) in HULLS {
            let (hull, depth, volume) = sysser(shape);
            let drag = WaveDrag::of(&[hull], 1.0, depth as f32, shape[3] as f32, 0.37);
            let shown: Vec<String> = [0.30f32, 0.35, 0.40, 0.45]
                .iter()
                .zip(measured)
                .map(|(froude, real)| {
                    let speed = froude * GRAVITY.sqrt();
                    let part = 1e3 * drag.force(speed) / (volume as f32 * WATER_DENSITY * GRAVITY);
                    let gap = (part / real - 1.0).abs();
                    gaps.push(gap);
                    // À 0,30, la résistance tient en quatre millièmes du poids : l'écart y est
                    // grand en part, minuscule en force.
                    assert!(gap < if *froude < 0.33 { 0.55 } else { 0.35 }, "{shape:?}");
                    format!("{part:.1}/{real}")
                })
                .collect();
            println!("{shape:?} : {}", shown.join("  "));
        }
        gaps.sort_unstable_by(f32::total_cmp);
        let middle = gaps[gaps.len() / 2];
        println!("écart médian {:.0} %", 100.0 * middle);
        assert!(middle < 0.12);
    }
}
