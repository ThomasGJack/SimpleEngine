//! Réponse d'un PNJ : contexte d'ancrage → génération pas à pas (sortie contrainte) →
//! intention choisie parmi celles permises → vérifications (mots interdits, longueur).

use std::time::Instant;

use serde::{Deserialize, Serialize};

use super::model::TalkModel;
use super::tokenizer::{BYTE_BASE, Special, Tokenizer};
use super::world::{Intent, Persona, TalkWorld, Turn, candidates, fold, ground, prompt_tokens};
use crate::math::BrainRng;

/// Modèle de dialogue prêt à répondre : tokeniseur + transformeur.
#[derive(Debug, Clone)]
pub struct Talker {
    /// Tokeniseur.
    pub tokenizer: Tokenizer,
    /// Modèle.
    pub model: TalkModel,
}

/// Réglages de génération.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GenOptions {
    /// Température (0 = toujours le jeton le plus probable).
    pub temperature: f32,
    /// Nombre de jetons candidats gardés à chaque pas.
    pub top_k: usize,
    /// Graine (même graine, même réponse).
    pub seed: u64,
    /// Essais si la réponse contient un mot interdit.
    pub retries: usize,
}

impl Default for GenOptions {
    fn default() -> Self {
        Self {
            temperature: 0.0,
            top_k: 8,
            seed: 1,
            retries: 2,
        }
    }
}

/// Réponse proposée par le modèle.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Reply {
    /// Texte dit par le PNJ.
    pub text: String,
    /// Intention proposée (à valider par le serveur).
    pub intent: Intent,
    /// Jetons générés.
    pub tokens: usize,
    /// Secondes jusqu'à la fin de la première phrase (contexte compris).
    pub first_sentence_s: f32,
    /// Secondes au total.
    pub total_s: f32,
    /// Faits du lore placés dans le contexte.
    pub grounding: Vec<String>,
}

impl Reply {
    /// Mots par seconde de génération.
    #[must_use]
    pub fn words_per_s(&self) -> f32 {
        self.text.split_whitespace().count() as f32 / self.total_s.max(1e-6)
    }
}

impl Talker {
    /// Répond à une question. `on_text` reçoit le texte au fil de l'eau (affichage progressif).
    pub fn reply(
        &self,
        persona: &Persona,
        world: &TalkWorld,
        memory: &[Turn],
        question: &str,
        opts: &GenOptions,
        mut on_text: impl FnMut(&str),
    ) -> Reply {
        let start = Instant::now();
        let g = ground(persona, world, question, memory);
        let mut prompt = prompt_tokens(&self.tokenizer, &g, question);
        let max_tokens = if persona.max_tokens == 0 {
            60
        } else {
            persona.max_tokens
        };
        let ctx = self.model.config.context;
        if prompt.len() + max_tokens + 8 > ctx {
            // Contexte trop long : on garde la fin (question et ancrage le plus proche).
            let cut = prompt.len() + max_tokens + 8 - ctx;
            prompt.drain(1..(1 + cut).min(prompt.len()));
        }
        let banned: Vec<String> = persona.banned_words.iter().map(|w| fold(w)).collect();
        let mut best = None;
        for attempt in 0..=opts.retries {
            let mut session = self.model.session();
            for (i, &t) in prompt.iter().enumerate() {
                session.feed(t, i + 1 == prompt.len());
            }
            let mut rng = BrainRng::new(opts.seed.wrapping_add(attempt as u64 * 7919));
            let temp = if attempt == 0 {
                opts.temperature
            } else {
                opts.temperature.max(0.7)
            };
            let mut out: Vec<u32> = Vec::new();
            let mut first_sentence = None;
            let mut shown = 0;
            for _ in 0..max_tokens {
                let next = sample(&session.logits, temp, opts.top_k, &mut rng);
                if next == Special::Intention.id() || next == Special::Eos.id() {
                    break;
                }
                out.push(next);
                let text = self.tokenizer.decode(&out);
                // Texte complet seulement (pas de caractère UTF-8 coupé en deux).
                if attempt == 0
                    && !text.ends_with('\u{FFFD}')
                    && let Some(new) = text.get(shown..)
                {
                    on_text(new);
                    shown = text.len();
                }
                if first_sentence.is_none() && text.trim_end().ends_with(['.', '!', '?']) {
                    first_sentence = Some(start.elapsed().as_secs_f32());
                }
                if !session.feed(next, true) {
                    break;
                }
            }
            let text = self.tokenizer.decode(&out).trim().to_string();
            let folded = fold(&text);
            let clean = !banned
                .iter()
                .any(|w| !w.is_empty() && folded.contains(w.as_str()));
            // Intention : on ne compare que les choix permis.
            session.feed(Special::Intention.id(), true);
            let intent = self.best_intent(&session, persona, world);
            let reply = Reply {
                text,
                intent,
                tokens: out.len(),
                first_sentence_s: first_sentence.unwrap_or_else(|| start.elapsed().as_secs_f32()),
                total_s: start.elapsed().as_secs_f32(),
                grounding: g.lore.clone(),
            };
            if clean {
                return reply;
            }
            best = Some(Reply {
                text: "…".into(),
                ..reply
            });
        }
        best.unwrap_or(Reply {
            text: "…".into(),
            intent: Intent::Aucune,
            tokens: 0,
            first_sentence_s: 0.0,
            total_s: start.elapsed().as_secs_f32(),
            grounding: Vec::new(),
        })
    }

    /// Intention la plus probable parmi celles permises pour ce PNJ.
    fn best_intent(
        &self,
        session: &super::model::Session<'_>,
        persona: &Persona,
        world: &TalkWorld,
    ) -> Intent {
        let mut best = (f32::NEG_INFINITY, Intent::Aucune);
        for c in candidates(persona, world) {
            let mut ids = self.tokenizer.encode(&c.as_text());
            ids.push(Special::Eos.id());
            let mut s = session.fork();
            let mut lp = 0.0f32;
            for &id in &ids {
                lp += log_prob(&s.logits, id);
                if !s.feed(id, true) {
                    break;
                }
            }
            if lp > best.0 {
                best = (lp, c);
            }
        }
        best.1
    }
}

fn log_prob(logits: &[f32], id: u32) -> f32 {
    let max = logits.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let sum: f32 = logits.iter().map(|&l| (l - max).exp()).sum();
    logits
        .get(id as usize)
        .map_or(f32::NEG_INFINITY, |&l| l - max - sum.ln())
}

/// Tire le prochain jeton : jetons spéciaux interdits sauf fin de réplique.
fn sample(logits: &[f32], temp: f32, top_k: usize, rng: &mut BrainRng) -> u32 {
    let allowed = |i: usize| {
        i as u32 >= BYTE_BASE
            || i as u32 == Special::Intention.id()
            || i as u32 == Special::Eos.id()
    };
    let mut top: Vec<(f32, u32)> = logits
        .iter()
        .enumerate()
        .filter(|&(i, _)| allowed(i))
        .map(|(i, &l)| (l, i as u32))
        .collect();
    top.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    if temp <= 0.0 || top.len() == 1 {
        return top.first().map_or(Special::Eos.id(), |t| t.1);
    }
    top.truncate(top_k.max(1));
    let max = top[0].0;
    let w: Vec<f32> = top.iter().map(|t| ((t.0 - max) / temp).exp()).collect();
    let total: f32 = w.iter().sum();
    let mut r = (rng.signed() * 0.5 + 0.5) * total;
    for (i, &v) in w.iter().enumerate() {
        if r < v {
            return top[i].1;
        }
        r -= v;
    }
    top[0].1
}
