//! Outils MCP de la phase 64 : traduction par l'IA (sans service payant : l'IA connectée
//! traduit elle-même) et accessibilité.
//!
//! Boucle type : `translation_coverage` → `list_missing_translations` (clés, texte source,
//! contexte, arguments `{…}` à garder, formes de pluriel attendues) → `set_translations` (lot)
//! → `translation_coverage` jusqu'à 100 %. Puis `set_language` pour voir le résultat en jeu.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};

use bevy_ecs::world::World;
use se_i18n::{
    LocaleFile, SUPPORTED_LANGUAGES, Translator, language_coverage, language_info, placeholders,
    plural_categories, required_keys,
};
use se_script::ScriptI18n;
use se_ui::{ACCESSIBILITY_FILE, AccessibilitySettings};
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
    use Permission::{Read, Run, Scripts};
    vec![
        ToolDef {
            name: "translation_coverage",
            description: "Rapport de couverture d'un dossier de traductions (un <langue>.json par langue) par rapport à la langue de référence (défaut « en ») : % traduit, clés manquantes, clés en trop, arguments {…} oubliés, et langues livrées par le moteur pas encore créées (fr, en, es, de, it, pt-BR, ru, pl, ja, zh-CN).",
            schema: object(
                json!({ "dir": { "type": "string", "description": "Dossier relatif aux assets, ex. pong/i18n" }, "fallback": { "type": "string" } }),
                &["dir"],
            ),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "list_missing_translations",
            description: "Ce qu'il reste à traduire, prêt pour l'IA : pour chaque langue (ou `language`), les clés manquantes avec le texte source, la note de contexte, les arguments {…} à recopier tels quels et les formes de pluriel attendues par la langue (ex. ru : .one/.few/.many/.other, ja : .other seulement). Une langue livrée absente est listée en entier (créer avec set_translations + `name`). `limit` : 200 clés par défaut.",
            schema: object(
                json!({
                    "dir": { "type": "string" },
                    "language": { "type": "string" },
                    "fallback": { "type": "string" },
                    "limit": { "type": "integer", "minimum": 1 }
                }),
                &["dir"],
            ),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "set_translations",
            description: "Écrit plusieurs traductions d'un coup dans <dir>/<language>.json (créé s'il manque : `name` facultatif pour une langue livrée, sinon obligatoire). `strings` : {clé: texte}. Refuse un texte qui oublie ou invente un argument {…} du texte source. Remplacer des textes existants différents demande `confirm: true`. Renvoie la couverture de la langue après écriture.",
            schema: object(
                json!({
                    "dir": { "type": "string" },
                    "language": { "type": "string" },
                    "name": { "type": "string" },
                    "strings": { "type": "object", "additionalProperties": { "type": "string" } },
                    "fallback": { "type": "string" },
                    "confirm": { "type": "boolean" }
                }),
                &["dir", "language", "strings"],
            ),
            permission: Scripts,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "set_language",
            description: "Change la langue du jeu en cours (traductions vues par les scripts : i18n.t). Erreur avec la liste des langues chargées si le code est inconnu.",
            schema: object(json!({ "language": { "type": "string" } }), &["language"]),
            permission: Run,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "get_accessibility",
            description: "Lit les réglages d'accessibilité par défaut du projet (assets/accessibility.toml, ou `file`) : taille du texte, contraste élevé, filtre daltonisme (none, protanopia, deuteranopia, tritanopia, grayscale ; mode correction ou simulation), sous-titres, légendes des sons, mouvement réduit. Renvoie aussi les valeurs acceptées.",
            schema: object(json!({ "file": { "type": "string" } }), &[]),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "set_accessibility",
            description: "Modifie les réglages d'accessibilité par défaut du projet (assets/accessibility.toml, ou `file`) : `values` ne contient que les champs à changer, ex. {\"text_scale\": 1.5, \"color_filter\": \"deuteranopia\", \"sound_captions\": true}. Valeurs vérifiées (bornes données en cas d'erreur). Le jeu relit le fichier. Pour vérifier la lisibilité d'un jeu pour les daltoniens, préférer screenshot avec `color_vision`.",
            schema: object(
                json!({ "values": { "type": "object" }, "file": { "type": "string" } }),
                &["values"],
            ),
            permission: Scripts,
            hints: ToolHints::SET,
        },
    ]
}

/// Exécute un outil de ce module ; `None` si l'outil n'en fait pas partie.
pub fn call(
    world: &mut World,
    assets: &Path,
    tool: &str,
    args: &Map<String, Value>,
) -> Option<Out> {
    Some(match tool {
        "translation_coverage" => coverage(assets, args),
        "list_missing_translations" => list_missing(assets, args),
        "set_language" => set_language(world, args),
        "get_accessibility" => get_accessibility(assets, args),
        _ => return None,
    })
}

fn arg<'a>(args: &'a Map<String, Value>, name: &str) -> Result<&'a str, String> {
    args.get(name)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("argument « {name} » manquant (texte attendu)"))
}

fn safe(root: &Path, rel: &str) -> Result<PathBuf, String> {
    let p = Path::new(rel);
    if rel.is_empty() || !p.components().all(|c| matches!(c, Component::Normal(_))) {
        return Err(format!(
            "chemin « {rel} » refusé : il doit être relatif à « {} », sans « .. » ni racine",
            root.display()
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

/// Lit tous les fichiers de langue d'un dossier (aucun : liste vide).
fn read_dir(dir: &Path) -> Result<BTreeMap<String, LocaleFile>, String> {
    if !dir.is_dir() {
        return Ok(BTreeMap::new());
    }
    let mut out = BTreeMap::new();
    let entries = std::fs::read_dir(dir).map_err(|e| format!("« {} » : {e}", dir.display()))?;
    for entry in entries.filter_map(Result::ok) {
        let path = entry.path();
        if path.extension().is_some_and(|e| e == "json") {
            let file = Translator::read_file(&path).map_err(|e| e.to_string())?;
            out.insert(file.language.clone(), file);
        }
    }
    Ok(out)
}

fn reference<'a>(
    files: &'a BTreeMap<String, LocaleFile>,
    fallback: &str,
    rel: &str,
) -> Result<&'a LocaleFile, String> {
    files.get(fallback).ok_or_else(|| {
        format!(
            "langue de référence « {fallback} » absente de « {rel} » ; langues présentes : {}",
            if files.is_empty() {
                "aucune".to_owned()
            } else {
                files.keys().cloned().collect::<Vec<_>>().join(", ")
            }
        )
    })
}

fn absent_supported(files: &BTreeMap<String, LocaleFile>) -> Vec<Value> {
    SUPPORTED_LANGUAGES
        .iter()
        .filter(|l| !files.contains_key(l.code))
        .map(|l| json!({ "language": l.code, "name": l.native_name }))
        .collect()
}

fn coverage(assets: &Path, args: &Map<String, Value>) -> Out {
    let rel = arg(args, "dir")?;
    let fallback = args.get("fallback").and_then(Value::as_str).unwrap_or("en");
    let files = read_dir(&safe(assets, rel)?)?;
    let reference = reference(&files, fallback, rel)?;
    let languages: Vec<_> = files
        .values()
        .map(|l| language_coverage(reference, l))
        .collect();
    let complete = languages.iter().filter(|c| c.is_complete()).count();
    let absent = absent_supported(&files);
    let summary = format!(
        "« {rel} » : {complete}/{} langue(s) complète(s), {} langue(s) livrée(s) à créer",
        languages.len(),
        absent.len()
    );
    json_out(
        &json!({ "dir": rel, "fallback": fallback, "languages": languages, "supported_languages_missing": absent }),
        summary,
    )
}

fn list_missing(assets: &Path, args: &Map<String, Value>) -> Out {
    let rel = arg(args, "dir")?;
    let fallback = args.get("fallback").and_then(Value::as_str).unwrap_or("en");
    let limit = args
        .get("limit")
        .and_then(Value::as_u64)
        .map_or(200, |n| usize::try_from(n).unwrap_or(usize::MAX));
    let files = read_dir(&safe(assets, rel)?)?;
    let reference = reference(&files, fallback, rel)?;
    let targets: Vec<String> = match args.get("language").and_then(Value::as_str) {
        Some(l) => vec![l.to_owned()],
        None => files
            .keys()
            .cloned()
            .chain(
                SUPPORTED_LANGUAGES
                    .iter()
                    .map(|l| l.code.to_owned())
                    .filter(|c| !files.contains_key(c)),
            )
            .filter(|l| l != fallback)
            .collect(),
    };
    let mut remaining = limit;
    let mut total = 0;
    let mut out = Vec::new();
    for lang in targets {
        let have = files.get(&lang);
        let missing: Vec<_> = required_keys(reference, &lang)
            .into_iter()
            .filter(|r| have.is_none_or(|f| !f.strings.contains_key(&r.key)))
            .collect();
        total += missing.len();
        let shown: Vec<_> = missing.into_iter().take(remaining).collect();
        remaining -= shown.len();
        let name = have
            .map(|f| f.name.clone())
            .or_else(|| language_info(&lang).map(|l| l.native_name.to_owned()));
        out.push(json!({
            "language": lang,
            "name": name,
            "file_exists": have.is_some(),
            "plural_forms": plural_categories(&lang).iter().map(|c| c.suffix()).collect::<Vec<_>>(),
            "missing": shown,
        }));
    }
    let summary = format!("« {rel} » : {total} texte(s) à traduire");
    json_out(
        &json!({
            "dir": rel,
            "fallback": fallback,
            "instructions": "Traduire `source` dans la langue cible, recopier les arguments {…} à l'identique, respecter la note `context` (longueur, ton), garder « < » « > » autour des valeurs réglables, puis appeler set_translations par langue.",
            "languages": out,
            "truncated": total > limit,
        }),
        summary,
    )
}

/// Prépare `set_translations` ; l'appelant écrit le fichier par une commande annulable.
pub(crate) fn set_translations(
    assets: &Path,
    args: &Map<String, Value>,
) -> Result<FileChange, String> {
    let rel = arg(args, "dir")?;
    let language = arg(args, "language")?;
    let fallback = args.get("fallback").and_then(Value::as_str).unwrap_or("en");
    if language.is_empty()
        || !language
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-')
    {
        return Err(format!(
            "langue « {language} » refusée : code attendu (fr, en, pt-BR…)"
        ));
    }
    let strings = args
        .get("strings")
        .and_then(Value::as_object)
        .ok_or("argument « strings » manquant (objet {clé: texte} attendu)")?;
    if strings.is_empty() {
        return Err("« strings » est vide : rien à écrire".to_owned());
    }
    let dir = safe(assets, rel)?;
    let files = read_dir(&dir)?;
    let path = dir.join(format!("{language}.json"));
    let mut file = match files.get(language) {
        Some(f) => f.clone(),
        None => {
            let name = args
                .get("name")
                .and_then(Value::as_str)
                .map(str::to_owned)
                .or_else(|| language_info(language).map(|l| l.native_name.to_owned()))
                .ok_or_else(|| {
                    format!(
                        "la langue « {language} » n'existe pas encore et n'est pas livrée : donner `name` (nom affiché, ex. « Nederlands »)"
                    )
                })?;
            LocaleFile::new(language, &name)
        }
    };
    // Arguments attendus par clé (référence, pluriels adaptés à la langue).
    let expected: BTreeMap<String, BTreeSet<String>> = files
        .get(fallback)
        .map(|r| {
            required_keys(r, language)
                .into_iter()
                .map(|k| (k.key, k.placeholders.into_iter().collect()))
                .collect()
        })
        .unwrap_or_default();
    let mut errors = Vec::new();
    let mut overwrites = Vec::new();
    let mut unknown = Vec::new();
    let mut new_strings = Vec::new();
    for (key, value) in strings {
        let Some(text) = value.as_str() else {
            errors.push(format!("« {key} » : texte attendu"));
            continue;
        };
        match expected.get(key) {
            Some(want) => {
                let have = placeholders(text);
                if *want != have {
                    let fmt = |s: &BTreeSet<String>| {
                        s.iter()
                            .map(|p| format!("{{{p}}}"))
                            .collect::<Vec<_>>()
                            .join(", ")
                    };
                    errors.push(format!(
                        "« {key} » : arguments attendus [{}], trouvés [{}]",
                        fmt(want),
                        fmt(&have)
                    ));
                    continue;
                }
            }
            None if !expected.is_empty() => unknown.push(key.clone()),
            None => {}
        }
        if let Some(old) = file.strings.get(key)
            && old != text
        {
            overwrites.push(format!("« {key} » = « {old} »"));
        }
        new_strings.push((key.clone(), text.to_owned()));
    }
    if !errors.is_empty() {
        return Err(format!(
            "rien n'a été écrit : {} ; corriger puis rappeler set_translations",
            errors.join(" ; ")
        ));
    }
    if !overwrites.is_empty() && args.get("confirm").and_then(Value::as_bool) != Some(true) {
        return Err(format!(
            "confirmation requise : {} texte(s) existant(s) seraient remplacés ({}). Rappeler avec \"confirm\": true",
            overwrites.len(),
            overwrites.join(", ")
        ));
    }
    let count = new_strings.len();
    file.strings.extend(new_strings);
    let cov = files.get(fallback).map(|r| language_coverage(r, &file));
    let percent = cov.as_ref().map_or(100.0, |c| c.percent);
    let summary = format!("{count} texte(s) écrit(s) en {language} ; couverture {percent} %");
    let answer = json_out(
        &json!({ "file": format!("{rel}/{language}.json"), "written": count, "unknown_keys": unknown, "coverage": cov }),
        summary,
    )?;
    Ok(FileChange {
        path,
        contents: file.to_json().into_bytes(),
        answer,
    })
}

fn set_language(world: &mut World, args: &Map<String, Value>) -> Out {
    let language = arg(args, "language")?;
    let Some(mut i18n) = world.get_resource_mut::<ScriptI18n>() else {
        return Err(
            "aucune traduction chargée dans ce jeu : ajouter des fichiers assets/i18n/<langue>.json (set_translations avec dir « i18n »)".to_owned(),
        );
    };
    i18n.0.set_language(language).map_err(|e| e.to_string())?;
    let name = i18n.0.language_name().to_owned();
    let summary = format!("langue du jeu : {language} ({name})");
    Ok((vec![ToolContent::Text(summary.clone())], summary))
}

fn accessibility_path(assets: &Path, args: &Map<String, Value>) -> Result<PathBuf, String> {
    let rel = args
        .get("file")
        .and_then(Value::as_str)
        .unwrap_or(ACCESSIBILITY_FILE);
    if !Path::new(rel).extension().is_some_and(|e| e == "toml") {
        return Err(format!("« {rel} » refusé : fichier .toml attendu"));
    }
    safe(assets, rel)
}

fn accessibility_json(settings: &AccessibilitySettings, rel: &Path) -> Value {
    json!({
        "file": rel.display().to_string(),
        "settings": settings,
        "accepted": {
            "text_scale": [se_ui::TEXT_SCALE_RANGE.0, se_ui::TEXT_SCALE_RANGE.1],
            "subtitle_scale": [se_ui::SUBTITLE_SCALE_RANGE.0, se_ui::SUBTITLE_SCALE_RANGE.1],
            "color_filter": se_render::ColorFilter::ALL.map(se_render::ColorFilter::name),
            "color_filter_mode": ["correction", "simulation"],
            "color_filter_strength": [0.0, 1.0],
        }
    })
}

fn get_accessibility(assets: &Path, args: &Map<String, Value>) -> Out {
    let path = accessibility_path(assets, args)?;
    let settings = AccessibilitySettings::load_or_default(&path).map_err(|e| e.to_string())?;
    let rel = path.strip_prefix(assets).unwrap_or(&path).to_path_buf();
    let summary = format!(
        "accessibilité : texte ×{}, filtre {}, sous-titres {}",
        settings.text_scale,
        settings.color_filter.name(),
        if settings.subtitles { "oui" } else { "non" }
    );
    json_out(&accessibility_json(&settings, &rel), summary)
}

/// Changement demandé à `set_accessibility`, vérifié mais pas encore écrit.
pub(crate) struct AccessibilityChange {
    pub path: PathBuf,
    pub settings: AccessibilitySettings,
    pub answer: (Vec<ToolContent>, String),
}

/// Prépare `set_accessibility` ; l'appelant écrit le fichier par une commande annulable.
pub(crate) fn accessibility_change(
    assets: &Path,
    args: &Map<String, Value>,
) -> Result<AccessibilityChange, String> {
    let values = args
        .get("values")
        .and_then(Value::as_object)
        .ok_or("argument « values » manquant (objet des champs à changer)")?;
    let path = accessibility_path(assets, args)?;
    let current = AccessibilitySettings::load_or_default(&path).map_err(|e| e.to_string())?;
    let mut merged = serde_json::to_value(&current).map_err(|e| e.to_string())?;
    let fields: Vec<String> = merged
        .as_object()
        .map(|o| o.keys().cloned().collect())
        .unwrap_or_default();
    if let Some(obj) = merged.as_object_mut() {
        for (k, v) in values {
            if !fields.contains(k) || k == "version" {
                return Err(format!(
                    "champ « {k} » inconnu ; champs : {}",
                    fields
                        .iter()
                        .filter(|f| *f != "version")
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(", ")
                ));
            }
            obj.insert(k.clone(), v.clone());
        }
    }
    let settings: AccessibilitySettings =
        serde_json::from_value(merged).map_err(|e| format!("valeur invalide : {e}"))?;
    settings.validate().map_err(|e| e.to_string())?;
    let rel = path.strip_prefix(assets).unwrap_or(&path).to_path_buf();
    let summary = format!(
        "accessibilité enregistrée dans « {} » ({} champ(s) changé(s))",
        rel.display(),
        values.len()
    );
    let answer = json_out(&accessibility_json(&settings, &rel), summary)?;
    Ok(AccessibilityChange {
        path,
        settings,
        answer,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(v: Value) -> Map<String, Value> {
        v.as_object().cloned().unwrap()
    }

    fn temp() -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "se_mcp_locale_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn text(out: &(Vec<ToolContent>, String)) -> Value {
        let ToolContent::Text(t) = &out.0[0] else {
            panic!()
        };
        serde_json::from_str(t).unwrap()
    }

    #[test]
    fn ai_translation_loop_reaches_full_coverage() {
        let root = temp();
        let mut world = World::new();
        let mut run = |tool: &str, a: Value| match tool {
            "set_translations" => set_translations(&root, &args(a)).and_then(FileChange::write),
            _ => call(&mut world, &root, tool, &args(a)).unwrap(),
        };
        run("set_translations", json!({"dir": "i18n", "language": "en", "strings": {
            "menu.play": "Play", "hud.score": "{player} scores", "lobby.players.one": "{count} player", "lobby.players.other": "{count} players"
        }})).unwrap();
        let missing = text(
            &run(
                "list_missing_translations",
                json!({"dir": "i18n", "language": "ru"}),
            )
            .unwrap(),
        );
        let keys: Vec<&str> = missing["languages"][0]["missing"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["key"].as_str().unwrap())
            .collect();
        assert_eq!(
            keys,
            [
                "hud.score",
                "lobby.players.few",
                "lobby.players.many",
                "lobby.players.one",
                "lobby.players.other",
                "menu.play"
            ]
        );
        assert_eq!(missing["languages"][0]["name"], "Русский");
        // Argument oublié : refusé, rien n'est écrit.
        let err = run(
            "set_translations",
            json!({"dir": "i18n", "language": "ja", "strings": {"hud.score": "得点"}}),
        )
        .unwrap_err();
        assert!(err.contains("{player}"), "{err}");
        let out = run("set_translations", json!({"dir": "i18n", "language": "ja", "strings": {
            "menu.play": "プレイ", "hud.score": "{player} の得点", "lobby.players.other": "{count} 人"
        }})).unwrap();
        assert!(out.1.contains("100 %"), "{}", out.1);
        let err = run(
            "set_translations",
            json!({"dir": "i18n", "language": "ja", "strings": {"menu.play": "遊ぶ"}}),
        )
        .unwrap_err();
        assert!(err.contains("confirm"), "{err}");
        let cov = text(&run("translation_coverage", json!({"dir": "i18n"})).unwrap());
        assert_eq!(
            cov["supported_languages_missing"].as_array().unwrap().len(),
            11
        );
        let err = run(
            "set_translations",
            json!({"dir": "i18n", "language": "nl", "strings": {"menu.play": "Spelen"}}),
        )
        .unwrap_err();
        assert!(err.contains("name"), "{err}");
        // set_language sans traductions chargées : message clair.
        assert!(
            run("set_language", json!({"language": "ja"}))
                .unwrap_err()
                .contains("i18n")
        );
        let tr = Translator::load_dir(root.join("i18n"), "en").unwrap();
        world.insert_resource(ScriptI18n(tr));
        call(
            &mut world,
            &root,
            "set_language",
            &args(json!({"language": "ja"})),
        )
        .unwrap()
        .unwrap();
        assert_eq!(world.resource::<ScriptI18n>().0.t("menu.play"), "プレイ");
        let err = call(
            &mut world,
            &root,
            "set_language",
            &args(json!({"language": "xx"})),
        )
        .unwrap()
        .unwrap_err();
        assert!(err.contains("en, ja"), "{err}");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn accessibility_get_and_set() {
        let root = temp();
        let mut world = World::new();
        let mut run = |tool: &str, a: Value| call(&mut world, &root, tool, &args(a)).unwrap();
        let v = text(&run("get_accessibility", json!({})).unwrap());
        assert_eq!(v["settings"]["text_scale"], json!(1.0));
        let change = |a: Value| accessibility_change(&root, &args(a));
        let new = change(json!({"values": {"text_scale": 1.5, "color_filter": "deuteranopia", "high_contrast": true}})).unwrap();
        new.settings.save(&new.path).unwrap();
        let saved = AccessibilitySettings::load_or_default(&root.join(ACCESSIBILITY_FILE)).unwrap();
        assert!(saved.high_contrast && (saved.text_scale - 1.5).abs() < 1e-6);
        assert_eq!(saved.color_filter, se_render::ColorFilter::Deuteranopia);
        let err = change(json!({"values": {"text_scale": 9.0}}))
            .err()
            .unwrap();
        assert!(err.contains("text_scale") && err.contains('2'), "{err}");
        let err = change(json!({"values": {"taille": 2}})).err().unwrap();
        assert!(err.contains("reduced_motion"), "{err}");
        let err = change(json!({"values": {"color_filter": "rouge"}}))
            .err()
            .unwrap();
        assert!(err.contains("rouge"), "{err}");
        std::fs::remove_dir_all(root).unwrap();
    }
}
