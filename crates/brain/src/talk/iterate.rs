//! Boucle d'itérations interne : générer un jeu de données → entraîner → évaluer
//! automatiquement → renforcer les catégories ratées → recommencer. Chaque version est
//! notée et comparée à la précédente ; la meilleure est gardée.
//!
//! Tourne dans un fil à part ([`TalkJob`]) pour l'éditeur et le MCP (mode nuit possible).

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use serde::{Deserialize, Serialize};

use super::data::{Exchange, Split, Topic, corpus, generic_dataset, persona_dataset};
use super::eval::{TalkEval, evaluate, lexicon, sequences};
use super::file::TalkVersion;
use super::infer::Talker;
use super::train::{AdamState, LossPoint, TalkTrainOptions, train_model};
use super::world::{Persona, TalkWorld};

/// Réglages de l'affinage itératif.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct IterateOptions {
    /// Nombre d'itérations.
    pub iterations: usize,
    /// Exemples générés à chaque itération.
    pub examples: usize,
    /// Part d'exemples génériques mêlés (contre l'oubli), entre 0 et 1.
    pub generic_share: f32,
    /// Pas d'entraînement par itération.
    pub steps: usize,
    /// Séquences par pas.
    pub batch: usize,
    /// Taux d'apprentissage de la première itération.
    pub learning_rate: f32,
    /// Facteur appliqué au taux à chaque itération (affinage de plus en plus fin).
    pub lr_decay: f32,
    /// Essais par itération : une version n'est gardée que si sa note dépasse la
    /// précédente.
    pub attempts: usize,
    /// Exemples d'évaluation (tournures jamais vues).
    pub eval_examples: usize,
    /// Graine.
    pub seed: u64,
    /// Fils (0 = tous).
    pub threads: usize,
}

impl Default for IterateOptions {
    fn default() -> Self {
        Self {
            iterations: 3,
            examples: 600,
            generic_share: 0.2,
            steps: 30,
            batch: 16,
            learning_rate: 1e-3,
            lr_decay: 0.8,
            attempts: 4,
            eval_examples: 90,
            seed: 7,
            threads: 0,
        }
    }
}

/// Ce qui est échangé avec l'interface pendant l'affinage.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct TalkProgress {
    /// Itération en cours (1…).
    pub iteration: usize,
    /// Pas dans l'itération.
    pub step: usize,
    /// Courbe de perte (toutes itérations).
    pub curve: Vec<LossPoint>,
    /// Versions notées.
    pub versions: Vec<TalkVersion>,
    /// Dernière évaluation.
    pub last_eval: Option<TalkEval>,
    /// Message d'état lisible.
    pub status: String,
}

/// Résultat d'un affinage.
#[derive(Debug, Clone)]
pub struct IterateResult {
    /// Meilleure version.
    pub talker: Talker,
    /// Versions (notes) dans l'ordre.
    pub versions: Vec<TalkVersion>,
    /// Évaluation de la meilleure version.
    pub eval: TalkEval,
}

/// Jeu d'évaluation fixe d'un PNJ (tournures gardées de côté).
#[must_use]
pub fn eval_set(persona: &Persona, world: &TalkWorld, n: usize, seed: u64) -> Vec<Exchange> {
    persona_dataset(persona, world, n, seed ^ 0xE7A1, Split::Eval, &[])
}

/// Lexique d'évaluation (mots des données d'entraînement + lore).
#[must_use]
pub fn eval_lexicon(persona: &Persona, world: &TalkWorld) -> HashSet<String> {
    let mut texts = corpus(
        &persona_dataset(persona, world, 400, 1, Split::Train, &[]),
        world,
    );
    texts.extend(corpus(
        &generic_dataset(2000, 3, Split::Train),
        &TalkWorld::default(),
    ));
    lexicon(texts.iter().map(String::as_str))
}

/// Affine `base` sur un PNJ et son monde, en `o.iterations` itérations notées.
pub fn finetune(
    base: &Talker,
    persona: &Persona,
    world: &TalkWorld,
    extra: &[Exchange],
    o: &IterateOptions,
    stop: Option<&Arc<AtomicBool>>,
    mut progress: impl FnMut(&TalkProgress),
) -> IterateResult {
    let talker = base.clone();
    let mut adam = AdamState::default();
    let evals = eval_set(persona, world, o.eval_examples, o.seed);
    let lex = eval_lexicon(persona, world);
    let mut p = TalkProgress {
        status: "évaluation du modèle de départ".into(),
        ..TalkProgress::default()
    };
    progress(&p);
    let mut ev = evaluate(&talker, &evals, &lex);
    let mut best = (ev.score, talker.clone(), ev.clone());
    p.versions.push(TalkVersion {
        version: 0,
        score: ev.score,
        examples: 0,
        steps: 0,
        focus: vec![],
        attempts: 0,
        improved: false,
    });
    p.last_eval = Some(ev.clone());
    let mut steps_total = 0;
    let mut data: Vec<Exchange> = extra.to_vec();
    for it in 1..=o.iterations {
        if stop.is_some_and(|s| s.load(Ordering::Relaxed)) {
            break;
        }
        // Renforce les catégories faibles de la meilleure version.
        let weak = best.2.weakest();
        let weights: Vec<(Topic, f32)> = weak
            .iter()
            .map(|&(t, s)| (t, 1.0 + 4.0 * (1.0 - s)))
            .collect();
        let focus: Vec<String> = weak
            .iter()
            .filter(|(_, s)| *s < 0.9)
            .take(3)
            .map(|(t, _)| format!("{t:?}").to_lowercase())
            .collect();
        let mut accepted = false;
        let mut tries = 0;
        for attempt in 0..o.attempts.max(1) {
            if stop.is_some_and(|s| s.load(Ordering::Relaxed)) {
                break;
            }
            tries = attempt + 1;
            // Chaque essai repart de la meilleure version, avec d'autres exemples.
            let mut cand = best.1.clone();
            let mut cand_adam = adam.clone();
            let salt = it as u64 * 101 + attempt as u64 * 7_919;
            let n_generic = (o.examples as f32 * o.generic_share) as usize;
            let mut cand_data = data.clone();
            cand_data.extend(persona_dataset(
                persona,
                world,
                o.examples - n_generic,
                o.seed.wrapping_add(salt),
                Split::Train,
                &weights,
            ));
            cand_data.extend(generic_dataset(
                n_generic,
                o.seed.wrapping_add(salt * 977),
                Split::Train,
            ));
            let seqs = sequences(&cand.tokenizer, &cand_data, cand.model.config.context);
            p.iteration = it;
            p.status = format!(
                "itération {it}, essai {tries} : entraînement sur {} exemples",
                seqs.len()
            );
            progress(&p);
            let topt = TalkTrainOptions {
                steps: o.steps,
                batch: o.batch,
                learning_rate: o.learning_rate
                    * o.lr_decay.powi(it as i32 - 1)
                    * 0.7f32.powi(attempt as i32),
                warmup: (o.steps / 10).max(1),
                seed: o.seed.wrapping_add(salt),
                threads: o.threads,
                ..TalkTrainOptions::default()
            };
            let base_step = steps_total;
            let mut curve_add = Vec::new();
            train_model(
                &mut cand.model,
                &mut cand_adam,
                &seqs,
                &topt,
                stop,
                |s, l| {
                    curve_add.push(LossPoint {
                        step: base_step + s,
                        loss: l,
                    });
                },
            );
            steps_total += o.steps;
            p.curve.extend(curve_add);
            p.status = format!("itération {it}, essai {tries} : évaluation");
            progress(&p);
            ev = evaluate(&cand, &evals, &lex);
            p.last_eval = Some(ev.clone());
            // Une version n'est publiée que si elle fait mieux que la précédente.
            if ev.score > best.0 {
                best = (ev.score, cand, ev.clone());
                adam = cand_adam;
                data = cand_data;
                accepted = true;
                break;
            }
        }
        p.versions.push(TalkVersion {
            version: it as u32,
            score: best.0,
            examples: data.len(),
            steps: steps_total,
            focus,
            attempts: tries,
            improved: accepted,
        });
        p.status = format!(
            "itération {it} : note {:.3}{} {:?}",
            best.0,
            if accepted {
                ""
            } else {
                " (aucun essai meilleur : version précédente gardée)"
            },
            best.2.by_topic
        );
        progress(&p);
    }
    IterateResult {
        talker: best.1,
        versions: p.versions,
        eval: best.2,
    }
}

/// Affinage en arrière-plan.
#[derive(Debug)]
pub struct TalkJob {
    stop: Arc<AtomicBool>,
    progress: Arc<Mutex<TalkProgress>>,
    handle: Option<JoinHandle<IterateResult>>,
    result: Option<IterateResult>,
}

impl TalkJob {
    /// Lance l'affinage dans un fil.
    #[must_use]
    pub fn start(
        base: Talker,
        persona: Persona,
        world: TalkWorld,
        extra: Vec<Exchange>,
        o: IterateOptions,
    ) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let progress = Arc::new(Mutex::new(TalkProgress::default()));
        let (s, pr) = (stop.clone(), progress.clone());
        let handle = std::thread::spawn(move || {
            finetune(&base, &persona, &world, &extra, &o, Some(&s), |p| {
                if let Ok(mut g) = pr.lock() {
                    *g = p.clone();
                }
            })
        });
        Self {
            stop,
            progress,
            handle: Some(handle),
            result: None,
        }
    }

    /// Demande l'arrêt (la meilleure version obtenue est gardée).
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    /// Avancement.
    #[must_use]
    pub fn progress(&self) -> TalkProgress {
        self.progress.lock().map(|g| g.clone()).unwrap_or_default()
    }

    /// Terminé ?
    #[must_use]
    pub fn is_finished(&self) -> bool {
        self.result.is_some() || self.handle.as_ref().is_none_or(JoinHandle::is_finished)
    }

    /// Résultat (attend la fin du fil si besoin).
    pub fn result(&mut self) -> Option<&IterateResult> {
        if self.result.is_none()
            && let Some(h) = self.handle.take()
        {
            self.result = h.join().ok();
        }
        self.result.as_ref()
    }
}
