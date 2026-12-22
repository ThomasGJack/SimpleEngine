//! Modération du chat (phase 41) : limite de messages, filtre automatique, file d'examen
//! pour l'IA, signalements des joueurs.
//!
//! Le filtre local est rapide et déterministe (insultes, menaces, liens, majuscules,
//! répétitions). Ce qu'il ne sait pas trancher part dans une **file d'examen** que l'IA
//! (Claude, via MCP : `moderation_queue`, `moderation_decide`) lit et tranche : rien,
//! avertir, rendre muet, bannir. C'est la « modération IA » sans chat IA intégré : le
//! moteur reste piloté par un client MCP externe (décision « client MCP externe »).

use std::collections::{HashMap, VecDeque};

use serde::{Deserialize, Serialize};

/// Réglages (section `[moderation]` d'`admin.toml`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct ModerationSettings {
    /// Messages autorisés par fenêtre.
    pub messages_per_window: u32,
    /// Fenêtre de la limite (s).
    pub window_seconds: f64,
    /// Longueur maximale d'un message.
    pub max_length: usize,
    /// Mots refusés (en plus de la liste intégrée), en minuscules.
    pub blocked_words: Vec<String>,
    /// Mots qui envoient le message en examen (sans le bloquer).
    pub review_words: Vec<String>,
    /// Refuser les liens (http://, www.).
    pub block_links: bool,
}

impl Default for ModerationSettings {
    fn default() -> Self {
        Self {
            messages_per_window: 5,
            window_seconds: 10.0,
            max_length: 300,
            blocked_words: Vec::new(),
            review_words: Vec::new(),
            block_links: true,
        }
    }
}

/// Insultes et menaces refusées d'office (forme normalisée, sans accents).
const BUILTIN_BLOCKED: &[&str] = &[
    "connard",
    "connasse",
    "encule",
    "salope",
    "pute",
    "nique ta",
    "ntm",
    "fdp",
    "fils de pute",
    "batard",
    "pd",
    "suicide toi",
    "va te pendre",
    "je vais te tuer",
    "kill yourself",
    "kys",
    "fuck you",
    "motherfucker",
    "retard",
    "nigger",
    "faggot",
];
/// Mots qui méritent un examen par l'IA.
const BUILTIN_REVIEW: &[&str] = &[
    "idiot",
    "debile",
    "nul",
    "noob",
    "ta gueule",
    "tg",
    "ferme la",
    "stupid",
    "loser",
    "triche",
    "cheat",
    "hack",
    "adresse",
    "telephone",
    "argent reel",
    "paypal",
];

/// Verdict sur un message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatVerdict {
    /// Diffusé.
    Allowed,
    /// Diffusé, mais envoyé à l'examen de l'IA.
    Review {
        /// Pourquoi.
        reason: String,
    },
    /// Refusé : trop de messages.
    RateLimited {
        /// Secondes avant de pouvoir réécrire.
        retry_in: u32,
    },
    /// Refusé : contenu interdit.
    Blocked {
        /// Pourquoi.
        reason: String,
    },
    /// Refusé : le joueur est muet.
    Muted {
        /// Texte de la sanction.
        message: String,
    },
}

/// Message gardé pour l'examen, le journal ou l'export RGPD.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ChatRecord {
    /// Numéro.
    pub id: u64,
    /// Heure (secondes Unix).
    pub at: i64,
    /// Auteur.
    pub player: String,
    /// Texte.
    pub text: String,
    /// Verdict.
    pub verdict: ChatVerdict,
    /// Décision prise par l'IA / un modérateur après examen.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decision: Option<String>,
}

/// Signalement d'un joueur par un autre.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Report {
    /// Numéro.
    pub id: u64,
    /// Heure (secondes Unix).
    pub at: i64,
    /// Auteur du signalement.
    pub reporter: String,
    /// Joueur signalé.
    pub target: String,
    /// Raison.
    pub reason: String,
    /// Derniers messages du joueur signalé (contexte pour l'IA).
    pub context: Vec<String>,
    /// Décision (`None` = en attente).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decision: Option<String>,
}

/// Normalise : minuscules, sans accents, ponctuation → espaces, lettres répétées réduites
/// (« coooonnard » → « connard ») et chiffres « leet » (« c0nn4rd »).
#[must_use]
pub fn normalize(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut last = ' ';
    for c in text.to_lowercase().chars() {
        let c = match c {
            'à' | 'â' | 'ä' | '4' | '@' => 'a',
            'é' | 'è' | 'ê' | 'ë' | '3' => 'e',
            'î' | 'ï' | '1' | '!' => 'i',
            'ô' | 'ö' | '0' => 'o',
            'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            '$' | '5' => 's',
            c if c.is_alphanumeric() => c,
            _ => ' ',
        };
        if c == last && c != ' ' && out.ends_with(c) && out.chars().rev().nth(1) == Some(c) {
            continue; // garde au plus deux lettres identiques de suite
        }
        if c == ' ' && last == ' ' {
            continue;
        }
        out.push(c);
        last = c;
    }
    out.trim().to_owned()
}

fn contains_word(haystack: &str, word: &str) -> bool {
    let padded = format!(" {haystack} ");
    let word = normalize(word);
    !word.is_empty()
        && (padded.contains(&format!(" {word} "))
            || (word.contains(' ') && haystack.contains(&word)))
}

/// Signalements acceptés par joueur sur [`REPORT_WINDOW`] secondes.
const REPORTS_PER_WINDOW: usize = 5;
/// Fenêtre de la limite des signalements (s).
const REPORT_WINDOW: i64 = 300;
/// Signalements gardés ; au-delà, les plus anciens sont oubliés, traités d'abord.
const MAX_REPORTS: usize = 2000;

/// Modération du chat.
#[derive(Debug)]
pub struct ChatModerator {
    /// Réglages.
    pub settings: ModerationSettings,
    recent: HashMap<String, VecDeque<f64>>,
    log: VecDeque<ChatRecord>,
    reports: Vec<Report>,
    next_id: u64,
}

impl ChatModerator {
    /// Modération avec ces réglages.
    #[must_use]
    pub fn new(settings: ModerationSettings) -> Self {
        Self {
            settings,
            recent: HashMap::new(),
            log: VecDeque::new(),
            reports: Vec::new(),
            next_id: 1,
        }
    }

    /// Analyse le contenu seul (sans limite de débit).
    #[must_use]
    pub fn classify(&self, text: &str) -> ChatVerdict {
        let norm = normalize(text);
        if text.chars().count() > self.settings.max_length {
            return ChatVerdict::Blocked {
                reason: format!(
                    "message trop long (max {} caractères)",
                    self.settings.max_length
                ),
            };
        }
        let blocked = BUILTIN_BLOCKED
            .iter()
            .map(|w| (*w).to_owned())
            .chain(self.settings.blocked_words.iter().cloned())
            .find(|w| contains_word(&norm, w));
        if let Some(word) = blocked {
            return ChatVerdict::Blocked {
                reason: format!("langage interdit (« {word} »)"),
            };
        }
        let lower = text.to_lowercase();
        if self.settings.block_links
            && (lower.contains("http://")
                || lower.contains("https://")
                || lower.contains("www.")
                || lower.contains("discord.gg/"))
        {
            return ChatVerdict::Blocked {
                reason: "liens interdits dans le chat".into(),
            };
        }
        let review = BUILTIN_REVIEW
            .iter()
            .map(|w| (*w).to_owned())
            .chain(self.settings.review_words.iter().cloned())
            .find(|w| contains_word(&norm, w));
        if let Some(word) = review {
            return ChatVerdict::Review {
                reason: format!("mot à vérifier (« {word} »)"),
            };
        }
        let letters: Vec<char> = text.chars().filter(|c| c.is_alphabetic()).collect();
        let upper = letters.iter().filter(|c| c.is_uppercase()).count();
        if letters.len() >= 12 && upper * 10 >= letters.len() * 8 {
            return ChatVerdict::Review {
                reason: "message en majuscules (cri)".into(),
            };
        }
        ChatVerdict::Allowed
    }

    /// Vérifie un message de `player` à l'instant `t` (s) et le garde au journal.
    /// `muted` = texte de la sanction si le joueur est muet.
    pub fn check(
        &mut self,
        at: i64,
        t: f64,
        player: &str,
        text: &str,
        muted: Option<String>,
    ) -> ChatRecord {
        let verdict = if let Some(message) = muted {
            ChatVerdict::Muted { message }
        } else {
            let window = self.settings.window_seconds;
            let limit = self.settings.messages_per_window as usize;
            let q = self.recent.entry(player.to_lowercase()).or_default();
            while q.front().is_some_and(|x| t - x >= window) {
                q.pop_front();
            }
            if q.len() >= limit {
                let retry = q.front().map_or(1.0, |x| window - (t - x)).ceil().max(1.0);
                ChatVerdict::RateLimited {
                    retry_in: retry as u32,
                }
            } else {
                q.push_back(t);
                self.classify(text)
            }
        };
        let record = ChatRecord {
            id: self.next_id,
            at,
            player: player.to_owned(),
            text: text
                .chars()
                .take(self.settings.max_length.max(1) * 2)
                .collect(),
            verdict,
            decision: None,
        };
        self.next_id += 1;
        self.log.push_back(record.clone());
        while self.log.len() > 5000 {
            self.log.pop_front();
        }
        record
    }

    /// Messages en attente d'examen (verdict `review` ou `blocked`, sans décision).
    #[must_use]
    pub fn queue(&self) -> Vec<&ChatRecord> {
        self.log
            .iter()
            .filter(|r| {
                r.decision.is_none()
                    && matches!(
                        r.verdict,
                        ChatVerdict::Review { .. } | ChatVerdict::Blocked { .. }
                    )
            })
            .collect()
    }

    /// Note la décision prise sur un message. Renvoie le message.
    pub fn decide(&mut self, id: u64, decision: &str) -> Option<ChatRecord> {
        let r = self.log.iter_mut().find(|r| r.id == id)?;
        r.decision = Some(decision.to_owned());
        Some(r.clone())
    }

    /// Tous les messages gardés (les 5000 derniers).
    #[must_use]
    pub fn history_all(&self) -> Vec<&ChatRecord> {
        self.log.iter().collect()
    }

    /// Derniers messages d'un joueur.
    #[must_use]
    pub fn history(&self, player: &str, limit: usize) -> Vec<&ChatRecord> {
        let all: Vec<&ChatRecord> = self
            .log
            .iter()
            .filter(|r| r.player.eq_ignore_ascii_case(player))
            .collect();
        all[all.len().saturating_sub(limit)..].to_vec()
    }

    /// Ajoute un signalement (contexte : 5 derniers messages de la cible).
    ///
    /// # Errors
    /// Trop de signalements du même joueur : secondes à attendre.
    pub fn report(
        &mut self,
        at: i64,
        reporter: &str,
        target: &str,
        reason: &str,
    ) -> Result<Report, i64> {
        let recent: Vec<i64> = self
            .reports
            .iter()
            .rev()
            .filter(|r| r.reporter.eq_ignore_ascii_case(reporter) && at - r.at < REPORT_WINDOW)
            .map(|r| r.at)
            .take(REPORTS_PER_WINDOW)
            .collect();
        if recent.len() >= REPORTS_PER_WINDOW
            && let Some(oldest) = recent.last()
        {
            return Err((REPORT_WINDOW - (at - oldest)).max(1));
        }
        if self.reports.len() >= MAX_REPORTS {
            let old = self.reports.iter().position(|r| r.decision.is_some());
            self.reports.remove(old.unwrap_or(0));
        }
        let context = self
            .history(target, 5)
            .into_iter()
            .map(|r| r.text.clone())
            .collect();
        let report = Report {
            id: self.next_id,
            at,
            reporter: reporter.to_owned(),
            target: target.to_owned(),
            reason: reason.chars().take(300).collect(),
            context,
            decision: None,
        };
        self.next_id += 1;
        self.reports.push(report.clone());
        Ok(report)
    }

    /// Signalements (en attente seulement si `pending`).
    #[must_use]
    pub fn reports(&self, pending: bool) -> Vec<&Report> {
        self.reports
            .iter()
            .filter(|r| !pending || r.decision.is_none())
            .collect()
    }

    /// Clôt un signalement.
    pub fn resolve_report(&mut self, id: u64, decision: &str) -> Option<Report> {
        let r = self.reports.iter_mut().find(|r| r.id == id)?;
        r.decision = Some(decision.to_owned());
        Some(r.clone())
    }

    /// Tout ce qui concerne un joueur (export RGPD) : ses messages, ses signalements faits
    /// et reçus.
    #[must_use]
    pub fn export(&self, player: &str) -> (Vec<&ChatRecord>, Vec<&Report>) {
        let chat = self
            .log
            .iter()
            .filter(|r| r.player.eq_ignore_ascii_case(player))
            .collect();
        let reports = self
            .reports
            .iter()
            .filter(|r| {
                r.reporter.eq_ignore_ascii_case(player) || r.target.eq_ignore_ascii_case(player)
            })
            .collect();
        (chat, reports)
    }

    /// Efface un joueur (suppression de compte RGPD) : ses messages disparaissent ; dans les
    /// signalements, son nom est remplacé par `pseudonym`. Renvoie le nombre d'éléments
    /// touchés.
    pub fn forget(&mut self, player: &str, pseudonym: &str) -> usize {
        let before = self.log.len();
        self.log.retain(|r| !r.player.eq_ignore_ascii_case(player));
        let mut n = before - self.log.len();
        for r in &mut self.reports {
            if r.reporter.eq_ignore_ascii_case(player) {
                r.reporter = pseudonym.to_owned();
                n += 1;
            }
            if r.target.eq_ignore_ascii_case(player) {
                r.target = pseudonym.to_owned();
                r.context.clear();
                n += 1;
            }
        }
        self.recent.remove(&player.to_lowercase());
        n
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filter_and_rate_limit() {
        let mut m = ChatModerator::new(ModerationSettings::default());
        assert_eq!(m.classify("salut tout le monde"), ChatVerdict::Allowed);
        assert!(matches!(
            m.classify("t'es un C0NNNNARD"),
            ChatVerdict::Blocked { .. }
        ));
        assert!(matches!(
            m.classify("va sur www.triche.com"),
            ChatVerdict::Blocked { .. }
        ));
        assert!(matches!(
            m.classify("t'es un noob"),
            ChatVerdict::Review { .. }
        ));
        assert!(matches!(
            m.classify("POURQUOI PERSONNE NE M'AIDE"),
            ChatVerdict::Review { .. }
        ));
        assert_eq!(
            m.classify("connaissance"),
            ChatVerdict::Allowed,
            "pas de faux positif"
        );
        for i in 0..5 {
            assert_eq!(
                m.check(0, f64::from(i) * 0.1, "spam", "coucou", None)
                    .verdict,
                ChatVerdict::Allowed
            );
        }
        assert!(matches!(
            m.check(0, 0.6, "spam", "coucou", None).verdict,
            ChatVerdict::RateLimited { .. }
        ));
        assert_eq!(
            m.check(0, 11.0, "spam", "coucou", None).verdict,
            ChatVerdict::Allowed
        );
        let muted = m.check(0, 12.0, "x", "hey", Some("muet".into()));
        assert!(matches!(muted.verdict, ChatVerdict::Muted { .. }));
    }

    #[test]
    fn queue_reports_and_forget() {
        let mut m = ChatModerator::new(ModerationSettings::default());
        let r = m.check(0, 0.0, "Rageux", "t'es trop nul", None);
        assert_eq!(m.queue().len(), 1);
        m.decide(r.id, "avertissement").unwrap();
        assert!(m.queue().is_empty());
        let rep = m.report(1, "Alice", "Rageux", "insultes").unwrap();
        assert_eq!(rep.context, vec!["t'es trop nul".to_owned()]);
        assert_eq!(m.reports(true).len(), 1);
        m.resolve_report(rep.id, "mute 10 min").unwrap();
        assert!(m.reports(true).is_empty());
        let (chat, reports) = m.export("rageux");
        assert_eq!((chat.len(), reports.len()), (1, 1));
        assert_eq!(m.forget("Rageux", "joueur-supprimé-1"), 2);
        let (chat, reports) = m.export("rageux");
        assert!(chat.is_empty() && reports.is_empty());
    }

    #[test]
    fn a_flood_of_reports_does_not_bury_the_others() {
        let mut m = ChatModerator::new(ModerationSettings::default());
        let accepted = (0..100)
            .filter(|_| m.report(10, "Pirate", "Ana", "rien").is_ok())
            .count();
        assert_eq!(accepted, REPORTS_PER_WINDOW);
        assert_eq!(m.report(100, "pirate", "Ana", "rien"), Err(210));
        assert!(m.report(100, "Ana", "Pirate", "spam").is_ok());
        assert!(m.report(311, "Pirate", "Ana", "rien").is_ok());
    }
}
