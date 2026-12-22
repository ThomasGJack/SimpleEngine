//! Outils MCP de l'UI en jeu (phase 56) : l'IA lit, règle et pilote les écrans `.seui` du jeu
//! lancé (ressource [`UiFlow`] du client), et crée de nouveaux écrans (fichiers `.seui`, écrits
//! par `Command::WriteFile` : annulable, rechargé à chaud).
//!
//! Le pilotage passe par les mêmes chemins que la manette (`ui_input`) ou un clic (`ui_click`) :
//! ce que l'IA vérifie est ce que vit le joueur.

use se_command::Command;
use se_input::{Binding, InputMap};
use se_ui::templates::{self, ControlRow, MAX_CONTROL_ROWS, TEMPLATES};
use se_ui::{FlowEvent, SEUI_EXTENSION, ScreenDoc, TextEdit, UiFlow, UiInput, UiValue};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, arg_str, confirmed, json_text};
use crate::tools::{ToolDef, object};
use crate::{Permission, ToolContext};

/// Dossier des écrans, relatif aux assets.
pub const UI_DIR: &str = "ui";

const NO_UI: &str = "aucune UI en jeu chargée : dans l'éditeur, écrivez un écran avec ui_write_screen puis lancez la partie avec run ; hors de l'éditeur, lancez le client (cargo run -p client -- --mcp --ui main) avec des .seui dans assets/ui";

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
            name: "ui_type",
            description: "Écrit dans un champ de texte (`input`) de l'écran affiché, comme un joueur au clavier : `id` (défaut : le champ qui a le focus), `text` ajouté au curseur, dans toutes les écritures. `composing: true` : texte provisoire d'un clavier japonais ou chinois, montré souligné et remplacé par le prochain `text`. `submit: true` : Entrée ensuite (lance l'action du champ). Pour remplacer tout le texte, ui_set. Renvoie le texte du champ.",
            schema: object(
                json!({
                    "id": key_prop(),
                    "text": { "type": "string" },
                    "composing": { "type": "boolean" },
                    "submit": { "type": "boolean" }
                }),
                &["text"],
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
            description: "Crée ou remplace un écran assets/ui/<name>.seui (JSON validé). Document : {\"version\": 1, \"name\": \"hud\", \"focus\": \"id\", \"back\": \"back|open:pause|none\", \"overlay\": false (true : posé sur le jeu, Échap le ferme), \"pause\": true (le jeu solo s'arrête tant que l'écran est ouvert), \"hud\": true (score, vie, boutons à toucher : le clavier et la manette restent au jeu), \"root\": nœud}. Nœud : {\"type\": panel|text|button|toggle|slider|choice|input|bar|slot|slots|image|setting|hints|radial, \"id\", \"text\" (« @menu.play » : clé traduite dans la langue du jeu), \"rich\": true (text lit [b]gras[/b], [u]souligné[/u], [color=#f2782a]…[/color], [icon=ui/piece.png]), \"action\" (back, open:x, replace:x, reset:x, scene:niveau2 (ouvre la scène), scene_restart (recommence), saves (parties enregistrées), quit, ou action du jeu reçue par on_ui_action), \"variant\" (primary, ghost, tab, danger), \"value\", \"min\", \"max\", \"step\", \"suffix\", \"options\", \"bind\" (\"Joueur.Data.health\" : valeur lue dans l'ECS, qui remplace {} dans \"text\" : « Vies : {} »), \"bind_max\", \"items\", \"count\", \"columns\", \"control\" (setting), \"children\", style : \"size\", \"color\", \"wrap\", \"width\", \"height\", \"grow\", \"direction\" (row|column), \"gap\", \"padding\", \"align\", \"justify\" (start|center|end|between), \"absolute\" + \"left/top/right/bottom\", \"background\", \"radius\", \"border\"}. Couleurs : #rrggbb, jetons du thème (accent, panel, text_muted, ok, warn, error, info…), opacité « accent@0.16 ». `input` = champ de texte (text : indication grisée, max : nombre de lettres, action lancée par Entrée). L'arabe et l'hébreu mettent l'écran en miroir tout seuls. Écran virtuel 1280 × 720. Remplacer demande `confirm: true`. Annulable ; le jeu recharge l'écran à chaud.",
            schema: object(
                json!({ "screen": { "type": "object", "description": "Document .seui complet" }, "confirm": { "type": "boolean" } }),
                &["screen"],
            ),
            permission: Scenes,
        },
        ToolDef {
            name: "ui_list_templates",
            description: "Modèles d'écrans prêts à l'emploi livrés avec le moteur (menu d'options complet, graphismes avec préréglages de qualité, audio, contrôles, accessibilité) : nom, contenu, écrans créés, widgets. À importer avec ui_import_template plutôt que de tout recréer.",
            schema: object(json!({}), &[]),
            permission: Read,
        },
        ToolDef {
            name: "ui_import_template",
            description: "Importe un modèle d'écrans dans assets/ui/ en un appel (ex. « options » = 4 écrans d'options reliés par onglets). L'écran des contrôles reçoit une ligne par action d'input.toml (touche + bouton manette), ou seulement les actions listées dans « actions » (chaîne ou {\"action\", \"label\"}), au plus 9. Ensuite, adaptez avec ui_get_screen / ui_write_screen. Remplacer des écrans existants demande `confirm: true`. Annulable en un undo ; rechargé à chaud dans le jeu.",
            schema: object(
                json!({
                    "template": { "type": "string", "description": "options, options.graphics, options.audio, options.controls, options.accessibility, options.assist" },
                    "actions": { "type": "array", "description": "Actions d'input.toml à montrer dans l'écran des contrôles, dans l'ordre (défaut : toutes)", "items": {} },
                    "confirm": { "type": "boolean" }
                }),
                &["template"],
            ),
            permission: Scenes,
        },
    ]
}

/// Libellé lisible d'une action d'`input.toml` (`move_left` → « Move left »).
fn action_label(action: &str) -> String {
    let text = action.replace(['_', '-'], " ");
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |c| {
        c.to_uppercase().collect::<String>() + chars.as_str()
    })
}

/// Touche lisible (`Key:KeyW` → « W », `Key:ArrowUp` → « ↑ »).
fn key_label(key: &str) -> String {
    if let Some(k) = key.strip_prefix("Key").filter(|k| k.len() == 1) {
        return k.to_owned();
    }
    if let Some(d) = key.strip_prefix("Digit") {
        return d.to_owned();
    }
    match key {
        "ArrowUp" => "↑".into(),
        "ArrowDown" => "↓".into(),
        "ArrowLeft" => "←".into(),
        "ArrowRight" => "→".into(),
        "Space" => "Espace".into(),
        "Enter" => "Entrée".into(),
        "Escape" => "Échap".into(),
        "ShiftLeft" | "ShiftRight" => "Maj".into(),
        "ControlLeft" | "ControlRight" => "Ctrl".into(),
        "Tab" => "Tab".into(),
        other => other.to_owned(),
    }
}

/// Bouton, mouvement ou molette de souris lisible.
fn mouse_label(binding: &Binding) -> String {
    match binding.to_string().as_str() {
        "Mouse:Left" => "Clic gauche",
        "Mouse:Right" => "Clic droit",
        "Mouse:Middle" => "Clic molette",
        "Mouse:Back" => "Souris 4",
        "Mouse:Forward" => "Souris 5",
        "MouseAxis:X+" => "Souris →",
        "MouseAxis:X-" => "Souris ←",
        "MouseAxis:Y+" => "Souris ↑",
        "MouseAxis:Y-" => "Souris ↓",
        "Wheel:Up" => "Molette ↑",
        "Wheel:Down" => "Molette ↓",
        other => return other.to_owned(),
    }
    .to_owned()
}

/// Bouton de manette lisible (disposition Xbox : `South` → « A »).
fn pad_label(binding: &Binding) -> Option<String> {
    let text = binding.to_string();
    let name = text.split_once(':').map_or(text.as_str(), |(_, n)| n);
    let label = match name {
        "South" => "A",
        "East" => "B",
        "West" => "X",
        "North" => "Y",
        "LeftTrigger" => "LB",
        "RightTrigger" => "RB",
        "LeftTrigger2" => "LT",
        "RightTrigger2" => "RT",
        "Start" => "Menu",
        "Select" => "Vue",
        "LeftThumb" => "LS",
        "RightThumb" => "RS",
        "DPadUp" => "Croix ↑",
        "DPadDown" => "Croix ↓",
        "DPadLeft" => "Croix ←",
        "DPadRight" => "Croix →",
        "LeftStickY+" => "LS ↑",
        "LeftStickY-" => "LS ↓",
        "LeftStickX-" => "LS ←",
        "LeftStickX+" => "LS →",
        "RightStickY+" => "RS ↑",
        "RightStickY-" => "RS ↓",
        "RightStickX-" => "RS ←",
        "RightStickX+" => "RS →",
        other => other,
    };
    Some(label.to_owned())
}

/// Ligne de contrôle d'une action : première touche clavier et premier bouton de manette.
fn control_row(map: &InputMap, action: &str, label: Option<&str>) -> ControlRow {
    let bindings = map.bindings(action);
    let key = bindings
        .iter()
        .find_map(|b| match b {
            Binding::Key(k) => Some(key_label(k)),
            Binding::MouseButton(_) | Binding::MouseAxis { .. } | Binding::Wheel(_) => {
                Some(mouse_label(b))
            }
            _ => None,
        })
        .unwrap_or_default();
    let pad = bindings
        .iter()
        .filter(|b| b.is_gamepad())
        .find_map(pad_label)
        .unwrap_or_default();
    ControlRow {
        action: action.to_owned(),
        label: label.map_or_else(|| action_label(action), str::to_owned),
        key,
        pad,
    }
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

/// Champs de texte de l'écran affiché (messages d'erreur).
fn text_fields(flow: &UiFlow) -> String {
    let ids: Vec<String> = flow
        .snapshot()
        .widgets
        .into_iter()
        .filter(|w| w.kind == "Input")
        .filter_map(|w| w.key)
        .collect();
    if ids.is_empty() {
        "aucun (ajouter un nœud « input » avec ui_write_screen)".to_owned()
    } else {
        ids.join(", ")
    }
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

    pub(crate) fn screen_name(args: &Map<String, Value>) -> Result<&str, String> {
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

    fn ui_list_templates() -> Out {
        let list: Vec<Value> = TEMPLATES
            .iter()
            .map(|t| {
                let ids: Vec<String> = templates::instantiate(t.name, None)
                    .map(|docs| docs.iter().flat_map(ScreenDoc::ids).collect())
                    .unwrap_or_default();
                json!({ "name": t.name, "description": t.description, "screens": t.screens, "ids": ids })
            })
            .collect();
        let summary = format!("{} modèle(s) d'écrans", list.len());
        Ok((vec![json_text(&json!({ "templates": list }))], summary))
    }

    /// Lignes de l'écran des contrôles : actions demandées, sinon toutes celles d'`input.toml`.
    fn control_rows(&self, args: &Map<String, Value>) -> Result<Option<Vec<ControlRow>>, String> {
        let path = self.assets_root.join("input.toml");
        let map = if path.exists() {
            InputMap::load(&path).map_err(|e| e.to_string())?
        } else {
            InputMap::new()
        };
        let rows = match args.get("actions").and_then(Value::as_array) {
            Some(list) => {
                let mut rows = Vec::new();
                for item in list {
                    let (action, label) = match item {
                        Value::String(a) => (a.as_str(), None),
                        Value::Object(o) => (
                            o.get("action").and_then(Value::as_str).ok_or(
                                "chaque action est une chaîne ou {\"action\": \"…\", \"label\": \"…\"}",
                            )?,
                            o.get("label").and_then(Value::as_str),
                        ),
                        other => return Err(format!("action {other} illisible : chaîne ou {{\"action\", \"label\"}}")),
                    };
                    if !map.contains(action) && path.exists() {
                        return Err(format!(
                            "action « {action} » absente d'input.toml ; actions : {}",
                            map.actions().collect::<Vec<_>>().join(", ")
                        ));
                    }
                    rows.push(control_row(&map, action, label));
                }
                rows
            }
            None if map.actions().next().is_some() => {
                let actions: Vec<&str> = map.actions().collect();
                if actions.len() > MAX_CONTROL_ROWS {
                    return Err(format!(
                        "input.toml a {} actions, l'écran en montre au plus {MAX_CONTROL_ROWS} : passez « actions » avec celles à afficher ({})",
                        actions.len(),
                        actions.join(", ")
                    ));
                }
                actions.iter().map(|a| control_row(&map, a, None)).collect()
            }
            // Pas d'input.toml : on garde les lignes d'exemple du modèle.
            None => return Ok(None),
        };
        Ok(Some(rows))
    }

    fn ui_import_template(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let name = arg_str(args, "template")?;
        let template = templates::template(name).map_err(|e| e.to_string())?;
        let rows = if template.screens.contains(&"options.controls") {
            self.control_rows(args)?
        } else {
            None
        };
        let docs = templates::instantiate(name, rows.as_deref()).map_err(|e| e.to_string())?;
        let mut existing = Vec::new();
        let mut commands = Vec::new();
        let mut files = Vec::new();
        for doc in &docs {
            let rel = format!("{UI_DIR}/{}.{SEUI_EXTENSION}", doc.name);
            let path = self.assets_root.join(&rel);
            if path.exists() {
                existing.push(rel.clone());
            }
            let text = serde_json::to_string_pretty(doc).map_err(|e| e.to_string())?;
            commands.push(Command::WriteFile {
                path: path.to_string_lossy().into_owned(),
                contents: Some(format!("{text}\n").into_bytes()),
            });
            files.push(rel);
        }
        if !existing.is_empty() && !confirmed(args) {
            return Err(format!(
                "confirmation requise : {} existe(nt) déjà. Rappelez ui_import_template avec \"confirm\": true pour les remplacer",
                existing.join(", ")
            ));
        }
        std::fs::create_dir_all(self.assets_root.join(UI_DIR)).map_err(|e| e.to_string())?;
        self.execute(
            client,
            "ui_import_template",
            Command::Batch {
                label: format!("modèle d'UI « {name} »"),
                commands,
            },
        )?;
        // Onglets qui pointent vers des écrans absents (modèle importé seul).
        let mut missing = Vec::new();
        for doc in &docs {
            let text = serde_json::to_string(doc).map_err(|e| e.to_string())?;
            for target in text
                .split("\"replace:")
                .skip(1)
                .filter_map(|t| t.split('"').next())
            {
                let rel = format!("{UI_DIR}/{target}.{SEUI_EXTENSION}");
                if !self.assets_root.join(&rel).exists() && !missing.contains(&target.to_owned()) {
                    missing.push(target.to_owned());
                }
            }
        }
        let live = self
            .engine
            .world
            .get_non_send_mut::<UiFlow>()
            .map(|mut flow| -> Result<(), String> {
                for doc in &docs {
                    flow.insert(doc.clone()).map_err(|e| e.to_string())?;
                }
                Ok(())
            })
            .transpose()?
            .is_some();
        let controls: Vec<String> = rows
            .unwrap_or_default()
            .iter()
            .map(|r| format!("options.controls.key.{}", r.action))
            .collect();
        let summary = format!("modèle « {name} » importé : {}", files.join(", "));
        Ok((
            vec![json_text(&json!({
                "files": files,
                "replaced": existing,
                "live": live,
                "control_buttons": controls,
                "missing_links": missing,
                "next": "adaptez les textes et options avec ui_get_screen puis ui_write_screen ; ouvrez avec ui_open"
            }))],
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
            "ui_type" => self.with_flow(|flow| {
                let text = arg_str(args, "text")?;
                let flag = |name: &str| args.get(name).and_then(Value::as_bool) == Some(true);
                if let Some(id) = args.get("id").and_then(Value::as_str) {
                    let ui = flow.top_mut().ok_or("aucun écran ouvert")?;
                    let widget = ui.require(id).map_err(|e| e.to_string())?;
                    ui.set_focus(Some(widget));
                }
                let edit = if flag("composing") {
                    TextEdit::Compose(text.to_owned(), None)
                } else {
                    TextEdit::Insert(text.to_owned())
                };
                if !flow.edit_text(&edit) {
                    return Err(format!(
                        "« {} » n'est pas un champ de texte ; champs de l'écran : {}",
                        focused(flow),
                        text_fields(flow)
                    ));
                }
                let id = focused(flow);
                let value = flow
                    .top()
                    .and_then(|ui| ui.focused_input())
                    .map(|(_, e)| e.text().to_owned())
                    .unwrap_or_default();
                let mut events = Vec::new();
                if flag("submit") {
                    let size = flow.size();
                    let accept = UiInput { accept: true, ..UiInput::default() };
                    events = flow.frame(&accept, size).map_err(|e| e.to_string())?;
                    flow.push_events(events.iter().cloned());
                }
                let out = json!({ "id": id, "value": value, "events": events_json(&events) });
                Ok((vec![json_text(&out)], format!("champ {id} : « {value} »")))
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
                let events = if mode == "back" {
                    flow.close_top();
                    Vec::new()
                } else {
                    flow.run_action(&action, None).map_err(|e| e.to_string())?
                };
                flow.push_events(events.iter().cloned());
                let out = json!({ "stack": flow.stack(), "focus": focused(flow), "events": events_json(&events) });
                Ok((vec![json_text(&out)], format!("pile : {}", flow.stack().join(" › "))))
            }),
            "ui_get_screen" => self.ui_get_screen(args),
            "ui_write_screen" => self.ui_write_screen(client, args),
            "ui_list_templates" => Self::ui_list_templates(),
            "ui_import_template" => self.ui_import_template(client, args),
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
