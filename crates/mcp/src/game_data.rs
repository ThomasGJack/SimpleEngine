//! Outils MCP des données de jeu de la phase 7 : traductions (`<langue>.json`) et vérification
//! des sons. Les entrées (`input.toml`) sont dans `inputs`.
//!
//! Ce sont des fichiers texte du projet (comme les scripts) : écrits directement, avec
//! confirmation avant écrasement, puis relus par le jeu. Chemins relatifs au dossier des assets.

use std::path::{Component, Path, PathBuf};

use se_i18n::{LocaleFile, Translator};
use serde_json::{Map, Value, json};

use crate::dispatch::FileChange;
use crate::{Permission, ToolContent, ToolDef, ToolHints};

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
            name: "list_translations",
            description: "Liste les langues d'un dossier de traductions (un <langue>.json par langue), leurs textes et les clés manquantes par rapport à la langue de secours (défaut « en »).",
            schema: object(
                json!({ "dir": { "type": "string", "description": "Dossier relatif aux assets, ex. pong/i18n" }, "fallback": { "type": "string" } }),
                &["dir"],
            ),
            permission: Read,
            hints: ToolHints::READ,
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
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "check_sound",
            description: "Décode un son (.ogg ou .wav, relatif aux assets) et renvoie sa durée, sa fréquence, sa crête et son niveau moyen (0 à 1) : permet de vérifier un son sans l'écouter (crête ~0 = silencieux, 1 = saturé).",
            schema: object(json!({ "path": { "type": "string" } }), &["path"]),
            permission: Read,
            hints: ToolHints::READ,
        },
    ]
}

/// Exécute un outil de ce module ; `None` si l'outil n'en fait pas partie.
pub fn call(assets: &Path, tool: &str, args: &Map<String, Value>) -> Option<Out> {
    Some(match tool {
        "list_translations" => list_translations(assets, args),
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

/// Prépare `set_translation` ; l'appelant écrit le fichier par une commande annulable.
pub(crate) fn set_translation(
    assets: &Path,
    args: &Map<String, Value>,
) -> Result<FileChange, String> {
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
        LocaleFile::new(language, name)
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
    let summary = format!("« {key} » = « {text} » ({language})");
    Ok(FileChange {
        path,
        contents: (json + "\n").into_bytes(),
        answer: (vec![ToolContent::Text(summary.clone())], summary),
    })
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
    fn translations_create_and_report_missing() {
        let root = temp();
        let set = |a: Value| set_translation(&root, &args(a)).and_then(FileChange::write);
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
