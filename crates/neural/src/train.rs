//! Apprentissage d'un réseau dense sur processeur : descente de gradient (Adam) par paquets.
//!
//! Chaque paquet est coupé en morceaux de taille fixe, dont les gradients s'additionnent dans
//! l'ordre : même graine, mêmes poids au bit près, quel que soit le nombre de cœurs.

use rayon::prelude::*;

use crate::error::NeuralError;
use crate::examples::Examples;
use crate::math::{BrainRng, tanh_in_place};
use crate::mlp::{Mlp, MlpWork};
use crate::tensor::Matrix;

/// Exemples calculés ensemble par un cœur.
const SHARD: usize = 64;

/// Réglages d'un apprentissage.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Recipe {
    /// Passages sur tous les exemples.
    pub epochs: u32,
    /// Exemples par pas.
    pub batch: usize,
    /// Pas de départ ; il descend jusqu'à un centième en demi-cosinus.
    pub rate: f32,
    /// Oubli des poids inutiles (AdamW).
    pub decay: f32,
    /// Graine.
    pub seed: u64,
}

impl Default for Recipe {
    fn default() -> Self {
        Self {
            epochs: 40,
            batch: 256,
            rate: 2e-3,
            decay: 1e-3,
            seed: 1,
        }
    }
}

/// Où en est l'apprentissage après un passage.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Epoch {
    /// Passage, à partir de 1.
    pub number: u32,
    /// Erreur quadratique moyenne d'une sortie, sur les exemples appris.
    pub learned: f32,
}

struct Pass {
    acts: Vec<Vec<f32>>,
    grads: Vec<f32>,
    loss: f64,
}

/// Gradients d'un morceau de `n` exemples.
fn pass(net: &Mlp, x: Vec<f32>, y: &[f32], n: usize) -> Pass {
    let (mut q, mut s) = (Vec::new(), Vec::new());
    let mut acts = vec![x];
    for (k, layer) in net.layers.iter().enumerate() {
        let mut out = Vec::new();
        layer
            .w
            .matmat(&acts[k], n, &layer.b, &mut q, &mut s, &mut out);
        if k + 1 < net.layers.len() {
            tanh_in_place(&mut out);
        }
        acts.push(out);
    }
    let mut delta: Vec<f32> = acts[net.layers.len()]
        .iter()
        .zip(y)
        .map(|(a, y)| a - y)
        .collect();
    let loss = delta.iter().map(|d| f64::from(*d) * f64::from(*d)).sum();
    let mut grads = vec![0.0f32; net.count()];
    let mut end = grads.len();
    for (k, layer) in net.layers.iter().enumerate().rev() {
        let (rows, cols) = (layer.w.rows(), layer.w.cols());
        let start = end - rows * cols - rows;
        let (gw, gb) = grads[start..end].split_at_mut(rows * cols);
        end = start;
        let Matrix::F32 { data, .. } = &layer.w else {
            break;
        };
        let mut back = vec![0.0f32; n * cols];
        for e in 0..n {
            let x = &acts[k][e * cols..(e + 1) * cols];
            let d = &delta[e * rows..(e + 1) * rows];
            let back = &mut back[e * cols..(e + 1) * cols];
            for r in 0..rows {
                let d = d[r];
                gb[r] += d;
                let gw = &mut gw[r * cols..(r + 1) * cols];
                gw.iter_mut().zip(x).for_each(|(g, x)| *g += d * x);
                if k > 0 {
                    let w = &data[r * cols..(r + 1) * cols];
                    back.iter_mut().zip(w).for_each(|(b, w)| *b += d * w);
                }
            }
        }
        // Pente de tanh.
        back.iter_mut()
            .zip(&acts[k])
            .for_each(|(b, a)| *b *= 1.0 - a * a);
        delta = back;
    }
    Pass { acts, grads, loss }
}

/// Vérifie que `net` peut apprendre `examples` ; renvoie ses tailles.
pub(crate) fn check(net: &Mlp, examples: &Examples) -> Result<Vec<usize>, NeuralError> {
    let sizes = net.sizes();
    if examples.is_empty() {
        return Err(NeuralError::Training("aucun exemple".into()));
    }
    if sizes.first() != Some(&examples.inputs) || sizes.last() != Some(&examples.outputs) {
        return Err(NeuralError::Training(format!(
            "les exemples ont {} entrées et {} sorties, le réseau {sizes:?}",
            examples.inputs, examples.outputs
        )));
    }
    Ok(sizes)
}

/// Apprend `examples` (entrées déjà à l'échelle) à `net`. `each` est appelé après chaque passage
/// et peut tout arrêter en renvoyant `false`.
///
/// # Errors
/// Aucun exemple, tailles différentes de celles du réseau, valeurs démesurées.
pub fn fit(
    net: &mut Mlp,
    examples: &Examples,
    recipe: &Recipe,
    mut each: impl FnMut(Epoch, &Mlp) -> bool,
) -> Result<(), NeuralError> {
    let sizes = check(net, examples)?;
    let count = examples.len();
    let mut params = net.params();
    let (mut m, mut v) = (vec![0.0f32; params.len()], vec![0.0f32; params.len()]);
    // Les biais ne s'oublient pas.
    let mut fades = Vec::with_capacity(params.len());
    for w in sizes.windows(2) {
        fades.extend(std::iter::repeat_n(true, w[0] * w[1]));
        fades.extend(std::iter::repeat_n(false, w[1]));
    }
    let mut order: Vec<u32> = (0..count as u32).collect();
    let mut rng = BrainRng::new(recipe.seed);
    let batch = recipe.batch.max(1);
    let steps = (count.div_ceil(batch) * recipe.epochs as usize).max(1);
    let mut step = 0usize;
    let mut sum = vec![0.0f32; params.len()];
    for number in 1..=recipe.epochs {
        for i in (1..order.len()).rev() {
            order.swap(i, (rng.next_u64() % (i as u64 + 1)) as usize);
        }
        let mut loss = 0.0;
        for ids in order.chunks(batch) {
            let shards: Vec<Pass> = ids
                .par_chunks(SHARD)
                .map(|ids| {
                    let gather = |of: &dyn Fn(usize) -> Vec<f32>| -> Vec<f32> {
                        ids.iter().flat_map(|i| of(*i as usize)).collect()
                    };
                    let x = gather(&|i| examples.seen(i).to_vec());
                    let y = gather(&|i| examples.wanted(i).to_vec());
                    pass(net, x, &y, ids.len())
                })
                .collect();
            sum.fill(0.0);
            for shard in &shards {
                loss += shard.loss;
                sum.iter_mut().zip(&shard.grads).for_each(|(s, g)| *s += g);
                debug_assert_eq!(shard.acts.len(), net.layers.len() + 1);
            }
            step += 1;
            let done = step as f32 / steps as f32;
            let rate =
                recipe.rate * (0.01 + 0.99 * 0.5 * (1.0 + (std::f32::consts::PI * done).cos()));
            let (b1, b2) = (0.9f32, 0.999f32);
            let (c1, c2) = (
                1.0 / (1.0 - b1.powi(step as i32)),
                1.0 / (1.0 - b2.powi(step as i32)),
            );
            let mean = 1.0 / ids.len() as f32;
            for i in 0..params.len() {
                let g = sum[i] * mean;
                m[i] = b1 * m[i] + (1.0 - b1) * g;
                v[i] = b2 * v[i] + (1.0 - b2) * g * g;
                let fade = if fades[i] {
                    recipe.decay * params[i]
                } else {
                    0.0
                };
                params[i] -= rate * (m[i] * c1 / ((v[i] * c2).sqrt() + 1e-8) + fade);
            }
            if let Some(next) = Mlp::from_params(&sizes, &params) {
                *net = next;
            }
        }
        if !params.iter().all(|p| p.is_finite()) {
            return Err(NeuralError::Training(
                "les poids s'envolent : valeurs démesurées dans les exemples, ou pas trop grand"
                    .into(),
            ));
        }
        let learned = (loss / (count * examples.outputs) as f64).sqrt() as f32;
        if !each(Epoch { number, learned }, net) {
            break;
        }
    }
    Ok(())
}

/// Erreur quadratique moyenne d'une sortie de `net` sur `examples`.
#[must_use]
pub fn rms(net: &Mlp, examples: &Examples) -> f32 {
    let mut work = MlpWork::default();
    let mut sum = 0.0f64;
    let (x, y) = (examples.inputs * SHARD, examples.outputs * SHARD);
    for (x, y) in examples.x.chunks(x.max(1)).zip(examples.y.chunks(y.max(1))) {
        let out = net.run(x, x.len() / examples.inputs, &mut work);
        sum += (out.iter().zip(y))
            .map(|(a, b)| f64::from(a - b).powi(2))
            .sum::<f64>();
    }
    (sum / examples.y.len().max(1) as f64).sqrt() as f32
}
