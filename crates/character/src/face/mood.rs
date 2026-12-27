//! Le ton d'une réplique d'après ses mots et sa ponctuation, dans les treize langues : de quoi donner
//! un visage juste à un PNJ sans rien animer. Les mots sont dans `moods.txt`.

use std::collections::HashMap;
use std::sync::LazyLock;

use super::emotion::{Emotion, Step, plain};
use crate::speech::Language;

/// Mots d'une langue.
#[derive(Default)]
struct Words {
    feelings: Vec<(Emotion, Vec<Vec<String>>)>,
    no: Vec<Vec<String>>,
}

static MOODS: LazyLock<HashMap<Language, Words>> = LazyLock::new(|| {
    let mut out: HashMap<Language, Words> = HashMap::new();
    for line in include_str!("moods.txt")
        .lines()
        .filter(|l| !l.starts_with('#'))
    {
        let Some((head, words)) = line.split_once(" : ") else {
            continue;
        };
        let Some((code, name)) = head.split_once(' ') else {
            continue;
        };
        let Some(language) = Language::from_code(code) else {
            continue;
        };
        let all = words
            .split_whitespace()
            .map(|w| w.split('+').map(str::to_owned).collect())
            .collect();
        let entry = out.entry(language).or_default();
        match Emotion::ALL.into_iter().find(|e| e.key() == name) {
            Some(e) => entry.feelings.push((e, all)),
            None => entry.no = all,
        }
    }
    out
});

/// Ton d'une phrase d'une réplique.
#[derive(Debug, Clone, PartialEq)]
pub struct Tone {
    /// Place de son premier caractère dans la réplique.
    pub at: usize,
    /// Émotions et forces ; vide : phrase neutre.
    pub step: Step,
}

/// Le mot du texte répond au mot de la liste.
fn fits(word: &str, wanted: &str) -> bool {
    match wanted.strip_suffix('_') {
        Some(whole) => word == whole,
        None => word.starts_with(wanted),
    }
}

fn sentence_tone(sentence: &str, language: Language) -> Step {
    let Some(lists) = MOODS.get(&language) else {
        return Step::new();
    };
    let latin = !matches!(
        language,
        Language::Japanese
            | Language::Chinese
            | Language::Arabic
            | Language::Hebrew
            | Language::Hindi
    );
    let text = plain(sentence);
    let words: Vec<&str> = text
        .split(|c: char| {
            !(c.is_alphanumeric()
                || matches!(c, '\'' | '-')
                || ('\u{900}'..='\u{963}').contains(&c))
        })
        .filter(|w| !w.is_empty())
        .collect();
    // Les langues sans espaces, et celles qui collent l'article au mot, se cherchent dans la phrase.
    let whole = matches!(language, Language::Japanese | Language::Chinese);
    let mut scores: Vec<(Emotion, f32)> = Vec::new();
    for (emotion, all) in &lists.feelings {
        let mut hits = 0.0f32;
        for wanted in all {
            if whole {
                let w = &wanted[0];
                if let Some(at) = text.find(w.as_str()) {
                    let after = &text[at + w.len()..];
                    let no = lists.no.iter().any(|n| {
                        let n = n[0].as_str();
                        if language == Language::Chinese {
                            text[..at].ends_with(n)
                        } else {
                            after.starts_with(n)
                        }
                    });
                    hits += if no { -1.0 } else { 1.0 };
                }
                continue;
            }
            for i in 0..words.len().saturating_sub(wanted.len() - 1) {
                let same = |k: usize, w: &String| {
                    // « j'aime », « l'horreur » : l'apostrophe sépare aussi l'article du mot.
                    let word = words[i + k];
                    let short = word.rsplit('\'').next().unwrap_or(word);
                    let tail = if latin {
                        short
                    } else {
                        word.trim_start_matches(['ו', 'ה', 'و', 'ف'])
                    };
                    fits(word, w) || fits(tail, w)
                };
                if !wanted.iter().enumerate().all(|(k, w)| same(k, w)) {
                    continue;
                }
                let around = &words[i.saturating_sub(3)..i];
                let no = around
                    .iter()
                    .any(|w| lists.no.iter().any(|n| fits(w, &n[0])));
                hits += if no { -1.0 } else { 1.0 };
            }
        }
        if hits > 0.0 {
            scores.push((*emotion, (0.45 + 0.2 * hits).min(0.95)));
        } else if hits < 0.0 && *emotion == Emotion::Joy {
            // « Je ne suis pas content » : plutôt triste ; les autres négations effacent.
            scores.push((Emotion::Sadness, 0.45));
        }
    }
    let count = |c: &[char]| sentence.chars().filter(|x| c.contains(x)).count();
    let loud = count(&['!', '！']);
    let asks = count(&['?', '？', '؟']);
    if loud > 0 && asks > 0 {
        scores.push((Emotion::Surprise, 0.6));
    }
    // Plus on insiste, plus c'est fort ; des points de suspension retiennent.
    let gain = match loud {
        0 if sentence.contains('…') || sentence.contains("...") => 0.8,
        0 => 0.9,
        1 => 1.1,
        _ => 1.25,
    };
    // « Quoi » dans une question tranquille n'est pas une surprise.
    if loud == 0 && scores.len() > 1 {
        scores.retain(|(e, _)| *e != Emotion::Surprise);
    } else if loud == 0 && asks > 0 {
        for (e, s) in &mut scores {
            if *e == Emotion::Surprise {
                *s *= 0.35;
            }
        }
    }
    scores.sort_by(|a, b| b.1.total_cmp(&a.1));
    let mut out: Step = Vec::new();
    for (e, s) in scores {
        if out.len() < 2 && out.iter().all(|(o, _)| *o != e) {
            out.push((e, (s * gain).min(1.0)));
        }
    }
    out
}

/// Ton de chaque phrase de `text`.
#[must_use]
pub fn tone_of(text: &str, language: Language) -> Vec<Tone> {
    let mut out = Vec::new();
    let (mut start, mut sentence) = (0, String::new());
    let chars: Vec<char> = text.chars().collect();
    let end = |c: char| {
        matches!(
            c,
            '.' | '!' | '?' | '…' | '。' | '！' | '？' | '؟' | '।' | '\n'
        )
    };
    for (i, &c) in chars.iter().enumerate() {
        sentence.push(c);
        let next = chars.get(i + 1).copied();
        if end(c)
            && next.is_none_or(|n| {
                !end(n) && !n.is_alphanumeric() && n != ' ' || n == ' ' && !after(&chars, i, end)
            })
            || next.is_none()
        {
            if sentence.chars().any(char::is_alphabetic) {
                out.push(Tone {
                    at: start,
                    step: sentence_tone(&sentence, language),
                });
            }
            sentence.clear();
            start = i + 1;
        }
    }
    out
}

/// Le prochain signe après des espaces termine encore la phrase (« quoi ? ! »).
fn after(chars: &[char], i: usize, end: impl Fn(char) -> bool) -> bool {
    chars[i + 1..]
        .iter()
        .find(|c| **c != ' ')
        .is_some_and(|c| end(*c))
}
