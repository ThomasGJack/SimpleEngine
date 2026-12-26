//! Outils MCP du mobile (phase 147) : commandes tactiles d'`assets/touch.toml` et section
//! `[mobile]` du `.seproj`. Les écritures passent par une commande annulable.

use std::path::Path;

use se_build::{MobileSettings, ProjectFile};
use se_command::Command;
use se_input::{
    InputMap, TOUCH_FILE, TOUCH_ONLINE_FILE, TOUCH_VERSION, TouchLayout, TouchSettings,
};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, confirmed, json_text};
use crate::mods::{find_project, replace_section};
use crate::tools::object;
use crate::{Permission, ToolContext, ToolDef, ToolHints};

/// Outils de ce module (groupe « mobile » du catalogue).
pub const TOOLS: &[&str] = &[
    "get_mobile_settings",
    "set_mobile_settings",
    "set_touch_controls",
];

/// Définitions des outils de ce module.
#[must_use]
pub fn defs() -> Vec<ToolDef> {
    use Permission::{Read, Scripts};
    let project = json!({ "type": "string", "description": "Fichier .seproj relatif à la racine (facultatif s'il n'y en a qu'un)" });
    vec![
        ToolDef {
            name: "get_mobile_settings",
            description: "Ce que donnera le jeu sur téléphone : identifiant de l'application, sens de l'écran, icône, numéro de version, compteur d'images (`show_fps`), et commandes tactiles (`source` : « touch.toml », « manette » si elles sont déduites des liaisons de manette d'input.toml, « aucune » si le jeu ne reçoit que des touchers simples, comme des clics) avec leurs réglages, dont le gyroscope ; `touch.online` : commandes des parties en ligne, « moteur » si le jeu n'a pas de touch_online.toml. Construire avec build_game, platform = android.",
            schema: object(json!({ "project": project }), &[]),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "set_mobile_settings",
            description: "Règle la section [mobile] du .seproj ; seuls les champs donnés changent. `application_id` : identifiant unique (com.monstudio.monjeu), à choisir avant de publier car il ne peut plus changer ensuite. `orientation` : landscape (couché), portrait ou auto. `icon` : PNG relatif aux assets. `version_code` : numéro à augmenter à chaque publication (calculé depuis game_version sinon). `show_fps` : compteur d'images par seconde à l'écran du téléphone, avec le modèle et la puce, pour un essai. Annulable.",
            schema: object(
                json!({
                    "project": project,
                    "application_id": { "type": "string" },
                    "orientation": { "type": "string", "enum": ["landscape", "portrait", "auto"] },
                    "icon": { "type": "string" },
                    "version_code": { "type": "integer", "minimum": 1 },
                    "show_fps": { "type": "boolean" }
                }),
                &[],
            ),
            permission: Scripts,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "set_touch_controls",
            description: "Écrit les manches, zones de visée et boutons à l'écran d'un téléphone (assets/touch.toml). `controls` : liste de {kind: \"stick\", zone: [gauche, haut, droite, bas], left, right, up, down}, de {kind: \"look\", zone, degrees, tap} (le doigt fait tourner la vue comme la souris, de `degrees` par hauteur d'écran, 140 par défaut ; un toucher bref enfonce `tap`) et de {kind: \"button\", at: [x, y], size, label, binding} ; positions de 0 à 1 depuis le coin en haut à gauche, taille en part de la hauteur, liaisons comme dans set_input_action (« Key:Space », « Pad:South », « PadAxis:LeftStickX- »). Les scripts ne changent pas : un bouton tactile enfonce la touche indiquée. Sans `controls` : disposition déduite des liaisons de manette, prête à retoucher. `settings` : réglages de départ, que le joueur peut changer ensuite : scale, opacity, left_handed, look_sensitivity, invert_look_y, gyro (« off », « on » ou « touching » : seulement avec un doigt sur la zone de visée), gyro_sensitivity ; seuls ceux donnés changent, et `settings` seul garde les commandes. Remplacer les commandes d'un fichier existant demande `confirm: true`. Essayer avec touch_play. `online: true` : commandes des parties en ligne (assets/touch_online.toml), où les touches sont celles du client en ligne (KeyW, KeyA, KeyS, KeyD pour marcher, KeyE pour agir, Space pour sauter…) ; sans ce fichier, le moteur montre un manche et les boutons utiles sur le moment. Elles apparaissent au premier toucher (téléphone ou PC à écran tactile). Annulable.",
            schema: object(
                json!({
                    "controls": { "type": "array", "items": { "type": "object" } },
                    "settings": { "type": "object" },
                    "online": { "type": "boolean" },
                    "confirm": { "type": "boolean" }
                }),
                &[],
            ),
            permission: Scripts,
            hints: ToolHints::OVERWRITE,
        },
    ]
}

/// Carte d'entrées du jeu, vide sans `input.toml`.
fn input_map(assets_root: &Path) -> Result<InputMap, String> {
    let path = assets_root.join("input.toml");
    if path.exists() {
        InputMap::load(&path).map_err(|e| e.to_string())
    } else {
        Ok(InputMap::new())
    }
}

/// Commandes tactiles du jeu et leur origine.
pub(crate) fn current_layout(
    assets_root: &Path,
) -> Result<(&'static str, Option<TouchLayout>), String> {
    let path = assets_root.join(TOUCH_FILE);
    if path.exists() {
        let layout = TouchLayout::load(&path).map_err(|e| e.to_string())?;
        return Ok((TOUCH_FILE, Some(layout)));
    }
    Ok(match TouchLayout::from_map(&input_map(assets_root)?) {
        Some(layout) => ("manette", Some(layout)),
        None => ("aucune", None),
    })
}

fn settings_json(project: &ProjectFile) -> Value {
    json!({
        "application_id": project.application_id(),
        "application_id_chosen": project.mobile.application_id.is_some(),
        "orientation": project.mobile.orientation,
        "icon": project.mobile.icon,
        "version_code": project.version_code(),
        "show_fps": project.mobile.show_fps,
    })
}

/// Section `[mobile]` après l'appel : les champs absents gardent leur valeur.
fn merged(current: &MobileSettings, args: &Map<String, Value>) -> Result<MobileSettings, String> {
    let mut fields = serde_json::to_value(current).map_err(|e| e.to_string())?;
    let mut changed = false;
    for key in [
        "application_id",
        "orientation",
        "icon",
        "version_code",
        "show_fps",
    ] {
        if let Some(value) = args.get(key) {
            fields[key] = value.clone();
            changed = true;
        }
    }
    if !changed {
        return Err(
            "aucun réglage donné ; réglages : application_id, orientation, icon, version_code, show_fps"
                .to_owned(),
        );
    }
    serde_json::from_value(fields).map_err(|e| e.to_string())
}

/// Réglages tactiles où seuls les champs donnés changent.
fn changed_settings(now: &TouchSettings, changes: &Value) -> Result<TouchSettings, String> {
    let mut all = serde_json::to_value(now).map_err(|e| e.to_string())?;
    if let (Some(all), Some(changes)) = (all.as_object_mut(), changes.as_object()) {
        all.extend(changes.clone());
    }
    let settings: TouchSettings =
        serde_json::from_value(all).map_err(|e| format!("réglages tactiles invalides : {e}"))?;
    settings.check()?;
    Ok(settings)
}

impl ToolContext<'_> {
    fn get_mobile_settings(&self, args: &Map<String, Value>) -> Out {
        let root = self.assets_root.parent().unwrap_or(Path::new("."));
        let project = ProjectFile::load(&find_project(root, args)?).map_err(|e| e.to_string())?;
        let (source, layout) = current_layout(self.assets_root)?;
        let mut value = settings_json(&project);
        value["touch"] = json!({
            "source": source,
            "controls": layout.as_ref().map(|l| &l.controls),
            "settings": layout.as_ref().map(|l| &l.settings),
        });
        let online = self.assets_root.join(TOUCH_ONLINE_FILE);
        value["touch"]["online"] = if online.exists() {
            let layout = TouchLayout::load(&online).map_err(|e| e.to_string())?;
            json!({ "source": TOUCH_ONLINE_FILE, "controls": layout.controls, "settings": layout.settings })
        } else {
            json!({ "source": "moteur" })
        };
        let summary = format!(
            "{} sur téléphone, commandes tactiles : {source}",
            project.application_id()
        );
        Ok((vec![json_text(&value)], summary))
    }

    fn set_mobile_settings(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let root = self.assets_root.parent().unwrap_or(Path::new("."));
        let path = find_project(root, args)?;
        let project = ProjectFile::load(&path).map_err(|e| e.to_string())?;
        let mobile = merged(&project.mobile, args)?;
        if let Some(icon) = &mobile.icon {
            crate::dispatch::safe_path(self.assets_root, icon, "png")?;
            if !self.assets_root.join(icon).is_file() {
                return Err(format!(
                    "icône « {icon} » introuvable dans « {} »",
                    self.assets_root.display()
                ));
            }
        }
        let text =
            std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let body = if mobile.is_default() {
            None
        } else {
            Some(toml::to_string_pretty(&mobile).map_err(|e| e.to_string())?)
        };
        let out = replace_section(&text, "mobile", body.as_deref());
        let project =
            ProjectFile::from_toml(&out, &path.display().to_string()).map_err(|e| e.to_string())?;
        self.execute(
            client,
            "set_mobile_settings",
            Command::WriteFile {
                path: path.to_string_lossy().into_owned(),
                contents: Some(out.into_bytes()),
            },
        )?;
        let summary = format!("réglages mobiles de « {} »", project.name);
        Ok((vec![json_text(&settings_json(&project))], summary))
    }

    fn set_touch_controls(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let online = args.get("online").and_then(Value::as_bool) == Some(true);
        let file = if online {
            TOUCH_ONLINE_FILE
        } else {
            TOUCH_FILE
        };
        let path = self.assets_root.join(file);
        let existing = path.exists();
        let only_settings = args.contains_key("settings") && !args.contains_key("controls");
        if online && !existing && !args.contains_key("controls") {
            return Err(format!(
                "{TOUCH_ONLINE_FILE} n'existe pas : donner `controls`. Sans ce fichier, le moteur montre ses commandes en ligne avec les réglages de {TOUCH_FILE}"
            ));
        }
        if existing && !only_settings && !confirmed(args) {
            return Err(format!(
                "confirmation requise : {file} existe déjà. Rappelez set_touch_controls avec \"confirm\": true pour le remplacer"
            ));
        }
        let old = if existing {
            TouchLayout::load(&path).map_err(|e| e.to_string())
        } else {
            Err(String::new())
        };
        let mut layout: TouchLayout = match args.get("controls") {
            Some(controls) => serde_json::from_value(
                json!({ "version": TOUCH_VERSION, "control": controls }),
            )
            .map_err(|e| format!("commandes tactiles invalides : {e}"))?,
            None if existing && only_settings => old.clone()?,
            None => TouchLayout::from_map(&input_map(self.assets_root)?).ok_or(
                "input.toml n'a aucune liaison de manette : donner `controls`, ou ajouter des liaisons (set_input_action, apply_input_preset)",
            )?,
        };
        if let Ok(old) = old {
            layout.settings = old.settings;
        }
        if let Some(changes) = args.get("settings") {
            layout.settings = changed_settings(&layout.settings, changes)?;
        }
        let text = toml::to_string_pretty(&layout).map_err(|e| e.to_string())?;
        // Relu comme le fera le jeu : liaisons et positions sont vérifiées avant l'écriture.
        TouchLayout::from_toml_str(&text, &path).map_err(|e| e.to_string())?;
        self.execute(
            client,
            "set_touch_controls",
            Command::WriteFile {
                path: path.to_string_lossy().into_owned(),
                contents: Some(text.into_bytes()),
            },
        )?;
        let summary = format!("{} commandes tactiles", layout.controls.len());
        Ok((
            vec![json_text(
                &json!({ "file": file, "controls": layout.controls, "settings": layout.settings }),
            )],
            summary,
        ))
    }

    /// Outils de ce module ; `None` si `tool` n'en fait pas partie.
    pub(crate) fn call_mobile(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        Some(match tool {
            "get_mobile_settings" => self.get_mobile_settings(args),
            "set_mobile_settings" => self.set_mobile_settings(client, args),
            "set_touch_controls" => self.set_touch_controls(client, args),
            _ => return None,
        })
    }
}
