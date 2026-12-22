//! API publique d'une version, et ce qui casse quand elle change.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::{CompatError, Kind, Replacements, Version};

/// Un outil MCP vu de l'extérieur.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpSurface {
    /// Arguments acceptés.
    pub params: BTreeSet<String>,
    /// Arguments obligatoires.
    pub required: BTreeSet<String>,
}

/// Versions d'un format de fichier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FormatSurface {
    /// Plus ancienne version encore lue.
    pub reads_from: u32,
    /// Version écrite.
    pub writes: u32,
}

/// Ce qu'un jeu ou une IA peut utiliser d'une version.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PublicApi {
    /// Version du moteur.
    pub version: String,
    /// Fonctions Luau (`module.fonction`).
    pub luau: BTreeSet<String>,
    /// Outils MCP.
    pub mcp: BTreeMap<String, McpSurface>,
    /// Composants de scène et leurs champs (vide : champs inconnus).
    pub components: BTreeMap<String, BTreeSet<String>>,
    /// Formats de fichiers, par constante de version (`core::SCENE_VERSION`).
    pub formats: BTreeMap<String, FormatSurface>,
}

impl PublicApi {
    /// Lit une API figée.
    ///
    /// # Errors
    /// JSON invalide.
    pub fn from_json(text: &str, origin: &str) -> Result<Self, CompatError> {
        serde_json::from_str(text).map_err(|e| CompatError::Data {
            origin: origin.to_owned(),
            reason: e.to_string(),
        })
    }

    /// Texte JSON indenté, stable.
    ///
    /// # Errors
    /// Ne devrait pas arriver (structure toujours sérialisable).
    pub fn to_json(&self) -> Result<String, CompatError> {
        serde_json::to_string_pretty(self)
            .map(|t| t + "\n")
            .map_err(|e| CompatError::Data {
                origin: self.version.clone(),
                reason: e.to_string(),
            })
    }
}

/// API figées des versions publiées : tous les `<version>.json` de `dir`
/// (`crates/compat/api`), de la plus ancienne à la plus récente.
///
/// # Errors
/// Dossier illisible, fichier invalide, ou nom différent de la version qu'il contient.
pub fn published_apis(dir: &Path) -> Result<Vec<PublicApi>, CompatError> {
    let fail = |origin: &Path, reason: String| CompatError::Data {
        origin: origin.display().to_string(),
        reason,
    };
    let mut apis = Vec::new();
    for entry in std::fs::read_dir(dir).map_err(|e| fail(dir, e.to_string()))? {
        let path = entry.map_err(|e| fail(dir, e.to_string()))?.path();
        if path.extension().is_none_or(|e| e != "json") {
            continue;
        }
        let text = std::fs::read_to_string(&path).map_err(|e| fail(&path, e.to_string()))?;
        let api = PublicApi::from_json(&text, &path.display().to_string())?;
        let version: Version = api.version.parse().map_err(|e| fail(&path, e))?;
        if path.file_stem().is_none_or(|n| *n != *api.version) {
            return Err(fail(&path, format!("contient la version {version}")));
        }
        apis.push((version, api));
    }
    apis.sort_by_key(|(version, _)| *version);
    Ok(apis.into_iter().map(|(_, api)| api).collect())
}

/// Ce que `new` retire ou durcit par rapport à `old` sans remplacement annoncé. Liste vide :
/// tout ce qui marchait avec `old` marche encore, ou a disparu après sa période d'annonce.
#[must_use]
pub fn breaks(
    old: &PublicApi,
    new: &PublicApi,
    table: &Replacements,
    engine: Version,
) -> Vec<String> {
    let mut out = Vec::new();
    // Une entrée couvre l'ancien nom si son remplaçant existe. Une fois `removed_in` atteint,
    // le retrait a été annoncé : il est permis.
    let mut lost = |kind: Kind, label: &str, name: &str, exists: &dyn Fn(&str) -> bool| {
        match table.find(kind, name) {
            Some(entry) if !entry.served_by(engine) || exists(&entry.new) => {}
            Some(entry) => out.push(format!(
                "{label} « {name} » est annoncé comme remplacé par « {} », qui n'existe pas",
                entry.new
            )),
            None => out.push(format!(
                "{label} « {name} » (publié en {}) a disparu sans remplacement : ajouter une entrée dans crates/compat/data/remplacements.toml et le garder jusqu'à la {} au moins",
                old.version,
                engine.earliest_removal()
            )),
        }
    };
    for name in old.luau.difference(&new.luau) {
        lost(Kind::Luau, "fonction Luau", name, &|n| new.luau.contains(n));
    }
    for name in old.mcp.keys().filter(|n| !new.mcp.contains_key(*n)) {
        lost(Kind::Mcp, "outil MCP", name, &|n| new.mcp.contains_key(n));
    }
    for name in old
        .components
        .keys()
        .filter(|n| !new.components.contains_key(*n))
    {
        lost(Kind::Component, "composant", name, &|n| {
            new.components.contains_key(n)
        });
    }
    for (name, tool) in &old.mcp {
        let Some(now) = new.mcp.get(name) else {
            continue;
        };
        // Une entrée dont `old` et `new` sont « outil.argument » couvre un argument renommé.
        let renamed = |param: &str| table.find(Kind::Mcp, &format!("{name}.{param}")).is_some();
        for param in tool.params.difference(&now.params) {
            if !renamed(param) {
                out.push(format!(
                    "outil MCP « {name} » : l'argument « {param} » a disparu sans remplacement"
                ));
            }
        }
        for param in now.required.difference(&tool.required) {
            let from_rename = table.entries.iter().any(|e| {
                e.kind == Kind::Mcp
                    && e.new == format!("{name}.{param}")
                    && e.old.starts_with(&format!("{name}."))
            });
            if !from_rename {
                out.push(format!(
                    "outil MCP « {name} » : l'argument « {param} » est devenu obligatoire ; lui donner une valeur par défaut"
                ));
            }
        }
    }
    for (name, fields) in &old.components {
        let Some(now) = new.components.get(name).filter(|f| !f.is_empty()) else {
            continue;
        };
        for field in fields.difference(now) {
            if table
                .find(Kind::Component, &format!("{name}.{field}"))
                .is_none()
            {
                out.push(format!(
                    "composant « {name} » : le champ « {field} » a disparu sans remplacement ; les scènes de la {} ne s'ouvriraient plus",
                    old.version
                ));
            }
        }
    }
    for (name, format) in &old.formats {
        // La constante a pu changer de crate.
        let constant = name.rsplit("::").next().unwrap_or(name);
        let now = new.formats.get(name).or_else(|| {
            new.formats
                .iter()
                .find(|(n, _)| n.rsplit("::").next() == Some(constant))
                .map(|(_, f)| f)
        });
        match now {
            None => out.push(format!(
                "format {name} : plus lu ; un format publié reste lisible pour toujours"
            )),
            Some(now) if now.reads_from > format.writes || now.writes < format.writes => {
                out.push(format!(
                    "format {name} : la version {} publiée en {} n'est plus lue (versions lues : {} à {}) ; ajouter une étape de conversion (crates/core/src/migrate.rs)",
                    format.writes, old.version, now.reads_from, now.writes
                ));
            }
            Some(_) => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn api(luau: &[&str]) -> PublicApi {
        PublicApi {
            version: "0.2.0".to_owned(),
            luau: luau.iter().map(|s| (*s).to_owned()).collect(),
            formats: BTreeMap::from([(
                "core::SCENE_VERSION".to_owned(),
                FormatSurface {
                    reads_from: 1,
                    writes: 1,
                },
            )]),
            mcp: BTreeMap::from([(
                "run".to_owned(),
                McpSurface {
                    params: BTreeSet::from(["speed".to_owned()]),
                    required: BTreeSet::new(),
                },
            )]),
            components: BTreeMap::from([(
                "Sprite".to_owned(),
                BTreeSet::from(["image".to_owned()]),
            )]),
        }
    }

    fn table(removed_in: &str) -> Replacements {
        Replacements::from_toml(
            &format!(
                "[[replaced]]\nkind = \"luau\"\nold = \"entity.find\"\nnew = \"world.find\"\nsince = \"0.3.0\"\nremoved_in = \"{removed_in}\"\n"
            ),
            "t",
        )
        .unwrap()
    }

    #[test]
    fn a_function_removed_without_replacement_is_a_break() {
        let old = api(&["entity.find", "entity.get"]);
        let new = api(&["entity.get"]);
        let engine = Version::new(0, 3, 0);
        let found = breaks(&old, &new, &Replacements::default(), engine);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("entity.find"));
        assert!(found[0].contains("jusqu'à la 0.5.0"));
        // Annoncée, mais son remplaçant n'existe pas : toujours une casse.
        assert_eq!(breaks(&old, &new, &table("0.5.0"), engine).len(), 1);
        // Annoncée et remplacée.
        let new = api(&["entity.get", "world.find"]);
        assert!(breaks(&old, &new, &table("0.5.0"), engine).is_empty());
        // Rien n'a changé, ou des ajouts seulement.
        assert!(breaks(&old, &old, &Replacements::default(), engine).is_empty());
    }

    #[test]
    fn tools_components_and_formats_are_checked() {
        let old = api(&[]);
        let engine = Version::new(0, 3, 0);
        let mut new = api(&[]);
        let run = new.mcp.get_mut("run").unwrap();
        run.params = BTreeSet::from(["scene".to_owned()]);
        run.required = BTreeSet::from(["scene".to_owned()]);
        new.components
            .insert("Sprite".to_owned(), BTreeSet::from(["texture".to_owned()]));
        let scene = new.formats.get_mut("core::SCENE_VERSION").unwrap();
        // Convertie : pas une casse.
        scene.writes = 2;
        assert_eq!(
            breaks(&old, &new, &Replacements::default(), engine).len(),
            3
        );
        new.formats
            .get_mut("core::SCENE_VERSION")
            .unwrap()
            .reads_from = 2;
        let found = breaks(&old, &new, &Replacements::default(), engine);
        assert_eq!(found.len(), 4, "{found:#?}");
    }

    #[test]
    fn published_files_are_readable() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("api");
        let apis = published_apis(&dir).unwrap();
        assert_eq!(apis[0].version, "0.1.0");
        for api in apis {
            assert!(!api.luau.is_empty() && !api.mcp.is_empty() && !api.formats.is_empty());
        }
    }
}
