//! Ancrage sur le monde : fiche du PNJ, faits du lore, quêtes et marchandises. Au moment
//! de répondre, on choisit les faits utiles à la question et on les place dans le contexte
//! du modèle : il recopie ce qui est vrai au lieu de l'inventer.

use serde::{Deserialize, Serialize};

use super::recall::{Recollection, choose};
use super::tokenizer::{Special, Tokenizer};

/// Fiche d'un PNJ qui parle.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Persona {
    /// Nom affiché.
    pub name: String,
    /// Métier ou rôle (« forgeron »).
    pub role: String,
    /// Lieu de vie (« Valbrume »).
    pub home: String,
    /// Traits de caractère (« bourru », « honnête »).
    pub traits: Vec<String>,
    /// Marchandises vendues.
    pub shop: Vec<ShopItem>,
    /// Quêtes que ce PNJ peut proposer (identifiants de [`QuestInfo`]).
    pub quests: Vec<String>,
    /// Mots que le PNJ ne doit jamais dire.
    pub banned_words: Vec<String>,
    /// Longueur maximale d'une réplique, en jetons.
    pub max_tokens: usize,
}

/// Article vendu.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShopItem {
    /// Nom (« épée »).
    pub item: String,
    /// Prix en pièces.
    pub price: u32,
}

/// Fait du lore.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LoreFact {
    /// Identifiant stable.
    pub id: String,
    /// Phrase vraie dans le monde du jeu.
    pub text: String,
}

/// Quête connue du modèle.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QuestInfo {
    /// Identifiant (celui du système de quêtes).
    pub id: String,
    /// Titre.
    pub title: String,
    /// Résumé en une phrase.
    pub summary: String,
}

/// Ce que le modèle sait du monde au moment de répondre.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TalkWorld {
    /// Faits du lore.
    pub lore: Vec<LoreFact>,
    /// Quêtes existantes.
    pub quests: Vec<QuestInfo>,
    /// Souvenirs du PNJ, le plus important d'abord (phase 163).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub memories: Vec<Recollection>,
}

/// Dernier échange gardé en mémoire courte.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Turn {
    /// Ce qu'a dit le joueur.
    pub player: String,
    /// Ce qu'a répondu le PNJ.
    pub npc: String,
}

/// Intention de jeu proposée par le modèle (le serveur décide ensuite).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Intent {
    /// Simple conversation.
    Aucune,
    /// Proposer (ou confirmer) une quête.
    DonnerQuete {
        /// Quête.
        quete: String,
    },
    /// Vendre un article.
    Vendre {
        /// Article.
        objet: String,
    },
    /// Refuser (insulte, demande impossible).
    Refuser,
}

impl Intent {
    /// Forme texte apprise par le modèle (« donner_quete lame_perdue »).
    #[must_use]
    pub fn as_text(&self) -> String {
        match self {
            Self::Aucune => "aucune".into(),
            Self::DonnerQuete { quete } => format!("donner_quete {quete}"),
            Self::Vendre { objet } => format!("vendre {objet}"),
            Self::Refuser => "refuser".into(),
        }
    }
}

/// Intentions possibles pour ce PNJ (le modèle ne peut choisir qu'entre elles).
#[must_use]
pub fn candidates(persona: &Persona, world: &TalkWorld) -> Vec<Intent> {
    let mut out = vec![Intent::Aucune, Intent::Refuser];
    for q in &persona.quests {
        if world.quests.iter().any(|w| &w.id == q) {
            out.push(Intent::DonnerQuete { quete: q.clone() });
        }
    }
    for s in &persona.shop {
        out.push(Intent::Vendre {
            objet: s.item.clone(),
        });
    }
    out
}

const STOP: [&str; 40] = [
    "le", "la", "les", "un", "une", "des", "de", "du", "et", "est", "tu", "toi", "te", "je", "moi",
    "me", "il", "elle", "on", "nous", "vous", "que", "qui", "quoi", "ce", "ca", "cet", "cette",
    "dans", "sur", "pour", "par", "avec", "au", "aux", "en", "y", "a", "ou", "ne",
];

/// Minuscules sans accents (comparaisons tolérantes).
#[must_use]
pub fn fold(text: &str) -> String {
    text.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'à' | 'â' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' => 'i',
            'ô' | 'ö' => 'o',
            'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            'œ' => 'o',
            c => c,
        })
        .collect()
}

/// Racines des mots porteurs de sens (5 premières lettres, mots vides retirés).
#[must_use]
pub fn stems(text: &str) -> Vec<String> {
    let mut out: Vec<String> = fold(text)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 3 && !STOP.contains(w))
        .map(|w| w.chars().take(5).collect())
        .collect();
    out.sort();
    out.dedup();
    out
}

/// Faits les plus proches de la question (au plus `k`, par mots partagés, ordre stable).
/// Les faits sans aucun mot commun ne sont pas retenus.
#[must_use]
pub fn retrieve<'a>(
    world: &'a TalkWorld,
    question: &str,
    memory: &[Turn],
    k: usize,
) -> Vec<&'a LoreFact> {
    let mut q = stems(question);
    if let Some(last) = memory.last() {
        // Une relance (« et où c'est ? ») reprend le sujet du tour d'avant.
        q.extend(stems(&last.player));
    }
    let mut scored: Vec<(usize, usize, &LoreFact)> = world
        .lore
        .iter()
        .enumerate()
        .map(|(i, f)| {
            let fs = stems(&f.text);
            (fs.iter().filter(|s| q.contains(s)).count(), i, f)
        })
        .filter(|&(n, _, _)| n > 0)
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    scored.into_iter().take(k).map(|(_, _, f)| f).collect()
}

/// Contexte d'ancrage, en texte (pour l'affichage et les journaux).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Grounding {
    /// Phrase de la fiche.
    pub fiche: String,
    /// Faits retenus.
    pub lore: Vec<String>,
    /// Quêtes proposables : `(identifiant, texte)`.
    pub quests: Vec<(String, String)>,
    /// Mémoire courte.
    pub memory: Option<String>,
}

/// Construit l'ancrage pour une question.
#[must_use]
pub fn ground(persona: &Persona, world: &TalkWorld, question: &str, memory: &[Turn]) -> Grounding {
    let mut fiche = format!(
        "Je suis {}, {} de {}.",
        persona.name, persona.role, persona.home
    );
    if !persona.traits.is_empty() {
        fiche.push_str(&format!(" Caractère : {}.", persona.traits.join(", ")));
    }
    if !persona.shop.is_empty() {
        let items: Vec<String> = persona
            .shop
            .iter()
            .map(|s| format!("{} {} pièces", s.item, s.price))
            .collect();
        fiche.push_str(&format!(" Je vends : {}.", items.join(", ")));
    }
    // Un souvenir qui répond à la question suffit : le modèle n'a que lui à raconter.
    let lore = match choose(&world.memories, question, memory) {
        Some(i) => vec![world.memories[i].sentence()],
        None => retrieve(world, question, memory, 3)
            .into_iter()
            .map(|f| f.text.clone())
            .collect(),
    };
    let quests = persona
        .quests
        .iter()
        .filter_map(|id| world.quests.iter().find(|q| &q.id == id))
        .map(|q| (q.id.clone(), format!("{} : {}", q.title, q.summary)))
        .collect();
    let memory = memory
        .last()
        .map(|t| format!("Le joueur a dit : {} J'ai répondu : {}", t.player, t.npc));
    Grounding {
        fiche,
        lore,
        quests,
        memory,
    }
}

/// Jetons du contexte, jusqu'au jeton `<pnj>` inclus (la réponse suit).
#[must_use]
pub fn prompt_tokens(tok: &Tokenizer, g: &Grounding, question: &str) -> Vec<u32> {
    let mut out = vec![Special::Bos.id(), Special::Fiche.id()];
    out.extend(tok.encode(&g.fiche));
    for f in &g.lore {
        out.push(Special::Lore.id());
        out.extend(tok.encode(f));
    }
    for (id, text) in &g.quests {
        out.push(Special::Quete.id());
        out.extend(tok.encode(&format!("[{id}] {text}")));
    }
    if let Some(m) = &g.memory {
        out.push(Special::Memoire.id());
        out.extend(tok.encode(m));
    }
    out.push(Special::FinContexte.id());
    out.push(Special::Joueur.id());
    out.extend(tok.encode(question));
    out.push(Special::Pnj.id());
    out
}

/// Séquence d'entraînement complète : contexte, réponse, intention.
#[must_use]
pub fn example_tokens(
    tok: &Tokenizer,
    g: &Grounding,
    question: &str,
    answer: &str,
    intent: &Intent,
) -> (Vec<u32>, usize) {
    let mut t = prompt_tokens(tok, g, question);
    let from = t.len();
    t.extend(tok.encode(answer));
    t.push(Special::Intention.id());
    t.extend(tok.encode(&intent.as_text()));
    t.push(Special::Eos.id());
    (t, from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retrieves_relevant_facts_only() {
        let world = TalkWorld {
            lore: vec![
                LoreFact {
                    id: "moulin".into(),
                    text: "Le moulin de Corbeval est au nord du village.".into(),
                },
                LoreFact {
                    id: "mine".into(),
                    text: "La mine d'argent est fermée depuis l'hiver.".into(),
                },
            ],
            ..TalkWorld::default()
        };
        let got = retrieve(&world, "Où se trouve le moulin ?", &[], 3);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].id, "moulin");
        assert!(retrieve(&world, "Parle-moi des dragons", &[], 3).is_empty());
        // Relance : le sujet vient du tour précédent.
        let mem = [Turn {
            player: "Et la mine ?".into(),
            npc: "Fermée.".into(),
        }];
        assert_eq!(retrieve(&world, "Depuis quand ?", &mem, 3)[0].id, "mine");
        assert_eq!(fold("Épée ÇA"), "epee ca");
    }
}
