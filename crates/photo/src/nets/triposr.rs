//! TripoSR (Tripo AI et Stability AI, 2024, licence MIT pour le code et les poids) : d'une
//! photo détourée à trois plans de nombres, d'où l'on tire densité et couleur en tout point.
//!
//! Architecture d'après la publication (arXiv 2403.02151) et le code d'origine : DINO ViT-B/16
//! pour lire l'image, seize blocs d'attention, puis un petit réseau par point.

use rayon::prelude::*;

use crate::PhotoError;
use crate::nn::{Act, Array, Compute, Heads, Weights};

/// Côté de l'image lue par le réseau.
const SIZE: usize = 512;
const PATCH: usize = 16;
const GRID: usize = SIZE / PATCH;
const LAYERS: usize = 16;
/// Côté des plans avant agrandissement.
const PLANE: usize = 32;
const CHANNELS: usize = 40;
/// Demi-côté du cube où vit l'objet.
pub(crate) const RADIUS: f32 = 0.87;
/// Densité qui marque la surface.
pub(crate) const SURFACE: f32 = 25.0;
/// Points calculés ensemble.
const POINTS: usize = 4096;

/// Devine la forme complète d'un objet.
#[derive(Debug)]
pub struct Guesser<'w> {
    weights: &'w Weights,
}

/// Trois plans et le petit réseau qui les lit.
#[derive(Debug, Clone)]
pub struct Triplane {
    planes: Vec<f32>,
    layers: Vec<(Array, Array)>,
}

struct Ctx<'a, C: Compute> {
    c: &'a C,
    w: &'a Weights,
}

impl<C: Compute> Ctx<'_, C> {
    fn linear(&self, x: &C::T, name: &str, bias: bool) -> Result<C::T, PhotoError> {
        let w = self.c.weight(self.w, &format!("{name}.weight"))?;
        let b = if bias {
            Some(self.c.weight(self.w, &format!("{name}.bias"))?)
        } else {
            None
        };
        Ok(self.c.linear(x, &w, b.as_ref()))
    }

    fn norm(&self, x: &C::T, name: &str, eps: f32) -> Result<C::T, PhotoError> {
        let s = self.c.weight(self.w, &format!("{name}.weight"))?;
        let b = self.c.weight(self.w, &format!("{name}.bias"))?;
        Ok(self.c.layer_norm(x, &s, &b, eps))
    }
}

/// Noyau cubique de PyTorch (a = −0,75).
fn cubic(t: f32) -> f32 {
    const A: f32 = -0.75;
    let t = t.abs();
    if t <= 1.0 {
        ((A + 2.0) * t - (A + 3.0)) * t * t + 1.0
    } else if t < 2.0 {
        ((A * t - 5.0 * A) * t + 8.0 * A) * t - 4.0 * A
    } else {
        0.0
    }
}

/// Agrandit une grille carrée `[from², c]` en `[to², c]` (bicubique, centres alignés).
pub(crate) fn resize_positions(data: &[f32], from: usize, to: usize, c: usize) -> Vec<f32> {
    let taps = |i: usize| {
        let x = (i as f32 + 0.5) * from as f32 / to as f32 - 0.5;
        let x0 = x.floor();
        std::array::from_fn::<_, 4, _>(|k| {
            let p = x0 as i64 - 1 + k as i64;
            (
                p.clamp(0, from as i64 - 1) as usize,
                cubic(x - (x0 - 1.0 + k as f32)),
            )
        })
    };
    let mut out = vec![0f32; to * to * c];
    for y in 0..to {
        for x in 0..to {
            let o = &mut out[(y * to + x) * c..(y * to + x + 1) * c];
            for (py, wy) in taps(y) {
                for (px, wx) in taps(x) {
                    let s = &data[(py * from + px) * c..(py * from + px + 1) * c];
                    for (o, s) in o.iter_mut().zip(s) {
                        *o += s * wy * wx;
                    }
                }
            }
        }
    }
    out
}

/// Découpe une image `[3, côté, côté]` en carreaux `[n, 3·p²]`.
pub(crate) fn patches(image: &[f32], side: usize, p: usize) -> Vec<f32> {
    let g = side / p;
    let mut out = Vec::with_capacity(3 * side * side);
    for i in 0..g * g {
        let (y0, x0) = (i / g * p, i % g * p);
        for c in 0..3 {
            for y in y0..y0 + p {
                let at = (c * side + y) * side + x0;
                out.extend_from_slice(&image[at..at + p]);
            }
        }
    }
    out
}

impl<'w> Guesser<'w> {
    /// Prépare le réseau à partir de son point de contrôle.
    ///
    /// # Errors
    /// [`PhotoError::Weights`] si le fichier est celui d'un autre réseau.
    pub fn new(weights: &'w Weights) -> Result<Self, PhotoError> {
        weights.read("post_processor.upsample.bias")?;
        Ok(Self { weights })
    }

    /// Lit une image carrée de 512 pixels, `[3, 512, 512]`, sRGB entre 0 et 1, l'objet posé
    /// sur un fond gris à 0,5 et occupant 85 % du cadre.
    ///
    /// # Errors
    /// [`PhotoError`] si un poids manque ou si la carte graphique lâche. `tick` reçoit
    /// l'avancement (0 à 1) et peut tout arrêter.
    pub fn read<C: Compute>(
        &self,
        c: &C,
        image: &[f32],
        tick: &mut dyn FnMut(f32) -> Result<(), PhotoError>,
    ) -> Result<Triplane, PhotoError> {
        if image.len() != 3 * SIZE * SIZE {
            return Err(PhotoError::Request(format!(
                "image de {} nombres reçue, {} attendus",
                image.len(),
                3 * SIZE * SIZE
            )));
        }
        let seen = self.see(c, image)?;
        tick(0.1)?;
        let x = Ctx { c, w: self.weights };
        let (_, mut start) = self.weights.read("tokenizer.embeddings")?;
        // [3, 1024, 32, 32] → [3·32·32, 1024].
        let (n, dim) = (3 * PLANE * PLANE, 1024);
        let residual = {
            let per = PLANE * PLANE;
            let mut t = vec![0f32; n * dim];
            for p in 0..3 {
                for ch in 0..dim {
                    for i in 0..per {
                        t[(p * per + i) * dim + ch] = start[(p * dim + ch) * per + i];
                    }
                }
            }
            t
        };
        start.clear();
        let normed = {
            let (_, s) = self.weights.read("backbone.norm.weight")?;
            let (_, b) = self.weights.read("backbone.norm.bias")?;
            group_norm(&residual, dim, 32, &s, &b, 1e-6)
        };
        let residual = c.upload(&[n, dim], residual)?;
        let mut h = c.upload(&[n, dim], normed)?;
        h = x.linear(&h, "backbone.proj_in", true)?;
        for i in 0..LAYERS {
            let at = format!("backbone.transformer_blocks.{i}");
            for (norm, attn, cross) in [("norm1", "attn1", false), ("norm2", "attn2", true)] {
                let y = x.norm(&h, &format!("{at}.{norm}"), 1e-5)?;
                let from = if cross { &seen } else { &y };
                let q = x.linear(&y, &format!("{at}.{attn}.to_q"), false)?;
                let k = x.linear(from, &format!("{at}.{attn}.to_k"), false)?;
                let v = x.linear(from, &format!("{at}.{attn}.to_v"), false)?;
                let heads = Heads {
                    heads: 16,
                    batch: 1,
                    bias: None,
                };
                let y = c.attention(&q, &k, &v, heads);
                let y = x.linear(
                    &y,
                    &format!("{at}.{attn}.to_out.0"),
                    self.has(&format!("{at}.{attn}.to_out.0.bias")),
                )?;
                h = c.add(&h, &y);
            }
            let y = x.norm(&h, &format!("{at}.norm3"), 1e-5)?;
            let y = c.geglu(&x.linear(&y, &format!("{at}.ff.net.0.proj"), true)?);
            let y = x.linear(&y, &format!("{at}.ff.net.2"), true)?;
            h = c.add(&h, &y);
            c.check()?;
            tick(0.1 + 0.9 * (i + 1) as f32 / LAYERS as f32)?;
        }
        h = c.add(&x.linear(&h, "backbone.proj_out", true)?, &residual);
        let tokens = c.download(&h)?;
        c.check()?;
        self.planes(&tokens)
    }

    fn has(&self, name: &str) -> bool {
        self.weights.shape(name).is_some()
    }

    /// DINO ViT-B/16 : image → `[1 + 32², 768]`.
    fn see<C: Compute>(&self, c: &C, image: &[f32]) -> Result<C::T, PhotoError> {
        const AT: &str = "image_tokenizer.model";
        let x = Ctx { c, w: self.weights };
        let dim = 768;
        let mean = [0.485, 0.456, 0.406];
        let std = [0.229, 0.224, 0.225];
        let image: Vec<f32> = image
            .iter()
            .enumerate()
            .map(|(i, v)| (v - mean[i / (SIZE * SIZE)]) / std[i / (SIZE * SIZE)])
            .collect();
        let cells = c.upload(
            &[GRID * GRID, 3 * PATCH * PATCH],
            patches(&image, SIZE, PATCH),
        )?;
        let proj = format!("{AT}.embeddings.patch_embeddings.projection");
        let w = c.weight(self.weights, &format!("{proj}.weight"))?;
        let w = c.reshape(w, &[dim, 3 * PATCH * PATCH]);
        let b = c.weight(self.weights, &format!("{proj}.bias"))?;
        let cells = c.linear(&cells, &w, Some(&b));
        let (_, class) = self.weights.read(&format!("{AT}.embeddings.cls_token"))?;
        let class = c.upload(&[1, dim], class)?;
        let (shape, pos) = self
            .weights
            .read(&format!("{AT}.embeddings.position_embeddings"))?;
        let from = ((shape[1] - 1) as f32).sqrt().round() as usize;
        let mut all = pos[..dim].to_vec();
        all.extend(resize_positions(&pos[dim..], from, GRID, dim));
        let pos = c.upload(&[1 + GRID * GRID, dim], all)?;
        let mut h = c.add(&c.concat(&[&class, &cells]), &pos);
        for i in 0..12 {
            let at = format!("{AT}.encoder.layer.{i}");
            let y = x.norm(&h, &format!("{at}.layernorm_before"), 1e-12)?;
            let q = x.linear(&y, &format!("{at}.attention.attention.query"), true)?;
            let k = x.linear(&y, &format!("{at}.attention.attention.key"), true)?;
            let v = x.linear(&y, &format!("{at}.attention.attention.value"), true)?;
            let heads = Heads {
                heads: 12,
                batch: 1,
                bias: None,
            };
            let y = c.attention(&q, &k, &v, heads);
            h = c.add(
                &h,
                &x.linear(&y, &format!("{at}.attention.output.dense"), true)?,
            );
            let y = x.norm(&h, &format!("{at}.layernorm_after"), 1e-12)?;
            let y = x.linear(&y, &format!("{at}.intermediate.dense"), true)?;
            let y = c.act(&y, Act::Gelu);
            h = c.add(&h, &x.linear(&y, &format!("{at}.output.dense"), true)?);
        }
        x.norm(&h, &format!("{AT}.layernorm"), 1e-12)
    }

    /// Jetons → trois plans de 64 × 64 × 40 (convolution transposée 2 × 2).
    fn planes(&self, tokens: &[f32]) -> Result<Triplane, PhotoError> {
        let (_, w) = self.weights.read("post_processor.upsample.weight")?;
        let (_, b) = self.weights.read("post_processor.upsample.bias")?;
        let side = 2 * PLANE;
        // Rangé par point : plan, ligne, colonne, canal.
        let mut planes = vec![0f32; 3 * side * side * CHANNELS];
        planes
            .par_chunks_mut(CHANNELS)
            .enumerate()
            .for_each(|(i, out)| {
                let (p, y, x) = (i / (side * side), i / side % side, i % side);
                let token = &tokens[((p * PLANE + y / 2) * PLANE + x / 2) * 1024..][..1024];
                for (o, out) in out.iter_mut().enumerate() {
                    let k = (y % 2) * 2 + x % 2;
                    *out = b[o]
                        + token
                            .iter()
                            .enumerate()
                            .map(|(i, t)| t * w[(i * CHANNELS + o) * 4 + k])
                            .sum::<f32>();
                }
            });
        let layers = (0..10)
            .map(|i| {
                let (ws, w) = self
                    .weights
                    .read(&format!("decoder.layers.{}.weight", 2 * i))?;
                let (bs, b) = self
                    .weights
                    .read(&format!("decoder.layers.{}.bias", 2 * i))?;
                Ok((Array::new(&ws, w), Array::new(&bs, b)))
            })
            .collect::<Result<_, PhotoError>>()?;
        Ok(Triplane { planes, layers })
    }
}

fn group_norm(x: &[f32], dim: usize, groups: usize, s: &[f32], b: &[f32], eps: f32) -> Vec<f32> {
    let per = dim / groups;
    let n = x.len() / dim;
    let mut out = x.to_vec();
    for g in 0..groups {
        let of = |i: usize| &x[i * dim + g * per..i * dim + (g + 1) * per];
        let count = (n * per) as f64;
        let mean = (0..n).flat_map(of).map(|&v| f64::from(v)).sum::<f64>() / count;
        let var = (0..n)
            .flat_map(of)
            .map(|&v| (f64::from(v) - mean).powi(2))
            .sum::<f64>()
            / count;
        let k = 1.0 / (var + f64::from(eps)).sqrt();
        for i in 0..n {
            for c in g * per..(g + 1) * per {
                out[i * dim + c] = ((f64::from(x[i * dim + c]) - mean) * k) as f32 * s[c] + b[c];
            }
        }
    }
    out
}

impl Triplane {
    /// Nombres lus au point `p` : trois plans mis bout à bout.
    fn sample(&self, p: [f32; 3], out: &mut [f32]) {
        const SIDE: usize = 2 * PLANE;
        for (plane, (u, v)) in [(p[0], p[1]), (p[0], p[2]), (p[1], p[2])]
            .into_iter()
            .enumerate()
        {
            let out = &mut out[plane * CHANNELS..(plane + 1) * CHANNELS];
            out.fill(0.0);
            let fx = (u / RADIUS + 1.0) * 0.5 * SIDE as f32 - 0.5;
            let fy = (v / RADIUS + 1.0) * 0.5 * SIDE as f32 - 0.5;
            let (x0, y0) = (fx.floor(), fy.floor());
            for (dy, dx) in [(0.0, 0.0), (0.0, 1.0), (1.0, 0.0), (1.0, 1.0)] {
                let (x, y) = (x0 + dx, y0 + dy);
                if x < 0.0 || y < 0.0 || x >= SIDE as f32 || y >= SIDE as f32 {
                    continue;
                }
                let k = (1.0 - (fx - x).abs()) * (1.0 - (fy - y).abs());
                let at = ((plane * SIDE + y as usize) * SIDE + x as usize) * CHANNELS;
                for (o, s) in out.iter_mut().zip(&self.planes[at..at + CHANNELS]) {
                    *o += s * k;
                }
            }
        }
    }

    /// Densité et couleur sRGB (0 à 1) en chaque point ; repère du réseau : X vers la caméra,
    /// Y vers la droite de l'image, Z vers le haut.
    #[must_use]
    pub fn query(&self, points: &[[f32; 3]]) -> Vec<[f32; 4]> {
        use crate::nn::Cpu;
        points
            .par_chunks(POINTS)
            .flat_map_iter(|points| {
                let mut x = vec![0f32; points.len() * 3 * CHANNELS];
                for (p, x) in points.iter().zip(x.as_chunks_mut::<{ 3 * CHANNELS }>().0) {
                    self.sample(*p, x);
                }
                let mut h = Array::new(&[points.len(), 3 * CHANNELS], x);
                for (i, (w, b)) in self.layers.iter().enumerate() {
                    h = Cpu.linear(&h, w, Some(b));
                    if i + 1 < self.layers.len() {
                        h = Cpu.act(&h, Act::Silu);
                    }
                }
                h.data
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|v| {
                        let s = |x: f32| Act::Sigmoid.eval(x);
                        [(v[0] - 1.0).exp(), s(v[1]), s(v[2]), s(v[3])]
                    })
                    .collect::<Vec<_>>()
            })
            .collect()
    }
}
