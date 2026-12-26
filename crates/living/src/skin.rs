//! Peau : ce qu'elle renvoie, jusqu'où la lumière s'y étale, sa teinte.

/// Propriétés optiques d'une peau, par millimètre, pour le rouge, le vert et le bleu.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SkinOptics {
    /// Diffusion réduite σs′ (1/mm).
    pub scattering: [f32; 3],
    /// Absorption σa (1/mm).
    pub absorption: [f32; 3],
}

/// Peau foncée (« skin1 ») de Jensen, Marschner, Levoy et Hanrahan, SIGGRAPH 2001, table 1.
pub const JENSEN_DARK: SkinOptics = SkinOptics {
    scattering: [0.74, 0.88, 1.01],
    absorption: [0.032, 0.17, 0.48],
};
/// Peau claire (« skin2 ») de la même table.
pub const JENSEN_LIGHT: SkinOptics = SkinOptics {
    scattering: [1.09, 1.59, 1.79],
    absorption: [0.013, 0.070, 0.145],
};
/// Indice de réfraction de la peau dans cette table.
pub const JENSEN_IOR: f32 = 1.3;

/// Distance moyenne de diffusion 1/σtr (mm) mesurée sur 149 visages : Weyrich et coll.,
/// « Analysis of human faces using a measurement-based skin reflectance model », 2006.
pub const SPREAD_MM: [f32; 3] = [1.82, 1.02, 0.65];

/// Reflet de la peau vue de face : indice 1,4 (couche cornée et film gras).
pub const SKIN_F0: f32 = 0.0278;

/// Part de la lumière intérieure que la surface renvoie dedans (indice `eta`), forme de A.
fn boundary(eta: f32) -> f32 {
    let fdr = -1.440 / (eta * eta) + 0.710 / eta + 0.668 + 0.0636 * eta;
    (1.0 + fdr) / (1.0 - fdr)
}

impl SkinOptics {
    /// Part de lumière diffusée par une peau épaisse (dipôle intégré, Jensen et coll. 2001).
    #[must_use]
    pub fn reflectance(&self, eta: f32) -> [f32; 3] {
        std::array::from_fn(|k| {
            let (s, a) = (self.scattering[k], self.absorption[k]);
            dipole_reflectance(s / (s + a), eta)
        })
    }

    /// Distance de diffusion 1/σtr (mm), avec σtr = √(3 σa (σa + σs′)).
    #[must_use]
    pub fn spread_mm(&self) -> [f32; 3] {
        std::array::from_fn(|k| {
            let (s, a) = (self.scattering[k], self.absorption[k]);
            1.0 / (3.0 * a * (a + s)).sqrt()
        })
    }
}

/// Réflectance diffuse d'un milieu épais d'albédo réduit `albedo`.
fn dipole_reflectance(albedo: f32, eta: f32) -> f32 {
    let k = (3.0 * (1.0 - albedo).max(0.0)).sqrt();
    0.5 * albedo * (1.0 + (-4.0 / 3.0 * boundary(eta) * k).exp()) * (-k).exp()
}

/// Forme de l'étalement de Burley (« Extending the Disney BRDF to a BSDF with integrated
/// subsurface scattering », 2015) pour un albédo de surface `albedo` et une distance 1/σtr.
#[must_use]
pub fn burley_shape(albedo: f32) -> f32 {
    let d = albedo - 0.33;
    3.5 + 100.0 * d * d * d * d
}

/// Part de la lumière qui ressort par unité de surface à la distance `r` de son entrée,
/// divisée par l'albédo (son intégrale vaut 1). `r` et `spread` dans la même unité.
#[must_use]
pub fn burley_profile(r: f32, spread: f32, albedo: f32) -> f32 {
    let d = spread / burley_shape(albedo);
    let r = r.max(1e-6 * d);
    ((-r / d).exp() + (-r / (3.0 * d)).exp()) / (8.0 * std::f32::consts::PI * d * r)
}

/// Albédo d'une collision qui donne l'albédo de surface `albedo`. La formule de Chiang, Kutz et
/// Burley (2016) rend les peaux foncées 4 % trop claires : celle-ci suit à 1 % près la solution
/// exacte de Chandrasekhar pour un milieu isotrope profond, éclairé de partout.
#[must_use]
pub fn single_albedo(albedo: f32) -> f32 {
    let a = albedo.clamp(0.0, 0.999);
    1.0 - (-a * (4.941_38 + a * (-3.034_46 + a * (12.621_84 + a * (-21.521_9 + a * 15.349_81)))))
        .exp()
}

/// Libre parcours, en distances de diffusion 1/σtr, d'un milieu d'albédo de collision `alpha` :
/// la racine κ de κ = tanh(κ/α), exacte même quand la lumière est vite absorbée (la formule
/// √(3(1 − α)) ne vaut que près de 1).
#[must_use]
pub fn free_path(alpha: f32) -> f32 {
    let a = alpha.clamp(1e-3, 0.999_9);
    let mut k = (3.0 * (1.0 - a)).sqrt().min(1.0);
    for _ in 0..5 {
        let t = (k / a).tanh();
        k -= (k - t) / (1.0 - (1.0 - t * t) / a);
    }
    k.clamp(1e-3, 1.0)
}

/// Nombre moyen de collisions par unité de longueur pour la distance `spread` et l'albédo de
/// collision `alpha`.
#[must_use]
pub fn extinction(spread: f32, alpha: f32) -> f32 {
    1.0 / (spread * free_path(alpha)).max(1e-9)
}

/// Part de la lumière reçue au dos d'une lame d'épaisseur `thickness` (même unité que `spread`)
/// qui ressort devant : diffusion dans une lame, bords à 0,7104 libre parcours.
#[must_use]
pub fn slab_transmission(thickness: f32, spread: f32, albedo: f32) -> f32 {
    // Tout en distances de diffusion : q est le libre parcours. 4/3 : lumière entrante en cosinus.
    let q = free_path(single_albedo(albedo));
    let t = thickness.max(0.0) / spread.max(1e-9);
    (4.0 / 3.0 * q).sinh() / (t + 1.4208 * q).sinh() * (-0.36 * t * (-albedo / 0.095).exp()).exp()
}

/// Ce que devient la lumière entrée dans une lame, tiré au hasard collision par collision : part
/// ressortie du côté de l'entrée, part ressortie de l'autre côté, distance moyenne parcourue sur
/// la surface par ce qui revient. La même marche que l'image de référence.
#[must_use]
pub fn walk_slab(albedo: f32, spread: f32, thickness: f32, count: u32, seed: u64) -> [f32; 3] {
    let alpha = single_albedo(albedo);
    let sigma = extinction(spread, alpha);
    let mut state = seed ^ 0x9E37_79B9_7F4A_7C15;
    let mut rand = || {
        state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) >> 40) as f32 / (1u64 << 24) as f32
    };
    let (mut back, mut through, mut reach) = (0.0f64, 0.0f64, 0.0f64);
    for _ in 0..count {
        let (mut x, mut y, mut z) = (0.0f32, 0.0f32, 0.0f32);
        let mut cos = rand().sqrt().max(1e-4);
        let mut weight = 1.0f32;
        for _ in 0..4096 {
            let phi = std::f32::consts::TAU * rand();
            let sin = (1.0 - cos * cos).max(0.0).sqrt();
            let step = -(1.0 - rand()).max(1e-9).ln() / sigma;
            let next = z + cos * step;
            let gone = if next < 0.0 {
                -z / cos
            } else if next > thickness {
                (thickness - z) / cos
            } else {
                step
            };
            x += sin * phi.cos() * gone;
            y += sin * phi.sin() * gone;
            if next < 0.0 {
                back += f64::from(weight);
                reach += f64::from(weight * x.hypot(y));
                break;
            }
            if next > thickness {
                through += f64::from(weight);
                break;
            }
            z = next;
            weight *= alpha;
            if weight < 1e-4 {
                break;
            }
            cos = 2.0 * rand() - 1.0;
        }
    }
    let n = f64::from(count.max(1));
    [
        (back / n) as f32,
        (through / n) as f32,
        (reach / back.max(1e-9)) as f32,
    ]
}

/// Longueurs d'onde (nm) et absorption du sang riche en oxygène (1/mm, 150 g/L), d'après les
/// mesures rassemblées par Prahl.
const BLOOD: [(f32, f32); 17] = [
    (400.0, 142.0),
    (420.0, 257.0),
    (440.0, 55.0),
    (460.0, 23.8),
    (480.0, 14.3),
    (500.0, 11.2),
    (520.0, 12.9),
    (540.0, 28.5),
    (560.0, 17.4),
    (580.0, 26.8),
    (600.0, 1.71),
    (620.0, 0.50),
    (640.0, 0.24),
    (660.0, 0.17),
    (680.0, 0.15),
    (700.0, 0.155),
    (720.0, 0.18),
];

fn blood_absorption(nm: f32) -> f32 {
    let last = BLOOD.len() - 1;
    let x = ((nm - BLOOD[0].0) / 20.0).clamp(0.0, last as f32);
    let i = (x as usize).min(last - 1);
    let f = x - i as f32;
    // En logarithme : les valeurs couvrent trois ordres de grandeur.
    (BLOOD[i].1.ln() * (1.0 - f) + BLOOD[i + 1].1.ln() * f).exp()
}

/// Lobe des courbes de l'œil moyen (Wyman, Sloan et Shirley 2013).
fn lobe(nm: f32, center: f32, below: f32, above: f32) -> f32 {
    let t = (nm - center) * if nm < center { below } else { above };
    (-0.5 * t * t).exp()
}

fn eye_curves(nm: f32) -> [f32; 3] {
    [
        0.362 * lobe(nm, 442.0, 0.0624, 0.0374) + 1.056 * lobe(nm, 599.8, 0.0264, 0.0323)
            - 0.065 * lobe(nm, 501.1, 0.0490, 0.0382),
        0.821 * lobe(nm, 568.8, 0.0213, 0.0247) + 0.286 * lobe(nm, 530.9, 0.0613, 0.0322),
        1.217 * lobe(nm, 437.0, 0.0845, 0.0278) + 0.681 * lobe(nm, 459.0, 0.0385, 0.0725),
    ]
}

/// Part de lumière renvoyée par la peau à la longueur d'onde `nm` : l'épiderme absorbe et diffuse
/// un peu, le derme renvoie le reste.
fn spectrum(nm: f32, melanin: f32, blood: f32) -> f32 {
    let baseline = 0.0244 + 8.53 * (-(nm - 154.0) / 66.2).exp();
    let scattering = 4.6 * (nm / 500.0).powf(-1.421);
    // Derme : fibres de collagène, et `blood` part de sang.
    let absorption = blood * blood_absorption(nm) + baseline;
    let dermis = dipole_reflectance(scattering / (scattering + absorption), 1.4);
    // Épiderme de 0,06 mm : mélanosomes (Jacques), dans la part de volume `melanin`. Lame de
    // Kubelka et Munk : ce qu'elle renvoie seule garde une peau foncée brune, et non rouge.
    let absorbed = melanin * 6.6e10 * nm.powf(-3.33) + baseline;
    let (k, s) = (2.0 * absorbed, 0.75 * scattering);
    let a = (s + k) / s;
    let b = (a * a - 1.0).max(1e-9).sqrt();
    let (sinh, cosh) = ((b * s * 0.06).sinh(), (b * s * 0.06).cosh());
    let back = sinh / (a * sinh + b * cosh);
    let through = b / (a * sinh + b * cosh);
    back + through * through * dermis / (1.0 - back * dermis)
}

/// Teinte (RVB linéaire sous la lumière du jour) d'une peau de part de mélanosomes `melanin`
/// (0,013 peau très claire, 0,43 très foncée) et de part de sang `blood` (0,002 à 0,07).
#[must_use]
pub fn tone(melanin: f32, blood: f32) -> [f32; 3] {
    let (mut sum, mut white) = ([0.0f32; 3], [0.0f32; 3]);
    let mut nm = 400.0;
    while nm <= 720.0 {
        let r = spectrum(nm, melanin.clamp(0.0, 0.6), blood.clamp(0.0, 0.2));
        for (k, w) in eye_curves(nm).into_iter().enumerate() {
            sum[k] += r * w;
            white[k] += w;
        }
        nm += 10.0;
    }
    // Lumière du jour : le blanc de l'écran (D65) pour une surface qui renvoie tout.
    let x = 0.9505 * sum[0] / white[0];
    let y = sum[1] / white[1];
    let z = 1.0891 * sum[2] / white[2];
    [
        3.2406 * x - 1.5372 * y - 0.4986 * z,
        -0.9689 * x + 1.8758 * y + 0.0415 * z,
        0.0557 * x - 0.2040 * y + 1.0570 * z,
    ]
    .map(|c| c.clamp(0.002, 0.95))
}

/// Ce qu'une peau courbée renvoie de plus qu'une peau plate de même matière : sur une bosse de
/// courbure moyenne `bend` (1/m, inverse du rayon d'une boule), la lumière ressort plus vite ; dans
/// un creux, elle repart dans la chair. Même loi que `living_bent` (`living.wgsl`).
#[must_use]
pub fn bent_gain(bend: f32, spread: f32, albedo: f32) -> f32 {
    let x = (bend * spread).clamp(-0.3, 0.36);
    let dark = 1.0 / albedo.max(0.04);
    if x < 0.0 {
        1.0 + 1.35 * (1.0 - albedo) * x * (1.0 + x)
    } else {
        // Une peau foncée absorbe ce qui voyage : ressortir plus tôt lui profite bien plus.
        1.0 + x * (1.453 * (1.0 - albedo) + x * (0.56 * dark - 1.0))
    }
}

/// Teinte de peau `color` (RVB linéaire) ramenée à ce qu'une vraie peau renvoie : une couleur choisie
/// à l'œil pour paraître claire vaut souvent la neige, alors que la peau la plus claire renvoie la
/// moitié de la lumière (mesures de Jensen et coll.). La nuance ne change pas, les teintes foncées
/// non plus.
#[must_use]
pub fn plausible(color: [f32; 3]) -> [f32; 3] {
    let [r, g, b] = color;
    let bright = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    if bright <= 0.2 {
        return color;
    }
    let kept = 0.2 + 0.3 * (1.0 - (-(bright - 0.2) / 0.3).exp());
    color.map(|c| c * kept / bright)
}

/// Mélanine et sang dont la teinte est la plus proche de `color` (RVB linéaire) : ce qui permet
/// à une peau choisie par sa couleur de rougir ou de porter des taches de rousseur justes.
#[must_use]
pub fn composition(color: [f32; 3]) -> (f32, f32) {
    let gap = |melanin: f32, blood: f32| -> f32 {
        let t = tone(melanin, blood);
        (0..3)
            .map(|k| (t[k].max(1e-3) / color[k].max(1e-3)).ln().powi(2))
            .sum()
    };
    let (mut best, mut at) = (f32::MAX, (0.05f32, 0.02f32));
    let mut step = 1.0f32;
    for turn in 0..5 {
        let center = at;
        for i in -6i8..=6 {
            for j in -6i8..=6 {
                // Pas géométriques : l'œil juge les rapports.
                let (m0, b0) = if turn == 0 { (0.07, 0.015) } else { center };
                let m = (m0 * (f32::from(i) * 0.36 * step).exp()).clamp(0.002, 0.6);
                let b = (b0 * (f32::from(j) * 0.36 * step).exp()).clamp(0.001, 0.15);
                let g = gap(m, b);
                if g < best {
                    (best, at) = (g, (m, b));
                }
            }
        }
        step *= 0.3;
    }
    at
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Part de la lumière qui ressort d'une boule de rayon `radius` éclairée en un point, par une
    /// marche au hasard.
    fn ball(albedo: f32, radius: f32, count: u32) -> f32 {
        let alpha = single_albedo(albedo);
        let path = free_path(alpha);
        let mut state = 0x9e37_79b9_u32;
        let mut rand = || {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state as f32 / u32::MAX as f32
        };
        let mut back = 0.0;
        for _ in 0..count {
            let (s, a) = (rand().sqrt(), std::f32::consts::TAU * rand());
            let mut p = [0.0, 0.0, radius];
            let mut d = [s * a.cos(), s * a.sin(), -(1.0 - s * s).sqrt()];
            let mut weight = 1.0;
            while weight > 1e-3 {
                let step = -path * (1.0 - rand()).max(1e-9).ln();
                let b: f32 = (0..3).map(|k| p[k] * d[k]).sum();
                let c = p.iter().map(|v| v * v).sum::<f32>() - radius * radius;
                if step >= -b + (b * b - c).max(0.0).sqrt() {
                    back += weight;
                    break;
                }
                p = [0, 1, 2].map(|k| p[k] + d[k] * step);
                weight *= alpha;
                let (z, a) = (2.0 * rand() - 1.0, std::f32::consts::TAU * rand());
                let r = (1.0 - z * z).sqrt();
                d = [r * a.cos(), r * a.sin(), z];
            }
        }
        back / count as f32
    }

    #[test]
    fn une_bosse_rend_plus_de_lumiere_qu_une_joue_plate() {
        for albedo in [0.05, 0.1, 0.2, 0.4, 0.6] {
            // En distances de diffusion : 3 est le bout d'un nez, 16 une joue.
            for radius in [3.0, 4.0, 8.0, 16.0] {
                let real = ball(albedo, radius, 400_000) / albedo;
                let law = bent_gain(1.0 / radius, 1.0, albedo);
                assert!(
                    (law / real - 1.0).abs() < 0.03,
                    "albédo {albedo}, rayon {radius} : {law} au lieu de {real}"
                );
            }
        }
    }

    #[test]
    fn aucune_peau_n_est_plus_claire_que_la_plus_claire_des_vraies() {
        for color in [[0.93, 0.72, 0.6], [1.0; 3]] {
            let [_, g, _] = plausible(color);
            assert!((0.3..0.5).contains(&g), "vert renvoyé : {g}");
        }
        let dark = [0.2, 0.1, 0.06];
        assert_eq!(plausible(dark), dark);
        assert!(plausible([0.45; 3])[0] < plausible([0.6; 3])[0]);
    }

    #[test]
    fn les_peaux_de_jensen_renvoient_la_lumiere_publiee() {
        for (skin, expected) in [
            (JENSEN_LIGHT, [0.63, 0.44, 0.34]),
            (JENSEN_DARK, [0.44, 0.22, 0.13]),
        ] {
            let got = skin.reflectance(JENSEN_IOR);
            for k in 0..3 {
                assert!(
                    (got[k] / expected[k] - 1.0).abs() <= 0.10,
                    "{got:?} au lieu de {expected:?}"
                );
            }
        }
    }

    #[test]
    fn la_marche_rend_l_albedo_demande_et_s_etale_comme_burley() {
        for albedo in [0.13, 0.34, 0.63, 0.7] {
            let [back, _, reach] = walk_slab(albedo, 1.0, 1e6, 200_000, 7);
            assert!((back / albedo - 1.0).abs() < 0.05, "{back} pour {albedo}");
            // Moyenne de r pour la forme de Burley : ∫ r² R dr · 2π = 2,5 d.
            let d = 1.0 / burley_shape(albedo);
            assert!(
                (reach / (2.5 * d) - 1.0).abs() < 0.15,
                "étalement {reach} au lieu de {} pour {albedo}",
                2.5 * d
            );
        }
    }

    #[test]
    fn l_etalement_de_burley_garde_la_lumiere() {
        let mut total = 0.0;
        let dr = 0.001;
        for i in 0..40_000 {
            let r = (i as f32 + 0.5) * dr;
            total += burley_profile(r, 1.0, 0.5) * std::f32::consts::TAU * r * dr;
        }
        assert!((total - 1.0).abs() < 0.01, "{total}");
    }

    #[test]
    fn une_oreille_laisse_passer_ce_que_la_marche_laisse_passer() {
        for albedo in [0.05, 0.1, 0.25, 0.5, 0.7] {
            for thickness in [1.0, 2.0, 4.0] {
                let [_, through, _] = walk_slab(albedo, 1.0, thickness, 200_000, 11);
                let law = slab_transmission(thickness, 1.0, albedo);
                assert!(
                    (law / through - 1.0).abs() < 0.12,
                    "albédo {albedo}, épaisseur {thickness} : {law} au lieu de {through}"
                );
            }
        }
    }

    #[test]
    fn la_melanine_fonce_et_le_sang_rougit() {
        let (fair, dark) = (tone(0.015, 0.02), tone(0.35, 0.02));
        assert!(
            fair[0] > 0.5 && fair[0] > fair[1] && fair[1] > fair[2],
            "{fair:?}"
        );
        assert!(dark[0] < 0.2 && dark[0] > dark[2], "{dark:?}");
        let flushed = tone(0.015, 0.06);
        assert!(
            flushed[1] / flushed[0] < fair[1] / fair[0] * 0.9,
            "{flushed:?}"
        );
    }

    #[test]
    fn la_composition_retrouve_la_teinte() {
        for (m, b) in [(0.02, 0.03), (0.1, 0.02), (0.3, 0.015)] {
            let wanted = tone(m, b);
            let (m2, b2) = composition(wanted);
            let got = tone(m2, b2);
            for k in 0..3 {
                assert!(
                    (got[k] / wanted[k] - 1.0).abs() < 0.03,
                    "{got:?} {wanted:?}"
                );
            }
        }
    }
}
