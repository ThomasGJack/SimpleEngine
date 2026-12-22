//! Validation phase 42 : chaque action de l'éditeur a son outil MCP (100 %).
//!
//! Les boutons sont trouvés automatiquement dans le code de l'éditeur : un bouton ajouté
//! sans sa ligne dans `src/actions.rs` fait échouer ce test.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};

use editor::actions::{EDITOR_ACTIONS, Mcp, action_for, normalize_label};
use editor::mcp_tools::editor_tool_defs;

/// Marqueurs suivis d'un libellé littéral.
const MARKERS: &[&str] = &[
    ".button(\"",
    ".small_button(\"",
    "Button::new(\"",
    "accent_button(ui, \"",
    "icon_text_button(ui, ",
    "icon_button(ui, ",
    "primary_button(ui, ",
];

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// Libellés littéraux des boutons de l'éditeur, avec le fichier où ils sont.
fn discovered_buttons() -> Vec<(String, String)> {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    rust_files(&src, &mut files);
    let mut found = Vec::new();
    for file in files {
        let text = std::fs::read_to_string(&file).unwrap();
        let name = file.strip_prefix(&src).unwrap().display().to_string();
        for marker in MARKERS {
            for (pos, _) in text.match_indices(marker) {
                let mut rest = &text[pos + marker.len()..];
                if !marker.ends_with('"') {
                    // Bouton à icône : le libellé suit l'icône, s'il est écrit en toutes lettres.
                    let line = &rest[..rest.find([';', '\n']).unwrap_or(rest.len())];
                    let Some(start) = line.find('"') else {
                        continue;
                    };
                    rest = &rest[start + 1..];
                }
                if let Some(end) = rest.find('"') {
                    found.push((rest[..end].to_owned(), name.clone()));
                }
            }
        }
        // toggle_value(&mut x, "Libellé")
        for (pos, _) in text.match_indices("toggle_value(") {
            let rest = &text[pos..];
            let line_end = rest.find(')').unwrap_or(rest.len());
            let call = &rest[..line_end];
            if let Some(start) = call.find('"') {
                let label = &call[start + 1..];
                if let Some(end) = label.find('"') {
                    found.push((label[..end].to_owned(), name.clone()));
                }
            }
        }
    }
    found
}

fn served_tools() -> Vec<&'static str> {
    let mut names: Vec<&str> = se_mcp::tool_defs().iter().map(|t| t.name).collect();
    names.extend(editor_tool_defs().iter().map(|t| t.name));
    names
}

#[test]
fn every_editor_button_is_registered() {
    let buttons = discovered_buttons();
    assert!(
        buttons.len() >= 20,
        "la découverte des boutons ne trouve presque rien ({}) : le code de l'éditeur a changé de forme ?",
        buttons.len()
    );
    let missing: Vec<String> = buttons
        .iter()
        .filter(|(label, _)| action_for(label).is_none())
        .map(|(label, file)| format!("« {} » ({file})", normalize_label(label)))
        .collect();
    assert!(
        missing.is_empty(),
        "boutons de l'éditeur sans entrée dans src/actions.rs (ajoutez-les avec leur outil MCP) : {}",
        missing.join(", ")
    );
}

#[test]
fn every_editor_action_has_its_mcp_tool() {
    let served = served_tools();
    let mut covered = 0usize;
    let mut ui_only = 0usize;
    let mut problems = Vec::new();
    println!("{:<55} {:<36} outil MCP", "action", "où");
    for action in EDITOR_ACTIONS {
        match action.mcp {
            Mcp::Tools(names) => {
                assert!(
                    !names.is_empty(),
                    "« {} » : liste d'outils vide",
                    action.label
                );
                let absent: Vec<&str> = names
                    .iter()
                    .copied()
                    .filter(|n| !served.contains(n))
                    .collect();
                if absent.is_empty() {
                    covered += 1;
                } else {
                    problems.push(format!(
                        "« {} » cite des outils inexistants : {}",
                        action.label,
                        absent.join(", ")
                    ));
                }
                println!(
                    "{:<55} {:<36} {}",
                    action.label,
                    action.place,
                    names.join(", ")
                );
            }
            Mcp::UiOnly(reason) => {
                ui_only += 1;
                assert!(
                    reason.starts_with("sécurité") || reason.starts_with("disposition"),
                    "« {} » : sans outil MCP, seules la sécurité et la disposition des panneaux sont admises (raison donnée : {reason})",
                    action.label
                );
                println!("{:<55} {:<36} — ({reason})", action.label, action.place);
            }
        }
    }
    let total = EDITOR_ACTIONS.len() - ui_only;
    let percent = covered * 100 / total.max(1);
    println!("couverture MCP des actions de l'éditeur : {covered}/{total} = {percent} %");
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    assert_eq!(percent, 100);
}

#[test]
fn registry_has_no_duplicate_labels() {
    let mut labels: Vec<&str> = EDITOR_ACTIONS.iter().map(|a| a.label).collect();
    labels.sort_unstable();
    let before = labels.len();
    labels.dedup();
    assert_eq!(
        before,
        labels.len(),
        "libellé en double dans src/actions.rs"
    );
}
