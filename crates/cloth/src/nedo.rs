//! Poids NeDO (`.senedo`) et inférence de référence sur CPU.
//!
//! Le réseau (`LearnedOptimizer` de <https://github.com/zhojyu/nedo>, Apache 2.0, ≈ 113 000
//! paramètres) propose à chaque itération une mise à jour par sommet à partir du gradient de
//! l'énergie et d'un court historique : encodeur 9 → 96 → 96, un bloc de graphe (moyenne
//! des voisins + MLP 96 → 384 → 96), tête de direction (tanh) et tête d'échelle (log du pas,
//! une valeur par axe pour tout le vêtement).

// Boucles indexées : même écriture que les shaders WGSL (un fil par sommet).
#![allow(clippy::needless_range_loop)]

use std::path::Path;

use glam::DVec3;
use serde::Deserialize;

use crate::{ClothError, mesh::Csr};

/// Largeur des couches cachées.
pub const WIDTH: usize = 96;
/// Largeur du MLP du bloc de graphe.
pub const MLP_WIDTH: usize = 4 * WIDTH;
/// Version du format `.senedo` lue.
pub const SENEDO_VERSION: u32 = 1;
const MAGIC: &[u8; 8] = b"SENEDO\0\0";
const TINY: f64 = f32::MIN_POSITIVE as f64;

/// Tenseurs attendus, dans l'ordre du fichier (identique à `tools/nedo/convert.py`).
pub const TENSORS: [(&str, &[usize]); 24] = [
    ("input_encoder.0.weight", &[96, 9]),
    ("input_encoder.0.bias", &[96]),
    ("input_encoder.2.weight", &[96, 96]),
    ("input_encoder.2.bias", &[96]),
    ("blocks.0.norm1.weight", &[96]),
    ("blocks.0.norm1.bias", &[96]),
    ("blocks.0.projection.weight", &[96, 96]),
    ("blocks.0.projection.bias", &[96]),
    ("blocks.0.norm2.weight", &[96]),
    ("blocks.0.norm2.bias", &[96]),
    ("blocks.0.mlp.0.weight", &[384, 96]),
    ("blocks.0.mlp.0.bias", &[384]),
    ("blocks.0.mlp.2.weight", &[96, 384]),
    ("blocks.0.mlp.2.bias", &[96]),
    ("output_norm.weight", &[96]),
    ("output_norm.bias", &[96]),
    ("direction_head.0.weight", &[96, 96]),
    ("direction_head.0.bias", &[96]),
    ("direction_head.2.weight", &[3, 96]),
    ("direction_head.2.bias", &[3]),
    ("scale_head.0.weight", &[96, 96]),
    ("scale_head.0.bias", &[96]),
    ("scale_head.2.weight", &[3, 96]),
    ("scale_head.2.bias", &[3]),
];

#[derive(Deserialize)]
struct Header {
    version: u32,
    width: usize,
    depth: usize,
    initial_scale: f32,
    #[serde(default = "default_eps")]
    layer_norm_eps: f32,
    tensors: Vec<TensorEntry>,
}

fn default_eps() -> f32 {
    1e-5
}

#[derive(Deserialize)]
struct TensorEntry {
    name: String,
    shape: Vec<usize>,
    offset: usize,
    count: usize,
}

/// Poids du réseau NeDO, à plat dans l'ordre de [`TENSORS`].
#[derive(Debug, Clone, PartialEq)]
pub struct NedoWeights {
    /// Origine (chemin) pour les messages.
    pub origin: String,
    /// Tous les poids.
    pub data: Vec<f32>,
    /// Échelle initiale du pas (log_scale de départ = ln).
    pub initial_scale: f32,
    /// Epsilon des LayerNorm.
    pub layer_norm_eps: f32,
}

impl NedoWeights {
    /// Lit un fichier `.senedo`.
    ///
    /// # Errors
    /// [`ClothError::Weights`] : fichier absent, magie, version ou tenseurs inattendus.
    pub fn from_file(path: impl AsRef<Path>) -> Result<Self, ClothError> {
        let path = path.as_ref();
        let origin = path.display().to_string();
        let bytes = std::fs::read(path).map_err(|e| ClothError::Weights {
            origin: origin.clone(),
            message: format!(
                "lecture impossible ({e}) ; convertir un checkpoint avec tools/nedo/convert.py"
            ),
        })?;
        Self::from_bytes(&bytes, &origin)
    }

    /// Lit un `.senedo` en mémoire.
    ///
    /// # Errors
    /// Voir [`Self::from_file`].
    pub fn from_bytes(bytes: &[u8], origin: &str) -> Result<Self, ClothError> {
        let fail = |message: String| ClothError::Weights {
            origin: origin.to_owned(),
            message,
        };
        if bytes.get(..8) != Some(MAGIC.as_slice()) {
            return Err(fail(
                "pas un fichier .senedo (magie « SENEDO » absente)".to_owned(),
            ));
        }
        let len = bytes
            .get(8..12)
            .and_then(|b| b.try_into().ok())
            .map(u32::from_le_bytes)
            .ok_or_else(|| fail("en-tête tronqué".to_owned()))? as usize;
        let head = bytes
            .get(12..12 + len)
            .ok_or_else(|| fail("en-tête JSON tronqué".to_owned()))?;
        let header: Header = serde_json::from_slice(head)
            .map_err(|e| fail(format!("en-tête JSON invalide : {e}")))?;
        if header.version != SENEDO_VERSION {
            return Err(fail(format!(
                "version {} ; version lue par ce moteur : {SENEDO_VERSION}",
                header.version
            )));
        }
        if header.width != WIDTH || header.depth != 1 {
            return Err(fail(format!(
                "architecture width={} depth={} ; seule width=96 depth=1 est prise en charge",
                header.width, header.depth
            )));
        }
        let mut expected_offset = 0;
        for (i, (name, shape)) in TENSORS.iter().enumerate() {
            let entry = header.tensors.get(i).ok_or_else(|| {
                fail(format!(
                    "tenseur « {name} » absent ({} présents)",
                    header.tensors.len()
                ))
            })?;
            let count: usize = shape.iter().product();
            if entry.name != *name
                || entry.shape != *shape
                || entry.count != count
                || entry.offset != expected_offset
            {
                return Err(fail(format!(
                    "tenseur n° {i} : « {} » {:?} (décalage {}) ; attendu « {name} » {shape:?} \
                     (décalage {expected_offset})",
                    entry.name, entry.shape, entry.offset
                )));
            }
            expected_offset += count;
        }
        let start = (12 + len).div_ceil(4) * 4;
        let raw = bytes
            .get(start..start + expected_offset * 4)
            .ok_or_else(|| {
                fail(format!(
                    "données tronquées : {expected_offset} poids attendus, {} octets restants",
                    bytes.len().saturating_sub(start)
                ))
            })?;
        let data = raw
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
            .collect();
        Ok(Self {
            origin: origin.to_owned(),
            data,
            initial_scale: header.initial_scale,
            layer_norm_eps: header.layer_norm_eps,
        })
    }

    /// Décalage (en f32) du tenseur `name` dans [`Self::data`].
    #[must_use]
    pub fn offset(name: &str) -> Option<usize> {
        let mut offset = 0;
        for (n, shape) in TENSORS {
            if n == name {
                return Some(offset);
            }
            offset += shape.iter().product::<usize>();
        }
        None
    }

    fn tensor(&self, name: &str) -> &[f32] {
        let mut offset = 0;
        for (n, shape) in TENSORS {
            let count: usize = shape.iter().product();
            if n == name {
                return self.data.get(offset..offset + count).unwrap_or(&[]);
            }
            offset += count;
        }
        &[]
    }

    fn linear(&self, prefix: &str, input: &[f64], out: usize) -> Vec<f64> {
        let w = self.tensor(&format!("{prefix}.weight"));
        let b = self.tensor(&format!("{prefix}.bias"));
        let n = input.len();
        (0..out)
            .map(|o| {
                let row = &w[o * n..(o + 1) * n];
                f64::from(b[o])
                    + row
                        .iter()
                        .zip(input)
                        .map(|(w, x)| f64::from(*w) * x)
                        .sum::<f64>()
            })
            .collect()
    }

    fn layer_norm(&self, prefix: &str, x: &[f64]) -> Vec<f64> {
        let w = self.tensor(&format!("{prefix}.weight"));
        let b = self.tensor(&format!("{prefix}.bias"));
        let n = x.len() as f64;
        let mean = x.iter().sum::<f64>() / n;
        let var = x.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / n;
        let inv = 1.0 / (var + f64::from(self.layer_norm_eps)).sqrt();
        x.iter()
            .enumerate()
            .map(|(i, v)| (v - mean) * inv * f64::from(w[i]) + f64::from(b[i]))
            .collect()
    }
}

/// Historique de l'optimiseur appris (conservé d'une itération et d'un pas à l'autre).
#[derive(Debug, Clone, PartialEq)]
pub struct NedoHistory {
    /// Gradient brut de l'itération précédente (sommets épinglés à 0).
    pub last_gradient: Vec<DVec3>,
    /// Déplacement effectivement appliqué à l'itération précédente.
    pub last_update: Vec<DVec3>,
    /// Log du pas par axe.
    pub log_scale: [f64; 3],
}

impl NedoHistory {
    /// Historique vide pour `n` sommets.
    #[must_use]
    pub fn new(n: usize, initial_scale: f32) -> Self {
        Self {
            last_gradient: vec![DVec3::ZERO; n],
            last_update: vec![DVec3::ZERO; n],
            log_scale: [f64::from(initial_scale).ln(); 3],
        }
    }
}

/// Résultat d'une inférence.
#[derive(Debug, Clone, PartialEq)]
pub struct NedoOutput {
    /// Mise à jour proposée pour chaque sommet.
    pub update: Vec<DVec3>,
    /// Nouveau log du pas (non plafonné).
    pub log_scale: [f64; 3],
    /// Gradient brut (épinglés à 0) : futur `last_gradient`.
    pub raw_gradient: Vec<DVec3>,
}

fn soft_clip(x: f64) -> f64 {
    10.0 * (x / 10.0).tanh()
}

fn silu(x: f64) -> f64 {
    x / (1.0 + (-x).exp())
}

/// erf (Numerical Recipes « erfcc », erreur relative < 1,2e-7) — même formule en WGSL.
#[must_use]
pub fn erf(x: f64) -> f64 {
    let z = x.abs();
    let t = 1.0 / (1.0 + 0.5 * z);
    let poly = -z * z - 1.265_512_23
        + t * (1.000_023_68
            + t * (0.374_091_96
                + t * (0.096_784_18
                    + t * (-0.186_288_06
                        + t * (0.278_868_07
                            + t * (-1.135_203_98
                                + t * (1.488_515_87 + t * (-0.822_152_23 + t * 0.170_872_77))))))));
    let erfc = t * poly.exp();
    if x >= 0.0 { 1.0 - erfc } else { erfc - 1.0 }
}

fn gelu(x: f64) -> f64 {
    0.5 * x * (1.0 + erf(x / std::f64::consts::SQRT_2))
}

/// Inférence NeDO sur CPU (référence des shaders, f64).
#[must_use]
pub fn forward_cpu(
    weights: &NedoWeights,
    neighbors: &Csr,
    gradient: &[DVec3],
    history: &NedoHistory,
    pinned: &[bool],
) -> NedoOutput {
    let n = gradient.len();
    let raw: Vec<DVec3> = gradient
        .iter()
        .zip(pinned)
        .map(|(g, p)| if *p { DVec3::ZERO } else { *g })
        .collect();
    let peak = raw
        .iter()
        .map(|g| g.abs().max_element())
        .fold(0.0, f64::max);
    let div = if peak > 0.0 { peak } else { 1.0 };
    let free = pinned.iter().filter(|p| !**p).count();
    let count = (free * 3).max(1) as f64;
    let ms = raw.iter().map(|g| (*g / div).length_squared()).sum::<f64>() / count;
    let rms = (peak * ms.max(TINY).sqrt()).max(TINY);
    let scale = history.log_scale.map(|l| l.exp().max(TINY));

    let mut h0 = Vec::with_capacity(n);
    let mut n1 = Vec::with_capacity(n);
    for i in 0..n {
        let mask = |v: DVec3| if pinned[i] { DVec3::ZERO } else { v };
        let lg = mask(history.last_gradient[i]);
        let lu = mask(history.last_update[i]);
        let features = [
            soft_clip(raw[i].x / rms),
            soft_clip(raw[i].y / rms),
            soft_clip(raw[i].z / rms),
            soft_clip(lg.x / rms),
            soft_clip(lg.y / rms),
            soft_clip(lg.z / rms),
            soft_clip(lu.x / scale[0]),
            soft_clip(lu.y / scale[1]),
            soft_clip(lu.z / scale[2]),
        ];
        let a: Vec<f64> = weights
            .linear("input_encoder.0", &features, WIDTH)
            .into_iter()
            .map(silu)
            .collect();
        let h = weights.linear("input_encoder.2", &a, WIDTH);
        n1.push(weights.layer_norm("blocks.0.norm1", &h));
        h0.push(h);
    }
    let mut outn = Vec::with_capacity(n);
    let mut update_dir = Vec::with_capacity(n);
    for i in 0..n {
        let row = neighbors.row(i);
        let mut mean = vec![0.0; WIDTH];
        for &j in row {
            for (m, v) in mean.iter_mut().zip(&n1[j as usize]) {
                *m += v;
            }
        }
        for m in &mut mean {
            *m /= row.len().max(1) as f64;
        }
        let proj = weights.linear("blocks.0.projection", &mean, WIDTH);
        let h1: Vec<f64> = h0[i].iter().zip(&proj).map(|(a, b)| a + b).collect();
        let n2 = weights.layer_norm("blocks.0.norm2", &h1);
        let mid: Vec<f64> = weights
            .linear("blocks.0.mlp.0", &n2, MLP_WIDTH)
            .into_iter()
            .map(gelu)
            .collect();
        let mlp = weights.linear("blocks.0.mlp.2", &mid, WIDTH);
        let h2: Vec<f64> = h1.iter().zip(&mlp).map(|(a, b)| a + b).collect();
        let on = weights.layer_norm("output_norm", &h2);
        let d1: Vec<f64> = weights
            .linear("direction_head.0", &on, WIDTH)
            .into_iter()
            .map(silu)
            .collect();
        let d = weights.linear("direction_head.2", &d1, 3);
        update_dir.push(DVec3::new(d[0].tanh(), d[1].tanh(), d[2].tanh()));
        outn.push(on);
    }
    let mut pooled = vec![0.0; WIDTH];
    for on in &outn {
        for (p, v) in pooled.iter_mut().zip(on) {
            *p += v;
        }
    }
    for p in &mut pooled {
        *p /= n.max(1) as f64;
    }
    let s1: Vec<f64> = weights
        .linear("scale_head.0", &pooled, WIDTH)
        .into_iter()
        .map(silu)
        .collect();
    let z = weights.linear("scale_head.2", &s1, 3);
    let mut log_scale = [0.0; 3];
    for a in 0..3 {
        let controller = 2.0 * (z[a] / 2.0).tanh() - 1.0;
        log_scale[a] = (history.log_scale[a] + controller).max(-20.0);
    }
    let step = DVec3::from_array(log_scale.map(f64::exp));
    NedoOutput {
        update: update_dir.into_iter().map(|d| d * step).collect(),
        log_scale,
        raw_gradient: raw,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn erf_is_accurate() {
        // Valeurs de référence (erf exacte).
        for (x, e) in [
            (0.0, 0.0),
            (0.5, 0.520_499_877_8),
            (1.0, 0.842_700_792_9),
            (-2.0, -0.995_322_265),
        ] {
            assert!((erf(x) - e).abs() < 2e-7, "erf({x}) = {}", erf(x));
        }
    }

    #[test]
    fn offsets_are_cumulative() {
        assert_eq!(NedoWeights::offset("input_encoder.0.weight"), Some(0));
        assert_eq!(NedoWeights::offset("input_encoder.0.bias"), Some(864));
        assert_eq!(NedoWeights::offset("scale_head.2.bias"), Some(113_571));
        assert_eq!(NedoWeights::offset("inconnu"), None);
    }

    #[test]
    fn rejects_garbage() {
        let err = NedoWeights::from_bytes(b"pas un fichier", "x.senedo").unwrap_err();
        assert!(err.to_string().contains("SENEDO"), "{err}");
    }
}
