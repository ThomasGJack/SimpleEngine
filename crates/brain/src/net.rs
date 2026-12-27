//! Petits réseaux de neurones en Rust pur : MLP et cellule GRU, poids `f32` ou `i8`.
//!
//! L'inférence est déterministe : produits scalaires en ordre fixe, activations
//! approchées sans fonction de la bibliothèque standard, quantification exacte en entiers.
//! Les poids sont rangés dans un fichier binaire `.sebrain.bin` (voir [`Network::to_bytes`]).

use crate::error::{BrainError, BrainResult};
use crate::math::{BrainRng, dot_f32, dot_i16, quantize_127, sigmoid, tanh, tanh_in_place};
use crate::spec::{Activation, BrainSpec, NetKind, Precision};

/// Signature du fichier de poids.
pub const WEIGHTS_MAGIC: &[u8; 8] = b"SEBRAINW";
/// Version du fichier de poids.
pub const WEIGHTS_VERSION: u32 = 1;

/// Matrice de poids (`rows` sorties × `cols` entrées).
#[derive(Debug, Clone, PartialEq)]
pub enum Matrix {
    /// Flottants 32 bits.
    F32 {
        /// Lignes.
        rows: usize,
        /// Colonnes.
        cols: usize,
        /// Valeurs ligne par ligne.
        data: Vec<f32>,
    },
    /// Entiers 8 bits, une échelle par ligne (valeur = q × échelle).
    I8 {
        /// Lignes.
        rows: usize,
        /// Colonnes.
        cols: usize,
        /// Valeurs quantifiées.
        data: Vec<i8>,
        /// Échelle de chaque ligne.
        scales: Vec<f32>,
        /// Mêmes valeurs élargies en `i16` pour le calcul (SIMD `pmaddwd`, 2× plus rapide
        /// qu'en `i8` sur les processeurs sans SSE4) ; le fichier reste en `i8`.
        wide: Vec<i16>,
    },
}

impl Matrix {
    /// Matrice `i8` (prépare la copie élargie de calcul).
    #[must_use]
    pub fn new_i8(rows: usize, cols: usize, data: Vec<i8>, scales: Vec<f32>) -> Self {
        // Lignes complétées de zéros jusqu'à un multiple de 16 : pas de reste scalaire.
        let stride = cols.next_multiple_of(16).max(16);
        let mut wide = vec![0i16; rows * stride];
        for r in 0..rows {
            for c in 0..cols {
                wide[r * stride + c] = i16::from(data[r * cols + c]);
            }
        }
        Self::I8 {
            rows,
            cols,
            data,
            scales,
            wide,
        }
    }

    /// Lignes.
    #[must_use]
    pub fn rows(&self) -> usize {
        match self {
            Self::F32 { rows, .. } | Self::I8 { rows, .. } => *rows,
        }
    }

    /// Colonnes.
    #[must_use]
    pub fn cols(&self) -> usize {
        match self {
            Self::F32 { cols, .. } | Self::I8 { cols, .. } => *cols,
        }
    }

    /// Quantifie en `i8` (échelle = max |w| / 127 par ligne).
    #[must_use]
    pub fn quantize(&self) -> Self {
        match self {
            Self::I8 { .. } => self.clone(),
            Self::F32 { rows, cols, data } => {
                let mut q = Vec::with_capacity(data.len());
                let mut scales = Vec::with_capacity(*rows);
                for r in 0..*rows {
                    let row = &data[r * cols..(r + 1) * cols];
                    let max = row.iter().fold(0.0f32, |m, v| m.max(v.abs()));
                    let s = if max > 0.0 { max / 127.0 } else { 1.0 };
                    scales.push(s);
                    q.extend(
                        row.iter()
                            .map(|v| (v / s).round().clamp(-127.0, 127.0) as i8),
                    );
                }
                Self::new_i8(*rows, *cols, q, scales)
            }
        }
    }

    /// `out[i] = (W · x)[i] + b[i]`.
    fn matvec(&self, x: &[f32], b: &[f32], qx: &mut Vec<i16>, out: &mut Vec<f32>) {
        out.clear();
        match self {
            Self::F32 { rows, cols, data } => {
                for r in 0..*rows {
                    out.push(dot_f32(&data[r * cols..(r + 1) * cols], x) + b[r]);
                }
            }
            Self::I8 {
                rows,
                cols,
                scales,
                wide,
                ..
            } => {
                let max = x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
                if max == 0.0 {
                    out.extend_from_slice(&b[..*rows]);
                    return;
                }
                let sx = max / 127.0;
                let inv = 127.0 / max;
                let stride = cols.next_multiple_of(16).max(16);
                qx.clear();
                qx.extend(x.iter().map(|v| quantize_127(v * inv)));
                qx.resize(stride, 0);
                for ((row, s), bias) in wide.chunks_exact(stride).zip(scales).zip(b).take(*rows) {
                    out.push(dot_i16(row, qx) as f32 * (s * sx) + bias);
                }
            }
        }
    }
}

impl Matrix {
    /// Phase 102 : `n` produits d'un coup (`xs` = `n` lignes de `cols` valeurs, `out` =
    /// `n` lignes de `rows` valeurs). Chaque ligne de poids est lue une seule fois pour
    /// tout le lot (meilleur usage du cache) ; chaque résultat est calculé exactement comme
    /// par `matvec` : bit pour bit identique.
    fn matmat(
        &self,
        xs: &[f32],
        n: usize,
        b: &[f32],
        qx: &mut Vec<i16>,
        sx: &mut Vec<f32>,
        out: &mut Vec<f32>,
    ) {
        let (rows, cols) = (self.rows(), self.cols());
        out.clear();
        out.resize(n * rows, 0.0);
        match self {
            Self::F32 { data, .. } => {
                for r in 0..rows {
                    let w = &data[r * cols..(r + 1) * cols];
                    for s in 0..n {
                        out[s * rows + r] = dot_f32(w, &xs[s * cols..(s + 1) * cols]) + b[r];
                    }
                }
            }
            Self::I8 { scales, wide, .. } => {
                let stride = cols.next_multiple_of(16).max(16);
                qx.clear();
                qx.resize(n * stride, 0);
                sx.clear();
                for s in 0..n {
                    let x = &xs[s * cols..(s + 1) * cols];
                    let max = x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
                    if max == 0.0 {
                        sx.push(0.0);
                        continue;
                    }
                    sx.push(max / 127.0);
                    let inv = 127.0 / max;
                    for (q, v) in qx[s * stride..s * stride + cols].iter_mut().zip(x) {
                        *q = quantize_127(v * inv);
                    }
                }
                for (r, ((row, scale), bias)) in wide
                    .chunks_exact(stride)
                    .zip(scales)
                    .zip(b)
                    .take(rows)
                    .enumerate()
                {
                    for s in 0..n {
                        out[s * rows + r] = if sx[s] == 0.0 {
                            *bias
                        } else {
                            dot_i16(row, &qx[s * stride..(s + 1) * stride]) as f32 * (scale * sx[s])
                                + bias
                        };
                    }
                }
            }
        }
    }
}

/// Tampons de l'inférence groupée ([`Network::forward_batch`]).
#[derive(Debug, Default, Clone)]
pub struct BatchScratch {
    a: Vec<f32>,
    b: Vec<f32>,
    c: Vec<f32>,
    q: Vec<i16>,
    sx: Vec<f32>,
}

/// Couche dense.
#[derive(Debug, Clone, PartialEq)]
pub struct Dense {
    /// Poids.
    pub w: Matrix,
    /// Biais (toujours en `f32`).
    pub b: Vec<f32>,
}

impl Dense {
    fn random(rng: &mut BrainRng, inputs: usize, outputs: usize) -> Self {
        // Initialisation uniforme de Glorot.
        let limit = (6.0 / (inputs + outputs) as f32).sqrt();
        let data = (0..inputs * outputs)
            .map(|_| rng.signed() * limit)
            .collect();
        Self {
            w: Matrix::F32 {
                rows: outputs,
                cols: inputs,
                data,
            },
            b: vec![0.0; outputs],
        }
    }

    fn quantize(&self) -> Self {
        Self {
            w: self.w.quantize(),
            b: self.b.clone(),
        }
    }
}

/// Cellule GRU : portes `z` (mise à jour), `r` (oubli) et candidat `n`, sur `[x ; h]`.
#[derive(Debug, Clone, PartialEq)]
pub struct Gru {
    /// Porte de mise à jour.
    pub z: Dense,
    /// Porte d'oubli.
    pub r: Dense,
    /// Candidat.
    pub n: Dense,
}

/// Tampons réutilisés d'une décision à l'autre (aucune allocation par décision).
#[derive(Debug, Default, Clone)]
pub struct Scratch {
    a: Vec<f32>,
    b: Vec<f32>,
    c: Vec<f32>,
    q: Vec<i16>,
}

/// Réseau d'un cerveau.
#[derive(Debug, Clone, PartialEq)]
pub struct Network {
    /// Architecture.
    pub kind: NetKind,
    /// Activation des couches cachées denses.
    pub activation: Activation,
    /// Entrées.
    pub inputs: usize,
    /// Sorties.
    pub outputs: usize,
    /// Cellule récurrente (`gru`).
    pub gru: Option<Gru>,
    /// Couches denses (la dernière donne les sorties, sans activation).
    pub layers: Vec<Dense>,
}

/// Formes `(lignes, colonnes)` des tenseurs dans l'ordre du fichier, avec un drapeau
/// « matrice » (true) ou « biais » (false).
fn shapes(spec: &BrainSpec) -> Vec<(usize, usize, bool)> {
    let mut out = Vec::new();
    let mut prev = spec.inputs();
    let mut dense: &[usize] = &spec.hidden;
    if spec.kind == NetKind::Gru {
        let h = spec.hidden[0];
        for _ in 0..3 {
            out.push((h, prev + h, true));
            out.push((1, h, false));
        }
        prev = h;
        dense = &spec.hidden[1..];
    }
    for &size in dense.iter().chain(std::iter::once(&spec.outputs())) {
        out.push((size, prev, true));
        out.push((1, size, false));
        prev = size;
    }
    out
}

impl Network {
    /// Nouveau réseau aux poids aléatoires (graine fixe → mêmes poids), en `f32`.
    #[must_use]
    pub fn random(spec: &BrainSpec, seed: u64) -> Self {
        let mut rng = BrainRng::new(seed);
        let inputs = spec.inputs();
        let mut prev = inputs;
        let mut dense: &[usize] = &spec.hidden;
        let gru = if spec.kind == NetKind::Gru {
            let h = spec.hidden[0];
            let g = Gru {
                z: Dense::random(&mut rng, inputs + h, h),
                r: Dense::random(&mut rng, inputs + h, h),
                n: Dense::random(&mut rng, inputs + h, h),
            };
            prev = h;
            dense = &spec.hidden[1..];
            Some(g)
        } else {
            None
        };
        let mut layers = Vec::new();
        for &size in dense.iter().chain(std::iter::once(&spec.outputs())) {
            layers.push(Dense::random(&mut rng, prev, size));
            prev = size;
        }
        Self {
            kind: spec.kind,
            activation: spec.activation,
            inputs,
            outputs: spec.outputs(),
            gru,
            layers,
        }
    }

    /// Copie aux poids quantifiés en `i8`.
    #[must_use]
    pub fn quantize(&self) -> Self {
        Self {
            gru: self.gru.as_ref().map(|g| Gru {
                z: g.z.quantize(),
                r: g.r.quantize(),
                n: g.n.quantize(),
            }),
            layers: self.layers.iter().map(Dense::quantize).collect(),
            ..self.clone()
        }
    }

    /// Précision des poids.
    #[must_use]
    pub fn precision(&self) -> Precision {
        match self.layers.first().map(|l| &l.w) {
            Some(Matrix::I8 { .. }) => Precision::I8,
            _ => Precision::F32,
        }
    }

    /// Taille de la mémoire récurrente (0 pour un MLP).
    #[must_use]
    pub fn memory_size(&self) -> usize {
        self.gru.as_ref().map_or(0, |g| g.z.b.len())
    }

    fn dense_iter(&self) -> impl Iterator<Item = &Dense> {
        self.gru
            .iter()
            .flat_map(|g| [&g.z, &g.r, &g.n])
            .chain(self.layers.iter())
    }

    /// Nombre de paramètres (poids + biais).
    #[must_use]
    pub fn param_count(&self) -> usize {
        self.dense_iter()
            .map(|d| d.w.rows() * d.w.cols() + d.b.len())
            .sum()
    }

    /// Copie aux poids `f32` (déquantifie un réseau `i8`) : point de départ d'un entraînement.
    #[must_use]
    pub fn to_f32(&self) -> Self {
        let deq = |d: &Dense| Dense {
            w: match &d.w {
                Matrix::F32 { .. } => d.w.clone(),
                Matrix::I8 {
                    rows,
                    cols,
                    data,
                    scales,
                    ..
                } => Matrix::F32 {
                    rows: *rows,
                    cols: *cols,
                    data: data
                        .iter()
                        .enumerate()
                        .map(|(i, q)| f32::from(*q) * scales[i / cols])
                        .collect(),
                },
            },
            b: d.b.clone(),
        };
        Self {
            gru: self.gru.as_ref().map(|g| Gru {
                z: deq(&g.z),
                r: deq(&g.r),
                n: deq(&g.n),
            }),
            layers: self.layers.iter().map(deq).collect(),
            ..self.clone()
        }
    }

    /// Tous les paramètres `f32` à plat, dans l'ordre du fichier (réseau `f32` seulement ;
    /// un réseau `i8` est d'abord déquantifié).
    #[must_use]
    pub fn params(&self) -> Vec<f32> {
        let net = self.to_f32();
        let mut out = Vec::with_capacity(net.param_count());
        for d in net.dense_iter() {
            if let Matrix::F32 { data, .. } = &d.w {
                out.extend_from_slice(data);
            }
            out.extend_from_slice(&d.b);
        }
        out
    }

    /// Remplace les paramètres (même ordre que [`Self::params`]) ; le réseau devient `f32`.
    /// Les valeurs manquantes gardent leur ancienne valeur.
    pub fn set_params(&mut self, params: &[f32]) {
        *self = self.to_f32();
        let mut at = 0;
        let mut fill = |dst: &mut [f32]| {
            let n = dst.len().min(params.len().saturating_sub(at));
            dst[..n].copy_from_slice(&params[at..at + n]);
            at += dst.len();
        };
        let mut dense: Vec<&mut Dense> = Vec::new();
        if let Some(g) = &mut self.gru {
            dense.extend([&mut g.z, &mut g.r, &mut g.n]);
        }
        dense.extend(self.layers.iter_mut());
        for d in dense {
            if let Matrix::F32 { data, .. } = &mut d.w {
                fill(data);
            }
            fill(&mut d.b);
        }
    }

    /// Taille des poids en octets à l'exécution.
    #[must_use]
    pub fn weight_bytes(&self) -> usize {
        self.dense_iter()
            .map(|d| match &d.w {
                Matrix::F32 { data, .. } => data.len() * 4,
                Matrix::I8 { data, scales, .. } => data.len() * 3 + scales.len() * 4,
            } + d.b.len() * 4)
            .sum()
    }

    /// Une décision : `input` (longueur [`Self::inputs`]) → `out` (longueur
    /// [`Self::outputs`]). `memory` est l'état récurrent (gardé dans l'ECS), remis à la
    /// bonne taille si besoin.
    pub fn forward(
        &self,
        input: &[f32],
        memory: &mut Vec<f32>,
        scratch: &mut Scratch,
        out: &mut Vec<f32>,
    ) {
        let Scratch { a, b, c, q } = scratch;
        a.clear();
        a.extend_from_slice(input);
        a.resize(self.inputs, 0.0);
        if let Some(g) = &self.gru {
            let h = self.memory_size();
            memory.resize(h, 0.0);
            // [x ; h]
            a.extend_from_slice(memory);
            g.z.w.matvec(a, &g.z.b, q, b); // b = z
            g.r.w.matvec(a, &g.r.b, q, c); // c = r
            for i in 0..h {
                a[self.inputs + i] = sigmoid(c[i]) * memory[i]; // [x ; r ⊙ h]
            }
            g.n.w.matvec(a, &g.n.b, q, c); // c = n
            for i in 0..h {
                let z = sigmoid(b[i]);
                memory[i] = (1.0 - z) * tanh(c[i]) + z * memory[i];
            }
            a.clear();
            a.extend_from_slice(memory);
        }
        let last = self.layers.len().saturating_sub(1);
        for (i, layer) in self.layers.iter().enumerate() {
            layer.w.matvec(a, &layer.b, q, b);
            if i < last {
                match self.activation {
                    Activation::Tanh => tanh_in_place(b),
                    Activation::Relu => b.iter_mut().for_each(|v| *v = v.max(0.0)),
                }
            }
            std::mem::swap(a, b);
        }
        out.clear();
        out.extend_from_slice(a);
    }

    /// Phase 102 : inférence groupée de `inputs.len()` PNJ qui partagent ce réseau.
    /// `memories[i]` est la mémoire récurrente du PNJ `i` (mise à jour) ; `out` reçoit les
    /// sorties ligne par ligne (`outputs` valeurs par PNJ). Résultat bit pour bit identique
    /// à [`Self::forward`] appelé pour chaque PNJ.
    ///
    /// # Panics
    /// Si `memories` n'a pas autant d'éléments que `inputs`.
    pub fn forward_batch(
        &self,
        inputs: &[&[f32]],
        memories: &mut [Vec<f32>],
        scratch: &mut BatchScratch,
        out: &mut Vec<f32>,
    ) {
        let n = inputs.len();
        assert_eq!(memories.len(), n, "une mémoire par entrée");
        let BatchScratch { a, b, c, q, sx } = scratch;
        let mut width = self.inputs;
        a.clear();
        if let Some(g) = &self.gru {
            let h = self.memory_size();
            width = self.inputs + h;
            a.resize(n * width, 0.0);
            for (s, (x, m)) in inputs.iter().zip(memories.iter_mut()).enumerate() {
                m.resize(h, 0.0);
                let row = &mut a[s * width..(s + 1) * width];
                let k = x.len().min(self.inputs);
                row[..k].copy_from_slice(&x[..k]);
                row[self.inputs..].copy_from_slice(m);
            }
            g.z.w.matmat(a, n, &g.z.b, q, sx, b); // b = z
            g.r.w.matmat(a, n, &g.r.b, q, sx, c); // c = r
            for (s, m) in memories.iter().enumerate() {
                for i in 0..h {
                    a[s * width + self.inputs + i] = sigmoid(c[s * h + i]) * m[i];
                }
            }
            g.n.w.matmat(a, n, &g.n.b, q, sx, c); // c = n
            a.clear();
            for (s, m) in memories.iter_mut().enumerate() {
                for i in 0..h {
                    let z = sigmoid(b[s * h + i]);
                    m[i] = (1.0 - z) * tanh(c[s * h + i]) + z * m[i];
                }
                a.extend_from_slice(m);
            }
        } else {
            a.resize(n * width, 0.0);
            for (s, x) in inputs.iter().enumerate() {
                let k = x.len().min(width);
                a[s * width..s * width + k].copy_from_slice(&x[..k]);
            }
        }
        let last = self.layers.len().saturating_sub(1);
        for (i, layer) in self.layers.iter().enumerate() {
            layer.w.matmat(a, n, &layer.b, q, sx, b);
            if i < last {
                match self.activation {
                    Activation::Tanh => tanh_in_place(b),
                    Activation::Relu => b.iter_mut().for_each(|v| *v = v.max(0.0)),
                }
            }
            std::mem::swap(a, b);
        }
        out.clear();
        out.extend_from_slice(a);
    }

    /// Fichier de poids : `SEBRAINW`, version (u32), nombre de tenseurs (u32), puis pour
    /// chaque tenseur : type (u8 : 0 = f32, 1 = i8), lignes (u32), colonnes (u32), données
    /// (petit-boutiste ; pour `i8`, les échelles f32 par ligne puis les entiers).
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(WEIGHTS_MAGIC);
        out.extend_from_slice(&WEIGHTS_VERSION.to_le_bytes());
        let dense: Vec<&Dense> = self.dense_iter().collect();
        out.extend_from_slice(&((dense.len() * 2) as u32).to_le_bytes());
        let header = |out: &mut Vec<u8>, kind: u8, rows: usize, cols: usize| {
            out.push(kind);
            out.extend_from_slice(&(rows as u32).to_le_bytes());
            out.extend_from_slice(&(cols as u32).to_le_bytes());
        };
        for d in dense {
            match &d.w {
                Matrix::F32 { rows, cols, data } => {
                    header(&mut out, 0, *rows, *cols);
                    data.iter()
                        .for_each(|v| out.extend_from_slice(&v.to_le_bytes()));
                }
                Matrix::I8 {
                    rows,
                    cols,
                    data,
                    scales,
                    ..
                } => {
                    header(&mut out, 1, *rows, *cols);
                    scales
                        .iter()
                        .for_each(|v| out.extend_from_slice(&v.to_le_bytes()));
                    out.extend(data.iter().map(|v| v.to_le_bytes()[0]));
                }
            }
            header(&mut out, 0, 1, d.b.len());
            d.b.iter()
                .for_each(|v| out.extend_from_slice(&v.to_le_bytes()));
        }
        out
    }

    /// Relit un fichier de poids et vérifie qu'il correspond à l'architecture de `spec`.
    ///
    /// # Errors
    /// [`BrainError::Shape`] : signature, version, nombre ou forme des tenseurs, précision.
    pub fn from_bytes(bytes: &[u8], spec: &BrainSpec, path: &str) -> BrainResult<Self> {
        let err = |message: String| BrainError::Shape {
            path: path.to_owned(),
            message,
        };
        let mut r = Reader { bytes, pos: 0 };
        if r.take(8)
            .ok_or_else(|| err("fichier vide ou tronqué".into()))?
            != WEIGHTS_MAGIC
        {
            return Err(err(
                "ce n'est pas un fichier de poids SimpleEngine (signature SEBRAINW absente)".into(),
            ));
        }
        let version = r.u32().ok_or_else(|| err("en-tête tronqué".into()))?;
        if version != WEIGHTS_VERSION {
            return Err(err(format!(
                "version de poids {version} inconnue (attendue : {WEIGHTS_VERSION})"
            )));
        }
        let expected = shapes(spec);
        let count = r.u32().ok_or_else(|| err("en-tête tronqué".into()))? as usize;
        if count != expected.len() {
            return Err(err(format!(
                "{count} tenseurs dans les poids, l'architecture du .sebrain en demande {} ({} entrées, couches {:?}, {} sorties) : le .sebrain ne correspond plus aux poids",
                expected.len(),
                spec.inputs(),
                spec.hidden,
                spec.outputs()
            )));
        }
        let mut tensors: Vec<Tensor> = Vec::with_capacity(count);
        for (i, &(rows, cols, is_matrix)) in expected.iter().enumerate() {
            let trunc = || err(format!("tenseur {i} tronqué"));
            let kind = r.take(1).ok_or_else(trunc)?[0];
            let (fr, fc) = (
                r.u32().ok_or_else(trunc)? as usize,
                r.u32().ok_or_else(trunc)? as usize,
            );
            if (fr, fc) != (rows, cols) {
                return Err(err(format!(
                    "tenseur {i} de forme {fr}×{fc}, l'architecture du .sebrain attend {rows}×{cols} (sens ou couches modifiés ?)"
                )));
            }
            let n = rows.checked_mul(cols).ok_or_else(trunc)?;
            let t = match kind {
                0 => {
                    let raw = r
                        .take(n.checked_mul(4).ok_or_else(trunc)?)
                        .ok_or_else(trunc)?;
                    Tensor::F32(raw.as_chunks::<4>().0.iter().map(le_f32).collect())
                }
                1 if is_matrix => {
                    let raw = r.take(rows * 4).ok_or_else(trunc)?;
                    let scales = raw.as_chunks::<4>().0.iter().map(le_f32).collect();
                    let data = r
                        .take(n)
                        .ok_or_else(trunc)?
                        .iter()
                        .map(|b| i8::from_le_bytes([*b]))
                        .collect();
                    Tensor::I8(data, scales)
                }
                other => return Err(err(format!("tenseur {i} : type {other} inconnu"))),
            };
            tensors.push(t);
        }
        if r.pos != bytes.len() {
            return Err(err(format!(
                "{} octets en trop après le dernier tenseur",
                bytes.len() - r.pos
            )));
        }
        let mut it = expected.iter().zip(tensors);
        let mut next_dense = || -> BrainResult<Dense> {
            let ((rows, cols, _), w) = it.next().ok_or_else(|| err("tenseurs manquants".into()))?;
            let w = match w {
                Tensor::F32(data) => Matrix::F32 {
                    rows: *rows,
                    cols: *cols,
                    data,
                },
                Tensor::I8(data, scales) => Matrix::new_i8(*rows, *cols, data, scales),
            };
            let (_, b) = it.next().ok_or_else(|| err("biais manquant".into()))?;
            let Tensor::F32(b) = b else {
                return Err(err("biais en i8 : non permis".into()));
            };
            Ok(Dense { w, b })
        };
        let gru = if spec.kind == NetKind::Gru {
            Some(Gru {
                z: next_dense()?,
                r: next_dense()?,
                n: next_dense()?,
            })
        } else {
            None
        };
        let dense_count = spec.hidden.len() + 1 - usize::from(spec.kind == NetKind::Gru);
        let mut layers = Vec::with_capacity(dense_count);
        for _ in 0..dense_count {
            layers.push(next_dense()?);
        }
        let net = Self {
            kind: spec.kind,
            activation: spec.activation,
            inputs: spec.inputs(),
            outputs: spec.outputs(),
            gru,
            layers,
        };
        let all_match = net.dense_iter().all(|d| {
            matches!(
                (&d.w, spec.precision),
                (Matrix::F32 { .. }, Precision::F32) | (Matrix::I8 { .. }, Precision::I8)
            )
        });
        if !all_match {
            return Err(err(format!(
                "précision des poids différente de « precision = {:?} » du .sebrain",
                spec.precision
            )));
        }
        Ok(net)
    }
}

enum Tensor {
    F32(Vec<f32>),
    I8(Vec<i8>, Vec<f32>),
}

fn le_f32(c: &[u8; 4]) -> f32 {
    f32::from_le_bytes(*c)
}

struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let end = self.pos.checked_add(n)?;
        let s = self.bytes.get(self.pos..end)?;
        self.pos = end;
        Some(s)
    }
    fn u32(&mut self) -> Option<u32> {
        self.take(4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spec::{Action, Sense};

    fn spec(kind: NetKind, precision: Precision) -> BrainSpec {
        BrainSpec {
            version: 1,
            name: "t".into(),
            kind,
            hidden: vec![8, 6],
            activation: Activation::Tanh,
            precision,
            rate_hz: 20.0,
            lod: None,
            weights: String::new(),
            weights_sha256: String::new(),
            training: None,
            senses: vec![
                Sense::Rays {
                    count: 5,
                    range: 4.0,
                },
                Sense::Bias,
            ],
            actions: vec![
                Action::Flag { name: "a".into() },
                Action::Choice {
                    name: "c".into(),
                    options: vec!["x".into(), "y".into()],
                },
            ],
        }
    }

    #[test]
    fn roundtrip_and_quantize_close() {
        for kind in [NetKind::Mlp, NetKind::Gru] {
            let s = spec(kind, Precision::F32);
            let net = Network::random(&s, 7);
            let back = Network::from_bytes(&net.to_bytes(), &s, "t").unwrap();
            assert_eq!(net, back);
            let q = net.quantize();
            let sq = spec(kind, Precision::I8);
            let qb = Network::from_bytes(&q.to_bytes(), &sq, "t").unwrap();
            assert_eq!(q, qb);
            let input = [0.3, -0.2, 0.9, 0.1, 0.5, 1.0];
            let (mut m1, mut m2) = (Vec::new(), Vec::new());
            let (mut o1, mut o2) = (Vec::new(), Vec::new());
            let mut sc = Scratch::default();
            for _ in 0..5 {
                net.forward(&input, &mut m1, &mut sc, &mut o1);
                q.forward(&input, &mut m2, &mut sc, &mut o2);
            }
            assert_eq!(o1.len(), 3);
            for (a, b) in o1.iter().zip(&o2) {
                assert!((a - b).abs() < 0.08, "{a} vs {b}");
            }
            // Le fichier i8 est bien plus petit.
            assert!(q.to_bytes().len() < net.to_bytes().len());
        }
    }

    #[test]
    fn batch_inference_is_bit_identical_to_one_by_one() {
        for kind in [NetKind::Mlp, NetKind::Gru] {
            let s = spec(kind, Precision::F32);
            let f32_net = Network::random(&s, 11);
            for net in [f32_net.clone(), f32_net.quantize()] {
                // 37 PNJ (pas un multiple de rien), dont un aux entrées nulles.
                let inputs: Vec<Vec<f32>> = (0..37)
                    .map(|i| {
                        if i == 5 {
                            vec![0.0; 6]
                        } else {
                            (0..6)
                                .map(|j| ((i * 7 + j * 3) as f32 * 0.37).sin())
                                .collect()
                        }
                    })
                    .collect();
                let mut memories: Vec<Vec<f32>> = vec![Vec::new(); inputs.len()];
                let mut singles = memories.clone();
                let mut batch = BatchScratch::default();
                let mut sc = Scratch::default();
                for _ in 0..4 {
                    let refs: Vec<&[f32]> = inputs.iter().map(Vec::as_slice).collect();
                    let mut out = Vec::new();
                    net.forward_batch(&refs, &mut memories, &mut batch, &mut out);
                    for (i, x) in inputs.iter().enumerate() {
                        let mut o = Vec::new();
                        net.forward(x, &mut singles[i], &mut sc, &mut o);
                        let got = &out[i * net.outputs..(i + 1) * net.outputs];
                        let bits = |v: &[f32]| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
                        assert_eq!(bits(got), bits(&o), "{kind:?} PNJ {i}");
                        assert_eq!(bits(&memories[i]), bits(&singles[i]));
                    }
                }
            }
        }
    }

    #[test]
    fn wrong_shape_refused() {
        let s = spec(NetKind::Mlp, Precision::F32);
        let bytes = Network::random(&s, 1).to_bytes();
        let mut other = s.clone();
        other.hidden = vec![9, 6];
        let e = Network::from_bytes(&bytes, &other, "x")
            .unwrap_err()
            .to_string();
        assert!(e.contains("9×6") || e.contains("attend"), "{e}");
        let e = Network::from_bytes(&bytes[..bytes.len() - 3], &s, "x")
            .unwrap_err()
            .to_string();
        assert!(e.contains("tronqué"), "{e}");
    }
}
