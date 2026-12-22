//! Assets introuvables : le jeu continue avec un remplaçant bien visible, l'erreur est dite une
//! fois et propose les fichiers proches.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use bevy_ecs::resource::Resource;

/// Assets remplacés à l'écran parce que leur fichier manque ou est illisible.
#[derive(Resource, Debug, Clone, Default)]
pub struct MissingAssets(pub BTreeMap<String, String>);

/// Au-delà, le dossier n'est plus parcouru : une suggestion ne vaut pas une longue attente.
const MAX_FILES: usize = 20_000;
/// Nombre de fichiers proposés.
const MAX_HINTS: usize = 5;

fn extension(path: &str) -> String {
    Path::new(path)
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

fn stem(path: &str) -> String {
    Path::new(path)
        .file_stem()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

/// Nombre de lettres à changer pour passer de `a` à `b`.
fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut before = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let change = before + usize::from(ca != *cb);
            before = row[j + 1];
            row[j + 1] = change.min(before + 1).min(row[j] + 1);
        }
    }
    row[b.len()]
}

/// Fichiers de `root` proches de `wanted` : même nom ailleurs d'abord, puis noms voisins.
#[must_use]
pub fn similar_assets(root: &Path, wanted: &str) -> Vec<String> {
    let kind = extension(wanted);
    let name = stem(wanted);
    let mut found: BTreeSet<(usize, String)> = BTreeSet::new();
    let mut folders = vec![root.to_path_buf()];
    let mut seen = 0;
    while let Some(folder) = folders.pop() {
        let Ok(entries) = std::fs::read_dir(&folder) else {
            continue;
        };
        for entry in entries.flatten() {
            seen += 1;
            if seen > MAX_FILES {
                folders.clear();
                break;
            }
            let path = entry.path();
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                folders.push(path);
                continue;
            }
            let Ok(relative) = path.strip_prefix(root) else {
                continue;
            };
            let relative = relative.to_string_lossy().replace('\\', "/");
            if extension(&relative) == kind || (kind.is_empty() && stem(&relative) == name) {
                found.insert((distance(&stem(&relative), &name), relative));
            }
        }
    }
    // Un nom exact suffit : les autres ne feraient que brouiller la réponse.
    let exact = found.iter().any(|(d, _)| *d == 0);
    found
        .into_iter()
        .filter(|(d, _)| !exact || *d == 0)
        .map(|(_, path)| path)
        .take(MAX_HINTS)
        .collect()
}

/// Message pour un asset absent ou illisible. `what` : « image », « modèle »… ; `error` : cause
/// donnée par la lecture, reprise seulement si le fichier existe.
#[must_use]
pub fn missing_asset_message(root: &Path, what: &str, wanted: &str, error: &str) -> String {
    if wanted.starts_with('@') {
        return format!("{what} intégré « {wanted} » inconnu : {error}");
    }
    if crate::asset_path(root, wanted).is_file() {
        return format!("{what} « {wanted} » illisible : {error}");
    }
    let near = similar_assets(root, wanted);
    // « sphere » : une forme du moteur dont on a oublié le « @ », ou qu'on ne connaît pas.
    let hint = if what == "modèle" && !wanted.contains(['.', '/']) {
        "un modèle est un fichier .glb des assets, ou une forme du moteur : @cube, @sphere, \
         @cylindre, @plan, @arbre"
            .to_owned()
    } else if near.is_empty() {
        "aucun fichier de ce type dans les assets du projet".to_owned()
    } else {
        format!("fichiers proches : {}", near.join(", "))
    };
    format!(
        "{what} « {wanted} » introuvable dans les assets, remplacé à l'écran par du rose vif ; {hint}"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_image_names_the_closest_files() {
        let root = std::env::temp_dir().join(format!("se_missing_{}", std::process::id()));
        std::fs::create_dir_all(root.join("images")).unwrap();
        for f in ["images/vaisseau.png", "images/ennemi.png", "images/a.ogg"] {
            std::fs::write(root.join(f), b"x").unwrap();
        }
        // Le dossier oublié : une seule réponse, la bonne.
        assert_eq!(
            similar_assets(&root, "vaisseau.png"),
            ["images/vaisseau.png"]
        );
        // Une faute de frappe : le plus proche d'abord, les images seulement.
        assert_eq!(
            similar_assets(&root, "images/vaiseau.png"),
            ["images/vaisseau.png", "images/ennemi.png"]
        );
        let text = missing_asset_message(&root, "image", "vaisseau.png", "os error 2");
        assert!(text.contains("images/vaisseau.png"), "{text}");
        assert!(!text.contains("os error"), "{text}");
        let text = missing_asset_message(&root, "modèle", "x.glb", "os error 2");
        assert!(text.contains("aucun fichier de ce type"), "{text}");
        let text = missing_asset_message(&root, "modèle", "sphere", "os error 2");
        assert!(text.contains("@sphere"), "{text}");
        // Fichier présent mais abîmé : la vraie cause.
        let text = missing_asset_message(&root, "image", "images/ennemi.png", "PNG invalide");
        assert!(text.contains("illisible : PNG invalide"), "{text}");
        let _ = std::fs::remove_dir_all(&root);
    }
}
