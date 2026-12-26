//! Tâche GitHub d'une fiche de plantage, sous forme d'adresse à ouvrir.

use crate::group::CrashCard;

/// Lignes de pile d'appels dans la tâche : GitHub refuse les adresses trop longues.
const MAX_LINES: usize = 24;
const MAX_VALUES: usize = 8;

fn encode(text: &str) -> String {
    use std::fmt::Write;
    text.bytes().fold(String::new(), |mut out, b| {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(char::from(b));
        } else {
            let _ = write!(out, "%{b:02X}");
        }
        out
    })
}

/// Repère commun à la tâche et à sa recherche.
fn mark(card: &CrashCard) -> String {
    format!("fiche-{}", card.id)
}

/// Adresse qui ouvre une nouvelle tâche remplie. Ni numéro de personne, ni étapes, ni scène.
pub(crate) fn new_issue(repository: &str, card: &CrashCard) -> String {
    let short = |text: &str, max| text.chars().take(max).collect::<String>();
    let list = |values: &std::collections::BTreeMap<String, u32>| {
        let mut all: Vec<_> = values.iter().collect();
        all.sort_by_key(|(_, n)| std::cmp::Reverse(**n));
        let all: Vec<String> = all
            .iter()
            .take(MAX_VALUES)
            .map(|(v, n)| format!("{v} ({n})"))
            .collect();
        if all.is_empty() {
            "inconnu".to_owned()
        } else {
            all.join(", ")
        }
    };
    // Seulement les fonctions : la ligne en cause est au-dessus.
    let trace: Vec<String> = card
        .backtrace
        .lines()
        .filter(|l| !l.trim_start().starts_with("at "))
        .take(MAX_LINES)
        .map(|l| short(l, 110))
        .collect();
    let title = format!("Plantage : {} ({})", short(&card.message, 90), card.line);
    let body = format!(
        "Plantage de l'éditeur, reçu {} fois.\n\n- Message : `{}`\n- Ligne : `{}`\n- Versions : {}\n- Systèmes : {}\n- Cartes graphiques : {}\n\n```text\n{}\n```\n\nRepère : {}\n",
        card.count,
        short(&card.message, 500).replace('`', "'"),
        card.line,
        list(&card.versions),
        list(&card.systems),
        list(&card.gpus),
        trace.join("\n").replace("```", "'''"),
        mark(card),
    );
    format!(
        "https://github.com/{repository}/issues/new?title={}&body={}",
        encode(&title.replace('\n', " ")),
        encode(&body)
    )
}

/// Adresse qui retrouve la tâche déjà créée pour cette fiche.
pub(crate) fn search(repository: &str, card: &CrashCard) -> String {
    format!(
        "https://github.com/{repository}/issues?q={}",
        encode(&format!("is:issue {}", mark(card)))
    )
}
