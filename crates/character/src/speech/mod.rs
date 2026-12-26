//! La parole vue sur un visage : un texte devient une suite de sons avec leur durée et leur accent
//! ([`read_aloud`]), les sons deviennent le mouvement des lèvres, de la langue et de la mâchoire
//! ([`Speech`]), et une voix enregistrée cale ces sons sur ce qu'on entend ([`align`]).
//!
//! Tout est en texte (`rules/<langue>.txt`) et tourne sans carte graphique ni réseau.

mod align;
mod articulation;
pub(crate) mod language;
pub(crate) mod phone;
mod prepare;
mod rules;
pub mod sync;
mod voice;

pub use align::{Aligned, align};
pub use articulation::Speech;
pub use language::Language;
pub use phone::{Kind, Mouth, Phone};
pub use voice::{Voice, trial_voice};

use prepare::Word;

/// Un son du texte lu.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Said {
    /// Son.
    pub phone: Phone,
    /// Durée (s).
    pub duration: f32,
    /// Force de l'accent, 0 à 1 : 1 sur le mot le plus appuyé de la phrase.
    pub accent: f32,
    /// Place, en caractères, du signe du texte qui le donne.
    pub at: u32,
    /// Premier son d'un mot.
    pub word: bool,
}

/// Fin d'un groupe de mots.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stop {
    Comma,
    Period,
    Question,
    Exclamation,
}

impl Stop {
    fn of(c: char) -> Option<Self> {
        Some(match c {
            ',' | '،' | '、' | '，' | ':' | ';' | '؛' | '：' | '；' | '—' | '–' | '(' | ')' => {
                Self::Comma
            }
            '.' | '…' | '。' | '।' | '\n' | '．' => Self::Period,
            '?' | '؟' | '？' => Self::Question,
            '!' | '！' => Self::Exclamation,
            _ => return None,
        })
    }

    /// Silence qu'il laisse (s) : 0,2 à 0,25 s à une virgule, 0,45 s à un point, ordre de grandeur
    /// d'une lecture à voix haute.
    fn pause(self) -> f32 {
        match self {
            Self::Comma => 0.22,
            _ => 0.45,
        }
    }
}

/// Texte lu.
#[derive(Debug, Clone, PartialEq)]
pub struct Reading {
    /// Langue de la lecture.
    pub language: Language,
    /// Sons dans l'ordre, silences compris ; commence et finit par un silence.
    pub said: Vec<Said>,
}

/// Silence avant le premier son (s) : les lèvres se préparent avant la voix.
pub const LEAD: f32 = 0.12;

/// Lit `text` à voix haute : les sons, leur durée et l'accent. `speed` multiplie le débit.
#[must_use]
pub fn read_aloud(text: &str, language: Language, speed: f32) -> Reading {
    let speed = if speed.is_finite() && speed > 0.0 {
        speed.clamp(0.25, 4.0)
    } else {
        1.0
    };
    let mut chars: Vec<(usize, char)> = text
        .chars()
        .enumerate()
        .map(|(i, c)| (i, if c == '’' { '\'' } else { c }))
        .collect();
    if language == Language::Japanese {
        chars = prepare::furigana(&chars);
    }
    let mut out = vec![silence(LEAD, 0)];
    let mut group: Vec<(Word, Vec<(Phone, usize)>)> = Vec::new();
    let mut word = Word::default();
    for (k, &(at, c)) in chars.iter().enumerate() {
        let next = chars.get(k + 1).map(|c| c.1);
        let inside =
            c.is_alphabetic() || rules::in_word_sign(c) || (c == '\'' && !word.letters.is_empty());
        if inside {
            for low in c.to_lowercase() {
                word.letters.push(low);
                word.at.push(at);
            }
            continue;
        }
        add_word(language, std::mem::take(&mut word), &mut group);
        if let Some(d) = c.to_digit(10) {
            let name: Vec<char> = language.digit(d as usize).chars().collect();
            let at = vec![at; name.len()];
            add_word(language, Word { letters: name, at }, &mut group);
        } else if let Some(stop) = Stop::of(c) {
            // Le point d'un nombre ou d'un nom de fichier ne coupe pas la phrase.
            let real = !matches!(c, '.' | ',') || next.is_none_or(|n| !n.is_alphanumeric());
            if real {
                close_group(
                    language,
                    std::mem::take(&mut group),
                    Some(stop),
                    at,
                    &mut out,
                );
            }
        }
    }
    add_word(language, word, &mut group);
    let end = text.chars().count();
    close_group(language, group, None, end, &mut out);
    if out.last().is_none_or(|s| s.phone != Phone::Pause) {
        out.push(silence(0.15, end));
    }
    for s in &mut out {
        s.duration /= speed;
    }
    Reading {
        language,
        said: out,
    }
}

fn silence(duration: f32, at: usize) -> Said {
    Said {
        phone: Phone::Pause,
        duration,
        accent: 0.0,
        at: at as u32,
        word: true,
    }
}

fn add_word(language: Language, word: Word, group: &mut Vec<(Word, Vec<(Phone, usize)>)>) {
    if word.letters.is_empty() {
        return;
    }
    // Un mot latin dans un texte d'une autre écriture se lit avec les règles de l'anglais.
    let latin = word.letters.iter().any(char::is_ascii_alphabetic);
    let reader = match language {
        Language::Russian
        | Language::Arabic
        | Language::Hebrew
        | Language::Hindi
        | Language::Japanese
            if latin =>
        {
            Language::English
        }
        l => l,
    };
    for word in prepare::prepare(reader, word) {
        if let Ok(rules) = reader.rules() {
            let said = rules.read(&word.letters);
            if !said.is_empty() {
                group.push((word, said));
            }
        }
    }
}

/// Pose les durées et les accents d'un groupe de mots, puis le silence qui le suit.
fn close_group(
    language: Language,
    group: Vec<(Word, Vec<(Phone, usize)>)>,
    stop: Option<Stop>,
    end: usize,
    out: &mut Vec<Said>,
) {
    if group.is_empty() {
        // « ?! » ou une ligne vide : la pause la plus longue l'emporte.
        if let (Some(stop), Some(last)) = (stop, out.last_mut())
            && last.phone == Phone::Pause
            && out.len() > 1
            && let Some(last) = out.last_mut()
        {
            last.duration = last.duration.max(stop.pause());
        }
        return;
    }
    // Les mots pleins portent l'accent ; le dernier du groupe porte le plus fort (accent de
    // phrase), un point d'exclamation les renforce tous.
    let full = |w: &Word| w.letters.len() >= 4 || matches!(language, Language::Chinese);
    let main = group
        .iter()
        .rposition(|(w, _)| full(w))
        .unwrap_or(group.len() - 1);
    let first = out.len();
    for (i, (word, said)) in group.iter().enumerate() {
        let accent = language.accent(&word.letters, said);
        let strength = match (i == main, full(word)) {
            (true, _) => 1.0,
            (_, true) => 0.5,
            _ => 0.0,
        };
        for (k, &(phone, letter)) in said.iter().enumerate() {
            let stressed = accent == Some(k) && strength > 0.0;
            let mut duration = phone.duration();
            if stressed {
                duration *= 1.0 + 0.25 * strength;
            }
            // Deux fois le même son de suite (« une nuit ») : un seul, tenu.
            if let Some(last) = out[first..].last_mut()
                && last.phone == phone
                && !phone.is_vowel()
            {
                last.duration *= 1.3;
                continue;
            }
            out.push(Said {
                phone,
                duration,
                accent: if stressed {
                    let loud = if stop == Some(Stop::Exclamation) {
                        1.3
                    } else {
                        1.0
                    };
                    (strength * loud).min(1.0)
                } else {
                    0.0
                },
                at: word.at.get(letter).copied().unwrap_or(0) as u32,
                word: k == 0,
            });
        }
    }
    // La dernière syllabe avant une pause s'allonge.
    if let Some(k) = out[first..].iter().rposition(|s| s.phone.is_vowel()) {
        for s in &mut out[first + k..] {
            s.duration *= 1.35;
        }
    }
    if let Some(stop) = stop {
        out.push(silence(stop.pause(), end));
    }
}

/// Écrit des sons en X-SAMPA, séparés par des espaces.
#[must_use]
pub fn write_phones(said: &[Said]) -> String {
    let all: Vec<&str> = said.iter().map(|s| s.phone.code()).collect();
    all.join(" ")
}

#[cfg(test)]
mod tests;
