//! Outils MCP des données de jeu de la phase 7 : actions d'entrée (`input.toml`),
//! traductions (`<langue>.json`) et vérification des sons.
//!
//! Ce sont des fichiers texte du projet (comme les scripts) : écrits directement, avec
//! confirmation avant écrasement, puis relus par le jeu. Chemins relatifs au dossier des assets.

use std::path::{Component, Path, PathBuf};

use se_i18n::{LOCALE_VERSION, LocaleFile, Translator};
use se_input::{Binding, InputMap, key_names, pad_axis_names, pad_button_names};
use serde_json::{Map, Value, json};

use crate::{Permission, ToolContent, ToolDef};

type Out = Result<(Vec<ToolContent>, String), String>;

fn object(properties: Value, required: &[&str]) -> Value {
    json!({ "type": "object", "properties": properties, "required": required })
}

/// Définitions des outils de ce module.
#[must_use]
pub fn defs() -> Vec<ToolDef> {
    use Permission::{Read, Scripts};
    vec![
        ToolDef {
            name: "list_input_actions",
            description: "Liste les actions d'un fichier d'entrées (défaut : input.toml du projet, sinon pong/input.toml) et leurs liaisons, plus les noms de touches, boutons et axes acceptés. Le jeu lit des actions (ex. « p1_up »), jamais des touches.",
            schema: object(
                json!({ "file": { "type": "string", "description": "Chemin .toml relatif aux assets" } }),
                &[],
            ),
            permission: Read,
        },
        ToolDef {
            name: "set_input_action",
            description: "Crée ou remplace une action dans un fichier d'entrées (créé s'il manque). Liaisons : « Key:KeyW » (touche physique, KeyW = Z en AZERTY), « Pad:South » (bouton A), « PadAxis:LeftStickY+ ». Remplacer une action existante demande `confirm: true`. Liste vide = supprimer l'action (confirmation requise).",
            schema: object(
                json!({
                    "file": { "type": "string" },
                    "action": { "type": "string" },
                    "bindings": { "type": "array", "items": { "type": "string" } },
                    "confirm": { "type": "boolean" }
                }),
                &["file", "action", "bindings"],
            ),
            permission: Scripts,
        },
        ToolDef {
            name: "list_translations",
            description: "Liste les langues d'un dossier de traductions (un <langue>.json par langue), leurs textes et les clés manquantes par rapport à la langue de secours (défaut « en »).",
            schema: object(
                json!({ "dir": { "type": "string", "description": "Dossier relatif aux assets, ex. pong/i18n" }, "fallback": { "type": "string" } }),
                &["dir"],
            ),
            permission: Read,
        },
        ToolDef {
            name: "set_translation",
            description: "Écrit le texte d'une clé dans une langue (fichier <dir>/<language>.json, créé s'il manque : donner alors `name`, ex. « Français »). `{nom}` dans le texte est remplacé par les arguments du jeu. Remplacer un texte existant demande `confirm: true`.",
            schema: object(
                json!({
                    "dir": { "type": "string" },
                    "language": { "type": "string" },
                    "key": { "type": "string" },
                    "text": { "type": "string" },
                    "name": { "type": "string" },
                    "confirm": { "type": "boolean" }
                }),
                &["dir", "language", "key", "text"],
            ),
            permission: Scripts,
        },
        ToolDef {
            name: "check_sound",
            description: "Décode un son (.ogg ou .wav, relatif aux assets) et renvoie sa durée, sa fréquence, sa crête et son niveau moyen (0 à 1) : permet de vérifier un son sans l'écouter (crête ~0 = silencieux, 1 = saturé).",
            schema: object(json!({ "path": { "type": "string" } }), &["path"]),
            permission: Read,
        },
    ]
}

/// Exécute un outil de ce module ; `None` si l'outil n'en fait pas partie.
pub fn call(assets: &Path, tool: &str, args: &Map<String, Value>) -> Option<Out> {
    Some(match tool {
        "list_input_actions" => list_input_actions(assets, args),
        "set_input_action" => set_input_action(assets, args),
        "list_translations" => list_translations(assets, args),
        "set_translation" => set_translation(assets, args),
        "check_sound" => check_sound(assets, args),
        _ => return None,
    })
}

fn arg<'a>(args: &'a Map<String, Value>, name: &str) -> Result<&'a str, String> {
    args.get(name)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("argument « {name} » manquant (texte attendu)"))
}

fn confirmed(args: &Map<String, Value>) -> bool {
    args.get("confirm").and_then(Value::as_bool) == Some(true)
}

/// Chemin relatif sûr sous `root` (pas de `..` ni de racine), avec une extension parmi `exts`.
fn safe(root: &Path, rel: &str, exts: &[&str]) -> Result<PathBuf, String> {
    let p = Path::new(rel);
    if rel.is_empty() || !p.components().all(|c| matches!(c, Component::Normal(_))) {
        return Err(format!(
            "chemin « {rel} » refusé : il doit être relatif à « {} », sans « .. » ni racine",
            root.display()
        ));
    }
    if !exts.is_empty() && !p.extension().is_some_and(|e| exts.iter().any(|x| e == *x)) {
        return Err(format!(
            "chemin « {rel} » refusé : extension attendue {}",
            exts.iter()
                .map(|e| format!(".{e}"))
                .collect::<Vec<_>>()
                .join(" ou ")
        ));
    }
    Ok(root.join(p))
}

fn json_out(value: &Value, summary: String) -> Out {
    Ok((
        vec![ToolContent::Text(
            serde_json::to_string_pretty(value).unwrap_or_default(),
        )],
        summary,
    ))
}

fn map_json(map: &InputMap) -> Value {
    let actions: Map<String, Value> = map
        .actions()
        .map(|a| {
            let list = map
                .bindings(a)
                .iter()
                .map(|b| Value::String(b.to_string()))
                .collect();
            (a.to_owned(), Value::Array(list))
        })
        .collect();
    Value::Object(actions)
}

fn list_input_actions(assets: &Path, args: &Map<String, Value>) -> Out {
    let rel = args
        .get("file")
        .and_then(Value::as_str)
        // Phase 43 : le fichier du projet (celui que lit le jeu) d'abord.
        .unwrap_or(if assets.join("input.toml").exists() {
            "input.toml"
        } else {
            "pong/input.toml"
        });
    let path = safe(assets, rel, &["toml"])?;
    let map = if path.exists() {
        InputMap::load(&path).map_err(|e| e.to_string())?
    } else {
        InputMap::new()
    };
    let value = json!({
        "file": rel,
        "exists": path.exists(),
        "actions": map_json(&map),
        "accepted": {
            "Key": key_names(),
            "Pad": pad_button_names(),
            "PadAxis": pad_axis_names().iter().map(|a| format!("{a}+ / {a}-")).collect::<Vec<_>>(),
        }
    });
    let n = map.actions().count();
    json_out(&value, format!("{n} action(s) dans « {rel} »"))
}

fn set_input_action(assets: &Path, args: &Map<String, Value>) -> Out {
    let rel = arg(args, "file")?;
    let action = arg(args, "action")?;
    if action.is_empty()
        || !action
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        return Err(format!(
            "action « {action} » refusée : lettres, chiffres et _ seulement (ex. p1_up)"
        ));
    }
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
    let path = safe(assets, rel, &["toml"])?;
    let old = if path.exists() {
        InputMap::load(&path).map_err(|e| e.to_string())?
    } else {
        InputMap::new()
    };
    if old.contains(action) && !confirmed(args) {
        let current: Vec<String> = old
            .bindings(action)
            .iter()
            .map(ToString::to_string)
            .collect();
        return Err(format!(
            "confirmation requise : l'action « {action} » existe déjà ({}). Rappelez set_input_action avec \"confirm\": true pour la remplacer",
            current.join(", ")
        ));
    }
    // Reconstruit la carte en remplaçant l'action (ordre trié conservé par InputMap).
    let mut map = InputMap::new();
    for a in old.actions().filter(|a| *a != action) {
        map = map.with(a, old.bindings(a).iter().cloned());
    }
    let removed = bindings.is_empty();
    if !removed {
        map = map.with(action, bindings);
    }
    let text = map.to_toml_string().map_err(|e| e.to_string())?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    std::fs::write(&path, text).map_err(|e| format!("écriture impossible : {e}"))?;
    let summary = if removed {
        format!("action « {action} » supprimée de « {rel} »")
    } else {
        format!("action « {action} » écrite dans « {rel} »")
    };
    json_out(&json!({ "file": rel, "actions": map_json(&map) }), summary)
}

fn list_translations(assets: &Path, args: &Map<String, Value>) -> Out {
    let rel = arg(args, "dir")?;
    let dir = safe(assets, rel, &[])?;
    let fallback = args.get("fallback").and_then(Value::as_str).unwrap_or("en");
    let tr = Translator::load_dir(&dir, fallback).map_err(|e| e.to_string())?;
    let mut languages = Map::new();
    for lang in tr.languages() {
        let file =
            Translator::read_file(dir.join(format!("{lang}.json"))).map_err(|e| e.to_string())?;
        languages.insert(
            lang.clone(),
            json!({ "name": file.name, "strings": file.strings, "missing": tr.missing_keys(&lang) }),
        );
    }
    let n = languages.len();
    json_out(
        &json!({ "dir": rel, "fallback": fallback, "languages": languages }),
        format!("{n} langue(s) dans « {rel} »"),
    )
}

fn set_translation(assets: &Path, args: &Map<String, Value>) -> Out {
    let rel = arg(args, "dir")?;
    let language = arg(args, "language")?;
    let key = arg(args, "key")?;
    let text = arg(args, "text")?;
    if language.is_empty()
        || !language
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-')
    {
        return Err(format!(
            "langue « {language} » refusée : code attendu (fr, en, pt-BR…)"
        ));
    }
    let path = safe(assets, &format!("{rel}/{language}.json"), &["json"])?;
    let mut file = if path.exists() {
        Translator::read_file(&path).map_err(|e| e.to_string())?
    } else {
        let name = args.get("name").and_then(Value::as_str).ok_or_else(|| {
            format!(
                "la langue « {language} » n'existe pas encore : donner `name` (nom affiché, ex. « Español ») pour créer {rel}/{language}.json"
            )
        })?;
        LocaleFile {
            version: LOCALE_VERSION,
            language: language.to_owned(),
            name: name.to_owned(),
            strings: std::collections::BTreeMap::new(),
        }
    };
    if let Some(old) = file.strings.get(key)
        && old != text
        && !confirmed(args)
    {
        return Err(format!(
            "confirmation requise : « {key} » vaut déjà « {old} » en {language}. Rappelez set_translation avec \"confirm\": true pour le remplacer"
        ));
    }
    file.strings.insert(key.to_owned(), text.to_owned());
    let json = serde_json::to_string_pretty(&file).map_err(|e| e.to_string())?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    std::fs::write(&path, json + "\n").map_err(|e| format!("écriture impossible : {e}"))?;
    let summary = format!("« {key} » = « {text} » ({language})");
    Ok((vec![ToolContent::Text(summary.clone())], summary))
}

fn check_sound(assets: &Path, args: &Map<String, Value>) -> Out {
    let rel = arg(args, "path")?;
    let path = safe(assets, rel, &["ogg", "wav"])?;
    let info = se_audio::sound_info(&path).map_err(|e| e.to_string())?;
    let summary = format!(
        "« {rel} » : {:.2} s, crête {:.2}, niveau moyen {:.3}",
        info.duration_secs, info.peak, info.rms
    );
    json_out(&json!({ "path": rel, "info": info }), summary)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(v: Value) -> Map<String, Value> {
        v.as_object().cloned().unwrap()
    }

    fn temp() -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "se_mcp_game_data_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn input_actions_roundtrip_with_confirmation() {
        let root = temp();
        let set = |a: Value| call(&root, "set_input_action", &args(a)).unwrap();
        set(json!({"file": "jeu/input.toml", "action": "jump", "bindings": ["Key:Space", "Pad:South"]})).unwrap();
        let err =
            set(json!({"file": "jeu/input.toml", "action": "jump", "bindings": ["Key:KeyJ"]}))
                .unwrap_err();
        assert!(
            err.contains("confirm") && err.contains("Key:Space"),
            "{err}"
        );
        set(json!({"file": "jeu/input.toml", "action": "jump", "bindings": ["Key:KeyJ"], "confirm": true})).unwrap();
        let err =
            set(json!({"file": "jeu/input.toml", "action": "fire", "bindings": ["Key:Espace"]}))
                .unwrap_err();
        assert!(err.contains("Espace"), "{err}");
        let map = InputMap::load(root.join("jeu/input.toml")).unwrap();
        assert_eq!(map.bindings("jump")[0].to_string(), "Key:KeyJ");
        let (content, summary) = call(
            &root,
            "list_input_actions",
            &args(json!({"file": "jeu/input.toml"})),
        )
        .unwrap()
        .unwrap();
        assert!(summary.contains("1 action"));
        assert!(matches!(&content[0], ToolContent::Text(t) if t.contains("KeyJ")));
        assert!(
            call(
                &root,
                "set_input_action",
                &args(json!({"file": "../x.toml", "action": "a", "bindings": []}))
            )
            .unwrap()
            .is_err()
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn translations_create_and_report_missing() {
        let root = temp();
        let set = |a: Value| call(&root, "set_translation", &args(a)).unwrap();
        set(json!({"dir": "i18n", "language": "en", "key": "menu.play", "text": "Play", "name": "English"})).unwrap();
        set(json!({"dir": "i18n", "language": "en", "key": "menu.quit", "text": "Quit"})).unwrap();
        let err =
            set(json!({"dir": "i18n", "language": "fr", "key": "menu.play", "text": "Jouer"}))
                .unwrap_err();
        assert!(err.contains("name"), "{err}");
        set(json!({"dir": "i18n", "language": "fr", "key": "menu.play", "text": "Jouer", "name": "Français"})).unwrap();
        assert!(
            set(json!({"dir": "i18n", "language": "fr", "key": "menu.play", "text": "Lancer"}))
                .is_err()
        );
        let (content, _) = call(&root, "list_translations", &args(json!({"dir": "i18n"})))
            .unwrap()
            .unwrap();
        let ToolContent::Text(text) = &content[0] else {
            panic!()
        };
        let v: Value = serde_json::from_str(text).unwrap();
        assert_eq!(v["languages"]["fr"]["missing"], json!(["menu.quit"]));
        assert_eq!(v["languages"]["fr"]["strings"]["menu.play"], "Jouer");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn check_sound_reads_assets() {
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let (_, summary) = call(
            &assets,
            "check_sound",
            &args(json!({"path": "audio/bounce.ogg"})),
        )
        .unwrap()
        .unwrap();
        assert!(summary.contains("bounce.ogg"), "{summary}");
        let err = call(
            &assets,
            "check_sound",
            &args(json!({"path": "audio/absent.ogg"})),
        )
        .unwrap()
        .unwrap_err();
        assert!(err.contains("absent.ogg"), "{err}");
        assert!(call(&assets, "outil_inconnu", &Map::new()).is_none());
    }
}
