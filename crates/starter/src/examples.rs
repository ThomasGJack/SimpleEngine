//! Exemples livrés avec le moteur : liste et copie dans le dossier de l'utilisateur.
//!
//! Un exemple est toujours ouvert dans une copie : l'original, dans le dossier
//! d'installation, reste intact et peut être rouvert.

use std::path::{Path, PathBuf};

use crate::create::{CreatedProject, complete, folder_name, project_file_in};
use crate::{StarterError, recent};

/// Un exemple du dossier `examples/`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Example {
    /// Identifiant : le nom de son dossier (`pong`).
    pub id: String,
    /// Nom affiché.
    pub name: String,
    /// Ce qu'il montre (champ `description` du `.seproj`).
    pub description: String,
    /// Dossier d'origine.
    pub dir: PathBuf,
}

/// Exemples de l'installation `engine_root` : les dossiers de `examples/` qui ont un `.seproj`.
#[must_use]
pub fn examples(engine_root: &Path) -> Vec<Example> {
    let Ok(entries) = std::fs::read_dir(engine_root.join("examples")) else {
        return Vec::new();
    };
    let mut out: Vec<Example> = entries
        .filter_map(|e| {
            let dir = e.ok()?.path();
            let head = recent::read_head(&project_file_in(&dir).ok()?).ok()?;
            Some(Example {
                id: dir.file_name()?.to_string_lossy().into_owned(),
                name: head.name,
                description: head.description,
                dir,
            })
        })
        .collect();
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

/// Exemple `id` de l'installation.
///
/// # Errors
/// [`StarterError::UnknownExample`], avec la liste des exemples.
pub fn example(engine_root: &Path, id: &str) -> Result<Example, StarterError> {
    let all = examples(engine_root);
    let known = all
        .iter()
        .map(|e| e.id.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    all.into_iter()
        .find(|e| e.id == id)
        .ok_or_else(|| StarterError::UnknownExample {
            name: id.to_owned(),
            known: if known.is_empty() {
                "aucun (composant « Exemples » non installé)".to_owned()
            } else {
                known
            },
        })
}

fn copy_dir(from: &Path, to: &Path) -> Result<(), StarterError> {
    std::fs::create_dir_all(to).map_err(StarterError::io(to))?;
    for entry in std::fs::read_dir(from).map_err(StarterError::io(from))? {
        let entry = entry.map_err(StarterError::io(from))?;
        let (source, target) = (entry.path(), to.join(entry.file_name()));
        if [".simpleengine", "captures", "dist"]
            .iter()
            .any(|skipped| entry.file_name() == *skipped)
        {
            continue;
        }
        if source.is_dir() {
            copy_dir(&source, &target)?;
        } else {
            // Lecture puis écriture : la copie ne reprend pas l'attribut « lecture seule ».
            let bytes = std::fs::read(&source).map_err(StarterError::io(&source))?;
            std::fs::write(&target, bytes).map_err(StarterError::io(&target))?;
        }
    }
    Ok(())
}

/// Copie `example` dans un nouveau dossier de `parent` : « Pong », puis « Pong 2 » si le
/// premier existe déjà.
///
/// # Errors
/// Dossier parent incomplet, copie impossible.
pub fn copy_example(example: &Example, parent: &Path) -> Result<CreatedProject, StarterError> {
    let base = folder_name(&example.name)?;
    let parent = complete(parent)?;
    let mut dir = parent.join(&base);
    let mut n = 2;
    while dir.exists() {
        dir = parent.join(format!("{base} {n}"));
        n += 1;
    }
    copy_dir(&example.dir, &dir)?;
    Ok(CreatedProject {
        name: example.name.clone(),
        file: project_file_in(&dir)?,
        dir,
    })
}
