//! Phase 159 : comment les gouttes de nuage, les cristaux de glace et les gouttes de pluie
//! renvoient la lumière selon l'angle. De là viennent le halo de 22° et l'arc-en-ciel.

use std::f64::consts::PI;

/// Angles de la table, de 0 (droit devant) à 180°.
pub(super) const PHASE_ANGLES: usize = 1440;
/// Lignes : goutte de nuage, cristal de glace, goutte de pluie, et goutte de nuage au pic adouci
/// ([`droplet`]) un peu, puis plus, pour l'image de référence.
pub(super) const PHASE_ROWS: usize = 5;

/// Demi-largeur du soleil (radians) : elle adoucit halo et arc-en-ciel.
const SUN_RADIUS: f64 = 0.004_65;
/// Indices de l'eau et de la glace au rouge (650 nm), au vert (550 nm) et au bleu (450 nm).
const WATER: [f64; 3] = [1.3312, 1.3345, 1.3403];
const ICE: [f64; 3] = [1.3070, 1.3110, 1.3170];

fn henyey_greenstein(g: f64, cos: f64) -> f64 {
    (1.0 - g * g) / (4.0 * PI * (1.0 + g * g - 2.0 * g * cos).powf(1.5))
}

/// Gouttes de nuage de `diameter` µm (5 à 50) : ajustement de la théorie de Mie par Jendersie
/// et d'Eon (2023), somme d'une forme de Henyey-Greenstein et d'une forme de Draine. `soften` :
/// 1, ou moins pour étaler le pic vers l'avant (1,7° à 0,97 : deux formes de Henyey-Greenstein
/// à la suite en font une troisième, aux g multipliés).
pub(super) fn droplet(diameter: f64, soften: f64, cos: f64) -> f64 {
    let d = diameter;
    let g_hg = (-0.099_056_7 / (d - 1.671_54)).exp();
    let g_d = (-2.206_79 / (d + 3.910_29) - 0.428_934).exp();
    let alpha = (3.624_89 - 8.292_88 / (d + 5.528_25)).exp();
    let share = (-0.599_085 / (d - 0.641_583) - 0.665_888).exp();
    let draine = henyey_greenstein(g_d, cos) * (1.0 + alpha * cos * cos)
        / (1.0 + alpha * (1.0 + 2.0 * g_d * g_d) / 3.0);
    (1.0 - share) * henyey_greenstein(g_hg * soften, cos) + share * draine
}

/// Part réfléchie par une face, sans polarisation.
fn fresnel(cos_i: f64, cos_t: f64, n: f64) -> f64 {
    let s = (cos_i - n * cos_t) / (cos_i + n * cos_t);
    let p = (n * cos_i - cos_t) / (n * cos_i + cos_t);
    0.5 * (s * s + p * p)
}

/// Énergie sortie par tranche d'angle, ramenée à une densité par stéradian qui somme à 1.
struct Histogram(Vec<f64>);

impl Histogram {
    fn new() -> Self {
        Self(vec![0.0; PHASE_ANGLES])
    }

    fn add(&mut self, angle: f64, energy: f64) {
        let a = angle.rem_euclid(2.0 * PI);
        let a = if a > PI { 2.0 * PI - a } else { a };
        let i = ((a / PI * PHASE_ANGLES as f64) as usize).min(PHASE_ANGLES - 1);
        self.0[i] += energy;
    }

    /// Densité adoucie par la largeur du soleil et par `blur` (radians).
    fn density(&self, blur: f64) -> Vec<f64> {
        let step = PI / PHASE_ANGLES as f64;
        let width = (SUN_RADIUS * SUN_RADIUS / 2.0 + blur * blur).sqrt() / step;
        let reach = (3.0 * width).ceil() as i64;
        let mut soft = vec![0.0; PHASE_ANGLES];
        for (i, v) in soft.iter_mut().enumerate() {
            let (mut sum, mut weight) = (0.0, 0.0);
            for k in -reach..=reach {
                let w = (-0.5 * (k as f64 / width).powi(2)).exp();
                let mut j = i as i64 + k;
                if j < 0 {
                    j = -j - 1;
                }
                if j >= PHASE_ANGLES as i64 {
                    j = 2 * PHASE_ANGLES as i64 - 1 - j;
                }
                sum += self.0[j as usize] * w;
                weight += w;
            }
            *v = sum / weight;
        }
        let total: f64 = soft.iter().sum();
        soft.iter()
            .enumerate()
            .map(|(i, e)| {
                let (a, b) = (i as f64 * step, (i as f64 + 1.0) * step);
                e / total.max(1e-12) / (2.0 * PI * (a.cos() - b.cos()))
            })
            .collect()
    }
}

/// Goutte de pluie sphérique d'indice `n` : optique géométrique, jusqu'à deux réflexions
/// internes (arc primaire et arc secondaire).
fn raindrop(n: f64) -> Vec<f64> {
    let mut out = Histogram::new();
    let rays = 40_000;
    for k in 0..rays {
        // Impacts répartis également sur la section de la goutte.
        let sin_i = ((f64::from(k) + 0.5) / f64::from(rays)).sqrt();
        let i = sin_i.asin();
        let r = (sin_i / n).asin();
        let back = fresnel(i.cos(), r.cos(), n);
        out.add(PI - 2.0 * i, back);
        let through = (1.0 - back) * (1.0 - back);
        out.add(2.0 * (i - r), through);
        out.add(PI + 2.0 * i - 4.0 * r, through * back);
        out.add(2.0 * PI + 2.0 * i - 6.0 * r, through * back * back);
    }
    let geometric = out.density(0.002);
    // Autant de lumière est diffractée, presque droit devant : un pic large de quelques
    // degrés suffit à l'image.
    geometric
        .iter()
        .enumerate()
        .map(|(i, g)| {
            let cos = ((i as f64 + 0.5) / PHASE_ANGLES as f64 * PI).cos();
            0.5 * g + 0.5 * henyey_greenstein(0.99, cos)
        })
        .collect()
}

/// Cristaux de glace en colonnes hexagonales, tournés au hasard : le passage par deux faces à
/// 60° dévie la lumière d'au moins 22° (halo) ; le reste est diffusé sans détail.
fn crystal(n: f64) -> Vec<f64> {
    let mut out = Histogram::new();
    let (steps, tilts) = (2000, 60);
    for t in 0..tilts {
        // Inclinaison de la colonne : l'indice apparent augmente (loi de Bravais).
        let sin_tilt = (f64::from(t) + 0.5) / f64::from(tilts);
        let cos_tilt = (1.0 - sin_tilt * sin_tilt).sqrt();
        let apparent = ((n * n - sin_tilt * sin_tilt) / (cos_tilt * cos_tilt)).sqrt();
        for k in 0..steps {
            let i = (f64::from(k) + 0.5) / f64::from(steps) * PI / 2.0;
            let r = (i.sin() / apparent).asin();
            let second = PI / 3.0 - r;
            let sin_out = apparent * second.sin();
            if second <= 0.0 || sin_out >= 1.0 {
                continue;
            }
            let e = sin_out.asin();
            let through = (1.0 - fresnel(i.cos(), r.cos(), apparent))
                * (1.0 - fresnel(second.cos(), e.cos(), 1.0 / apparent));
            let turn = i + e - PI / 3.0;
            // Déviation dans l'espace d'un rayon incliné.
            let deviation = 2.0 * (cos_tilt * (turn / 2.0).sin()).asin();
            out.add(deviation, through * i.cos() * cos_tilt * cos_tilt);
        }
    }
    let halo = out.density(0.004);
    halo.iter()
        .enumerate()
        .map(|(i, h)| {
            let cos = ((i as f64 + 0.5) / PHASE_ANGLES as f64 * PI).cos();
            0.12 * h
                + 0.62 * henyey_greenstein(0.93, cos)
                + 0.2 * henyey_greenstein(0.55, cos)
                + 0.06 * henyey_greenstein(-0.2, cos)
        })
        .collect()
}

/// Table de phase : [`PHASE_ROWS`] lignes d'angles. Rouge, vert, bleu : part de lumière par stéradian ;
/// puis part de la lumière (verte) partie jusqu'à la fin de cet angle, pour l'image de référence.
pub(super) fn phase_table() -> Vec<[f32; 4]> {
    let mut rows: Vec<[Vec<f64>; 3]> = Vec::with_capacity(PHASE_ROWS);
    let drop = |soften: f64| -> [Vec<f64>; 3] {
        let row: Vec<f64> = (0..PHASE_ANGLES)
            .map(|i| {
                let cos = ((i as f64 + 0.5) / PHASE_ANGLES as f64 * PI).cos();
                droplet(20.0, soften, cos)
            })
            .collect();
        [row.clone(), row.clone(), row]
    };
    rows.push(drop(1.0));
    rows.push(ICE.map(crystal));
    rows.push(WATER.map(raindrop));
    rows.push(drop(0.97));
    rows.push(drop(0.9));
    let step = PI / PHASE_ANGLES as f64;
    rows.iter()
        .flat_map(|[r, g, b]| {
            let mut sent = 0.0;
            let mut row: Vec<[f32; 4]> = (0..PHASE_ANGLES)
                .map(|i| {
                    let (from, to) = (i as f64 * step, (i as f64 + 1.0) * step);
                    sent += g[i] * 2.0 * PI * (from.cos() - to.cos());
                    [r[i] as f32, g[i] as f32, b[i] as f32, sent as f32]
                })
                .collect();
            for p in &mut row {
                p[3] /= sent as f32;
            }
            row
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Angle (degrés) du maximum de `phase` entre `low` et `high` degrés.
    fn peak(phase: &[f64], low: f64, high: f64) -> f64 {
        let at = |a: f64| (a / 180.0 * PHASE_ANGLES as f64) as usize;
        let best = (at(low)..at(high))
            .max_by(|a, b| phase[*a].total_cmp(&phase[*b]))
            .unwrap_or(0);
        (best as f64 + 0.5) / PHASE_ANGLES as f64 * 180.0
    }

    #[test]
    fn rainbow_and_halo_stand_where_nature_puts_them() {
        // Arc primaire : 42,4° de l'antisoleil au rouge, 40,6° au bleu ; secondaire, inversé,
        // à 50,4° et 53,5°.
        let [red, _, blue] = WATER.map(raindrop);
        let (r, b) = (
            180.0 - peak(&red, 130.0, 145.0),
            180.0 - peak(&blue, 130.0, 145.0),
        );
        println!("arc primaire : rouge {r:.1}°, bleu {b:.1}°");
        assert!((r - 42.2).abs() < 0.5 && (b - 40.8).abs() < 0.6 && r > b + 0.8);
        let (r2, b2) = (
            180.0 - peak(&red, 120.0, 131.0),
            180.0 - peak(&blue, 120.0, 131.0),
        );
        println!("arc secondaire : rouge {r2:.1}°, bleu {b2:.1}°");
        assert!((r2 - 50.6).abs() < 0.8 && b2 > r2 + 1.0);
        // Entre les deux, la bande sombre d'Alexandre.
        let at = |a: f64| red[(a / 180.0 * PHASE_ANGLES as f64) as usize];
        assert!(at(180.0 - 46.5) < 0.6 * at(180.0 - 38.0));
        let [red, _, blue] = ICE.map(crystal);
        let (r, b) = (peak(&red, 15.0, 30.0), peak(&blue, 15.0, 30.0));
        println!("halo : rouge {r:.1}°, bleu {b:.1}°");
        assert!((r - 21.8).abs() < 0.5 && b > r);
    }

    #[test]
    fn no_light_is_created() {
        for (k, row) in phase_table().chunks(PHASE_ANGLES).enumerate() {
            let sum: f64 = row
                .iter()
                .enumerate()
                .map(|(i, p)| {
                    let step = PI / PHASE_ANGLES as f64;
                    let solid =
                        2.0 * PI * ((i as f64 * step).cos() - ((i + 1) as f64 * step).cos());
                    f64::from(p[1]) * solid
                })
                .sum();
            println!("ligne {k} : {sum:.3}");
            assert!((sum - 1.0).abs() < 0.03, "ligne {k} : {sum}");
        }
    }
}
