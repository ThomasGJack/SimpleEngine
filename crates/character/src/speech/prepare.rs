//! Avant les règles de lecture : les caractères chinois et japonais deviennent des sons écrits, et
//! la voyelle sous-entendue du hindi apparaît.

use std::collections::HashMap;
use std::sync::LazyLock;

use super::language::Language;

/// Mot à lire : ses lettres, et la place dans le texte d'origine du signe dont chacune vient.
#[derive(Debug, Clone, Default)]
pub(super) struct Word {
    pub letters: Vec<char>,
    pub at: Vec<usize>,
}

impl Word {
    fn push(&mut self, c: char, at: usize) {
        self.letters.push(c);
        self.at.push(at);
    }
}

static HANZI: LazyLock<HashMap<char, &'static str>> = LazyLock::new(|| {
    include_str!("hanzi.txt")
        .lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| l.split_once(' '))
        .flat_map(|(syllable, all)| all.chars().map(move |c| (c, syllable)))
        .collect()
});

/// Lecture chinoise, puis lectures japonaises.
static KANJI: LazyLock<HashMap<char, Vec<&'static str>>> = LazyLock::new(|| {
    include_str!("kanji.txt")
        .lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| {
            let mut parts = l.split(' ');
            Some((parts.next()?.chars().next()?, parts.collect()))
        })
        .collect()
});

fn ideogram(c: char) -> bool {
    ('\u{4e00}'..='\u{9fff}').contains(&c) || c == '々'
}

fn hiragana(c: char) -> bool {
    ('\u{3041}'..='\u{3096}').contains(&c)
}

fn to_hiragana(c: char) -> char {
    if ('\u{30a1}'..='\u{30f6}').contains(&c) {
        char::from_u32(c as u32 - 0x60).unwrap_or(c)
    } else {
        c
    }
}

/// Lettre latine sans son accent de ton (pinyin).
fn toneless(c: char) -> char {
    match c {
        'ā' | 'á' | 'ǎ' | 'à' => 'a',
        'ē' | 'é' | 'ě' | 'è' => 'e',
        'ī' | 'í' | 'ǐ' | 'ì' => 'i',
        'ō' | 'ó' | 'ǒ' | 'ò' => 'o',
        'ū' | 'ú' | 'ǔ' | 'ù' => 'u',
        'ü' | 'ǖ' | 'ǘ' | 'ǚ' | 'ǜ' => 'v',
        c => c,
    }
}

/// Un caractère, une syllabe, un mot : le chinois n'a pas besoin de plus pour les lèvres.
fn chinese(word: &Word) -> Vec<Word> {
    let mut out = Vec::new();
    let mut latin = Word::default();
    for (&c, &at) in word.letters.iter().zip(&word.at) {
        if let Some(syllable) = HANZI.get(&c) {
            if !latin.letters.is_empty() {
                out.push(std::mem::take(&mut latin));
            }
            out.push(Word {
                letters: syllable.chars().collect(),
                at: vec![at; syllable.len()],
            });
        } else {
            latin.push(toneless(c), at);
        }
    }
    if !latin.letters.is_empty() {
        out.push(latin);
    }
    out
}

/// Voyelle de la même colonne que `c`, pour la barre d'allongement.
fn column(c: char) -> char {
    const COLUMNS: [(&str, char); 5] = [
        ("あかがさざただなはばぱまやらわゃぁ", 'あ'),
        ("いきぎしじちぢにひびぴみりぃ", 'い'),
        ("うくぐすずつづぬふぶぷむゆるゅぅ", 'う'),
        ("えけげせぜてでねへべぺめれぇ", 'え'),
        ("おこごそぞとどのほぼぽもよろをょぉ", 'お'),
    ];
    COLUMNS
        .iter()
        .find(|(all, _)| all.contains(c))
        .map_or('あ', |(_, v)| *v)
}

/// Lecture d'un kanji : chinoise entre deux kanji, japonaise devant des kana ou tout seul. Une
/// lecture donnée entre parenthèses après le mot, « 漢字(かんじ) », l'emporte (voir [`furigana`]).
fn kanji(letters: &[char], i: usize) -> Vec<char> {
    let c = if letters[i] == '々' && i > 0 {
        letters[i - 1]
    } else {
        letters[i]
    };
    let Some(readings) = KANJI.get(&c) else {
        return vec!['あ'];
    };
    let compound =
        (i > 0 && ideogram(letters[i - 1])) || letters.get(i + 1).is_some_and(|c| ideogram(*c));
    let native = &readings[1..];
    let next = letters.get(i + 1).copied().filter(|c| hiragana(*c));
    if compound || native.is_empty() {
        return readings[0].chars().map(to_hiragana).collect();
    }
    // La fin du mot qui suit en kana (« 食べ ») choisit la lecture et n'est pas répétée.
    for reading in native {
        let all: Vec<char> = reading.chars().collect();
        if let Some(k) = next.and_then(|n| (1..all.len()).find(|&k| all[k] == n)) {
            return all[..k].to_vec();
        }
    }
    let all: Vec<char> = native[0].chars().collect();
    let conjugated = next.is_some_and(|n| all.len() > 1 && !"はがをにでともへのか".contains(n));
    all[..all.len() - usize::from(conjugated)].to_vec()
}

fn japanese(word: &Word) -> Vec<Word> {
    let mut out = Word::default();
    for (i, (&c, &at)) in word.letters.iter().zip(&word.at).enumerate() {
        if ideogram(c) {
            for k in kanji(&word.letters, i) {
                out.push(k, at);
            }
        } else if c == 'ー' {
            let v = out.letters.last().map_or('あ', |c| column(*c));
            out.push(v, at);
        } else {
            out.push(to_hiragana(c), at);
        }
    }
    vec![out]
}

/// Remplace « 漢字(かんじ) » par « かんじ » : la lecture que l'auteur a donnée. Rend les signes du
/// texte avec leur place d'origine.
pub(super) fn furigana(text: &[(usize, char)]) -> Vec<(usize, char)> {
    let mut out: Vec<(usize, char)> = Vec::with_capacity(text.len());
    let mut i = 0;
    while i < text.len() {
        let open = matches!(text[i].1, '(' | '（') && out.last().is_some_and(|(_, c)| ideogram(*c));
        let close = open
            .then(|| (i + 1..text.len()).find(|&k| matches!(text[k].1, ')' | '）')))
            .flatten();
        if let Some(end) = close {
            let reading = &text[i + 1..end];
            if !reading.is_empty()
                && reading
                    .iter()
                    .all(|(_, c)| hiragana(to_hiragana(*c)) || *c == 'ー')
            {
                while out.last().is_some_and(|(_, c)| ideogram(*c)) {
                    out.pop();
                }
                out.extend_from_slice(reading);
                i = end + 1;
                continue;
            }
        }
        out.push(text[i]);
        i += 1;
    }
    out
}

/// Ajoute la voyelle sous-entendue après une consonne hindie sans signe voyelle, sauf à la fin du
/// mot et entre deux syllabes ouvertes (« लड़का » : laṛkā).
fn hindi(word: &Word) -> Vec<Word> {
    let letter =
        |c: char| ('\u{915}'..='\u{939}').contains(&c) || ('\u{958}'..='\u{95f}').contains(&c);
    let mut out = Word::default();
    let mut added = Vec::new();
    let mut i = 0;
    while i < word.letters.len() {
        let c = word.letters[i];
        out.push(c, word.at[i]);
        if letter(c) {
            if word.letters.get(i + 1) == Some(&'\u{93c}') {
                i += 1;
                out.push('\u{93c}', word.at[i]);
            }
            let next = word.letters.get(i + 1).copied();
            // Un signe voyelle, un « virama » ou la fin du mot : rien à ajouter.
            if next.is_some_and(|n| !('\u{93e}'..='\u{94d}').contains(&n)) {
                added.push(out.letters.len());
                out.push('a', word.at[i]);
            }
        }
        i += 1;
    }
    // Règle d'Ohala : de droite à gauche, la voyelle sous-entendue tombe entre voyelle + consonne
    // et consonne + voyelle.
    let vowel = |c: char| {
        c == 'a' || ('\u{904}'..='\u{914}').contains(&c) || ('\u{93e}'..='\u{94c}').contains(&c)
    };
    for &k in added.iter().rev() {
        let before = k >= 2 && vowel(out.letters[k - 2]);
        let after = out.letters.get(k + 2).is_some_and(|c| vowel(*c)) && letter(out.letters[k + 1]);
        if before && after {
            out.letters.remove(k);
            out.at.remove(k);
        }
    }
    vec![out]
}

/// Mots à donner aux règles de `language` pour un mot du texte (en minuscules).
pub(super) fn prepare(language: Language, word: Word) -> Vec<Word> {
    match language {
        Language::Chinese => chinese(&word),
        Language::Japanese => japanese(&word),
        Language::Hindi => hindi(&word),
        _ => vec![word],
    }
}
