//! Ressources embarquées dans le `.sepak` (phase 69) : un projet liste les ressources à
//! démarrer (`resources = ["mini-vie"]` dans le `.seproj`). Celles qui ne sont pas dans
//! ses assets sont copiées depuis les ressources officielles du moteur, avec leurs
//! cerveaux (`.sebrain` + poids), et les modèles de dialogue du moteur (`talk/`) les
//! accompagnent. Le runtime démarre ensuite ces ressources depuis l'archive montée.

use std::path::Path;

use crate::BuildError;
use crate::pak::list_files;
use crate::project::ProjectFile;

/// Dossier des ressources dans les assets.
pub const RESOURCES_DIR: &str = "resources";
/// Dossier des modèles de dialogue du moteur dans les assets.
pub const TALK_DIR: &str = "talk";

fn copy_tree(from: &Path, to: &Path) -> Result<usize, BuildError> {
    let files = list_files(from)?;
    for f in &files {
        let src = from.join(f);
        let dst = to.join(f);
        if let Some(dir) = dst.parent() {
            std::fs::create_dir_all(dir).map_err(|e| BuildError::io(dir, &e))?;
        }
        std::fs::copy(&src, &dst).map_err(|e| BuildError::io(&src, &e))?;
    }
    Ok(files.len())
}

/// Copie les fiches `.semeta` (phase 133) : le pipeline y lit les liens et les réglages.
fn copy_sheets(from: &Path, to: &Path) -> Result<(), BuildError> {
    for f in list_files(from)? {
        let sheet = se_core::meta_path(&f);
        let src = from.join(&sheet);
        if src.is_file() {
            std::fs::copy(&src, to.join(&sheet)).map_err(|e| BuildError::io(&src, &e))?;
        }
    }
    Ok(())
}

/// Copie `assets_dir` dans `staging` et y ajoute les ressources du projet absentes (prises
/// dans `engine_assets/resources`) et les modèles de dialogue du moteur
/// (`engine_assets/talk`). Renvoie les dossiers ajoutés (relatifs aux assets).
///
/// # Errors
/// Ressource introuvable (le message liste les ressources officielles), copie impossible.
pub fn stage_resources(
    project: &ProjectFile,
    assets_dir: &Path,
    engine_assets: &Path,
    staging: &Path,
) -> Result<Vec<String>, BuildError> {
    let _ = std::fs::remove_dir_all(staging);
    std::fs::create_dir_all(staging).map_err(|e| BuildError::io(staging, &e))?;
    copy_tree(assets_dir, staging)?;
    copy_sheets(assets_dir, staging)?;
    let mut added = Vec::new();
    for name in &project.resources {
        let rel = format!("{RESOURCES_DIR}/{name}");
        if staging.join(&rel).is_dir() {
            continue;
        }
        let official = engine_assets.join(RESOURCES_DIR).join(name);
        if !official.is_dir() {
            let known: Vec<String> = std::fs::read_dir(engine_assets.join(RESOURCES_DIR))
                .map(|d| {
                    d.filter_map(Result::ok)
                        .filter(|e| e.path().is_dir())
                        .map(|e| e.file_name().to_string_lossy().into_owned())
                        .collect()
                })
                .unwrap_or_default();
            let mut known = known;
            known.sort();
            return Err(BuildError::Missing {
                what: format!("ressource « {name} »"),
                path: official.display().to_string(),
                hint: format!(
                    "ni dans les assets du projet ({rel}) ni parmi les ressources officielles : {}",
                    if known.is_empty() {
                        "aucune".to_owned()
                    } else {
                        known.join(", ")
                    }
                ),
            });
        }
        copy_tree(&official, &staging.join(&rel))?;
        added.push(rel);
    }
    let talk = engine_assets.join(TALK_DIR);
    if !project.resources.is_empty() && !staging.join(TALK_DIR).is_dir() && talk.is_dir() {
        copy_tree(&talk, &staging.join(TALK_DIR))?;
        added.push(TALK_DIR.to_owned());
    }
    Ok(added)
}
