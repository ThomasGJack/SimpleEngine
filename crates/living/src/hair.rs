//! Cheveu : une fibre de verre teintée, couverte d'écailles inclinées vers la pointe.
//!
//! Trois chemins de lumière (Marschner et coll. 2003) : R, renvoyée par la surface, blanche ; TT,
//! qui traverse la fibre ; TRT, renvoyée par le fond, teintée. Les écailles décalent R de `tilt`
//! vers la racine, TT de `tilt`/2 et TRT de 3 `tilt`/2 vers la pointe (en demi-angle).
//! Les répartitions sont celles de d'Eon et coll. (2011) et de Chiang et coll. (2016) : une fibre
//! sans couleur rend toute la lumière.

use std::f32::consts::PI;

/// Indice de réfraction de la kératine.
pub const FIBER_IOR: f32 = 1.55;
/// Inclinaison des écailles (radians) : 7,5°, au milieu des mesures de Marschner (5 à 10°).
pub const SCALE_TILT: f32 = 0.130_899_7;
/// Largeur (écart type du demi-angle, radians) du premier reflet d'un cheveu sain : 7,5°.
pub const PRIMARY_WIDTH: f32 = 0.130_899_7;

/// Fibre de cheveu.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fiber {
    /// Absorption (1 / rayon de la fibre).
    pub absorption: [f32; 3],
    /// Largeur du premier reflet (écart type du demi-angle, radians).
    pub width: f32,
    /// Inclinaison des écailles (radians).
    pub tilt: f32,
    /// Rugosité autour de la fibre (0 à 1).
    pub around: f32,
}

/// Les trois reflets, puis le reste des rebonds.
pub const LOBES: usize = 4;

fn bessel_i0(x: f32) -> f32 {
    let t = x * x * 0.25;
    let (mut sum, mut term) = (1.0, 1.0);
    for k in 1..12 {
        term *= t / (k * k) as f32;
        sum += term;
    }
    sum
}

fn log_bessel_i0(x: f32) -> f32 {
    if x > 12.0 {
        x + 0.5 * (-(2.0 * PI).ln() + (1.0 / x).ln() + 0.125 / x)
    } else {
        bessel_i0(x).ln()
    }
}

/// Répartition le long de la fibre (d'Eon et coll. 2011) ; son intégrale en cos θ dθ vaut 1.
fn along(cos_i: f32, cos_o: f32, sin_i: f32, sin_o: f32, v: f32) -> f32 {
    let a = cos_i * cos_o / v;
    let b = sin_i * sin_o / v;
    if v <= 0.1 {
        (log_bessel_i0(a) - b - 1.0 / v + std::f32::consts::LN_2 + (0.5 / v).ln()).exp()
    } else {
        (-b).exp() * bessel_i0(a) / ((1.0 / v).sinh() * 2.0 * v)
    }
}

fn logistic(x: f32, s: f32) -> f32 {
    let e = (-x.abs() / s).exp();
    e / (s * (1.0 + e) * (1.0 + e))
}

fn logistic_cdf(x: f32, s: f32) -> f32 {
    1.0 / (1.0 + (-x / s).exp())
}

fn wrap(mut x: f32) -> f32 {
    while x > PI {
        x -= 2.0 * PI;
    }
    while x < -PI {
        x += 2.0 * PI;
    }
    x
}

fn fresnel(cos_i: f32, eta: f32) -> f32 {
    let cos_i = cos_i.clamp(0.0, 1.0);
    let sin2_t = (1.0 - cos_i * cos_i) / (eta * eta);
    let cos_t = (1.0 - sin2_t).max(0.0).sqrt();
    let parallel = (eta * cos_i - cos_t) / (eta * cos_i + cos_t);
    let normal = (cos_i - eta * cos_t) / (cos_i + eta * cos_t);
    0.5 * (parallel * parallel + normal * normal)
}

impl Fiber {
    /// Fibre dont une chevelure épaisse a la couleur `color` (RVB linéaire), Chiang et coll. 2016.
    #[must_use]
    pub fn from_color(color: [f32; 3]) -> Self {
        let around = 0.3;
        Self {
            absorption: absorption_of(color, around),
            width: PRIMARY_WIDTH,
            tilt: SCALE_TILT,
            around,
        }
    }

    /// Variance le long de la fibre de chaque chemin : `width`, moitié pour TT, double pour TRT.
    fn variance(&self, lobe: usize) -> f32 {
        let first = 4.0 * self.width * self.width;
        match lobe {
            0 => first,
            1 => 0.25 * first,
            _ => 4.0 * first,
        }
    }

    fn scale(&self) -> f32 {
        0.626_657_07
            * (0.265 * self.around + 1.194 * self.around.powi(2) + 5.372 * self.around.powi(22))
    }

    /// Part de la lumière prise par chaque chemin, pour une fibre touchée à `h` de son axe
    /// (−1 à 1) et vue sous l'angle de cosinus `cos_o`.
    #[must_use]
    pub fn attenuation(&self, sin_o: f32, cos_o: f32, h: f32) -> [[f32; 3]; LOBES] {
        let sin_t = sin_o / FIBER_IOR;
        let cos_t = (1.0 - sin_t * sin_t).max(0.0).sqrt();
        let bent = (FIBER_IOR * FIBER_IOR - sin_o * sin_o).sqrt() / cos_o.max(1e-4);
        let sin_g = h / bent;
        let cos_g = (1.0 - sin_g * sin_g).max(0.0).sqrt();
        let f = fresnel(cos_o * (1.0 - h * h).max(0.0).sqrt(), FIBER_IOR);
        let mut out = [[f; 3]; LOBES];
        for k in 0..3 {
            let t = (-self.absorption[k] * 2.0 * cos_g / cos_t.max(1e-4)).exp();
            out[1][k] = (1.0 - f) * (1.0 - f) * t;
            out[2][k] = out[1][k] * t * f;
            out[3][k] = out[2][k] * f * t / (1.0 - t * f).max(1e-4);
        }
        out
    }

    /// Lumière renvoyée vers `out` pour une lumière venue de `light` (vecteurs unitaires vers
    /// l'œil et vers la lumière ; x le long de la fibre vers la pointe), par chemin. Le cosinus de
    /// la fibre est compris : la somme sur toutes les directions vaut la part renvoyée.
    #[must_use]
    pub fn scatter(&self, out: [f32; 3], light: [f32; 3], h: f32) -> [[f32; 3]; LOBES] {
        let (sin_o, sin_i) = (out[0].clamp(-1.0, 1.0), light[0].clamp(-1.0, 1.0));
        let cos_o = (1.0 - sin_o * sin_o).max(0.0).sqrt();
        let cos_i = (1.0 - sin_i * sin_i).max(0.0).sqrt();
        let phi = light[2].atan2(light[1]) - out[2].atan2(out[1]);
        let bent = (FIBER_IOR * FIBER_IOR - sin_o * sin_o).sqrt() / cos_o.max(1e-4);
        let gamma_o = h.clamp(-1.0, 1.0).asin();
        let gamma_t = (h / bent).clamp(-1.0, 1.0).asin();
        let mut parts = self.attenuation(sin_o, cos_o, h);
        let s = self.scale();
        let inside = logistic_cdf(PI, s) - logistic_cdf(-PI, s);
        for (p, part) in parts.iter_mut().enumerate() {
            // Décalage des écailles, en angle entier (deux fois le demi-angle).
            let shift = match p {
                0 => 2.0 * self.tilt,
                1 => -self.tilt,
                2 => -3.0 * self.tilt,
                _ => 0.0,
            };
            let (sin_s, cos_s) = shift.sin_cos();
            let (sin_p, cos_p) = (
                sin_o * cos_s + cos_o * sin_s,
                (cos_o * cos_s - sin_o * sin_s).abs(),
            );
            let m = along(cos_i, cos_p, sin_i, sin_p, self.variance(p));
            let n = if p < 3 {
                let center = 2.0 * p as f32 * gamma_t - 2.0 * gamma_o + p as f32 * PI;
                logistic(wrap(phi - center), s) / inside
            } else {
                0.5 / PI
            };
            *part = part.map(|a| a * m * n);
        }
        parts
    }
}

/// Absorption (1 / rayon) d'une fibre dont une chevelure épaisse a la couleur `color`.
#[must_use]
pub fn absorption_of(color: [f32; 3], around: f32) -> [f32; 3] {
    let b = around;
    let k = 5.969 - 0.215 * b + 2.532 * b * b - 10.73 * b.powi(3)
        + 5.574 * b.powi(4)
        + 0.245 * b.powi(5);
    color.map(|c| (c.clamp(0.001, 0.98).ln() / k).powi(2))
}

/// Un reflet mesuré sur la fibre, comme au goniomètre : décalage et largeur (écart type) du
/// demi-angle, en degrés. Un décalage positif va vers la racine.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Highlight {
    /// Décalage du sommet (degrés, positif vers la racine).
    pub shift: f32,
    /// Largeur (écart type, degrés).
    pub width: f32,
}

/// Mesure le chemin `lobe` : lumière à 25° de la fibre, œil balayé, comme sur la figure 9 de
/// Marschner et coll.
#[must_use]
pub fn measure_highlight(fiber: &Fiber, lobe: usize) -> Highlight {
    let mut samples = Vec::new();
    let mut top = (0.0f32, 0.0f32);
    // Demi-angle θh = (θi + θo)/2 pour une différence θi − θo nulle au départ, par pas de 0,1°.
    for i in -600..=600 {
        let half = i as f32 * 0.1f32.to_radians();
        // Lumière et œil au même angle : seul le demi-angle change.
        let (s, c) = half.sin_cos();
        // La lumière et l'œil sont écartés de façon à voir le chemin demandé de face.
        let turn = if lobe == 1 { PI } else { 0.0 };
        let light = [s, c, 0.0];
        let out = [s, c * turn.cos(), c * turn.sin()];
        let value = fiber.scatter(out, light, 0.0)[lobe][0];
        samples.push((half, value));
        if value > top.1 {
            top = (half, value);
        }
    }
    let over = samples.iter().filter(|(_, v)| *v >= 0.5 * top.1);
    let (low, high) = over.fold((f32::MAX, f32::MIN), |(a, b), (x, _)| {
        (a.min(*x), b.max(*x))
    });
    Highlight {
        // x va vers la pointe : un reflet décalé vers la racine culmine du côté négatif.
        shift: -top.0.to_degrees(),
        width: (high - low).to_degrees() / 2.354_82,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sphere(count: u32) -> impl Iterator<Item = [f32; 3]> {
        (0..count).map(move |i| {
            let z = 1.0 - 2.0 * (i as f32 + 0.5) / count as f32;
            let r = (1.0 - z * z).sqrt();
            let a = i as f32 * 2.399_963_2;
            [z, r * a.cos(), r * a.sin()]
        })
    }

    #[test]
    fn une_fibre_sans_couleur_rend_toute_la_lumiere() {
        let clear = Fiber {
            absorption: [0.0; 3],
            ..Fiber::from_color([0.5; 3])
        };
        for (sin_o, h) in [(0.0f32, 0.3), (0.5, -0.6), (-0.7, 0.0)] {
            let out = [sin_o, (1.0 - sin_o * sin_o).sqrt(), 0.0];
            let n = 200_000;
            let total: f32 = sphere(n)
                .map(|l| clear.scatter(out, l, h).iter().map(|p| p[0]).sum::<f32>())
                .sum::<f32>()
                * 4.0
                * PI
                / n as f32;
            assert!((total - 1.0).abs() < 0.03, "{total} pour {sin_o} et {h}");
        }
    }

    #[test]
    fn les_reflets_sont_ou_marschner_les_mesure() {
        let fiber = Fiber::from_color([0.35, 0.2, 0.1]);
        let first = measure_highlight(&fiber, 0);
        assert!((5.0..=10.0).contains(&first.shift), "{first:?}");
        assert!((5.0..=10.0).contains(&first.width), "{first:?}");
        let second = measure_highlight(&fiber, 2);
        let shift = second.shift / first.shift;
        let width = second.width / first.width;
        assert!((shift / -1.5 - 1.0).abs() <= 0.2, "{shift} : {second:?}");
        assert!((width / 2.0 - 1.0).abs() <= 0.2, "{width} : {second:?}");
    }

    #[test]
    fn le_second_reflet_a_la_couleur_du_cheveu() {
        let fiber = Fiber::from_color([0.35, 0.2, 0.1]);
        let parts = fiber.attenuation(0.0, 1.0, 0.2);
        assert_eq!(parts[0][0], parts[0][2], "le premier reflet est blanc");
        assert!(parts[2][0] > 1.5 * parts[2][2], "{:?}", parts[2]);
    }
}
