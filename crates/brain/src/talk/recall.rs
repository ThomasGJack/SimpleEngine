//! Souvenirs racontés (phase 163) : ce qu'un PNJ a vécu, vu ou entendu devient une phrase
//! française exacte, placée dans le contexte du modèle comme un fait du lore. La même
//! mise en phrase sert à entraîner le modèle et à le nourrir en jeu.
//!
//! Le modèle choisit ses mots, jamais les faits : [`faithful`] vérifie que la réplique
//! nomme les bons, sinon la phrase du souvenir est dite telle quelle.

use serde::{Deserialize, Serialize};

use super::world::{Turn, fold, stems};

/// Ce qui s'est passé.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    /// Vol.
    Theft,
    /// Agression.
    Assault,
    /// Meurtre.
    Murder,
    /// Mort (accident, maladie, vieillesse).
    Death,
    /// Aide, sauvetage.
    Help,
    /// Cadeau.
    Gift,
    /// Incendie.
    Fire,
    /// Panne de courant.
    Outage,
    /// Autre chose, décrit par le jeu.
    Other,
}

/// Tous les genres.
pub const EVENT_KINDS: [EventKind; 9] = [
    EventKind::Theft,
    EventKind::Assault,
    EventKind::Murder,
    EventKind::Death,
    EventKind::Help,
    EventKind::Gift,
    EventKind::Fire,
    EventKind::Outage,
    EventKind::Other,
];

impl EventKind {
    /// Nom utilisé par les scripts et le MCP (`theft`, `fire`…).
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Theft => "theft",
            Self::Assault => "assault",
            Self::Murder => "murder",
            Self::Death => "death",
            Self::Help => "help",
            Self::Gift => "gift",
            Self::Fire => "fire",
            Self::Outage => "outage",
            Self::Other => "other",
        }
    }

    /// Genre d'après son nom.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        EVENT_KINDS.into_iter().find(|k| k.name() == name)
    }

    /// Mots d'une question qui parlent de ce genre de fait (racines, voir [`stems`]).
    fn topics(self) -> &'static [&'static str] {
        match self {
            Self::Theft => &["vol", "vole", "volee", "voleu", "voler", "derob"],
            Self::Assault => &["agres", "attaq", "frapp", "bagar", "bless"],
            Self::Murder => &["meurt", "tue", "tuer", "assas", "mort", "morte"],
            Self::Death => &["mort", "morte", "deces", "deuil", "enter"],
            Self::Help => &["aide", "aider", "sauve", "secou"],
            Self::Gift => &["cadea", "offer", "donne"],
            Self::Fire => &["incen", "feu", "brule", "flamm"],
            Self::Outage => &["panne", "coura", "elect", "lumie"],
            Self::Other => &[],
        }
    }
}

/// Personne citée dans un souvenir.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Who {
    /// Celui qui raconte.
    Me,
    /// Celui à qui il parle.
    You,
    /// Quelqu'un d'autre.
    Named(String),
    /// Personne ne sait.
    Unknown,
}

/// Comment il le sait.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// Il l'a vécu.
    Lived,
    /// Il l'a vu.
    Seen,
    /// Il l'a entendu.
    Heard,
    /// On le lui a raconté (nom de la personne, vide si oublié).
    Told(String),
}

/// Un souvenir prêt à raconter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recollection {
    /// Genre.
    pub kind: EventKind,
    /// Jours écoulés.
    pub days_ago: u32,
    /// Heure (0 à 23).
    pub hour: u32,
    /// Auteur.
    pub who: Who,
    /// Victime ou bénéficiaire.
    pub victim: Who,
    /// Objet, ou phrase complète pour [`EventKind::Other`].
    pub what: String,
    /// Lieu, avec sa préposition (« à la bijouterie »), ou vide.
    pub place: String,
    /// D'où il le tient.
    pub source: Source,
}

/// Moment, en début de phrase.
#[must_use]
pub fn when(days_ago: u32, hour: u32) -> String {
    let part = match hour {
        5..=11 => "matin",
        12..=17 => "après-midi",
        18..=21 => "soir",
        _ => "nuit",
    };
    match (days_ago, part) {
        (0, "matin") => "Ce matin".into(),
        (0, "après-midi") => "Cet après-midi".into(),
        (0, "soir") => "Ce soir".into(),
        (0, _) => "Cette nuit".into(),
        (1, "nuit") => "La nuit dernière".into(),
        (1, p) => format!("Hier {p}"),
        (n, _) => format!("Il y a {n} jours"),
    }
}

/// « de Bruno », « d'Alma ».
#[must_use]
pub fn of(name: &str) -> String {
    let vowel = fold(name)
        .chars()
        .next()
        .is_some_and(|c| "aeiouyh".contains(c));
    if vowel {
        format!("d'{name}")
    } else {
        format!("de {name}")
    }
}

impl Recollection {
    /// Sujet et verbe : « Ana a volé un collier à Alma », « Ana t'a volé un collier ».
    fn deed(&self, verb: &str, object: &str, dative: bool) -> String {
        let (subject, tu) = match &self.who {
            Who::Me => ("j'", None),
            Who::You => ("tu", Some(true)),
            Who::Named(n) => (n.as_str(), Some(false)),
            Who::Unknown => ("quelqu'un", Some(false)),
        };
        let pronoun = match self.victim {
            Who::Me => "m'",
            Who::You => "t'",
            _ => "",
        };
        let aux = match tu {
            None => "ai",
            Some(true) => "as",
            Some(false) => "a",
        };
        let mut s = match (tu, pronoun) {
            (None, "") => format!("j'{aux} {verb}"),
            (None, p) => format!("je {p}{aux} {verb}"),
            _ => format!("{subject} {pronoun}{aux} {verb}"),
        };
        if !object.is_empty() {
            s.push(' ');
            s.push_str(object);
        }
        if let Who::Named(v) = &self.victim {
            s.push_str(if dative { " à " } else { " " });
            s.push_str(v);
        } else if self.victim == Who::Unknown && !dative {
            s.push_str(" quelqu'un");
        }
        s
    }

    /// Ce qui s'est passé, sans dire comment il le sait.
    #[must_use]
    pub fn fact(&self) -> String {
        let when = when(self.days_ago, self.hour);
        let body = match self.kind {
            EventKind::Theft => self.deed("volé", non_empty(&self.what, "quelque chose"), true),
            EventKind::Gift => self.deed("offert", non_empty(&self.what, "un cadeau"), true),
            EventKind::Assault => self.deed("frappé", "", false),
            EventKind::Murder => self.deed("tué", "", false),
            EventKind::Help => self.deed("aidé", "", false),
            EventKind::Death => match &self.victim {
                Who::Named(n) => format!("nous avons perdu {n}"),
                _ => "quelqu'un nous a quittés".into(),
            },
            EventKind::Fire if self.victim == Who::Me => "ma maison a brûlé".into(),
            EventKind::Fire => "il y a eu un incendie".into(),
            EventKind::Outage => "il y a eu une panne de courant".into(),
            EventKind::Other => lower_first(self.what.trim().trim_end_matches('.')),
        };
        let place = if self.place.is_empty() {
            String::new()
        } else {
            format!(" {}", self.place)
        };
        format!("{when}, {body}{place}.")
    }

    /// Phrase complète : le fait, puis d'où il le tient.
    #[must_use]
    pub fn sentence(&self) -> String {
        let fact = self.fact();
        match &self.source {
            Source::Lived => fact,
            Source::Seen => format!("{fact} Je l'ai vu."),
            Source::Heard => format!("{fact} J'ai tout entendu."),
            Source::Told(n) if n.is_empty() => format!("{fact} On me l'a raconté."),
            Source::Told(n) => format!("{fact} C'est {n} qui me l'a dit."),
        }
    }

    /// Mots propres à ce souvenir : auteur, victime, objet, lieu.
    #[must_use]
    pub fn key_words(&self) -> Vec<String> {
        let mut out = Vec::new();
        for w in [&self.who, &self.victim] {
            if let Who::Named(n) = w {
                out.extend(stems(n));
            }
        }
        if self.kind != EventKind::Other {
            out.extend(stems(&self.what));
        }
        out.extend(stems(&self.place));
        out.sort();
        out.dedup();
        out
    }
}

fn non_empty<'a>(s: &'a str, other: &'a str) -> &'a str {
    if s.is_empty() { other } else { s }
}

fn lower_first(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map(|f| f.to_lowercase().collect::<String>() + c.as_str())
        .unwrap_or_default()
}

/// Racines des questions ouvertes (« quoi de neuf ? », « que s'est-il passé ? »).
const OPEN: [&str; 16] = [
    "neuf", "nouve", "passe", "arriv", "racon", "rumeu", "vu", "enten", "appri", "souvi", "tete",
    "inqui", "trist", "triste", "journ", "dit",
];

/// La question demande-t-elle des nouvelles en général ?
#[must_use]
pub fn is_open_question(question: &str) -> bool {
    let q = fold(question);
    q.split(|c: char| !c.is_alphanumeric())
        .map(|w| w.chars().take(5).collect::<String>())
        .any(|w| OPEN.contains(&w.as_str()))
}

/// Meilleur souvenir pour cette question : celui dont elle parle, sinon le plus important
/// (le premier) si elle demande des nouvelles. Rend son rang.
#[must_use]
pub fn choose(memories: &[Recollection], question: &str, turns: &[Turn]) -> Option<usize> {
    let mut asked = stems(question);
    asked.extend(
        fold(question)
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .map(|w| w.chars().take(5).collect::<String>()),
    );
    if asked.len() <= 4
        && let Some(last) = turns.last()
    {
        // Une relance (« et où ? ») garde le sujet du tour d'avant.
        asked.extend(stems(&last.player));
    }
    let score = |m: &Recollection| {
        let named = m.key_words().iter().filter(|w| asked.contains(w)).count();
        let topic = m.kind.topics().iter().any(|t| asked.iter().any(|a| a == t));
        let other = if m.kind == EventKind::Other {
            stems(&m.what).iter().filter(|w| asked.contains(w)).count()
        } else {
            0
        };
        named * 2 + usize::from(topic) * 3 + other
    };
    let best = memories
        .iter()
        .enumerate()
        .map(|(i, m)| (score(m), i))
        .filter(|(s, _)| *s > 0)
        .max_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)));
    match best {
        Some((_, i)) => Some(i),
        None if !memories.is_empty() && is_open_question(question) => Some(0),
        None => None,
    }
}

/// La réplique dit-elle les bons faits ? Le souvenir y est, mot pour mot : qui, quoi, à qui,
/// où et quand. Le reste (ouverture, ton) est libre.
#[must_use]
pub fn faithful(memory: &Recollection, reply: &str) -> bool {
    let plain = |t: &str| {
        fold(t)
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
    };
    plain(reply).contains(&plain(&memory.fact()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn theft() -> Recollection {
        Recollection {
            kind: EventKind::Theft,
            days_ago: 1,
            hour: 10,
            who: Who::Named("Ana".into()),
            victim: Who::Me,
            what: "un collier".into(),
            place: "à la bijouterie".into(),
            source: Source::Told("Bruno".into()),
        }
    }

    #[test]
    fn sentences_are_exact_french() {
        let mut m = theft();
        assert_eq!(
            m.sentence(),
            "Hier matin, Ana m'a volé un collier à la bijouterie. C'est Bruno qui me l'a dit."
        );
        m.who = Who::You;
        assert_eq!(
            m.fact(),
            "Hier matin, tu m'as volé un collier à la bijouterie."
        );
        m.who = Who::Unknown;
        m.victim = Who::Named("Alma".into());
        m.days_ago = 3;
        m.source = Source::Seen;
        assert_eq!(
            m.sentence(),
            "Il y a 3 jours, quelqu'un a volé un collier à Alma à la bijouterie. Je l'ai vu."
        );
        m.who = Who::Me;
        m.victim = Who::You;
        m.kind = EventKind::Help;
        m.place.clear();
        m.days_ago = 0;
        assert_eq!(m.fact(), "Ce matin, je t'ai aidé.");
        assert_eq!(of("Alma"), "d'Alma");
        assert_eq!(of("Bruno"), "de Bruno");
    }

    #[test]
    fn the_question_picks_the_memory() {
        let fire = Recollection {
            kind: EventKind::Fire,
            victim: Who::Unknown,
            who: Who::Unknown,
            what: String::new(),
            place: "au moulin".into(),
            ..theft()
        };
        let all = [theft(), fire];
        assert_eq!(choose(&all, "Quoi de neuf ?", &[]), Some(0));
        assert_eq!(choose(&all, "Tu as vu l'incendie ?", &[]), Some(1));
        assert_eq!(choose(&all, "Que sais-tu sur Ana ?", &[]), Some(0));
        assert_eq!(choose(&all, "Combien coûte une épée ?", &[]), None);
        assert_eq!(choose(&[], "Quoi de neuf ?", &[]), None);
    }

    #[test]
    fn wrong_facts_are_noticed() {
        let m = theft();
        assert!(faithful(
            &m,
            "Hmpf. Hier matin, Ana m'a volé un collier à la bijouterie !"
        ));
        assert!(!faithful(
            &m,
            "Hier matin, Bruno m'a volé un collier à la bijouterie !"
        ));
        assert!(!faithful(&m, "Bien sûr !"));
    }
}
