//! Modèles d'écrans prêts à l'emploi, livrés avec le moteur : l'IA les importe en un appel MCP
//! (`ui_import_template`) au lieu de tout recréer, puis les adapte (`ui_write_screen`).
//!
//! Le menu d'options complet comprend cinq écrans reliés par onglets (graphismes avec
//! préréglages de qualité, audio par bus, contrôles générés depuis les actions d'`input.toml`,
//! accessibilité et ses commandes adaptées).

use serde::Serialize;
use serde_json::{Value, json};

use crate::UiError;
use crate::seui::ScreenDoc;

const GRAPHICS: &str = include_str!("../templates/options.graphics.seui");
const AUDIO: &str = include_str!("../templates/options.audio.seui");
const CONTROLS: &str = include_str!("../templates/options.controls.seui");
const ASSIST: &str = include_str!("../templates/options.assist.seui");
const ACCESSIBILITY: &str = include_str!("../templates/options.accessibility.seui");

/// Nombre maximal de lignes de touches dans l'écran des contrôles (place à l'écran 720p).
pub const MAX_CONTROL_ROWS: usize = 9;

/// Un modèle importable.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct Template {
    /// Nom passé à `ui_import_template`.
    pub name: &'static str,
    /// Ce que contient le modèle.
    pub description: &'static str,
    /// Écrans créés (noms des fichiers `.seui`).
    pub screens: &'static [&'static str],
}

/// Modèles disponibles.
pub const TEMPLATES: &[Template] = &[
    Template {
        name: "options",
        description: "Menu d'options complet : graphismes, audio, contrôles, accessibilité (onglets reliés, LB / RB)",
        screens: &[
            "options.graphics",
            "options.audio",
            "options.controls",
            "options.accessibility",
            "options.assist",
        ],
    },
    Template {
        name: "options.graphics",
        description: "Graphismes : mode, résolution, synchro, limite d'images, préréglage de qualité Bas / Moyen / Élevé / Ultra (règle ombres, échelle de rendu, distance d'affichage), filtrage",
        screens: &["options.graphics"],
    },
    Template {
        name: "options.audio",
        description: "Audio : volumes général, musique, effets, interface, voix ; chat vocal ; son en arrière-plan",
        screens: &["options.audio"],
    },
    Template {
        name: "options.controls",
        description: "Contrôles : une ligne par action d'input.toml (touche clavier + bouton manette, réassignation), sensibilité, axe inversé",
        screens: &["options.controls"],
    },
    Template {
        name: "options.accessibility",
        description: "Accessibilité : taille du texte, sous-titres, sons à l'écran, daltonisme, contraste, mouvements réduits, commandes adaptées",
        screens: &["options.accessibility", "options.assist"],
    },
    Template {
        name: "options.assist",
        description: "Commandes adaptées : une seule main, un appui au lieu de maintenir, répétition, appuis filtrés, aide à la visée, vitesse du jeu en solo",
        screens: &["options.assist"],
    },
];

/// Une ligne de l'écran des contrôles.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ControlRow {
    /// Action d'`input.toml` (`interact`) : l'identifiant du bouton devient
    /// `options.controls.key.<action>`.
    pub action: String,
    /// Libellé affiché (« Interagir »).
    pub label: String,
    /// Touche clavier affichée (« E »), vide si aucune.
    pub key: String,
    /// Bouton de manette affiché (« A »), vide si aucun.
    pub pad: String,
}

/// Cherche un modèle.
///
/// # Errors
/// [`UiError::UnknownScreen`] avec la liste des modèles.
pub fn template(name: &str) -> Result<&'static Template, UiError> {
    TEMPLATES
        .iter()
        .find(|t| t.name == name)
        .ok_or_else(|| UiError::UnknownScreen {
            name: format!("modèle {name}"),
            existing: TEMPLATES
                .iter()
                .map(|t| t.name)
                .collect::<Vec<_>>()
                .join(", "),
        })
}

fn source(screen: &str) -> Option<&'static str> {
    match screen {
        "options.graphics" => Some(GRAPHICS),
        "options.audio" => Some(AUDIO),
        "options.controls" => Some(CONTROLS),
        "options.accessibility" => Some(ACCESSIBILITY),
        "options.assist" => Some(ASSIST),
        _ => None,
    }
}

/// Écran d'options livré avec le moteur ; `None` si ce n'en est pas un.
pub(crate) fn builtin(name: &str) -> Option<Result<ScreenDoc, UiError>> {
    source(name).map(|text| ScreenDoc::parse(text, name))
}

/// Écrans d'un modèle, prêts à écrire. `controls` remplace les lignes de touches de démonstration
/// de l'écran des contrôles (au plus [`MAX_CONTROL_ROWS`]).
///
/// # Errors
/// Modèle inconnu, trop de lignes, ou écran invalide après génération.
pub fn instantiate(name: &str, controls: Option<&[ControlRow]>) -> Result<Vec<ScreenDoc>, UiError> {
    let t = template(name)?;
    let mut out = Vec::new();
    for screen in t.screens {
        let text = source(screen).ok_or_else(|| UiError::UnknownScreen {
            name: (*screen).to_owned(),
            existing: "options.graphics, options.audio, options.controls, options.accessibility, options.assist"
                .into(),
        })?;
        let doc = match (controls, *screen) {
            (Some(rows), "options.controls") => {
                let mut value: Value = serde_json::from_str(text).map_err(|e| bad(screen, &e))?;
                replace_control_rows(&mut value, rows)?;
                let text = serde_json::to_string(&value).map_err(|e| bad(screen, &e))?;
                ScreenDoc::parse(&text, screen)?
            }
            _ => ScreenDoc::parse(text, screen)?,
        };
        out.push(doc);
    }
    Ok(out)
}

fn bad(screen: &str, e: &serde_json::Error) -> UiError {
    UiError::Screen {
        path: format!("modèle {screen}"),
        reason: e.to_string(),
    }
}

fn is_rebind(node: &Value) -> bool {
    node["type"] == "setting"
        && node["control"]["children"]
            .get(0)
            .is_some_and(|b| b["action"] == "rebind")
}

fn row_node(row: &ControlRow) -> Value {
    let mut children = vec![json!({
        "type": "button",
        "id": format!("options.controls.key.{}", row.action),
        "text": if row.key.is_empty() { "—" } else { row.key.as_str() },
        "action": "rebind",
        "width": 110,
        "justify": "center"
    })];
    if !row.pad.is_empty() {
        children.push(json!({
            "type": "panel",
            "background": "panel_header",
            "radius": 6,
            "border": "border",
            "padding": [3, 6, 3, 6],
            "children": [{ "type": "text", "text": row.pad, "size": 10, "color": "text" }]
        }));
    }
    json!({
        "type": "setting",
        "text": row.label,
        "control": { "type": "panel", "direction": "row", "gap": 10, "align": "center", "children": children }
    })
}

/// Remplace, dans la colonne qui les contient, les lignes de touches (et leurs titres de
/// section) par un titre « ACTIONS » suivi d'une ligne par action.
fn replace_control_rows(doc: &mut Value, rows: &[ControlRow]) -> Result<(), UiError> {
    if rows.len() > MAX_CONTROL_ROWS {
        return Err(UiError::BadValue {
            key: "options.controls".into(),
            expected: format!(
                "au plus {MAX_CONTROL_ROWS} actions (passez la liste des actions à montrer)"
            ),
            got: format!("{} actions", rows.len()),
        });
    }
    fn walk(node: &mut Value, rows: &[ControlRow]) -> bool {
        let Some(children) = node.get_mut("children").and_then(Value::as_array_mut) else {
            return false;
        };
        if let Some(first) = children.iter().position(is_rebind) {
            let last = children.iter().rposition(is_rebind).unwrap_or(first);
            let start = if first > 0 && children[first - 1]["type"] == "text" {
                first - 1
            } else {
                first
            };
            let header = children[start].clone();
            let mut new: Vec<Value> = Vec::new();
            if header["type"] == "text" {
                let mut h = header;
                h["text"] = json!("ACTIONS");
                new.push(h);
            }
            new.extend(rows.iter().map(row_node));
            children.splice(start..=last, new);
            return true;
        }
        children.iter_mut().any(|c| walk(c, rows))
    }
    if walk(&mut doc["root"], rows) {
        Ok(())
    } else {
        Err(UiError::Screen {
            path: "modèle options.controls".into(),
            reason: "aucune ligne de touches trouvée dans le modèle".into(),
        })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn every_template_parses() {
        for t in TEMPLATES {
            let docs = instantiate(t.name, None).unwrap();
            assert_eq!(docs.len(), t.screens.len());
        }
    }

    #[test]
    fn control_rows_come_from_actions() {
        let rows = vec![
            ControlRow {
                action: "jump".into(),
                label: "Sauter".into(),
                key: "Espace".into(),
                pad: "A".into(),
            },
            ControlRow {
                action: "fish".into(),
                label: "Pêcher".into(),
                key: "F".into(),
                pad: String::new(),
            },
        ];
        let docs = instantiate("options.controls", Some(&rows)).unwrap();
        let ids = docs[0].ids();
        assert!(ids.contains(&"options.controls.key.jump".to_owned()));
        assert!(ids.contains(&"options.controls.key.fish".to_owned()));
        assert!(!ids.contains(&"options.controls.key.forward".to_owned()));
        let too_many = vec![rows[0].clone(); MAX_CONTROL_ROWS + 1];
        assert!(instantiate("options.controls", Some(&too_many)).is_err());
        assert!(
            template("menu.inconnu")
                .unwrap_err()
                .to_string()
                .contains("options.audio")
        );
    }
}
