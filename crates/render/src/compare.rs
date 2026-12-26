//! Phase 149 : comparer une image du rendu temps réel à l'image de référence.
//!
//! L'écart perceptuel suit la méthode FLIP publiée par Andersson et al. (« FLIP: A Difference
//! Evaluator for Alternating Images », 2020), réécrite ici d'après l'article : les deux images
//! sont filtrées comme l'œil les voit à une distance donnée, puis comparées en couleur et sur
//! les contours. Chaque pixel reçoit une valeur entre 0 (identique) et 1 (écart maximal).
//!
//! S'y ajoutent des mesures plus directes (luminance moyenne, erreur quadratique) et la liste
//! des zones où les images diffèrent le plus, avec le sens de l'écart.

use crate::{ImageData, RenderError};

/// Image à grande dynamique : lumière reçue par pixel, en valeurs linéaires.
#[derive(Debug, Clone, PartialEq)]
pub struct HdrImage {
    /// Largeur en pixels.
    pub width: u32,
    /// Hauteur en pixels.
    pub height: u32,
    /// Pixels RGB linéaires, de haut en bas.
    pub pixels: Vec<[f32; 3]>,
}

impl HdrImage {
    /// Pixel (`x`, `y`), noir hors de l'image.
    #[must_use]
    pub fn pixel(&self, x: u32, y: u32) -> [f32; 3] {
        if x >= self.width || y >= self.height {
            return [0.0; 3];
        }
        self.pixels
            .get(y as usize * self.width as usize + x as usize)
            .copied()
            .unwrap_or([0.0; 3])
    }

    /// Couleur moyenne de l'image.
    #[must_use]
    pub fn mean(&self) -> [f32; 3] {
        let mut sum = [0.0f64; 3];
        for p in &self.pixels {
            for (s, v) in sum.iter_mut().zip(p) {
                *s += f64::from(*v);
            }
        }
        let n = self.pixels.len().max(1) as f64;
        sum.map(|s| (s / n) as f32)
    }
}

/// Réglages de la comparaison.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CompareSettings {
    /// Pixels par degré de vision (67 : écran 4K de 70 cm regardé à 70 cm).
    pub pixels_per_degree: f32,
    /// Côté d'une zone de la liste, en pixels.
    pub region_size: u32,
    /// Nombre de zones listées, la plus fautive d'abord.
    pub regions: usize,
}

impl Default for CompareSettings {
    fn default() -> Self {
        Self {
            pixels_per_degree: 67.0,
            region_size: 32,
            regions: 6,
        }
    }
}

/// Zone où l'image testée s'écarte de la référence.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DiffRegion {
    /// Bord gauche, en pixels.
    pub x: u32,
    /// Bord haut, en pixels.
    pub y: u32,
    /// Largeur en pixels.
    pub width: u32,
    /// Hauteur en pixels.
    pub height: u32,
    /// Écart perceptuel moyen de la zone, entre 0 et 1.
    pub difference: f32,
    /// Luminance affichée moyenne de la référence (0 à 1).
    pub reference_luminance: f32,
    /// Luminance affichée moyenne de l'image testée (0 à 1).
    pub test_luminance: f32,
}

impl DiffRegion {
    /// Sens de l'écart : `"trop clair"`, `"trop sombre"` ou `"autre couleur ou forme"`.
    #[must_use]
    pub fn direction(&self) -> &'static str {
        let floor = 0.004;
        let ratio = (self.test_luminance + floor) / (self.reference_luminance + floor);
        if ratio > 1.1 {
            "trop clair"
        } else if ratio < 1.0 / 1.1 {
            "trop sombre"
        } else {
            "autre couleur ou forme"
        }
    }
}

/// Résultat d'une comparaison.
#[derive(Debug, Clone)]
pub struct Comparison {
    /// Écart perceptuel moyen (0 : images identiques, 1 : écart maximal).
    pub mean: f32,
    /// Écart perceptuel sous lequel se trouvent 95 % des pixels.
    pub p95: f32,
    /// Écart perceptuel du pixel le plus faux.
    pub max: f32,
    /// Part des pixels dont l'écart dépasse 0,1 (visible sans chercher).
    pub visible: f32,
    /// Luminance affichée moyenne de l'image testée divisée par celle de la référence (ajoutées
    /// à 0,001 : une référence noire donne un grand nombre, pas l'infini).
    pub luminance_ratio: f32,
    /// Écart quadratique moyen des valeurs linéaires affichées.
    pub rmse: f32,
    /// Zones les plus fautives.
    pub regions: Vec<DiffRegion>,
    /// Carte de l'écart : noir (juste), violet, orange, jaune clair (faux).
    pub heatmap: ImageData,
    /// Écart perceptuel de chaque pixel, de haut en bas.
    pub errors: Vec<f32>,
}

/// Compare `test` à `reference` (images finales sRGB de même taille).
///
/// # Errors
/// [`RenderError::Reference`] si les tailles diffèrent.
pub fn compare_images(
    reference: &ImageData,
    test: &ImageData,
    settings: CompareSettings,
) -> Result<Comparison, RenderError> {
    let (w, h) = (reference.width(), reference.height());
    if (test.width(), test.height()) != (w, h) {
        return Err(RenderError::Reference(format!(
            "images de tailles différentes : référence {w}×{h}, image testée {}×{}",
            test.width(),
            test.height()
        )));
    }
    let ppd = settings.pixels_per_degree.clamp(5.0, 200.0);
    let size = (w as usize, h as usize);
    let linear_ref = linear_pixels(reference);
    let linear_test = linear_pixels(test);
    let errors = flip(&linear_ref, &linear_test, size, ppd);

    let n = errors.len().max(1) as f64;
    let mean = (errors.iter().map(|e| f64::from(*e)).sum::<f64>() / n) as f32;
    let mut sorted = errors.clone();
    sorted.sort_unstable_by(f32::total_cmp);
    let p95 = sorted
        .get(((sorted.len() as f64 * 0.95) as usize).min(sorted.len().saturating_sub(1)))
        .copied()
        .unwrap_or(0.0);
    let visible = errors.iter().filter(|e| **e > 0.1).count() as f64 / n;
    let lum_ref: Vec<f32> = linear_ref.iter().map(|c| luminance(*c)).collect();
    let lum_test: Vec<f32> = linear_test.iter().map(|c| luminance(*c)).collect();
    let sum = |v: &[f32]| v.iter().map(|x| f64::from(*x)).sum::<f64>();
    let square: f64 = linear_ref
        .iter()
        .zip(&linear_test)
        .flat_map(|(a, b)| a.iter().zip(b).map(|(x, y)| f64::from(x - y).powi(2)))
        .sum();

    let side = settings.region_size.max(4);
    let mut regions = Vec::new();
    for y in (0..h).step_by(side as usize) {
        for x in (0..w).step_by(side as usize) {
            let (rw, rh) = (side.min(w - x), side.min(h - y));
            let mean_of = |values: &[f32]| {
                let mut total = 0.0;
                for row in y..y + rh {
                    let start = row as usize * w as usize + x as usize;
                    total += values[start..start + rw as usize].iter().sum::<f32>();
                }
                total / (rw * rh) as f32
            };
            regions.push(DiffRegion {
                x,
                y,
                width: rw,
                height: rh,
                difference: mean_of(&errors),
                reference_luminance: mean_of(&lum_ref),
                test_luminance: mean_of(&lum_test),
            });
        }
    }
    regions.sort_by(|a, b| b.difference.total_cmp(&a.difference));
    regions.truncate(settings.regions);
    regions.retain(|r| r.difference > 0.0);

    let mut rgba = Vec::with_capacity(errors.len() * 4);
    for e in &errors {
        rgba.extend_from_slice(&heat(*e));
    }
    Ok(Comparison {
        mean,
        p95,
        max: sorted.last().copied().unwrap_or(0.0),
        visible: visible as f32,
        luminance_ratio: ((sum(&lum_test) + n * 1e-3) / (sum(&lum_ref) + n * 1e-3)) as f32,
        rmse: (square / (n * 3.0)).sqrt() as f32,
        regions,
        heatmap: ImageData::from_rgba(w, h, rgba)?,
        errors,
    })
}

/// Dégradé noir, violet, orange, jaune clair.
fn heat(e: f32) -> [u8; 4] {
    const STOPS: [[f32; 3]; 5] = [
        [0.0, 0.0, 4.0],
        [87.0, 16.0, 110.0],
        [188.0, 55.0, 84.0],
        [249.0, 142.0, 9.0],
        [252.0, 255.0, 164.0],
    ];
    let t = e.clamp(0.0, 1.0) * 4.0;
    let i = (t as usize).min(3);
    let f = t - i as f32;
    let c = |k: usize| (STOPS[i][k] + (STOPS[i + 1][k] - STOPS[i][k]) * f).round() as u8;
    [c(0), c(1), c(2), 255]
}

fn linear_pixels(image: &ImageData) -> Vec<[f32; 3]> {
    let table: Vec<f32> = (0..=255u8)
        .map(|v| {
            let s = f32::from(v) / 255.0;
            if s <= 0.040_45 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            }
        })
        .collect();
    image
        .rgba()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| [0, 1, 2].map(|k| table[usize::from(p[k])]))
        .collect()
}

fn luminance(c: [f32; 3]) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

/// RVB linéaire (blanc D65) vers XYZ divisé par le blanc.
fn to_xyz(c: [f32; 3]) -> [f32; 3] {
    [
        (0.412_456_4 * c[0] + 0.357_576_1 * c[1] + 0.180_437_5 * c[2]) / WHITE[0],
        (0.212_672_9 * c[0] + 0.715_152_2 * c[1] + 0.072_175 * c[2]) / WHITE[1],
        (0.019_333_9 * c[0] + 0.119_192 * c[1] + 0.950_304_1 * c[2]) / WHITE[2],
    ]
}

const WHITE: [f32; 3] = [0.950_47, 1.0, 1.088_83];

/// XYZ relatif au blanc vers RVB linéaire.
fn from_xyz(n: [f32; 3]) -> [f32; 3] {
    let v = [n[0] * WHITE[0], n[1] * WHITE[1], n[2] * WHITE[2]];
    [
        3.240_454_2 * v[0] - 1.537_138_5 * v[1] - 0.498_531_4 * v[2],
        -0.969_266 * v[0] + 1.876_010_8 * v[1] + 0.041_556 * v[2],
        0.055_643_4 * v[0] - 0.204_025_9 * v[1] + 1.057_225_2 * v[2],
    ]
}

/// Espace opposé linéaire : clarté, rouge-vert, jaune-bleu.
fn to_opponent(c: [f32; 3]) -> [f32; 3] {
    let v = to_xyz(c);
    [
        116.0 * v[1] - 16.0,
        500.0 * (v[0] - v[1]),
        200.0 * (v[1] - v[2]),
    ]
}

fn from_opponent(o: [f32; 3]) -> [f32; 3] {
    let y = (o[0] + 16.0) / 116.0;
    from_xyz([y + o[1] / 500.0, y, y - o[2] / 200.0])
}

/// L*a*b* avec l'effet Hunt : les couleurs sombres paraissent moins vives.
fn to_hunt_lab(c: [f32; 3]) -> [f32; 3] {
    const DELTA: f32 = 6.0 / 29.0;
    let v = to_xyz(c).map(|t| {
        if t > DELTA * DELTA * DELTA {
            t.cbrt()
        } else {
            t / (3.0 * DELTA * DELTA) + 4.0 / 29.0
        }
    });
    let l = 116.0 * v[1] - 16.0;
    let hunt = 0.01 * l;
    [
        l,
        500.0 * (v[0] - v[1]) * hunt,
        200.0 * (v[1] - v[2]) * hunt,
    ]
}

/// Distance « HyAB » : clarté et couleur ajoutées, adaptée aux grands écarts.
fn hyab(a: [f32; 3], b: [f32; 3]) -> f32 {
    (a[0] - b[0]).abs() + (a[1] - b[1]).hypot(a[2] - b[2])
}

/// Image telle que l'œil la reçoit : couleurs filtrées, contours et points de chaque pixel.
struct Seen {
    lab: Vec<[f32; 3]>,
    features: Vec<[f32; 2]>,
}

impl Seen {
    fn new(pixels: &[[f32; 3]], size: (usize, usize), ppd: f32) -> Self {
        let opponent: Vec<[f32; 3]> = pixels.iter().map(|c| to_opponent(*c)).collect();
        let lab: Vec<[f32; 3]> = eye_filter(&opponent, size, ppd)
            .into_iter()
            .map(|o| to_hunt_lab(from_opponent(o).map(|v| v.clamp(0.0, 1.0))))
            .collect();
        let gray: Vec<f32> = opponent.iter().map(|o| (o[0] + 16.0) / 116.0).collect();
        Self {
            lab,
            features: features(&gray, size, ppd),
        }
    }
}

/// Image de départ à laquelle beaucoup d'autres se comparent : ce que l'œil en voit n'est calculé
/// qu'une fois.
pub struct CompareTarget {
    size: (u32, u32),
    ppd: f32,
    seen: Seen,
}

impl CompareTarget {
    /// Prépare `reference` (image finale sRGB).
    #[must_use]
    pub fn new(reference: &ImageData, settings: CompareSettings) -> Self {
        let size = (reference.width(), reference.height());
        let ppd = settings.pixels_per_degree.clamp(5.0, 200.0);
        let shape = (size.0 as usize, size.1 as usize);
        Self {
            size,
            ppd,
            seen: Seen::new(&linear_pixels(reference), shape, ppd),
        }
    }

    /// Écart perceptuel moyen de `test`, le même que [`Comparison::mean`].
    ///
    /// # Errors
    /// [`RenderError::Reference`] si les tailles diffèrent.
    pub fn difference(&self, test: &ImageData) -> Result<f32, RenderError> {
        let size = (test.width(), test.height());
        if size != self.size {
            return Err(RenderError::Reference(format!(
                "images de tailles différentes : référence {}×{}, image testée {}×{}",
                self.size.0, self.size.1, size.0, size.1
            )));
        }
        let shape = (size.0 as usize, size.1 as usize);
        let errors = errors(
            &self.seen,
            &Seen::new(&linear_pixels(test), shape, self.ppd),
        );
        let sum: f64 = errors.iter().map(|e| f64::from(*e)).sum();
        Ok((sum / errors.len().max(1) as f64) as f32)
    }
}

/// Écart perceptuel de chaque pixel entre deux images linéaires (0 à 1).
fn flip(reference: &[[f32; 3]], test: &[[f32; 3]], size: (usize, usize), ppd: f32) -> Vec<f32> {
    let (reference, test) = std::thread::scope(|s| {
        let other = s.spawn(|| Seen::new(test, size, ppd));
        let first = Seen::new(reference, size, ppd);
        // La seconde moitié est refaite ici si son fil n'a pas pu finir.
        let second = other.join();
        (first, second.unwrap_or_else(|_| Seen::new(test, size, ppd)))
    });
    errors(&reference, &test)
}

/// Écart de chaque pixel entre deux images telles que l'œil les reçoit.
fn errors(reference: &Seen, test: &Seen) -> Vec<f32> {
    const COLOR_EXPONENT: f32 = 0.7;
    const FEATURE_EXPONENT: f32 = 0.5;
    const KNEE: f32 = 0.4;
    const KNEE_VALUE: f32 = 0.95;
    let largest =
        hyab(to_hunt_lab([0.0, 1.0, 0.0]), to_hunt_lab([0.0, 0.0, 1.0])).powf(COLOR_EXPONENT);
    let knee = KNEE * largest;
    (reference.lab.iter().zip(&test.lab))
        .zip(reference.features.iter().zip(&test.features))
        .map(|((a, b), (fa, fb))| {
            let d = hyab(*a, *b).powf(COLOR_EXPONENT);
            let color = if d < knee {
                d * KNEE_VALUE / knee
            } else {
                KNEE_VALUE + (d - knee) / (largest - knee) * (1.0 - KNEE_VALUE)
            }
            .clamp(0.0, 1.0);
            let feature = ((fa[0] - fb[0]).abs().max((fa[1] - fb[1]).abs())
                / std::f32::consts::SQRT_2)
                .clamp(0.0, 1.0)
                .powf(FEATURE_EXPONENT);
            color.powf(1.0 - feature)
        })
        .collect()
}

/// Sensibilité de l'œil aux détails fins, par canal : (poids, largeur) de gaussiennes.
const SENSITIVITY: [[(f32, f32); 2]; 3] = [
    [(1.0, 0.0047), (0.0, 1e-5)],
    [(1.0, 0.0053), (0.0, 1e-5)],
    [(34.1, 0.04), (13.5, 0.025)],
];

/// Flou appliqué par l'œil à la distance donnée.
fn eye_filter(pixels: &[[f32; 3]], size: (usize, usize), ppd: f32) -> Vec<[f32; 3]> {
    use std::f32::consts::PI;
    let radius = (3.0 * (0.04 / (2.0 * PI * PI)).sqrt() * ppd).ceil() as usize;
    let mut out = vec![[0.0f32; 3]; pixels.len()];
    for (channel, lobes) in SENSITIVITY.iter().enumerate() {
        let plane: Vec<f32> = pixels.iter().map(|p| p[channel]).collect();
        let kernels: Vec<(f32, Vec<f32>)> = lobes
            .iter()
            .filter(|(a, _)| *a > 0.0)
            .map(|(a, b)| {
                let k: Vec<f32> = (0..=2 * radius)
                    .map(|i| {
                        let x = (i as f32 - radius as f32) / ppd;
                        (-PI * PI * x * x / b).exp()
                    })
                    .collect();
                (a * (PI / b), k)
            })
            .collect();
        let total: f32 = kernels
            .iter()
            .map(|(a, k)| a * k.iter().sum::<f32>().powi(2))
            .sum();
        for (weight, kernel) in &kernels {
            let blurred = convolve(&plane, size, kernel, kernel);
            for (o, b) in out.iter_mut().zip(blurred) {
                o[channel] += b * weight / total;
            }
        }
    }
    out
}

/// Force des contours et des points de chaque pixel.
fn features(gray: &[f32], size: (usize, usize), ppd: f32) -> Vec<[f32; 2]> {
    let sigma = 0.5 * 0.082 * ppd;
    let radius = (3.0 * sigma).ceil() as usize;
    let offsets: Vec<f32> = (0..=2 * radius).map(|i| i as f32 - radius as f32).collect();
    let gauss: Vec<f32> = offsets
        .iter()
        .map(|x| (-x * x / (2.0 * sigma * sigma)).exp())
        .collect();
    let total: f32 = gauss.iter().sum();
    let smooth: Vec<f32> = gauss.iter().map(|g| g / total).collect();
    // Dérivées première et seconde : partie positive de somme 1, partie négative de somme -1.
    let normalized = |raw: Vec<f32>| {
        let positive: f32 = raw.iter().filter(|v| **v > 0.0).sum();
        let negative: f32 = -raw.iter().filter(|v| **v < 0.0).sum::<f32>();
        raw.into_iter()
            .map(|v| {
                if v > 0.0 {
                    v / positive.max(1e-12)
                } else {
                    v / negative.max(1e-12)
                }
            })
            .collect::<Vec<f32>>()
    };
    let first = normalized(offsets.iter().zip(&gauss).map(|(x, g)| -x * g).collect());
    let second = normalized(
        offsets
            .iter()
            .zip(&gauss)
            .map(|(x, g)| (x * x / (sigma * sigma) - 1.0) * g)
            .collect(),
    );
    let magnitude = |kernel: &[f32]| {
        let x = convolve(gray, size, kernel, &smooth);
        let y = convolve(gray, size, &smooth, kernel);
        x.into_iter()
            .zip(y)
            .map(|(a, b)| a.hypot(b))
            .collect::<Vec<f32>>()
    };
    magnitude(&first)
        .into_iter()
        .zip(magnitude(&second))
        .map(|(edge, point)| [edge, point])
        .collect()
}

/// Convolution séparable (noyau horizontal puis vertical), bords répétés.
fn convolve(
    plane: &[f32],
    (w, h): (usize, usize),
    horizontal: &[f32],
    vertical: &[f32],
) -> Vec<f32> {
    let r = horizontal.len() / 2;
    let mut rows = vec![0.0f32; plane.len()];
    let mut line = vec![0.0f32; w + 2 * r];
    for (src, dst) in plane.chunks_exact(w).zip(rows.chunks_exact_mut(w)) {
        for (i, v) in line.iter_mut().enumerate() {
            *v = src[i.saturating_sub(r).min(w - 1)];
        }
        for (window, d) in line.windows(horizontal.len()).zip(dst) {
            *d = window.iter().zip(horizontal).map(|(a, k)| a * k).sum();
        }
    }
    let r = vertical.len() / 2;
    let mut out = vec![0.0f32; plane.len()];
    for (y, dst) in out.chunks_exact_mut(w).enumerate() {
        for (i, k) in vertical.iter().enumerate() {
            let sy = (y + i).saturating_sub(r).min(h - 1);
            for (d, s) in dst.iter_mut().zip(&rows[sy * w..(sy + 1) * w]) {
                *d += s * k;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(w: u32, h: u32, f: impl Fn(u32, u32) -> [u8; 3]) -> ImageData {
        let mut rgba = Vec::new();
        for y in 0..h {
            for x in 0..w {
                let [r, g, b] = f(x, y);
                rgba.extend_from_slice(&[r, g, b, 255]);
            }
        }
        ImageData::from_rgba(w, h, rgba).unwrap()
    }

    fn mean(a: &ImageData, b: &ImageData) -> f32 {
        compare_images(a, b, CompareSettings::default())
            .unwrap()
            .mean
    }

    #[test]
    fn identical_images_have_no_difference() {
        let a = image(64, 48, |x, y| [(x * 4) as u8, (y * 5) as u8, 90]);
        let c = compare_images(&a, &a, CompareSettings::default()).unwrap();
        assert_eq!(c.max, 0.0);
        assert_eq!(c.rmse, 0.0);
        assert!((c.luminance_ratio - 1.0).abs() < 1e-6);
        assert!(c.regions.is_empty());
    }

    #[test]
    fn a_prepared_reference_gives_the_same_difference() {
        let a = image(64, 48, |x, y| [(x * 4) as u8, (y * 5) as u8, 90]);
        let b = image(64, 48, |x, y| [(x * 3) as u8, (y * 5) as u8, 120]);
        let target = CompareTarget::new(&a, CompareSettings::default());
        assert_eq!(target.difference(&b).unwrap(), mean(&a, &b));
        assert!(target.difference(&image(8, 8, |_, _| [0; 3])).is_err());
    }

    #[test]
    fn opposite_colors_reach_the_scale_ends() {
        let black = image(48, 48, |_, _| [0; 3]);
        let white = image(48, 48, |_, _| [255; 3]);
        let green = image(48, 48, |_, _| [0, 255, 0]);
        let blue = image(48, 48, |_, _| [0, 0, 255]);
        // Vert et bleu purs sont les couleurs les plus éloignées, par construction.
        assert!((mean(&green, &blue) - 1.0).abs() < 1e-3);
        let bw = mean(&black, &white);
        assert!(bw > 0.95 && bw < 1.0, "noir/blanc : {bw}");
    }

    #[test]
    fn bigger_errors_score_higher() {
        let gray = |v: u8| image(48, 48, move |_, _| [v; 3]);
        let (small, medium, large) = (
            mean(&gray(128), &gray(131)),
            mean(&gray(128), &gray(150)),
            mean(&gray(128), &gray(220)),
        );
        assert!(small < 0.1, "écart de 3 niveaux : {small}");
        assert!(small < medium && medium < large, "{small} {medium} {large}");
    }

    #[test]
    fn fine_noise_matters_less_than_a_flat_shift() {
        // Un damier d'un pixel s'efface à la distance de lecture ; un aplat non.
        let base = image(64, 64, |_, _| [128; 3]);
        let noise = image(64, 64, |x, y| [if (x + y) % 2 == 0 { 118 } else { 137 }; 3]);
        let shift = image(64, 64, |_, _| [148; 3]);
        assert!(mean(&base, &noise) < mean(&base, &shift));
    }

    #[test]
    fn the_wrong_area_is_found_with_its_direction() {
        let a = image(128, 96, |_, _| [100; 3]);
        let b = image(128, 96, |x, y| {
            if (64..96).contains(&x) && (32..64).contains(&y) {
                [180; 3]
            } else {
                [100; 3]
            }
        });
        let c = compare_images(&a, &b, CompareSettings::default()).unwrap();
        assert_eq!((c.regions[0].x, c.regions[0].y), (64, 32));
        assert_eq!(c.regions[0].direction(), "trop clair");
        let c = compare_images(&b, &a, CompareSettings::default()).unwrap();
        assert_eq!(c.regions[0].direction(), "trop sombre");
    }

    #[test]
    fn different_sizes_are_refused() {
        let error = compare_images(
            &image(8, 8, |_, _| [0; 3]),
            &image(9, 8, |_, _| [0; 3]),
            CompareSettings::default(),
        )
        .unwrap_err()
        .to_string();
        assert!(error.contains("8×8") && error.contains("9×8"), "{error}");
    }
}
