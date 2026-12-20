//! Réponse d'un PNJ : contexte d'ancrage → génération pas à pas (sortie contrainte) →
//! intention choisie parmi celles permises → vérifications (mots interdits, longueur).

use std::time::Instant;

use serde::{Deserialize, Serialize};

use super::model::TalkModel;
use super::tokenizer::{BYTE_BASE, Special, Tokenizer};
use super::world::{
    Grounding, Intent, Persona, TalkWorld, Turn, candidates, fold, ground, prompt_tokens,
};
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
        let copyable = copyable_words(&g, question);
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
                let mask = copy_mask(&self.tokenizer, &self.tokenizer.decode(&out), &copyable);
                let next = sample(&session.logits, mask.as_deref(), temp, opts.top_k, &mut rng);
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

/// Mots à recopier à l'identique : noms propres (majuscule hors début de phrase) et
/// nombres du contexte d'ancrage.
#[must_use]
pub fn copyable_words(g: &Grounding, question: &str) -> Vec<String> {
    let mut texts: Vec<&str> = vec![g.fiche.as_str(), question];
    texts.extend(g.lore.iter().map(String::as_str));
    texts.extend(g.quests.iter().map(|q| q.1.as_str()));
    if let Some(m) = &g.memory {
        texts.push(m);
    }
    let mut out = Vec::new();
    for t in texts {
        let mut sentence_start = true;
        let mut word = String::new();
        for c in t.chars().chain(std::iter::once(' ')) {
            if c.is_alphanumeric() {
                word.push(c);
                continue;
            }
            if !word.is_empty() {
                let first = word.chars().next().unwrap_or(' ');
                if first.is_ascii_digit()
                    || (first.is_uppercase() && !sentence_start && word.chars().count() >= 3)
                {
                    out.push(word.clone());
                }
                sentence_start = false;
                word.clear();
            }
            if matches!(c, '.' | '!' | '?' | ':' | '[' | ']') {
                sentence_start = true;
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

/// Fin de texte en cours de mot (suite de lettres ou chiffres).
fn trailing_word(text: &str) -> String {
    let rev: String = text
        .chars()
        .rev()
        .take_while(|c| c.is_alphanumeric())
        .collect();
    rev.chars().rev().collect()
}

/// Copie contrainte des noms propres et des nombres : un mot en majuscule au milieu d'une
/// phrase, ou un nombre, doit être (ou commencer) un mot du contexte d'ancrage, et un mot
/// commencé doit être recopié fidèlement. Le modèle ne peut ni écorcher « Sombrebois », ni
/// inventer un lieu, ni inventer un prix. `None` : aucune contrainte.
#[must_use]
pub fn copy_mask(tok: &Tokenizer, text: &str, words: &[String]) -> Option<Vec<bool>> {
    let partial = trailing_word(text);
    let prefix_of = |s: &str| words.iter().any(|w| w.starts_with(s));
    let is_word = |s: &str| words.iter().any(|w| w == s);
    let mut mask = vec![false; tok.vocab_size()];
    if partial.is_empty() {
        // Début de mot : un nom propre (hors début de phrase) ou un nombre doit venir du
        // contexte ; tout le reste est libre.
        let before = text.trim_end();
        let mid = !before.is_empty() && !before.ends_with(['.', '!', '?', ':', '…']);
        let mut restricted = false;
        for (id, m) in mask.iter_mut().enumerate() {
            *m = id as u32 >= BYTE_BASE
                || id as u32 == Special::Intention.id()
                || id as u32 == Special::Eos.id();
            if !*m {
                continue;
            }
            let Ok(piece) = std::str::from_utf8(tok.piece(id as u32)) else {
                continue;
            };
            let body = piece.trim_start_matches(' ');
            let run: String = body.chars().take_while(|c| c.is_alphanumeric()).collect();
            let Some(first) = run.chars().next() else {
                continue;
            };
            let constrained = first.is_ascii_digit() || (mid && first.is_uppercase());
            if constrained {
                let ok = if run.len() < body.len() {
                    is_word(&run)
                } else {
                    prefix_of(&run)
                };
                if !ok {
                    *m = false;
                    restricted = true;
                }
            }
        }
        return restricted.then_some(mask);
    }
    let first = partial.chars().next()?;
    // Mot en majuscule commencé au milieu d'une phrase : nom propre, à recopier.
    let before = text[..text.len() - partial.len()].trim_end();
    let mid = !before.is_empty() && !before.ends_with(['.', '!', '?', ':', '…']);
    let starts = first.is_ascii_digit() || (first.is_uppercase() && mid);
    if !starts || is_word(&partial) {
        return None;
    }
    let targets: Vec<&String> = words
        .iter()
        .filter(|w| w.starts_with(&partial) && w.len() > partial.len())
        .collect();
    if targets.is_empty() {
        return None;
    }
    let mut any = false;
    for (id, m) in mask.iter_mut().enumerate().skip(BYTE_BASE as usize) {
        let Ok(piece) = std::str::from_utf8(tok.piece(id as u32)) else {
            continue;
        };
        let run: String = piece.chars().take_while(|c| c.is_alphanumeric()).collect();
        if run.is_empty() {
            continue;
        }
        let s = format!("{partial}{run}");
        let ok = if run.len() < piece.len() {
            targets.iter().any(|w| **w == s)
        } else {
            targets.iter().any(|w| w.starts_with(&s))
        };
        if ok {
            *m = true;
            any = true;
        }
    }
    any.then_some(mask)
}

/// Tire le prochain jeton : jetons spéciaux interdits sauf fin de réplique ; `mask`
/// restreint encore le choix (copie contrainte).
fn sample(
    logits: &[f32],
    mask: Option<&[bool]>,
    temp: f32,
    top_k: usize,
    rng: &mut BrainRng,
) -> u32 {
    let allowed = |i: usize| match mask {
        Some(m) => m.get(i).copied().unwrap_or(false),
        None => {
            i as u32 >= BYTE_BASE
                || i as u32 == Special::Intention.id()
                || i as u32 == Special::Eos.id()
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_mask_forces_exact_names_and_numbers() {
        let tok = Tokenizer::train(
            [
                "La forêt de Sombrebois est pleine de loups.",
                "Une épée coûte 14 pièces.",
                "Sombre bois b",
            ],
            400,
        );
        let g = Grounding {
            fiche: "Je suis Brunhild, forgeron de Valbrume. Je vends : épée 14 pièces.".into(),
            lore: vec!["La forêt de Sombrebois est pleine de loups.".into()],
            quests: vec![],
            memory: None,
        };
        let words = copyable_words(&g, "Et la forêt ?");
        assert!(words.contains(&"Sombrebois".to_string()) && words.contains(&"14".to_string()));
        assert!(!words.contains(&"La".to_string()) && !words.contains(&"Je".to_string()));
        let mask = copy_mask(&tok, "La forêt de Sombreb", &words).unwrap_or_default();
        let ok = |s: &str| tok.encode(s).first().is_some_and(|&t| mask[t as usize]);
        assert!(!ok("b"), "« Sombrebb » doit être interdit");
        let mask = copy_mask(&tok, "Ça coûte 1", &words).unwrap_or_default();
        assert!(
            mask.iter()
                .enumerate()
                .any(|(i, &m)| m && tok.piece(i as u32) == b"4")
        );
        assert!(
            !mask[tok.encode(" ")[0] as usize],
            "« 1 » seul n'est pas un prix du contexte"
        );
        assert!(copy_mask(&tok, "Quoi", &words).is_none());
        // Nom propre inventé au milieu d'une phrase : interdit ; en début de phrase : libre.
        let mask = copy_mask(&tok, "La forêt de ", &words).unwrap_or_default();
        let after_s = copy_mask(&tok, "La forêt de S", &words).unwrap_or_default();
        assert!(
            !after_s[tok.encode("b")[0] as usize],
            "« Sb » ne commence aucun nom du contexte"
        );
        let first = |s: &str| tok.encode(s)[0] as usize;
        assert!(!mask[first("Fo")] && mask[first("So")] && mask[first("la")]);
        let start = copy_mask(&tok, "Bon. ", &words);
        assert!(start.is_none_or(|m| m[first("Fo")]));
        assert!(copy_mask(&tok, "La forêt de Sombrebois", &words).is_none());
    }
}
