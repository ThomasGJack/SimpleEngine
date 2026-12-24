//! Outils MCP des entrées (phases 7 et 131) : actions, contextes, réglages et modèles
//! d'`input.toml`, joueurs d'un même écran et leurs caméras (`PlayerView`).
//!
//! Chaque écriture passe par une commande annulable, et les scripts voient la nouvelle carte
//! tout de suite, même sans fenêtre.

use std::path::{Path, PathBuf};

use se_command::{Command, EntityId, entity_by_id, existing_ids};
use se_ecs::{Camera3d, Name, PlayerView, SerializedComponents, Sprite, Transform, Transform3d};
use se_input::{
    Binding, InputMap, MAX_LOCAL_PLAYERS, gesture_names, key_names, mouse_button_names,
    pad_axis_names, pad_button_names,
};
use se_script::ScriptActions;
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, arg_str, confirmed, json_text, safe_path};
use crate::tools::object;
use crate::{Permission, ToolContext, ToolDef, ToolHints};

/// Fichier des actions du jeu, relatif aux assets.
pub(crate) const INPUT_FILE: &str = "input.toml";

/// Actions d'un modèle : nom et liaisons.
type Preset = &'static [(&'static str, &'static [&'static str])];

/// Tir à la première ou troisième personne.
const SHOOTER: Preset = &[
    ("move_forward", &["Key:KeyW", "PadAxis:LeftStickY+"]),
    ("move_back", &["Key:KeyS", "PadAxis:LeftStickY-"]),
    ("move_left", &["Key:KeyA", "PadAxis:LeftStickX-"]),
    ("move_right", &["Key:KeyD", "PadAxis:LeftStickX+"]),
    ("look_left", &["MouseAxis:X-", "PadAxis:RightStickX-"]),
    ("look_right", &["MouseAxis:X+", "PadAxis:RightStickX+"]),
    ("look_up", &["MouseAxis:Y+", "PadAxis:RightStickY+"]),
    ("look_down", &["MouseAxis:Y-", "PadAxis:RightStickY-"]),
    ("fire", &["Mouse:Left", "Pad:RightTrigger2"]),
    ("aim", &["Mouse:Right", "Pad:LeftTrigger2"]),
    ("jump", &["Key:Space", "Pad:South"]),
    ("reload", &["Key:KeyR", "Pad:West"]),
    ("next_weapon", &["Wheel:Up", "Pad:RightTrigger"]),
    ("previous_weapon", &["Wheel:Down", "Pad:LeftTrigger"]),
];

/// Jeu de plateforme.
const PLATFORMER: Preset = &[
    (
        "move_left",
        &[
            "Key:KeyA",
            "Key:ArrowLeft",
            "PadAxis:LeftStickX-",
            "Pad:DPadLeft",
        ],
    ),
    (
        "move_right",
        &[
            "Key:KeyD",
            "Key:ArrowRight",
            "PadAxis:LeftStickX+",
            "Pad:DPadRight",
        ],
    ),
    ("jump", &["Key:Space", "Pad:South"]),
    ("interact", &["Key:KeyE", "Pad:West"]),
];

/// Conduite.
const DRIVING: Preset = &[
    ("accelerate", &["Key:KeyW", "Pad:RightTrigger2"]),
    ("brake", &["Key:KeyS", "Pad:LeftTrigger2"]),
    ("steer_left", &["Key:KeyA", "PadAxis:LeftStickX-"]),
    ("steer_right", &["Key:KeyD", "PadAxis:LeftStickX+"]),
    ("handbrake", &["Key:Space", "Pad:South"]),
    ("look_left", &["MouseAxis:X-", "PadAxis:RightStickX-"]),
    ("look_right", &["MouseAxis:X+", "PadAxis:RightStickX+"]),
];

/// Menu.
const MENU: Preset = &[
    (
        "menu_up",
        &["Key:ArrowUp", "Pad:DPadUp", "PadAxis:LeftStickY+"],
    ),
    (
        "menu_down",
        &["Key:ArrowDown", "Pad:DPadDown", "PadAxis:LeftStickY-"],
    ),
    ("menu_accept", &["Key:Enter", "Mouse:Left", "Pad:South"]),
    ("menu_back", &["Key:Escape", "Pad:East"]),
];

/// Modèles : nom, souris capturée, actions.
const PRESETS: [(&str, bool, Preset); 4] = [
    ("shooter", true, SHOOTER),
    ("platformer", false, PLATFORMER),
    ("driving", true, DRIVING),
    ("menu", false, MENU),
];

/// Définitions des outils de ce module.
#[must_use]
pub fn defs() -> Vec<ToolDef> {
    use Permission::{Read, Scenes, Scripts};
    let file = json!({ "type": "string", "description": "Fichier .toml relatif aux assets (défaut input.toml, celui que lit le jeu)" });
    let context = json!({ "type": "string", "description": "Contexte (ex. a_pied, en_voiture, menu) ; absent = action valable partout" });
    vec![
        ToolDef {
            name: "list_input_actions",
            description: "Liste les actions d'un fichier d'entrées (défaut : input.toml du projet, sinon pong/input.toml) et leurs liaisons, les contextes, les réglages, les joueurs présents en jeu, plus les noms de touches, boutons et axes acceptés. Le jeu lit des actions (ex. « jump »), jamais des touches.",
            schema: object(json!({ "file": file }), &[]),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "set_input_action",
            description: "Crée ou remplace une action dans un fichier d'entrées (créé s'il manque). Liaisons : « Key:KeyW » (touche physique, KeyW = Z en AZERTY), « Mouse:Left », « MouseAxis:X+ » (souris vers la droite), « Wheel:Up », « Pad:South » (bouton A), « PadAxis:LeftStickY+ », « Touch:SwipeLeft » (geste au doigt). `context` : l'action ne répond que dans ce contexte. Remplacer une action existante demande `confirm: true`. Liste vide = supprimer l'action (confirmation requise). Annulable.",
            schema: object(
                json!({
                    "file": file, "context": context,
                    "action": { "type": "string" },
                    "bindings": { "type": "array", "items": { "type": "string" } },
                    "confirm": { "type": "boolean" }
                }),
                &["action", "bindings"],
            ),
            permission: Scripts,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "apply_input_preset",
            description: "Ajoute d'un coup les actions d'un type de jeu, jouables au clavier, à la souris et à la manette : `preset` = shooter (déplacement, visée, tir, saut, armes à la molette), platformer, driving ou menu. Les actions déjà présentes ne changent pas. Avec `context`, elles sont rangées dans ce contexte (créé s'il manque). Annulable.",
            schema: object(
                json!({ "preset": { "type": "string", "enum": PRESETS.map(|p| p.0) }, "context": context, "file": file }),
                &["preset"],
            ),
            permission: Scripts,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "set_input_context",
            description: "Crée, règle ou supprime (`remove` + `confirm`) un contexte d'entrées : ses actions ne répondent que quand il est actif, en plus des actions valables partout. `capture_mouse` : souris cachée et gardée dans la fenêtre (visée). `start` : contexte au début de la partie. En jeu, un script en change avec input.set_context(nom, joueur?). Annulable.",
            schema: object(
                json!({
                    "file": file, "name": { "type": "string" },
                    "capture_mouse": { "type": "boolean" }, "start": { "type": "boolean" },
                    "remove": { "type": "boolean" }, "confirm": { "type": "boolean" }
                }),
                &["name"],
            ),
            permission: Scripts,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "set_input_settings",
            description: "Règle les entrées du jeu (seuls les champs donnés changent) : mouse_sensitivity (degrés par unité de souris, défaut 0.1), stick_speed (degrés par seconde à fond, défaut 180), invert_mouse_y, deadzone (0 à 0.9), players (joueurs sur le même écran ; setup_local_players ajoute aussi leurs caméras). Annulable.",
            schema: object(
                json!({
                    "file": file, "mouse_sensitivity": { "type": "number" }, "stick_speed": { "type": "number" },
                    "invert_mouse_y": { "type": "boolean" }, "deadzone": { "type": "number" },
                    "players": { "type": "integer", "minimum": 1, "maximum": MAX_LOCAL_PLAYERS }
                }),
                &[],
            ),
            permission: Scripts,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "setup_local_players",
            description: "Prépare 1 à 8 joueurs sur un même écran, une manette chacun (le premier joue au clavier et à la souris s'il manque une manette) : règle `players` dans input.toml et donne à chacun sa caméra (composant PlayerView ; les caméras 3D existantes servent d'abord, les autres sont créées). L'écran est partagé en parts égales. Renvoie l'ID de caméra de chaque joueur : un script la place (Transform3d en 3D, Transform en 2D) et lit ses actions avec input.pressed(action, joueur). `dimension` : 3d ou 2d (défaut : selon la scène). Annulable en une fois.",
            schema: object(
                json!({
                    "players": { "type": "integer", "minimum": 1, "maximum": MAX_LOCAL_PLAYERS },
                    "dimension": { "type": "string", "enum": ["3d", "2d"] },
                    "view_height": { "type": "number", "minimum": 0.1, "description": "2D : hauteur de chaque vue en mètres (défaut 12)" }
                }),
                &["players"],
            ),
            permission: Scenes,
            hints: ToolHints::SET,
        },
    ]
}

/// Actions et liaisons d'une couche (`None` : valables partout).
fn layer_json<'a>(
    map: &InputMap,
    context: Option<&str>,
    actions: impl Iterator<Item = &'a str>,
) -> Value {
    actions
        .map(|a| {
            let list = map
                .bindings_in(context, a)
                .iter()
                .map(|b| Value::String(b.to_string()))
                .collect();
            (a.to_owned(), Value::Array(list))
        })
        .collect::<Map<_, _>>()
        .into()
}

fn map_json(map: &InputMap) -> Value {
    let contexts: Map<String, Value> = map
        .contexts()
        .map(|(name, c)| {
            let value = json!({
                "capture_mouse": c.capture_mouse,
                "start": map.start_context() == Some(name),
                "actions": layer_json(map, Some(name), c.actions()),
            });
            (name.to_owned(), value)
        })
        .collect();
    json!({
        "actions": layer_json(map, None, map.global_actions()),
        "contexts": contexts,
        "settings": map.settings(),
    })
}

/// Lit la carte, vide si le fichier manque.
fn load(path: &Path) -> Result<InputMap, String> {
    if path.exists() {
        InputMap::load(path).map_err(|e| e.to_string())
    } else {
        Ok(InputMap::new())
    }
}

/// Fichier d'entrées visé par l'appel : nom relatif et chemin.
fn file_arg(root: &Path, args: &Map<String, Value>) -> Result<(String, PathBuf), String> {
    let rel = args
        .get("file")
        .and_then(Value::as_str)
        .unwrap_or(INPUT_FILE);
    Ok((rel.to_owned(), safe_path(root, rel, "toml")?))
}

fn check_name(kind: &str, name: &str) -> Result<(), String> {
    if !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Ok(());
    }
    Err(format!(
        "{kind} « {name} » refusé : lettres sans accent, chiffres et _ seulement (ex. p1_up)"
    ))
}

fn joined<'a>(names: impl Iterator<Item = &'a str>) -> String {
    let list: Vec<&str> = names.collect();
    if list.is_empty() {
        "aucun".to_owned()
    } else {
        list.join(", ")
    }
}

pub(crate) fn write(path: &Path, map: &InputMap) -> Result<Command, String> {
    Ok(Command::WriteFile {
        path: path.to_string_lossy().into_owned(),
        contents: Some(
            map.to_toml_string()
                .map_err(|e| e.to_string())?
                .into_bytes(),
        ),
    })
}

/// Actions qui répondent dans `context` (celles valables partout comprises).
pub(crate) fn active_actions(map: &InputMap, context: Option<&str>) -> Vec<String> {
    let own = context.and_then(|c| map.context(c));
    map.global_actions()
        .chain(own.into_iter().flat_map(|c| c.actions()))
        .map(str::to_owned)
        .collect()
}

impl ToolContext<'_> {
    /// Carte d'`input.toml` du jeu, donnée aux scripts si elle a changé. `None` sans fichier.
    pub(crate) fn sync_input_map(&mut self) -> Result<Option<InputMap>, String> {
        let path = self.assets_root.join(INPUT_FILE);
        if !path.exists() {
            return Ok(None);
        }
        let map = load(&path)?;
        let world = &mut self.engine.world;
        let players = map.settings().players;
        let new = !world.contains_resource::<ScriptActions>();
        let mut actions = world.get_resource_or_insert_with(ScriptActions::default);
        actions.set_known(
            map.actions().map(str::to_owned),
            map.contexts().map(|(name, _)| name.to_owned()),
            map.start_context().map(str::to_owned),
        );
        if new {
            actions.set_player_count(players);
        }
        Ok(Some(map))
    }

    /// Écrit la carte (annulable) puis la donne aux scripts.
    fn write_input_map(
        &mut self,
        client: &str,
        tool: &str,
        (rel, path): (&str, &Path),
        map: &InputMap,
        summary: String,
    ) -> Out {
        self.execute(client, tool, write(path, map)?)?;
        self.sync_input_map()?;
        let mut value = map_json(map);
        value["file"] = json!(rel);
        Ok((vec![json_text(&value)], summary))
    }

    fn list_input_actions(&mut self, args: &Map<String, Value>) -> Out {
        let (mut rel, mut path) = file_arg(self.assets_root, args)?;
        if !path.exists() && !args.contains_key("file") {
            // Phase 43 : le fichier du projet d'abord, sinon celui de la démo.
            "pong/input.toml".clone_into(&mut rel);
            path = self.assets_root.join(&rel);
        }
        let map = load(&path)?;
        self.sync_input_map()?;
        let mut value = map_json(&map);
        value["file"] = json!(rel);
        value["exists"] = json!(path.exists());
        value["accepted"] = json!({
            "Key": key_names(),
            "Mouse": mouse_button_names(),
            "MouseAxis": ["X+ / X-", "Y+ / Y-"],
            "Wheel": ["Up", "Down"],
            "Pad": pad_button_names(),
            "Touch": gesture_names(),
            "PadAxis": pad_axis_names().iter().map(|a| format!("{a}+ / {a}-")).collect::<Vec<_>>(),
        });
        if let Some(actions) = self.engine.world.get_resource::<ScriptActions>() {
            value["players"] = (1..=actions.player_count())
                .filter_map(|n| actions.player(n).ok().map(|p| (n, p)))
                .map(|(n, p)| json!({ "player": n, "context": p.context, "device": p.device }))
                .collect();
        }
        let n = map.actions().count();
        Ok((
            vec![json_text(&value)],
            format!("{n} action(s) dans « {rel} »"),
        ))
    }

    fn set_input_action(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let (rel, path) = file_arg(self.assets_root, args)?;
        let action = arg_str(args, "action")?;
        check_name("action", action)?;
        let context = args.get("context").and_then(Value::as_str);
        let list = args
            .get("bindings")
            .and_then(Value::as_array)
            .ok_or("argument « bindings » manquant (liste de textes attendue)")?;
        let bindings = list
            .iter()
            .map(|b| {
                let text = b.as_str().ok_or("chaque liaison doit être un texte")?;
                text.parse::<Binding>()
                    .map_err(|e| format!("liaison « {text} » invalide : {e}"))
            })
            .collect::<Result<Vec<_>, String>>()?;
        let mut map = load(&path)?;
        if let Some(name) = context.filter(|c| map.context(c).is_none()) {
            return Err(format!(
                "contexte « {name} » inconnu dans « {rel} » ; contextes : {} (outil set_input_context)",
                joined(map.contexts().map(|(n, _)| n))
            ));
        }
        let current: Vec<String> = map
            .bindings_in(context, action)
            .iter()
            .map(ToString::to_string)
            .collect();
        if !current.is_empty() && !confirmed(args) {
            return Err(format!(
                "confirmation requise : l'action « {action} » existe déjà ({}). Rappelez set_input_action avec \"confirm\": true pour la remplacer",
                current.join(", ")
            ));
        }
        let verb = if bindings.is_empty() {
            "supprimée de"
        } else {
            "écrite dans"
        };
        map.set_action(context, action, bindings);
        let summary = format!("action « {action} » {verb} « {rel} »");
        self.write_input_map(client, "set_input_action", (&rel, &path), &map, summary)
    }

    fn apply_input_preset(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let (rel, path) = file_arg(self.assets_root, args)?;
        let name = arg_str(args, "preset")?;
        let (_, capture, preset) = PRESETS.iter().find(|p| p.0 == name).ok_or_else(|| {
            format!(
                "modèle « {name} » inconnu ; modèles : {}",
                joined(PRESETS.iter().map(|p| p.0))
            )
        })?;
        let context = args.get("context").and_then(Value::as_str);
        let mut map = load(&path)?;
        if let Some(name) = context {
            check_name("contexte", name)?;
            if map.context(name).is_none() {
                let first = map.contexts().next().is_none();
                map.set_context(name, Some(*capture), first);
            }
        }
        let mut added = Vec::new();
        for (action, bindings) in *preset {
            if !map.bindings_in(context, action).is_empty() {
                continue;
            }
            let bindings = bindings
                .iter()
                .map(|b| b.parse::<Binding>())
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| e.to_string())?;
            map.set_action(context, action, bindings);
            added.push(*action);
        }
        let mut summary = format!(
            "modèle « {name} » : {} action(s) ajoutée(s) dans « {rel} » ({})",
            added.len(),
            joined(added.iter().copied())
        );
        if *capture && context.is_none() {
            summary.push_str(
                " ; pour viser à la souris, un script appelle input.capture_mouse(true) (ou range les actions dans un contexte avec capture_mouse)",
            );
        }
        self.write_input_map(client, "apply_input_preset", (&rel, &path), &map, summary)
    }

    fn set_input_context(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let (rel, path) = file_arg(self.assets_root, args)?;
        let name = arg_str(args, "name")?;
        check_name("contexte", name)?;
        let flag = |key: &str| args.get(key).and_then(Value::as_bool);
        let mut map = load(&path)?;
        let summary = if flag("remove") == Some(true) {
            let Some(context) = map.context(name) else {
                return Err(format!(
                    "contexte « {name} » inconnu dans « {rel} » ; contextes : {}",
                    joined(map.contexts().map(|(n, _)| n))
                ));
            };
            if !confirmed(args) {
                return Err(format!(
                    "confirmation requise : supprimer le contexte « {name} » supprime ses {} action(s). Rappelez avec \"confirm\": true",
                    context.actions().count()
                ));
            }
            map.remove_context(name);
            format!("contexte « {name} » supprimé de « {rel} »")
        } else {
            map.set_context(name, flag("capture_mouse"), flag("start") == Some(true));
            format!("contexte « {name} » écrit dans « {rel} »")
        };
        self.write_input_map(client, "set_input_context", (&rel, &path), &map, summary)
    }

    fn set_input_settings(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let (rel, path) = file_arg(self.assets_root, args)?;
        let mut map = load(&path)?;
        let mut settings = serde_json::to_value(map.settings()).map_err(|e| e.to_string())?;
        let mut changed = Vec::new();
        if let Some(fields) = settings.as_object_mut() {
            for (key, value) in args.iter().filter(|(k, _)| k.as_str() != "file") {
                let Some(slot) = fields.get_mut(key) else {
                    return Err(format!(
                        "réglage « {key} » inconnu ; réglages : {}",
                        joined(fields.keys().map(String::as_str))
                    ));
                };
                slot.clone_from(value);
                changed.push(format!("{key} = {value}"));
            }
        }
        if changed.is_empty() {
            return Err(
                "aucun réglage donné ; réglages : mouse_sensitivity, stick_speed, invert_mouse_y, deadzone, players"
                    .into(),
            );
        }
        let settings = serde_json::from_value(settings).map_err(|e| e.to_string())?;
        map.set_settings(settings)?;
        let summary = format!("réglages des entrées : {}", changed.join(", "));
        let out =
            self.write_input_map(client, "set_input_settings", (&rel, &path), &map, summary)?;
        if rel == INPUT_FILE {
            self.set_player_count(map.settings().players);
        }
        Ok(out)
    }

    fn set_player_count(&mut self, players: u8) {
        if let Some(mut actions) = self.engine.world.get_resource_mut::<ScriptActions>() {
            actions.set_player_count(players);
        }
    }

    fn setup_local_players(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let players = args
            .get("players")
            .and_then(Value::as_u64)
            .and_then(|n| u8::try_from(n).ok())
            .filter(|n| (1..=MAX_LOCAL_PLAYERS).contains(n))
            .ok_or_else(|| format!("« players » : entier de 1 à {MAX_LOCAL_PLAYERS} attendu"))?;
        let path = self.assets_root.join(INPUT_FILE);
        let mut map = load(&path)?;
        let mut settings = map.settings();
        settings.players = players;
        map.set_settings(settings)?;

        let world = &mut self.engine.world;
        // Caméras de la scène : (ID, joueur s'il est déjà donné, 3D).
        let mut cameras: Vec<(EntityId, Option<PlayerView>, bool)> = Vec::new();
        let mut sprites = false;
        for id in existing_ids(world) {
            let Ok(entity) = entity_by_id(world, id) else {
                continue;
            };
            let view = world.get::<PlayerView>(entity).copied();
            let is_3d = world.get::<Camera3d>(entity).is_some();
            sprites |= world.get::<Sprite>(entity).is_some();
            if view.is_some() || is_3d {
                cameras.push((id, view, is_3d));
            }
        }
        let three = match args.get("dimension").and_then(Value::as_str) {
            Some("3d") => true,
            Some("2d") => false,
            Some(other) => {
                return Err(format!("dimension « {other} » inconnue : 3d ou 2d"));
            }
            None => cameras.iter().any(|c| c.2) || !sprites,
        };
        let height = args.get("view_height").and_then(Value::as_f64);
        let mut commands = vec![write(&path, &map)?];
        let mut created = Vec::new();
        let mut report = Vec::new();
        let mut next_id = existing_ids(world).iter().map(|i| i.0).max().unwrap_or(0);
        let to_json = |view: &PlayerView| serde_json::to_value(view).map_err(|e| e.to_string());
        for player in 1..=players {
            let mine = cameras
                .iter()
                .position(|(_, v, is_3d)| *is_3d == three && v.is_some_and(|v| v.player == player))
                .or_else(|| {
                    cameras
                        .iter()
                        .position(|(_, v, is_3d)| three && *is_3d && v.is_none())
                });
            if let Some(at) = mine {
                let (id, view, _) = cameras.remove(at);
                let mut new = view.unwrap_or_else(|| PlayerView::new(player));
                if let Some(h) = height {
                    new.view_height = h as f32;
                }
                if view != Some(new) {
                    commands.push(Command::SetComponent {
                        id,
                        name: "PlayerView".into(),
                        value: to_json(&new)?,
                    });
                }
                report.push(json!({ "player": player, "camera": id.0, "created": false }));
                continue;
            }
            let mut view = PlayerView::new(player);
            if let Some(h) = height {
                view.view_height = h as f32;
            }
            let mut components = SerializedComponents::new();
            components.insert(
                "Name".into(),
                serde_json::to_value(Name::new(format!("Caméra joueur {player}")))
                    .map_err(|e| e.to_string())?,
            );
            components.insert("PlayerView".into(), to_json(&view)?);
            if three {
                // Côte à côte, un peu en hauteur : visible tout de suite, le script la déplace.
                let mut place = Transform3d::IDENTITY;
                place.translation = glam::Vec3::new(f32::from(player - 1) * 2.0, 1.7, 8.0);
                components.insert(
                    "Transform3d".into(),
                    serde_json::to_value(place).map_err(|e| e.to_string())?,
                );
                components.insert(
                    "Camera3d".into(),
                    serde_json::to_value(Camera3d::default()).map_err(|e| e.to_string())?,
                );
            } else {
                components.insert(
                    "Transform".into(),
                    serde_json::to_value(Transform::from_xy(0.0, 0.0))
                        .map_err(|e| e.to_string())?,
                );
            }
            next_id += 1;
            created.push(next_id);
            commands.push(Command::CreateEntity {
                id: Some(EntityId(next_id)),
                components,
                scene_order: None,
            });
            report.push(json!({ "player": player, "camera": next_id, "created": true }));
        }
        // Vues des joueurs en trop : retirées (l'entité reste si elle sert à autre chose).
        let mut removed = 0;
        for (id, view, _) in cameras.iter().filter(|(_, v, _)| v.is_some()) {
            if view.is_some_and(|v| v.player > players) {
                commands.push(Command::RemoveComponent {
                    id: *id,
                    name: "PlayerView".into(),
                });
                removed += 1;
            }
        }
        let label = format!("{players} joueur(s) sur cet écran");
        self.execute(
            client,
            "setup_local_players",
            Command::Batch {
                label: label.clone(),
                commands,
            },
        )?;
        self.sync_input_map()?;
        self.set_player_count(players);
        let value = json!({
            "players": report,
            "removed_views": removed,
            "actions": map.actions().collect::<Vec<_>>(),
            "hint": if map.actions().next().is_none() {
                "aucune action d'entrée : apply_input_preset en ajoute (shooter, platformer, driving)"
            } else {
                "dans un script : input.pressed(action, joueur), input.motion(négatif, positif, joueur), input.players()"
            },
        });
        Ok((
            vec![json_text(&value)],
            format!("{label}, {} caméra(s) créée(s)", created.len()),
        ))
    }

    /// Outils de ce module ; `None` si `tool` n'en fait pas partie.
    pub(crate) fn call_inputs(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        Some(match tool {
            "list_input_actions" => self.list_input_actions(args),
            "set_input_action" => self.set_input_action(client, args),
            "apply_input_preset" => self.apply_input_preset(client, args),
            "set_input_context" => self.set_input_context(client, args),
            "set_input_settings" => self.set_input_settings(client, args),
            "setup_local_players" => self.setup_local_players(client, args),
            _ => return None,
        })
    }
}
