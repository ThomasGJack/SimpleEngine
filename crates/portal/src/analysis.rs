//! Analyse automatique du code d'un mod avant la revue humaine (« analyse IA » du plan
//! Greffe, faite ici par des règles déterministes et explicables) : fichiers exécutables
//! cachés, code natif, accès que la sandbox refuse de toute façon, code obscurci.

use serde::{Deserialize, Serialize};

use se_mods::ModPackage;

/// Gravité d'une remarque.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    /// Pour information.
    Info,
    /// À regarder pendant la revue humaine.
    Avertissement,
    /// Publication refusée.
    Bloquant,
}

/// Une remarque de l'analyse.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finding {
    /// Gravité.
    pub severity: Severity,
    /// Fichier (relatif au mod).
    pub file: String,
    /// Ligne (1 = première), 0 si sans objet.
    pub line: usize,
    /// Explication.
    pub message: String,
}

const EXECUTABLES: &[&str] = &[
    ".exe", ".dll", ".so", ".dylib", ".bat", ".cmd", ".sh", ".ps1", ".com", ".scr", ".msi", ".jar",
];
const SUSPICIOUS: &[(&str, &str)] = &[
    ("getfenv", "accès à l'environnement (refusé par la sandbox)"),
    (
        "setfenv",
        "modification de l'environnement (refusée par la sandbox)",
    ),
    (
        "loadstring",
        "chargement de code à l'exécution (refusé par la sandbox)",
    ),
    (
        "debug.",
        "bibliothèque de débogage (refusée par la sandbox)",
    ),
    ("os.", "accès au système (refusé par la sandbox)"),
    ("io.", "accès aux fichiers (refusé par la sandbox)"),
];
/// Une ligne plus longue que ceci ressemble à du code obscurci ou minifié.
pub const MAX_LINE: usize = 400;

/// Analyse un mod.
#[must_use]
pub fn analyze(pkg: &ModPackage) -> Vec<Finding> {
    let mut out = Vec::new();
    let native: Vec<String> = pkg
        .manifest
        .native
        .as_ref()
        .map(|n| n.libraries.values().cloned().collect())
        .unwrap_or_default();
    if !native.is_empty() {
        out.push(Finding {
            severity: Severity::Avertissement,
            file: "mod.toml".to_owned(),
            line: 0,
            message: format!(
                "code natif ({}) : hors sandbox, revue humaine obligatoire, jamais installé en un clic",
                native.join(", ")
            ),
        });
    }
    for file in pkg.files().unwrap_or_default() {
        let lower = file.to_lowercase();
        if EXECUTABLES.iter().any(|e| lower.ends_with(e)) && !native.contains(&file) {
            out.push(Finding {
                severity: Severity::Bloquant,
                file: file.clone(),
                line: 0,
                message: "fichier exécutable hors de la section [native] : interdit".to_owned(),
            });
        }
        if !lower.ends_with(".luau") {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(pkg.root.join(&file)) else {
            continue;
        };
        for (i, line) in text.lines().enumerate() {
            let code = line.split("--").next().unwrap_or_default();
            for (pattern, why) in SUSPICIOUS {
                if contains_word(code, pattern) {
                    out.push(Finding {
                        severity: Severity::Avertissement,
                        file: file.clone(),
                        line: i + 1,
                        message: format!("« {pattern} » : {why}"),
                    });
                }
            }
            if line.len() > MAX_LINE || line.matches("\\x").count() > 8 {
                out.push(Finding {
                    severity: Severity::Avertissement,
                    file: file.clone(),
                    line: i + 1,
                    message: format!(
                        "ligne de {} caractères ou chaînes encodées : code peut-être obscurci",
                        line.len()
                    ),
                });
            }
        }
    }
    out
}

fn contains_word(code: &str, pattern: &str) -> bool {
    code.match_indices(pattern).any(|(i, _)| {
        i == 0
            || !code[..i]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '.')
    })
}

#[cfg(test)]
mod tests {
    use super::contains_word;

    #[test]
    fn words_not_substrings() {
        assert!(contains_word("local x = os.time()", "os."));
        assert!(!contains_word("local chaos.x = 1", "os."));
        assert!(!contains_word("entity.pos.x", "os."));
    }
}
