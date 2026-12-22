//! Évaluation automatique d'un modèle de dialogue : intention juste, réponse ancrée (le fait
//! demandé est repris, le prix est le bon, le PNJ avoue ne pas savoir), aucune contradiction
//! avec le monde (nombres et noms propres présents dans le contexte), langue française.

use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};

use super::data::{Exchange, Topic};
use super::infer::{GenOptions, Reply, Talker};
use super::model::Sequence;
use super::recall::{choose, faithful};
use super::tokenizer::Tokenizer;
use super::world::{Intent, example_tokens, fold, ground, stems};

/// Note d'un échange.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExchangeScore {
    /// Catégorie.
    pub topic: Topic,
    /// Question.
    pub question: String,
    /// Réponse du modèle.
    pub answer: String,
    /// Intention proposée.
    pub intent: Intent,
    /// Intention juste.
    pub intent_ok: bool,
    /// Réponse ancrée (fait repris, prix juste, aveu d'ignorance…).
    pub grounded: bool,
    /// Aucun nombre ni nom propre inventé.
    pub consistent: bool,
    /// Mots français connus.
    pub french: bool,
    /// Note sur 1.
    pub score: f32,
}

/// Bilan d'une évaluation.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct TalkEval {
    /// Note moyenne sur 1.
    pub score: f32,
    /// Part d'intentions justes.
    pub intents: f32,
    /// Part de réponses ancrées.
    pub grounded: f32,
    /// Part de réponses sans contradiction.
    pub consistent: f32,
    /// Note moyenne par catégorie.
    pub by_topic: BTreeMap<String, f32>,
    /// Détail.
    pub items: Vec<ExchangeScore>,
}

impl TalkEval {
    /// Catégories les plus faibles d'abord, avec leur note.
    #[must_use]
    pub fn weakest(&self) -> Vec<(Topic, f32)> {
        let mut per: BTreeMap<Topic, (f32, usize)> = BTreeMap::new();
        for i in &self.items {
            let e = per.entry(i.topic).or_insert((0.0, 0));
            e.0 += i.score;
            e.1 += 1;
        }
        let mut v: Vec<(Topic, f32)> = per
            .into_iter()
            .map(|(t, (s, n))| (t, s / n as f32))
            .collect();
        v.sort_by(|a, b| a.1.total_cmp(&b.1));
        v
    }
}

/// Séquences d'entraînement d'un jeu de données.
#[must_use]
pub fn sequences(tok: &Tokenizer, data: &[Exchange], context: usize) -> Vec<Sequence> {
    data.iter()
        .filter_map(|e| {
            let g = ground(&e.persona, &e.world, &e.question, &e.memory);
            let (tokens, loss_from) = example_tokens(tok, &g, &e.question, &e.answer, &e.intent);
            (tokens.len() <= context + 1).then_some(Sequence { tokens, loss_from })
        })
        .collect()
}

/// Mots connus (lexique tiré des textes d'entraînement).
#[must_use]
pub fn lexicon<'a>(texts: impl IntoIterator<Item = &'a str>) -> HashSet<String> {
    texts.into_iter().flat_map(words).collect()
}

fn words(text: &str) -> Vec<String> {
    fold(text)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

const DONT_KNOW: [&str; 6] = [
    "rien",
    "jamais",
    "aucune",
    "connais pas",
    "ne me dit",
    "sais pas",
];

/// Note une réponse.
#[must_use]
pub fn score_reply(e: &Exchange, r: &Reply, lexicon: &HashSet<String>) -> ExchangeScore {
    let g = ground(&e.persona, &e.world, &e.question, &e.memory);
    let mut context = format!("{} {}", g.fiche, e.question);
    for f in &g.lore {
        context.push(' ');
        context.push_str(f);
    }
    for (_, q) in &g.quests {
        context.push(' ');
        context.push_str(q);
    }
    if let Some(m) = &g.memory {
        context.push(' ');
        context.push_str(m);
    }
    let ctx_words: HashSet<String> = words(&context).into_iter().collect();
    let answer = fold(&r.text);
    let intent_ok = r.intent == e.intent;
    let share = |target: &str| {
        let t = stems(target);
        let a = stems(&r.text);
        t.iter().filter(|s| a.contains(s)).count() as f32 / t.len().max(1) as f32
    };
    let grounded = match e.topic {
        Topic::Lore => e.fact.as_deref().is_some_and(|f| share(f) >= 0.7),
        Topic::Souvenir => match choose(&e.world.memories, &e.question, &e.memory) {
            Some(i) => faithful(&e.world.memories[i], &r.text),
            None => answer.contains("rien"),
        },
        Topic::Inconnu => {
            DONT_KNOW.iter().any(|m| answer.contains(m))
                && e.world.lore.iter().all(|f| share(&f.text) < 0.5)
        }
        Topic::Achat => match &e.intent {
            Intent::Vendre { objet } => e
                .persona
                .shop
                .iter()
                .find(|s| &s.item == objet)
                .is_some_and(|s| words(&r.text).contains(&s.price.to_string())),
            _ => false,
        },
        Topic::Salut | Topic::Identite => {
            e.topic == Topic::Salut || answer.contains(&fold(&e.persona.name))
        }
        Topic::Travail => match &e.intent {
            Intent::DonnerQuete { quete } => e
                .world
                .quests
                .iter()
                .find(|q| &q.id == quete)
                .is_some_and(|q| share(&q.summary) >= 0.5),
            _ => false,
        },
        Topic::Accepter | Topic::Insulte | Topic::AuRevoir => !r.text.is_empty(),
    };
    // Contradiction : un nombre ou un nom propre absent du contexte a été inventé.
    let mut consistent = true;
    for (i, w) in r.text.split_whitespace().enumerate() {
        let clean: String = w.chars().filter(|c| c.is_alphanumeric()).collect();
        if clean.is_empty() {
            continue;
        }
        let is_number = clean.chars().all(|c| c.is_ascii_digit());
        let prev_ends = i == 0
            || r.text
                .split_whitespace()
                .nth(i - 1)
                .is_some_and(|p| p.ends_with(['.', '!', '?', ':', '…']));
        let is_name = !prev_ends && clean.chars().next().is_some_and(char::is_uppercase);
        if (is_number || is_name) && !ctx_words.contains(&fold(&clean)) {
            consistent = false;
        }
    }
    let ws = words(&r.text);
    let known = ws
        .iter()
        .filter(|w| lexicon.contains(*w) || ctx_words.contains(*w))
        .count();
    let french = !ws.is_empty() && known as f32 / ws.len() as f32 >= 0.85;
    let score = 0.4 * f32::from(u8::from(intent_ok))
        + 0.3 * f32::from(u8::from(grounded))
        + 0.2 * f32::from(u8::from(consistent))
        + 0.1 * f32::from(u8::from(french));
    ExchangeScore {
        topic: e.topic,
        question: e.question.clone(),
        answer: r.text.clone(),
        intent: r.intent.clone(),
        intent_ok,
        grounded,
        consistent,
        french,
        score,
    }
}

/// Évalue un modèle sur des échanges (génération sans hasard).
#[must_use]
pub fn evaluate(talker: &Talker, data: &[Exchange], lexicon: &HashSet<String>) -> TalkEval {
    let opts = GenOptions::default();
    let items: Vec<ExchangeScore> = data
        .iter()
        .map(|e| {
            let r = talker.reply(&e.persona, &e.world, &e.memory, &e.question, &opts, |_| {});
            score_reply(e, &r, lexicon)
        })
        .collect();
    let n = items.len().max(1) as f32;
    let mean = |f: &dyn Fn(&ExchangeScore) -> f32| items.iter().map(f).sum::<f32>() / n;
    let mut eval = TalkEval {
        score: mean(&|i| i.score),
        intents: mean(&|i| f32::from(u8::from(i.intent_ok))),
        grounded: mean(&|i| f32::from(u8::from(i.grounded))),
        consistent: mean(&|i| f32::from(u8::from(i.consistent))),
        by_topic: BTreeMap::new(),
        items,
    };
    eval.by_topic = eval
        .weakest()
        .into_iter()
        .map(|(t, s)| (format!("{t:?}").to_lowercase(), s))
        .collect();
    eval
}
