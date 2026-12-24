//! Outils MCP de Greffe (mods). Phase 86 : la case « moddable » du `.seproj`, cochée par
//! l'IA comme dans l'éditeur.
//!
//! Seule la section `[mods]` du fichier projet est réécrite : le reste (commentaires
//! compris) ne bouge pas.

use std::path::{Component, Path, PathBuf};

use se_build::{ModdableKind, ModsSettings, ProjectFile};
use serde_json::{Map, Value, json};

use crate::{Permission, ToolContent, ToolDef, ToolHints};

type Out = Result<(Vec<ToolContent>, String), String>;

/// Outils de ce module (groupe « Greffe (mods) » du catalogue).
pub const TOOLS: &[&str] = &["mod_moddable_list", "mod_set_moddable"];

fn object(properties: Value, required: &[&str]) -> Value {
    json!({ "type": "object", "properties": properties, "required": required })
}

/// Définitions des outils.
#[must_use]
pub fn defs() -> Vec<ToolDef> {
    let project = json!({ "type": "string", "description": "Fichier .seproj relatif à la racine (facultatif s'il n'y en a qu'un)" });
    vec![
        ToolDef {
            name: "mod_moddable_list",
            description: "Ce que le créateur du jeu ouvre aux mods (section [mods] du .seproj) : enabled, composants, prefabs, données, assets remplaçables, hooks, conversions totales. Les mods sont désactivés par défaut.",
            schema: object(json!({ "project": project }), &[]),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "mod_set_moddable",
            description: "Coche ou décoche la case « moddable » d'un élément : `kind` = component (nom de composant), prefab, data (scène ou table, motif `dossier/*.json` accepté), asset (asset remplaçable par chemin, motif accepté) ou hook (nom de hook Luau). `enabled` active ou désactive les mods du jeu ; `total_conversion` autorise les conversions totales. Réécrit seulement la section [mods] du .seproj ; le kit de mod est exporté au prochain build_game.",
            schema: object(
                json!({
                    "project": project,
                    "kind": { "type": "string", "enum": ["component", "prefab", "data", "asset", "hook"] },
                    "item": { "type": "string" },
                    "moddable": { "type": "boolean", "description": "défaut true" },
                    "enabled": { "type": "boolean" },
                    "total_conversion": { "type": "boolean" }
                }),
                &[],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::SET,
        },
    ]
}

/// Exécute un outil de ce module (`None` si le nom n'en fait pas partie). Le `.seproj` est
/// cherché à côté du dossier des assets, comme pour `build_game`.
pub fn call(assets_root: &Path, tool: &str, args: &Map<String, Value>) -> Option<Out> {
    let root = assets_root.parent().unwrap_or(Path::new("."));
    Some(match tool {
        "mod_moddable_list" => list(root, args),
        "mod_set_moddable" => set(root, args),
        _ => return None,
    })
}

pub(crate) fn find_project(root: &Path, args: &Map<String, Value>) -> Result<PathBuf, String> {
    let mut found: Vec<String> = std::fs::read_dir(root)
        .map(|entries| {
            entries
                .flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|n| n.ends_with(".seproj"))
                .collect()
        })
        .unwrap_or_default();
    found.sort();
    if let Some(rel) = args.get("project").and_then(Value::as_str) {
        let ok = Path::new(rel)
            .components()
            .all(|c| matches!(c, Component::Normal(_)));
        let path = root.join(rel);
        if ok && path.is_file() {
            return Ok(path);
        }
        return Err(format!(
            "projet « {rel} » introuvable ; projets : {}",
            if found.is_empty() {
                "aucun".to_owned()
            } else {
                found.join(", ")
            }
        ));
    }
    match found.as_slice() {
        [one] => Ok(root.join(one)),
        [] => Err(format!("aucun .seproj dans « {} »", root.display())),
        many => Err(format!(
            "plusieurs projets, préciser `project` : {}",
            many.join(", ")
        )),
    }
}

fn settings_json(mods: &ModsSettings) -> Value {
    json!({
        "enabled": mods.enabled,
        "components": mods.components,
        "prefabs": mods.prefabs,
        "data": mods.data,
        "replaceable": mods.replaceable,
        "hooks": mods.hooks,
        "total_conversion": mods.total_conversion,
    })
}

fn text(value: &Value) -> ToolContent {
    ToolContent::Text(serde_json::to_string_pretty(value).unwrap_or_default())
}

fn list(root: &Path, args: &Map<String, Value>) -> Out {
    let path = find_project(root, args)?;
    let project = ProjectFile::load(&path).map_err(|e| e.to_string())?;
    let summary = format!(
        "mods {} pour « {} »",
        if project.mods.enabled {
            "activés"
        } else {
            "désactivés"
        },
        project.name
    );
    Ok((vec![text(&settings_json(&project.mods))], summary))
}

fn set(root: &Path, args: &Map<String, Value>) -> Out {
    let path = find_project(root, args)?;
    let project = ProjectFile::load(&path).map_err(|e| e.to_string())?;
    let mut mods = project.mods.clone();
    let mut changes = Vec::new();
    if let Some(on) = args.get("enabled").and_then(Value::as_bool) {
        mods.enabled = on;
        changes.push(format!(
            "mods {}",
            if on { "activés" } else { "désactivés" }
        ));
    }
    if let Some(on) = args.get("total_conversion").and_then(Value::as_bool) {
        mods.total_conversion = on;
        changes.push(format!(
            "conversions totales {}",
            if on { "autorisées" } else { "refusées" }
        ));
    }
    if let Some(kind) = args.get("kind").and_then(Value::as_str) {
        let kind = ModdableKind::parse(kind)?;
        let item = args
            .get("item")
            .and_then(Value::as_str)
            .ok_or("`item` manquant (nom ou chemin de l'élément)")?;
        let on = args
            .get("moddable")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        mods.set(kind, item, on)?;
        changes.push(format!(
            "{} « {item} » {}",
            kind.name(),
            if on { "moddable" } else { "fermé aux mods" }
        ));
    }
    if changes.is_empty() {
        return Err(
            "rien à changer : donner `kind` + `item`, `enabled` ou `total_conversion`".to_owned(),
        );
    }
    write_mods_section(&path, &mods)?;
    let summary = changes.join(", ");
    Ok((vec![text(&settings_json(&mods))], summary))
}

/// Remplace (ou ajoute, ou retire sans `body`) la section `[name]` d'un texte TOML : le reste,
/// commentaires compris, ne bouge pas.
pub(crate) fn replace_section(text: &str, name: &str, body: Option<&str>) -> String {
    let header = format!("[{name}]");
    let mut kept = Vec::new();
    let mut inside = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            inside = trimmed == header;
        }
        if !inside {
            kept.push(line);
        }
    }
    let mut out = kept.join("\n").trim_end().to_owned();
    if let Some(body) = body {
        out.push_str(&format!("\n\n{header}\n{}", body.trim_end()));
    }
    out.push('\n');
    out
}

/// Remplace (ou ajoute) la section `[mods]` du fichier projet, sans toucher au reste.
///
/// # Errors
/// Fichier illisible ou résultat invalide.
pub fn write_mods_section(path: &Path, mods: &ModsSettings) -> Result<(), String> {
    let body = if mods.is_default() {
        None
    } else {
        Some(toml::to_string_pretty(mods).map_err(|e| e.to_string())?)
    };
    write_section(path, "mods", body.as_deref())
}

/// Remplace la section `[name]` du fichier projet par `body` (`None` : la retire), sans toucher
/// au reste.
pub(crate) fn write_section(path: &Path, name: &str, body: Option<&str>) -> Result<(), String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let out = replace_section(&text, name, body);
    ProjectFile::from_toml(&out, &path.display().to_string()).map_err(|e| e.to_string())?;
    std::fs::write(path, out).map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn set_keeps_the_rest_of_the_project() {
        let dir = std::env::temp_dir().join(format!("se_mcp_mods_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("jeu.seproj");
        std::fs::write(
            &path,
            "# mon jeu\nversion = 1\nname = \"Jeu\"\nstart_scene = \"a.sescene\"\n\n[steam]\napp_id = 480\n",
        )
        .unwrap();
        let args = |v: Value| v.as_object().unwrap().clone();
        set(&dir, &args(json!({"enabled": true}))).unwrap();
        set(
            &dir,
            &args(json!({"kind": "asset", "item": "voitures/*.png"})),
        )
        .unwrap();
        let (_, summary) =
            set(&dir, &args(json!({"kind": "component", "item": "Sprite"}))).unwrap();
        assert!(summary.contains("Sprite"), "{summary}");
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(
            text.starts_with("# mon jeu") && text.contains("app_id = 480"),
            "{text}"
        );
        let p = ProjectFile::load(&path).unwrap();
        assert!(p.mods.is_replaceable("voitures/a.png"));
        assert!(p.mods.is_component_moddable("Sprite"));
        let e = set(&dir, &args(json!({"kind": "table", "item": "x"}))).unwrap_err();
        assert!(e.contains("component"), "{e}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
