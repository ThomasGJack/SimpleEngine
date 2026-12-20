//! Outils MCP de l'UI en jeu (phase 56) : l'IA lit, règle et pilote les écrans `.seui` du jeu
//! lancé (ressource [`UiFlow`] du client), et crée de nouveaux écrans (fichiers `.seui`, écrits
//! par `Command::WriteFile` : annulable, rechargé à chaud).
//!
//! Le pilotage passe par les mêmes chemins que la manette (`ui_input`) ou un clic (`ui_click`) :
//! ce que l'IA vérifie est ce que vit le joueur.

use se_command::Command;
use se_ui::{FlowEvent, SEUI_EXTENSION, ScreenDoc, UiFlow, UiInput, UiValue};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, arg_str, confirmed, json_text};
use crate::tools::{ToolDef, object};
use crate::{Permission, ToolContext};

/// Dossier des écrans, relatif aux assets.
pub const UI_DIR: &str = "ui";

const NO_UI: &str = "aucune UI en jeu chargée : lancez le client (cargo run -p client -- --mcp --ui main) avec un dossier assets/ui contenant des .seui";

fn key_prop() -> Value {
    json!({ "type": "string", "description": "Identifiant stable du widget, ex. options.audio.master (voir ui_list)" })
}

/// Définitions des outils de ce module.
#[must_use]
#[allow(clippy::too_many_lines)]
pub(crate) fn defs() -> Vec<ToolDef> {
    use Permission::{Read, Run, Scenes};
    vec![
        ToolDef {
            name: "ui_list",
            description: "État de l'UI en jeu : écrans disponibles, pile ouverte (dernier = affiché) et widgets de l'écran affiché (identifiant, type, libellé, valeur, options, bornes, action, focus, zone [x, y, l, h] en unités virtuelles 1280 × 720).",
            schema: object(json!({}), &[]),
            permission: Read,
        },
        ToolDef {
            name: "ui_get",
            description: "Valeur et description d'un widget de l'écran affiché (ou valeur mémorisée d'un écran fermé).",
            schema: object(json!({ "key": key_prop() }), &["key"]),
            permission: Read,
        },
        ToolDef {
            name: "ui_set",
            description: "Règle la valeur d'un widget comme le joueur : interrupteur true/false, curseur nombre (borné et arrondi au pas), choix libellé ou index, texte, emplacement {\"item\": \"pomme\", \"qty\": 3}. La valeur est mémorisée et le jeu reçoit l'événement.",
            schema: object(json!({ "key": key_prop(), "value": {} }), &["key", "value"]),
            permission: Run,
        },
        ToolDef {
            name: "ui_click",
            description: "Active un widget comme un clic / bouton A : exécute l'action d'un bouton (open:écran, back, play…) ou bascule un interrupteur / choix. Renvoie les événements et la pile.",
            schema: object(json!({ "key": key_prop() }), &["key"]),
            permission: Run,
        },
        ToolDef {
            name: "ui_input",
            description: "Envoie des entrées de manette / clavier à l'écran affiché, dans l'ordre : up, down, left, right, accept (A / Entrée), back (B / Échap). Sert à vérifier qu'un écran est utilisable à la manette. Renvoie le widget focalisé après chaque entrée.",
            schema: object(
                json!({ "inputs": { "type": "array", "items": { "type": "string", "enum": ["up", "down", "left", "right", "accept", "back"] } } }),
                &["inputs"],
            ),
            permission: Run,
        },
        ToolDef {
            name: "ui_open",
            description: "Ouvre un écran : mode « open » (empile, défaut), « replace » (remplace le sommet), « reset » (vide la pile) ; ou mode « back » sans écran pour fermer le sommet.",
            schema: object(
                json!({ "screen": { "type": "string" }, "mode": { "type": "string", "enum": ["open", "replace", "reset", "back"] } }),
                &[],
            ),
            permission: Run,
        },
        ToolDef {
            name: "ui_get_screen",
            description: "Renvoie le document JSON d'un écran .seui (pour le modifier puis le réécrire avec ui_write_screen).",
            schema: object(json!({ "screen": { "type": "string" } }), &["screen"]),
            permission: Read,
        },
        ToolDef {
            name: "ui_write_screen",
            description: "Crée ou remplace un écran assets/ui/<name>.seui (JSON validé). Document : {\"version\": 1, \"name\": \"hud\", \"focus\": \"id\", \"back\": \"back|open:pause|none\", \"overlay\": false, \"root\": nœud}. Nœud : {\"type\": panel|text|button|toggle|slider|choice|bar|slot|slots|image|setting|hints|radial, \"id\", \"text\", \"action\" (back, open:x, replace:x, reset:x, ou action du jeu), \"variant\" (primary, ghost, tab, danger), \"value\", \"min\", \"max\", \"step\", \"suffix\", \"options\", \"bind\" (\"Joueur.Data.health\" : valeur lue dans l'ECS), \"bind_max\", \"items\", \"count\", \"columns\", \"control\" (setting), \"children\", style : \"size\", \"color\", \"wrap\", \"width\", \"height\", \"grow\", \"direction\" (row|column), \"gap\", \"padding\", \"align\", \"justify\" (start|center|end|between), \"absolute\" + \"left/top/right/bottom\", \"background\", \"radius\", \"border\"}. Couleurs : #rrggbb, jetons du thème (accent, panel, text_muted, ok, warn, error, info…), opacité « accent@0.16 ». Écran virtuel 1280 × 720. Remplacer demande `confirm: true`. Annulable ; le jeu recharge l'écran à chaud.",
            schema: object(
                json!({ "screen": { "type": "object", "description": "Document .seui complet" }, "confirm": { "type": "boolean" } }),
                &["screen"],
            ),
            permission: Scenes,
        },
    ]
}

fn parse_value(v: &Value) -> Result<UiValue, String> {
    serde_json::from_value(v.clone()).map_err(|e| {
        format!("valeur {v} illisible ({e}) : true/false, nombre, texte, ou {{\"item\": \"…\", \"qty\": n}}")
    })
}

fn input_of(name: &str) -> Result<UiInput, String> {
    let mut i = UiInput::default();
    match name {
        "up" => i.up = true,
        "down" => i.down = true,
        "left" => i.left = true,
        "right" => i.right = true,
        "accept" => i.accept = true,
        "back" => i.back = true,
        other => {
            return Err(format!(
                "entrée « {other} » inconnue ; entrées : up, down, left, right, accept, back"
            ));
        }
    }
    Ok(i)
}

fn focused(flow: &UiFlow) -> Value {
    flow.top()
        .and_then(|ui| {
            ui.focus()
                .map(|f| ui.key_of(f).map_or_else(|| f.to_string(), str::to_owned))
        })
        .map_or(Value::Null, Value::String)
}

fn events_json(events: &[FlowEvent]) -> Value {
    serde_json::to_value(events).unwrap_or(Value::Null)
}

impl ToolContext<'_> {
    fn with_flow<T>(
        &mut self,
        f: impl FnOnce(&mut UiFlow) -> Result<T, String>,
    ) -> Result<T, String> {
        let mut flow = self
            .engine
            .world
            .get_non_send_mut::<UiFlow>()
            .ok_or(NO_UI)?;
        f(&mut flow)
    }

    fn screen_name(args: &Map<String, Value>) -> Result<&str, String> {
        let name = arg_str(args, "screen")?;
        if name.is_empty()
            || !name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        {
            return Err(format!(
                "nom d'écran « {name} » invalide : lettres, chiffres, « . », « _ », « - »"
            ));
        }
        Ok(name)
    }

    fn ui_get_screen(&mut self, args: &Map<String, Value>) -> Out {
        let name = Self::screen_name(args)?;
        let path = self
            .assets_root
            .join(UI_DIR)
            .join(format!("{name}.{SEUI_EXTENSION}"));
        let doc = if let Some(flow) = self.engine.world.get_non_send::<UiFlow>() {
            flow.doc(name).map_err(|e| e.to_string())?.clone()
        } else {
            ScreenDoc::load(&path).map_err(|e| e.to_string())?
        };
        let value = serde_json::to_value(&doc).map_err(|e| e.to_string())?;
        Ok((vec![json_text(&value)], format!("écran « {name} » lu")))
    }

    fn ui_write_screen(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let raw = args
            .get("screen")
            .ok_or("argument « screen » manquant (document .seui attendu)")?;
        let text = serde_json::to_string_pretty(raw).map_err(|e| e.to_string())?;
        let doc = ScreenDoc::parse(&text, "ui_write_screen").map_err(|e| e.to_string())?;
        let rel = format!("{UI_DIR}/{}.{SEUI_EXTENSION}", doc.name);
        let path = self.assets_root.join(&rel);
        if path.exists() && !confirmed(args) {
            return Err(format!(
                "confirmation requise : « {rel} » existe déjà. Rappelez ui_write_screen avec \"confirm\": true pour le remplacer"
            ));
        }
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let command = Command::WriteFile {
            path: path.to_string_lossy().into_owned(),
            contents: Some(format!("{text}\n").into_bytes()),
        };
        self.execute(client, "ui_write_screen", command)?;
        let ids = doc.ids();
        let live = self
            .engine
            .world
            .get_non_send_mut::<UiFlow>()
            .map(|mut flow| flow.insert(doc.clone()).map_err(|e| e.to_string()))
            .transpose()?
            .is_some();
        let summary = format!(
            "écran « {} » écrit ({} widget(s) identifiés)",
            doc.name,
            ids.len()
        );
        Ok((
            vec![json_text(&json!({ "file": rel, "ids": ids, "live": live }))],
            summary,
        ))
    }

    pub(crate) fn call_ui(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        Some(match tool {
            "ui_list" => self.with_flow(|flow| {
                let snap = flow.snapshot();
                let summary = format!(
                    "{} écran(s), pile : {}",
                    snap.screens.len(),
                    if snap.stack.is_empty() { "vide".to_owned() } else { snap.stack.join(" › ") }
                );
                let mut value = serde_json::to_value(&snap).map_err(|e| e.to_string())?;
                value["errors"] = json!(flow.errors());
                Ok((vec![json_text(&value)], summary))
            }),
            "ui_get" => self.with_flow(|flow| {
                let key = arg_str(args, "key")?;
                let value = flow.value(key).map_err(|e| e.to_string())?;
                let info = flow
                    .top()
                    .and_then(|ui| ui.widgets_info().into_iter().find(|w| w.key.as_deref() == Some(key)));
                let out = json!({ "key": key, "value": value, "widget": info });
                Ok((vec![json_text(&out)], format!("{key} = {value}")))
            }),
            "ui_set" => self.with_flow(|flow| {
                let key = arg_str(args, "key")?;
                let value = parse_value(args.get("value").ok_or("argument « value » manquant")?)?;
                flow.set_value(key, value).map_err(|e| e.to_string())?;
                let now = flow.value(key).map_err(|e| e.to_string())?;
                Ok((vec![json_text(&json!({ "key": key, "value": now }))], format!("{key} = {now}")))
            }),
            "ui_click" => self.with_flow(|flow| {
                let key = arg_str(args, "key")?;
                let events = flow.click(key).map_err(|e| e.to_string())?;
                let out = json!({ "events": events_json(&events), "stack": flow.stack(), "focus": focused(flow) });
                Ok((vec![json_text(&out)], format!("« {key} » activé ; pile : {}", flow.stack().join(" › "))))
            }),
            "ui_input" => self.with_flow(|flow| {
                let list = args
                    .get("inputs")
                    .and_then(Value::as_array)
                    .ok_or("argument « inputs » manquant (liste : up, down, left, right, accept, back)")?;
                let size = flow.size();
                // Les événements déjà en attente restent pour le jeu, sans se mêler aux réponses.
                let mut kept = flow.take_events();
                let mut steps = Vec::new();
                for item in list {
                    let name = item.as_str().ok_or("chaque entrée doit être un texte")?;
                    let input = input_of(name)?;
                    let events = flow.frame(&input, size).map_err(|e| e.to_string())?;
                    let shown: Vec<&FlowEvent> =
                        events.iter().filter(|e| !matches!(e, FlowEvent::Focus)).collect();
                    steps.push(json!({
                        "input": name,
                        "focus": focused(flow),
                        "screen": flow.current(),
                        "events": serde_json::to_value(&shown).unwrap_or(Value::Null),
                    }));
                    kept.extend(events.into_iter().filter(|e| !matches!(e, FlowEvent::Focus)));
                }
                flow.push_events(kept);
                let summary = format!("{} entrée(s) ; focus : {}", steps.len(), focused(flow));
                Ok((vec![json_text(&json!({ "steps": steps, "stack": flow.stack() }))], summary))
            }),
            "ui_open" => self.with_flow(|flow| {
                let mode = args.get("mode").and_then(Value::as_str).unwrap_or("open");
                let action = if mode == "back" {
                    "back".to_owned()
                } else {
                    let screen = Self::screen_name(args)?;
                    match mode {
                        "open" | "replace" | "reset" => format!("{mode}:{screen}"),
                        other => {
                            return Err(format!(
                                "mode « {other} » inconnu ; modes : open, replace, reset, back"
                            ));
                        }
                    }
                };
                let events = flow.run_action(&action, None).map_err(|e| e.to_string())?;
                flow.push_events(events.iter().cloned());
                let out = json!({ "stack": flow.stack(), "focus": focused(flow), "events": events_json(&events) });
                Ok((vec![json_text(&out)], format!("pile : {}", flow.stack().join(" › "))))
            }),
            "ui_get_screen" => self.ui_get_screen(args),
            "ui_write_screen" => self.ui_write_screen(client, args),
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_parse_like_widgets() {
        assert_eq!(parse_value(&json!(true)).unwrap(), UiValue::Bool(true));
        assert_eq!(parse_value(&json!(40)).unwrap(), UiValue::Number(40.0));
        assert_eq!(
            parse_value(&json!("Ultra")).unwrap(),
            UiValue::Text("Ultra".into())
        );
        assert_eq!(
            parse_value(&json!({"item": "pomme", "qty": 3})).unwrap(),
            UiValue::Item {
                item: "pomme".into(),
                qty: 3
            }
        );
        assert!(input_of("jump").unwrap_err().contains("accept"));
    }
}
