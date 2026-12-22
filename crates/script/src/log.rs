//! Journal des scripts : `log.info(...)` et erreurs Luau, avec fichier et ligne.

use std::collections::VecDeque;

use serde::{Deserialize, Serialize};

/// Niveau d'un message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    /// Information.
    Info,
    /// Avertissement.
    Warn,
    /// Erreur (Luau ou `log.error`).
    Error,
}

/// Un message de script (console de l'éditeur, outil MCP `get_logs`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptLog {
    /// Numéro croissant.
    pub seq: u64,
    /// Niveau.
    pub level: LogLevel,
    /// Script concerné.
    pub file: String,
    /// Ligne, si connue.
    pub line: Option<u32>,
    /// Texte.
    pub message: String,
}

impl std::fmt::Display for ScriptLog {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let level = match self.level {
            LogLevel::Info => "info",
            LogLevel::Warn => "attention",
            LogLevel::Error => "erreur",
        };
        match self.line {
            Some(line) => write!(f, "[{level}] {}:{line} : {}", self.file, self.message),
            None => write!(f, "[{level}] {} : {}", self.file, self.message),
        }
    }
}

/// Journal borné (les plus anciens messages sont oubliés).
#[derive(Debug, Clone)]
pub struct ScriptLogs {
    entries: VecDeque<ScriptLog>,
    limit: usize,
    next_seq: u64,
}

impl Default for ScriptLogs {
    fn default() -> Self {
        Self {
            entries: VecDeque::new(),
            limit: 2_000,
            next_seq: 1,
        }
    }
}

impl ScriptLogs {
    /// Ajoute un message.
    pub fn push(&mut self, level: LogLevel, file: &str, line: Option<u32>, message: String) {
        if self.entries.len() == self.limit {
            self.entries.pop_front();
        }
        self.entries.push_back(ScriptLog {
            seq: self.next_seq,
            level,
            file: file.to_owned(),
            line,
            message,
        });
        self.next_seq += 1;
    }

    /// Ajoute une erreur Luau : fichier et ligne sont extraits du message.
    pub fn push_lua_error(&mut self, default_file: &str, message: &str) {
        let (file, line, mut text) = split_location(message, default_file);
        // Le nom en cause est déjà donné : le conseil général n'apprendrait rien de plus.
        if let Some(hint) = explain(&text).filter(|_| !text.contains("n'existe pas ;")) {
            text = format!("{text}. {hint}");
        }
        self.push(LogLevel::Error, &file, line, text);
    }

    /// Messages, du plus ancien au plus récent.
    pub fn entries(&self) -> impl DoubleEndedIterator<Item = &ScriptLog> {
        self.entries.iter()
    }

    /// Messages de numéro strictement supérieur à `seq`.
    pub fn since(&self, seq: u64) -> impl Iterator<Item = &ScriptLog> {
        self.entries.iter().filter(move |e| e.seq > seq)
    }

    /// Nombre de messages gardés.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// `true` si vide.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// Message d'erreur mlua sans la pile Rust, sur une ligne utile.
pub(crate) fn clean_lua_error(e: &mlua::Error) -> String {
    match e {
        mlua::Error::CallbackError { traceback, cause } => {
            // L'erreur d'origine (ex. levée par l'API) + où dans le script.
            let location = traceback
                .lines()
                .map(str::trim)
                .find(|l| l.contains(".luau:"))
                .map(|l| l.split(':').take(2).collect::<Vec<_>>().join(":"));
            let cause = clean_lua_error(cause);
            match location {
                Some(loc) if !cause.contains(".luau:") => format!("{loc}: {cause}"),
                _ => cause,
            }
        }
        mlua::Error::RuntimeError(m) | mlua::Error::SyntaxError { message: m, .. } => {
            m.lines().next().unwrap_or_default().to_owned()
        }
        mlua::Error::ExternalError(e) => e.to_string(),
        other => other
            .to_string()
            .lines()
            .next()
            .unwrap_or_default()
            .to_owned(),
    }
}

/// « move.luau:3: message » → (`move.luau`, Some(3), `message`).
pub(crate) fn split_location(message: &str, default_file: &str) -> (String, Option<u32>, String) {
    if let Some(idx) = message.find(".luau:") {
        let file_end = idx + ".luau".len();
        let rest = &message[file_end + 1..];
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        if let Ok(line) = digits.parse::<u32>() {
            let file = message[..file_end].trim_start_matches(['[', '"', ' ']);
            let text = rest[digits.len()..]
                .trim_start_matches([':', ' '])
                .to_owned();
            return (file.to_owned(), Some(line), text);
        }
    }
    (default_file.to_owned(), None, message.to_owned())
}

/// Ce que veut dire une erreur courante de Luau, et quoi faire.
fn explain(message: &str) -> Option<&'static str> {
    const HINTS: &[(&str, &str)] = &[
        (
            "attempt to modify a readonly table",
            "Une variable créée sans « local » ne peut pas changer dans un script : ranger ce qui \
             doit durer (score, vies…) dans un composant, avec entity.set(self, \"Data\", …)",
        ),
        (
            "attempt to index nil",
            "La valeur lue est vide (nil) : l'entité ou le composant n'existe pas. Tester avec \
             « if valeur then … end »",
        ),
        (
            "attempt to call a nil value",
            "Cette fonction n'existe pas : vérifier son nom (outil script_api, page API Luau)",
        ),
        (
            "attempt to perform arithmetic",
            "Un des deux termes du calcul n'est pas un nombre : souvent un champ absent (nil)",
        ),
    ];
    HINTS
        .iter()
        .find(|(error, _)| message.contains(error) && !message.contains("n'existe pas"))
        .map(|(_, hint)| *hint)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn location_is_extracted() {
        assert_eq!(
            split_location("move.luau:3: attempt to index nil", "x"),
            ("move.luau".into(), Some(3), "attempt to index nil".into())
        );
        assert_eq!(
            split_location("boum", "a.luau"),
            ("a.luau".into(), None, "boum".into())
        );
    }
}
