//! Règles de lecture : un fichier texte par langue (`rules/<langue>.txt`), une règle par ligne,
//! `gauche(lettres)droite = sons`. La première règle qui convient l'emporte.
//!
//! Dans les contextes : `_` bord de mot, `V` voyelle, `C` consonne, `F` voyelle d'avant (e, i, y),
//! `{abc}` une de ces lettres ; toute autre lettre vaut pour elle-même.

use std::collections::HashMap;

use super::phone::Phone;

#[derive(Debug, Clone)]
enum Near {
    Edge,
    Vowel,
    Consonant,
    Front,
    OneOf(Vec<char>),
    Letter(char),
}

#[derive(Debug, Clone)]
struct Rule {
    /// Contexte de gauche, du plus proche au plus lointain.
    left: Vec<Near>,
    letters: Vec<char>,
    right: Vec<Near>,
    phones: Vec<Phone>,
}

/// Règles d'une langue, rangées par première lettre.
#[derive(Debug, Default)]
pub(crate) struct Rules(HashMap<char, Vec<Rule>>);

fn vowel(c: char) -> bool {
    matches!(
        c,
        'a' | 'e' | 'i' | 'o' | 'u' | 'y' | 'à'..='æ' | 'è'..='ï' | 'ò'..='ö' | 'ù'..='ý' | 'œ' | 'ą' | 'ę'
            | 'ÿ' | 'а' | 'е' | 'ё' | 'и' | 'о' | 'у' | 'ы' | 'э' | 'ю' | 'я' | 'ا' | 'أ' | 'إ' | 'آ' | 'ى' | 'ة'
            | '\u{64b}'..='\u{650}' | '\u{5b0}'..='\u{5bb}'
    )
}

fn front(c: char) -> bool {
    matches!(c, 'e' | 'i' | 'y' | 'è'..='ï' | 'ę' | 'ý' | 'ÿ')
}

impl Near {
    fn fits(&self, c: Option<char>) -> bool {
        // L'apostrophe et le trait d'union finissent un mot, sans être des lettres.
        let letter = c.filter(|c| c.is_alphabetic() || in_word_sign(*c));
        match self {
            Self::Edge => letter.is_none(),
            Self::Vowel => letter.is_some_and(vowel),
            Self::Consonant => letter.is_some_and(|c| !vowel(c)),
            Self::Front => letter.is_some_and(front),
            Self::OneOf(all) => c.is_some_and(|c| all.contains(&c)),
            Self::Letter(l) => c == Some(*l),
        }
    }
}

/// Signes qui font partie d'un mot sans être des lettres pour Unicode (voyelles arabes,
/// hébraïques, indiennes).
pub(crate) fn in_word_sign(c: char) -> bool {
    matches!(c, '\u{591}'..='\u{5c7}' | '\u{610}'..='\u{61a}' | '\u{640}'..='\u{65f}' | '\u{670}' | '\u{900}'..='\u{963}')
}

fn context(text: &str) -> Result<Vec<Near>, String> {
    let mut out = Vec::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        out.push(match c {
            '_' => Near::Edge,
            'V' => Near::Vowel,
            'C' => Near::Consonant,
            'F' => Near::Front,
            '{' => {
                let all: Vec<char> = chars.by_ref().take_while(|c| *c != '}').collect();
                if all.is_empty() {
                    return Err("accolades vides".into());
                }
                Near::OneOf(all)
            }
            c => Near::Letter(c),
        });
    }
    Ok(out)
}

impl Rules {
    /// Lit un fichier de règles. `Err` : numéro de la ligne et ce qui ne va pas.
    pub(crate) fn parse(text: &str) -> Result<Self, String> {
        let mut out = Self::default();
        for (n, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let rule = Self::rule(line).map_err(|e| format!("ligne {} : {e}", n + 1))?;
            if let Some(&first) = rule.letters.first() {
                out.0.entry(first).or_default().push(rule);
            }
        }
        Ok(out)
    }

    fn rule(line: &str) -> Result<Rule, String> {
        let shape = || format!("« {line} » n'a pas la forme gauche(lettres)droite = sons");
        let (pattern, sounds) = line.rsplit_once('=').ok_or_else(shape)?;
        let (left, rest) = pattern.trim().split_once('(').ok_or_else(shape)?;
        let (letters, right) = rest.split_once(')').ok_or_else(shape)?;
        if letters.is_empty() {
            return Err(shape());
        }
        let mut left = context(left)?;
        left.reverse();
        Ok(Rule {
            left,
            letters: letters.chars().collect(),
            right: context(right)?,
            phones: Phone::read_all(sounds)?,
        })
    }

    /// Sons du mot `word` (en minuscules), chacun avec la place de la lettre qui le donne. Une
    /// lettre qu'aucune règle ne lit est muette.
    pub(crate) fn read(&self, word: &[char]) -> Vec<(Phone, usize)> {
        let mut out = Vec::new();
        let mut i = 0;
        while i < word.len() {
            let found = self.0.get(&word[i]).and_then(|rules| {
                rules.iter().find(|r| {
                    let end = i + r.letters.len();
                    word.get(i..end) == Some(&r.letters[..])
                        && r.left
                            .iter()
                            .enumerate()
                            .all(|(k, near)| near.fits(i.checked_sub(k + 1).map(|at| word[at])))
                        && r.right
                            .iter()
                            .enumerate()
                            .all(|(k, near)| near.fits(word.get(end + k).copied()))
                })
            });
            match found {
                Some(rule) => {
                    let n = rule.letters.len();
                    let count = rule.phones.len().max(1);
                    out.extend(
                        rule.phones
                            .iter()
                            .enumerate()
                            .map(|(k, p)| (*p, i + k * n / count)),
                    );
                    i += n;
                }
                None => i += 1,
            }
        }
        out
    }
}
