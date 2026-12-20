//! Entraînement hors ligne d'un cerveau de mini vie (phase 69) : le cerveau apprend sa
//! routine (quel lieu rejoindre selon ses besoins) par stratégies d'évolution, dans une
//! simulation simplifiée et très rapide du village (marche en ligne droite, mêmes règles
//! de besoins que le jeu : [`living_tick`]).
//!
//! Sens permis : `var` (les `besoin_*`), `clock`, `bias` ; action : `move_to` vers des
//! lieux nommés. Le résultat se range avec [`crate::save_brain`].

use glam::Vec2;
use serde::Serialize;

use crate::component::BrainVars;
use crate::grad::{ActionTarget, Sample, imitate};
use crate::living::{
    DEFAULT_NEEDS, HERE_VAR_PREFIX, Living, LivingPlace, NEED_VAR_PREFIX, living_tick,
};
use crate::math::{BrainRng, floor_fast, sin_turn};
use crate::net::{Network, Scratch};
use crate::spec::{Action, BrainSpec, Sense, Target};

/// Réglages de l'entraînement de routine.
#[derive(Debug, Clone)]
pub struct RoutineOptions {
    /// Générations.
    pub generations: u32,
    /// Paires de candidats (θ ± σε) par génération.
    pub pairs: usize,
    /// Mini vies par épisode.
    pub npcs: usize,
    /// Durée d'un épisode (s de jeu).
    pub episode_s: f32,
    /// Amplitude des essais.
    pub sigma: f32,
    /// Pas d'apprentissage.
    pub learning_rate: f32,
    /// Vitesse de marche (m/s).
    pub speed: f32,
    /// Graine.
    pub seed: u64,
    /// Démarrage par imitation d'une règle simple (« aller combler le besoin le plus
    /// urgent, rester jusqu'à être comblé ») avant les stratégies d'évolution.
    pub warm_start: bool,
}

impl Default for RoutineOptions {
    fn default() -> Self {
        Self {
            generations: 100,
            pairs: 12,
            npcs: 12,
            episode_s: 900.0,
            sigma: 0.1,
            learning_rate: 0.05,
            speed: 1.4,
            seed: 69,
            warm_start: true,
        }
    }
}

/// Une génération.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct RoutinePoint {
    /// Génération.
    pub generation: u32,
    /// Satisfaction moyenne (0 à 1) du cerveau courant.
    pub score: f32,
}

/// Résultat.
#[derive(Debug, Clone)]
pub struct RoutineResult {
    /// Réseau entraîné (`f32`).
    pub net: Network,
    /// Satisfaction du cerveau de départ.
    pub start_score: f32,
    /// Satisfaction finale.
    pub score: f32,
    /// Courbe.
    pub curve: Vec<RoutinePoint>,
}

/// Vérifie que le cerveau se prête à l'entraînement de routine.
///
/// # Errors
/// Sens ou action non pris en charge, lieu inconnu.
pub fn check_routine(
    spec: &BrainSpec,
    places: &[(String, Vec2, LivingPlace)],
) -> Result<(), String> {
    for s in &spec.senses {
        if !matches!(s, Sense::Var { .. } | Sense::Clock { .. } | Sense::Bias) {
            return Err(format!(
                "sens « {} » non pris en charge par l'entraînement de routine (var, clock, bias)",
                s.kind()
            ));
        }
    }
    let [Action::MoveTo { targets }] = spec.actions.as_slice() else {
        return Err("l'entraînement de routine attend une seule action move_to".into());
    };
    for t in targets {
        let Target::Named(n) = t else {
            return Err("move_to : lieux nommés seulement".into());
        };
        if !places.iter().any(|p| p.0 == *n) {
            let known: Vec<&str> = places.iter().map(|p| p.0.as_str()).collect();
            return Err(format!(
                "lieu « {n} » introuvable ; lieux connus : {}",
                known.join(", ")
            ));
        }
    }
    Ok(())
}

fn inputs(spec: &BrainSpec, vars: &BrainVars, time_s: f32, out: &mut Vec<f32>) {
    out.clear();
    for s in &spec.senses {
        match s {
            Sense::Var { name, scale } => {
                out.push(vars.values.get(name).copied().unwrap_or(0.0) / scale);
            }
            Sense::Clock { period_s } => {
                let phase = time_s / period_s;
                let phase = phase - floor_fast(phase);
                out.extend([sin_turn(phase), sin_turn(phase + 0.25)]);
            }
            _ => out.push(1.0),
        }
    }
}

/// Satisfaction moyenne d'un réseau sur un épisode (graine → besoins et positions).
#[must_use]
pub fn routine_score(
    spec: &BrainSpec,
    net: &Network,
    places: &[(String, Vec2, LivingPlace)],
    opts: &RoutineOptions,
    seed: u64,
) -> f32 {
    let targets: Vec<Vec2> = match spec.actions.first() {
        Some(Action::MoveTo { targets }) => targets
            .iter()
            .filter_map(|t| match t {
                Target::Named(n) => places.iter().find(|p| p.0 == *n).map(|p| p.1),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    };
    let mut rng = BrainRng::new(seed);
    let mut npcs: Vec<(Vec2, Living, BrainVars, Option<Vec2>)> = (0..opts.npcs)
        .map(|_| {
            let mut l = Living::default();
            for v in l.needs.values_mut() {
                *v = 50.0 + rng.signed() * 40.0;
            }
            // Rythmes variés, comme `living.spawn` en jeu.
            for (i, need) in crate::living::DEFAULT_NEEDS.iter().enumerate() {
                l.loss_per_min.insert(
                    (*need).to_owned(),
                    crate::living::DEFAULT_LOSS[i] * (1.0 + rng.signed() * 0.35),
                );
            }
            let pos = Vec2::new(rng.signed() * 40.0, rng.signed() * 25.0);
            (pos, l, BrainVars::default(), None)
        })
        .collect();
    let dt = 0.5;
    let decide_every = (1.0 / (spec.rate_hz.max(0.1) * dt)).round().max(1.0) as u32;
    let steps = (opts.episode_s / dt) as u32;
    let (mut scratch, mut buf, mut out, mut memory) =
        (Scratch::default(), Vec::new(), Vec::new(), Vec::new());
    let mut total = 0.0;
    for step in 0..steps {
        let time_s = step as f32 * dt;
        for (pos, living, vars, goal) in &mut npcs {
            living_tick(living, vars, *pos, places, dt);
            if step % decide_every == 0 && !targets.is_empty() {
                inputs(spec, vars, time_s, &mut buf);
                net.forward(&buf, &mut memory, &mut scratch, &mut out);
                let best = out
                    .iter()
                    .enumerate()
                    .fold(0, |b, (i, v)| if *v > out[b] { i } else { b });
                *goal = targets.get(best).copied();
            }
            if let Some(g) = goal {
                let d = *g - *pos;
                let len = d.length();
                if len > 1.0 {
                    *pos += d / len * (opts.speed * dt).min(len);
                }
            }
            total += living.satisfaction();
        }
    }
    total / (steps as f32 * opts.npcs.max(1) as f32)
}

/// Exemples de la règle de départ : besoins et lieu tirés au hasard → lieu à rejoindre
/// (rester sur place tant que le besoin du lieu n'est pas comblé, sinon le plus urgent).
#[must_use]
pub fn rule_samples(
    spec: &BrainSpec,
    places: &[(String, Vec2, LivingPlace)],
    count: usize,
    seed: u64,
) -> Vec<Sample> {
    let Some(Action::MoveTo { targets }) = spec.actions.first() else {
        return Vec::new();
    };
    let target_names: Vec<String> = targets.iter().map(Target::label).collect();
    let mut rng = BrainRng::new(seed);
    (0..count)
        .map(|_| {
            let urgency: Vec<f32> = DEFAULT_NEEDS
                .iter()
                .map(|_| (rng.signed() + 1.0) * 0.5)
                .collect();
            let here = (rng.next_u64() % (places.len() as u64 + 1)) as usize;
            let mut inputs = Vec::new();
            for s in &spec.senses {
                match s {
                    Sense::Var { name, scale } => {
                        let v = if let Some(need) = name.strip_prefix(NEED_VAR_PREFIX) {
                            DEFAULT_NEEDS
                                .iter()
                                .position(|n| *n == need)
                                .map_or(0.0, |i| urgency[i] * 100.0)
                        } else if let Some(place) = name.strip_prefix(HERE_VAR_PREFIX) {
                            f32::from(places.get(here).is_some_and(|p| p.0 == place))
                        } else {
                            0.0
                        };
                        inputs.push(v / scale);
                    }
                    Sense::Clock { .. } => inputs.extend([rng.signed(), rng.signed()]),
                    _ => inputs.push(1.0),
                }
            }
            let place_for = |need: &str| {
                places
                    .iter()
                    .find(|p| p.2.satisfies.iter().any(|s| s == need))
                    .and_then(|p| target_names.iter().position(|t| *t == p.0))
            };
            let staying = places.get(here).and_then(|p| {
                let need = p.2.satisfies.first()?;
                let i = DEFAULT_NEEDS.iter().position(|n| n == need)?;
                (urgency[i] > 0.05).then(|| target_names.iter().position(|t| *t == p.0))?
            });
            let most = (0..urgency.len())
                .max_by(|a, b| urgency[*a].total_cmp(&urgency[*b]))
                .and_then(|i| place_for(DEFAULT_NEEDS[i]))
                .unwrap_or(0);
            Sample {
                inputs,
                targets: vec![ActionTarget::Index(staying.unwrap_or(most))],
            }
        })
        .collect()
}

/// Entraîne `net` (repris tel quel : point de départ) pour la routine de `spec`.
///
/// # Errors
/// Voir [`check_routine`].
pub fn train_routine(
    spec: &BrainSpec,
    net: &Network,
    places: &[(String, Vec2, LivingPlace)],
    opts: &RoutineOptions,
    mut on_generation: impl FnMut(RoutinePoint),
) -> Result<RoutineResult, String> {
    check_routine(spec, places)?;
    let mut work = net.to_f32();
    if opts.warm_start {
        let samples = rule_samples(spec, places, 4000, opts.seed ^ 0xD0);
        imitate(&mut work, spec, &samples, 40, 0.01, opts.seed)?;
    }
    let mut theta = work.params();
    let eval_seeds = [opts.seed ^ 0xE1, opts.seed ^ 0xE2];
    let score_of = |w: &Network| {
        eval_seeds
            .iter()
            .map(|s| routine_score(spec, w, places, opts, *s))
            .sum::<f32>()
            / eval_seeds.len() as f32
    };
    let start_score = score_of(&work);
    let mut rng = BrainRng::new(opts.seed);
    let mut curve = Vec::new();
    let mut candidate = work.clone();
    let (mut best_score, mut best_theta) = (start_score, theta.clone());
    for generation in 0..opts.generations {
        let seed = opts.seed.wrapping_add(u64::from(generation) * 7919);
        let mut step = vec![0.0f32; theta.len()];
        for _ in 0..opts.pairs {
            let noise: Vec<f32> = (0..theta.len()).map(|_| rng.signed() * 1.732).collect();
            let mut f = [0.0f32; 2];
            for (k, sign) in [1.0f32, -1.0].iter().enumerate() {
                let p: Vec<f32> = theta
                    .iter()
                    .zip(&noise)
                    .map(|(t, e)| t + sign * opts.sigma * e)
                    .collect();
                candidate.set_params(&p);
                f[k] = routine_score(spec, &candidate, places, opts, seed);
            }
            let g = (f[0] - f[1]) / (2.0 * opts.sigma);
            for (s, e) in step.iter_mut().zip(&noise) {
                *s += g * e;
            }
        }
        // Pas normalisé : ≈ `learning_rate` par composante, quelle que soit l'échelle des
        // écarts de satisfaction.
        let rms = (step.iter().map(|x| x * x).sum::<f32>() / step.len().max(1) as f32).sqrt();
        if rms > 1e-9 {
            for (t, s) in theta.iter_mut().zip(&step) {
                *t += opts.learning_rate * s / rms;
            }
        }
        work.set_params(&theta);
        let score = score_of(&work);
        if score > best_score {
            best_score = score;
            best_theta.clone_from(&theta);
        }
        let point = RoutinePoint { generation, score };
        on_generation(point);
        curve.push(point);
    }
    work.set_params(&best_theta);
    Ok(RoutineResult {
        net: work,
        start_score,
        score: best_score,
        curve,
    })
}
