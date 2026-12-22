//! Tokeniseur maison : BPE sur octets, entraîné sur le français et le vocabulaire du jeu.
//!
//! - Base : 256 octets (tout texte UTF-8 s'encode, même un mot jamais vu) + jetons spéciaux.
//! - Pré-découpage façon « mots » : une espace facultative suivie d'une suite de lettres ou
//!   de chiffres, ou un signe isolé. Les fusions ne traversent jamais deux mots.
//! - Entraînement déterministe : à fréquence égale, la paire de plus petits numéros gagne.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

/// Jetons spéciaux, dans l'ordre de leurs numéros (0, 1, 2…).
pub const SPECIALS: [&str; 12] = [
    "<pad>",
    "<bos>",
    "<eos>",
    "<fiche>",
    "<lore>",
    "<quete>",
    "<memoire>",
    "<joueur>",
    "<pnj>",
    "<intention>",
    "<fin_contexte>",
    "<inconnu>",
];

/// Numéro d'un jeton spécial.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum Special {
    /// Remplissage.
    Pad = 0,
    /// Début de séquence.
    Bos = 1,
    /// Fin de réplique.
    Eos = 2,
    /// Fiche du PNJ (nom, métier, caractère).
    Fiche = 3,
    /// Fait du lore.
    Lore = 4,
    /// Quête proposable.
    Quete = 5,
    /// Mémoire courte de la conversation.
    Memoire = 6,
    /// Réplique du joueur.
    Joueur = 7,
    /// Réplique du PNJ.
    Pnj = 8,
    /// Intention de jeu proposée (JSON court).
    Intention = 9,
    /// Fin du contexte d'ancrage.
    FinContexte = 10,
    /// Réservé.
    Inconnu = 11,
}

impl Special {
    /// Numéro du jeton.
    #[must_use]
    pub fn id(self) -> u32 {
        self as u32
    }
}

/// Premier numéro des octets.
pub const BYTE_BASE: u32 = SPECIALS.len() as u32;

/// Tokeniseur BPE (fusions apprises).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Tokenizer {
    /// Fusions dans l'ordre d'apprentissage : `(gauche, droite)` → jeton `BYTE_BASE + 256 + i`.
    pub merges: Vec<(u32, u32)>,
    #[serde(skip)]
    ranks: HashMap<(u32, u32), u32>,
    #[serde(skip)]
    pieces: Vec<Vec<u8>>,
}

impl PartialEq for Tokenizer {
    fn eq(&self, other: &Self) -> bool {
        self.merges == other.merges
    }
}

impl Default for Tokenizer {
    fn default() -> Self {
        Self::from_merges(Vec::new())
    }
}

/// Découpe un texte en « mots » (voir l'en-tête du module).
#[must_use]
pub fn pre_split(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if c == ' ' {
            // L'espace s'accroche au mot qui suit, s'il y en a un.
            if let Some(&(_, n)) = chars.peek()
                && n.is_alphanumeric()
            {
                continue;
            }
            out.push(&text[start..i + 1]);
            start = i + 1;
        } else if c.is_alphanumeric() {
            while let Some(&(_, n)) = chars.peek() {
                if n.is_alphanumeric() {
                    chars.next();
                } else {
                    break;
                }
            }
            let end = chars.peek().map_or(text.len(), |&(j, _)| j);
            out.push(&text[start..end]);
            start = end;
        } else {
            let end = i + c.len_utf8();
            out.push(&text[start..end]);
            start = end;
        }
    }
    out
}

/// Longueur maximale du texte d'un jeton (octets). Un fichier abîmé où chaque fusion double la
/// précédente remplirait sinon la mémoire.
const MAX_PIECE: usize = 1024;

impl Tokenizer {
    /// Tokeniseur à partir de fusions connues (chargement d'un fichier).
    #[must_use]
    pub fn from_merges(merges: Vec<(u32, u32)>) -> Self {
        let mut tok = Self {
            merges,
            ranks: HashMap::new(),
            pieces: Vec::new(),
        };
        tok.rebuild();
        tok
    }

    /// Reconstruit les tables dérivées (après désérialisation).
    pub fn rebuild(&mut self) {
        self.ranks = self
            .merges
            .iter()
            .enumerate()
            .map(|(i, &p)| (p, i as u32))
            .collect();
        let mut pieces: Vec<Vec<u8>> = SPECIALS.iter().map(|s| s.as_bytes().to_vec()).collect();
        pieces.extend((0..=255u8).map(|b| vec![b]));
        for &(a, b) in &self.merges {
            let part = |id: u32| pieces.get(id as usize).map_or(&[][..], Vec::as_slice);
            let mut p = [part(a), part(b)].concat();
            p.truncate(MAX_PIECE);
            pieces.push(p);
        }
        self.pieces = pieces;
    }

    /// Taille du vocabulaire (spéciaux + octets + fusions).
    #[must_use]
    pub fn vocab_size(&self) -> usize {
        BYTE_BASE as usize + 256 + self.merges.len()
    }

    /// Apprend jusqu'à `vocab_size` jetons sur un corpus. Déterministe.
    #[must_use]
    pub fn train<'a>(corpus: impl IntoIterator<Item = &'a str>, vocab_size: usize) -> Self {
        // Fréquence de chaque mot, puis mots en suites de jetons.
        let mut freq: HashMap<&str, u64> = HashMap::new();
        for text in corpus {
            for w in pre_split(text) {
                *freq.entry(w).or_insert(0) += 1;
            }
        }
        let mut words: Vec<(Vec<u32>, u64)> = freq
            .into_iter()
            .map(|(w, n)| (w.bytes().map(|b| BYTE_BASE + u32::from(b)).collect(), n))
            .collect();
        words.sort();
        let target = vocab_size.saturating_sub(BYTE_BASE as usize + 256);
        let mut merges = Vec::with_capacity(target);
        while merges.len() < target {
            let mut pairs: HashMap<(u32, u32), u64> = HashMap::new();
            for (w, n) in &words {
                for p in w.windows(2) {
                    *pairs.entry((p[0], p[1])).or_insert(0) += n;
                }
            }
            let best = pairs
                .into_iter()
                .filter(|&(_, n)| n >= 2)
                .max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(&a.0)));
            let Some(((a, b), _)) = best else { break };
            let new = BYTE_BASE + 256 + merges.len() as u32;
            merges.push((a, b));
            for (w, _) in &mut words {
                merge_in(w, a, b, new);
            }
        }
        Self::from_merges(merges)
    }

    /// Encode un texte (sans jetons spéciaux).
    #[must_use]
    pub fn encode(&self, text: &str) -> Vec<u32> {
        let mut out = Vec::new();
        for w in pre_split(text) {
            self.encode_word(w, &mut out);
        }
        out
    }

    fn encode_word(&self, w: &str, out: &mut Vec<u32>) {
        let mut ids: Vec<u32> = w.bytes().map(|b| BYTE_BASE + u32::from(b)).collect();
        loop {
            let best = ids
                .windows(2)
                .filter_map(|p| self.ranks.get(&(p[0], p[1])).copied())
                .min();
            let Some(rank) = best else { break };
            let (a, b) = self.merges[rank as usize];
            merge_in(&mut ids, a, b, BYTE_BASE + 256 + rank);
        }
        out.extend(ids);
    }

    /// Texte d'un jeton (spéciaux compris, sous leur forme `<nom>`).
    #[must_use]
    pub fn piece(&self, id: u32) -> &[u8] {
        self.pieces.get(id as usize).map_or(&[], Vec::as_slice)
    }

    /// Décode des jetons en texte ; les jetons spéciaux sont ignorés.
    #[must_use]
    pub fn decode(&self, ids: &[u32]) -> String {
        let mut bytes = Vec::new();
        for &id in ids {
            if id >= BYTE_BASE {
                bytes.extend_from_slice(self.piece(id));
            }
        }
        String::from_utf8_lossy(&bytes).into_owned()
    }
}

fn merge_in(w: &mut Vec<u32>, a: u32, b: u32, new: u32) {
    if w.len() < 2 {
        return;
    }
    let mut out = 0;
    let mut i = 0;
    while i < w.len() {
        if i + 1 < w.len() && w[i] == a && w[i + 1] == b {
            w[out] = new;
            i += 2;
        } else {
            w[out] = w[i];
            i += 1;
        }
        out += 1;
    }
    w.truncate(out);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pre_split_keeps_space_with_word() {
        assert_eq!(
            pre_split("Bonjour, forgeron ! Épée à 12 pièces."),
            vec![
                "Bonjour",
                ",",
                " forgeron",
                " ",
                "!",
                " Épée",
                " à",
                " 12",
                " pièces",
                "."
            ]
        );
    }

    #[test]
    fn round_trip_and_compression() {
        let corpus = [
            "Bonjour voyageur, je suis le forgeron du village.",
            "Le forgeron vend des épées et des haches.",
            "Une épée coûte douze pièces au village.",
        ];
        let tok = Tokenizer::train(corpus.iter().copied(), 400);
        assert!(tok.vocab_size() > BYTE_BASE as usize + 256);
        for text in corpus {
            let ids = tok.encode(text);
            assert_eq!(tok.decode(&ids), text);
            assert!(ids.len() < text.len(), "{} jetons pour {text}", ids.len());
        }
        // Mot jamais vu, emoji : encodable quand même (octets).
        let odd = "Zébulon 🛡️ arrive";
        assert_eq!(tok.decode(&tok.encode(odd)), odd);
        // Déterministe et rechargeable.
        let again = Tokenizer::train(corpus.iter().copied(), 400);
        assert_eq!(tok, again);
        let json = serde_json::to_string(&tok).unwrap_or_default();
        let mut back: Tokenizer = serde_json::from_str(&json).unwrap_or_default();
        back.rebuild();
        assert_eq!(back.encode(corpus[0]), tok.encode(corpus[0]));
    }
}
