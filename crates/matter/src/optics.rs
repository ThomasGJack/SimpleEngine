//! Couleur calculée depuis l'indice optique complexe, sans couleur saisie à la main.

use serde::Serialize;

/// Nombre de longueurs d'onde : 380 à 780 nm tous les 10 nm.
pub(crate) const SAMPLES: usize = 41;

/// Indice optique complexe mesuré `n + ik` dans le visible.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Spectrum {
    /// Identifiant (`gold`).
    pub id: String,
    /// Source.
    pub source: String,
    /// Page de la source.
    pub page: String,
    /// Article qui a mesuré ces indices.
    pub reference: String,
    /// `false` : la source ne donne que `n`, l'extinction est tenue pour nulle.
    pub extinction_measured: bool,
    /// Indice, de 380 à 780 nm tous les 10 nm.
    pub n: Vec<f64>,
    /// Extinction, aux mêmes longueurs d'onde.
    pub k: Vec<f64>,
    /// Diffusion réduite dans la masse (1/m), quand elle est connue.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scattering: Option<Vec<f64>>,
    /// Origine de la diffusion.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scattering_note: Option<String>,
}

impl Spectrum {
    /// Absorption (1/m) à chaque longueur d'onde, depuis l'extinction.
    #[must_use]
    pub fn absorption(&self) -> Vec<f64> {
        self.k
            .iter()
            .enumerate()
            .map(|(i, k)| 4.0 * std::f64::consts::PI * k / (Self::wavelength(i) * 1e-9))
            .collect()
    }

    /// Longueur d'onde (nm) de l'échantillon `index`.
    #[must_use]
    pub fn wavelength(index: usize) -> f64 {
        380.0 + 10.0 * index as f64
    }

    /// Part de lumière réfléchie de face dans l'air (Fresnel), par échantillon.
    #[must_use]
    pub fn reflectance(&self) -> Vec<f64> {
        self.n
            .iter()
            .zip(&self.k)
            .map(|(n, k)| ((n - 1.0).powi(2) + k * k) / ((n + 1.0).powi(2) + k * k))
            .collect()
    }

    /// Part de lumière transmise à travers `thickness` mètres (Beer-Lambert), par échantillon.
    #[must_use]
    pub fn transmittance(&self, thickness: f64) -> Vec<f64> {
        self.absorption()
            .iter()
            .map(|a| (-a * thickness).exp())
            .collect()
    }
}

/// Observateur CIE 1931 et illuminant D65 aux mêmes longueurs d'onde.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Observer {
    pub x: Vec<f64>,
    pub y: Vec<f64>,
    pub z: Vec<f64>,
    pub d65: Vec<f64>,
}

impl Observer {
    /// Couleur sRVB linéaire d'une surface éclairée en D65, bornée à la gamme affichable.
    pub fn color(&self, values: &[f64]) -> [f32; 3] {
        let mut xyz = [0.0; 3];
        let mut white = [0.0; 3];
        for i in 0..SAMPLES {
            for (c, curve) in [&self.x, &self.y, &self.z].into_iter().enumerate() {
                let weight = curve[i] * self.d65[i];
                white[c] += weight;
                xyz[c] += weight * values[i];
            }
        }
        // Le blanc parfait donne exactement (1, 1, 1) : on ramène chaque composante au D65 sRVB.
        let [x, y, z] = [
            xyz[0] / white[0] * 0.950_47,
            xyz[1] / white[1],
            xyz[2] / white[2] * 1.088_83,
        ];
        [
            3.240_454 * x - 1.537_139 * y - 0.498_531 * z,
            -0.969_266 * x + 1.876_011 * y + 0.041_556 * z,
            0.055_643 * x - 0.204_026 * y + 1.057_225 * z,
        ]
        .map(|c| c.clamp(0.0, 1.0) as f32)
    }
}

/// Couleur de réflexion à incidence normale d'une surface polie, calculée depuis `n` et `k`.
#[must_use]
pub fn reflectance_color(library: &crate::Library, spectrum: &Spectrum) -> [f32; 3] {
    library.observer().color(&spectrum.reflectance())
}

/// Couleur de la lumière blanche après `thickness` mètres de matière transparente.
#[must_use]
pub fn attenuation(library: &crate::Library, spectrum: &Spectrum, thickness: f64) -> [f32; 3] {
    library.observer().color(&spectrum.transmittance(thickness))
}

/// Couleur d'une surface poreuse mouillée : la lumière diffusée est en partie renvoyée vers
/// la matière par le film d'eau (Ångström 1925 ; Lekner et Dorf 1988, part renvoyée 0,474
/// pour un indice de 1,333), donc absorbée plus souvent.
#[must_use]
pub fn wet_color(dry: [f32; 3]) -> [f32; 3] {
    const RETURNED: f32 = 0.474;
    dry.map(|albedo| albedo * (1.0 - RETURNED) / (1.0 - RETURNED * albedo))
}
