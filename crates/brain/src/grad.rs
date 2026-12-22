//! Apprentissage par gradient pour les cerveaux MLP : imitation (copier des
//! démonstrations), distillation (copier un comportement coûteux) et PPO léger.
//!
//! Calcul en `f32`, ordre fixe, une seule passe à la fois : reproductible par graine.

use serde::{Deserialize, Serialize};

use crate::math::{BrainRng, sigmoid, tanh};
use crate::net::{Matrix, Network};
use crate::spec::{Action, Activation, BrainSpec, NetKind};

/// Ce que le cerveau aurait dû faire pour une action.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ActionTarget {
    /// Option choisie (`move_to`, `choice`).
    Index(usize),
    /// Interrupteur (`flag`).
    Flag(bool),
    /// Direction (`steer`), longueur ≤ 1.
    Steer([f32; 2]),
    /// Valeur réelle (`speed`, `value`), dans [min, max].
    Value(f32),
}

/// Un exemple : entrées perçues et cible pour chaque action (dans l'ordre des actions).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sample {
    /// Entrées du réseau.
    pub inputs: Vec<f32>,
    /// Une cible par action.
    pub targets: Vec<ActionTarget>,
}

/// Compte rendu d'une passe d'imitation.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Default)]
pub struct FitReport {
    /// Perte moyenne de la dernière passe.
    pub loss: f32,
    /// Part des choix discrets identiques à la cible (0 à 1).
    pub accuracy: f32,
}

/// Vérifie qu'un réseau peut apprendre par gradient (MLP en `f32`).
///
/// # Errors
/// Message lisible si le cerveau est une GRU.
pub fn check_trainable(spec: &BrainSpec) -> Result<(), String> {
    if spec.kind == NetKind::Gru {
        return Err(format!(
            "cerveau « {} » de type gru : l'imitation, la distillation et le PPO demandent un mlp ; utilisez les stratégies d'évolution (algorithm = \"es\")",
            spec.name
        ));
    }
    Ok(())
}

fn inv_sigmoid(p: f32) -> f32 {
    let p = p.clamp(1e-3, 1.0 - 1e-3);
    (p / (1.0 - p)).ln()
}

fn atanh(x: f32) -> f32 {
    let x = x.clamp(-0.999, 0.999);
    0.5 * ((1.0 + x) / (1.0 - x)).ln()
}

/// Sorties brutes du réseau qui produisent exactement les cibles (pour jouer une
/// démonstration dans le moteur).
#[must_use]
pub fn outputs_for(spec: &BrainSpec, targets: &[ActionTarget]) -> Vec<f32> {
    let mut out = Vec::with_capacity(spec.outputs());
    for (action, target) in spec.actions.iter().zip(targets) {
        match (action, target) {
            (Action::MoveTo { targets: t }, ActionTarget::Index(i)) => {
                out.extend((0..t.len()).map(|k| if k == *i { 4.0 } else { -4.0 }));
            }
            (Action::Choice { options, .. }, ActionTarget::Index(i)) => {
                out.extend((0..options.len()).map(|k| if k == *i { 4.0 } else { -4.0 }));
            }
            (Action::Flag { .. }, ActionTarget::Flag(b)) => out.push(if *b { 4.0 } else { -4.0 }),
            (
                Action::Speed { min, max } | Action::Value { min, max, .. },
                ActionTarget::Value(v),
            ) => {
                let p = if max > min {
                    (v - min) / (max - min)
                } else {
                    0.5
                };
                out.push(inv_sigmoid(p));
            }
            (Action::Steer { .. }, ActionTarget::Steer(d)) => {
                out.extend([atanh(d[0]), atanh(d[1])])
            }
            (a, _) => out.extend(std::iter::repeat_n(0.0, a.width())),
        }
    }
    out.resize(spec.outputs(), 0.0);
    out
}

/// Cible déduite des sorties d'un réseau (pour comparer deux cerveaux, ou distiller).
#[must_use]
pub fn targets_of(spec: &BrainSpec, outputs: &[f32]) -> Vec<ActionTarget> {
    let mut at = 0;
    spec.actions
        .iter()
        .map(|a| {
            let o = &outputs[at..at + a.width()];
            at += a.width();
            match a {
                Action::MoveTo { .. } | Action::Choice { .. } => ActionTarget::Index(argmax(o)),
                Action::Flag { .. } => ActionTarget::Flag(o[0] > 0.0),
                Action::Speed { min, max } | Action::Value { min, max, .. } => {
                    ActionTarget::Value(min + (max - min) * sigmoid(o[0]))
                }
                Action::Steer { .. } => ActionTarget::Steer([tanh(o[0]), tanh(o[1])]),
            }
        })
        .collect()
}

pub(crate) fn argmax(v: &[f32]) -> usize {
    let mut best = 0;
    for (i, x) in v.iter().enumerate() {
        if *x > v[best] {
            best = i;
        }
    }
    best
}

pub(crate) fn softmax(v: &[f32]) -> Vec<f32> {
    let m = v.iter().copied().fold(f32::MIN, f32::max);
    let e: Vec<f32> = v.iter().map(|x| (x - m).exp()).collect();
    let s: f32 = e.iter().sum();
    e.into_iter().map(|x| x / s).collect()
}

/// Passe avant en gardant les activations de chaque couche (pour la rétropropagation).
pub(crate) fn forward_cache(net: &Network, input: &[f32]) -> Vec<Vec<f32>> {
    let mut acts = vec![input.to_vec()];
    let last = net.layers.len() - 1;
    for (i, layer) in net.layers.iter().enumerate() {
        let Matrix::F32 { rows, cols, data } = &layer.w else {
            return acts;
        };
        let x = &acts[acts.len() - 1];
        let mut y: Vec<f32> = (0..*rows)
            .map(|r| crate::math::dot_f32(&data[r * cols..(r + 1) * cols], x) + layer.b[r])
            .collect();
        if i < last {
            match net.activation {
                Activation::Tanh => y.iter_mut().for_each(|v| *v = tanh(*v)),
                Activation::Relu => y.iter_mut().for_each(|v| *v = v.max(0.0)),
            }
        }
        acts.push(y);
    }
    acts
}

/// Rétropropage `dlogits` et ajoute les gradients à `grads` (même ordre que
/// [`Network::params`]).
pub(crate) fn backward(net: &Network, acts: &[Vec<f32>], dlogits: &[f32], grads: &mut [f32]) {
    // Début de chaque couche dans le vecteur de paramètres.
    let mut offsets = Vec::with_capacity(net.layers.len());
    let mut at = 0;
    for l in &net.layers {
        offsets.push(at);
        at += l.w.rows() * l.w.cols() + l.b.len();
    }
    let mut delta = dlogits.to_vec();
    for li in (0..net.layers.len()).rev() {
        let layer = &net.layers[li];
        let Matrix::F32 { rows, cols, data } = &layer.w else {
            return;
        };
        let x = &acts[li];
        let off = offsets[li];
        for r in 0..*rows {
            let d = delta[r];
            if d == 0.0 {
                continue;
            }
            let g = &mut grads[off + r * cols..off + (r + 1) * cols];
            for c in 0..*cols {
                g[c] += d * x[c];
            }
            grads[off + rows * cols + r] += d;
        }
        if li == 0 {
            break;
        }
        let mut prev = vec![0.0f32; *cols];
        for r in 0..*rows {
            let d = delta[r];
            if d == 0.0 {
                continue;
            }
            let w = &data[r * cols..(r + 1) * cols];
            for c in 0..*cols {
                prev[c] += d * w[c];
            }
        }
        // Dérivée de l'activation de la couche précédente.
        let a = &acts[li];
        for (p, y) in prev.iter_mut().zip(a) {
            *p *= match net.activation {
                Activation::Tanh => 1.0 - y * y,
                Activation::Relu => {
                    if *y > 0.0 {
                        1.0
                    } else {
                        0.0
                    }
                }
            };
        }
        delta = prev;
    }
}

/// Perte d'imitation et gradient par rapport aux sorties brutes. Renvoie
/// `(perte, bons choix discrets, choix discrets)`.
pub(crate) fn imitation_loss(
    spec: &BrainSpec,
    logits: &[f32],
    targets: &[ActionTarget],
    dlogits: &mut [f32],
) -> (f32, u32, u32) {
    let mut loss = 0.0;
    let (mut good, mut total) = (0, 0);
    let mut at = 0;
    for (action, target) in spec.actions.iter().zip(targets) {
        let w = action.width();
        // « 2 » au lieu de « 2.0 » dans un fichier écrit à la main se lit comme un rang.
        let target = match (action, target) {
            (Action::Speed { .. } | Action::Value { .. }, ActionTarget::Index(i)) => {
                &ActionTarget::Value(*i as f32)
            }
            _ => target,
        };
        let o = &logits[at..at + w];
        let d = &mut dlogits[at..at + w];
        match (action, target) {
            (Action::MoveTo { .. } | Action::Choice { .. }, ActionTarget::Index(i)) if *i < w => {
                let p = softmax(o);
                loss -= p[*i].max(1e-7).ln();
                for k in 0..w {
                    d[k] = p[k] - if k == *i { 1.0 } else { 0.0 };
                }
                total += 1;
                good += u32::from(argmax(o) == *i);
            }
            (Action::Flag { .. }, ActionTarget::Flag(b)) => {
                let p = sigmoid(o[0]);
                let y = if *b { 1.0 } else { 0.0 };
                loss -= if *b {
                    p.max(1e-7).ln()
                } else {
                    (1.0 - p).max(1e-7).ln()
                };
                d[0] = p - y;
                total += 1;
                good += u32::from((o[0] > 0.0) == *b);
            }
            (
                Action::Speed { min, max } | Action::Value { min, max, .. },
                ActionTarget::Value(v),
            ) => {
                let y = if max > min {
                    (v - min) / (max - min)
                } else {
                    0.5
                };
                let p = sigmoid(o[0]);
                loss += (p - y) * (p - y);
                d[0] = 2.0 * (p - y) * p * (1.0 - p);
            }
            (Action::Steer { .. }, ActionTarget::Steer(t)) => {
                for k in 0..2 {
                    let p = tanh(o[k]);
                    loss += (p - t[k]) * (p - t[k]);
                    d[k] = 2.0 * (p - t[k]) * (1.0 - p * p);
                }
            }
            _ => {}
        }
        at += w;
    }
    (loss, good, total)
}

/// Adam : moments et pas.
#[derive(Debug, Clone)]
pub(crate) struct Adam {
    m: Vec<f32>,
    v: Vec<f32>,
    t: i32,
    lr: f32,
}

impl Adam {
    pub(crate) fn new(n: usize, lr: f32) -> Self {
        Self {
            m: vec![0.0; n],
            v: vec![0.0; n],
            t: 0,
            lr,
        }
    }

    /// `params -= pas(grads)`.
    pub(crate) fn step(&mut self, params: &mut [f32], grads: &[f32]) {
        self.t += 1;
        let (b1, b2) = (0.9f32, 0.999f32);
        let c1 = 1.0 - b1.powi(self.t);
        let c2 = 1.0 - b2.powi(self.t);
        for i in 0..params.len() {
            self.m[i] = b1 * self.m[i] + (1.0 - b1) * grads[i];
            self.v[i] = b2 * self.v[i] + (1.0 - b2) * grads[i] * grads[i];
            params[i] -= self.lr * (self.m[i] / c1) / ((self.v[i] / c2).sqrt() + 1e-8);
        }
    }
}

/// Imitation (ou distillation) : apprend à reproduire `samples` par descente de gradient
/// (lots de 32, Adam, ordre mélangé par `seed`). Le réseau devient `f32`.
///
/// # Errors
/// Cerveau non MLP, ou aucun exemple valable.
pub fn imitate(
    net: &mut Network,
    spec: &BrainSpec,
    samples: &[Sample],
    epochs: u32,
    lr: f32,
    seed: u64,
) -> Result<FitReport, String> {
    check_trainable(spec)?;
    let samples: Vec<&Sample> = samples
        .iter()
        .filter(|s| s.inputs.len() == spec.inputs() && s.targets.len() == spec.actions.len())
        .collect();
    if samples.is_empty() {
        return Err(format!(
            "aucun exemple valable : il faut {} entrées et {} cibles par exemple",
            spec.inputs(),
            spec.actions.len()
        ));
    }
    *net = net.to_f32();
    let mut params = net.params();
    let mut adam = Adam::new(params.len(), lr);
    let mut order: Vec<usize> = (0..samples.len()).collect();
    let mut rng = BrainRng::new(seed);
    let mut report = FitReport::default();
    let mut grads = vec![0.0f32; params.len()];
    let mut dlogits = vec![0.0f32; spec.outputs()];
    for _ in 0..epochs.max(1) {
        for i in (1..order.len()).rev() {
            let j = (rng.next_u64() % (i as u64 + 1)) as usize;
            order.swap(i, j);
        }
        let (mut loss, mut good, mut total) = (0.0f32, 0u32, 0u32);
        for batch in order.chunks(32) {
            grads.iter_mut().for_each(|g| *g = 0.0);
            for &k in batch {
                let s = samples[k];
                let acts = forward_cache(net, &s.inputs);
                dlogits.iter_mut().for_each(|d| *d = 0.0);
                let (l, g, t) =
                    imitation_loss(spec, &acts[acts.len() - 1], &s.targets, &mut dlogits);
                loss += l;
                good += g;
                total += t;
                backward(net, &acts, &dlogits, &mut grads);
            }
            let n = batch.len() as f32;
            grads.iter_mut().for_each(|g| *g /= n);
            adam.step(&mut params, &grads);
            net.set_params(&params);
        }
        report = FitReport {
            loss: loss / samples.len() as f32,
            accuracy: if total == 0 {
                1.0
            } else {
                good as f32 / total as f32
            },
        };
        if !params.iter().all(|p| p.is_finite()) {
            return Err(
                "les exemples contiennent des valeurs démesurées : le cerveau n'apprend rien \
                 (entrées attendues autour de −1 à 1) ; enregistrez-les de nouveau"
                    .to_owned(),
            );
        }
    }
    Ok(report)
}

/// Distillation : fait copier au réseau un comportement coûteux (planificateur GOAP, A*,
/// script lent). `teacher` donne, pour des entrées, ce qu'il faut faire ; il est appelé
/// une fois par exemple, hors jeu. Le cerveau obtenu décide en une passe de réseau.
///
/// # Errors
/// Cerveau GRU, valeurs démesurées, aucun exemple valide.
pub fn distill(
    net: &mut Network,
    spec: &BrainSpec,
    inputs: &[Vec<f32>],
    mut teacher: impl FnMut(&[f32]) -> Vec<ActionTarget>,
    epochs: u32,
    lr: f32,
    seed: u64,
) -> Result<FitReport, String> {
    let samples: Vec<Sample> = inputs
        .iter()
        .map(|i| Sample {
            inputs: i.clone(),
            targets: teacher(i),
        })
        .collect();
    imitate(net, spec, &samples, epochs, lr, seed)
}

/// Part des entrées où le réseau prend les mêmes décisions discrètes que `teacher`
/// (choix, destinations, interrupteurs ; 0 à 1).
#[must_use]
pub fn agreement(
    net: &Network,
    spec: &BrainSpec,
    inputs: &[Vec<f32>],
    mut teacher: impl FnMut(&[f32]) -> Vec<ActionTarget>,
) -> f32 {
    let mut memory = Vec::new();
    let mut scratch = crate::net::Scratch::default();
    let mut out = Vec::new();
    let (mut same, mut total) = (0usize, 0usize);
    for i in inputs {
        net.forward(i, &mut memory, &mut scratch, &mut out);
        let got = targets_of(spec, &out);
        for (g, t) in got.iter().zip(teacher(i)) {
            match (g, t) {
                (ActionTarget::Index(a), ActionTarget::Index(b)) => {
                    total += 1;
                    same += usize::from(*a == b);
                }
                (ActionTarget::Flag(a), ActionTarget::Flag(b)) => {
                    total += 1;
                    same += usize::from(*a == b);
                }
                _ => {}
            }
        }
    }
    if total == 0 {
        0.0
    } else {
        same as f32 / total as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spec::{Precision, Sense};

    #[test]
    fn imitation_learns_a_rule() {
        let spec = BrainSpec {
            version: 1,
            name: "t".into(),
            kind: NetKind::Mlp,
            hidden: vec![16],
            activation: Activation::Tanh,
            precision: Precision::F32,
            rate_hz: 20.0,
            lod: None,
            weights: String::new(),
            weights_sha256: String::new(),
            senses: vec![
                Sense::Var {
                    name: "a".into(),
                    scale: 1.0,
                },
                Sense::Var {
                    name: "b".into(),
                    scale: 1.0,
                },
            ],
            actions: vec![
                Action::Choice {
                    name: "c".into(),
                    options: vec!["x".into(), "y".into()],
                },
                Action::Steer { speed: 1.0 },
            ],
            training: None,
        };
        let mut rng = BrainRng::new(3);
        let samples: Vec<Sample> = (0..400)
            .map(|_| {
                let (a, b) = (rng.signed(), rng.signed());
                Sample {
                    inputs: vec![a, b],
                    targets: vec![
                        ActionTarget::Index(usize::from(a > b)),
                        ActionTarget::Steer([a * 0.8, -b * 0.8]),
                    ],
                }
            })
            .collect();
        let mut net = Network::random(&spec, 1);
        let r = imitate(&mut net, &spec, &samples, 60, 0.01, 5).unwrap();
        assert!(r.accuracy > 0.95, "{r:?}");
        // La cible rejouée donne la bonne décision.
        let out = outputs_for(&spec, &samples[0].targets);
        assert_eq!(targets_of(&spec, &out)[0], samples[0].targets[0]);
    }

    /// Démonstrations écrites à la main : un nombre entier est une valeur, et une entrée
    /// démesurée est refusée au lieu de donner un cerveau vide de sens.
    #[test]
    fn handwritten_demos_teach_or_are_refused() {
        let spec = BrainSpec::from_toml_str(
            "version = 1\nname = \"t\"\nhidden = [4]\n\
             [[senses]]\nkind = \"rays\"\ncount = 2\nrange = 1.0\n\
             [[actions]]\nkind = \"value\"\nname = \"v\"\nmin = 0.0\nmax = 4.0\n",
            "t",
        )
        .unwrap();
        let demos = |input: &str| -> Vec<Sample> {
            let one = format!(r#"{{ "inputs": [{input}, 0.5], "targets": [4] }}"#);
            serde_json::from_str(&format!("[{one}, {one}]")).unwrap()
        };
        let mut net = Network::random(&spec, 1);
        let first = imitate(&mut net, &spec, &demos("0.2"), 1, 0.05, 1).unwrap();
        let last = imitate(&mut net, &spec, &demos("0.2"), 200, 0.05, 1).unwrap();
        assert!(last.loss < first.loss * 0.2, "{first:?} puis {last:?}");
        // Au-delà de ce que tient un `f32`, la lecture du fichier refuse déjà.
        assert!(serde_json::from_str::<Sample>(r#"{ "inputs": [1e39], "targets": [4] }"#).is_err());
        for mad in ["1e30", "3e38", "-3e38"] {
            let mut net = Network::random(&spec, 1);
            if imitate(&mut net, &spec, &demos(mad), 20, 0.05, 1).is_ok() {
                assert!(net.params().iter().all(|p| p.is_finite()), "{mad}");
            }
        }
        let mut endless = demos("0.2");
        endless[0].inputs[0] = f32::INFINITY;
        let e = imitate(&mut net, &spec, &endless, 20, 0.05, 1).unwrap_err();
        assert!(e.contains("démesurées"), "{e}");
    }

    #[test]
    fn gradient_matches_finite_difference() {
        let spec = BrainSpec {
            version: 1,
            name: "t".into(),
            kind: NetKind::Mlp,
            hidden: vec![5],
            activation: Activation::Tanh,
            precision: Precision::F32,
            rate_hz: 20.0,
            lod: None,
            weights: String::new(),
            weights_sha256: String::new(),
            senses: vec![Sense::Rays {
                count: 3,
                range: 1.0,
            }],
            actions: vec![Action::Choice {
                name: "c".into(),
                options: vec!["x".into(), "y".into(), "z".into()],
            }],
            training: None,
        };
        let net = Network::random(&spec, 2);
        let input = [0.3, -0.5, 0.9];
        let target = [ActionTarget::Index(2)];
        let loss_of = |n: &Network| {
            let acts = forward_cache(n, &input);
            let mut d = vec![0.0; 3];
            imitation_loss(&spec, &acts[acts.len() - 1], &target, &mut d).0
        };
        let acts = forward_cache(&net, &input);
        let mut d = vec![0.0; 3];
        imitation_loss(&spec, &acts[2], &target, &mut d);
        let mut grads = vec![0.0; net.param_count()];
        backward(&net, &acts, &d, &mut grads);
        let p = net.params();
        for i in [0, 7, 14, 20, p.len() - 1] {
            let mut q = p.clone();
            q[i] += 1e-3;
            let mut n2 = net.clone();
            n2.set_params(&q);
            let num = (loss_of(&n2) - loss_of(&net)) / 1e-3;
            assert!(
                (num - grads[i]).abs() < 2e-2,
                "param {i}: {num} vs {}",
                grads[i]
            );
        }
    }
}
