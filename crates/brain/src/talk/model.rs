//! Petit transformeur maison (décodeur seul) : plongements appris, normalisation RMS,
//! attention causale multi-têtes, couche GELU, tête de sortie liée aux plongements.
//!
//! Tous les paramètres vivent dans un seul tampon `f32` (rangement décrit par [`Layout`]) :
//! l'optimiseur, la quantification et la sauvegarde travaillent sur ce tampon d'un bloc.
//! Entraînement et inférence sur CPU, sans dépendance.

use serde::{Deserialize, Serialize};

use super::ops::{
    dot, gelu, gelu_grad, mm_nn_add, mm_nt, mm_tn_add, rmsnorm, rmsnorm_back, softmax,
};
use crate::math::BrainRng;

/// Vocabulaire le plus grand accepté.
const MAX_VOCAB: usize = 1 << 17;
/// Largeur la plus grande d'un vecteur ou d'une couche cachée.
const MAX_WIDTH: usize = 1 << 14;
/// Blocs, au plus.
const MAX_LAYERS: usize = 128;

/// Architecture du modèle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TalkConfig {
    /// Taille du vocabulaire (celle du tokeniseur).
    pub vocab: usize,
    /// Largeur des vecteurs.
    pub dim: usize,
    /// Nombre de blocs.
    pub layers: usize,
    /// Têtes d'attention (`dim` doit être divisible).
    pub heads: usize,
    /// Largeur de la couche cachée de chaque bloc.
    pub hidden: usize,
    /// Longueur maximale d'une séquence (contexte + réponse).
    pub context: usize,
}

impl TalkConfig {
    /// Vérifie la cohérence ; message lisible sinon.
    pub fn check(&self) -> Result<(), String> {
        if self.vocab < super::tokenizer::BYTE_BASE as usize + 256
            || self.dim == 0
            || self.layers == 0
            || self.hidden == 0
        {
            return Err(format!(
                "architecture invalide : vocab {} (≥ 268 : spéciaux + octets), dim {}, layers {}, hidden {} (> 0)",
                self.vocab, self.dim, self.layers, self.hidden
            ));
        }
        if self.vocab > MAX_VOCAB
            || self.dim > MAX_WIDTH
            || self.layers > MAX_LAYERS
            || self.hidden > MAX_WIDTH
        {
            return Err(format!(
                "architecture démesurée : vocab {} (≤ {MAX_VOCAB}), dim {} et hidden {} (≤ {MAX_WIDTH}), layers {} (≤ {MAX_LAYERS})",
                self.vocab, self.dim, self.hidden, self.layers
            ));
        }
        if self.heads == 0 || !self.dim.is_multiple_of(self.heads) {
            return Err(format!(
                "dim {} doit être divisible par heads {}",
                self.dim, self.heads
            ));
        }
        if !(16..=2048).contains(&self.context) {
            return Err(format!("context {} hors de 16..=2048", self.context));
        }
        Ok(())
    }

    /// Nombre total de paramètres.
    #[must_use]
    pub fn param_count(&self) -> usize {
        Layout::new(self).total
    }
}

/// Position de chaque bloc de paramètres dans le tampon.
#[derive(Debug, Clone)]
pub struct Layout {
    /// Plongements des jetons `[vocab × dim]` (servent aussi de tête de sortie).
    pub emb: usize,
    /// Plongements des positions `[context × dim]`.
    pub pos: usize,
    /// Début de chaque bloc.
    pub blocks: Vec<BlockLayout>,
    /// Gain de la normalisation finale.
    pub norm: usize,
    /// Taille totale.
    pub total: usize,
}

/// Rangement d'un bloc.
#[derive(Debug, Clone, Copy)]
pub struct BlockLayout {
    /// Gain avant l'attention.
    pub g1: usize,
    /// Projections Q, K, V `[3·dim × dim]`.
    pub qkv: usize,
    /// Projection de sortie `[dim × dim]`.
    pub wo: usize,
    /// Gain avant la couche cachée.
    pub g2: usize,
    /// Couche cachée `[hidden × dim]`.
    pub w1: usize,
    /// Retour `[dim × hidden]`.
    pub w2: usize,
}

impl Layout {
    /// Rangement pour une architecture.
    #[must_use]
    pub fn new(c: &TalkConfig) -> Self {
        let d = c.dim;
        let mut at = 0;
        let mut take = |n: usize| {
            let s = at;
            at += n;
            s
        };
        let emb = take(c.vocab * d);
        let pos = take(c.context * d);
        let blocks = (0..c.layers)
            .map(|_| BlockLayout {
                g1: take(d),
                qkv: take(3 * d * d),
                wo: take(d * d),
                g2: take(d),
                w1: take(c.hidden * d),
                w2: take(d * c.hidden),
            })
            .collect();
        let norm = take(d);
        Self {
            emb,
            pos,
            blocks,
            norm,
            total: at,
        }
    }

    /// Blocs de gains (initialisés à 1, sans décroissance des poids).
    #[must_use]
    pub fn gains(&self, c: &TalkConfig) -> Vec<std::ops::Range<usize>> {
        let mut out: Vec<_> = self
            .blocks
            .iter()
            .flat_map(|b| [b.g1..b.g1 + c.dim, b.g2..b.g2 + c.dim])
            .collect();
        out.push(self.norm..self.norm + c.dim);
        out
    }
}

/// Modèle : architecture + paramètres.
#[derive(Debug, Clone)]
pub struct TalkModel {
    /// Architecture.
    pub config: TalkConfig,
    /// Rangement.
    pub layout: Layout,
    /// Paramètres.
    pub params: Vec<f32>,
}

/// Exemple d'entraînement : la perte porte sur les jetons d'indice ≥ `loss_from`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sequence {
    /// Jetons (contexte puis réponse).
    pub tokens: Vec<u32>,
    /// Premier jeton à prédire (avant : contexte seulement).
    pub loss_from: usize,
}

struct BlockActs {
    x: Vec<f32>,
    h1: Vec<f32>,
    inv1: Vec<f32>,
    qkv: Vec<f32>,
    probs: Vec<f32>,
    att: Vec<f32>,
    x2: Vec<f32>,
    h2: Vec<f32>,
    inv2: Vec<f32>,
    u: Vec<f32>,
    a: Vec<f32>,
}

impl TalkModel {
    /// Modèle initialisé au hasard (graine).
    pub fn new(config: TalkConfig, seed: u64) -> Result<Self, String> {
        config.check()?;
        let layout = Layout::new(&config);
        let mut params = vec![0.0f32; layout.total];
        let mut rng = BrainRng::new(seed);
        // Loi uniforme de même écart type que N(0, 0.02), projections de sortie réduites.
        let std = 0.02f32 * 3f32.sqrt();
        let out_std = std / (2.0 * config.layers as f32).sqrt();
        for v in &mut params[layout.emb..layout.pos + config.context * config.dim] {
            *v = rng.signed() * std;
        }
        for b in &layout.blocks {
            for v in &mut params[b.qkv..b.qkv + 3 * config.dim * config.dim] {
                *v = rng.signed() * std;
            }
            for v in &mut params[b.wo..b.wo + config.dim * config.dim] {
                *v = rng.signed() * out_std;
            }
            for v in &mut params[b.w1..b.w1 + config.hidden * config.dim] {
                *v = rng.signed() * std;
            }
            for v in &mut params[b.w2..b.w2 + config.dim * config.hidden] {
                *v = rng.signed() * out_std;
            }
        }
        for r in layout.gains(&config) {
            params[r].fill(1.0);
        }
        Ok(Self {
            config,
            layout,
            params,
        })
    }

    /// Modèle à partir de paramètres chargés.
    pub fn from_params(config: TalkConfig, params: Vec<f32>) -> Result<Self, String> {
        config.check()?;
        let layout = Layout::new(&config);
        if params.len() != layout.total {
            return Err(format!(
                "{} paramètres trouvés, {} attendus pour cette architecture",
                params.len(),
                layout.total
            ));
        }
        Ok(Self {
            config,
            layout,
            params,
        })
    }

    fn slice(&self, at: usize, n: usize) -> &[f32] {
        &self.params[at..at + n]
    }

    /// Perte (entropie croisée moyenne) d'une séquence et ajout de son gradient à `grad`.
    /// Renvoie `(somme des pertes, nombre de jetons prédits)`.
    pub fn loss_and_grad(&self, seq: &Sequence, grad: &mut [f32]) -> (f32, usize) {
        let c = self.config;
        let (d, hd, nh, f) = (c.dim, c.dim / c.heads, c.heads, c.hidden);
        let t_len = seq.tokens.len().min(c.context + 1).saturating_sub(1);
        if t_len == 0 {
            return (0.0, 0);
        }
        let toks = &seq.tokens[..=t_len];
        let scale = 1.0 / (hd as f32).sqrt();
        let l = &self.layout;

        // --- Passe avant ---
        let mut x = vec![0.0f32; t_len * d];
        for t in 0..t_len {
            let e = self.slice(l.emb + toks[t] as usize * d, d);
            let p = self.slice(l.pos + t * d, d);
            for i in 0..d {
                x[t * d + i] = e[i] + p[i];
            }
        }
        let mut acts = Vec::with_capacity(c.layers);
        for b in &l.blocks {
            let mut h1 = vec![0.0f32; t_len * d];
            let mut inv1 = vec![0.0f32; t_len];
            let g1 = self.slice(b.g1, d);
            for t in 0..t_len {
                inv1[t] = rmsnorm(&x[t * d..(t + 1) * d], g1, &mut h1[t * d..(t + 1) * d]);
            }
            let mut qkv = vec![0.0f32; t_len * 3 * d];
            mm_nt(&h1, t_len, d, self.slice(b.qkv, 3 * d * d), 3 * d, &mut qkv);
            let mut probs = vec![0.0f32; nh * t_len * t_len];
            let mut att = vec![0.0f32; t_len * d];
            for h in 0..nh {
                for i in 0..t_len {
                    let q = &qkv[i * 3 * d + h * hd..i * 3 * d + (h + 1) * hd];
                    let row = &mut probs[(h * t_len + i) * t_len..(h * t_len + i + 1) * t_len];
                    for j in 0..=i {
                        let k = &qkv[j * 3 * d + d + h * hd..j * 3 * d + d + (h + 1) * hd];
                        row[j] = dot(q, k) * scale;
                    }
                    softmax(&mut row[..=i]);
                    let o = &mut att[i * d + h * hd..i * d + (h + 1) * hd];
                    for j in 0..=i {
                        let p = row[j];
                        let v = &qkv[j * 3 * d + 2 * d + h * hd..j * 3 * d + 2 * d + (h + 1) * hd];
                        for e in 0..hd {
                            o[e] += p * v[e];
                        }
                    }
                }
            }
            let mut y = vec![0.0f32; t_len * d];
            mm_nt(&att, t_len, d, self.slice(b.wo, d * d), d, &mut y);
            let mut x2 = x.clone();
            for (a, v) in x2.iter_mut().zip(&y) {
                *a += v;
            }
            let mut h2 = vec![0.0f32; t_len * d];
            let mut inv2 = vec![0.0f32; t_len];
            let g2 = self.slice(b.g2, d);
            for t in 0..t_len {
                inv2[t] = rmsnorm(&x2[t * d..(t + 1) * d], g2, &mut h2[t * d..(t + 1) * d]);
            }
            let mut u = vec![0.0f32; t_len * f];
            mm_nt(&h2, t_len, d, self.slice(b.w1, f * d), f, &mut u);
            let a: Vec<f32> = u.iter().map(|&v| gelu(v)).collect();
            let mut z = vec![0.0f32; t_len * d];
            mm_nt(&a, t_len, f, self.slice(b.w2, d * f), d, &mut z);
            let mut x3 = x2.clone();
            for (o, v) in x3.iter_mut().zip(&z) {
                *o += v;
            }
            acts.push(BlockActs {
                x: std::mem::replace(&mut x, x3),
                h1,
                inv1,
                qkv,
                probs,
                att,
                x2,
                h2,
                inv2,
                u,
                a,
            });
        }
        // Sortie : seulement aux positions notées.
        let first = seq.loss_from.max(1) - 1;
        let gn = self.slice(l.norm, d);
        let emb = self.slice(l.emb, c.vocab * d);
        let mut dx = vec![0.0f32; t_len * d];
        let mut loss = 0.0f32;
        let mut count = 0usize;
        let positions: Vec<usize> = (first..t_len).collect();
        let np = positions.len();
        let weight = 1.0 / np.max(1) as f32;
        let mut hf = vec![0.0f32; np * d];
        let mut invf = vec![0.0f32; np];
        for (r, &t) in positions.iter().enumerate() {
            invf[r] = rmsnorm(&x[t * d..(t + 1) * d], gn, &mut hf[r * d..(r + 1) * d]);
        }
        let mut logits = vec![0.0f32; np * c.vocab];
        mm_nt(&hf, np, d, emb, c.vocab, &mut logits);
        for (r, &t) in positions.iter().enumerate() {
            let row = &mut logits[r * c.vocab..(r + 1) * c.vocab];
            softmax(row);
            let target = toks[t + 1] as usize;
            loss -= row[target].max(1e-9).ln();
            count += 1;
            // dlogits = (p − 1ₜ) · poids
            row[target] -= 1.0;
            for v in row.iter_mut() {
                *v *= weight;
            }
        }
        // dh = dlogits · E ; dE += dlogitsᵀ · h
        let mut dh = vec![0.0f32; np * d];
        mm_nn_add(&logits, np, c.vocab, emb, d, &mut dh);
        mm_tn_add(
            &logits,
            np,
            c.vocab,
            &hf,
            d,
            &mut grad[l.emb..l.emb + c.vocab * d],
        );
        let mut dgn = vec![0.0f32; d];
        for (r, &t) in positions.iter().enumerate() {
            rmsnorm_back(
                &x[t * d..(t + 1) * d],
                gn,
                invf[r],
                &dh[r * d..(r + 1) * d],
                &mut dx[t * d..(t + 1) * d],
                &mut dgn,
            );
        }
        for (g, v) in grad[l.norm..l.norm + d].iter_mut().zip(&dgn) {
            *g += v;
        }

        // --- Passe arrière ---
        for (bi, b) in l.blocks.iter().enumerate().rev() {
            let s = &acts[bi];
            // x3 = x2 + W2·gelu(W1·h2)
            let mut dz = dx.clone(); // dx3
            let mut da = vec![0.0f32; t_len * f];
            mm_nn_add(&dz, t_len, d, self.slice(b.w2, d * f), f, &mut da);
            mm_tn_add(&dz, t_len, d, &s.a, f, &mut grad[b.w2..b.w2 + d * f]);
            for (g, &uv) in da.iter_mut().zip(&s.u) {
                *g *= gelu_grad(uv);
            }
            let mut dh2 = vec![0.0f32; t_len * d];
            mm_nn_add(&da, t_len, f, self.slice(b.w1, f * d), d, &mut dh2);
            mm_tn_add(&da, t_len, f, &s.h2, d, &mut grad[b.w1..b.w1 + f * d]);
            let g2 = self.slice(b.g2, d);
            let mut dg2 = vec![0.0f32; d];
            for t in 0..t_len {
                rmsnorm_back(
                    &s.x2[t * d..(t + 1) * d],
                    g2,
                    s.inv2[t],
                    &dh2[t * d..(t + 1) * d],
                    &mut dz[t * d..(t + 1) * d],
                    &mut dg2,
                );
            }
            for (g, v) in grad[b.g2..b.g2 + d].iter_mut().zip(&dg2) {
                *g += v;
            }
            let dx2 = dz;
            // x2 = x + Wo·att
            let mut datt = vec![0.0f32; t_len * d];
            mm_nn_add(&dx2, t_len, d, self.slice(b.wo, d * d), d, &mut datt);
            mm_tn_add(&dx2, t_len, d, &s.att, d, &mut grad[b.wo..b.wo + d * d]);
            let mut dqkv = vec![0.0f32; t_len * 3 * d];
            let mut dp = vec![0.0f32; t_len];
            for h in 0..nh {
                for i in 0..t_len {
                    let row = &s.probs[(h * t_len + i) * t_len..(h * t_len + i + 1) * t_len];
                    let dout = &datt[i * d + h * hd..i * d + (h + 1) * hd];
                    let mut sum = 0.0f32;
                    for j in 0..=i {
                        let v =
                            &s.qkv[j * 3 * d + 2 * d + h * hd..j * 3 * d + 2 * d + (h + 1) * hd];
                        dp[j] = dot(dout, v);
                        sum += row[j] * dp[j];
                        let dv =
                            &mut dqkv[j * 3 * d + 2 * d + h * hd..j * 3 * d + 2 * d + (h + 1) * hd];
                        for e in 0..hd {
                            dv[e] += row[j] * dout[e];
                        }
                    }
                    for j in 0..=i {
                        let ds = row[j] * (dp[j] - sum) * scale;
                        if ds == 0.0 {
                            continue;
                        }
                        let (qi, kj) = (i * 3 * d + h * hd, j * 3 * d + d + h * hd);
                        for e in 0..hd {
                            let (q, k) = (s.qkv[qi + e], s.qkv[kj + e]);
                            dqkv[qi + e] += ds * k;
                            dqkv[kj + e] += ds * q;
                        }
                    }
                }
            }
            let mut dh1 = vec![0.0f32; t_len * d];
            mm_nn_add(
                &dqkv,
                t_len,
                3 * d,
                self.slice(b.qkv, 3 * d * d),
                d,
                &mut dh1,
            );
            mm_tn_add(
                &dqkv,
                t_len,
                3 * d,
                &s.h1,
                d,
                &mut grad[b.qkv..b.qkv + 3 * d * d],
            );
            let g1 = self.slice(b.g1, d);
            let mut dg1 = vec![0.0f32; d];
            let mut dxin = dx2;
            for t in 0..t_len {
                rmsnorm_back(
                    &s.x[t * d..(t + 1) * d],
                    g1,
                    s.inv1[t],
                    &dh1[t * d..(t + 1) * d],
                    &mut dxin[t * d..(t + 1) * d],
                    &mut dg1,
                );
            }
            for (g, v) in grad[b.g1..b.g1 + d].iter_mut().zip(&dg1) {
                *g += v;
            }
            dx = dxin;
        }
        for t in 0..t_len {
            let tok = toks[t] as usize;
            for i in 0..d {
                grad[l.emb + tok * d + i] += dx[t * d + i];
                grad[l.pos + t * d + i] += dx[t * d + i];
            }
        }
        (loss, count)
    }

    /// Session d'inférence (cache des clés et valeurs).
    #[must_use]
    pub fn session(&self) -> Session<'_> {
        Session::new(self)
    }
}

/// Génération pas à pas avec cache : chaque nouveau jeton coûte un passage, pas tout le
/// contexte.
#[derive(Debug)]
pub struct Session<'m> {
    model: &'m TalkModel,
    keys: Vec<Vec<f32>>,
    values: Vec<Vec<f32>>,
    len: usize,
    x: Vec<f32>,
    h: Vec<f32>,
    qkv: Vec<f32>,
    att: Vec<f32>,
    tmp: Vec<f32>,
    u: Vec<f32>,
    scores: Vec<f32>,
    /// Probabilités du prochain jeton (après [`Session::feed`]).
    pub logits: Vec<f32>,
}

impl<'m> Session<'m> {
    fn new(model: &'m TalkModel) -> Self {
        let c = model.config;
        Self {
            model,
            keys: vec![Vec::with_capacity(c.context * c.dim); c.layers],
            values: vec![Vec::with_capacity(c.context * c.dim); c.layers],
            len: 0,
            x: vec![0.0; c.dim],
            h: vec![0.0; c.dim],
            qkv: vec![0.0; 3 * c.dim],
            att: vec![0.0; c.dim],
            tmp: vec![0.0; c.dim],
            u: vec![0.0; c.hidden],
            scores: vec![0.0; c.context],
            logits: vec![0.0; c.vocab],
        }
    }

    /// Jetons déjà lus.
    #[must_use]
    pub fn len(&self) -> usize {
        self.len
    }

    /// Aucun jeton lu.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Place restante dans le contexte.
    #[must_use]
    pub fn room(&self) -> usize {
        self.model.config.context.saturating_sub(self.len)
    }

    /// Lit un jeton. Si `want_logits`, remplit [`Session::logits`] (scores bruts, sans
    /// softmax). Renvoie `false` si le contexte est plein.
    pub fn feed(&mut self, token: u32, want_logits: bool) -> bool {
        let m = self.model;
        let c = m.config;
        let l = &m.layout;
        if self.len >= c.context || token as usize >= c.vocab {
            return false;
        }
        let (d, hd, f) = (c.dim, c.dim / c.heads, c.hidden);
        let scale = 1.0 / (hd as f32).sqrt();
        let t = self.len;
        let e = m.slice(l.emb + token as usize * d, d);
        let p = m.slice(l.pos + t * d, d);
        for i in 0..d {
            self.x[i] = e[i] + p[i];
        }
        for (bi, b) in l.blocks.iter().enumerate() {
            rmsnorm(&self.x, m.slice(b.g1, d), &mut self.h);
            mm_nt(
                &self.h,
                1,
                d,
                m.slice(b.qkv, 3 * d * d),
                3 * d,
                &mut self.qkv,
            );
            self.keys[bi].extend_from_slice(&self.qkv[d..2 * d]);
            self.values[bi].extend_from_slice(&self.qkv[2 * d..3 * d]);
            let (keys, values) = (&self.keys[bi], &self.values[bi]);
            self.att.fill(0.0);
            for h in 0..c.heads {
                let q = &self.qkv[h * hd..(h + 1) * hd];
                let sc = &mut self.scores[..=t];
                for (j, s) in sc.iter_mut().enumerate() {
                    *s = dot(q, &keys[j * d + h * hd..j * d + (h + 1) * hd]) * scale;
                }
                softmax(sc);
                let o = &mut self.att[h * hd..(h + 1) * hd];
                for (j, &pj) in sc.iter().enumerate() {
                    let v = &values[j * d + h * hd..j * d + (h + 1) * hd];
                    for k in 0..hd {
                        o[k] += pj * v[k];
                    }
                }
            }
            mm_nt(&self.att, 1, d, m.slice(b.wo, d * d), d, &mut self.tmp);
            for i in 0..d {
                self.x[i] += self.tmp[i];
            }
            rmsnorm(&self.x, m.slice(b.g2, d), &mut self.h);
            mm_nt(&self.h, 1, d, m.slice(b.w1, f * d), f, &mut self.u);
            for v in &mut self.u {
                *v = gelu(*v);
            }
            mm_nt(&self.u, 1, f, m.slice(b.w2, d * f), d, &mut self.tmp);
            for i in 0..d {
                self.x[i] += self.tmp[i];
            }
        }
        self.len += 1;
        if want_logits {
            rmsnorm(&self.x, m.slice(l.norm, d), &mut self.h);
            mm_nt(
                &self.h,
                1,
                d,
                m.slice(l.emb, c.vocab * d),
                c.vocab,
                &mut self.logits,
            );
        }
        true
    }

    /// Copie l'état (pour essayer plusieurs suites depuis un même contexte).
    #[must_use]
    pub fn fork(&self) -> Self {
        Self {
            model: self.model,
            keys: self.keys.clone(),
            values: self.values.clone(),
            len: self.len,
            x: self.x.clone(),
            h: self.h.clone(),
            qkv: self.qkv.clone(),
            att: self.att.clone(),
            tmp: self.tmp.clone(),
            u: self.u.clone(),
            scores: self.scores.clone(),
            logits: self.logits.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tiny() -> TalkConfig {
        TalkConfig {
            vocab: 300,
            dim: 16,
            layers: 2,
            heads: 2,
            hidden: 24,
            context: 16,
        }
    }

    fn loss_of(m: &TalkModel, seq: &Sequence) -> f32 {
        let mut g = vec![0.0; m.params.len()];
        let (l, n) = m.loss_and_grad(seq, &mut g);
        l / n as f32
    }

    #[test]
    fn gradient_matches_finite_differences() {
        let mut m = TalkModel::new(tiny(), 3).unwrap_or_else(|e| panic!("{e}"));
        // Poids plus forts pour des gradients non triviaux.
        for v in &mut m.params {
            *v *= 8.0;
        }
        let seq = Sequence {
            tokens: vec![1, 40, 77, 12, 299, 40, 5, 2],
            loss_from: 3,
        };
        let mut grad = vec![0.0; m.params.len()];
        let (l, n) = m.loss_and_grad(&seq, &mut grad);
        assert_eq!(n, 5);
        assert!(l.is_finite());
        let lay = m.layout.clone();
        let b = lay.blocks[0];
        let probes = [
            lay.emb + 40 * 16 + 3,
            lay.pos + 2 * 16 + 1,
            b.g1 + 4,
            b.qkv + 5,
            b.qkv + 16 * 16 + 7,
            b.qkv + 2 * 16 * 16 + 9,
            b.wo + 11,
            b.g2 + 2,
            b.w1 + 13,
            b.w2 + 17,
            lay.blocks[1].qkv + 100,
            lay.norm + 6,
        ];
        for &i in &probes {
            let h = 1e-2;
            let old = m.params[i];
            m.params[i] = old + h;
            let up = loss_of(&m, &seq);
            m.params[i] = old - h;
            let down = loss_of(&m, &seq);
            m.params[i] = old;
            let fd = (up - down) / (2.0 * h);
            let tol = 2e-3 + 0.05 * fd.abs().max(grad[i].abs());
            assert!(
                (fd - grad[i]).abs() < tol,
                "paramètre {i} : différences finies {fd}, gradient {}",
                grad[i]
            );
        }
    }

    #[test]
    fn session_matches_training_forward() {
        let m = TalkModel::new(tiny(), 9).unwrap_or_else(|e| panic!("{e}"));
        let toks = [1u32, 40, 77, 12, 299];
        // Perte du dernier jeton calculée par l'entraînement…
        let seq = Sequence {
            tokens: toks.to_vec(),
            loss_from: 4,
        };
        let want = loss_of(&m, &seq);
        // …et par la session.
        let mut s = m.session();
        for (i, &t) in toks[..4].iter().enumerate() {
            assert!(s.feed(t, i == 3));
        }
        let mut p = s.logits.clone();
        softmax(&mut p);
        let got = -p[299].ln();
        assert!((got - want).abs() < 1e-4, "{got} vs {want}");
    }
}
