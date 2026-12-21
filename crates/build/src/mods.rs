//! Phase 86 (Greffe 1) : section `[mods]` du `.seproj` et kit de mod exporté au build.
//!
//! Rien n'est moddable tant que le créateur du jeu ne l'a pas ouvert : `enabled = false` par
//! défaut, puis des listes de motifs (`scenes/*.sescene`, `voitures/**`, `textures/`) pour
//! chaque catégorie. Le kit de mod (`game/modkit/`) contient seulement ce qui est ouvert :
//! copies des données et assets moddables, schémas des composants, hooks et doc générée.
//! L'éditeur ouvre le jeu à travers ce kit (`cargo run -p editor -- --modkit game/modkit`).

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::BuildError;
use crate::pak::list_files;
use crate::project::{ProjectFile, is_safe_relative};

/// Version du format `modkit.toml`.
pub const MODKIT_VERSION: u32 = 1;
/// Dossier du kit dans `game/`.
pub const MODKIT_DIR: &str = "modkit";
/// Manifeste du kit.
pub const MODKIT_FILE: &str = "modkit.toml";

/// Section `[mods]` d'un `.seproj`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct ModsSettings {
    /// Le jeu accepte des mods (défaut : non).
    pub enabled: bool,
    /// Identifiant du jeu cité par `[compat] game` des mods (défaut : dérivé du nom).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub game_id: Option<String>,
    /// Composants que les mods peuvent ajouter ou modifier (`Sprite`, `Transform`…).
    pub components: Vec<String>,
    /// Prefabs moddables (motifs relatifs aux assets).
    pub prefabs: Vec<String>,
    /// Tables de données et scènes que les mods peuvent patcher (motifs).
    pub data: Vec<String>,
    /// Assets remplaçables par chemin (motifs).
    pub replaceable: Vec<String>,
    /// Hooks Luau ouverts aux mods (`on_item_used`…).
    pub hooks: Vec<String>,
    /// Phase 87 : parties de l'API Luau accordées aux mods (`entities`, `ui`, `audio`…).
    pub permissions: Vec<String>,
    /// Conversions totales autorisées (défaut : non).
    pub total_conversion: bool,
}

/// Catégorie d'élément moddable (case « moddable » de l'éditeur et outil MCP).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModdableKind {
    /// Composant ECS.
    Component,
    /// Prefab.
    Prefab,
    /// Table de données ou scène.
    Data,
    /// Asset remplaçable.
    Asset,
    /// Hook Luau.
    Hook,
}

impl ModdableKind {
    /// Toutes les catégories.
    pub const ALL: [Self; 5] = [
        Self::Component,
        Self::Prefab,
        Self::Data,
        Self::Asset,
        Self::Hook,
    ];

    /// Nom court (`component`, `prefab`, `data`, `asset`, `hook`).
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Component => "component",
            Self::Prefab => "prefab",
            Self::Data => "data",
            Self::Asset => "asset",
            Self::Hook => "hook",
        }
    }

    /// Lit un nom court.
    ///
    /// # Errors
    /// Nom inconnu (le message liste les noms possibles).
    pub fn parse(text: &str) -> Result<Self, String> {
        Self::ALL
            .into_iter()
            .find(|k| k.name() == text)
            .ok_or_else(|| {
                format!("catégorie « {text} » inconnue ; catégories : component, prefab, data, asset, hook")
            })
    }

    /// `true` si les éléments sont des chemins d'assets (motifs acceptés).
    #[must_use]
    pub fn is_path(self) -> bool {
        matches!(self, Self::Prefab | Self::Data | Self::Asset)
    }
}

impl ModsSettings {
    /// `true` si la section a ses valeurs par défaut (omise à l'écriture).
    #[must_use]
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// Liste d'une catégorie.
    #[must_use]
    pub fn list(&self, kind: ModdableKind) -> &[String] {
        match kind {
            ModdableKind::Component => &self.components,
            ModdableKind::Prefab => &self.prefabs,
            ModdableKind::Data => &self.data,
            ModdableKind::Asset => &self.replaceable,
            ModdableKind::Hook => &self.hooks,
        }
    }

    fn list_mut(&mut self, kind: ModdableKind) -> &mut Vec<String> {
        match kind {
            ModdableKind::Component => &mut self.components,
            ModdableKind::Prefab => &mut self.prefabs,
            ModdableKind::Data => &mut self.data,
            ModdableKind::Asset => &mut self.replaceable,
            ModdableKind::Hook => &mut self.hooks,
        }
    }

    /// Coche ou décoche « moddable » ; renvoie `true` si la liste a changé.
    ///
    /// # Errors
    /// Élément vide ou chemin qui remonte (`..`).
    pub fn set(&mut self, kind: ModdableKind, item: &str, moddable: bool) -> Result<bool, String> {
        let item = item.trim();
        if item.is_empty() {
            return Err(format!("{} : nom vide", kind.name()));
        }
        if kind.is_path() && !is_safe_relative(item.trim_end_matches('/')) {
            return Err(format!(
                "{} « {item} » : chemin relatif aux assets attendu, sans « .. »",
                kind.name()
            ));
        }
        let list = self.list_mut(kind);
        let present = list.iter().any(|i| i == item);
        if moddable && !present {
            list.push(item.to_owned());
            list.sort();
            return Ok(true);
        }
        if !moddable && present {
            list.retain(|i| i != item);
            return Ok(true);
        }
        Ok(false)
    }

    /// Vérifie les motifs de chemins.
    ///
    /// # Errors
    /// Motif qui remonte ou absolu.
    pub fn validate(&self) -> Result<(), String> {
        for kind in [
            ModdableKind::Prefab,
            ModdableKind::Data,
            ModdableKind::Asset,
        ] {
            if let Some(bad) = self
                .list(kind)
                .iter()
                .find(|p| !is_safe_relative(p.trim_end_matches('/')))
            {
                return Err(format!(
                    "mods : motif {} « {bad} » doit être relatif au dossier des assets, sans « .. »",
                    kind.name()
                ));
            }
        }
        if let Some(id) = &self.game_id
            && (id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
        {
            return Err(format!(
                "mods.game_id = « {id} » : lettres, chiffres et tirets seulement"
            ));
        }
        Ok(())
    }

    /// `true` si le fichier `path` (relatif aux assets) peut être patché par un mod.
    #[must_use]
    pub fn is_patchable(&self, path: &str) -> bool {
        self.enabled && (matches_any(&self.data, path) || matches_any(&self.prefabs, path))
    }

    /// `true` si l'asset `path` peut être remplacé par chemin.
    #[must_use]
    pub fn is_replaceable(&self, path: &str) -> bool {
        self.enabled && matches_any(&self.replaceable, path)
    }

    /// `true` si le composant peut être ajouté ou modifié par un mod.
    #[must_use]
    pub fn is_component_moddable(&self, component: &str) -> bool {
        self.enabled && (self.total_conversion || self.components.iter().any(|c| c == component))
    }

    /// `true` si le hook est ouvert aux mods.
    #[must_use]
    pub fn is_hook_open(&self, hook: &str) -> bool {
        self.enabled && self.hooks.iter().any(|h| h == hook)
    }
}

/// `true` si `path` correspond à l'un des motifs.
#[must_use]
pub fn matches_any(patterns: &[String], path: &str) -> bool {
    patterns.iter().any(|p| matches_pattern(p, path))
}

/// Motif de chemin : `*` dans un segment, `**` pour n'importe quel nombre de segments, et un
/// dossier (`textures/` ou `textures`) couvre tout ce qu'il contient.
#[must_use]
pub fn matches_pattern(pattern: &str, path: &str) -> bool {
    let pattern = pattern.trim_end_matches('/');
    let pat: Vec<&str> = pattern.split('/').collect();
    let segs: Vec<&str> = path.split('/').collect();
    // Dossier : préfixe exact sans joker.
    if !pattern.contains('*') && segs.len() > pat.len() && segs[..pat.len()] == pat[..] {
        return true;
    }
    match_segments(&pat, &segs)
}

fn match_segments(pat: &[&str], segs: &[&str]) -> bool {
    match pat.split_first() {
        None => segs.is_empty(),
        Some((&"**", rest)) => (0..=segs.len()).any(|i| match_segments(rest, &segs[i..])),
        Some((first, rest)) => segs
            .split_first()
            .is_some_and(|(s, tail)| wildcard(first, s) && match_segments(rest, tail)),
    }
}

fn wildcard(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let (mut pi, mut ti, mut star, mut mark) = (0, 0, None, 0);
    while ti < t.len() {
        if pi < p.len() && (p[pi] == t[ti] || p[pi] == '?') {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ti;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    p[pi..].iter().all(|&c| c == '*')
}

/// Manifeste `modkit.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModKitManifest {
    /// Version du format.
    pub version: u32,
    /// Identifiant du jeu (`[compat] game` des mods).
    pub game_id: String,
    /// Nom du jeu.
    pub game: String,
    /// Version du jeu.
    pub game_version: String,
    /// Version du moteur.
    pub engine: String,
    /// Ce que le créateur a ouvert.
    pub mods: ModsSettings,
}

impl ModKitManifest {
    /// Lit `dir/modkit.toml`.
    ///
    /// # Errors
    /// Fichier absent ou invalide.
    pub fn load(dir: &Path) -> Result<Self, BuildError> {
        let path = dir.join(MODKIT_FILE);
        let text = std::fs::read_to_string(&path).map_err(|e| BuildError::io(&path, &e))?;
        let kit: Self = toml::from_str(&text).map_err(|e| BuildError::Project {
            path: path.display().to_string(),
            reason: e.to_string(),
        })?;
        if kit.version != MODKIT_VERSION {
            return Err(BuildError::Project {
                path: path.display().to_string(),
                reason: format!(
                    "version {} inconnue ; versions prises en charge : {MODKIT_VERSION}",
                    kit.version
                ),
            });
        }
        Ok(kit)
    }
}

/// Bilan de l'export du kit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModKitReport {
    /// Dossier du kit.
    pub dir: PathBuf,
    /// Données et prefabs moddables copiés (relatifs aux assets).
    pub data: Vec<String>,
    /// Assets remplaçables copiés.
    pub replaceable: Vec<String>,
    /// Composants décrits dans `schemas/components.json`.
    pub components: Vec<String>,
}

/// Version du moteur (celle du workspace).
#[must_use]
pub fn engine_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// Exporte le kit de mod de `project` (assets lus dans `assets_dir`) dans `out`.
///
/// # Errors
/// Mods désactivés, dossier illisible ou écriture impossible.
pub fn export_modkit(
    project: &ProjectFile,
    assets_dir: &Path,
    out: &Path,
) -> Result<ModKitReport, BuildError> {
    let mods = &project.mods;
    if !mods.enabled {
        return Err(BuildError::Project {
            path: project.name.clone(),
            reason: "les mods sont désactivés ([mods] enabled = false) : aucun kit à exporter"
                .to_owned(),
        });
    }
    if out.exists() {
        std::fs::remove_dir_all(out).map_err(|e| BuildError::io(out, &e))?;
    }
    let kit_assets = out.join("assets");
    let mut data = Vec::new();
    let mut replaceable = Vec::new();
    for rel in list_files(assets_dir)? {
        let is_data = matches_any(&mods.data, &rel) || matches_any(&mods.prefabs, &rel);
        let is_asset = matches_any(&mods.replaceable, &rel);
        if !is_data && !is_asset {
            continue;
        }
        let dest = kit_assets.join(&rel);
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent).map_err(|e| BuildError::io(parent, &e))?;
        }
        let src = assets_dir.join(&rel);
        std::fs::copy(&src, &dest).map_err(|e| BuildError::io(&src, &e))?;
        if is_data {
            data.push(rel);
        } else {
            replaceable.push(rel);
        }
    }
    std::fs::create_dir_all(&kit_assets).map_err(|e| BuildError::io(&kit_assets, &e))?;

    // Schémas : champs observés pour chaque composant moddable dans les données copiées.
    let mut schemas: BTreeMap<String, BTreeMap<String, serde_json::Value>> = mods
        .components
        .iter()
        .map(|c| (c.clone(), BTreeMap::new()))
        .collect();
    for rel in &data {
        let Ok(text) = std::fs::read_to_string(kit_assets.join(rel)) else {
            continue;
        };
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
            continue;
        };
        collect_component_fields(&value, &mut schemas);
    }
    let schema_json: serde_json::Map<String, serde_json::Value> = schemas
        .iter()
        .map(|(name, fields)| {
            let fields: serde_json::Map<String, serde_json::Value> = fields
                .iter()
                .map(|(f, example)| {
                    (
                        f.clone(),
                        serde_json::json!({ "type": json_type(example), "example": example }),
                    )
                })
                .collect();
            (name.clone(), serde_json::json!({ "fields": fields }))
        })
        .collect();
    write(
        &out.join("schemas/components.json"),
        &serde_json::to_string_pretty(&schema_json).unwrap_or_default(),
    )?;

    let manifest = ModKitManifest {
        version: MODKIT_VERSION,
        game_id: project.game_id(),
        game: project.name.clone(),
        game_version: project.game_version.clone(),
        engine: engine_version().to_owned(),
        mods: mods.clone(),
    };
    let toml_text = toml::to_string_pretty(&manifest).map_err(|e| BuildError::Project {
        path: project.name.clone(),
        reason: e.to_string(),
    })?;
    write(&out.join(MODKIT_FILE), &toml_text)?;
    write(&out.join("hooks.md"), &hooks_doc(project))?;
    write(
        &out.join("README.md"),
        &readme(project, &data, &replaceable),
    )?;
    Ok(ModKitReport {
        dir: out.to_path_buf(),
        data,
        replaceable,
        components: mods.components.clone(),
    })
}

fn write(path: &Path, text: &str) -> Result<(), BuildError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| BuildError::io(parent, &e))?;
    }
    std::fs::write(path, text).map_err(|e| BuildError::io(path, &e))
}

fn json_type(value: &serde_json::Value) -> &'static str {
    match value {
        serde_json::Value::Null => "null",
        serde_json::Value::Bool(_) => "boolean",
        serde_json::Value::Number(_) => "number",
        serde_json::Value::String(_) => "string",
        serde_json::Value::Array(_) => "array",
        serde_json::Value::Object(_) => "object",
    }
}

/// Parcourt `entities[*].components` (scènes) et `components` (prefabs).
fn collect_component_fields(
    value: &serde_json::Value,
    schemas: &mut BTreeMap<String, BTreeMap<String, serde_json::Value>>,
) {
    let mut visit = |components: &serde_json::Value| {
        let Some(map) = components.as_object() else {
            return;
        };
        for (name, comp) in map {
            let Some(fields) = schemas.get_mut(name) else {
                continue;
            };
            match comp.as_object() {
                Some(obj) => {
                    for (f, v) in obj {
                        fields.entry(f.clone()).or_insert_with(|| v.clone());
                    }
                }
                None => {
                    fields
                        .entry("value".to_owned())
                        .or_insert_with(|| comp.clone());
                }
            }
        }
    };
    if let Some(entities) = value.get("entities").and_then(serde_json::Value::as_array) {
        for e in entities {
            if let Some(c) = e.get("components") {
                visit(c);
            }
        }
    }
    if let Some(c) = value.get("components") {
        visit(c);
    }
}

fn hooks_doc(project: &ProjectFile) -> String {
    let mut s = format!("# Hooks de « {} »\n\n", project.name);
    if project.mods.hooks.is_empty() {
        s.push_str("Le créateur du jeu n'a ouvert aucun hook.\n");
    } else {
        s.push_str("Hooks Luau ouverts aux mods :\n\n");
        for h in &project.mods.hooks {
            let _ = writeln!(s, "- `{h}`");
        }
    }
    s
}

fn readme(project: &ProjectFile, data: &[String], replaceable: &[String]) -> String {
    let m = &project.mods;
    let mut s = format!(
        "# Kit de mod de « {} » {}\n\nIdentifiant du jeu (`[compat] game` d'un mod) : `{}`. Moteur : SimpleEngine {}.\n\n\
         Ouvrir le kit dans l'éditeur : `editor --modkit <ce dossier>`. Un mod est un dossier ou une archive `.semod` \
         avec un manifeste `mod.toml`, puis `assets/` (fichiers ajoutés ou remplacés) et `patches/` \
         (`<fichier>.patch` = JSON Merge Patch, RFC 7386, tableaux d'objets fusionnés par `id` ; \
         `<fichier>.jsonpatch` = JSON Patch, RFC 6902). Le mod s'installe dans `mods/` à côté du jeu.\n\n",
        project.name,
        project.game_version,
        project.game_id(),
        engine_version()
    );
    let section = |s: &mut String, title: &str, items: &[String]| {
        let _ = writeln!(s, "## {title}\n");
        if items.is_empty() {
            s.push_str("(rien)\n\n");
        } else {
            for i in items {
                let _ = writeln!(s, "- `{i}`");
            }
            s.push('\n');
        }
    };
    section(&mut s, "Composants moddables", &m.components);
    section(&mut s, "Données et prefabs patchables", data);
    section(&mut s, "Assets remplaçables", replaceable);
    section(&mut s, "Hooks", &m.hooks);
    let _ = writeln!(
        s,
        "Conversions totales : {}.",
        if m.total_conversion {
            "autorisées"
        } else {
            "refusées"
        }
    );
    s
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn patterns() {
        assert!(matches_pattern("scenes/*.sescene", "scenes/a.sescene"));
        assert!(!matches_pattern("scenes/*.sescene", "scenes/x/a.sescene"));
        assert!(matches_pattern("scenes/**", "scenes/x/a.sescene"));
        assert!(matches_pattern("**/*.png", "a/b/c.png"));
        assert!(matches_pattern("test/", "test/smiley.png"));
        assert!(matches_pattern("test", "test/a/b.png"));
        assert!(matches_pattern("test/smiley_16.png", "test/smiley_16.png"));
        assert!(!matches_pattern("test/smiley_16.png", "test/smiley_32.png"));
    }

    #[test]
    fn set_and_rules() {
        let mut m = ModsSettings::default();
        assert!(m.set(ModdableKind::Asset, "test/*.png", true).unwrap());
        assert!(!m.set(ModdableKind::Asset, "test/*.png", true).unwrap());
        assert!(m.set(ModdableKind::Data, "../x", true).is_err());
        // Désactivé : rien n'est ouvert même si la liste est remplie.
        assert!(!m.is_replaceable("test/a.png"));
        m.enabled = true;
        assert!(m.is_replaceable("test/a.png"));
        assert!(!m.is_replaceable("2d/a.png"));
        assert!(m.set(ModdableKind::Asset, "test/*.png", false).unwrap());
        assert!(!m.is_replaceable("test/a.png"));
        assert!(
            ModdableKind::parse("table")
                .unwrap_err()
                .contains("component")
        );
    }
}
