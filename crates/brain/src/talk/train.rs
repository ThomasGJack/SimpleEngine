//! Entraînement du modèle de dialogue : AdamW, lots répartis sur plusieurs fils, gradient
//! borné, taux d'apprentissage avec montée puis descente en cosinus.
//!
//! Le lot est toujours coupé en [`SHARDS`] parts additionnées dans le même ordre : le
//! résultat ne dépend pas du nombre de cœurs de la machine.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};

use super::model::{Sequence, TalkModel};
use crate::math::BrainRng;

/// Nombre fixe de parts d'un lot (indépendant du nombre de cœurs).
pub const SHARDS: usize = 8;

/// Réglages d'un entraînement.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TalkTrainOptions {
    /// Nombre de pas d'optimisation.
    pub steps: usize,
    /// Séquences par pas.
    pub batch: usize,
    /// Taux d'apprentissage maximal.
    pub learning_rate: f32,
    /// Pas de montée progressive du taux.
    pub warmup: usize,
    /// Décroissance des poids (AdamW).
    pub weight_decay: f32,
    /// Norme maximale du gradient.
    pub clip: f32,
    /// Graine (ordre des exemples).
    pub seed: u64,
    /// Fils de calcul (0 = tous les cœurs).
    pub threads: usize,
}

impl Default for TalkTrainOptions {
    fn default() -> Self {
        Self {
            steps: 300,
            batch: 16,
            learning_rate: 3e-3,
            warmup: 20,
            weight_decay: 0.01,
            clip: 1.0,
            seed: 1,
            threads: 0,
        }
    }
}

/// État de l'optimiseur (gardé entre deux entraînements pour affiner sans à-coup).
#[derive(Debug, Clone, Default)]
pub struct AdamState {
    m: Vec<f32>,
    v: Vec<f32>,
    step: u64,
}

/// Un point de la courbe d'apprentissage.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LossPoint {
    /// Pas.
    pub step: usize,
    /// Perte moyenne par jeton sur le lot.
    pub loss: f32,
}

/// Nombre de fils à utiliser.
#[must_use]
pub fn thread_count(requested: usize) -> usize {
    if requested > 0 {
        requested
    } else {
        std::thread::available_parallelism().map_or(1, usize::from)
    }
}

/// Perte et gradient d'un lot, calculés en parallèle. Renvoie `(perte moyenne, jetons)`.
pub fn batch_grad(
    model: &TalkModel,
    batch: &[&Sequence],
    threads: usize,
    grad: &mut [f32],
) -> (f32, usize) {
    grad.fill(0.0);
    let n = model.params.len();
    let shards: Vec<Vec<&Sequence>> = (0..SHARDS)
        .map(|s| batch.iter().skip(s).step_by(SHARDS).copied().collect())
        .collect();
    let threads = threads.clamp(1, SHARDS);
    let mut results: Vec<Option<(Vec<f32>, f32, usize)>> = (0..SHARDS).map(|_| None).collect();
    std::thread::scope(|scope| {
        let mut handles = Vec::new();
        for w in 0..threads {
            let shards = &shards;
            handles.push(scope.spawn(move || {
                let mut out = Vec::new();
                for (s, shard) in shards.iter().enumerate().skip(w).step_by(threads) {
                    let mut g = vec![0.0f32; n];
                    let (mut loss, mut count) = (0.0f32, 0usize);
                    for seq in shard {
                        let (l, c) = model.loss_and_grad(seq, &mut g);
                        loss += l;
                        count += c;
                    }
                    out.push((s, g, loss, count));
                }
                out
            }));
        }
        for h in handles {
            if let Ok(parts) = h.join() {
                for (s, g, l, c) in parts {
                    results[s] = Some((g, l, c));
                }
            }
        }
    });
    let (mut loss, mut count) = (0.0f32, 0usize);
    for (g, l, c) in results.into_iter().flatten() {
        for (a, b) in grad.iter_mut().zip(&g) {
            *a += b;
        }
        loss += l;
        count += c;
    }
    // Chaque séquence a déjà son poids 1/len ; moyenne sur le lot.
    let inv = 1.0 / batch.len().max(1) as f32;
    for g in grad.iter_mut() {
        *g *= inv;
    }
    (loss / count.max(1) as f32, count)
}

/// Taux d'apprentissage au pas `step` (montée linéaire puis cosinus jusqu'à 10 %).
#[must_use]
pub fn lr_at(o: &TalkTrainOptions, step: usize) -> f32 {
    if step < o.warmup {
        return o.learning_rate * (step + 1) as f32 / o.warmup as f32;
    }
    let span = o.steps.saturating_sub(o.warmup).max(1) as f32;
    let p = ((step - o.warmup) as f32 / span).min(1.0);
    let cos = 0.5 * (1.0 + (std::f32::consts::PI * p).cos());
    o.learning_rate * (0.1 + 0.9 * cos)
}

/// Entraîne `model` sur `data`. `on_step(pas, perte)` est appelé à chaque pas ; `stop`
/// interrompt proprement. Renvoie la courbe.
pub fn train_model(
    model: &mut TalkModel,
    adam: &mut AdamState,
    data: &[Sequence],
    o: &TalkTrainOptions,
    stop: Option<&Arc<AtomicBool>>,
    mut on_step: impl FnMut(usize, f32),
) -> Vec<LossPoint> {
    let n = model.params.len();
    if adam.m.len() != n {
        adam.m = vec![0.0; n];
        adam.v = vec![0.0; n];
        adam.step = 0;
    }
    let mut no_decay = vec![false; n];
    for r in model.layout.gains(&model.config) {
        no_decay[r].fill(true);
    }
    let threads = thread_count(o.threads);
    let mut grad = vec![0.0f32; n];
    let mut rng = BrainRng::new(o.seed);
    let mut order: Vec<usize> = (0..data.len()).collect();
    let mut cursor = order.len();
    let mut curve = Vec::new();
    if data.is_empty() {
        return curve;
    }
    let (b1, b2, eps) = (0.9f32, 0.95f32, 1e-8f32);
    for step in 0..o.steps {
        if stop.is_some_and(|s| s.load(Ordering::Relaxed)) {
            break;
        }
        let mut batch = Vec::with_capacity(o.batch);
        while batch.len() < o.batch.max(1) {
            if cursor >= order.len() {
                // Mélange de Fisher-Yates déterministe.
                for i in (1..order.len()).rev() {
                    let j = (rng.next_u64() % (i as u64 + 1)) as usize;
                    order.swap(i, j);
                }
                cursor = 0;
            }
            batch.push(&data[order[cursor]]);
            cursor += 1;
        }
        let (loss, _) = batch_grad(model, &batch, threads, &mut grad);
        let norm = grad.iter().map(|g| g * g).sum::<f32>().sqrt();
        let clip = if norm > o.clip { o.clip / norm } else { 1.0 };
        adam.step += 1;
        let lr = lr_at(o, step);
        let c1 = 1.0 - b1.powi(adam.step.min(10_000) as i32);
        let c2 = 1.0 - b2.powi(adam.step.min(10_000) as i32);
        for i in 0..n {
            let g = grad[i] * clip;
            adam.m[i] = b1 * adam.m[i] + (1.0 - b1) * g;
            adam.v[i] = b2 * adam.v[i] + (1.0 - b2) * g * g;
            let upd = (adam.m[i] / c1) / ((adam.v[i] / c2).sqrt() + eps);
            let decay = if no_decay[i] { 0.0 } else { o.weight_decay };
            model.params[i] -= lr * (upd + decay * model.params[i]);
        }
        curve.push(LossPoint { step, loss });
        on_step(step, loss);
    }
    curve
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::talk::model::TalkConfig;

    #[test]
    fn learns_to_copy_a_pattern() {
        let cfg = TalkConfig {
            vocab: 300,
            dim: 32,
            layers: 2,
            heads: 2,
            hidden: 64,
            context: 24,
        };
        let mut m = TalkModel::new(cfg, 1).unwrap_or_else(|e| panic!("{e}"));
        // Question → réponse fixe par question (une association à apprendre).
        let data: Vec<Sequence> = (0..8u32)
            .map(|q| Sequence {
                tokens: vec![1, 20 + q, 7, 100 + q * 3, 101 + q * 3, 2],
                loss_from: 3,
            })
            .collect();
        let o = TalkTrainOptions {
            steps: 150,
            batch: 8,
            learning_rate: 1e-2,
            warmup: 10,
            threads: 2,
            ..TalkTrainOptions::default()
        };
        let mut adam = AdamState::default();
        let curve = train_model(&mut m, &mut adam, &data, &o, None, |_, _| {});
        let (first, last) = (curve[0].loss, curve[curve.len() - 1].loss);
        assert!(last < 0.1 * first, "perte {first} → {last}");
        // Même résultat avec un autre nombre de fils.
        let mut m2 = TalkModel::new(cfg, 1).unwrap_or_else(|e| panic!("{e}"));
        let o2 = TalkTrainOptions { threads: 3, ..o };
        let _ = train_model(
            &mut m2,
            &mut AdamState::default(),
            &data,
            &o2,
            None,
            |_, _| {},
        );
        assert_eq!(m.params, m2.params);
    }
}

#[cfg(test)]
mod bench {
    use super::*;
    use crate::talk::model::TalkConfig;

    /// `cargo test -p se_brain --release --lib talk_bench -- --ignored --nocapture`
    #[test]
    #[ignore = "mesure de vitesse, en release"]
    fn talk_bench() {
        let cfg = TalkConfig {
            vocab: 4096,
            dim: 256,
            layers: 6,
            heads: 4,
            hidden: 768,
            context: 256,
        };
        let m = TalkModel::new(cfg, 1).unwrap_or_else(|e| panic!("{e}"));
        println!("paramètres : {}", cfg.param_count());
        let seqs: Vec<Sequence> = (0..16u32)
            .map(|s| Sequence {
                tokens: (0..200).map(|i| (i * 7 + s) % 4096).collect(),
                loss_from: 150,
            })
            .collect();
        let batch: Vec<&Sequence> = seqs.iter().collect();
        let mut g = vec![0.0; m.params.len()];
        for th in [1, 2, 4] {
            let t = std::time::Instant::now();
            let _ = batch_grad(&m, &batch, th, &mut g);
            let dt = t.elapsed().as_secs_f32();
            println!(
                "lot 16×200, {th} fils : {dt:.2} s → {:.0} jetons/s",
                3200.0 / dt
            );
        }
        let t = std::time::Instant::now();
        let _ = m.loss_and_grad(&seqs[0], &mut g);
        println!("1 séquence, 1 fil : {:.3} s", t.elapsed().as_secs_f32());
        let t = std::time::Instant::now();
        let mut s = m.session();
        for i in 0..200 {
            s.feed(i, true);
        }
        let dt = t.elapsed().as_secs_f32();
        println!("inférence : {:.2} ms/jeton", dt * 1000.0 / 200.0);
    }
}
