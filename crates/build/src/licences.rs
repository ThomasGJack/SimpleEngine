//! Mention de licence livrée avec chaque jeu : la condition 2 de `EXCEPTION-JEUX.md`.

use std::path::{Path, PathBuf};

use crate::BuildError;

/// Fichier des licences, à côté du jeu.
pub const LICENCES_FILE: &str = "LICENCES.txt";
/// Ligne d'auteur à conserver, la même que dans `EXCEPTION-JEUX.md`.
pub const REQUIRED_NOTICE: &str = "Required Notice: Copyright (c) 2026 Thomas G. (SimpleGames) et les contributeurs de SimpleEngine — https://github.com/ThomasGJack/SimpleEngine";

/// Texte des licences d'un jeu. Le `LICENCES.txt` du projet (polices, sons, images…) vient
/// d'abord ; la mention du moteur le suit, sauf s'il la contient déjà (moteur modifié, dont
/// l'adresse du code change).
///
/// # Errors
/// [`BuildError::Io`] : fichier du projet présent mais illisible.
pub fn licences_text(project_dir: &Path) -> Result<String, BuildError> {
    let path = project_dir.join(LICENCES_FILE);
    let own = if path.is_file() {
        std::fs::read_to_string(&path).map_err(|e| BuildError::io(&path, &e))?
    } else {
        String::new()
    };
    if own.contains("Required Notice:") {
        return Ok(own);
    }
    let own = own.trim_end();
    let gap = if own.is_empty() { "" } else { "\n\n" };
    Ok(format!(
        "{own}{gap}Ce jeu utilise SimpleEngine.\n{REQUIRED_NOTICE}\n\
         Code source du moteur : https://github.com/ThomasGJack/SimpleEngine\n\
         Licence du moteur : GNU GPL v3 ou ultérieure, avec l'exception « Jeux libres ». Elle \
         ne s'applique ni au contenu ni au code de ce jeu.\n\n\
         Créateur de matières Patine : nœuds de Material Maker.\n\n{}\n\n{}\n",
        se_patine::MATERIAL_MAKER_LICENSE.trim(),
        se_patine::OTHER_LICENSES.trim(),
    ))
}

/// Écrit [`LICENCES_FILE`] dans `dir`.
///
/// # Errors
/// [`BuildError::Io`] : lecture ou écriture impossible.
pub(crate) fn write_licences(project_dir: &Path, dir: &Path) -> Result<PathBuf, BuildError> {
    let path = dir.join(LICENCES_FILE);
    std::fs::write(&path, licences_text(project_dir)?).map_err(|e| BuildError::io(&path, &e))?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_notice_is_the_one_of_the_licence() {
        let exception = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../EXCEPTION-JEUX.md");
        let text = std::fs::read_to_string(exception).unwrap();
        assert!(text.lines().any(|l| l.trim() == REQUIRED_NOTICE));
    }

    #[test]
    fn the_project_keeps_its_own_licences() {
        let dir = std::env::temp_dir().join(format!("se_licences_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(licences_text(&dir).unwrap().starts_with("Ce jeu utilise"));
        let file = dir.join(LICENCES_FILE);
        std::fs::write(&file, "Police Lilas : licence OFL.\n").unwrap();
        let text = licences_text(&dir).unwrap();
        assert!(text.starts_with("Police Lilas : licence OFL.\n\nCe jeu utilise"));
        assert!(text.contains(REQUIRED_NOTICE));
        // La licence MIT demande que sa mention suive le code des nœuds.
        assert!(text.contains("Permission is hereby granted"));
        // Moteur modifié : le projet donne lui-même la mention et l'adresse de son code.
        let own = format!("{REQUIRED_NOTICE}\nCode source : https://exemple.fr/moteur\n");
        std::fs::write(&file, &own).unwrap();
        assert_eq!(licences_text(&dir).unwrap(), own);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
