//! BiRefNet « lite » (Peng Zheng et al., 2024, licence MIT) : détoure l'objet principal d'une
//! photo, au pixel près sur une image de 1024 × 1024.
//!
//! Architecture d'après la publication (arXiv 2401.03407) et le code d'origine : Swin-T lu à
//! deux échelles, puis un décodeur à convolutions déformables.

use crate::PhotoError;
use crate::nets::triposr::patches;
use crate::nn::{Act, Compute, Heads, Weights};

/// Côté de l'image lue par le réseau.
pub(crate) const SIZE: usize = 1024;
/// Lignes calculées ensemble à pleine définition.
const BAND: usize = 256;
const WINDOW: usize = 7;
const DEPTHS: [usize; 4] = [2, 2, 6, 2];
const HEADS: [usize; 4] = [3, 6, 12, 24];

/// Détoure un objet.
#[derive(Debug)]
pub struct Cutout<'w> {
    weights: &'w Weights,
}

/// Rangement des carreaux d'un étage en fenêtres.
struct Windows {
    /// Carreau de chaque place de chaque fenêtre (`u32::MAX` : hors de l'image).
    go: Vec<u32>,
    /// Place de chaque carreau.
    back: Vec<u32>,
    /// Zone de chaque place : deux zones différentes ne se voient pas.
    zones: Vec<u8>,
    count: usize,
}

fn windows(h: usize, w: usize, shift: usize) -> Windows {
    let (hp, wp) = (h.next_multiple_of(WINDOW), w.next_multiple_of(WINDOW));
    let zone = |i: usize, n: usize| {
        if i < n - WINDOW {
            0u8
        } else if i < n - WINDOW / 2 {
            1
        } else {
            2
        }
    };
    let mut out = Windows {
        go: Vec::with_capacity(hp * wp),
        back: vec![0; h * w],
        zones: Vec::with_capacity(hp * wp),
        count: hp / WINDOW * (wp / WINDOW),
    };
    for wy in (0..hp).step_by(WINDOW) {
        for wx in (0..wp).step_by(WINDOW) {
            for y in wy..wy + WINDOW {
                for x in wx..wx + WINDOW {
                    let (sy, sx) = ((y + shift) % hp, (x + shift) % wp);
                    if sy < h && sx < w {
                        out.back[sy * w + sx] = out.go.len() as u32;
                        out.go.push((sy * w + sx) as u32);
                    } else {
                        out.go.push(u32::MAX);
                    }
                    out.zones.push(zone(y, hp) * 3 + zone(x, wp));
                }
            }
        }
    }
    out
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

    fn norm(&self, x: &C::T, name: &str) -> Result<C::T, PhotoError> {
        let s = self.c.weight(self.w, &format!("{name}.weight"))?;
        let b = self.c.weight(self.w, &format!("{name}.bias"))?;
        Ok(self.c.layer_norm(x, &s, &b, 1e-5))
    }

    fn conv(&self, x: &C::T, name: &str) -> Result<C::T, PhotoError> {
        let w = self.c.weight(self.w, &format!("{name}.weight"))?;
        let pad = self.c.shape(&w)[2] / 2;
        let bias = format!("{name}.bias");
        let b = if self.w.shape(&bias).is_some() {
            Some(self.c.weight(self.w, &bias)?)
        } else {
            None
        };
        Ok(self.c.conv(x, &w, b.as_ref(), pad))
    }

    /// Normalisation par lot, avec les moyennes apprises.
    fn batch_norm(&self, x: &C::T, name: &str) -> Result<C::T, PhotoError> {
        let read = |n: &str| self.w.read(&format!("{name}.{n}")).map(|(_, d)| d);
        let (g, b) = (read("weight")?, read("bias")?);
        let (mean, var) = (read("running_mean")?, read("running_var")?);
        let scale: Vec<f32> = g
            .iter()
            .zip(&var)
            .map(|(g, v)| g / (v + 1e-5).sqrt())
            .collect();
        let shift: Vec<f32> = (scale.iter().zip(&mean).zip(&b))
            .map(|((s, m), b)| b - s * m)
            .collect();
        let n = scale.len();
        let (scale, shift) = (self.c.upload(&[n], scale)?, self.c.upload(&[n], shift)?);
        Ok(self.c.affine(x, &scale, &shift))
    }

    /// Un étage de Swin : renvoie les carreaux après ses blocs.
    fn stage(&self, x: C::T, i: usize, h: usize, w: usize) -> Result<C::T, PhotoError> {
        let heads = HEADS[i];
        let dim = 96 << i;
        let n = WINDOW * WINDOW;
        let mut x = x;
        let plans = [windows(h, w, 0), windows(h, w, WINDOW / 2)];
        for j in 0..DEPTHS[i] {
            let at = format!("bb.layers.{i}.blocks.{j}");
            let plan = &plans[j % 2];
            let (_, table) = self
                .w
                .read(&format!("{at}.attn.relative_position_bias_table"))?;
            // Une sorte de biais par découpage différent des zones.
            let mut kinds: Vec<Vec<u8>> = Vec::new();
            let mut kind = Vec::with_capacity(plan.count);
            for zones in plan.zones.chunks_exact(n) {
                let first = |z: u8| zones.iter().position(|&o| o == z).unwrap_or(0) as u8;
                let key: Vec<u8> = if j % 2 == 0 {
                    vec![0; n]
                } else {
                    zones.iter().map(|&z| first(z)).collect()
                };
                let k = kinds.iter().position(|o| *o == key).unwrap_or_else(|| {
                    kinds.push(key);
                    kinds.len() - 1
                });
                kind.push(k as u32);
            }
            let mut bias = Vec::with_capacity(kinds.len() * heads * n * n);
            for zones in &kinds {
                for head in 0..heads {
                    for a in 0..n {
                        for b in 0..n {
                            let dy = a / WINDOW + WINDOW - 1 - b / WINDOW;
                            let dx = a % WINDOW + WINDOW - 1 - b % WINDOW;
                            let k = dy * (2 * WINDOW - 1) + dx;
                            let far = if zones[a] == zones[b] { 0.0 } else { -100.0 };
                            bias.push(table[k * heads + head] + far);
                        }
                    }
                }
            }
            let bias = self.c.upload(&[kinds.len(), heads, n, n], bias)?;
            let y = self.norm(&x, &format!("{at}.norm1"))?;
            let y = self.c.rows(&y, &plan.go);
            // Les trois tiers des poids : question, clé, valeur.
            let (_, qkv) = self.w.read(&format!("{at}.attn.qkv.weight"))?;
            let (_, qkv_b) = self.w.read(&format!("{at}.attn.qkv.bias"))?;
            let part = |p: usize| -> Result<C::T, PhotoError> {
                let w = qkv[p * dim * dim..(p + 1) * dim * dim].to_vec();
                let b = qkv_b[p * dim..(p + 1) * dim].to_vec();
                let (w, b) = (self.c.upload(&[dim, dim], w)?, self.c.upload(&[dim], b)?);
                Ok(self.c.linear(&y, &w, Some(&b)))
            };
            let (q, k, v) = (part(0)?, part(1)?, part(2)?);
            let y = self.c.attention(
                &q,
                &k,
                &v,
                Heads {
                    heads,
                    batch: plan.count,
                    bias: Some((&bias, &kind)),
                },
            );
            let y = self.linear(&y, &format!("{at}.attn.proj"), true)?;
            x = self.c.add(&x, &self.c.rows(&y, &plan.back));
            let y = self.norm(&x, &format!("{at}.norm2"))?;
            let y = self.linear(&y, &format!("{at}.mlp.fc1"), true)?;
            let y = self.c.act(&y, Act::Gelu);
            x = self
                .c
                .add(&x, &self.linear(&y, &format!("{at}.mlp.fc2"), true)?);
        }
        Ok(x)
    }

    /// Swin-T : quatre images, du plus fin au plus grossier.
    fn backbone(&self, image: &[f32], side: usize) -> Result<Vec<C::T>, PhotoError> {
        let mut side = side / 4;
        let cells = self
            .c
            .upload(&[side * side, 48], patches(image, side * 4, 4))?;
        let w = self.c.weight(self.w, "bb.patch_embed.proj.weight")?;
        let w = self.c.reshape(w, &[96, 48]);
        let b = self.c.weight(self.w, "bb.patch_embed.proj.bias")?;
        let mut x = self.c.linear(&cells, &w, Some(&b));
        x = self.norm(&x, "bb.patch_embed.norm")?;
        let mut outs = Vec::new();
        for i in 0..4 {
            let dim = 96 << i;
            x = self.stage(x, i, side, side)?;
            let y = self.norm(&x, &format!("bb.norm{i}"))?;
            let y = self.c.transpose(&y);
            outs.push(self.c.reshape(y, &[dim, side, side]));
            if i < 3 {
                let half = side.div_ceil(2);
                let index: Vec<u32> = (0..half * half)
                    .flat_map(|k| {
                        let (y, x) = (k / half * 2, k % half * 2);
                        [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(dy, dx)| {
                            if y + dy < side && x + dx < side {
                                ((y + dy) * side + x + dx) as u32
                            } else {
                                u32::MAX
                            }
                        })
                    })
                    .collect();
                let y = self.c.rows(&x, &index);
                let y = self.c.reshape(y, &[half * half, 4 * dim]);
                let y = self.norm(&y, &format!("bb.layers.{i}.downsample.norm"))?;
                x = self.linear(&y, &format!("bb.layers.{i}.downsample.reduction"), false)?;
                side = half;
            }
        }
        Ok(outs)
    }

    /// Convolution déformable, normalisée puis coupée à zéro.
    fn deform(&self, x: &C::T, name: &str) -> Result<C::T, PhotoError> {
        let at = format!("{name}.atrous_conv");
        let offsets = self.conv(x, &format!("{at}.offset_conv"))?;
        let gain = self.conv(x, &format!("{at}.modulator_conv"))?;
        let gain = self.c.act(&gain, Act::Sigmoid);
        let gain = self.c.add(&gain, &gain);
        let w = self
            .c
            .weight(self.w, &format!("{at}.regular_conv.weight"))?;
        let pad = self.c.shape(&w)[2] / 2;
        let y = self.c.deform_conv(x, &offsets, &gain, &w, pad);
        let y = self.batch_norm(&y, &format!("{name}.bn"))?;
        Ok(self.c.act(&y, Act::Relu))
    }

    /// Bloc du décodeur.
    fn block(&self, x: &C::T, name: &str) -> Result<C::T, PhotoError> {
        let x = self.conv(x, &format!("{name}.conv_in"))?;
        let x = self.batch_norm(&x, &format!("{name}.bn_in"))?;
        let x = self.c.act(&x, Act::Relu);
        let at = format!("{name}.dec_att");
        let mut parts = vec![self.deform(&x, &format!("{at}.aspp1"))?];
        for i in 0..3 {
            parts.push(self.deform(&x, &format!("{at}.aspp_deforms.{i}"))?);
        }
        // Moyenne de toute l'image, étalée.
        let shape = self.c.shape(&x).to_vec();
        let (h, w) = (shape[1], shape[2]);
        let data = self.c.download(&x)?;
        let mean: Vec<f32> = data
            .chunks_exact(h * w)
            .map(|p| p.iter().sum::<f32>() / (h * w) as f32)
            .collect();
        let mean = self.c.upload(&[shape[0], 1, 1], mean)?;
        let mean = self.conv(&mean, &format!("{at}.global_avg_pool.1"))?;
        let mean = self.batch_norm(&mean, &format!("{at}.global_avg_pool.2"))?;
        let mean = self.c.act(&mean, Act::Relu);
        parts.push(self.c.resize(&mean, h, w));
        // Convolution 1 × 1 des cinq résultats mis bout à bout : la somme de cinq convolutions
        // donne la même chose sans jamais ranger plus de 128 Mo d'un bloc.
        let (shape, mix) = self.w.read(&format!("{at}.conv1.weight"))?;
        let (o, each) = (shape[0], shape[1] / parts.len());
        let mut sum: Option<C::T> = None;
        for (i, part) in parts.iter().enumerate() {
            let w = (0..o)
                .flat_map(|r| &mix[(r * parts.len() + i) * each..][..each])
                .copied()
                .collect();
            let w = self.c.upload(&[o, each, 1, 1], w)?;
            let y = self.c.conv(part, &w, None, 0);
            sum = Some(match sum {
                Some(s) => self.c.add(&s, &y),
                None => y,
            });
        }
        let x = sum.ok_or_else(|| PhotoError::Request("décodeur vide".to_owned()))?;
        let x = self.batch_norm(&x, &format!("{at}.bn1"))?;
        let x = self.c.act(&x, Act::Relu);
        let x = self.conv(&x, &format!("{name}.conv_out"))?;
        self.batch_norm(&x, &format!("{name}.bn_out"))
    }

    /// L'image d'entrée repliée en `[3·k², côté/k, côté/k]`, lue par deux convolutions.
    fn fold(&self, image: &[f32], k: usize, name: &str) -> Result<C::T, PhotoError> {
        let side = SIZE / k;
        let mut data = vec![0f32; 3 * SIZE * SIZE];
        // Canaux dans l'ordre : couleur, ligne du carreau, colonne du carreau.
        for (i, v) in data.iter_mut().enumerate() {
            let (ch, rest) = (i / (side * side), i % (side * side));
            let (y, x) = (rest / side, rest % side);
            let (c, gy, gx) = (ch / (k * k), ch / k % k, ch % k);
            *v = image[(c * SIZE + gy * side + y) * SIZE + gx * side + x];
        }
        let x = self.c.upload(&[3 * k * k, side, side], data)?;
        let x = self.conv(&x, &format!("{name}.conv1"))?;
        self.conv(&x, &format!("{name}.conv_out"))
    }
}

/// Réduit de moitié une image `[3, n, n]`, coins alignés.
fn halve(image: &[f32]) -> Vec<f32> {
    use crate::nn::{Array, Cpu};
    let x = Array::new(&[3, SIZE, SIZE], image.to_vec());
    Cpu.resize(&x, SIZE / 2, SIZE / 2).data.as_ref().clone()
}

impl<'w> Cutout<'w> {
    /// Prépare le réseau.
    ///
    /// # Errors
    /// [`PhotoError::Weights`] si le fichier est celui d'un autre réseau.
    pub fn new(weights: &'w Weights) -> Result<Self, PhotoError> {
        weights.read("decoder.conv_out1.0.bias")?;
        Ok(Self { weights })
    }

    /// Image `[3, 1024, 1024]` sRGB entre 0 et 1 → présence de l'objet (0 à 1) par pixel.
    ///
    /// # Errors
    /// [`PhotoError`] si un poids manque ou si la carte graphique lâche.
    pub fn mask<C: Compute>(&self, c: &C, image: &[f32]) -> Result<Vec<f32>, PhotoError> {
        if image.len() != 3 * SIZE * SIZE {
            return Err(PhotoError::Request(format!(
                "image de {} nombres reçue, {} attendus",
                image.len(),
                3 * SIZE * SIZE
            )));
        }
        let x = Ctx { c, w: self.weights };
        let mean = [0.485, 0.456, 0.406];
        let std = [0.229, 0.224, 0.225];
        let image: Vec<f32> = image
            .iter()
            .enumerate()
            .map(|(i, v)| (v - mean[i / (SIZE * SIZE)]) / std[i / (SIZE * SIZE)])
            .collect();
        let full = x.backbone(&image, SIZE)?;
        let half = x.backbone(&halve(&image), SIZE / 2)?;
        let side = |t: &C::T| c.shape(t)[1];
        let mut f: Vec<C::T> = full
            .iter()
            .zip(&half)
            .map(|(a, b)| c.concat(&[a, &c.resize(b, side(a), side(a))]))
            .collect();
        let last = side(&f[3]);
        let context: Vec<C::T> = f[..3].iter().map(|t| c.resize(t, last, last)).collect();
        f[3] = c.concat(&[&context[0], &context[1], &context[2], &f[3]]);
        c.check()?;
        let mut p = x.block(&f[3], "squeeze_module.0")?;
        for (k, level) in [(32, 4), (16, 3), (8, 2), (4, 1)] {
            let seen = x.fold(&image, k, &format!("decoder.ipt_blk{}", level + 1))?;
            p = x.block(
                &c.concat(&[&p, &seen]),
                &format!("decoder.decoder_block{level}"),
            )?;
            c.check()?;
            if level > 1 {
                let at = format!("decoder.gdt_convs_{level}");
                let g = x.batch_norm(&x.conv(&p, &format!("{at}.0"))?, &format!("{at}.1"))?;
                let g = c.act(&g, Act::Relu);
                let g = x.conv(&g, &format!("decoder.gdt_convs_attn_{level}.0"))?;
                p = c.mask(&p, &c.act(&g, Act::Sigmoid));
                let next = &f[level - 2];
                let wide = c.resize(&p, side(next), side(next));
                let side_in = x.conv(next, &format!("decoder.lateral_block{level}.conv"))?;
                p = c.add(&wide, &side_in);
            }
        }
        // Dernière convolution 1 × 1 : faite avant d'agrandir, le résultat est le même (les
        // deux opérations sont linéaires) et la mémoire est divisée par vingt.
        let (_, w) = self.weights.read("decoder.conv_out1.0.weight")?;
        let (_, b) = self.weights.read("decoder.conv_out1.0.bias")?;
        let deep = c.shape(&p)[0];
        let a = c.upload(&[1, deep, 1, 1], w[..deep].to_vec())?;
        let e = c.upload(&[1, w.len() - deep, 1, 1], w[deep..].to_vec())?;
        let b = c.upload(&[1], b)?;
        let wide = c.resize(&c.conv(&p, &a, None, 0), SIZE, SIZE);
        // Pleine définition par bandes, avec deux lignes de marge (deux convolutions de 3 × 3).
        let mut bands = Vec::new();
        for y0 in (0..SIZE).step_by(BAND) {
            let (from, to) = (y0.saturating_sub(2), (y0 + BAND + 2).min(SIZE));
            let data = (0..3)
                .flat_map(|c| &image[(c * SIZE + from) * SIZE..(c * SIZE + to) * SIZE])
                .copied()
                .collect();
            let y = c.upload(&[3, to - from, SIZE], data)?;
            let y = x.conv(&y, "decoder.ipt_blk1.conv1")?;
            let y = x.conv(&y, "decoder.ipt_blk1.conv_out")?;
            let y = c.reshape(c.conv(&y, &e, Some(&b), 0), &[to - from, SIZE]);
            let keep: Vec<u32> = (0..BAND).map(|i| (y0 - from + i) as u32).collect();
            bands.push(c.rows(&y, &keep));
        }
        let fine = c.concat(&bands.iter().collect::<Vec<_>>());
        let fine = c.reshape(fine, &[1, SIZE, SIZE]);
        let out = c.download(&c.act(&c.add(&wide, &fine), Act::Sigmoid))?;
        c.check()?;
        Ok(out)
    }
}
