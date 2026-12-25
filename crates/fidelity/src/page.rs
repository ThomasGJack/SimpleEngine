//! Page Markdown du tableau.

use crate::board::{Mode, Report, Row, Status, Verdict, number};

/// Le tableau en Markdown. `machine` et `version` disent d'où viennent les mesures.
#[must_use]
pub fn page(report: &Report, machine: &str, version: &str) -> String {
    let mut out = String::from("# Tableau de fidélité\n\n");
    out.push_str(
        "Le moteur comparé à ses références : l'écart et le coût, mesurés avec les mêmes réglages. \
         Page écrite par `scripts/fidelite` ; ne pas la modifier à la main.\n\n",
    );
    let mode = if report.mode == Mode::Full {
        "complet"
    } else {
        "court"
    };
    out.push_str(&format!(
        "Moteur {}, version `{version}`, mode {mode}, {machine}. {}.\n\n",
        report.engine,
        capital(&report.summary())
    ));
    out.push_str("| Sujet | Verdict | En une phrase |\n|---|---|---|\n");
    for s in &report.subjects {
        out.push_str(&format!(
            "| [{}](#{}) | **{}** | {} |\n",
            cell(&s.title),
            s.id,
            s.verdict.text(),
            cell(&s.sentence)
        ));
    }
    for s in &report.subjects {
        out.push_str(&format!("\n<a id=\"{}\"></a>\n\n## {}\n\n", s.id, s.title));
        if s.verdict != Verdict::Unknown {
            out.push_str(&format!("{}\n\n", s.sentence));
        }
        if let Some(sheet) = &s.sheet {
            out.push_str(&format!("Fiche : `{sheet}`.\n\n"));
        }
        out.push_str(
            "| Essai | Attendu | Mesuré | Écart | Part de la tolérance | Coût | État | Source |\n\
             |---|---|---|---|---|---|---|---|\n",
        );
        for r in &s.rows {
            out.push_str(&line(r));
        }
    }
    out
}

fn line(r: &Row) -> String {
    let unit = |v: String| {
        if r.unit.is_empty() {
            v
        } else {
            format!("{v} {}", r.unit)
        }
    };
    let dash = || "–".to_owned();
    let expected = match (r.expected, r.accept) {
        (Some(e), _) => unit(number(e)),
        (None, Some([a, b])) => unit(format!("{} à {}", number(a), number(b))),
        (None, None) => dash(),
    };
    let gap = match (r.gap, r.gap_percent) {
        (Some(_), Some(p)) => format!("{} %", number(p)),
        (Some(g), None) => unit(number(g)),
        _ => dash(),
    };
    let state = match r.status {
        Status::Pending => r
            .phase
            .map_or_else(|| r.status.text().to_owned(), |p| format!("phase {p}")),
        Status::Failed | Status::Unavailable => {
            format!("{} : {}", r.status.text(), r.note.as_deref().unwrap_or(""))
        }
        _ => r.status.text().to_owned(),
    };
    let mark = if r.status.red() { "🔴 " } else { "" };
    let title = r
        .quality
        .as_ref()
        .map_or_else(|| r.title.clone(), |q| format!("{} (qualité {q})", r.title));
    format!(
        "| {} | {expected} | {} | {gap} | {} | {} | {mark}{} | {} |\n",
        cell(&title),
        r.measured.map_or_else(dash, |m| unit(number(m))),
        r.used
            .map_or_else(dash, |u| format!("{} %", number(u * 100.0))),
        r.cost
            .map_or_else(dash, |c| format!("{} ms par {}", number(c.ms), c.per)),
        cell(&state),
        cell(&r.source)
    )
}

/// Texte sans barre ni retour à la ligne, qui casseraient le tableau.
fn cell(text: &str) -> String {
    text.replace('|', "\\|").replace('\n', " ")
}

fn capital(text: &str) -> String {
    let mut chars = text.chars();
    chars
        .next()
        .map(|c| c.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}
