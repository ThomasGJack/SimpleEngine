//! Graphe des références entre assets et détection des assets inutilisés.
//!
//! On part de racines (scène de départ, fichiers `keep` du projet, fichiers lus par le moteur
//! lui-même) puis on suit chaque référence :
//! - JSON (`.sescene`, `.seprefab`, `.seanim`, `.json`…) et TOML (`.seres`, `.seserver`,
//!   `.toml`) : toute valeur texte qui désigne un fichier existant, relatif au dossier des
//!   assets ou au dossier du fichier (les motifs `dossier/*.luau` sont acceptés) ;
//! - Luau : les chaînes littérales qui désignent un fichier existant.
//!
//! Les fichiers jamais atteints sont inutilisés. Les sources d'édition (`.sesprite`, `.ase`,
//! `.psd`, `.fbx`, `.blend`) sont signalées à part : utiles dans l'éditeur, inutiles au jeu.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::Path;

use se_core::AssetIndex;
use serde::Serialize;
use serde_json::Value;

use crate::PipeError;

/// Fichiers et dossiers (suffixe `/`) lus directement par le moteur, toujours conservés.
pub const ENGINE_FILES: &[&str] = &[
    "input.toml",
    "touch.toml",
    "touch_online.toml",
    "xr.toml",
    "i18n/",
    "fonts/",
    "ui/",
    "accessibility.toml",
    "audio/mixer.toml",
    "audio/music.toml",
    "characters/catalog.json",
    "crowd.toml",
    "loading.toml",
    "render.toml",
    "materials/",
    "vehicles/",
    se_core::ASSET_INDEX_FILE,
];

/// Dossier des scripts d'une scène, relatif aux assets.
pub(crate) const SCRIPTS_DIR: &str = "scripts";

/// Extensions des sources d'édition (jamais chargées par le jeu).
pub const EDITOR_SOURCES: &[&str] = &["sesprite", "ase", "aseprite", "psd", "fbx", "blend"];

/// Contexte d'une référence : sert à savoir si une image peut aller dans un atlas ou être
/// convertie (seulement si toutes ses références sont des données JSON modifiables).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RefKind {
    /// Racine (scène de départ, `keep`, moteur).
    Root,
    /// Champ `Sprite.image` d'une scène ou d'un prefab.
    SpriteImage,
    /// Autre valeur d'un fichier JSON.
    Json,
    /// Valeur d'un fichier TOML.
    Toml,
    /// Chaîne d'un script Luau.
    Script,
}

/// Une référence vers un asset.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Reference {
    /// Fichier qui référence (vide pour une racine).
    pub from: String,
    /// Type de référence.
    pub kind: RefKind,
}

/// Raison pour laquelle un fichier est inutile au jeu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UnusedReason {
    /// Aucun fichier atteint depuis les racines ne le référence.
    Unreferenced,
    /// Source d'édition (sprite éditable, fichier Photoshop, FBX…).
    EditorSource,
}

/// Asset inutilisé.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UnusedAsset {
    /// Chemin relatif au dossier des assets.
    pub path: String,
    /// Taille en octets.
    pub bytes: u64,
    /// Raison.
    pub reason: UnusedReason,
    /// Explication lisible.
    pub explanation: String,
}

/// Résultat de l'analyse.
#[derive(Debug, Clone, Default, Serialize)]
pub struct UsageReport {
    /// Fichiers utilisés et qui les référence.
    pub used: BTreeMap<String, Vec<Reference>>,
    /// Fichiers inutilisés.
    pub unused: Vec<UnusedAsset>,
    /// Références cassées : (fichier, chaîne qui ressemble à un asset absent).
    pub missing: Vec<(String, String)>,
    /// Taille totale des fichiers utilisés.
    pub used_bytes: u64,
    /// Taille totale des fichiers inutilisés.
    pub unused_bytes: u64,
}

impl UsageReport {
    /// Résumé en une ligne.
    #[must_use]
    pub fn summary(&self) -> String {
        format!(
            "{} fichier(s) utilisé(s) ({} octets), {} inutilisé(s) ({} octets), {} référence(s) cassée(s)",
            self.used.len(),
            self.used_bytes,
            self.unused.len(),
            self.unused_bytes,
            self.missing.len()
        )
    }

    /// `true` si toutes les références de `path` sont des données JSON (modifiables par le
    /// pipeline) et au moins une est un `Sprite.image`.
    #[must_use]
    pub fn only_sprite_data(&self, path: &str) -> bool {
        self.used.get(path).is_some_and(|refs| {
            refs.iter().any(|r| r.kind == RefKind::SpriteImage)
                && refs
                    .iter()
                    .all(|r| matches!(r.kind, RefKind::SpriteImage | RefKind::Json))
        })
    }
}

/// Liste triée des fichiers du dossier (chemins relatifs avec `/`), sans fichiers cachés ni
/// fiches `.semeta`.
///
/// # Errors
/// Dossier illisible.
pub fn list_files(dir: &Path) -> Result<Vec<String>, PipeError> {
    fn walk(base: &Path, dir: &Path, out: &mut Vec<String>) -> Result<(), PipeError> {
        let entries = std::fs::read_dir(dir).map_err(|e| PipeError::io(dir, &e))?;
        for entry in entries {
            let entry = entry.map_err(|e| PipeError::io(dir, &e))?;
            let name = entry.file_name().to_string_lossy().into_owned();
            // Fichiers cachés et fiches d'asset (phase 133) : jamais des assets du jeu.
            if name.starts_with('.') || name.ends_with(".semeta") {
                continue;
            }
            let path = entry.path();
            if path.is_dir() {
                walk(base, &path, out)?;
            } else if let Ok(rel) = path.strip_prefix(base) {
                let parts: Vec<String> = rel
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy().into_owned())
                    .collect();
                out.push(parts.join("/"));
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out)?;
    out.sort();
    Ok(out)
}

fn extension(path: &str) -> String {
    Path::new(path)
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default()
}

/// Extensions d'assets connues (pour repérer les références cassées).
const ASSET_EXTENSIONS: &[&str] = &[
    "png", "hdr", "ktx2", "ogg", "wav", "glb", "sescene", "seprefab", "seanim", "sesprite", "luau",
    "json", "toml", "seres", "seserver", "ttf", "secine", "setrail", "setree",
];

/// Normalise `a/./b/../c` → `a/c` ; `None` si le chemin sort du dossier.
pub(crate) fn normalize(path: &str) -> Option<String> {
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            p => parts.push(p),
        }
    }
    Some(parts.join("/"))
}

/// Dossiers qui servent de base à un chemin écrit dans `from`, dans l'ordre d'essai : les
/// assets, le dossier des scripts (`Script.path`, `use_script`), le dossier du fichier.
pub(crate) fn bases(text: &str, from: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    if text.ends_with(".luau") {
        out.push(SCRIPTS_DIR.to_owned());
    }
    if let Some((dir, _)) = from.rsplit_once('/') {
        out.push(dir.to_owned());
    }
    out
}

/// Résout une chaîne vers des fichiers existants (motif `*` accepté dans le dernier segment).
/// Les identifiants `id:…` et les anciens chemins sont suivis avec `index` (phase 133).
fn resolve(text: &str, from: &str, files: &BTreeSet<String>, index: &AssetIndex) -> Vec<String> {
    let text = text.trim();
    if text.is_empty() || text.len() > 260 || text.contains('\n') || text.starts_with('@') {
        return Vec::new();
    }
    if text.starts_with(se_core::ASSET_ID_PREFIX) {
        let found = index.resolve(text).filter(|p| files.contains(*p));
        return found.map(str::to_owned).into_iter().collect();
    }
    let candidates: Vec<String> = bases(text, from)
        .iter()
        .filter_map(|base| normalize(&format!("{base}/{text}")))
        .collect();
    let mut out = Vec::new();
    for norm in &candidates {
        let norm = norm.clone();
        if let Some((prefix, suffix)) = norm.split_once('*') {
            out.extend(
                files
                    .iter()
                    .filter(|f| {
                        f.starts_with(prefix)
                            && f.ends_with(suffix)
                            && !f[prefix.len()..f.len() - suffix.len()].contains('/')
                    })
                    .cloned(),
            );
        } else if files.contains(&norm) {
            out.push(norm);
        } else if norm.ends_with('/') || files.iter().any(|f| f.starts_with(&format!("{norm}/"))) {
            // Dossier entier (ex. « i18n »).
            let prefix = format!("{}/", norm.trim_end_matches('/'));
            out.extend(files.iter().filter(|f| f.starts_with(&prefix)).cloned());
        }
        if !out.is_empty() {
            return out;
        }
    }
    candidates
        .iter()
        .find_map(|c| index.resolve(c).filter(|p| files.contains(*p)))
        .map(str::to_owned)
        .into_iter()
        .collect()
}

fn looks_like_asset(text: &str) -> bool {
    !text.contains(' ')
        && ASSET_EXTENSIONS
            .iter()
            .any(|e| text.to_ascii_lowercase().ends_with(&format!(".{e}")))
}

/// Chaînes d'un JSON, avec un indicateur « champ Sprite.image ».
fn json_strings(
    value: &Value,
    parent: Option<&str>,
    key: Option<&str>,
    out: &mut Vec<(String, bool)>,
) {
    match value {
        Value::String(s) => out.push((s.clone(), parent == Some("Sprite") && key == Some("image"))),
        Value::Array(items) => {
            for v in items {
                json_strings(v, parent, key, out);
            }
        }
        Value::Object(map) => {
            for (k, v) in map {
                json_strings(v, key, Some(k), out);
            }
        }
        _ => {}
    }
}

fn toml_strings(value: &toml::Value, out: &mut Vec<String>) {
    match value {
        toml::Value::String(s) => out.push(s.clone()),
        toml::Value::Array(items) => items.iter().for_each(|v| toml_strings(v, out)),
        toml::Value::Table(t) => t.values().for_each(|v| toml_strings(v, out)),
        _ => {}
    }
}

/// Chaînes littérales d'un script Luau (guillemets simples ou doubles, sans échappements
/// complexes ; suffisant pour des chemins).
fn luau_strings(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '-' && chars.peek() == Some(&'-') {
            // Commentaire jusqu'à la fin de la ligne.
            for n in chars.by_ref() {
                if n == '\n' {
                    break;
                }
            }
        } else if c == '"' || c == '\'' {
            let mut s = String::new();
            let mut escaped = false;
            for n in chars.by_ref() {
                if escaped {
                    s.push(n);
                    escaped = false;
                } else if n == '\\' {
                    escaped = true;
                } else if n == c || n == '\n' {
                    break;
                } else {
                    s.push(n);
                }
            }
            out.push(s);
        }
    }
    out
}

/// Toutes les scènes du jeu : un script ou un bouton peut en ouvrir une autre.
fn scenes(all: &[String]) -> impl Iterator<Item = (String, RefKind)> {
    all.iter()
        .filter(|f| extension(f) == "sescene")
        .map(|f| (f.clone(), RefKind::Script))
}

/// Images d'un texte enrichi : `[icon=ui/piece.png]`.
fn rich_icons(text: &str) -> impl Iterator<Item = String> {
    text.split("[icon=")
        .skip(1)
        .filter_map(|rest| rest.split_once(']'))
        .map(|(path, _)| path.trim().to_owned())
}

/// Analyse le dossier `assets` à partir des racines `roots` (chemins relatifs, motifs `*` et
/// dossiers acceptés). Les [`ENGINE_FILES`] présents sont ajoutés aux racines.
///
/// # Errors
/// Dossier illisible ou racine introuvable (avec la liste des fichiers proches).
pub fn analyze(assets: &Path, roots: &[String]) -> Result<UsageReport, PipeError> {
    let all = list_files(assets)?;
    let files: BTreeSet<String> = all.iter().cloned().collect();
    let index = AssetIndex::load(assets).unwrap_or_default();
    let mut report = UsageReport::default();
    let mut queue = VecDeque::new();
    let add =
        |path: String, r: Reference, report: &mut UsageReport, queue: &mut VecDeque<String>| {
            let entry = report.used.entry(path.clone()).or_default();
            if entry.is_empty() {
                queue.push_back(path);
            }
            if !entry.contains(&r) {
                entry.push(r);
            }
        };
    for root in roots {
        let found = resolve(root, "", &files, &index);
        if found.is_empty() {
            let mut near: Vec<&str> = all
                .iter()
                .filter(|f| extension(f) == extension(root))
                .map(String::as_str)
                .take(10)
                .collect();
            near.sort_unstable();
            return Err(PipeError::Missing {
                what: "racine du jeu".to_owned(),
                path: root.clone(),
                hint: format!(
                    "fichiers du même type : {}",
                    if near.is_empty() {
                        "aucun".to_owned()
                    } else {
                        near.join(", ")
                    }
                ),
            });
        }
        for f in found {
            add(
                f,
                Reference {
                    from: String::new(),
                    kind: RefKind::Root,
                },
                &mut report,
                &mut queue,
            );
        }
    }
    for engine in ENGINE_FILES {
        for f in resolve(engine, "", &files, &index) {
            add(
                f,
                Reference {
                    from: "(moteur)".to_owned(),
                    kind: RefKind::Root,
                },
                &mut report,
                &mut queue,
            );
        }
    }
    while let Some(file) = queue.pop_front() {
        let path = assets.join(&file);
        let ext = extension(&file);
        let mut found: Vec<(String, RefKind)> = Vec::new();
        match ext.as_str() {
            "sescene" | "seprefab" | "seanim" | "secine" | "json" | "semanifest" => {
                let text = std::fs::read_to_string(&path).map_err(|e| PipeError::io(&path, &e))?;
                if let Ok(value) = serde_json::from_str::<Value>(&text) {
                    let mut strings = Vec::new();
                    json_strings(&value, None, None, &mut strings);
                    for (s, sprite) in strings {
                        let kind = if sprite {
                            RefKind::SpriteImage
                        } else {
                            RefKind::Json
                        };
                        found.push((s, kind));
                    }
                }
            }
            // Écrans du jeu : images, et boutons `scene:niveau2` qui ouvrent une scène. Leurs
            // chemins ne sont pas réécrits : l'image reste telle quelle.
            "seui" => {
                let text = std::fs::read_to_string(&path).map_err(|e| PipeError::io(&path, &e))?;
                if text.contains("\"scene:") {
                    found.extend(scenes(&all));
                }
                if let Ok(value) = serde_json::from_str::<Value>(&text) {
                    let mut strings = Vec::new();
                    json_strings(&value, None, None, &mut strings);
                    for (s, _) in strings {
                        found.extend(rich_icons(&s).map(|icon| (icon, RefKind::Script)));
                        found.push((s, RefKind::Script));
                    }
                }
            }
            // Lumière précalculée : ses données sont à côté.
            "selight" => found.push((format!("{file}.bin"), RefKind::Script)),
            // Matière Patine (phase 172) : ses images calculées, et celles que son graphe lit.
            "sepatine" | "ptex" => {
                let folder = se_ecs::patine_folder(&file);
                let images = [
                    "patine.json",
                    "color.png",
                    "normal.png",
                    "surface.png",
                    "emission.png",
                ];
                found.extend(
                    images
                        .map(|name| format!("{folder}/{name}"))
                        .into_iter()
                        .filter(|f| files.contains(f))
                        .map(|f| (f, RefKind::Script)),
                );
                let text = std::fs::read_to_string(&path).map_err(|e| PipeError::io(&path, &e))?;
                if let Ok(value) = serde_json::from_str::<Value>(&text) {
                    let mut strings = Vec::new();
                    json_strings(&value, None, None, &mut strings);
                    found.extend(
                        (strings.into_iter())
                            .map(|(s, _)| s.trim_start_matches("res://").to_owned())
                            .filter(|s| files.contains(s))
                            .map(|s| (s, RefKind::Script)),
                    );
                }
            }
            "toml" | "seres" | "seserver" | "seproj" => {
                let text = std::fs::read_to_string(&path).map_err(|e| PipeError::io(&path, &e))?;
                if let Ok(value) = text.parse::<toml::Table>() {
                    let mut strings = Vec::new();
                    toml_strings(&toml::Value::Table(value), &mut strings);
                    found.extend(strings.into_iter().map(|s| (s, RefKind::Toml)));
                }
            }
            "luau" | "lua" => {
                let text = std::fs::read_to_string(&path).map_err(|e| PipeError::io(&path, &e))?;
                // Le nom d'une scène est souvent calculé (« niveau » .. n) : toutes sont gardées.
                if text.contains("scene.load") {
                    found.extend(scenes(&all));
                }
                found.extend(
                    luau_strings(&text)
                        .into_iter()
                        .flat_map(|s| rich_icons(&s).chain([s.clone()]).collect::<Vec<_>>())
                        .map(|s| (s, RefKind::Script)),
                );
            }
            _ => {}
        }
        for (text, kind) in found {
            let targets = resolve(&text, &file, &files, &index);
            if targets.is_empty() {
                if looks_like_asset(&text) {
                    report.missing.push((file.clone(), text));
                }
                continue;
            }
            for t in targets {
                if t != file {
                    add(
                        t,
                        Reference {
                            from: file.clone(),
                            kind,
                        },
                        &mut report,
                        &mut queue,
                    );
                }
            }
        }
    }
    for f in &all {
        let bytes = std::fs::metadata(assets.join(f))
            .map(|m| m.len())
            .unwrap_or(0);
        if report.used.contains_key(f) {
            report.used_bytes += bytes;
            continue;
        }
        let editor = EDITOR_SOURCES.contains(&extension(f).as_str());
        report.unused_bytes += bytes;
        report.unused.push(UnusedAsset {
            path: f.clone(),
            bytes,
            reason: if editor { UnusedReason::EditorSource } else { UnusedReason::Unreferenced },
            explanation: if editor {
                "source d'édition : seul son export (PNG, .glb…) est chargé par le jeu".to_owned()
            } else {
                "aucune scène, prefab, script ni ressource atteint depuis la scène de départ ne le référence".to_owned()
            },
        });
    }
    report.missing.sort();
    report.missing.dedup();
    Ok(report)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn an_exported_game_keeps_its_menus_and_its_other_scenes() {
        let dir = std::env::temp_dir().join(format!("se_refs_menus_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for (rel, text) in [
            ("scenes/menu.sescene", r#"{"version":1,"entities":[]}"#),
            ("scenes/niveau2.sescene", r#"{"version":1,"entities":[]}"#),
            (
                "ui/titre.seui",
                r#"{"root":{"children":[{"type":"button","action":"scene:niveau2"},{"type":"image","path":"img/fond.png"},{"type":"text","text":"10 [icon=img/piece.png] !"}]}}"#,
            ),
            ("audio/mixer.toml", ""),
            ("img/fond.png", "a"),
            ("img/piece.png", "b"),
            ("img/autre.png", "c"),
        ] {
            let path = dir.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        let report = analyze(&dir, &["scenes/menu.sescene".into()]).unwrap();
        let unused: Vec<&str> = report.unused.iter().map(|u| u.path.as_str()).collect();
        assert_eq!(
            unused,
            ["img/autre.png"],
            "le menu et le niveau 2 partent avec le jeu"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn follows_scenes_scripts_and_resources() {
        let dir = std::env::temp_dir().join(format!("se_refs_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let w = |rel: &str, text: &str| {
            let p = dir.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        };
        w(
            "scenes/main.sescene",
            r#"{"version":1,"entities":[{"components":{"Sprite":{"image":"img/a.png"},"Script":{"path":"orbit.luau"}}},{"components":{"Sprite":{"image":"@white"}}},{"components":{"Sprite":{"image":"img/absent.png"}}}]}"#,
        );
        w(
            "scripts/orbit.luau",
            "-- \"img/c.png\" commentaire\nlocal x = \"img/b.png\"\n",
        );
        w("img/a.png", "a");
        w("img/b.png", "b");
        w("img/c.png", "c");
        w("img/a.sesprite", "{}");
        w("fonts/F.ttf", "f");
        w("music.ogg", "m");
        let report = analyze(&dir, &["scenes/main.sescene".into()]).unwrap();
        // « orbit.luau » est cherché dans scripts/, comme par le moteur.
        assert!(report.used.contains_key("scripts/orbit.luau"));
        let missing: Vec<&str> = report.missing.iter().map(|(_, s)| s.as_str()).collect();
        assert_eq!(missing, ["img/absent.png"]);
        assert!(report.used.contains_key("img/a.png"));
        assert!(report.only_sprite_data("img/a.png"));
        assert!(report.used.contains_key("fonts/F.ttf"));
        let unused: Vec<&str> = report.unused.iter().map(|u| u.path.as_str()).collect();
        assert_eq!(unused, ["img/a.sesprite", "img/c.png", "music.ogg"]);
        assert_eq!(report.unused[0].reason, UnusedReason::EditorSource);

        w(
            "scenes/main.sescene",
            r#"{"version":1,"entities":[{"components":{"Script":{"path":"orbit.luau"}}}]}"#,
        );
        let report = analyze(&dir, &["scenes/*.sescene".into()]).unwrap();
        assert!(
            report.used.contains_key("img/b.png"),
            "script relatif à scripts/ trouvé, chaîne Luau suivie"
        );
        assert!(!report.used.contains_key("img/c.png"), "commentaire ignoré");
        let e = analyze(&dir, &["scenes/x.sescene".into()])
            .unwrap_err()
            .to_string();
        assert!(e.contains("main.sescene"), "{e}");
    }
}
