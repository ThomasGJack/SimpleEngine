//! Entraînement des cerveaux : stratégies d'évolution (ES), PPO léger, imitation, et
//! évaluation sur des cartes jamais vues. Tourne en arrière-plan ([`TrainJob`]) sans
//! bloquer le moteur ; reproductible par graine sur une même machine.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Instant;

use bevy_ecs::resource::Resource;
use serde::{Deserialize, Serialize};

use crate::arena::{Arena, EVAL_SEED_OFFSET, Episode};
use crate::grad::{Adam, Sample, backward, check_trainable, forward_cache, imitate, softmax};
use crate::math::{BrainRng, sigmoid};
use crate::net::Network;
use crate::spec::{Action, Algorithm, BrainSpec};
use crate::system::Decision;

/// Version des fichiers de démonstrations `.sedemo`.
pub const DEMO_VERSION: u32 = 1;

/// Démonstrations enregistrées (`.sedemo`, JSON) : ce que le PNJ percevait et ce qu'il
/// fallait faire.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DemoFile {
    /// Version du format.
    pub version: u32,
    /// Cerveau pour lequel les entrées ont été enregistrées.
    pub brain: String,
    /// Exemples.
    pub samples: Vec<Sample>,
}

/// État d'un entraînement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum TrainState {
    /// En cours.
    #[default]
    Running,
    /// Terminé (budget atteint).
    Done,
    /// Arrêté à la demande (le meilleur cerveau trouvé est gardé).
    Stopped,
    /// Échec (voir `message`).
    Failed,
}

/// Un point de la courbe d'apprentissage.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct CurvePoint {
    /// Génération.
    pub generation: u32,
    /// Récompense moyenne des candidats (ou perte, en imitation).
    pub mean_reward: f32,
    /// Récompense du cerveau courant sur les cartes d'entraînement.
    pub eval_reward: f32,
    /// Taux de réussite sur les cartes d'entraînement (0 à 1).
    pub success_rate: f32,
    /// Secondes écoulées.
    pub elapsed_s: f32,
}

/// Avancement visible par MCP et l'éditeur.
#[derive(Debug, Clone, PartialEq, Serialize, Default)]
pub struct TrainProgress {
    /// État.
    pub state: TrainState,
    /// Méthode.
    pub algorithm: String,
    /// Génération en cours.
    pub generation: u32,
    /// Générations prévues.
    pub generations: u32,
    /// Courbe.
    pub curve: Vec<CurvePoint>,
    /// Meilleur taux de réussite atteint.
    pub best_success: f32,
    /// Secondes de calcul.
    pub elapsed_s: f32,
    /// Secondes de jeu simulées.
    pub simulated_s: f32,
    /// Accélération (jeu simulé / temps réel).
    pub speedup: f32,
    /// Message (erreur, fin).
    pub message: String,
}

/// Évaluation d'un cerveau.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Default)]
pub struct EvalReport {
    /// Épisodes joués (une carte chacun).
    pub episodes: u32,
    /// Part des épisodes réussis (0 à 1).
    pub success_rate: f32,
    /// Récompense moyenne.
    pub mean_reward: f32,
    /// Durée moyenne d'un épisode (ticks).
    pub mean_ticks: f32,
    /// Ticks bloqués en moyenne.
    pub mean_blocked: f32,
}

fn threads_for(spec: &BrainSpec) -> usize {
    let wanted = spec.training.as_ref().map_or(0, |t| t.threads);
    if wanted > 0 {
        wanted
    } else {
        std::thread::available_parallelism().map_or(1, std::num::NonZero::get)
    }
}

/// Un monde où un cerveau joue des épisodes : [`Arena`] (cartes générées) ou un terrain
/// écrit pour un jeu (rue avec voitures, marché…). Une instance par carte et par fil.
pub trait Environment: Send {
    /// Joue un épisode avec `net` ; même graine → même épisode.
    ///
    /// # Errors
    /// Erreur du terrain ou de la récompense.
    fn run(&mut self, net: &Network, episode_seed: u64) -> Result<Episode, String>;
}

impl Environment for Arena {
    fn run(&mut self, net: &Network, episode_seed: u64) -> Result<Episode, String> {
        self.run_episode(net, episode_seed, false, None)
    }
}

/// Fabrique de terrains : graine de carte → terrain.
pub type MakeEnv<'a, E> = dyn Fn(u64) -> Result<E, String> + Sync + 'a;

/// Terrains d'un fil, créés au premier besoin et réutilisés.
struct Pool<E> {
    envs: BTreeMap<u64, E>,
}

impl<E> Default for Pool<E> {
    fn default() -> Self {
        Self {
            envs: BTreeMap::new(),
        }
    }
}

impl<E> Pool<E> {
    fn env(&mut self, make: &MakeEnv<'_, E>, map: u64) -> Result<&mut E, String> {
        match self.envs.entry(map) {
            std::collections::btree_map::Entry::Occupied(e) => Ok(e.into_mut()),
            std::collections::btree_map::Entry::Vacant(v) => Ok(v.insert(make(map)?)),
        }
    }
}

/// Exécute `tasks` sur `pools.len()` fils (chaque fil garde ses terrains) ; résultats dans
/// l'ordre des tâches.
fn parallel<E: Send, T: Sync, R: Send>(
    pools: &mut [Pool<E>],
    tasks: &[T],
    run: impl Fn(&mut Pool<E>, &T) -> R + Sync,
) -> Result<Vec<R>, String> {
    let n = pools.len().max(1);
    let mut out: Vec<Option<R>> = (0..tasks.len()).map(|_| None).collect();
    std::thread::scope(|s| {
        let run = &run;
        let handles: Vec<_> = pools
            .iter_mut()
            .enumerate()
            .map(|(w, pool)| {
                s.spawn(move || {
                    tasks
                        .iter()
                        .enumerate()
                        .filter(|(i, _)| i % n == w)
                        .map(|(i, t)| (i, run(pool, t)))
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        for h in handles {
            for (i, r) in h.join().unwrap_or_default() {
                out[i] = Some(r);
            }
        }
    });
    out.into_iter()
        .map(|r| r.ok_or_else(|| "un fil d'entraînement a planté".to_owned()))
        .collect()
}

/// Joue `net` sur `maps` cartes (graines `first_map..`), un épisode chacune.
///
/// # Errors
/// Terrain impossible à créer, erreur de récompense.
pub fn evaluate(
    spec: &BrainSpec,
    root: &Path,
    net: &Network,
    first_map: u64,
    maps: u32,
) -> Result<EvalReport, String> {
    let make = |map| Arena::new(spec, root, map);
    evaluate_custom(spec, net, &make, first_map, maps)
}

/// Comme [`evaluate`], sur un terrain écrit pour le jeu.
///
/// # Errors
/// Terrain impossible à créer, erreur d'épisode.
pub fn evaluate_custom<E: Environment>(
    spec: &BrainSpec,
    net: &Network,
    make: &MakeEnv<'_, E>,
    first_map: u64,
    maps: u32,
) -> Result<EvalReport, String> {
    let mut pools: Vec<Pool<E>> = (0..threads_for(spec)).map(|_| Pool::default()).collect();
    eval_with(&mut pools, make, net, first_map, maps)
}

fn eval_with<E: Environment>(
    pools: &mut [Pool<E>],
    make: &MakeEnv<'_, E>,
    net: &Network,
    first_map: u64,
    maps: u32,
) -> Result<EvalReport, String> {
    let tasks: Vec<u64> = (0..u64::from(maps)).map(|i| first_map + i).collect();
    let results: Vec<Result<Episode, String>> = parallel(pools, &tasks, |pool, map| {
        pool.env(make, *map)?.run(net, *map)
    })?
    .into_iter()
    .collect();
    let mut r = EvalReport::default();
    for e in results {
        let e = e?;
        r.episodes += 1;
        r.success_rate += f32::from(u8::from(e.success));
        r.mean_reward += e.reward;
        r.mean_ticks += e.ticks as f32;
        r.mean_blocked += e.blocked as f32;
    }
    let n = r.episodes.max(1) as f32;
    r.success_rate /= n;
    r.mean_reward /= n;
    r.mean_ticks /= n;
    r.mean_blocked /= n;
    Ok(r)
}

/// Évalue sur des cartes jamais vues à l'entraînement.
///
/// # Errors
/// Voir [`evaluate`].
pub fn evaluate_unseen(
    spec: &BrainSpec,
    root: &Path,
    net: &Network,
    maps: u32,
) -> Result<EvalReport, String> {
    evaluate(spec, root, net, EVAL_SEED_OFFSET, maps)
}

struct Ctx<'a> {
    spec: &'a BrainSpec,
    root: &'a Path,
    progress: &'a Mutex<TrainProgress>,
    stop: &'a AtomicBool,
    start: Instant,
}

impl Ctx<'_> {
    fn update(&self, f: impl FnOnce(&mut TrainProgress)) {
        if let Ok(mut p) = self.progress.lock() {
            f(&mut p);
            p.elapsed_s = self.start.elapsed().as_secs_f32();
            p.speedup = if p.elapsed_s > 0.0 {
                p.simulated_s / p.elapsed_s
            } else {
                0.0
            };
        }
    }

    fn out_of_time(&self) -> bool {
        let max = self.spec.training.as_ref().map_or(30.0, |t| t.max_minutes);
        self.stop.load(Ordering::Relaxed) || self.start.elapsed().as_secs_f32() > max * 60.0
    }
}

fn noise(seed: u64, generation: u32, index: usize, n: usize) -> Vec<f32> {
    let mut rng = BrainRng::new(
        seed ^ (u64::from(generation) << 20) ^ (index as u64).wrapping_mul(0x2545_F491_4F6C_DD1D),
    );
    // Uniforme de variance 1.
    (0..n).map(|_| rng.signed() * 1.732_050_8).collect()
}

fn train_es<E: Environment>(
    ctx: &Ctx<'_>,
    net: &Network,
    make: &MakeEnv<'_, E>,
) -> Result<Network, String> {
    let t = ctx.spec.training.clone().unwrap_or_default();
    let mut pools: Vec<Pool<E>> = (0..threads_for(ctx.spec))
        .map(|_| Pool::default())
        .collect();
    let mut net = net.to_f32();
    let mut theta = net.params();
    let n = theta.len();
    let half = (t.population.max(2) / 2) as usize;
    let mut adam = Adam::new(n, t.learning_rate);
    let mut best = (net.clone(), f32::MIN, f32::MIN);
    let maps_per = u64::from(t.episodes.clamp(1, t.maps.max(1)));
    let dt = 1.0 / 20.0;
    for generation in 0..t.generations {
        if ctx.out_of_time() {
            break;
        }
        // Candidats θ ± σε, chacun sur les mêmes cartes et départs que son jumeau.
        let tasks: Vec<(usize, f32)> = (0..half).flat_map(|i| [(i, 1.0), (i, -1.0)]).collect();
        let theta_ref = &theta;
        let results: Vec<Result<(f32, u32), String>> =
            parallel(&mut pools, &tasks, |pool, &(i, sign)| {
                let eps = noise(t.seed, generation, i, n);
                let p: Vec<f32> = theta_ref
                    .iter()
                    .zip(&eps)
                    .map(|(a, e)| a + sign * t.sigma * e)
                    .collect();
                let mut cand = net.clone();
                cand.set_params(&p);
                let mut total = 0.0;
                let mut ticks = 0;
                for k in 0..maps_per {
                    let map =
                        (u64::from(generation) * 7 + i as u64 * 3 + k) % u64::from(t.maps.max(1));
                    let ep = pool.env(make, map)?.run(&cand, u64::from(generation) + k)?;
                    total += ep.reward;
                    ticks += ep.ticks;
                }
                Ok((total / maps_per as f32, ticks))
            })?
            .into_iter()
            .collect();
        let mut fitness = Vec::with_capacity(results.len());
        let mut ticks = 0u64;
        for r in results {
            let (f, tk) = r?;
            fitness.push(f);
            ticks += u64::from(tk);
        }
        // Rangs → utilités centrées (insensible à l'échelle des récompenses).
        let mut order: Vec<usize> = (0..fitness.len()).collect();
        order.sort_by(|a, b| fitness[*a].total_cmp(&fitness[*b]));
        let mut util = vec![0.0f32; fitness.len()];
        let denom = (fitness.len().max(2) - 1) as f32;
        for (rank, &k) in order.iter().enumerate() {
            util[k] = rank as f32 / denom - 0.5;
        }
        let mut grad = vec![0.0f32; n];
        for i in 0..half {
            let w = util[2 * i] - util[2 * i + 1];
            if w == 0.0 {
                continue;
            }
            let eps = noise(t.seed, generation, i, n);
            for j in 0..n {
                grad[j] -= w * eps[j];
            }
        }
        let scale = 1.0 / (2.0 * half as f32 * t.sigma);
        for j in 0..n {
            grad[j] = grad[j] * scale + 0.005 * theta[j];
        }
        adam.step(&mut theta, &grad);
        net.set_params(&theta);
        let mean = fitness.iter().sum::<f32>() / fitness.len() as f32;
        let last = generation + 1 == t.generations;
        let mut point = None;
        if generation % 5 == 4 || last {
            let r = eval_with(&mut pools, make, &net, 0, t.maps.max(1))?;
            ticks += (r.mean_ticks * r.episodes as f32) as u64;
            if (r.success_rate, r.mean_reward) > (best.1, best.2) {
                best = (net.clone(), r.success_rate, r.mean_reward);
            }
            point = Some(CurvePoint {
                generation: generation + 1,
                mean_reward: mean,
                eval_reward: r.mean_reward,
                success_rate: r.success_rate,
                elapsed_s: ctx.start.elapsed().as_secs_f32(),
            });
        }
        ctx.update(|p| {
            p.generation = generation + 1;
            p.simulated_s += ticks as f32 * dt;
            if let Some(pt) = point {
                p.best_success = p.best_success.max(pt.success_rate);
                p.curve.push(pt);
            }
        });
    }
    if best.1 == f32::MIN {
        return Ok(net);
    }
    Ok(best.0)
}

/// Groupes discrets d'un cerveau (PPO) : `(début, taille)` ; taille 1 = interrupteur.
fn discrete_groups(spec: &BrainSpec) -> Result<Vec<(usize, usize)>, String> {
    let mut at = 0;
    let mut out = Vec::new();
    for a in &spec.actions {
        match a {
            Action::MoveTo { .. } | Action::Choice { .. } | Action::Flag { .. } => {
                out.push((at, a.width()))
            }
            _ => {
                return Err(format!(
                    "PPO léger : action « {} » continue non prise en charge (seulement move_to, choice, flag) ; utilisez algorithm = \"es\"",
                    a.output_name()
                ));
            }
        }
        at += a.width();
    }
    Ok(out)
}

/// Log-probabilité et gradient (par rapport aux sorties) des choix `picks`.
fn logp_and_grad(
    groups: &[(usize, usize)],
    logits: &[f32],
    picks: &[usize],
    grad: &mut [f32],
) -> f32 {
    let mut lp = 0.0;
    for ((at, w), &k) in groups.iter().zip(picks) {
        let o = &logits[*at..at + w];
        if *w == 1 {
            let p = sigmoid(o[0]);
            let y = if k == 1 { 1.0 } else { 0.0 };
            lp += if k == 1 {
                p.max(1e-7).ln()
            } else {
                (1.0 - p).max(1e-7).ln()
            };
            grad[*at] = y - p;
        } else {
            let p = softmax(o);
            lp += p[k].max(1e-7).ln();
            for j in 0..*w {
                grad[at + j] = if j == k { 1.0 } else { 0.0 } - p[j];
            }
        }
    }
    lp
}

/// Décisions d'un épisode, récompense totale, ticks.
type Rollout = (Vec<Step>, f32, u32);

#[derive(Clone)]
struct Step {
    inputs: Vec<f32>,
    picks: Vec<usize>,
    logp: f32,
    ret: f32,
}

fn train_ppo(ctx: &Ctx<'_>, net: &Network) -> Result<Network, String> {
    check_trainable(ctx.spec)?;
    let groups = discrete_groups(ctx.spec)?;
    let t = ctx.spec.training.clone().unwrap_or_default();
    let make = |map| Arena::new(ctx.spec, ctx.root, map);
    let make: &MakeEnv<'_, Arena> = &make;
    let mut pools: Vec<Pool<Arena>> = (0..threads_for(ctx.spec))
        .map(|_| Pool::default())
        .collect();
    let mut net = net.to_f32();
    let mut params = net.params();
    let mut adam = Adam::new(params.len(), t.learning_rate.min(0.01));
    let mut best = (net.clone(), f32::MIN, f32::MIN);
    let episodes = t.population.max(4) as usize;
    for generation in 0..t.generations {
        if ctx.out_of_time() {
            break;
        }
        let tasks: Vec<usize> = (0..episodes).collect();
        let net_ref = &net;
        let groups_ref = &groups;
        let collected: Vec<Result<Rollout, String>> = parallel(&mut pools, &tasks, |pool, &i| {
            let map = (u64::from(generation) * 5 + i as u64) % u64::from(t.maps.max(1));
            let mut rng = BrainRng::new(t.seed ^ (u64::from(generation) << 24) ^ i as u64);
            let mut steps: Vec<Step> = Vec::new();
            let mut hook = |d: &mut Decision| {
                let mut picks = Vec::with_capacity(groups_ref.len());
                for (at, w) in groups_ref {
                    let o = &d.outputs[*at..at + w];
                    let u = rng.signed() * 0.5 + 0.5;
                    let k = if *w == 1 {
                        usize::from(u < sigmoid(o[0]))
                    } else {
                        let p = softmax(o);
                        let mut acc = 0.0;
                        p.iter()
                            .position(|q| {
                                acc += q;
                                u < acc
                            })
                            .unwrap_or(w - 1)
                    };
                    picks.push(k);
                }
                let mut g = vec![0.0; d.outputs.len()];
                let logp = logp_and_grad(groups_ref, &d.outputs, &picks, &mut g);
                // Le moteur applique le choix tiré au sort.
                for ((at, w), &k) in groups_ref.iter().zip(&picks) {
                    for j in 0..*w {
                        d.outputs[at + j] = if *w == 1 {
                            if k == 1 { 4.0 } else { -4.0 }
                        } else if j == k {
                            4.0
                        } else {
                            -4.0
                        };
                    }
                }
                steps.push(Step {
                    inputs: d.inputs.clone(),
                    picks,
                    logp,
                    ret: 0.0,
                });
            };
            let ep = pool.env(make, map)?.run_episode(
                net_ref,
                u64::from(generation) + i as u64,
                false,
                Some(&mut hook),
            )?;
            let mut g = 0.0;
            for (s, r) in steps.iter_mut().zip(&ep.decision_rewards).rev() {
                g = r + 0.97 * g;
                s.ret = g;
            }
            Ok((steps, ep.reward, ep.ticks))
        })?
        .into_iter()
        .collect();
        let mut batch: Vec<Step> = Vec::new();
        let (mut mean, mut ticks) = (0.0, 0u64);
        for c in collected {
            let (s, r, tk) = c?;
            batch.extend(s);
            mean += r;
            ticks += u64::from(tk);
        }
        mean /= episodes as f32;
        let m = batch.iter().map(|s| s.ret).sum::<f32>() / batch.len().max(1) as f32;
        let sd = (batch.iter().map(|s| (s.ret - m) * (s.ret - m)).sum::<f32>()
            / batch.len().max(1) as f32)
            .sqrt()
            .max(1e-6);
        let mut grads = vec![0.0f32; params.len()];
        let mut dl = vec![0.0f32; ctx.spec.outputs()];
        for _epoch in 0..4 {
            for chunk in batch.chunks(64) {
                grads.iter_mut().for_each(|g| *g = 0.0);
                for s in chunk {
                    let adv = (s.ret - m) / sd;
                    let acts = forward_cache(&net, &s.inputs);
                    dl.iter_mut().for_each(|d| *d = 0.0);
                    let lp = logp_and_grad(&groups, &acts[acts.len() - 1], &s.picks, &mut dl);
                    let ratio = (lp - s.logp).exp();
                    let clipped = (adv > 0.0 && ratio > 1.2) || (adv < 0.0 && ratio < 0.8);
                    if clipped {
                        continue;
                    }
                    // Montée de ratio × avantage : gradient de la perte = −avantage × ratio × ∇logp.
                    dl.iter_mut().for_each(|d| *d *= -adv * ratio);
                    backward(&net, &acts, &dl, &mut grads);
                }
                let k = chunk.len() as f32;
                grads.iter_mut().for_each(|g| *g /= k);
                adam.step(&mut params, &grads);
                net.set_params(&params);
            }
        }
        let last = generation + 1 == t.generations;
        let mut point = None;
        if generation % 5 == 4 || last {
            let r = eval_with(&mut pools, make, &net, 0, t.maps.max(1))?;
            if (r.success_rate, r.mean_reward) > (best.1, best.2) {
                best = (net.clone(), r.success_rate, r.mean_reward);
            }
            point = Some(CurvePoint {
                generation: generation + 1,
                mean_reward: mean,
                eval_reward: r.mean_reward,
                success_rate: r.success_rate,
                elapsed_s: ctx.start.elapsed().as_secs_f32(),
            });
        }
        ctx.update(|p| {
            p.generation = generation + 1;
            p.simulated_s += ticks as f32 / 20.0;
            if let Some(pt) = point {
                p.best_success = p.best_success.max(pt.success_rate);
                p.curve.push(pt);
            }
        });
    }
    if best.1 == f32::MIN {
        return Ok(net);
    }
    Ok(best.0)
}

/// Lit les démonstrations `.sedemo` listées.
///
/// # Errors
/// Fichier illisible ou d'une autre version.
pub fn load_demos(root: &Path, paths: &[String]) -> Result<Vec<Sample>, String> {
    let mut out = Vec::new();
    for p in paths {
        let text = std::fs::read_to_string(root.join(p))
            .map_err(|e| format!("démonstration « {p} » illisible : {e}"))?;
        let demo: DemoFile = serde_json::from_str(&text)
            .map_err(|e| format!("démonstration « {p} » invalide : {e}"))?;
        if demo.version != DEMO_VERSION {
            return Err(format!(
                "démonstration « {p} » : version {} (attendue {DEMO_VERSION})",
                demo.version
            ));
        }
        out.extend(demo.samples);
    }
    Ok(out)
}

fn train_imitation(ctx: &Ctx<'_>, net: &Network) -> Result<Network, String> {
    let t = ctx.spec.training.clone().unwrap_or_default();
    if t.demos.is_empty() {
        return Err("imitation : aucune démonstration ([training] demos) ; enregistrez-en avec brain_record_demo".to_owned());
    }
    let samples = load_demos(ctx.root, &t.demos)?;
    let mut net = net.clone();
    let passes = t.generations.max(1);
    for g in 0..passes {
        if ctx.out_of_time() {
            break;
        }
        let r = imitate(
            &mut net,
            ctx.spec,
            &samples,
            1,
            t.learning_rate.min(0.01),
            t.seed ^ u64::from(g),
        )?;
        ctx.update(|p| {
            p.generation = g + 1;
            p.best_success = p.best_success.max(r.accuracy);
            p.curve.push(CurvePoint {
                generation: g + 1,
                mean_reward: -r.loss,
                eval_reward: -r.loss,
                success_rate: r.accuracy,
                elapsed_s: ctx.start.elapsed().as_secs_f32(),
            });
        });
    }
    Ok(net)
}

/// Entraîne `net` selon la section `[training]` de `spec`, en mettant `progress` à jour.
/// Renvoie le meilleur cerveau trouvé (en `f32` ; il sera quantifié à l'export).
///
/// # Errors
/// Section `[training]` absente, terrain impossible, récompense invalide…
pub fn train(
    spec: &BrainSpec,
    root: &Path,
    net: &Network,
    progress: &Mutex<TrainProgress>,
    stop: &AtomicBool,
) -> Result<Network, String> {
    let t = spec
        .training
        .clone()
        .ok_or_else(|| format!("cerveau « {} » sans section [training]", spec.name))?;
    let ctx = Ctx {
        spec,
        root,
        progress,
        stop,
        start: Instant::now(),
    };
    ctx.update(|p| {
        p.algorithm = format!("{:?}", t.algorithm).to_lowercase();
        p.generations = t.generations;
        p.state = TrainState::Running;
    });
    match t.algorithm {
        Algorithm::Es => {
            let make = |map| Arena::new(spec, root, map);
            train_es(&ctx, net, &make)
        }
        Algorithm::Ppo => train_ppo(&ctx, net),
        Algorithm::Imitation => train_imitation(&ctx, net),
    }
}

/// Entraîne `net` par stratégies d'évolution sur un terrain écrit pour le jeu (les
/// réglages viennent de `[training]` : générations, population, sigma, pas, cartes,
/// fils, durée maximale). Renvoie le meilleur cerveau trouvé (en `f32`).
///
/// # Errors
/// Section `[training]` absente, terrain impossible, erreur d'épisode.
pub fn train_custom<E: Environment>(
    spec: &BrainSpec,
    net: &Network,
    make: &MakeEnv<'_, E>,
    progress: &Mutex<TrainProgress>,
    stop: &AtomicBool,
) -> Result<Network, String> {
    let t = spec
        .training
        .clone()
        .ok_or_else(|| format!("cerveau « {} » sans section [training]", spec.name))?;
    let ctx = Ctx {
        spec,
        root: Path::new("."),
        progress,
        stop,
        start: Instant::now(),
    };
    ctx.update(|p| {
        p.algorithm = "es".to_owned();
        p.generations = t.generations;
        p.state = TrainState::Running;
    });
    let r = train_es(&ctx, net, make);
    ctx.update(|p| {
        p.state = if r.is_ok() {
            TrainState::Done
        } else {
            TrainState::Failed
        }
    });
    r
}

/// Un entraînement en arrière-plan.
pub struct TrainJob {
    /// Cerveau entraîné (chemin).
    pub path: String,
    progress: Arc<Mutex<TrainProgress>>,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<Result<Network, String>>>,
    result: Option<Result<Network, String>>,
}

impl TrainJob {
    /// Lance l'entraînement de `net` (cerveau `path`) sur un fil à part.
    #[must_use]
    pub fn start(path: &str, spec: BrainSpec, root: PathBuf, net: Network) -> Self {
        let progress = Arc::new(Mutex::new(TrainProgress::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let (p, s) = (progress.clone(), stop.clone());
        let handle = std::thread::spawn(move || {
            let r = train(&spec, &root, &net, &p, &s);
            if let Ok(mut pr) = p.lock() {
                match &r {
                    Ok(_) if s.load(Ordering::Relaxed) => pr.state = TrainState::Stopped,
                    Ok(_) => pr.state = TrainState::Done,
                    Err(e) => {
                        pr.state = TrainState::Failed;
                        pr.message.clone_from(e);
                    }
                }
            }
            r
        });
        Self {
            path: path.to_owned(),
            progress,
            stop,
            handle: Some(handle),
            result: None,
        }
    }

    /// Demande l'arrêt (le meilleur cerveau trouvé jusque-là est gardé).
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    /// Avancement.
    #[must_use]
    pub fn progress(&self) -> TrainProgress {
        self.progress.lock().map(|p| p.clone()).unwrap_or_default()
    }

    /// Fini (terminé, arrêté ou en échec) ?
    #[must_use]
    pub fn is_finished(&self) -> bool {
        self.result.is_some() || self.handle.as_ref().is_none_or(JoinHandle::is_finished)
    }

    /// Attend la fin et renvoie le cerveau entraîné (gardé pour les appels suivants).
    ///
    /// # Errors
    /// Erreur d'entraînement.
    pub fn result(&mut self) -> Result<Network, String> {
        if let Some(h) = self.handle.take() {
            self.result = Some(
                h.join()
                    .unwrap_or_else(|_| Err("le fil d'entraînement a planté".to_owned())),
            );
        }
        self.result
            .clone()
            .unwrap_or_else(|| Err("aucun résultat".to_owned()))
    }
}

/// Ressource : entraînements en cours ou finis, par chemin de cerveau.
#[derive(Resource, Default)]
pub struct BrainTrainer {
    /// Entraînements.
    pub jobs: BTreeMap<String, TrainJob>,
}
